//! Reads the weathers, the effects, what a level changes, and the sounds and effects around the player

use super::{sky, Description, Environment, Mixed, Names, Shown, Source};
use crate::ambients::{Ambient, Reader, Sound};
use crate::configs::{self, Config};
use crate::file_system::game;
use crate::graphics::outdoors::{SkyMix, SkyPictures};
use crate::weather::{parse_time, Env, Look, MixerExtra, DAY_LENGTH};
use crate::weather_config::{odd_colors, read_look, read_modifier, read_sun, Section};
use crate::weather_lists::{load_modifiers, Kind};
use core::ffi::CStr;
use core::ptr::null;
use std::ffi::CString;

fn c_text(text: &[u8]) -> CString {
    CString::new(text).unwrap_or_default()
}

/// The picture of the sky that things reflect
pub(super) fn small(sky: &CStr) -> CString {
    c_text(&[sky.to_bytes(), b"#small"].concat())
}

impl Source {
    pub(super) fn of(name: &[u8]) -> Source {
        let path = game::files().path_in(c"$game_config$", name);
        Source { config: Config::of_file(&path), path: c_text(&path) }
    }
}

impl Shown {
    const NEW: Shown = Shown { env: Env { exec_time: 0.0, exec_time_loaded: 0.0 }, look: Look::NEW, ambient: null() };
}

impl Description {
    fn empty() -> Description {
        Description { shown: Shown::NEW, pictures: SkyPictures::default(), names: Names::default() }
    }
}

impl Environment {
    /// `CEnvDescriptor::load`
    unsafe fn read(&mut self, config: &Config, time: &CStr) -> Description {
        let mut new = Description::empty();
        let at = parse_time(time.to_bytes()).unwrap_or_else(|| {
            configs::stop(&[b"Incorrect weather time ", time.to_bytes()].concat());
            0.0
        });
        new.shown.env = Env { exec_time: at, exec_time_loaded: at };

        let lines = config.lines();
        let from = Section::new(&lines, time);
        let text = |key| from.ask_text(key, true).unwrap_or_default();
        new.names.sky = text(c"sky_texture").into();
        new.names.reflected = small(&new.names.sky);
        new.names.clouds = text(c"clouds_texture").into();
        new.names.sun = self.sun_kind(text(c"sun"));
        new.names.storm = self.storm_kind(text(c"thunderbolt_collection"));
        new.shown.ambient = from.ask_text(c"ambient", false).map_or(null(), |name| self.ambient_of(name));

        read_look(&from, !new.names.storm.is_empty(), &mut new.shown.look);
        let odd = odd_colors(&new.shown.look);
        for (i, color) in ["clouds_color", "sky_color", "fog_color", "rain_color", "ambient", "hemi_color", "sun_color"].iter().enumerate() {
            if odd >> i & 1 != 0 {
                configs::log(&[b"! Invalid '", color.as_bytes(), b"' in env-section '", time.to_bytes(), b"'"].concat());
            }
        }
        let names = new.names.clone();
        self.load_pictures(&names, &mut new.pictures);
        new
    }

    /// `CEnvironment::load`
    pub(super) unsafe fn load(&mut self) {
        if self.current.is_null() {
            let (extra, pictures) = (MixerExtra::default(), SkyMix::default());
            self.current = Box::into_raw(Box::new(Mixed { shown: Shown::NEW, extra, pictures, names: Names::default() }));
        }
        sky::load(self.sky, self.game);
        self.load_weathers();
        if !read_sun(&self.suns.lines(), &mut self.sun) {
            configs::stop(b"A place of the sun in sun_positions.ltx is not a number");
        }
    }

    unsafe fn load_weathers(&mut self) {
        let is_new = self.lists.first(Kind::Cycles).is_none();
        self.load_folder(c"$game_weathers$", Kind::Cycles);
        if is_new {
            match self.lists.first(Kind::Cycles).map(CString::from) {
                Some(first) => _ = self.set_weather(&first, false),
                None => configs::stop(b"Empty weathers."),
            }
        }
        self.load_folder(c"$game_weather_effects$", Kind::Effects);
    }

    /// The lists of one folder, unless they are there: a list for each file, a description for each section
    unsafe fn load_folder(&mut self, folder: &CStr, kind: Kind) {
        if self.lists.first(kind).is_some() {
            return;
        }
        let files = game::files();
        for file in files.list(folder.to_bytes(), b"") {
            let Some(name) = file.strip_suffix(b".ltx") else { continue };
            let config = Config::of_file(&files.path_in(folder, &file));
            let name = c_text(name);
            // An effect begins and ends with an empty description.
            let empty = |loaded| {
                let mut new = Description::empty();
                new.shown.env.exec_time_loaded = loaded;
                Box::into_raw(Box::new(new)).cast()
            };
            let is_effect = kind == Kind::Effects;
            self.lists.add(kind, &name, is_effect.then(|| empty(0.0)));
            for section in config.sections() {
                let new = self.read(&config, &c_text(section.name.text()));
                self.lists.add(kind, &name, Some(Box::into_raw(Box::new(new)).cast()));
            }
            if is_effect {
                self.lists.add(kind, &name, Some(empty(DAY_LENGTH)));
            }
        }
        if let Some(short) = self.lists.sort(kind) {
            configs::stop(&[b"Environment in weather must >=2: ", short.to_bytes()].concat());
        }
    }

    pub(super) unsafe fn delete_weathers(&mut self) {
        let all: Vec<_> = [Kind::Cycles, Kind::Effects].iter().flat_map(|kind| self.lists.all(*kind)).collect();
        self.lists.clear();
        if let Some(current) = self.current.as_mut() {
            current.shown.ambient = null();
        }
        all.into_iter().for_each(|env| drop(Box::from_raw(env.cast::<Description>())));
    }

    pub(super) unsafe fn reload(&mut self) {
        if self.lists.now.effect != 0 {
            self.stop_effect();
        }
        let name = self.lists.name().map(CString::from).unwrap_or_default();
        self.delete_weathers();
        // What is on now keeps the pictures it has: something may be drawn before the next mix, or the weather is stopped.
        self.load_weathers();
        if self.game.level().is_some() {
            self.load_level_ambients();
        }
        self.keep_weather(&name);
        configs::log(b"Info : Weather Environment has been reloaded");
    }

    /// If its file is gone, the first one is on.
    unsafe fn keep_weather(&mut self, name: &CStr) {
        if self.lists.set_weather(name, true) == crate::weather_lists::Status::Done {
            self.invalidate_effects();
        }
    }

    /// Its own file has them as text, or else the level itself.
    pub(super) fn load_modifiers(&mut self) {
        self.lists.modifiers().clear();
        if !self.read_modifiers() {
            let files = game::files();
            if let Some(file) = files.find(&[c"$level$"], b"level.env_mod").and_then(|path| files.open(&path)) {
                self.lists.modifiers().extend(load_modifiers(&file));
            }
        }
    }

    fn read_modifiers(&mut self) -> bool {
        let files = game::files();
        let name = [b"environment\\env_mods\\", self.game.level().unwrap_or_default().to_bytes(), b".ltx"].concat();
        if !files.exists(Some(c"$game_config$"), &name) {
            return false;
        }
        let path = files.path_in(c"$game_config$", &name);
        Config::forget(&path); // it may have been changed since
        let config = Config::of_file(&path);
        let lines = config.lines();
        for section in config.sections().iter().filter(|s| s.line(b"position").is_some()) {
            let new = read_modifier(&Section::new(&lines, &c_text(section.name.text())));
            self.lists.modifiers().push(new);
        }
        let count = self.lists.modifiers().len();
        configs::log(&[format!("* env_mods: loaded {count} modifier(s) from [").as_bytes(), &name, b"]"].concat());
        true
    }

    fn read_ambient(&self, ambient: &Ambient, from: &Source) {
        let game = self.game;
        let sound = |name: &CStr| Sound { address: game.sound(name, true), free: game.sound_delete };
        let (sounds, effects) = (self.channels.lines(), self.effects.lines());
        Reader { sound: &sound, sounds: &sounds, effects: &effects }.read(ambient, &from.path, &from.config.lines());
    }

    /// `AppendEnvAmb`
    pub(super) fn ambient_of(&mut self, name: &CStr) -> *const Ambient {
        let (ambient, is_new) = self.lists.ambient_of(name);
        if is_new {
            // SAFETY: it stays until the lists are cleared.
            self.read_ambient(unsafe { &*ambient }, &self.ambients);
        }
        ambient
    }

    /// Those that a level has of its own take the place of the others.
    pub(super) fn load_level_ambients(&mut self) {
        let level = self.game.level().unwrap_or_default().to_bytes();
        let own = Source::of(&[b"environment\\ambients\\", level, b".ltx"].concat());
        for ambient in self.lists.ambients() {
            let from = if own.config.section(ambient.name.to_bytes()).is_some() { &own } else { &self.ambients };
            if ambient.contents().file != from.path {
                self.read_ambient(ambient, from);
            }
        }
    }
}

//! The sounds of what is in a hand, of weapons and of a few other things: `HUD_SOUND_ITEM` and
//! `HUD_SOUND_COLLECTION_LAYERED`. The sounds themselves are the engine's.

use super::calls::{self, Ini, Sound, Who, IS_2D, LOOPED};
use super::{item, item_count};
use crate::math::scalar::is_valid;
use crate::math::{Vec3, EPS_S};
use crate::num::atof;
use crate::scripts::bind::offer::{Argument, Text};
use crate::scripts::lua::{lua, NUMBER, TABLE};
use crate::scripts::{ask, rays};
use std::ffi::{CStr, CString};

/// `string256`
const NAME_SIZE: usize = 256;

/// A line of a config: the file, the volume and the delay.
fn parse(line: &[u8]) -> (&[u8], f32, f32) {
    let count = item_count(line);
    let number = |index, default| match item(line, index, NAME_SIZE) {
        text if count > index && !text.is_empty() => atof(text) as f32,
        _ => default,
    };
    (item(line, 0, NAME_SIZE), number(1, 1.0), number(2, 0.0))
}

/// `HUD_SOUND_ITEM::SSnd`
struct Sample {
    sound: Sound,
    delay: f32,
    volume: f32,
}

/// What `PlaySound` is asked for.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Request {
    pub place: Vec3,
    pub who: Who,
    pub in_hand: u32,
    pub looped: u32,
    /// 255: a random one.
    pub index: u32,
    /// How loud all sounds of the hand are
    pub hand_volume: f32,
    pub volume: f32,
    pub pitch: f32,
    pub delay: f32,
}

/// `HUD_SOUND_ITEM`: a sound with all its samples, of which one is played at a time.
#[derive(Default)]
pub struct Item {
    samples: Vec<Sample>,
    /// The one that was played last, as long as it matters where it is
    active: Option<usize>,
    /// It ends when it is played again, or another one of the same name.
    is_exclusive: bool,
    game_type: i32,
}

impl Item {
    /// `LoadSound`: the line and, as long as there are some, those with a number behind it
    pub fn load(&mut self, section: &CStr, line: &CStr, game_type: i32) {
        self.free();
        let mut name = line.to_owned();
        let mut number = 0;
        while let Some(text) = calls::line(Ini::SETTINGS, section, &name) {
            let text = text.to_bytes();
            if item_count(text) == 0 {
                calls::fatal(&format!("[{}] {} is empty", section.to_string_lossy(), name.to_string_lossy()));
            }
            let (file, volume, delay) = parse(text);
            let file = CString::new(file).unwrap_or_default();
            self.samples.push(Sample { sound: calls::create(&file, false, game_type), delay, volume });
            number += 1;
            name = numbered(line, number);
        }
    }

    pub fn free(&mut self) {
        self.active = None;
        self.samples.drain(..).for_each(|sample| calls::free(sample.sound));
    }

    /// `DestroySound`
    pub fn destroy(&mut self) {
        let is_heard = |sample: &&Sample| calls::is_playing(sample.sound);
        self.samples.iter().filter(is_heard).for_each(|sample| calls::stop(sample.sound));
        self.free();
    }

    pub fn stop(&mut self) {
        self.samples.iter().for_each(|sample| calls::stop(sample.sound));
        self.active = None;
    }

    pub fn play(&mut self, r: &Request) {
        if self.samples.is_empty() {
            return;
        }
        self.stop();
        // the C++ counted in bytes here
        let (count, wanted) = (self.samples.len() as u8, r.index as u8);
        let index = if wanted == u8::MAX {
            calls::random(self.samples.len() as u32) as u8
        } else if wanted >= count {
            count.wrapping_sub(1)
        } else {
            wanted
        };
        let sample = &self.samples[index as usize];
        self.active = Some(index as usize);
        let is_in_hand = r.in_hand != 0;
        let flags = if is_in_hand { IS_2D } else { 0 } | if r.looped != 0 { LOOPED } else { 0 };
        let place = if is_in_hand { Vec3::ZERO } else { r.place };
        let delay = sample.delay * r.delay;
        if self.is_exclusive {
            calls::play(sample.sound, r.who, place, flags, delay);
        } else {
            calls::play_once(sample.sound, r.who, place, flags, delay, r.volume, r.pitch);
        }
        calls::set_volume(sample.sound, sample.volume * if is_in_hand { r.hand_volume } else { 1.0 } * r.volume);
        if self.is_exclusive && r.pitch != 1.0 {
            calls::set_pitch(sample.sound, r.pitch);
        }
    }

    fn active(&self) -> Option<Sound> {
        self.active.map(|index| self.samples[index].sound)
    }

    pub fn is_playing(&self) -> bool {
        self.active().is_some_and(|sound| calls::is_playing(sound))
    }

    /// `set_position`: what has ended or is heard everywhere the same is forgotten.
    pub fn move_to(&mut self, place: Vec3) {
        let Some(sound) = self.active() else { return };
        if calls::is_playing(sound) && !calls::is_2d(sound) {
            calls::move_to(sound, place);
        } else {
            self.active = None;
        }
    }

    pub fn set_pitch(&self, pitch: f32) {
        if let Some(sound) = self.active() {
            calls::set_pitch(sound, pitch);
        }
    }
}

fn numbered(line: &CStr, number: u32) -> CString {
    CString::new([line.to_bytes(), number.to_string().as_bytes()].concat()).unwrap_or_default()
}

/// The script may change the pitch and the delay of a shot. False if its number is of no use.
fn scale(value: &mut f32, by: f32, zero_allowed: bool) -> bool {
    let good = is_valid(by) && if zero_allowed { by >= 0.0 } else { by > EPS_S };
    if good {
        *value *= by;
    }
    good
}

/// What a script wants of a sound before it is heard: `_G.COnBeforePlayHudSound`
#[derive(Default)]
pub struct Wish {
    pub volume: Option<f32>,
    pub pitch: Option<f32>,
    pub delay: Option<f32>,
    /// Another sound instead, by where it is in the settings
    pub section: Option<CString>,
    pub line: Option<CString>,
}

impl Wish {
    /// A sound that belongs to no object of the game stays as it is, and one for which no table comes back.
    ///
    /// # Safety
    /// `who` is there, and it is the thread of scripts.
    pub unsafe fn ask(name: Text, who: Who) -> Wish {
        const ASKED: &CStr = c"_G.COnBeforePlayHudSound";
        if !ask::exists(ASKED) {
            return Wish::default();
        }
        let object = rays::object_for_scripts(who.0.cast_mut().cast());
        if object.0.is_null() {
            return Wish::default();
        }
        let mut wish = Wish::default();
        ask::with_answer(ASKED, (name, object), |l| {
            let lua = lua();
            if (lua.kind)(l, -1) != TABLE {
                return;
            }
            let field = |name: &CStr| {
                (lua.pushstring)(l, name.as_ptr());
                (lua.gettable)(l, -2);
            };
            let number = |name| {
                field(name);
                let number = ((lua.kind)(l, -1) == NUMBER).then(|| (lua.tonumber)(l, -1) as f32);
                lua.pop(l, 1);
                number
            };
            let text = |name| {
                field(name);
                let Text(text) = Text::get(l, -1);
                let text = (!text.is_null()).then(|| CStr::from_ptr(text).to_owned());
                lua.pop(l, 1);
                text
            };
            wish = Wish {
                volume: number(c"volume_mult"),
                pitch: number(c"frequency_mult"),
                delay: number(c"delay_mult"),
                section: text(c"section"),
                line: text(c"line"),
            };
        });
        wish
    }
}

/// `HUD_SOUND_COLLECTION_LAYERED`: sounds by name. Those with the same name are its layers and are played together.
#[derive(Default)]
pub struct Sounds(Vec<(CString, Item)>);

impl Sounds {
    fn layers<'a>(&'a mut self, name: &'a CStr) -> impl Iterator<Item = &'a mut Item> {
        self.0.iter_mut().filter(move |(of, _)| of.as_c_str() == name).map(|(_, item)| item)
    }

    fn first(&self, name: &CStr) -> Option<&Item> {
        self.0.iter().find(|(of, _)| of.as_c_str() == name).map(|(_, item)| item)
    }

    pub fn has(&self, name: &CStr) -> bool {
        self.first(name).is_some()
    }

    pub fn is_playing(&self, name: &CStr) -> bool {
        self.first(name).is_some_and(|item| item.is_playing())
    }

    /// The line names a file, or a section with a line for each layer.
    pub fn load(&mut self, ini: Ini, section: &CStr, line: &CStr, name: &CStr, is_exclusive: bool, game_type: i32) {
        let Some(text) = calls::line(ini, section, line) else { return };
        if item_count(text.to_bytes()) == 0 {
            calls::fatal(&format!("[{}] {} is empty", section.to_string_lossy(), line.to_string_lossy()));
        }
        let mut add = |section: &CStr, line: &CStr| {
            let mut item = Item { is_exclusive, game_type, ..Item::default() };
            item.load(section, line, game_type);
            self.0.push((name.to_owned(), item));
        };
        let layers = CString::new(item(text.to_bytes(), 0, NAME_SIZE)).unwrap_or_default();
        if !calls::has_section(ini, &layers) {
            return add(section, line);
        }
        let layer = |number: u32| CString::new(format!("snd_{number}_layer")).unwrap_or_default();
        for layer in (1..).map(layer).take_while(|layer| calls::line(ini, &layers, layer).is_some()) {
            add(&layers, &layer);
        }
    }

    pub fn unload(&mut self, name: &CStr) {
        self.stop(name);
        self.layers(name).for_each(|item| item.free());
        self.0.retain(|(of, _)| of.as_c_str() != name);
    }

    pub fn destroy(&mut self) {
        self.stop_all();
        self.0.drain(..).for_each(|(_, mut item)| item.free());
    }

    pub fn stop(&mut self, name: &CStr) {
        self.layers(name).for_each(|item| item.stop());
    }

    pub fn stop_all(&mut self) {
        self.0.iter_mut().for_each(|(_, item)| item.stop());
    }

    pub fn move_to(&mut self, name: &CStr, place: Vec3) {
        self.layers(name).filter(|item| item.is_playing()).for_each(|item| item.move_to(place));
    }

    pub fn move_all(&mut self, place: Vec3) {
        self.0.iter_mut().for_each(|(_, item)| item.move_to(place));
    }

    pub fn play(&mut self, name: &CStr, r: &Request, wish: &Wish) {
        let mut r = *r;
        r.volume *= wish.volume.unwrap_or(1.0);
        let complain = |what: &str| {
            calls::log(&format!("!_G.COnBeforePlayHudSound callback, HUD_SOUND_COLLECTION_LAYERED::PlaySound, {what}"));
        };
        let called = name.to_string_lossy();
        if wish.pitch.is_some_and(|by| !scale(&mut r.pitch, by, false)) {
            complain(&format!("ignoring invalid frequency_mult for sound item {called}"));
        }
        if wish.delay.is_some_and(|by| !scale(&mut r.delay, by, true)) {
            complain(&format!("ignoring invalid delay_mult for sound item {called}"));
        }
        let mut other = None;
        match (&wish.section, &wish.line) {
            (Some(section), Some(line)) => other = self.instead(name, section, line, complain),
            (None, Some(_)) => complain(&format!("failed to override sound item {called}, no section specified")),
            (Some(_), None) => complain(&format!("failed to override sound item {called}, no line specified")),
            (None, None) => {}
        }
        if !(r.volume > EPS_S) {
            return;
        }
        for item in self.layers(other.as_deref().unwrap_or(name)) {
            if item.is_exclusive {
                item.stop();
            }
            item.play(&r);
        }
    }

    /// The name of the sound that a script wants instead. It is loaded if it is not there yet.
    fn instead(&mut self, name: &CStr, section: &CStr, line: &CStr, complain: impl Fn(&str)) -> Option<CString> {
        let other = CString::new([section.to_bytes(), b"|", line.to_bytes()].concat()).unwrap_or_default();
        if self.has(&other) {
            return Some(other);
        }
        let failed = format!("failed to override sound item {} with {}", name.to_string_lossy(), other.to_string_lossy());
        let Some(&Item { is_exclusive, game_type, .. }) = self.first(name) else {
            complain(&format!("{failed}, sound item by original alias {} not found", name.to_string_lossy()));
            return None;
        };
        self.load(Ini::SETTINGS, section, line, &other, is_exclusive, game_type);
        if !self.has(&other) {
            let place = format!("section {} line {}", section.to_string_lossy(), line.to_string_lossy());
            calls::fatal(&format!("!_G.COnBeforePlayHudSound callback, {failed}, failed to load {place}"));
        }
        Some(other)
    }
}

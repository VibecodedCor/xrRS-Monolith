//! What is heard of the player: breath, blood and danger, being hit, dying, what they eat and use, and the end. Rust owns the sounds
//! (`CActor`, `CActorCondition` and `CActorDeathEffector`). Keep the C interface in step with `src/xrGame/xr_rs_player_voice.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::game_sound::{item, item_count};
use crate::handles::{Object, Sound, LOOPED, ONCE, TWO_D};
use crate::math::random::Shared;
use crate::math::Vec3;
use crate::player_update::{sounds, Hears, Step};
use crate::stop::until_thrown;
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// `ALife::EHitType` by name
pub(crate) const HITS: [&CStr; 11] = [
    c"burn", c"shock", c"chemical_burn", c"radiation", c"telepatic", c"wound", c"fire_wound", c"strike", c"explosion", c"wound_2", c"light_burn",
];
/// `ESoundTypes`: what creatures make of what they hear
const INJURED: u32 = 0x2001_0000;
const DYING: u32 = 0x2002_0000;
const NOTHING: u32 = 0;
/// `SND_DIE_COUNT`
const DEATHS: i32 = 4;
/// `ACTOR_HEIGHT`
const HEAD: Vec3 = Vec3::new(0.0, 1.75, 0.0);

/// `XrRsPlayerVoice`
pub struct Voice {
    /// Breath, blood and danger, which go on
    going_on: [Option<Sound>; 3],
    /// Of each kind of hit
    hits: [Vec<Sound>; HITS.len()],
    /// The one of the last hit: its kind and which of them
    hit: Option<(usize, usize)>,
    deaths: Vec<Sound>,
    /// Of what was used last
    used: Option<Sound>,
    end: Option<Sound>,
}

fn text(bytes: &[u8]) -> CString {
    CString::new(bytes).unwrap_or_default()
}

impl Voice {
    pub fn new() -> Voice {
        Voice { going_on: [None, None, None], hits: Default::default(), hit: None, deaths: Vec::new(), used: None, end: None }
    }

    /// `Load`. `name`: that of the player, whose folder has the sounds of their death
    fn read(&mut self, from: &Section, name: &CStr) {
        let of_hits = from.other(from.ask_text(c"hit_sounds", true).unwrap_or_default());
        for (sounds, kind) in self.hits.iter_mut().zip(HITS) {
            let list = of_hits.ask_text(kind, false).unwrap_or_default().to_bytes();
            sounds.extend((0..item_count(list)).map(|i| Sound::new(&text(item(list, i, 128)))));
        }
        self.deaths = (0..DEATHS).map(|i| Sound::of_kind(&text(&[name.to_bytes(), format!("\\die{i}").as_bytes()].concat()), DYING)).collect();
        for (sound, key) in self.going_on.iter_mut().zip([c"heavy_breath_snd", c"heavy_blood_snd", c"heavy_danger_snd"]) {
            *sound = Some(Sound::of_kind(from.ask_text(key, true).unwrap_or_default(), INJURED));
        }
    }

    /// `Breathe`: breath, blood and danger. SAFETY: `who` is the player.
    pub(crate) unsafe fn goes_on(&self, who: Object, hears: &Hears) {
        let plays = self.going_on.each_ref().map(|sound| sound.as_ref().is_some_and(Sound::plays));
        for (sound, does) in self.going_on.iter().zip(sounds(hears, plays)) {
            let Some(sound) = sound else { continue };
            match does.step {
                Step::Start => unsafe { sound.play_by_at(who, &HEAD, LOOPED | TWO_D) },
                Step::Move => sound.move_to(&HEAD),
                Step::Stop => sound.stop(),
                Step::Nothing => {}
            }
            if does.volume != 0.0 {
                sound.set_volume(does.volume);
            }
            if does.ends && sound.plays() {
                sound.stop();
            }
        }
    }

    /// Breath, blood and danger fall silent, or only the breath.
    fn falls_silent(&self, only_breath: bool) {
        for sound in self.going_on.iter().take(if only_breath { 1 } else { 3 }).flatten() {
            sound.stop();
        }
    }

    /// Whether anything is heard of hits of this kind
    pub fn has_hits(&self, kind: u32) -> bool {
        self.hits.get(kind as usize).is_some_and(|sounds| !sounds.is_empty())
    }

    /// The sound of the next hit is chosen. Whether another of the kind plays still
    pub fn choose_hit(&mut self, kind: u32, random: &Shared) -> bool {
        let sounds = &self.hits[kind as usize];
        self.hit = Some((kind as usize, random.rand_i_range(0, sounds.len() as i32) as usize));
        sounds.iter().any(Sound::plays)
    }

    fn chosen(&self) -> Option<&Sound> {
        self.hit.and_then(|(kind, which)| self.hits[kind].get(which))
    }

    /// How long that is, in seconds. If it is heard already, it gets louder.
    pub(crate) fn shocks(&self) -> f32 {
        let Some(sound) = self.chosen() else { return 0.0 };
        sound.set_volume(10.0);
        sound.length()
    }

    /// SAFETY: `who` is the player.
    pub(crate) unsafe fn is_hit(&self, who: Object, at: &Vec3) {
        if let Some(sound) = self.chosen() {
            unsafe { sound.play_by_at(who, at, ONCE) };
        }
    }

    /// SAFETY: `who` is the player.
    pub(crate) unsafe fn screams(&self, who: Object, at: &Vec3, random: &Shared) {
        if let Some(sound) = self.deaths.get(random.rand_i_range(0, DEATHS) as usize) {
            unsafe { sound.play_by_at(who, at, ONCE) };
        }
        self.falls_silent(false);
    }

    /// `play_use_sound`: what they eat or use has a sound.
    pub(crate) fn uses(&mut self, thing: &Section) {
        let Some(name) = thing.ask_name(c"use_sound", false) else { return };
        if let Some(sound) = self.used.take_if(|sound| sound.plays()) {
            sound.stop();
        }
        let sound = Sound::new(name);
        // SAFETY: it is nobody's.
        unsafe { sound.play_by(null_mut(), TWO_D) };
        self.used = Some(sound);
    }

    /// `CActorDeathEffector`: that of the end, until there is none
    fn ends(&mut self, name: Option<&CStr>) {
        self.end = name.map(|name| {
            let sound = Sound::of_kind(name, NOTHING);
            sound.play_at(&Vec3::ZERO, TWO_D);
            sound
        });
    }
}

// ---- for C++ ----

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_voice_new() -> Box<Voice> {
    Box::new(Voice::new())
}

/// # Safety
/// The names are texts.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_voice_read(voice: &mut Voice, config: &Config, section: *const c_char, name: *const c_char) {
    let (from, name) = unsafe { (Section::new(config, CStr::from_ptr(section)), CStr::from_ptr(name)) };
    until_thrown(|| voice.read(&from, name));
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn xr_rs_voice_stops_breathing(voice: &Voice) {
    voice.falls_silent(true);
}

/// # Safety
/// `section` is a text.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_voice_uses(voice: &mut Voice, config: &Config, section: *const c_char) {
    let thing = Section::new(config, unsafe { CStr::from_ptr(section) });
    until_thrown(|| voice.uses(&thing));
}

/// # Safety
/// `name` is a text or null.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_voice_ends(voice: &mut Voice, name: *const c_char) {
    voice.ends((!name.is_null()).then(|| unsafe { CStr::from_ptr(name) }));
}

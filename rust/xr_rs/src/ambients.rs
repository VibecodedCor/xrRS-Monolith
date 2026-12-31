//! Sounds and effects around the player, as the weathers name them: kinds of sounds that play now and then somewhere
//! around, and gusts of wind with particles. From `src/xrEngine/Environment_misc.cpp` (`CEnvAmbient`).
//!
//! A sound itself is an object of the engine, which makes it and takes it back. When something plays is in
//! `game_around.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use core::cell::RefCell;
use core::ffi::{c_void, CStr};
use std::ffi::CString;
use std::rc::Rc;

use crate::configs;
use crate::game_sound::{item, item_count};
use crate::math::random::Shared;
use crate::weather_config::{read_channel, read_effect, read_periods, Channel, Config, Effect, Section};

/// Names in the lists of the files are cut off there: `string_path`.
const NAME_SIZE: usize = 520;

/// A sound of the engine: `ref_sound`
pub struct Sound {
    pub address: *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
}

impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: the engine made it, and nobody else has it.
        unsafe { (self.free)(self.address) }
    }
}

/// Sounds of which one plays now and then: `SSndChannel`
pub struct Sounds {
    pub name: CString,
    pub numbers: Channel,
    pub sounds: Vec<Sound>,
}

impl Sounds {
    pub fn pick(&self, random: &Shared) -> *mut c_void {
        let which = random.rand_i_range(0, self.sounds.len() as i32);
        self.sounds.get(which as usize).map_or(core::ptr::null_mut(), |s| s.address)
    }

    /// How long nothing plays, in milliseconds: before the first sound, or after one
    pub fn silence(&self, first: bool, random: &Shared) -> u32 {
        let [a, b, c, d] = self.numbers.period;
        let (least, most) = if first { (a, b) } else { (c, d) };
        if least < most { random.rand_i_range(least, most) as u32 } else { 0 }
    }

    pub fn distance(&self, random: &Shared) -> f32 {
        let [least, most] = self.numbers.distance;
        if least < most { random.rand_f_range(least, most) } else { 0.0 }
    }
}

/// A gust of wind with particles, and maybe a sound: `SEffect`
pub struct Happening {
    pub numbers: Effect,
    pub particles: CString,
    pub sound: Option<Sound>,
}

#[derive(Default)]
pub struct Contents {
    pub file: CString,
    pub sounds: Vec<Sounds>,
    pub effects: Vec<Happening>,
    /// Between two effects, in milliseconds
    pub periods: [i32; 2],
}

impl Contents {
    pub fn pick_effect(&self, random: &Shared) -> Option<&Happening> {
        self.effects.get(random.rand_i_range(0, self.effects.len() as i32) as usize)
    }

    pub fn effect_silence(&self, random: &Shared) -> u32 {
        random.rand_i_range(self.periods[0], self.periods[1]) as u32
    }
}

/// Everything of one name: `CEnvAmbient`
pub struct Ambient {
    pub name: CString,
    /// Replaced as a whole when a level has its own. Who plays from it keeps it, also while a script reloads the weather.
    contents: RefCell<Rc<Contents>>,
}

impl Ambient {
    pub fn new(name: CString, contents: Contents) -> Ambient {
        Ambient { name, contents: RefCell::new(Rc::new(contents)) }
    }

    pub fn contents(&self) -> Rc<Contents> {
        self.contents.borrow().clone()
    }
}

/// What a config of sounds and effects around the player is read with
pub(crate) struct Reader<'a> {
    pub sound: &'a dyn Fn(&CStr) -> Sound,
    pub sounds: &'a Config,
    pub effects: &'a Config,
}

impl Reader<'_> {
    /// Stops the game if a section cannot be used
    fn must(&self, good: bool, what: &str, section: &CStr) {
        if !good {
            configs::stop(&[what.as_bytes(), b": ", section.to_bytes()].concat());
        }
    }

    /// `SSndChannel::load`
    fn sounds(&self, name: CString) -> Sounds {
        let from = Section::new(self.sounds, &name);
        let numbers = read_channel(&from);
        let ([least, most], [a, b, c, d]) = (numbers.distance, numbers.period);
        self.must(a <= b && c <= d, "m_sound_period.x <= m_sound_period.y && m_sound_period.z <= m_sound_period.w", &name);
        self.must(most > least, "m_sound_dist.y > m_sound_dist.x", &name);
        let list = from.text(c"sounds");
        self.must(item_count(list) != 0, "sounds empty", &name);
        let sounds = items(list).map(|name| (self.sound)(&c_text(name))).collect();
        Sounds { name, numbers, sounds }
    }

    /// `create_effect`
    fn effect(&self, name: &CStr) -> Happening {
        let from = Section::new(self.effects, name);
        let particles = from.text(c"particles");
        let sound = from.ask_name(c"sound", false).map(self.sound);
        Happening { particles: c_text(particles), sound, numbers: read_effect(&from) }
    }

    /// `CEnvAmbient::load`: reads everything of this name anew.
    pub fn read(&self, ambient: &Ambient, file: &CStr, own: &Config) {
        let from = Section::new(own, &ambient.name);
        let sounds: Vec<_> = items(from.text(c"sound_channels")).map(|name| self.sounds(c_text(name))).collect();
        let periods = read_periods(&from);
        let effects: Vec<_> = items(from.text(c"effects")).map(|name| self.effect(&c_text(name))).collect();
        self.must(!sounds.is_empty() || !effects.is_empty(), "!m_sound_channels.empty() || !m_effects.empty()", from.name());
        ambient.contents.replace(Rc::new(Contents { file: file.into(), sounds, effects, periods }));
    }
}

fn c_text(text: &[u8]) -> CString {
    CString::new(text).unwrap_or_default()
}

fn items(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    (0..item_count(list)).map(move |i| item(list, i, NAME_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_choice_draws_no_number() {
        let sounds = Sounds { name: CString::default(), numbers: Channel { distance: [2.0, 2.0], period: [5, 5, 7, 8] }, sounds: Vec::new() };
        let random = Shared::new(1);
        assert_eq!((sounds.silence(true, &random), sounds.distance(&random), random.state()), (0, 0.0, 1));
        assert_eq!(sounds.silence(false, &random), 7);
        assert_ne!(random.state(), 1);
        assert!(sounds.pick(&random).is_null());
    }
}

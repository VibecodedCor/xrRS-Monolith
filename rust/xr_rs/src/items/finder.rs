//! What something finds nearby (`CDetectList`): artefacts for a detector, anomalies for the best detector and for the player.
//! What a detector makes of it is in [`super::gadget`], the rules are in [`crate::anomalies::detectors`].

use crate::anomalies::artefact;
use crate::anomalies::detectors::{knows, Beep};
use crate::area;
use crate::engine_device::data;
use crate::game_sound::calls::Who;
use crate::game_sound::ffi::xr_rs_hand_sounds_volume;
use crate::game_sound::weapon::{Item, Request};
use crate::math::{Matrix, Vec3, PI};
use crate::mutants::settings::needed;
use crate::object::Object;
use crate::object_lists;
use crate::senses::{Touch, Touching};
use crate::weather_config::Section;
use crate::zones::anomaly_of;
use core::cell::RefCell;
use core::ffi::{c_void, CStr};
use std::collections::HashMap;
use std::ffi::CString;

/// Something in range
#[derive(Clone, Copy)]
pub struct Found {
    pub object: *mut c_void,
    pub kind: u32,
    /// Since the last beep, and seconds between two
    pub time: f32,
    pub period: f32,
}

/// The kinds of things that something finds, and those in range, in the order of their addresses
#[derive(Default)]
struct Finder {
    kinds: HashMap<CString, u32>,
    /// Seconds between two beeps, near and far
    periods: Vec<[f32; 2]>,
    /// The kind of each line of the config
    lines: Vec<u32>,
    found: Vec<Found>,
}

impl Finder {
    /// `load`
    fn read(&mut self, from: &Section, prefix: &CStr) {
        self.lines.clear();
        let key = |what: &str| {
            let name = [prefix.to_bytes(), what.as_bytes()].concat();
            CString::new(name).unwrap_or_default()
        };
        for line in 1.. {
            let Some(section) = from.ask_text(&key(&format!("_class_{line}")), false) else { break };
            let next = self.periods.len() as u32;
            let kind = *self.kinds.entry(section.into()).or_insert(next);
            if kind == next {
                self.periods.push([0.0; 2]);
            }
            self.periods[kind as usize] = needed(from, &key(&format!("_freq_{line}")));
            self.lines.push(kind);
        }
    }

    fn kinds(&self) -> u32 {
        self.periods.len() as u32
    }

    fn kind_of(&self, section: &CStr) -> Option<u32> {
        self.kinds.get(section).copied()
    }

    /// Seconds between two beeps, near and far
    fn period(&self, kind: u32) -> [f32; 2] {
        self.periods[kind as usize]
    }

    /// `feel_touch_new`
    fn find(&mut self, object: *mut c_void, kind: u32) {
        match self.found.binary_search_by_key(&object, |f| f.object) {
            Ok(at) => (self.found[at].time, self.found[at].kind) = (0.0, kind),
            Err(at) => self.found.insert(at, Found { object, kind, time: 0.0, period: 0.0 }),
        }
    }

    /// `feel_touch_delete`
    fn lose(&mut self, object: *mut c_void) {
        self.found.retain(|f| f.object != object);
    }
}

/// An artefact in range, looked at
pub struct Artefact {
    pub at: Vec3,
    pub rank: i32,
    /// Someone has it.
    pub carried: bool,
    /// It is not seen until somebody finds it.
    pub can_hide: bool,
}

/// `SOUND_TYPE_ITEM`
const OF_ITEM: i32 = 0x4000_0000;

/// `CDetectList`: all that is in range now, and how each kind sounds. The things are those of the game, which tells when one
/// of them is gone.
pub struct Finds {
    /// The best artefacts that it knows. None: it looks for anomalies
    best: Option<i32>,
    touched: Touching,
    finder: RefCell<Finder>,
    sounds: RefCell<Vec<Item>>,
}

impl Finds {
    pub fn new(best: Option<i32>) -> Box<Finds> {
        unsafe extern "C-unwind" fn is_gone(finds: *mut c_void, thing: usize) {
            let finds = &*finds.cast::<Finds>();
            finds.touched.forget(&mut Feels { finds, at: Vec3::ZERO, range: 0.0 }, thing as *mut c_void);
        }
        let new = Box::new(Finds { best, touched: Touching::default(), finder: RefCell::default(), sounds: RefCell::default() });
        object_lists::listen(false, (&raw const *new).cast_mut().cast(), is_gone);
        new
    }

    /// `load`
    pub fn read(&self, from: &Section, prefix: &CStr) {
        let mut finder = self.finder.borrow_mut();
        finder.read(from, prefix);
        let mut sounds = self.sounds.borrow_mut();
        sounds.resize_with(finder.kinds() as usize, Item::default);
        for (i, &kind) in finder.lines.iter().enumerate() {
            let line = [prefix.to_bytes(), format!("_sound_{}_", i + 1).as_bytes()].concat();
            sounds[kind as usize].load(from.name(), &CString::new(line).unwrap_or_default(), OF_ITEM);
        }
    }

    fn kind_of(&self, thing: *mut c_void) -> Option<u32> {
        self.finder.borrow().kind_of(object(thing).section().c_str().unwrap_or_default())
    }

    /// `feel_touch_contact`: whether it finds such a thing
    fn takes(&self, thing: *mut c_void) -> bool {
        self.kind_of(thing).is_some()
            && match self.best {
                Some(best) => knows(best, self.artefact(thing).rank),
                None => anomaly_of(object(thing)).is_none_or(|zone| unsafe { (*zone).is_on() }),
            }
    }

    fn find(&self, thing: *mut c_void) {
        if let Some(kind) = self.kind_of(thing) {
            self.finder.borrow_mut().find(thing, kind);
        }
    }

    fn lose(&self, thing: *mut c_void) {
        self.finder.borrow_mut().lose(thing);
    }

    /// `feel_touch_update`
    pub fn look_around(&self, at: &Vec3, range: f32) {
        // SAFETY: the engine's data stay where they are.
        let now = unsafe { (*data()).time.global_ms };
        self.touched.update(&mut Feels { finds: self, at: *at, range }, now);
    }

    pub fn clear(&self) {
        self.finder.borrow_mut().found.clear();
        self.touched.clear();
    }

    pub fn thing(&self, which: usize) -> Option<*mut c_void> {
        self.finder.borrow().found.get(which).map(|found| found.object)
    }

    /// One after the other, in the order of their addresses
    pub fn things(&self) -> impl Iterator<Item = *mut c_void> + '_ {
        (0..).map_while(|which| self.thing(which))
    }

    pub fn artefact(&self, thing: *mut c_void) -> Artefact {
        // SAFETY: whatever is gone is forgotten at once.
        let (at, rank, carried, can_hide) = unsafe { artefact::seen(object(thing)) };
        Artefact { at, rank, carried, can_hide }
    }

    /// Counts the time to the next beep of the one that is `distance` away.
    pub fn beep(&self, which: usize, distance: f32, range: f32, passed: f32) -> Beep {
        let mut finder = self.finder.borrow_mut();
        let Found { kind, time, .. } = finder.found[which];
        let [near, far] = finder.period(kind);
        let mut beep = Beep { distance, range, near, far, passed, time, ..Beep::default() };
        beep.decide();
        let found = &mut finder.found[which];
        (found.time, found.period) = (beep.time, beep.period);
        beep
    }

    /// It is heard as a sound of `who`, or of nobody.
    pub fn play(&self, kind: u32, who: *mut c_void) {
        let hand_volume = xr_rs_hand_sounds_volume(false);
        let request = Request { place: Vec3::ZERO, who: Who(who), in_hand: 1, looped: 0, index: 255, hand_volume, volume: 1.0, pitch: 1.0, delay: 1.0 };
        self.sounds.borrow_mut()[kind as usize].play(&request);
    }

    pub fn set_pitch(&self, kind: u32, pitch: f32) {
        self.sounds.borrow()[kind as usize].set_pitch(pitch);
    }

    /// One of those in range, until something else is found or lost
    pub fn found(&self, which: usize) -> Option<Found> {
        self.finder.borrow().found.get(which).copied()
    }
    pub fn set_time(&self, which: usize, time: f32, period: f32) {
        if let Some(found) = self.finder.borrow_mut().found.get_mut(which) {
            (found.time, found.period) = (time, period);
        }
    }
    /// Seconds between two beeps, near and far
    pub fn period(&self, kind: u32) -> [f32; 2] {
        self.finder.borrow().period(kind)
    }
    pub fn kind(&self, which: usize) -> u32 {
        self.finder.borrow().found[which].kind
    }
}

impl Drop for Finds {
    fn drop(&mut self) {
        self.sounds.get_mut().iter_mut().for_each(|sound| sound.destroy());
        object_lists::listen_no_more(false, (&raw mut *self).cast());
    }
}

/// What it finds at the moment
struct Feels<'a> {
    finds: &'a Finds,
    at: Vec3,
    range: f32,
}

impl Touch for Feels<'_> {
    fn gather(&mut self) {
        let near: Vec<_> = area::touching(self.at, self.range).into_iter().map(Object::address).collect();
        self.finds.touched.set_near(&near);
    }
    fn destroyed(&mut self, thing: *mut c_void) -> bool {
        Object::new(thing).is_none_or(Object::goes)
    }
    fn contact(&mut self, thing: *mut c_void) -> bool {
        self.finds.takes(thing)
    }
    fn begin(&mut self, thing: *mut c_void) {
        self.finds.find(thing);
    }
    fn end(&mut self, thing: *mut c_void) {
        self.finds.lose(thing);
    }
}

fn object(thing: *mut c_void) -> Object {
    Object::new(thing).expect("something that was found")
}

/// Where the screen of the elite detector is on it: `CUIArtefactDetectorElite::construct`
pub fn screen_place(from: &Section) -> Matrix {
    let vector = |key| {
        let [x, y, z]: [f32; 3] = needed(from, key);
        Vec3::new(x, y, z)
    };
    let (at, turn) = (vector(c"ui_p"), vector(c"ui_r").mul(PI / 180.0));
    Matrix { c: at, ..Matrix::from_hpb(turn.x, turn.y, turn.z) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_are_kept_in_order_and_begin_anew() {
        let mut finder = Finder { periods: vec![[0.1, 1.0]], ..Finder::default() };
        for address in [24usize, 8, 16] {
            finder.find(address as *mut c_void, 0);
        }
        assert_eq!(finder.found.iter().map(|f| f.object.addr()).collect::<Vec<_>>(), [8, 16, 24]);
        finder.found[1].time = 0.3;
        finder.find(16 as *mut c_void, 0);
        assert_eq!(finder.found[1].time, 0.0);
        finder.lose(16 as *mut c_void);
        assert_eq!(finder.found.len(), 2);
    }
}

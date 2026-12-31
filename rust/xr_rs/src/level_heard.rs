//! What people and mutants hear in a level: how loud a sound is for those who listen, and who has heard what until the end of the frame.
//! Sounds may start while others are told. Port of parts of `src/xrEngine/IGame_Level.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_cpp::the;
use crate::engine_device::data;
use crate::object::{Kind, Object};
use crate::{area, common_npc};
use crate::math::{Vec3, EPS_S};
#[cfg(windows)]
use crate::sound::engine::game::{self as sound, SoundData};
use core::ffi::c_void;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `STYPE_REACTTOSOUND`
const LISTENS: u32 = 1 << 4;

/// What somebody hears of a sound that plays
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Heard {
    /// The object that makes it, or null
    pub whose: *mut c_void,
    pub kind: u32,
    pub is_speech: bool,
    pub is_2d: bool,
    pub place: Vec3,
}

/// Without Windows nothing is heard.
#[cfg(not(windows))]
mod sound {
    use super::*;
    pub enum SoundData {}
    impl SoundData {
        pub unsafe fn hold(_: *mut SoundData) {}
        pub unsafe fn let_go(_: *mut SoundData) {}
    }
    pub type OnHeard = unsafe extern "C-unwind" fn(sound: *mut SoundData, range: f32);
    pub fn connect_level(_: Option<OnHeard>) {}
    pub unsafe fn sounding(_: *mut SoundData) -> Option<Sounding> {
        None
    }
    pub unsafe fn noticed_of(_: *mut SoundData) -> Option<Heard> {
        None
    }
    pub fn listener() -> Vec3 {
        Vec3::ZERO
    }
    pub fn occlusion_to(_: Vec3, _: Vec3) -> f32 {
        1.0
    }
}
#[cfg(not(windows))]
use sound::SoundData;

/// How far a sound is heard, at most
fn heard_within(range: f32, max_ai_distance: f32) -> f32 {
    let range = if range < 0.1 {
        0.1
    } else if range > 500.0 {
        500.0
    } else {
        range
    };
    // std::min: a NaN there leaves the range
    if max_ai_distance < range {
        max_ai_distance
    } else {
        range
    }
}

/// How loud a sound is for a listener at `place`, if nothing is in between. 0 if it is too far.
fn power(sound: Vec3, place: Vec3, max_ai_distance: f32, volume: f32) -> f32 {
    let dist = sound.distance_to(place);
    if dist > max_ai_distance {
        return 0.0;
    }
    (1.0 - dist / max_ai_distance) * volume
}

/// Is it loud enough to be noticed?
fn noticed(power: f32) -> bool {
    power > EPS_S
}

/// A sound that plays
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Sounding {
    pub place: Vec3,
    /// Is `place` seen from the listener?
    pub is_2d: bool,
    pub max_ai_distance: f32,
    pub volume: f32,
}

struct Event {
    ear: Object,
    sound: *mut SoundData,
    power: f32,
}
// SAFETY: they are held, and used by one thread at a time.
unsafe impl Send for Event {}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
fn events() -> MutexGuard<'static, Vec<Event>> {
    EVENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A sound on its way to those around it
struct Asking {
    sound: *mut SoundData,
    playing: Sounding,
}

unsafe fn reaches(to: &Asking, ear: Object, place: &Vec3) {
    let now = &to.playing;
    let mut power = power(now.place, *place, now.max_ai_distance, now.volume);
    if !noticed(power) {
        return;
    }
    power *= sound::occlusion_to(*place, now.place);
    if noticed(power) {
        SoundData::hold(to.sound);
        events().push(Event { ear, sound: to.sound, power });
    }
}

/// `_sound_event`: the sound engine tells of a sound.
unsafe extern "C-unwind" fn sounds(sound: *mut SoundData, range: f32) {
    if !crate::the_level::is_there() || *the().was_loaded == 0 {
        return;
    }
    let Some(mut playing) = sound::sounding(sound) else { return };
    if playing.is_2d {
        playing.place = playing.place.add(sound::listener());
    }
    let (place, size) = (playing.place, heard_within(range, playing.max_ai_distance));
    let mut found = Vec::new();
    if let Some(things) = area::things() {
        things.in_box(LISTENS, place, Vec3::splat(size), &mut found);
    }
    let asking = Asking { sound, playing };
    for thing in found {
        // The player, people and mutants have ears.
        let ear = Object::new(thing.object()).filter(|who| who.is(Kind::Actor) || who.is(Kind::CustomMonster));
        if let Some(ear) = ear.filter(|ear| !ear.goes()) {
            reaches(&asking, ear, &thing.body().sphere.p);
        }
    }
}

/// Sounds are muffled by the level, and are heard there.
pub(crate) fn connect(is_there: bool) {
    sound::connect_level(is_there.then_some(sounds));
}

/// `SoundEvent_Dispatch`: the last one first
pub(crate) fn tell() {
    loop {
        let Some(Event { ear, sound, power }) = events().pop() else { return };
        unsafe {
            if let Some(now) = sound::noticed_of(sound) {
                let place = if now.is_2d { (*data()).numbers.position } else { now.place };
                common_npc::hears(ear, now.whose, now.kind, now.is_speech, place, power);
            }
            SoundData::let_go(sound);
        }
    }
}

fn drop_all(which: impl Fn(&Event) -> bool) {
    let gone: Vec<Event> = events().extract_if(.., |e| which(e)).collect();
    for e in gone {
        unsafe { SoundData::let_go(e.sound) };
    }
}
/// All that this one has heard
pub(crate) fn forget(ear: Object) {
    drop_all(|e| e.ear == ear);
}
pub(crate) fn forget_all() {
    drop_all(|_| true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_loud() {
        assert_eq!(heard_within(0.0, 50.0), 0.1);
        assert_eq!(heard_within(1000.0, 50.0), 50.0);
        let o = Vec3::new(0.0, 0.0, 0.0);
        assert_eq!(power(o, Vec3::new(0.0, 3.0, 4.0), 10.0, 0.5), 0.25);
        assert_eq!(power(o, Vec3::new(0.0, 30.0, 40.0), 10.0, 0.5), 0.0);
        assert!(!noticed(0.0));
    }
}

//! What stands for [`game`](super::game) in a test program: there is no sound.

use super::super::emitter::Emitter;
use super::sounds::{Change, Once, Stats};
use crate::math::Vec3;
use crate::text_and_console::settings::Choice;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};

pub unsafe fn sound_create(_stage: i32) {}
pub unsafe fn sound_destroy() {}
pub unsafe fn sound_restart() {}
pub unsafe fn sound_frame(_at: *const Vec3, _dir: *const Vec3, _up: *const Vec3) {}
pub(crate) fn counts() -> Stats {
    Stats::default()
}
pub static mut VOLUME_OF_EFFECTS: f32 = 1.0;
pub static mut VOLUME_OF_MUSIC: f32 = 1.0;
pub(crate) fn loudness() -> Option<[f32; 3]> {
    None
}
pub(crate) fn forget_object(_who: *mut c_void) {}
pub(crate) fn set_volume(_all: f32) {}
pub(crate) fn pause_all(_on: bool) -> Option<i32> {
    None
}
pub(crate) fn devices() -> *const Choice {
    null()
}
pub(crate) unsafe fn chosen_device() -> *const c_char {
    null()
}
pub(crate) unsafe fn choose_device(_name: &CStr) {}

pub(crate) unsafe fn volume_of_effects() -> f32 {
    1.0
}
pub(crate) unsafe fn set_volume_of_effects(_: f32) {}
// ---- sounds: all of them are null ----

pub struct SoundData;
impl SoundData {
    pub(crate) unsafe fn let_go(_me: *mut SoundData) {}
}
pub(crate) unsafe fn made(_name: *const c_char, _sound_type: c_int, _game_type: c_int) -> *mut SoundData {
    null_mut()
}
pub(crate) unsafe fn said(_sample: *mut SoundData, _who: *mut c_void, _is_speech: bool) -> *mut SoundData {
    null_mut()
}
pub(crate) unsafe fn file_of<'a>(_sound: *mut SoundData) -> Option<&'a CStr> {
    None
}
pub(crate) unsafe fn is_playing(_sound: *mut SoundData) -> bool {
    false
}
pub(crate) unsafe fn time_of(_sound: *mut SoundData) -> u32 {
    0
}
pub(crate) unsafe fn length(_sound: *mut SoundData) -> f32 {
    0.0
}
pub(crate) unsafe fn change_of(_sound: *mut SoundData, _how: Change) {}
pub(crate) unsafe fn play_by(_sound: *mut SoundData, _object: *mut c_void, _flags: u32, _delay: f32, _at: Option<Vec3>) {}

/// `psSpeedOfSound`
pub static mut SPEED: f32 = 1.0;
pub(crate) unsafe fn play_once(_sound: *mut SoundData, _object: *mut c_void, _flags: u32, _delay: f32, _how: Once) {}
pub(crate) unsafe fn playing(_sound: *mut SoundData) -> *mut Emitter {
    null_mut()
}
pub unsafe fn emitter_params(_: *mut Emitter) -> *const c_void {
    null()
}
pub unsafe fn sound_end(_: *mut *mut SoundData) {}
pub unsafe fn sound_attach_tail(_: *mut *mut SoundData, _name: *const c_char) {}
pub unsafe fn sound_set_ai_range(_game_type: c_int, _min: f32, _max: f32) {}
pub unsafe fn sound_clear_ai_ranges() {}

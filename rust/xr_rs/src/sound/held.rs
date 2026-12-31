//! `ref_sound`: a sound that somebody in Rust keeps, or a list of C++ that Rust fills

use crate::math::Vec3;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// For the AI: what the file says itself, or nothing (`sg_SourceType`, `sg_Undefined`)
pub const AS_THE_FILE_SAYS: i32 = -1;
pub const NOT_FOR_AI: i32 = 0;

const LOOPED: u32 = 1 << 0;

/// A `ref_sound`. Null data: the game has no sound, or it is of no file. Whoever ends it stops it.
#[repr(transparent)]
pub struct Held(*mut c_void);

// SAFETY: the sound engine may be asked by any thread.
unsafe impl Send for Held {}
unsafe impl Sync for Held {}

/// Heard once, at a place, by nobody in particular
pub struct Once {
    pub at: Vec3,
    pub delay: f32,
    pub volume: Option<f32>,
    pub range: [f32; 2],
}

impl Held {
    pub fn nothing() -> Held {
        Held(null_mut())
    }

    /// An effect
    pub fn new(name: &CStr, game_type: i32) -> Held {
        let mut new = Held::nothing();
        if !name.is_empty() {
            it::make(&mut new.0, name, game_type);
        }
        new
    }

    /// The same once more, so that it can be stopped alone
    pub fn like(other: &Held) -> Held {
        let mut new = Held::nothing();
        it::copy(&mut new.0, other.0, AS_THE_FILE_SAYS);
        new
    }

    /// The name of its file, without the ending
    pub fn name(&self) -> &CStr {
        it::name(self.0).unwrap_or_default()
    }

    pub fn play_once(&self, how: &Once) {
        it::once(self.0, how);
    }

    /// The same as loud as said and as far as its file says
    pub fn play_loud(&self, at: &Vec3, volume: f32) {
        it::loud(self.0, at, volume);
    }

    /// Of an object, at a place
    pub fn play_by_at(&self, who: *mut c_void, at: &Vec3) {
        it::by_at(self.0, who, at);
    }

    /// Plays all the time, from there, until it is stopped
    pub fn play_looped(&mut self, at: Vec3, range: [f32; 2]) {
        it::play(&mut self.0, LOOPED);
        it::move_to(self.0, at, range);
    }

    pub fn is_playing(&self) -> bool {
        it::is_playing(self.0)
    }

    pub fn set_volume(&self, volume: f32) {
        it::set_volume(self.0, volume);
    }

    pub fn stop(&self) {
        it::stop(self.0);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        it::end(&mut self.0);
    }
}

#[cfg(windows)]
mod it {
    use super::Once;
    use crate::math::Vec3;
    use crate::sound::engine::game;
    use core::ffi::{c_void, CStr};
    use core::ptr::{null, null_mut};

    const EFFECT: i32 = 0;

    pub fn make(to: &mut *mut c_void, name: &CStr, game_type: i32) {
        // SAFETY: here and below: the data is that of a sound, or null, and stays as long as `Held`.
        unsafe { game::sound_new((&raw mut *to).cast(), name.as_ptr(), EFFECT, game_type) }
    }
    pub fn name<'a>(data: *mut c_void) -> Option<&'a CStr> {
        unsafe { game::name_of(data.cast()) }
    }
    pub fn once(data: *mut c_void, how: &Once) {
        let mut sound = data.cast();
        let volume = how.volume.as_ref().map_or(null(), |v| &raw const *v);
        unsafe { game::sound_play_once(&mut sound, null_mut(), 0, how.delay, &how.at, volume, null(), &how.range) }
    }
    pub fn copy(to: &mut *mut c_void, from: *mut c_void, game_type: i32) {
        if !from.is_null() {
            unsafe { game::sound_clone((&raw mut *to).cast(), &from.cast(), EFFECT, game_type) }
        }
    }
    pub fn loud(data: *mut c_void, at: &Vec3, volume: f32) {
        unsafe { game::sound_play_once(&mut data.cast(), null_mut(), 0, 0.0, at, &volume, null(), null()) }
    }
    pub fn by_at(data: *mut c_void, who: *mut c_void, at: &Vec3) {
        unsafe { game::sound_play_at(&mut data.cast(), who, at, 0, 0.0) }
    }
    pub fn play(data: &mut *mut c_void, flags: u32) {
        unsafe { game::sound_play((&raw mut *data).cast(), null_mut(), flags, 0.0) }
    }
    fn playing(data: *mut c_void) -> *mut crate::sound::emitter::Emitter {
        unsafe { game::playing(data.cast()) }
    }
    pub fn is_playing(data: *mut c_void) -> bool {
        !playing(data).is_null()
    }
    pub fn move_to(data: *mut c_void, at: Vec3, [least, most]: [f32; 2]) {
        let it = playing(data);
        if !it.is_null() {
            unsafe {
                game::emitter_position(it, &at);
                game::emitter_range(it, least, most);
            }
        }
    }
    pub fn set_volume(data: *mut c_void, volume: f32) {
        let it = playing(data);
        if !it.is_null() {
            unsafe { game::emitter_volume(it, volume) }
        }
    }
    pub fn stop(data: *mut c_void) {
        let it = playing(data);
        if !it.is_null() {
            unsafe { game::emitter_stop(it, 0) }
        }
    }
    pub fn end(data: &mut *mut c_void) {
        if !data.is_null() {
            unsafe { game::sound_end((&raw mut *data).cast()) }
        }
    }
}

/// A test program has no sound.
#[cfg(not(windows))]
mod it {
    use super::Once;
    use crate::math::Vec3;
    use core::ffi::{c_void, CStr};

    pub fn make(_: &mut *mut c_void, _: &CStr, _: i32) {}
    pub fn name<'a>(_: *mut c_void) -> Option<&'a CStr> {
        None
    }
    pub fn once(_: *mut c_void, _: &Once) {}
    pub fn copy(_: &mut *mut c_void, _: *mut c_void, _: i32) {}
    pub fn loud(_: *mut c_void, _: &Vec3, _: f32) {}
    pub fn by_at(_: *mut c_void, _: *mut c_void, _: &Vec3) {}
    pub fn play(_: &mut *mut c_void, _: u32) {}
    pub fn is_playing(_: *mut c_void) -> bool {
        false
    }
    pub fn move_to(_: *mut c_void, _: Vec3, _: [f32; 2]) {}
    pub fn set_volume(_: *mut c_void, _: f32) {}
    pub fn stop(_: *mut c_void) {}
    pub fn end(_: &mut *mut c_void) {}
}

//! What the sound engine asks the rest of the engine: files, settings, the log, what a sound plays next, and to stop
//! the game.

use super::sounds::Owner;
use crate::math::Vec3;
use core::ffi::{c_char, c_int, c_void, CStr};
use std::ffi::CString;

/// Size of a `string_path`.
pub const PATH_BYTES: usize = 520;

/// `XrRsSndHost`. The functions may be called from any thread. They do not throw: the C++ keeps what is thrown
/// until Rust has returned.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
    /// `debug`: only if the game was started for that.
    pub(super) log: unsafe extern "C" fn(text: *const c_char, debug: c_int),
    /// Stops the game with a message. It may return, and then the call that led here has to end soon.
    pub(super) stop: unsafe extern "C" fn(why: *const c_char, what: *const c_char),
    /// The name of the output device in the settings. It stays until `set_device`.
    pub(super) device: unsafe extern "C" fn() -> *const c_char,
    pub(super) set_device: unsafe extern "C" fn(name: *const c_char),
    /// What there is to choose from.
    pub(super) set_devices: unsafe extern "C" fn(names: *const *const c_char, count: u32),
    /// From UTF-8 to the characters of the game.
    pub(super) ansi: unsafe extern "C" fn(utf8: *const c_char, out: *mut c_char, size: u32),
    /// Changes the setting for the number of voices.
    pub(super) set_voices: unsafe extern "C" fn(count: u32),
    /// Seconds since the clock was started.
    pub(super) now: unsafe extern "C" fn() -> f32,
    pub(super) start_clock: unsafe extern "C" fn(),
    /// One more user of what the game knows about a sound.
    pub(super) hold: unsafe extern "C" fn(owner: *mut Owner),
    /// One less. The last one deletes it, and that can lead back to the sound engine.
    pub(super) let_go: unsafe extern "C" fn(owner: *mut Owner),
    /// The AI can hear a sound so far. It may do anything with the sound engine then.
    pub(super) tell: unsafe extern "C" fn(handler: *const c_void, owner: *mut Owner, range: f32),
    /// The nearest triangle of the level's own geometry: 1 and its corners, or 0. Asked by one thread at a time.
    pub(super) nearest: unsafe extern "C" fn(level: *const c_void, start: *const Vec3, dir: *const Vec3, range: f32, tri: *mut [Vec3; 3]) -> c_int,
}

#[cfg(test)]
impl Host {
    /// Without any files. Tests put their own functions in.
    pub const TEST: Host = {
        unsafe extern "C" fn log(_: *const c_char, _: c_int) {}
        unsafe extern "C" fn stop(_: *const c_char, _: *const c_char) {}
        unsafe extern "C" fn device() -> *const c_char {
            c"".as_ptr()
        }
        unsafe extern "C" fn set_device(_: *const c_char) {}
        unsafe extern "C" fn set_devices(_: *const *const c_char, _: u32) {}
        unsafe extern "C" fn ansi(_: *const c_char, _: *mut c_char, _: u32) {}
        unsafe extern "C" fn set_voices(_: u32) {}
        unsafe extern "C" fn now() -> f32 {
            0.0
        }
        unsafe extern "C" fn start_clock() {}
        unsafe extern "C" fn hold(_: *mut Owner) {}
        unsafe extern "C" fn let_go(_: *mut Owner) {}
        unsafe extern "C" fn tell(_: *const c_void, _: *mut Owner, _: f32) {}
        unsafe extern "C" fn nearest(_: *const c_void, _: *const Vec3, _: *const Vec3, _: f32, _: *mut [Vec3; 3]) -> c_int {
            0
        }
        #[rustfmt::skip]
        let host = Host {
            log, stop, device, set_device, set_devices, ansi, set_voices,
            now, start_clock, hold, let_go, tell, nearest,
        };
        host
    };
}

/// With a final zero, for C.
fn c_text(text: &[u8]) -> Vec<u8> {
    [text, b"\0"].concat()
}

// SAFETY, for all of these: whoever makes a `Host` promises functions that do what is said above.
impl Host {
    pub fn log(&self, text: &[&[u8]]) {
        unsafe { (self.log)(c_text(&text.concat()).as_ptr().cast(), 0) }
    }

    pub fn debug_log(&self, text: &[&[u8]]) {
        unsafe { (self.log)(c_text(&text.concat()).as_ptr().cast(), 1) }
    }

    pub fn stop(&self, why: &CStr, what: &[u8]) {
        unsafe { (self.stop)(why.as_ptr(), c_text(what).as_ptr().cast()) }
    }

    pub fn device(&self) -> CString {
        unsafe { CStr::from_ptr((self.device)()).to_owned() }
    }

    pub fn set_device(&self, name: &CStr) {
        unsafe { (self.set_device)(name.as_ptr()) }
    }

    pub fn set_devices(&self, names: &[&CStr]) {
        let names: Vec<_> = names.iter().map(|n| n.as_ptr()).collect();
        unsafe { (self.set_devices)(names.as_ptr(), names.len() as u32) }
    }

    pub fn ansi(&self, utf8: &CStr) -> Vec<u8> {
        let mut out = [0 as c_char; PATH_BYTES];
        unsafe {
            (self.ansi)(utf8.as_ptr(), out.as_mut_ptr(), PATH_BYTES as u32);
            CStr::from_ptr(out.as_ptr()).to_bytes().to_vec()
        }
    }

    pub fn set_voices(&self, count: u32) {
        unsafe { (self.set_voices)(count) }
    }

    pub fn now(&self) -> f32 {
        unsafe { (self.now)() }
    }

    pub fn start_clock(&self) {
        unsafe { (self.start_clock)() }
    }

    /// # Safety
    /// For this and the next two: `owner` is alive.
    pub unsafe fn hold(&self, owner: *mut Owner) {
        (self.hold)(owner)
    }

    /// # Safety
    /// Also: nothing of the sound engine is locked, and whoever lets go has held it.
    pub unsafe fn let_go(&self, owner: *mut Owner) {
        (self.let_go)(owner)
    }

    /// # Safety
    /// Also: nothing of the sound engine is locked.
    pub unsafe fn tell(&self, handler: *const c_void, owner: *mut Owner, range: f32) {
        (self.tell)(handler, owner, range)
    }

    /// # Safety
    /// `level` is a `CDB::MODEL` that is still there.
    pub unsafe fn nearest(&self, level: *const c_void, start: Vec3, dir: Vec3, range: f32) -> Option<[Vec3; 3]> {
        let mut tri = [Vec3::ZERO; 3];
        ((self.nearest)(level, &start, &dir, range, &mut tri) != 0).then_some(tri)
    }
}

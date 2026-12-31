//! The keyboard and the clipboard for a line of text that is typed, in the console and in edit boxes ([`crate::line_edit`]).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_core::clipboard;
use crate::input::owner;
use crate::line_edit::World;
use crate::windows_api::{self as api, Handle};
use core::ffi::{c_char, CStr};
use core::slice::from_raw_parts_mut;

// What is held down, as `line_edit` has it
const SHIFT: u32 = 1 | 2;
const CTRL: u32 = 4 | 8;
const ALT: u32 = 16 | 32;
const RIGHT_ALT: u32 = 32;
const CAPS_LOCK: u32 = 64;

pub static KEYBOARD: World = World { is_down, lock, text, copy, paste, next_layout };

pub(crate) extern "C" fn is_down(key: i32) -> bool {
    owner::held(key)
}
extern "C" fn lock(caps: bool) -> bool {
    const VK_CAPITAL: i32 = 0x14;
    const VK_NUMLOCK: i32 = 0x90;
    let is_on = |key| unsafe { api::GetKeyState(key) } & 1 != 0;
    // Without Num Lock the numbers on the right move the cursor, as in other programs.
    if caps { is_on(VK_CAPITAL) } else { !is_on(VK_NUMLOCK) }
}
extern "C" fn text(key: i32, held: u32, to: *mut c_char, size: i32) -> bool {
    let bit = |bits: u32, value: u32| if held & bits != 0 { value } else { 0 };
    let held = bit(SHIFT, 1) | bit(CAPS_LOCK, 2) | bit(CTRL, 4) | bit(ALT, 8) | bit(RIGHT_ALT, 16);
    // SAFETY: the line has so much room.
    owner::type_key(key, held, unsafe { from_raw_parts_mut(to.cast(), size as usize) })
}
extern "C" fn copy(text: *const c_char) {
    // SAFETY: a text of the line
    clipboard::copy(unsafe { CStr::from_ptr(text) }.to_bytes());
}
extern "C" fn paste(to: *mut c_char, size: u32) {
    // SAFETY: as in `text`
    let to = unsafe { from_raw_parts_mut(to.cast::<u8>(), size as usize) };
    if let Some(found) = clipboard::paste(usize::MAX) {
        let len = found.len().min(to.len() - 1);
        to[..len].copy_from_slice(&found[..len]);
        to[len] = 0;
    }
}
extern "C" fn next_layout() {
    const HKL_NEXT: usize = 1;
    unsafe { api::ActivateKeyboardLayout(HKL_NEXT as Handle, 0) };
}

/// For edit boxes
pub fn keyboard() -> World {
    KEYBOARD
}

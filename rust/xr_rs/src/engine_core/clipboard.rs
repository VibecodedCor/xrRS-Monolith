//! `os_clipboard`

use super::crt::*;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;

const TEXT: u32 = 1;

/// Closed again when this is dropped. Without that no other program could use it.
struct Clipboard;

impl Clipboard {
    fn open() -> Option<Self> {
        (unsafe { OpenClipboard(null_mut()) } != 0).then_some(Clipboard)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

pub fn copy(text: &[u8]) {
    const MOVES_AND_IS_ZERO: u32 = 0x42;
    let Some(_open) = Clipboard::open() else { return };
    // SAFETY: Windows gives as much as it is asked for, and takes it back.
    unsafe {
        let memory = GlobalAlloc(MOVES_AND_IS_ZERO, text.len() + 1);
        if memory.is_null() {
            return;
        }
        let to = GlobalLock(memory).cast::<u8>();
        if !to.is_null() {
            core::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
        }
        GlobalUnlock(memory);
        EmptyClipboard();
        SetClipboardData(TEXT, memory);
    }
}

/// As much as there is room for in a line of so many letters. What cannot be shown becomes a space.
pub fn paste(most: usize) -> Option<Vec<u8>> {
    let _open = Clipboard::open()?;
    // SAFETY: a text on the clipboard ends with a zero.
    unsafe {
        let memory = GetClipboardData(TEXT);
        let from = if memory.is_null() { null_mut() } else { GlobalLock(memory) };
        if from.is_null() {
            return None;
        }
        let text = CStr::from_ptr(from.cast::<c_char>()).to_bytes().iter().take(most).map(|&c| if c < b' ' || c == 0x7f { b' ' } else { c }).collect();
        GlobalUnlock(memory);
        Some(text)
    }
}

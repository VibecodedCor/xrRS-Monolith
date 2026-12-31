//! The store of shared strings for C++, `str_container` and `shared_str`, and the small tools for texts: `strconcat`, `_GetItem`,
//! `timestamp` and the like. The store itself is [`crate::core_code::strings`]. It stays until the program ends, and
//! nobody counts who uses it.

use super::say::{local_time, say};
use crate::configs::{SharedStr, StrValue};
use crate::core_code::strings::Strings;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::{Acquire, Release}};

/// `str_container`
#[repr(C)]
pub struct Container {
    pub(super) strings: *const Strings,
}

/// Null before the engine starts and after its end
static CONTAINER: AtomicPtr<Container> = AtomicPtr::new(null_mut());

unsafe extern "C" fn make(place: *mut c_void, text: *mut c_char, hash: u64, len: u32) {
    // SAFETY: the store has room for it.
    unsafe { place.cast::<StrValue>().write(StrValue { spare: 0, text, hash, len }) }
}

pub(super) fn begin() {
    let strings = Box::leak(Box::new(Strings::new(size_of::<StrValue>(), make)));
    CONTAINER.store(Box::leak(Box::new(Container { strings })), Release);
}

/// From now on nobody makes a shared string. Those that there are stay.
pub(super) fn end() {
    CONTAINER.store(null_mut(), Release);
}

pub(crate) fn container() -> Option<&'static Container> {
    // SAFETY: it stays once it is there.
    unsafe { CONTAINER.load(Acquire).as_ref() }
}

/// `shared_str` in C++
#[repr(transparent)]
pub struct SharedText(pub(super) SharedStr);

impl SharedText {
    /// Null for `None`, and when there is no store
    pub fn set(&mut self, text: Option<&[u8]>) {
        self.0 = SharedStr::NULL;
        if let (Some(container), Some(text)) = (container(), text) {
            let text = text.split(|&c| c == 0).next().unwrap_or_default();
            // SAFETY: the store stays, and so do its entries.
            self.0.value = unsafe { (*container.strings).dock(text) }.cast();
        }
    }
}

/// Tells the log. How many strings there are, and the bytes of all
fn say_statistics(container: &Container) -> (u32, u64) {
    const SLOTS: f32 = (1 << 19) as f32;
    // SAFETY: the store stays.
    let stats = unsafe { &*container.strings }.stats();
    say(format!(
        "* [x-ray]: shared strings: pool blocks[{}], count[{}], load factor[{:.2}], max_collisions[{}]",
        stats.blocks,
        stats.count,
        stats.count as f32 / SLOTS,
        stats.longest
    ));
    (stats.count, stats.bytes)
}

/// How many strings there are, and the bytes of all. The log hears more.
pub(crate) fn economy() -> (u32, u64) {
    container().map_or((0, 0), say_statistics)
}
/// `dump_console`: every string
pub(crate) fn say_all() {
    let Some(container) = container() else { return };
    // SAFETY: the store stays, and so do its strings.
    unsafe { &*container.strings }.each(|entry, _| unsafe {
        let one = &*entry.cast::<StrValue>();
        let text = CStr::from_ptr(one.text).to_bytes();
        say([format!("len[{}] : ", text.len()).as_bytes(), text, b"\n"].concat());
    });
    say_statistics(container);
}

/// Before the game ends without memory
pub(crate) fn say_economy() {
    if let Some(container) = container() {
        let (count, bytes) = say_statistics(container);
        say(format!("* [x-ray]: strings: memory[{} K], count[{count}], unique[{count}]", bytes / 1024));
    }
}

type C = *const c_char;

/// The entry of a text. Null for null, and when there is no store
///
/// # Safety
/// The text ends with a zero.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_text_dock(text: C) -> *const StrValue {
    match container() {
        Some(all) if !text.is_null() => (*all.strings).dock(CStr::from_ptr(text).to_bytes()).cast(),
        _ => null(),
    }
}

/// The time for the name of a file: `12-31-26_23-59-59`
pub(crate) unsafe fn timestamp(to: *mut c_char) -> *mut c_char {
    let [year, month, _, day, hour, minute, second, _] = local_time();
    let text = format!("{month:02}-{day:02}-{:02}_{hour:02}-{minute:02}-{second:02}\0", year % 100);
    core::ptr::copy_nonoverlapping(text.as_ptr(), to.cast(), text.len());
    to
}


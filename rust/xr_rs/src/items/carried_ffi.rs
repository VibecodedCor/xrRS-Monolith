//! The C interface of what things to carry have. Keep it in step with `src/xrGame/xr_rs_carried.h`.

use super::carried::{Thing, ThingTexts};
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, CStr};

const _: () = {
    use core::mem::size_of;
    assert!(size_of::<Thing>() == 104 && size_of::<ThingTexts>() == 64);
};

// The safety of all of these rests on the C++ side keeping to the header. These structures are bases of the C++ classes, which
// use them, too, so Rust only borrows them for as long as a call takes, and reading a config uses none of them. If the game
// throws while it is read, the answer means nothing.

/// The section of this name. A null name is an empty one.
pub(super) unsafe fn section<'a>(config: &'a Config, name: *const c_char) -> Section<'a> {
    Section::new(config, if name.is_null() { c"" } else { unsafe { CStr::from_ptr(name) } })
}

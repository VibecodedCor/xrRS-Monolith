//! The C interface that the sound engine had for C++. Only the rig `oracle/sound/engine` calls it now; the game has [`super::game`].
//!
//! Safety, for all of these: every pointer must be to a live object of the type named in the header, as many as the
//! count next to it says. Only a `sound` may have ended. Vectors have no alignment in C++, and need none more than a
//! float has.

#![allow(clippy::missing_safety_doc)]

use super::super::emitter::Emitter;
use super::al::GetProc;
use super::files::Facts;
use super::host::Host;
use super::output::Opened;
use super::sounds::{Change, Engine, Once, Owner, Settings, Stats};
use crate::math::Vec3;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::sync::atomic::Ordering::Relaxed;

/// `None` for null
unsafe fn file<'a>(data: *const u8, size: u32) -> Option<&'a [u8]> {
    (!data.is_null()).then(|| core::slice::from_raw_parts(data, size as usize))
}

// ---- beginning and end -------------------------------------------------------------------

// ---- sounds ------------------------------------------------------------------------------

// ---- the frame, the level and the AI -----------------------------------------------------

// ---- the device --------------------------------------------------------------------------

/// Windows says that something has changed: which is the default device, or which devices there are. The next frame sees to
/// it. Any thread may call this.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_snd_device_news(engine: *const Engine, default_changed: c_int) {
    let mark = if default_changed != 0 { &(*engine).default_device_changed } else { &(*engine).devices_changed };
    mark.store(true, Relaxed);
}

// ---- statistics --------------------------------------------------------------------------


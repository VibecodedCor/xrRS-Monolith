//! The patrol paths of the running game, for C++ in `src/xrGame/patrol_path.h`.
//!
//! # Safety
//! Texts end with a zero, and nobody uses a path any more once the paths are cleared.

#![allow(clippy::missing_safety_doc)]

use super::here;
use super::paths::{Here, Paths, Way};
use super::whole_map::Map;
use crate::core_code::stream::Writer;
use crate::file_system::game::files;
use core::ffi::{c_char, c_void};
use core::ptr::null;
use core::slice::from_raw_parts;
use std::ffi::CStr;
use std::sync::{Mutex, MutexGuard, PoisonError};

static PATHS: Mutex<Paths> = Mutex::new(Paths::new());

pub fn paths() -> MutexGuard<'static, Paths> {
    PATHS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does something with the level that is played, or nothing.
fn with_here<R>(act: impl FnOnce(Option<&Here>) -> R) -> R {
    let mut act = Some(act);
    let done = here::map().and_then(|map| {
        here::level(|level, id| act.take().map(|act| act(Some(&Here { level, id, table: map.game().table(), map })))).flatten()
    });
    match (done, act) {
        (Some(done), _) => done,
        (None, Some(act)) => act(None),
        (None, None) => unreachable!("it was called"),
    }
}

/// The way of this name, or null
pub fn find(name: &[u8]) -> *const Way {
    paths().find(name).map_or(null(), |way| way)
}

/// The same, whose points have cells then if they are on the level that is played. `is_here`: they are.
pub fn find_mended(name: &[u8], is_here: bool) -> *const Way {
    with_here(|here| paths().find_mended(name, is_here, here).map_or(null(), |way| way))
}

/// Those of a new game: from its chunk 3 of `all.spawn` and from `patrol_paths.ltx`. False if they cannot be read
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ways_load(data: *const u8, size: usize, map: &Map) -> bool {
    let Ok(mut new) = Paths::read(from_raw_parts(data, size)) else { return false };
    new.read_config(&files().path_in(c"$game_config$", b"patrol_paths.ltx"), map);
    *paths() = new;
    true
}

/// `write` gets `to` and all of it.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ways_save(to: *mut c_void, write: unsafe extern "C" fn(to: *mut c_void, data: *const u8, size: u32)) {
    let mut w = Writer::new();
    if paths().save(&mut w).is_ok() {
        write(to, w.data().as_ptr(), w.data().len() as u32);
    }
}

/// The level that is played is there now.
#[no_mangle]
pub extern "C" fn xr_rs_ways_resolve() {
    with_here(|here| here.map(|here| paths().resolve(here)));
}

#[no_mangle]
pub extern "C" fn xr_rs_ways_clear() {
    *paths() = Paths::new();
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ways_find(name: *const c_char) -> *const Way {
    if name.is_null() { null() } else { find(CStr::from_ptr(name).to_bytes()) }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ways_find_mended(name: *const c_char, is_here: bool) -> *const Way {
    if name.is_null() { null() } else { find_mended(CStr::from_ptr(name).to_bytes(), is_here) }
}

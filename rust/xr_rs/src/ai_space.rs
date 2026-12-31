//! What the whole game shares: the map of all levels, the level that is played, the offline world and the scripts. `CAI_Space`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::configs::log;
use crate::engine_cpp::imports;
use crate::navigation::here;
use crate::navigation::paths_ffi::xr_rs_ways_clear;
use crate::navigation::ways_ffi::OwnedLevel;
use crate::navigation::whole_map::Map;
use crate::scripts::engine::{self, Engine};
use crate::stalkers::level_covers::{xr_rs_covers_begin, xr_rs_covers_end};
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

/// C++ reads it as `CAI_Space`, from several threads.
#[repr(C)]
pub struct Space {
    pub(crate) map: AtomicPtr<Map>,
    pub(crate) level: AtomicPtr<OwnedLevel>,
    scripts: AtomicPtr<Engine>,
    begun: AtomicBool,
}

#[no_mangle]
pub static xr_rs_ai: Space = Space {
    map: AtomicPtr::new(null_mut()),
    level: AtomicPtr::new(null_mut()),
    scripts: AtomicPtr::new(null_mut()),
    begun: AtomicBool::new(false),
};


fn scripts() -> *mut Engine {
    xr_rs_ai.scripts.load(Ordering::Acquire)
}

/// # Safety
/// The main thread asks for it, once, before there is anything else of the game.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ai_begin() {
    if xr_rs_ai.begun.swap(true, Ordering::AcqRel) {
        return;
    }
    xr_rs_ai.scripts.store(engine::make(), Ordering::Release);
    engine::engine().start();
}

/// The program ends.
///
/// # Safety
/// As [`xr_rs_ai_begin`]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ai_end() {
    if !xr_rs_ai.begun.load(Ordering::Acquire) {
        return;
    }
    xr_rs_ai_unload();
    engine::free();
    xr_rs_ai.scripts.store(null_mut(), Ordering::Release);
    xr_rs_ways_clear();
    xr_rs_covers_end();
    xr_rs_ai.begun.store(false, Ordering::Release);
}

/// This level is played from now on.
///
/// # Safety
/// `name` ends with a zero. Nobody uses anything of the last level any more.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ai_load(name: *const c_char) {
    xr_rs_ai_unload();
    let name = CStr::from_ptr(name).to_bytes();
    if let Err(why) = here::begin(name) {
        log(&[why.to_bytes(), b": ", name].concat());
        crate::crash::failed("m_level_graph", why.to_bytes(), &[name]);
    }
    xr_rs_covers_begin();
}

/// The level is over: its scripts and cells go.
///
/// # Safety
/// As [`xr_rs_ai_load`]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ai_unload() {
    if let Some(scripts) = scripts().as_ref() {
        scripts.unload();
    }
    here::leave();
}

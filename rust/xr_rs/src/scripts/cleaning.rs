//! Cleaning up the memory of the scripts: beside a frame, a step at a time ([`crate::script_memory`] says when), and all of it when a level goes.

use super::engine::engine;
use super::lua::State;
use crate::engine_cpp::imports;
use crate::engine_device::beside::xr_rs_script_memory_is_bound;
use crate::game_settings::{psLUA_GCSTEP, psLua_ParallelGC, psLua_ParallelGCStep};
use crate::script_memory::Calls;
use core::ffi::{c_int, c_void};

/// `LUA_GC...`
const RESTART: c_int = 1;
const COLLECT: c_int = 2;
const COUNT: c_int = 3;
const STEP: c_int = 5;
const SET_PAUSE: c_int = 6;

imports! { "";
    fn lua_gc(l: *mut State, what: c_int, with: c_int) -> c_int;
}

/// `collect_all_garbage`
pub(crate) unsafe fn all() {
    let l = engine().vm();
    lua_gc(l, COLLECT, 0);
    lua_gc(l, COLLECT, 0);
}

/// A step in each frame, unless another thread does it
pub(crate) unsafe fn step() {
    if psLua_ParallelGC.get() == 0 || !xr_rs_script_memory_is_bound() {
        lua_gc(engine().vm(), STEP, psLUA_GCSTEP.get());
    }
}

/// What the engine needs to clean up beside the frame
pub(crate) unsafe extern "C-unwind" fn calls(to: *mut Calls) {
    unsafe extern "C-unwind" fn used(l: *mut c_void) -> c_int {
        lua_gc(l.cast(), COUNT, 0)
    }
    unsafe extern "C-unwind" fn step(l: *mut c_void, kb: c_int) -> c_int {
        lua_gc(l.cast(), STEP, kb)
    }
    unsafe extern "C-unwind" fn leave_alone(l: *mut c_void, percent: c_int) {
        // `LUA_GCRESTART` sets the limit from the pause.
        let pause = lua_gc(l.cast(), SET_PAUSE, percent);
        lua_gc(l.cast(), RESTART, -1);
        lua_gc(l.cast(), SET_PAUSE, pause);
    }
    (*to).vm = engine().vm().cast();
    ((*to).used, (*to).step, (*to).leave_alone) = (used, step, leave_alone);
    (*to).step_kb = psLua_ParallelGCStep.get();
}

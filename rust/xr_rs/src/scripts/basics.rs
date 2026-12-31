//! What every script can call without asking for a class first: the log, the time, numbers bit by bit. Was in
//! `src/xrServerEntities/script_engine_script.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::about::offer_about;
use super::bind::offer::{free, offer_to_all, Nothing, Text, There};
use super::engine::engine;
use super::lua::State;
use crate::engine_core::{program, say};
use crate::engine_cpp::{self, Which};
use crate::engine_device;
use core::ffi::CStr;

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_basics(l: *mut State) {
    offer_about(l);
    super::ratings::offer(l);
    crate::leftovers::spawn_waits::offer(l);
    offer_to_all(
        l,
        &[
            (c"log", free(|line: Text| {
                if !line.0.is_null() {
                    say::say(CStr::from_ptr(line.0).to_bytes());
                }
                Nothing
            })),
            (c"flush", free(|| {
                say::flush();
                Nothing
            })),
            (c"print_stack", free(|| {
                engine().print_stack();
                Nothing
            })),
            (c"error_log", free(|line: Text| {
                let text = if line.0.is_null() { b"(null)" } else { CStr::from_ptr(line.0).to_bytes() };
                engine().log(&[b"! [LUA][ERROR] ", text]);
                engine().print_stack();
                crate::crash::failed("0", text, &[]);
                #[allow(unreachable_code)]
                Nothing
            })),
            (c"prefetch", free(|name: Text| {
                if !name.0.is_null() {
                    engine().load_missing(CStr::from_ptr(name.0).to_bytes(), true);
                }
                Nothing
            })),
            // It only asked in builds for the makers of the game.
            (c"verify_if_thread_is_running", free(|| Nothing)),
            (c"editor", free(|| false)),
            (c"bit_and", free(|a: i32, b: i32| f64::from(a & b))),
            (c"bit_or", free(|a: i32, b: i32| f64::from(a | b))),
            (c"bit_xor", free(|a: i32, b: i32| f64::from(a ^ b))),
            (c"bit_not", free(|a: i32| f64::from(!a))),
            (c"user_name", free(|| Text(program::user_name()))),
            (c"time_global", free(|| f64::from((*engine_device::data()).time.global_ms))),
            (c"time_global_async", free(|| f64::from(engine_cpp::time(Which::Real).wrapping_add((*engine_device::data()).ahead)))),
            (c"add_scope_radii", free(|picture: There<Text>, radius: f32| {
                crate::items::gun::add_lens(CStr::from_ptr(picture.0 .0), radius);
                Nothing
            })),
            (c"is_enough_address_space_available", free(|| true)),
        ],
    );
}

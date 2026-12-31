//! A game begins and ends: what the engine does, in which order, when the player starts or loads a game and when it is left. Port of
//! `CApplication::OnEvent` (`src/xrEngine/x_ray.cpp`) and of `PreStart` and `Start` of `IGame_Persistent`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::text_and_console::{console_ffi::execute, console_window};
use crate::interface::overlay;
use crate::{events, loading_screen, persistent, the_level};
use core::ffi::{c_char, CStr};

fn menu(on: bool) {
    execute(if on { b"main_menu on".as_slice() } else { b"main_menu off" });
}
fn console(on: bool) {
    if on { console_window::show() } else { console_window::hide() }
}

/// # Safety
/// Texts or null, for the main thread
pub(crate) unsafe fn begins(server: *const c_char, client: *const c_char) {
    let options = if server.is_null() { &[][..] } else { CStr::from_ptr(server).to_bytes() };
    loading_screen::leave();
    menu(false);
    console(false);
    if persistent::is_other_kind(options, false) {
        persistent::end_kind();
    }

    the_level::make();
    loading_screen::begin();

    if persistent::is_other_kind(options, true) {
        if persistent::has_kind() {
            persistent::start_kind();
        }
        overlay::free();
    } else {
        persistent::update_kind();
    }

    the_level::start(server, client);
    loading_screen::end();
}

/// # Safety
/// For the main thread
pub(crate) unsafe fn ends() {
    loading_screen::no_texts();
    if the_level::is_there() {
        console(false);
        the_level::stop();
        the_level::delete();
        console(true);
        // Unless the program ends next, or another game begins
        if !events::waits(c"KERNEL:quit") && !events::waits(c"KERNEL:start") {
            // Off first: it may be up already, over the game that has just gone.
            menu(false);
            menu(true);
        }
    }
    persistent::leave();
}

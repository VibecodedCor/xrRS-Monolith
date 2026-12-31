//! The C interface of the rules, declared for C++ in `src/xrGame/xr_rs_npc_items.h`,
//! `xr_rs_sight.h`, `xr_rs_evaluators.h`, `xr_rs_handler.h`,
//! `xr_rs_stalker.h`, `xr_rs_stanim.h`.

use super::{npc_items, AskFn, Game, Question};
use core::ffi::c_void;

/// `xr_rs_rules::Host`
#[repr(C)]
pub struct CHost {
    ctx: *mut c_void,
    ask: AskFn,
}

/// Runs `f` with the host as a [`Game`].
pub(crate) unsafe fn play<A: Question, T>(host: *const CHost, f: impl FnOnce(Game<A>) -> T) -> T {
    let host = &*host;
    f(Game::of_host(host.ctx, host.ask))
}

/// Defines functions for C++.
macro_rules! exports {
    ($($(#[$doc:meta])* fn $name:ident($($arg:ident: $type:ty),*) $(-> $out:ty)? $body:block)*) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        /// The pointers are valid, and lists have as many entries as the number after them says.
        #[no_mangle]
        pub unsafe extern "C-unwind" fn $name($($arg: $type),*) $(-> $out)? $body
    )*};
}

pub(crate) use exports;

exports! {
    // ---- what NPCs carry ----

    // ---- what stalkers do ----

    // ---- which animations they play ----

}


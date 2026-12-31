//! What C++ still does with bodies, which it knows only by where they are: the C interface is `src/xrPhysics/PhysicsShell.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // C++ gives bodies that are there.

use super::hands::{self, Shell};
use super::owned::OwnShell;

/// `Deactivate`
#[no_mangle]
unsafe extern "C-unwind" fn xr_rs_shell_leave(s: Shell) {
    (*s.cast::<OwnShell>()).leave();
}
#[no_mangle]
unsafe extern "C-unwind" fn xr_rs_shell_mass(s: Shell) -> f32 {
    hands::shell_mass(s)
}
#[no_mangle]
unsafe extern "C-unwind" fn xr_rs_shell_is_active(s: Shell) -> bool {
    hands::is_active(s)
}

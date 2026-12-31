//! Only for the rig `rules` (`stanim`), whose stalker is made up in C++ and answers what the rules ask with a host of its own.
//! In the game [`Parts`] is his host.

#![allow(clippy::missing_safety_doc)]

use super::*;

#[no_mangle]
pub unsafe extern "C" fn xr_rs_stanim_rig_add_script(
    animations: &Animations, motion: Motion, uses_hands: i32, moves: i32, is_local: i32, place: *const Matrix,
) {
    animations.add_script(motion, uses_hands != 0, moves != 0, is_local != 0, place.as_ref().copied());
}


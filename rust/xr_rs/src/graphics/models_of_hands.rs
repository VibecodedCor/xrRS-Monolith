//! Models for the hands of the player: what the renderer reads for them is told apart from what it reads for the level.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::animation::plays::Plays;
use super::hands::{self, Look, Moves};
use super::model::{ffi::xr_rs_model_mark, Hands};
use super::model_pool::{self, xr_rs_pool_create};
use crate::configs;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};

/// `hud_loading`: what is read now is for them.
static ARE_READ: AtomicBool = AtomicBool::new(false);
/// `force_hands_bone_parts`: all hands have the same parts of the body.
static SHARE_PARTS: AtomicBool = AtomicBool::new(false);
/// `current_player_hud_sect`, or null
static SECTION: AtomicPtr<c_char> = AtomicPtr::new(null_mut());

#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn are_read() -> bool {
    ARE_READ.load(Relaxed)
}
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) unsafe extern "C" fn now() -> Hands {
    Hands { section: SECTION.load(Relaxed), share_parts: SHARE_PARTS.load(Relaxed) }
}

/// What is made next is for this section.
pub(crate) fn begin(section: &CStr) {
    let name = configs::shared(section.to_bytes());
    SECTION.store(name.c_text().cast_mut(), Relaxed);
    core::mem::forget(name); // There are few sections.
}

/// Null if there is no such file
pub(crate) unsafe fn make(file: &CStr, share_parts: bool) -> Look {
    ARE_READ.store(true, Relaxed);
    SHARE_PARTS.store(share_parts, Relaxed);
    let look = unsafe { xr_rs_pool_create(file.as_ptr(), false) };
    SHARE_PARTS.store(false, Relaxed);
    ARE_READ.store(false, Relaxed);
    look
}

/// Nothing without one
pub(crate) unsafe fn drop(look: Look) {
    unsafe { model_pool::give_back_if_there(look, false) }
}

/// `dcast_RenderVisual`: the model that has these motions
pub(crate) unsafe fn look(moves: Moves) -> Look {
    unsafe { hands::look(Plays::body(moves).cast_mut()) }
}

/// `MarkAsHot`: warm to those who see heat
pub(crate) unsafe fn is_hot(look: Look) {
    unsafe { xr_rs_model_mark(&*look, false, true) }
}

/// `dcast_PKinematicsAnimated`: null for one that does not move
pub(crate) unsafe fn moves(look: Look) -> Moves {
    unsafe { if hands::bones(look).is_null() { null_mut() } else { hands::moves(hands::bones(look)) } }
}

/// Whether a model has a motion with this name
pub(crate) unsafe fn has_motion(model: &CStr, motion: &CStr) -> bool {
    unsafe {
        let look = make(model, false);
        if look.is_null() {
            return false;
        }
        let moves = moves(look);
        let found = !moves.is_null() && hands::motion(moves, motion.as_ptr()) != u32::MAX;
        drop(look);
        found
    }
}

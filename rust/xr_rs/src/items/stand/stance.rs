//! Whoever stands at the machine gun does not go anywhere, and has the motions for it.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::graphics::hands::{self as models, Moves};
use crate::math::Vec3;
use crate::object::Object;
use crate::physics::mover::Mover;
use crate::player::Player;
use crate::reactions::walking::xr_rs_walker_plays;
use crate::rules::stanim::Part;
use crate::stalkers::animations::Motion;
use crate::stalkers::parts::Parts as Stalker;
use core::ffi::CStr;
use core::ptr::null_mut;

/// `MotionID()`: none
const NONE: u32 = u16::MAX as u32;

/// The motion of this name, unless it is what plays now
unsafe fn other_than(moves: Moves, name: &CStr, now: u32) -> Option<u32> {
    if name.is_empty() {
        return None;
    }
    // The upper half says from which file it is.
    let motion = models::needed_motion(moves, name.as_ptr());
    (motion as u16 != now as u16).then_some(motion)
}

/// `UpdateAnimation`: he stands still, with these motions of the body and the legs.
pub(super) unsafe fn stand(who: Object, body: &CStr, legs: &CStr) {
    let moves = models::moves(models::bones(who.visual().cast()));
    let support = who.support();
    if !support.is_null() {
        let mover = (*support).mover;
        Mover::put(mover, who.position());
        Mover::stop(mover);
    }
    if let Some(player) = Player::of(who) {
        for (name, of_legs) in [(body, false), (legs, true)] {
            if let Some(motion) = other_than(moves, name, player.motion_of(of_legs)) {
                models::play_known(moves, motion);
                player.plays_now(of_legs, motion);
            }
        }
    }
    if let Some(him) = Stalker::of(who) {
        if who.is_led() {
            who.stop_leading();
        }
        for (name, part) in [(body, Part::Torso), (legs, Part::Legs)] {
            if let Some(motion) = other_than(moves, name, him.animations.plays(part)) {
                models::play_known(moves, motion);
                him.animations.plays_now(part, Motion::of(motion));
                xr_rs_walker_plays(him.feet(), NONE, null_mut());
            }
        }
    }
}

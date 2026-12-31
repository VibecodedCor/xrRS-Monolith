//! What a weapon does in the hands in its own way.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::Arm;
use crate::items::hand_calls::{Hand, Ways};
use crate::items::hud_item::Kind as Sort;
use crate::items::states::{kind, state};
use crate::math::Vec3;
use core::ffi::{c_void, CStr};
use core::ptr::from_mut;

pub(in crate::items) struct OfGun;

fn arm(hand: Hand) -> Arm {
    let gun = hand.object().and_then(|object| object.whole());
    Arm(gun.expect("a weapon in the hands"))
}

impl Ways for OfGun {
    fn switch_to(&self, hand: Hand, state: u32) {
        arm(hand).switch_to(state);
    }
    fn hides(&self, hand: Hand) {
        let gun = arm(hand);
        if !gun.object().goes() && gun.bag().is_some() {
            gun.send_state(state::HIDING);
            hand.pending(true);
        }
    }
    fn reaches(&self, hand: Hand, state: u32, mark: &CStr) {
        let gun = arm(hand);
        if gun.is(kind::KNIFE) {
            gun.knife_marked(state);
        } else if gun.is(kind::MAGAZINED) {
            gun.marked(state, mark);
        }
    }
    fn barrel(&self, hand: Hand, launcher: bool) -> Vec3 {
        let points = arm(hand).points();
        if launcher { points.muzzle_2 } else { points.muzzle }
    }

    fn shows_light(&self, hand: Hand) {
        arm(hand).show_light();
    }
    fn is_drawn(&self, hand: Hand) -> bool {
        arm(hand).is_drawn()
    }

    fn is_held(&self, hand: Hand) {
        hand.gets_screen();
        let gun = arm(hand);
        if gun.is(kind::MAGAZINED) {
            gun.is_held();
        }
    }
    fn is_let_go(&self, hand: Hand) {
        hand.is_quiet();
        let gun = arm(hand);
        if gun.is(kind::MAGAZINED) {
            gun.lower_scope();
        }
    }
    fn looks_away(&self, hand: Hand) {
        arm(hand).zoom_out();
    }
    fn own(&self, hand: Hand) -> (Sort, u32, *mut c_void) {
        let gun = arm(hand);
        let sort = if gun.is(kind::BINOCULARS) { Sort::Binoculars } else { Sort::Gun };
        (sort, gun.place_in_hands().into(), from_mut(gun.numbers()).cast())
    }
}

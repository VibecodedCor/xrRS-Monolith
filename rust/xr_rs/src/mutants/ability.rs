//! What only some mutants can do: the camera of an actor who is controlled. What the player sees of mutants is in [`crate::view_effects`]. What is owned by Rust as a whole is in [`super::powers`].
//!
//! Port of `src/xrGame/ai/monsters/ability_rules.cpp`, which was taken out of `controlled_actor.cpp` and the
//! folders of the mutants, bit for bit.

// The comparisons are written the way C++ has them: that decides what NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::control::on_the_right;
use crate::math::angle::difference;
use crate::math::scalar::{clamp, deg2rad, similar};
use crate::math::{Vec3, PI};

// ---- controller --------------------------------------------------------------------------

/// `SCameraTurn`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CameraTurn {
    pub(in crate::mutants) yaw_there: u32,
    pub(in crate::mutants) to_left: u32,
    pub(in crate::mutants) yaw: f32,
    pub(in crate::mutants) pitch_there: u32,
    pub(in crate::mutants) down: u32,
    pub(in crate::mutants) pitch: f32,
}

/// `CControlledActor::update_turn`: slow at first, fast in between and slow at the end.
pub fn camera_turn(from: Vec3, dir: Vec3, to: Vec3, dt: f32) -> CameraTurn {
    let (target_yaw, target_pitch) = to.sub(from).hp();
    let (yaw, pitch) = dir.hp();
    let axis = |now: f32, target: f32| -> (u32, u32, f32) {
        if similar(now, target, deg2rad(1.0)) {
            return (1, 0, 0.0);
        }
        let part = clamp(difference(now, target) / PI, 0.0, 1.0);
        let part = if part > 0.5 { 1.0 - part } else { part };
        (0, on_the_right(target, now).into(), (0.5 + part * (4.0 - 0.5)) * dt)
    };
    let (yaw_there, to_left, yaw) = axis(yaw, target_yaw);
    let (pitch_there, down, pitch) = axis(pitch, target_pitch);
    CameraTurn { yaw_there, to_left, yaw, pitch_there, down, pitch }
}

// ---- C interface: src/xrGame/ai/monsters/ability_rules.cpp -------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_ability_rules_h() {
        assert_eq!([size_of::<CameraTurn>()], [24]);
    }
}

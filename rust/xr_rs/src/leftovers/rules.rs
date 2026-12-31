//! Small rules of the game: when standing up is tried again,
//! news that wait, how long a motion lasts, who is turning,
//! how a creature turns its body, and which mutants keep apart. For C++ and rigs.

use crate::math::scalar::{i_floor, is_zero, min};
use crate::math::{angle, Vec3, EPS_S};

/// `CPHMovementControl::ActivateBoxDynamic`: whether a box that did not fit at `then` is tried again. Not within
/// half a second on the same spot.
pub fn is_tried_again(now: u32, then: u32, place: Vec3, place_then: Vec3) -> bool {
    !(now.wrapping_sub(then) < 500 && (place_then - place).magnitude() < 0.05)
}

/// `CScriptGameObject::get_motion_length_ms`: milliseconds that a motion of `length` seconds takes
pub fn motion_time(length: f32, speed: f32) -> i32 {
    // i_floor cannot do 2^31 and more; this is the largest number below.
    i_floor(0.5 + min(1000.0 * length / speed, 2_147_483_520.0))
}

/// `CScriptGameObject::is_body_turning`
pub fn is_turning(target: f32, current: f32) -> bool {
    !is_zero(angle::difference(target, current), EPS_S)
}

/// `CScriptGameObject::set_monster_melee_strike`: from which angle on an enemy counts as behind. `arc` is how
/// many degrees wide "behind" is.
pub fn behind_from(arc: f32) -> f32 {
    let arc = if arc > 0.0 { arc } else { 120.0 };
    (180.0 - arc * 0.5) * 0.017_453_293
}

/// Yaw and pitch, both now and where the body turns to
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub(crate) now: [f32; 2],
    pub(crate) to: [f32; 2],
}

impl Body {
    /// `CCustomMonster::Exec_Look`. The speeds are those of yaw and pitch.
    pub fn turn(&mut self, speeds: [f32; 2], time: f32) {
        for angle in self.now.iter_mut().chain(&mut self.to) {
            *angle = angle::normalize_signed(*angle);
        }
        for ((now, to), speed) in self.now.iter_mut().zip(self.to).zip(speeds) {
            if speed * time >= angle::difference(*now, to) {
                *now = to;
            } else {
                angle::turn(now, to, speed, time);
            }
        }
    }
}

/// `CBaseMonster::Load`: whether mutants of this kind steer away from each other, by their config
pub fn keeps_apart(factor: f32, range: f32) -> bool {
    factor > 0.0001 && range > 0.01
}

// ---- for rigs ----


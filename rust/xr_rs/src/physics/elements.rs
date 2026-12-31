//! The arithmetic of bodies, the player and people that needs no world, ported from `src/xrPhysics`.
//!
//! * [`scale_speed`], [`air`]: the end of a step of a body (`CPHElement::PhDataUpdate`)
//! * [`from_mass_center`], [`bone_pose`]: from ODE's place of a body to the bone it moves
//! * [`jump`]: the speed the player jumps with (`CPHActorCharacter::Jump`)
//! * [`steps_to`]: how a person is moved to a place (`CPHAICharacter::TryPosition`)
//! * [`press`], [`fit_shape`], [`fit_box`]: growing a shape where there may be no room for it, such as the
//!   player who stands up (`MovementBoxDynamicActivate.cpp`, `CPHActivationShape::Activate`)
//! * [`camera_shapes`]: what keeps the camera out of walls and people (`ActorCameraCollision.cpp`)
//! * [`frame_steps`]: steps of the physics in a frame (`CPHWorld`)

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::math::scalar::{self, i_floor, is_zero};
use crate::math::{Matrix, Vec3, EPS_S, PI};

/// Speeds of a body after damping by its scales, and how fast that is
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Speeds {
    pub linear: Vec3,
    pub angular: Vec3,
    pub linear_size: f32,
    pub angular_size: f32,
}

pub fn scale_speed(linear: Vec3, angular: Vec3, linear_scale: f32, angular_scale: f32) -> Speeds {
    let (linear, angular) = (linear.div(linear_scale), angular.div(angular_scale));
    Speeds { linear, angular, linear_size: linear.magnitude(), angular_size: angular.magnitude() }
}

/// A body in the air. `size` is that of the speed before the body was checked for rest.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Air {
    pub linear: Vec3,
    pub angular: Vec3,
    pub size: f32,
    /// `k_l`, `k_w`: how much the air holds it
    pub linear_factor: f32,
    pub angular_factor: f32,
    pub mass: f32,
    pub step: f32,
}

/// The resistance of the air: torque and force, where there is any
pub fn air(a: &Air) -> (Option<Vec3>, Option<Vec3>) {
    let torque = (!is_zero(a.angular_factor, EPS_S)).then(|| a.angular.neg().mul(a.angular_factor));
    let mut air = a.size * a.linear_factor;
    if air > a.mass / a.step {
        air = a.mass / a.step; // no more than stops it
    }
    (torque, (!is_zero(air, EPS_S)).then(|| a.linear.neg().mul(air)))
}

/// `MulB43InverceLocalForm`: ODE keeps the place of the mass center. The place of the body itself.
pub fn from_mass_center(pose: &Matrix, mass_center: Vec3) -> Vec3 {
    pose.c.add(pose.transform_dir(mass_center.neg()))
}

/// `CalculateBoneTransform`: the pose of a body within its object
pub fn bone_pose(object: &Matrix, body: &Matrix) -> Matrix {
    object.invert().mul_43(body)
}

/// The speed to jump with: a bit faster than before, and a bit to where the player wants to go
pub fn jump(speed: Vec3, accel: Vec3, up: f32) -> Vec3 {
    let mut size = accel.magnitude();
    if size < 1.0 {
        size = 1.0;
    }
    Vec3::new(speed.x * 1.2 + accel.x / size * 0.2, up, speed.z * 1.2 + accel.z / size * 0.2)
}

/// A way in `count` steps with one speed, and one more step for the rest
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Steps {
    pub speed: Vec3,
    pub last_speed: Vec3,
    pub count: f32,
}

/// No step is longer than the foot of the character, but there are at most 15 of them.
pub fn steps_to(way: Vec3, foot: f32, step: f32) -> Steps {
    const MOST: u32 = 15;
    let size = way.magnitude();
    let mut length = foot;
    let parts = size / length;
    let mut count = parts.floor();
    let mut steps = i_floor(parts) as u32;
    if steps > MOST {
        steps = MOST;
        count = MOST as f32;
        length = size / count;
    }
    let rest = size - count * length;
    Steps { speed: way.mul(length / step / size), last_speed: way.mul(rest / step / size), count: steps as f32 }
}

/// How a character that needs room treats its contacts
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PressPars {
    pub friction: f32,
    /// This deep does not count.
    pub allowed: f32,
    /// Deeper than this, both are pushed apart. Deeper than `soft`, the contact is softer.
    pub push: f32,
    pub soft: f32,
    /// The contact is not deeper than this for ODE.
    pub most: f32,
}

/// What to do with a contact
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Press {
    Leave = 0,
    Soften = 1,
    Push = 2,
}

/// The new friction and depth, how deep it counts, and what else to do
pub fn press(friction: f32, depth: f32, p: &PressPars) -> (f32, f32, f32, Press) {
    let deep = depth - p.allowed;
    let what = if deep > p.push {
        Press::Push
    } else if deep > p.soft {
        Press::Soften
    } else {
        Press::Leave
    };
    (friction * p.friction, if depth > p.most { p.most } else { depth }, deep, what)
}

/// `CPHActivationShape::Activate`: the largest speeds, linear and angular, while a shape grows to `size` in
/// `steps` steps. `depth` is how deep it is in others now. `most`: for any body
pub fn fit_shape(depth: f32, size: Vec3, steps: f32, turn: f32, step: f32, most: (f32, f32)) -> (f32, f32) {
    const TRIES: f32 = 15.0;
    let per_step = 1.0 / steps;
    let speed = depth / TRIES * per_step / step;
    let mut limit = scalar::max(scalar::max(size.x, size.y), size.z) / TRIES * per_step / step;
    if limit > most.0 {
        limit = most.0;
    }
    let angular = turn / TRIES * per_step / step;
    (if speed > limit { limit } else { speed }, if angular > most.1 { most.1 } else { angular })
}

/// `ActivateBoxDynamic`: the largest speeds of a character that changes its size by `size`, linear and
/// angular, and the linear one of all others
pub fn fit_box(size: f32, tries: f32, steps: f32, step: f32) -> [f32; 3] {
    [size / 2.0 / tries / steps / step, PI / 8.0 / tries / steps / step, 1.0 / tries / steps / step]
}

/// Where the shapes of the camera go
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CameraShapes {
    /// The box against walls, and its place before the camera
    pub size: Vec3,
    pub place: Vec3,
    /// The upright cylinder against people, and its place
    pub radius: f32,
    pub pose: Matrix,
}

/// `set_camera_collision`. `skin`, `shift`: `camera_collision_character_skin_depth` and `_shift_z`
pub fn camera_shapes(size: Vec3, pose: &Matrix, clamp: bool, skin: f32, shift: f32) -> CameraShapes {
    let mut walls = Vec3::new(size.x, size.y * 1.5, size.z * 2.0);
    if clamp {
        // As it is with a field of view of 75 degrees, or the camera gets stuck in doors.
        if walls.y > 0.23 {
            walls.y = 0.23;
        }
        if walls.x > 0.10 {
            walls.x = 0.10;
        }
    }
    let mut inverse = pose.invert();
    let mut before = pose.k.mul(shift);
    before.y = 0.0;
    inverse.c = inverse.j.mul(-0.8).add(inverse.transform_dir(before));
    CameraShapes { size: walls, place: Vec3::new(0.0, 0.0 - size.y * 0.5, 0.0 - size.z), radius: size.x + skin, pose: inverse }
}

/// `FrameStep`, `SetStep`: how many steps fit into `time`, and the time that is left
pub fn frame_steps(time: f32, step: f32) -> (u32, f32) {
    let count = i_floor(time / step) as u32;
    (count, time - count as f32 * step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(size_of::<Speeds>(), 32);
        assert_eq!(size_of::<Air>(), 44);
        assert_eq!(size_of::<Steps>(), 28);
        assert_eq!(size_of::<PressPars>(), 20);
        assert_eq!(size_of::<CameraShapes>(), 92);
    }

    #[test]
    fn a_long_way_takes_15_steps() {
        let s = steps_to(Vec3::new(100.0, 0.0, 0.0), 0.5, 0.01);
        assert_eq!(s.count, 15.0);
        assert!((s.speed.x * 15.0 * 0.01 - 100.0).abs() < 0.001);
        let s = steps_to(Vec3::new(1.25, 0.0, 0.0), 0.5, 0.01);
        assert_eq!((s.count, s.speed.x, s.last_speed.x), (2.0, 50.0, 25.0));
    }

    #[test]
    fn steps_in_a_frame() {
        assert_eq!(frame_steps(0.5, 0.25), (2, 0.0));
    }
}

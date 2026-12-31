//! How a hit is shown: how the living flinch (`character_hit_animations.cpp`), and which way the dead fall
//! (`death_anims_predicates.cpp`).

use crate::math::random::Shared;
use crate::math::{crt, scalar, Matrix, Vec3, EPS, EPS_S};
use core::f64::consts::FRAC_1_SQRT_2;

/// `PlayHitMotion`: what a hit moves, as seen from the spine.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Flinch {
    /// Of the object
    pub pose: Matrix,
    /// In the object
    pub spine: Matrix,
    /// The bone that is hit, in the object
    pub bone: Matrix,
    /// On the bone
    pub point: Vec3,
    pub dir: Vec3,
    pub power: f32,
    pub turn_power: f32,
    /// `side_sensitivity_threshold`
    pub least_side: f32,
    /// Answer: to the right, not to the left.
    pub right: u32,
    /// Answer: how much it turns the body.
    pub turn: f32,
    /// Answer: 1 if it comes from the right, 2 from the left, 0 from neither.
    pub side: u32,
    /// Answer
    pub side_power: f32,
    /// Answer: from the front, not from behind.
    pub front: u32,
    /// Answer
    pub front_power: f32,
}

impl Flinch {
    pub fn decide(&mut self) {
        let to_spine = self.pose.mul_43(&self.spine).invert();
        let dir = to_spine.transform_dir(self.dir);
        let point = to_spine.transform_tiny(self.pose.transform_tiny(self.bone.transform_tiny(self.point)));
        self.right = (dir.cross(point).x < 0.0) as u32;
        self.turn = Vec3::new(0.0, point.y, point.z).magnitude() * self.power * self.turn_power;

        let dir = Vec3::new(0.0, dir.y, dir.z).normalize_safe().mul(self.power);
        self.side = match () {
            _ if dir.y > self.least_side => 1,
            _ if dir.y < -self.least_side => 2,
            _ => 0,
        };
        self.side_power = dir.y.abs();
        self.front = (dir.z < 0.0) as u32;
        self.front_power = dir.z.abs();
    }
}

/// `play_cycle`: an animation of the same kind that has just begun is not played again, and a later one is
/// weaker.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Repeat {
    /// One is playing.
    pub plays: u32,
    pub time: f32,
    pub total: f32,
    /// Up to this part of it there is no other.
    pub block: f32,
    /// Up to this part of it the next one is weaker.
    pub weaken: f32,
    pub weaker: f32,
    /// Also an answer.
    pub power: f32,
    /// Answer
    pub starts: u32,
}

impl Repeat {
    pub fn decide(&mut self) {
        self.starts = 1;
        if self.plays == 0 {
            return;
        }
        let part = self.time / self.total;
        if part < self.block {
            self.starts = 0;
        } else if part < self.weaken {
            self.power *= self.weaker;
        }
    }
}

/// An animation that is playing
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Playing {
    pub total: f32,
    pub time: f32,
    pub speed: f32,
}

/// `stamp_hit_anim_end`: when the last of the animations ends, which is never earlier than `before`.
pub fn end(playing: &[Playing], now: u32, before: u32) -> u32 {
    let mut longest = 0.0;
    for p in playing {
        let speed = if p.speed > EPS { p.speed } else { 1.0 };
        let left = (p.total - p.time) / speed;
        if left > longest {
            longest = left;
        }
    }
    if longest <= 0.0 {
        return before;
    }
    now.wrapping_add((longest * 1000.0) as i64 as u32).max(before)
}

/// `type_motion::edirection`: the animations of dying, by where the hit comes from
pub mod from {
    pub const FRONT: u32 = 0;
    pub const BACK: u32 = 1;
    pub const LEFT: u32 = 2;
    pub const RIGHT: u32 = 3;
    pub const COUNT: i32 = 4;
}

/// `type_motion::dir`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Fall {
    /// Of the hit
    pub dir: Vec3,
    /// `i` of the pose of who is hit
    pub right: Vec3,
    /// `k`
    pub ahead: Vec3,
    /// How far the animation is turned, to fit the hit. Also an answer: stays as it is if the hit has no direction.
    pub angle: f32,
    /// Answer: [`from`]
    pub from: u32,
}

impl Fall {
    pub fn decide(&mut self, random: &Shared) {
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let dir = flat(self.dir);
        let size = dir.magnitude();
        if scalar::is_zero(size, EPS_S) {
            self.from = random.rand_i_range(0, from::COUNT) as u32;
            return;
        }
        let dir = dir.mul(1.0 / size);
        let ahead = dir.dot(flat(self.ahead).normalize_safe());
        let side = dir.dot(flat(self.right).normalize_safe());
        if ahead.abs() as f64 > FRAC_1_SQRT_2 {
            let sign: f32 = if ahead < 0.0 { -1.0 } else { 1.0 };
            self.angle = crt::atan2f(-sign * side, sign * ahead);
            self.from = if sign < 0.0 { from::FRONT } else { from::BACK };
        } else {
            let sign: f32 = if side > 0.0 { 1.0 } else { -1.0 };
            self.angle = crt::atan2f(sign * ahead, sign * side);
            self.from = if sign > 0.0 { from::LEFT } else { from::RIGHT };
        }
    }
}

/// `type_motion0`: whether somebody runs at who shot them, for the animation that goes on forward.
pub fn runs_at(speed: Vec3, place: Vec3, shooter: Vec3) -> bool {
    let size = speed.magnitude();
    if size < 3.65 {
        return false;
    }
    let dir = speed.mul(1.0 / size);
    !(dir.dot(shooter.sub(place).normalize_safe()) < crt::cosf(scalar::deg2rad(20.0)))
}

/// Whether a hit on a bone came from more than `most` away.
pub fn is_far(shooter: Vec3, pose: &Matrix, bone: &Matrix, point: Vec3, most: f32) -> bool {
    shooter.sub(pose.transform_tiny(bone.transform_tiny(point))).magnitude() > most
}

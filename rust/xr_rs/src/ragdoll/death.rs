//! What happens when somebody dies: how hard the body falls, how stiff it gets, and how it finds room.

use super::kind;
use crate::math::{scalar, Box3, Matrix, Vec3, EPS_L, EPS_S};

/// `set_kill_hit`: a deadly hit pushes up a bit, unless it is a blast.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct KillPush {
    pub kind: u32,
    pub up: f32,
    /// Also the answer.
    pub dir: Vec3,
}

impl KillPush {
    pub fn decide(&mut self) {
        if !scalar::is_zero(self.up, EPS_S) && self.kind != kind::EXPLOSION {
            self.dir.y += self.up;
            self.dir = self.dir.normalize();
        }
    }
}

/// `set_fatal_impulse`: somebody who lay wounded is not thrown about.
pub fn fatal_impulse(impulse: f32, kind: u32, factor: f32, was_wounded: bool) -> f32 {
    if was_wounded {
        return impulse;
    }
    impulse * if kind == kind::EXPLOSION { 1.0 } else { factor }
}

/// `apply_start_velocity_factor`: the body goes on faster than its owner walked, unless an anomaly killed them.
pub fn start_speed(speed: Vec3, factor: f32, by_zone: bool) -> Vec3 {
    let speed = speed.mul(1.3).mul(1.25 * factor);
    if by_zone {
        speed
    } else {
        speed.mul(1.25 * factor)
    }
}

/// `CalculateTimeDelta`: the time since `before`, which is 0 the first time.
pub fn time_passed(before: f32, now: f32) -> f32 {
    if before == 0.0 {
        0.0
    } else {
        now - before
    }
}

/// `UpdateFrictionAndJointResistanse`: the time left until the joints are stiff, and how much they resist.
pub fn stiffen(left: f32, passed: f32, takes: f32, most: f32) -> (f32, f32) {
    let left = if left != 0.0 { left - passed } else { left };
    let left = if left < 0.0 { 0.0 } else { left };
    (left, most - (left * most) / takes)
}

/// `in_Hit`, first half: whether the hit counts at all, and what a deadly one does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Blow {
    /// A simple model, or gone already: takes no hits.
    pub untouchable: u32,
    pub now: u32,
    pub died: u32,
    pub alive: u32,
    pub kills: u32,
    pub kind: u32,
    pub damage: f32,
    /// `fl_block_hit`: right after death. Also an answer.
    pub blocked: u32,
    /// Answer
    pub counts: u32,
    /// Answer: the body falls to pieces.
    pub breaks: u32,
    /// Answer: the hit gets the direction of a deadly one.
    pub is_last: u32,
}

impl Blow {
    pub fn decide(&mut self) {
        (self.counts, self.breaks, self.is_last) = (0, 0, 0);
        if self.untouchable != 0 {
            return;
        }
        if self.blocked != 0 {
            if self.now.wrapping_sub(self.died) < 2000 {
                return;
            }
            self.blocked = 0;
        }
        self.counts = 1;
        let kills = self.kills != 0;
        self.breaks = (self.alive != 0 && kills && self.kind == kind::EXPLOSION && self.damage > 70.0) as u32;
        self.is_last = (self.alive == 0 || kills) as u32;
    }
}

/// What a hit pushes
pub mod push {
    pub const NOTHING: u32 = 0;
    pub const WALKER: u32 = 1;
    pub const BODY: u32 = 2;
}

/// `in_Hit`, second half: who gets the push. A body only while the physics moves it.
pub fn pushed(has_body: bool, kills: bool, alive: bool) -> u32 {
    match () {
        _ if has_body => push::BODY,
        _ if !kills && alive => push::WALKER,
        _ => push::NOTHING,
    }
}

/// What `in_Die` does
pub mod dying {
    pub const NOTHING: u32 = 0;
    /// Falls without a hit.
    pub const FALLS: u32 = 1;
    /// The last hit was the deadly one.
    pub const HIT: u32 = 2;
}

/// `in_Die`: a hit is the cause of death only for a second.
pub fn die(hit_until: u32, now: u32, has_hit: bool, is_simple: bool, by_hit: bool) -> u32 {
    match () {
        _ if hit_until < now || !has_hit => {
            if is_simple {
                dying::NOTHING
            } else {
                dying::FALLS
            }
        }
        _ if by_hit => dying::HIT,
        _ => dying::NOTHING,
    }
}

/// `CollisionCorrectObjPos`: the box that has to fit in somewhere near.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Room {
    pub position: Vec3,
    /// `least` and `most` are the size and the center of a body in the world, not the corners of a box.
    pub is_body: u32,
    pub least: Vec3,
    pub most: Vec3,
    /// Answer: from the position to the center.
    pub shift: Vec3,
    /// Answer
    pub size: Vec3,
    /// Answer: the center in the world.
    pub center: Vec3,
}

impl Room {
    pub fn decide(&mut self) {
        let b =
            if self.is_body != 0 { Box3::from_center(self.most.sub(self.position), self.least.mul(0.5)) } else { Box3::new(self.least, self.most) };
        let (center, half) = b.center_half_size();
        self.shift = Vec3::ZERO.add(center);
        self.size = half.mul(2.0);
        self.center = self.shift.add(self.position);
    }
}

/// How many steps `FlyTo` takes back to where the body was
const FLIGHT: f32 = 10.0;

/// `FlyTo`: the speed for the way back, if it is worth it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Flight {
    pub step: f32,
    pub way: Vec3,
    /// Answer
    pub flies: u32,
    /// Answer
    pub speed: Vec3,
}

impl Flight {
    pub fn decide(&mut self) {
        self.flies = !scalar::is_zero(self.way.magnitude(), EPS_L) as u32;
        self.speed = self.way.mul(1.0 / FLIGHT / self.step);
    }
}

/// Whether the feet are put on the ground in this frame: `in_UpdateCL`
pub mod feet {
    pub const NO: u32 = 0;
    pub const YES: u32 = 1;
    /// Only if they can be seen.
    pub const IF_SEEN: u32 = 2;
}

/// `size` is how much of the screen the body takes.
pub fn feet(size: f32, least_size: f32, distance: f32, always_within: f32) -> u32 {
    match () {
        _ if !(size > least_size) => feet::NO,
        _ if distance < always_within => feet::YES,
        _ => feet::IF_SEEN,
    }
}

/// `RemoveActiveWeaponCollision`: where a weapon falls out of the hand. `held` is the pose of its first shape
/// in the hand, `own` that of the same shape on the weapon, `weapon` the pose of the weapon itself.
pub fn dropped(held: &Matrix, own: &Matrix, weapon: &Matrix) -> Matrix {
    held.mul_43(&own.invert().mul_43(weapon))
}

/// `AddActiveWeaponCollision`: which of the other bones that hold a weapon are held still, for the left one 1,
/// for the second right one 2.
pub fn holding(left: i32, right: i32, right2: i32) -> u32 {
    let held = left != right && left != -1;
    let held2 = right2 != left && right2 != right && right2 != -1;
    held as u32 | (held2 as u32) << 1
}

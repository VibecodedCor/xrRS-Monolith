//! The rules of [`super::artefact`], from `Artefact.cpp`: how it wanders along a path unseen, and when it shows itself.

use crate::math::random::Shared;
use crate::math::{crt, scalar, Vec3};

/// The kinds of `CHudItem::EHudStates` that count here, and `CArtefact::eActivating`.
pub mod hud {
    pub const IDLE: u32 = 0;
    pub const SHOWING: u32 = 1;
    pub const HIDING: u32 = 2;
    pub const HIDDEN: u32 = 3;
    pub const ACTIVATING: u32 = 5;
    /// Stay in this one.
    pub const NONE: u32 = u32::MAX;
}

/// `Action`: the state after the fire key is pressed or released.
pub fn after_key(state: u32, pressed: bool, released: bool, can_activate: bool) -> u32 {
    match () {
        _ if !can_activate => hud::NONE,
        _ if pressed => hud::ACTIVATING,
        _ if released && state == hud::ACTIVATING => hud::IDLE,
        _ => hud::NONE,
    }
}

/// `OnAnimationEnd`: the state after this one. An artefact that is activated leaves the hand too.
pub fn after_animation(state: u32, local: bool) -> u32 {
    match state {
        hud::HIDING => hud::HIDDEN,
        hud::SHOWING => hud::IDLE,
        hud::ACTIVATING if local => hud::HIDING,
        _ => hud::NONE,
    }
}

/// `shedule_Update`: whether an artefact is updated in every frame.
pub fn is_fast(camera: Vec3, center: Vec3, radius: f32) -> bool {
    camera.distance_to(center) - radius < 50.0
}

/// `UpdateOnFrame`, for a hidden artefact on its way along a path: how it is pushed to the next point, if it is too slow or on a wrong
/// way. `force`: `m_path_moving_force`
pub fn push(position: Vec3, target: Vec3, speed: Vec3, force: Vec3, is_near_ground: impl FnOnce() -> bool) -> Option<Vec3> {
    let dir = target.sub(position).normalize_safe();
    let is_slow = speed.square_magnitude() < 0.7 * 0.7;
    (is_slow || speed.dot(dir) < crt::cosf(scalar::deg2rad(45.0))).then(|| {
        let up = if is_near_ground() { 1.0 } else { 0.0 };
        Vec3::new(dir.x, dir.y + up, dir.z).mul_v(force)
    })
}

/// Whether the point is reached and the next one is to be chosen.
pub fn is_there(position: Vec3, target: Vec3) -> bool {
    position.distance_to(target) < 2.0
}

/// One of `count`, but not `never`
pub fn choose(count: usize, never: Option<usize>, random: &Shared) -> usize {
    loop {
        let chosen = random.draw(|random| random.rand_i_max(count as i32)) as usize;
        if Some(chosen) != never || count <= 1 {
            return chosen;
        }
    }
}

/// `UpdateOnFrame`: an artefact that a detector has found goes out of sight again, and one that is not found gives a sign now and then.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sight {
    pub now: u32,
    pub visible: bool,
    /// `m_af_rank`: those of rank 0 stay visible.
    pub rank: u8,
    pub position: Vec3,
    pub camera: Vec3,
    /// `m_switchVisTime`: since when it is as it is. Also an answer.
    pub since: u32,
    /// Answer
    pub hides: bool,
    /// Answer
    pub blinks: bool,
}

impl Sight {
    /// Two hours of the game
    const UNSEEN: u32 = 2 * 3600 * 1000 / 10;

    pub fn decide(&mut self) {
        (self.hides, self.blinks) = (false, false);
        let now = self.now;
        let longer_than = |since: u32, time: u32| since.wrapping_add(time) < now;
        if self.visible && self.rank != 0 && longer_than(self.since, 5000) {
            self.hides = true;
            self.since = now;
        }
        if (!self.visible || self.hides) && longer_than(self.since, Self::UNSEEN) {
            self.since = now;
            self.blinks = self.position.distance_to(self.camera) > 40.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_found_artefact_hides_again() {
        let mut s = Sight { now: 5000, visible: true, rank: 2, ..Default::default() };
        s.decide();
        assert!(!s.hides);
        s.now = 5001;
        s.decide();
        assert_eq!((s.hides, s.blinks, s.since), (true, false, 5001));
    }

    #[test]
    fn the_key_only_works_for_some() {
        assert_eq!(after_key(hud::IDLE, true, false, false), hud::NONE);
        assert_eq!(after_key(hud::IDLE, true, false, true), hud::ACTIVATING);
        assert_eq!(after_key(hud::ACTIVATING, false, true, true), hud::IDLE);
        assert_eq!(after_key(hud::HIDING, false, true, true), hud::NONE);
    }
}

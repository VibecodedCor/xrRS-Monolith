//! Rockets and grenades from launchers: their shape for the physics, how long the engine burns and
//! where it pushes, what happens when they touch something, and where their flame is.
//! `CCustomRocket` and `CExplosiveRocket`. The blast itself is in [`crate::hit`].

use crate::math::{scalar, Matrix, Vec3, EPS};

// ---- states --------------------------------------------------------------------------------

/// `CCustomRocket::ERocketState`
pub const INACTIVE: u32 = 0;
pub const ENGINE: u32 = 1;
pub const FLYING: u32 = 2;
pub const COLLIDED: u32 = 3;

/// `SetLaunchParams`: when it blows up without having touched anything. `after` is in milliseconds.
pub fn blows_up_at(now: f32, after: f32) -> f32 {
    now + after / 1000.0
}

/// `StartEngine`: the state after the launch.
pub fn launched(has_engine: bool) -> u32 {
    if has_engine {
        ENGINE
    } else {
        FLYING
    }
}

/// `PlayContact`: whether it stops here for good.
pub fn stops(state: u32, touched: bool) -> bool {
    touched && state != COLLIDED
}

/// What a frame has to do.
pub const RUN_ENGINE: u32 = 1;
/// Move the light, the flame and the sound along.
pub const MOVE_EFFECTS: u32 = 2;

/// `UpdateCL`
pub fn frame(state: u32) -> u32 {
    match state {
        ENGINE => RUN_ENGINE | MOVE_EFFECTS,
        FLYING => MOVE_EFFECTS,
        _ => 0,
    }
}

/// `UpdateCL`, after everything has moved: whether its time is over.
pub fn is_late(state: u32, until: f32, now: f32) -> bool {
    matches!(state, ENGINE | FLYING) && until < now
}

/// `UpdateEngine`: the milliseconds left, or nothing if the engine has to stop.
pub fn burn(left: i32, time: u32) -> Option<i32> {
    (left > 0).then(|| left.wrapping_sub(time as i32))
}

/// `CExplosiveRocket::Contact`: whether touching something sets it off. One that was only dropped
/// stays whole.
pub fn explodes(state: u32, was_launched: bool) -> bool {
    state != COLLIDED && was_launched
}

// ---- contact -------------------------------------------------------------------------------

/// `ObjectContactCallback`: whether a touch counts. Not one with grass or water, not a second one,
/// and never one with who has fired it, or before anybody has.
pub fn counts(passable: bool, touched: bool, is_owner: bool, has_owner: bool) -> bool {
    !passable && !touched && !is_owner && has_owner
}

/// `ObjectContactCallback`: where it is when it has gone through a wall within one step.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BackOut {
    /// Where it was, and then where it blows up.
    pub place: Vec3,
    pub speed: Vec3,
    /// Of the wall.
    pub normal: Vec3,
    /// How far behind the wall it is.
    pub depth: f32,
}

impl BackOut {
    /// Back along its way to the wall, and a tenth further.
    pub fn decide(&mut self) {
        if self.speed.square_magnitude() > EPS {
            let dir = self.speed.normalize();
            let way = self.depth / dir.dot(self.normal);
            self.place = self.place.sub(dir.mul(way * 1.1));
        }
    }
}

// ---- physics -------------------------------------------------------------------------------

/// `create_physic_shell`: a box along the longest side of the model, half as wide as that, with a
/// ball at each end.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Body {
    pub center: Vec3,
    /// Half the model's box, and then half the body's.
    pub half: Vec3,
    pub front: Vec3,
    pub front_radius: f32,
    pub back: Vec3,
    pub back_radius: f32,
}

impl Body {
    pub fn decide(&mut self) {
        let h = &mut self.half;
        let longest = match (h.x > h.y, h.x > h.z, h.y > h.z) {
            (true, true, _) => 0,
            (false, _, true) => 1,
            _ => 2,
        };
        let (axis, radius);
        match longest {
            0 => {
                axis = Vec3::new(1.0, 0.0, 0.0).mul(h.x);
                radius = scalar::min(h.y, h.z);
                (h.y, h.z) = (h.y / 2.0, h.z / 2.0);
            }
            1 => {
                axis = Vec3::new(0.0, 1.0, 0.0).mul(h.y);
                radius = scalar::min(h.x, h.z);
                (h.x, h.z) = (h.x / 2.0, h.z / 2.0);
            }
            _ => {
                axis = Vec3::new(0.0, 0.0, 1.0).mul(h.z);
                radius = scalar::min(h.y, h.x);
                (h.x, h.y) = (h.x / 2.0, h.y / 2.0);
            }
        }
        self.front = self.center.add(axis);
        self.front_radius = radius * 1.4142;
        self.back = self.center.sub(axis);
        self.back_radius = radius / 2.0;
    }
}

/// `UpdateEnginePh`: an impulse for one step of the physics.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Push {
    /// The way it points or flies, and then the one of the impulse.
    pub dir: Vec3,
    /// The engine's, for a second, and then this step's.
    pub impulse: f32,
    /// How long a step is.
    pub step: f32,
}

impl Push {
    /// Twice as strong as the config says, because half of it is taken back by [`Push::against`].
    pub fn along(&mut self) {
        self.dir = self.dir.normalize();
        self.impulse = (1.0 + 1.0) * (self.impulse * self.step);
    }

    /// Against the way it flies, at its tail, which turns it to where it flies to.
    pub fn against(&mut self) {
        self.dir = self.dir.normalize_safe().neg();
        self.impulse *= self.step;
    }

    /// Up, or it would come down too soon.
    pub fn up(&mut self) {
        self.dir = Vec3::new(0.0, 1.0, 0.0);
        self.impulse *= self.step;
    }
}

/// `CExplosiveRocket::net_Spawn`: how big the thing is that explodes, from the size of the model.
pub fn blast_size(model: Vec3) -> Vec3 {
    let longest = scalar::max(scalar::max(model.x, model.y), model.z);
    Vec3::new(longest, longest, longest).mul(3.0)
}

// ---- effects -------------------------------------------------------------------------------

/// `UpdateParticles`: where the flame is.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Flame {
    /// The rocket's, and then a metre behind it, looking back.
    pub place: Matrix,
    /// The one from the last time, and then the new one.
    pub speed: Vec3,
    /// Of the rocket now.
    pub now: Vec3,
}

impl Flame {
    pub fn decide(&mut self) {
        self.speed = self.speed.add(self.now).mul(0.5);
        let back = self.place.k.mul(-1.0);
        let (up, right) = back.orthonormal_basis();
        self.place = Matrix::from_axes(right, up, back, self.place.c.add(back.normalize_safe()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flies_until_it_touches_something() {
        assert_eq!((launched(true), launched(false)), (ENGINE, FLYING));
        assert_eq!(frame(ENGINE), RUN_ENGINE | MOVE_EFFECTS);
        assert_eq!((frame(INACTIVE), frame(COLLIDED)), (0, 0));
        assert!(stops(FLYING, true) && !stops(COLLIDED, true) && !stops(ENGINE, false));
        assert!(is_late(FLYING, 1.0, 2.0) && !is_late(INACTIVE, 1.0, 2.0) && !is_late(ENGINE, 2.0, 2.0));
    }

    #[test]
    fn the_engine_stops_the_frame_after_it_is_empty() {
        assert_eq!(burn(10, 30), Some(-20));
        assert_eq!(burn(-20, 30), None);
    }

    #[test]
    fn comes_back_through_the_wall() {
        let mut b = BackOut {
            place: Vec3::new(0.0, 0.0, 1.0),
            speed: Vec3::new(0.0, 0.0, 50.0),
            normal: Vec3::new(0.0, 0.0, -1.0),
            depth: -1.0,
        };
        b.decide();
        assert!((b.place.z + 0.1).abs() < 1e-6);
    }

    #[test]
    fn the_body_lies_along_the_longest_side() {
        let mut b = Body {
            center: Vec3::ZERO,
            half: Vec3::new(0.1, 0.2, 0.5),
            front: Vec3::ZERO,
            front_radius: 0.0,
            back: Vec3::ZERO,
            back_radius: 0.0,
        };
        b.decide();
        assert_eq!((b.half, b.front.z, b.back.z), (Vec3::new(0.05, 0.1, 0.5), 0.5, -0.5));
        assert_eq!(b.back_radius, 0.05);
    }
}

//! What is fixed to a joint and turns to a target: the search light, the gun on a car and the
//! machine gun somebody stands at. `SProjectorControl`, `CCarWeapon` and
//! `CWeaponStatMgun`. The search light itself is in [`crate::lamps::projector`]. How hot a gun gets, how its bullets spread and how it is loaded is in
//! [`crate::weapon`].

use crate::math::{angle, crt, scalar, Matrix, Vec2, Vec3, EPS_L, PI};

// ---- aiming --------------------------------------------------------------------------------

/// How a mount turns.
pub const TURNS: u32 = 0;
/// The machine gun is loaded: straight ahead, but still to the same side.
pub const RELOADS: u32 = 1;
pub const STAYS: u32 = 2;

/// `UpdateBarrelDir`, `SProjectorControl::UpdateCL`. Of all pairs the first one is up and down, the
/// second one left and right.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Aim {
    /// Where the thing is.
    pub place: Matrix,
    /// From the model to the joints.
    pub to_joints: [Matrix; 2],
    /// Where it shall look, in the world.
    pub dir: Vec3,
    /// Or left and right, up and down, in the model.
    pub angles: Vec2,
    pub by_angles: u32,
    /// A gun on a car. Its second joint sits on the first one, and it does not know about limits that
    /// go all the way around.
    pub on_car: u32,
    /// [`TURNS`], [`RELOADS`] or [`STAYS`]
    pub how: u32,
    /// The angles of the joints in the model.
    pub straight: Vec2,
    pub limits: [Vec2; 2],
    pub slowest: Vec2,
    pub fastest: Vec2,
    pub time: f32,
    /// The angles, and then the new ones.
    pub now: Vec2,
    /// Answer
    pub target: Vec2,
    /// Answer: whether it is nearly there.
    pub ready: u32,
}

impl Aim {
    pub fn decide(&mut self) {
        let dir = if self.by_angles != 0 { Vec3::from_hp(self.angles.x, self.angles.y) } else { self.place.invert().transform_dir(self.dir) };
        let [up_down, left_right] = self.limits;
        if dir.square_magnitude() == 0.0 {
            // Nobody has said where yet. The old code divided by zero and the joints were gone for good.
            self.target = self.now;
        } else if self.on_car != 0 {
            let dir = self.to_joints[0].transform_dir(dir).normalize();
            let up = angle::normalize_signed(self.straight.x - dir.p());
            let dir = self.to_joints[1].transform_dir(dir).normalize();
            let side = angle::normalize_signed(self.straight.y - dir.h());
            self.target.x = scalar::clamp(up, -up_down.y, -up_down.x);
            self.target.y = scalar::clamp(side, -left_right.y, -left_right.x);
        } else {
            let dir = self.to_joints[1].transform_dir(dir).normalize();
            let up = angle::normalize_signed(self.straight.x - dir.p());
            let side = angle::normalize_signed(self.straight.y - dir.h());
            self.target.x = scalar::clamp(up, -up_down.y, -up_down.x);
            self.target.y = limit_side(side, self.now.y, -left_right.y, -left_right.x);
        }
        match self.how {
            TURNS => {
                let turn = |now, target, slowest, fastest| angle::inertion_var(now, target, slowest, fastest, PI, self.time);
                let x = turn(self.now.x, self.target.x, self.slowest.x, self.fastest.x);
                let y = turn(self.now.y, self.target.y, self.slowest.y, self.fastest.y);
                self.now = Vec2::new(x, y);
            }
            RELOADS => self.now.x = self.straight.x,
            _ => (),
        }
        let close = scalar::deg2rad(5.0);
        self.ready = (scalar::similar(self.now.x, self.target.x, close) && scalar::similar(self.now.y, self.target.y, close)) as u32;
    }
}

/// `ClampRotationHorz`: to the nearest of two limits, unless it can go all the way around. If the
/// short way there is through the back, where it can't go, it goes back to the middle first.
pub fn limit_side(target: f32, now: f32, low: f32, high: f32) -> f32 {
    if !(low.abs() < PI || high.abs() < PI) {
        return target;
    }
    let mut to = target;
    if to < low || to > high {
        to = if angle::difference(to, low) < angle::difference(to, high) { low } else { high };
    }
    if (to - now).abs() >= PI {
        0.0
    } else {
        to
    }
}

/// `SetTraverseLimitHorz`, `SetTraverseLimitVert`: the joint's limits from two in degrees that a
/// script gives, the lower one first. Zero is always between them.
pub fn limits(degrees: Vec2, most: f32) -> Vec2 {
    let low = scalar::deg2rad(-degrees.y);
    let high = scalar::deg2rad(-degrees.x);
    let low = if 0.0 < low { 0.0 } else { low };
    let high = if high < 0.0 { 0.0 } else { high };
    Vec2::new(scalar::clamp(low, -most, most), scalar::clamp(high, -most, most))
}

/// `SetParam`: the direction to a place.
pub fn look_at(target: Vec3, from: Vec3) -> Vec3 {
    target.sub(from).normalize_safe()
}

/// `CCarWeapon::FireDirDiff`: degrees between where the gun looks and where it shall look.
pub fn away(now: Vec2, target: Vec2) -> f32 {
    let now = Vec3::new(now.x, now.y, 0.0).normalize_safe();
    let target = Vec3::new(target.x, target.y, 0.0).normalize_safe();
    scalar::rad2deg(crt::acosf(now.dot(target)))
}

/// Where bullets come from.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Muzzle {
    pub place: Matrix,
    /// The bone in the model, and then in the world.
    pub bone: Matrix,
    /// Answer
    pub at: Vec3,
    /// Answer
    pub dir: Vec3,
    /// Answer
    pub up: Vec3,
}

impl Muzzle {
    pub fn decide(&mut self) {
        self.bone = self.place.mul_43(&self.bone);
        self.at = self.bone.transform_tiny(Vec3::ZERO);
        self.dir = self.bone.transform_dir(Vec3::new(0.0, 0.0, 1.0));
        self.up = self.bone.transform_dir(Vec3::new(0.0, 1.0, 0.0));
    }
}

// ---- the machine gun's states --------------------------------------------------------------

/// `CWeaponStatMgun::eState`
pub const IDLE: u32 = 0;
pub const FIRES: u32 = 1;
pub const IS_LOADED: u32 = 2;

/// What somebody wants of it.
pub const TRIGGER: u32 = 0;
pub const HOLD: u32 = 1;
pub const LOAD: u32 = 2;

/// What happens then.
pub const NOTHING: u32 = 0;
pub const STOP: u32 = 1;
pub const FIRE: u32 = 2;
pub const RELOAD: u32 = 3;
/// Somebody takes hold of it, or lets go.
pub const TAKE: u32 = 4;
pub const LET_GO: u32 = 5;

/// `CWeaponStatMgun::Action`
pub fn action(what: u32, on: bool, state: u32, is_held: bool) -> u32 {
    match what {
        TRIGGER if on && state == IDLE => FIRE,
        TRIGGER if !on && state == FIRES => STOP,
        HOLD if on && !is_held => TAKE,
        HOLD if !on && is_held => LET_GO,
        LOAD if state == IDLE || state == FIRES => RELOAD,
        _ => NOTHING,
    }
}

/// `CCarWeapon::UpdateFire`: whether a gun that aims by itself pulls the trigger.
pub fn pulls_trigger(by_itself: bool, ready: bool) -> u32 {
    match (by_itself, ready) {
        (false, _) => NOTHING,
        (true, false) => STOP,
        (true, true) => FIRE,
    }
}

/// `UpdateSound`: whether the joints are heard. The sound goes on without a break and is only silent
/// while nothing turns.
pub const PLAYS: u32 = 1;
pub const IS_LOUD: u32 = 2;

pub fn sound(is_held: bool, state: u32, heard: [bool; 2], now: Vec2, target: Vec2) -> u32 {
    if !is_held || !(state == IDLE || state == FIRES) {
        return 0;
    }
    let turns = heard[0] && !scalar::similar(now.x, target.x, EPS_L) || heard[1] && !scalar::similar(now.y, target.y, EPS_L);
    if turns {
        PLAYS | IS_LOUD
    } else {
        PLAYS
    }
}

// ---- the machine gun's cameras -------------------------------------------------------------

/// `IsCameraZoom`
pub fn is_zoomed(state: u32, wants: bool) -> bool {
    wants && (state == IDLE || state == FIRES)
}

/// `OnCameraChange`: left and right, up and down, for the other camera. The one at the gun turns with
/// it, the one behind it does not.
pub fn other_camera(from_gun: bool, now: Vec2, place: &Matrix) -> Vec2 {
    let (h, p, _) = place.hpb();
    if from_gun {
        Vec2::new(now.x - h, now.y - p)
    } else {
        Vec2::new(now.x + h, now.y + p)
    }
}

/// `UpdateCamera`: where to aim for what is in the middle of the screen, at least 30 metres away.
pub fn camera_aims(from: Vec3, dir: Vec3, range: f32) -> Vec3 {
    let range = if range < 30.0 { 30.0 } else { range };
    from.mad(dir, range).sub(from).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_in_its_limits() {
        assert_eq!(limit_side(2.0, 0.0, -1.0, 1.0), 1.0);
        assert_eq!(limit_side(-3.0, 0.0, -1.0, 1.0), -1.0);
        assert_eq!(limit_side(0.5, 0.0, -1.0, 1.0), 0.5);
        // All the way around
        assert_eq!(limit_side(3.0, -3.0, -PI, PI), 3.0);
        // Not through the back
        assert_eq!(limit_side(3.0, -3.0, -PI, 3.1), 0.0);
        assert_eq!(limits(Vec2::new(-90.0, 45.0), PI), Vec2::new(-scalar::deg2rad(45.0), scalar::deg2rad(90.0)));
        assert_eq!(limits(Vec2::new(10.0, -400.0), PI), Vec2::new(0.0, 0.0));
    }

    #[test]
    fn a_gun_that_is_loaded_does_not_fire() {
        assert_eq!(action(TRIGGER, true, IDLE, true), FIRE);
        assert_eq!(action(TRIGGER, true, IS_LOADED, true), NOTHING);
        assert_eq!(action(LOAD, false, IS_LOADED, true), NOTHING);
        assert_eq!((action(HOLD, true, IDLE, false), action(HOLD, true, IDLE, true)), (TAKE, NOTHING));
        assert!(is_zoomed(FIRES, true) && !is_zoomed(IS_LOADED, true));
        assert_eq!(pulls_trigger(true, false), STOP);
    }

    #[test]
    fn turns_to_a_target() {
        let mut a = Aim {
            place: Matrix::IDENTITY,
            to_joints: [Matrix::IDENTITY; 2],
            dir: Vec3::new(1.0, 0.0, 1.0),
            angles: Vec2::new(0.0, 0.0),
            by_angles: 0,
            on_car: 0,
            how: TURNS,
            straight: Vec2::new(0.0, 0.0),
            limits: [Vec2::new(-0.5, 0.5), Vec2::new(-2.0, 2.0)],
            slowest: Vec2::new(1.0, 1.0),
            fastest: Vec2::new(1.0, 1.0),
            time: 0.1,
            now: Vec2::new(0.0, 0.0),
            target: Vec2::new(0.0, 0.0),
            ready: 0,
        };
        a.decide();
        assert!((a.target.y - PI / 4.0).abs() < 1e-5 && (a.now.y - 0.1).abs() < 1e-5);
        assert_eq!(a.ready, 0);
        for _ in 0..10 {
            a.decide();
        }
        assert_eq!(a.ready, 1);

        let before = a.now;
        a.dir = Vec3::ZERO;
        a.decide();
        assert_eq!((a.now, a.target), (before, before));
    }
}

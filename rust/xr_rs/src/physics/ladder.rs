//! Characters on ladders, ported from `src/xrPhysics/ElevatorState.cpp`: getting on and off, which
//! way a character climbs and what pushes it there.
//!
//! Where the ladder is, seen from the character, is a [`View`], which [`Rungs`] fill in. The answer is a [`Step`],
//! which [`super::figure`] carries out.
//!
//! A character cannot change its [`State`] twice in the same millisecond at the same place
//! ([`Step::switch`]). So of several changes in one go only the first happens, and nothing changes at
//! all for one that stands where it last changed, in the first millisecond.

use crate::math::scalar::is_zero;
use crate::math::{Matrix, Vec3, EPS_L, EPS_S, PI, SQRT1_2};
use std::ffi::c_void;

/// `getting_on_dist`
const GET_ON: f32 = 0.3;
/// `stop_climbing_dist`
const STOP_CLIMBING: f32 = 0.1;
/// `out_dist`: further away from the ladder than this, it is forgotten.
const OUT: f32 = 1.5;
/// `look_angle_cosine`: 22.5 degrees
const LOOKS_AT: f32 = 0.923_879_5;
/// `lookup_angle_sine`: 20 degrees. Looking down by more turns the way up into the way down.
const LOOK_DOWN: f32 = 0.342_020_14;
/// `depart_dist`, `depart_time`: how far or how many milliseconds until a character that lets go is off.
const LET_GO: (f32, u32) = (2.0, 3000);

/// `Estate`. The numbers are known to the C++ side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum State {
    /// Close to a ladder
    None = 0,
    NearUp = 1,
    NearDown = 2,
    ClimbingUp = 3,
    ClimbingDown = 4,
    /// Letting go
    Depart = 5,
    NoLadder = 6,
}

impl State {
    pub(super) fn climbs(self) -> bool {
        matches!(self, State::ClimbingUp | State::ClimbingDown)
    }
}

/// A direction of length 1, or 0 0 0, and how far it is
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Way {
    pub dir: Vec3,
    pub dist: f32,
}

/// A character and a ladder. Every way starts at the character's feet.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub foot: Vec3,
    /// Where the player or AI wants to go
    pub accel: Vec3,
    pub camera: Vec3,
    pub velocity: Vec3,
    pub foot_radius: f32,
    pub mass: f32,
    pub gravity: f32,
    /// Milliseconds
    pub now: u32,
    /// Out of the wall
    pub normal: Vec3,
    /// Up the ladder
    pub up: Vec3,
    /// To the plane of the ladder
    pub to_plane: Vec3,
    pub plane_dist: f32,
    pub lower: Way,
    pub upper: Way,
    pub axis: Way,
    /// Along the ladder to its ends
    pub up_to_end: f32,
    pub down_to_end: f32,
    pub touches: bool,
    /// On the side to climb on, and that by 0.1 more
    pub before: bool,
    pub well_before: bool,
}

/// A ladder of the game (`XrRsPhRungs`), which stays where it is as long as anybody knows it
#[repr(C)]
pub struct Rungs {
    /// Where its object is. Its middle
    pub at: *const Matrix,
    /// From there to the upper end, to one side and to the front, each as long as it is far.
    pub axis: Vec3,
    pub side: Vec3,
    pub norm: Vec3,
    pub material: u16,
    /// `IPhysicsShellHolder`
    pub holder: *mut c_void,
}

const _: () = assert!(size_of::<Rungs>() == 56 && std::mem::offset_of!(Rungs, holder) == 48);

/// The feet of somebody
#[derive(Clone, Copy)]
pub struct Feet {
    pub at: Vec3,
    pub radius: f32,
}

/// `to_mag_and_dir`
pub fn length_and_way(v: Vec3) -> (f32, Vec3) {
    let length = v.magnitude();
    (length, if is_zero(length, EPS_S) { Vec3::ZERO } else { v.mul(1.0 / length) })
}

fn way(v: Vec3) -> Way {
    let (dist, dir) = length_and_way(v);
    Way { dir, dist }
}

/// How far below the lower end the feet may be.
const BELOW: f32 = 0.2;
/// How far from the plane, besides the thickness of the ladder and the size of the feet.
const FROM_PLANE: f32 = 0.05;

impl Rungs {
    fn middle(&self) -> Vec3 {
        // SAFETY: the object is there as long as this.
        unsafe { (&raw const (*self.at).c).read_unaligned() }
    }

    fn lower(&self) -> Vec3 {
        self.middle().sub(self.axis).add(self.norm)
    }

    fn upper(&self) -> Vec3 {
        self.middle().add(self.axis).add(self.norm)
    }

    /// `DToAxis`
    fn to_axis(&self, feet: &Feet) -> Vec3 {
        let (length, middle) = (self.axis.magnitude(), self.middle());
        let along = feet.at.sub(middle).dot(self.axis) / length;
        self.axis.mul(along / length).add(middle).sub(feet.at)
    }

    /// `DToPlain`
    fn to_plane(&self, feet: &Feet) -> Vec3 {
        let (_, norm) = length_and_way(self.norm);
        norm.mul(norm.dot(self.to_axis(feet)))
    }

    /// `DDToAxis`
    pub fn distance(&self, feet: &Feet) -> f32 {
        self.to_axis(feet).magnitude()
    }

    /// `AxDistToUpperP`, `AxDistToLowerP`: above 0 as long as the feet are not above the upper or below the lower end
    fn up_to_upper(&self, feet: &Feet) -> f32 {
        length_and_way(self.axis).1.dot(self.upper().sub(feet.at))
    }

    fn down_to_lower(&self, feet: &Feet) -> f32 {
        -length_and_way(self.axis).1.dot(self.lower().sub(feet.at))
    }

    /// `InTouch`: close enough to climb
    fn touches(&self, feet: &Feet) -> bool {
        let (_, side) = length_and_way(self.side);
        length_and_way(self.to_plane(feet)).0 < feet.radius + self.norm.magnitude() + FROM_PLANE
            && side.dot(self.to_axis(feet)).abs() < self.side.magnitude()
            && self.down_to_lower(feet) > -BELOW
            && self.up_to_upper(feet) + feet.radius > 0.0
    }

    /// `BeforeLadder`: on the side from which it can be climbed
    pub fn is_before(&self, feet: &Feet, tolerance: f32) -> bool {
        let (width, norm) = length_and_way(self.norm);
        self.to_axis(feet).dot(norm) < -(width + feet.radius / 2.0 + tolerance)
    }

    /// All of a [`View`] that depends on the ladder
    pub fn seen_from(&self, feet: &Feet, v: &mut View) {
        v.normal = self.norm;
        v.up = length_and_way(self.axis).1;
        v.to_plane = self.to_plane(feet);
        v.plane_dist = v.to_plane.magnitude();
        v.lower = way(self.lower().sub(feet.at));
        v.upper = way(self.upper().sub(feet.at));
        v.axis = way(self.to_axis(feet));
        v.up_to_end = self.up_to_upper(feet);
        v.down_to_end = self.down_to_lower(feet);
        v.touches = self.touches(feet);
        v.before = self.is_before(feet, 0.0);
        v.well_before = self.is_before(feet, 0.1);
    }
}

/// What happens to a character on a ladder.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub state: State,
    /// Where and when the state last changed
    pub start: Vec3,
    pub since: u32,
    /// 0 turns gravity off for the character, 1 on, -1 leaves it.
    pub gravity: i32,
    pub force_count: u32,
    pub forces: [Vec3; 2],
    /// The character is done with this ladder.
    pub leaves: bool,
}

/// What a character remembers about ladders
#[repr(C)]
pub struct Climb {
    pub(super) state: State,
    /// Where and when the state last changed
    pub(super) start: Vec3,
    pub(super) since: u32,
    /// `CPHLeaderGeomShell`: the one that it is at
    pub(super) ladder: *const Rungs,
}

impl Climb {
    /// Nothing happens yet.
    pub(super) fn step(&self) -> Step {
        Step {
            state: self.state,
            start: self.start,
            since: self.since,
            gravity: -1,
            force_count: 0,
            forces: [Vec3::ZERO; 2],
            leaves: false,
        }
    }
}

/// `dXZDotNormalized`: the cosine between two directions seen from above
fn cos_from_above(a: Vec3, b: Vec3) -> f32 {
    (a.x * b.x + a.z * b.z) / ((a.x * a.x + a.z * a.z) * (b.x * b.x + b.z * b.z)).sqrt()
}

impl View {
    /// `ClimbDirection`: above 0 for up
    fn climb_direction(&self) -> f32 {
        let dir = self.accel.dot(self.to_plane);
        if dir > EPS_L {
            dir * (self.camera.y + LOOK_DOWN)
        } else {
            dir
        }
    }

    fn looks_along(&self, dir: Vec3) -> bool {
        cos_from_above(dir, self.camera) > LOOKS_AT
    }
}

impl Step {
    /// `SwitchState`
    pub fn switch(&mut self, to: State, foot: Vec3, now: u32) {
        let (dist, time) = if (self.state, to) == (State::Depart, State::NoLadder) { LET_GO } else { (0.0, 0) };
        if !(dist < foot.sub(self.start).magnitude() || time < now.wrapping_sub(self.since)) {
            return;
        }
        if self.state.climbs() != to.climbs() {
            self.gravity = i32::from(!to.climbs());
        }
        self.start = foot;
        self.since = now;
        self.state = to;
    }

    fn go(&mut self, to: State, v: &View) {
        self.switch(to, v.foot, v.now);
    }

    fn push(&mut self, force: Vec3) {
        self.forces[self.force_count as usize] = force;
        self.force_count += 1;
    }

    /// `PhTune`. Some characters may not use ladders.
    pub fn tune(&mut self, v: &View, allowed: bool) {
        match self.state {
            State::NoLadder => self.leaves = true,
            _ if !allowed => self.depart(v),
            State::None => self.close(v),
            State::NearUp => self.near_up(v),
            State::NearDown => self.near_down(v),
            State::ClimbingUp => self.climbing_up(v),
            State::ClimbingDown => self.climbing_down(v),
            State::Depart => self.depart(v),
        }
    }

    /// Near the end that is closer, if it is close enough
    fn near_an_end(&mut self, v: &View) {
        let (end, to) = if v.lower.dist < v.upper.dist { (v.lower, State::NearDown) } else { (v.upper, State::NearUp) };
        if GET_ON + v.foot_radius > end.dist {
            self.go(to, v);
        }
    }

    /// `UpdateStNone`
    fn close(&mut self, v: &View) {
        if v.before && v.touches && v.looks_along(v.to_plane) {
            self.go(if v.climb_direction() > 0.0 { State::ClimbingUp } else { State::ClimbingDown }, v);
        } else {
            self.near_an_end(v);
        }
    }

    /// `UpdateStNearUp`
    fn near_up(&mut self, v: &View) {
        if v.touches && v.camera.y < -PI / 20.0 && v.plane_dist > v.foot_radius / 3.0 && v.well_before {
            self.go(State::ClimbingDown, v);
        }
        if v.upper.dist - v.foot_radius > OUT {
            self.go(State::NoLadder, v);
        }
    }

    /// `UpdateStNearDown`
    fn near_down(&mut self, v: &View) {
        let to = v.lower.dir;
        if v.touches && v.looks_along(to) && to.dot(v.accel) > 0.0 && v.climb_direction() > 0.0 && v.before {
            self.go(State::ClimbingUp, v);
        }
        if v.lower.dist - v.foot_radius > OUT {
            self.go(State::NoLadder, v);
        }
    }

    /// The start of both climbing states: letting go by walking off to the side. Returns how much the
    /// character wants to move.
    fn walks_off(&mut self, v: &View) -> f32 {
        let wish = way(v.accel);
        let aside = (-wish.dir.dot(v.normal.normalize())).abs() < SQRT1_2;
        if !is_zero(v.axis.dist, EPS_S) && !is_zero(wish.dist, EPS_S) && aside {
            self.go(State::Depart, v);
        }
        wish.dist
    }

    /// `UpdateClimbingCommon`: pushes a character that stands still and has got through the ladder
    /// back to it.
    fn stay_on(&mut self, v: &View, wish: f32) {
        if v.axis.dist - v.foot_radius > OUT {
            self.go(State::NoLadder, v);
        }
        if is_zero(wish, EPS_S) && v.axis.dir.dot(v.normal) < 0.0 {
            self.push(v.axis.dir.mul(v.mass * v.gravity));
        }
    }

    /// `UpdateStClimbingDown`
    fn climbing_down(&mut self, v: &View) {
        if v.climb_direction() > 0.0 && v.before {
            self.go(State::ClimbingUp, v);
        }
        let wish = self.walks_off(v);
        if v.down_to_end - v.foot_radius < STOP_CLIMBING {
            self.go(State::NearDown, v);
        }
        self.stay_on(v, wish);
        if v.up_to_end < -v.foot_radius {
            self.go(State::NoLadder, v);
        }
        if v.velocity.y > EPS_S {
            self.push(Vec3::new(0.0, -v.mass * v.gravity, 0.0));
        }
    }

    /// `UpdateStClimbingUp`
    fn climbing_up(&mut self, v: &View) {
        if v.climb_direction() < 0.0 && v.before {
            self.go(State::ClimbingDown, v);
        }
        let wish = self.walks_off(v);
        if v.up_to_end + v.foot_radius < STOP_CLIMBING {
            self.go(State::NearUp, v);
        }
        self.stay_on(v, wish);
    }

    /// `UpdateDepart`
    fn depart(&mut self, v: &View) {
        self.near_an_end(v);
        self.go(State::NoLadder, v);
    }
}

/// `GetControlDir`: where the character's feet push it. `dir` is where they would without the ladder.
/// None: nowhere.
pub fn control_dir(state: State, v: &View, dir: Vec3) -> Option<Vec3> {
    let towards = |end: Way| {
        if v.looks_along(end.dir) && !is_zero(end.dist, EPS_L) && v.accel.dot(end.dir) > 0.0 {
            end.dir
        } else {
            dir
        }
    };
    match state {
        State::Depart | State::NoLadder | State::None => Some(dir),
        State::NearUp => Some(towards(v.upper)),
        State::NearDown => Some(towards(v.lower)),
        State::ClimbingUp => Some(v.up.add(v.axis.dir).normalize()),
        State::ClimbingDown => {
            (v.before || v.axis.dir.dot(dir) > 0.0).then(|| v.up.neg().add(v.axis.dir).normalize())
        }
    }
}

/// `GetJumpDir`: away from the wall, and to the side if that is where the character wants to go.
/// `side` is across the ladder.
pub fn jump_dir(accel: Vec3, normal: Vec3, side: Vec3) -> Vec3 {
    let aside = accel.normalize_safe().dot(side);
    if aside.abs() > SQRT1_2 {
        normal.add(if aside < 0.0 { side.neg() } else { side }).normalize_safe()
    } else {
        normal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(size_of::<View>(), 164);
        assert_eq!(size_of::<Step>(), 56);
    }

    #[test]
    fn who_can_climb() {
        let at = Matrix::translate(Vec3::new(0.0, 3.0, 0.0));
        let (axis, side, norm) = (Vec3::new(0.0, 3.0, 0.0), Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.2));
        let ladder = Rungs { at: &at, axis, side, norm, material: 0, holder: std::ptr::null_mut() };
        let feet = |x, y, z| Feet { at: Vec3::new(x, y, z), radius: 0.3 };
        assert!(ladder.touches(&feet(0.0, 1.0, 0.5)) && !ladder.touches(&feet(0.0, 1.0, 0.6)));
        assert!(!ladder.touches(&feet(0.6, 1.0, 0.5)) && !ladder.touches(&feet(0.0, 6.4, 0.5)));
        assert!(ladder.is_before(&feet(0.0, 1.0, 0.4), 0.0) && !ladder.is_before(&feet(0.0, 1.0, -0.4), 0.0));
        assert_eq!(ladder.up_to_upper(&feet(0.0, 1.0, 0.2)), 5.0);
        assert_eq!(way(ladder.to_axis(&feet(0.0, 1.0, 0.2))).dir, Vec3::new(0.0, 0.0, -1.0));
    }

    #[test]
    fn letting_go_takes_three_seconds_or_two_metres() {
        let start = Step {
            state: State::ClimbingUp,
            start: Vec3::ZERO,
            since: 0,
            gravity: -1,
            force_count: 0,
            forces: [Vec3::ZERO; 2],
            leaves: false,
        };
        let mut s = start;
        s.switch(State::Depart, Vec3::ZERO, 10);
        assert_eq!((s.state, s.gravity), (State::Depart, 1));
        s.switch(State::NoLadder, Vec3::new(1.9, 0.0, 0.0), 3010);
        assert_eq!(s.state, State::Depart);
        s.switch(State::NoLadder, Vec3::new(1.9, 0.0, 0.0), 3011);
        assert_eq!(s.state, State::NoLadder);
    }
}

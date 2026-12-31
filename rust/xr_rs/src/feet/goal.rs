//! `CIKLimb::SetNewGoal` and `ik_limb_state.cpp`: where a foot goes in this frame. A foot that the animation has
//! on the ground stays where it came down. When it leaves the ground, or has to be put elsewhere, it goes there
//! with a speed that grows.

use super::ground::Hit;
use super::shape::{Foot, Place, TOE};
use super::world::Frame;
use crate::math::{Matrix, Vec3, EPS_L};
use crate::physics::movement::{clamp_change, difference};
use core::f32::consts::PI;

/// `blend_accel_l`, `blend_accel_a`
const FASTER: (f32, f32) = (10.0, 40.0);
/// `linear_tolerance`, `angualar_tolerance`: this near is there.
const NEAR: (f32, f32) = (0.0000001, 0.00005);
/// `unstuck_time_delta_min`, `unstuck_time_delta_max`: how long a foot stands before it corrects its place, in ms
const STANDS: (i32, i32) = (500, 1200);
/// `unstuck_tolerance_linear`, `unstuck_tolerance_angular`: further from the animation it does so at once.
const STUCK: (f32, f32) = (0.3, PI / 4.0);
/// `UCalc_Interval`
const OLD: u32 = 100;

/// `calculate_state`: a foot in a frame.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct State {
    pub time: u32,
    pub unstuck_time: u32,
    pub goal: Place,
    pub blend_to: Place,
    /// Of the bone in charge in the animation, in the world
    pub anim: Matrix,
    /// Where the foot stands
    pub stands: Place,
    /// `b2tob3`: the toe bone in the foot bone
    pub toe: Matrix,
    pub pick: Vec3,
    pub speed: f32,
    pub turn_speed: f32,
    /// The animation has it on the ground.
    pub foot_step: u32,
    pub idle: u32,
    pub blending: u32,
    /// The bone in charge
    pub bone: u32,
}

impl State {
    pub const NEW: State = State {
        time: 0,
        unstuck_time: u32::MAX,
        goal: Place::NONE,
        blend_to: Place::NONE,
        anim: Matrix::IDENTITY,
        stands: Place::NONE,
        toe: Matrix::IDENTITY,
        pick: Vec3::new(0.0, -1.0, 0.0),
        speed: 0.0,
        turn_speed: 0.0,
        foot_step: 0,
        idle: 0,
        blending: 0,
        bone: u16::MAX as u32,
    };

    /// `state_valide`: the frame was not long ago.
    pub fn is_fresh(&self, frame: &Frame) -> bool {
        frame.now_ms <= self.time.wrapping_add(OLD).wrapping_add(frame.frame_ms)
    }
    /// `to_ref_bone`: a pose of this frame for the bone that is in charge now.
    pub fn for_bone(&self, bone: u32, m: &Matrix) -> Matrix {
        if self.bone == bone {
            return *m;
        }
        m.mul_43(&if bone == TOE { self.toe } else { self.toe.invert() })
    }
    fn place_for(&self, bone: u32, place: &Place) -> Place {
        Place { state: place.state, m: self.for_bone(bone, &place.m) }
    }
}

/// `clamp_change`, but says whether it is there: then the pose stays as it was.
fn go(to: &mut Matrix, from: &Matrix, most: (f32, f32), near: (f32, f32)) -> bool {
    match clamp_change(to, from, most.0, most.1, near.0, near.1) {
        Some(m) => {
            *to = m;
            false
        }
        None => true,
    }
}

/// `SetNewGoal`
#[derive(Clone, Copy, Debug)]
pub struct Goal {
    foot: Foot,
    /// The ground
    hit: Hit,
    /// The frame before
    before: State,
    /// `ik_anim_state::glue`
    glue: bool,
    /// Also an answer
    pub state: State,
    /// How far the foot goes in this frame
    way: f32,
    /// How far it turns
    turn: f32,
    /// Answer: how far the ground moves it
    pub shift: Vec3,
}

impl Goal {
    pub fn new(foot: Foot, hit: Hit, before: State, glue: bool, state: State) -> Goal {
        Goal { foot, hit, before, glue, state, way: 0.0, turn: 0.0, shift: Vec3::ZERO }
    }

    pub fn decide(&mut self, frame: &Frame) {
        let bone = self.foot.shape.bone;
        (self.way, self.turn) = difference(&self.before.for_bone(bone, &self.before.anim), &self.state.anim);
        self.way *= 1.5;
        let (goal, near) = self.foot.step(&self.state.anim, &self.hit, true, frame.align_free, true);
        self.state.goal = goal;
        self.state.foot_step = (near && self.state.foot_step != 0) as u32;
        self.state.blend_to = goal;
        self.go_on(bone, frame);
        if self.state.foot_step != 0 {
            self.stand(frame);
        } else if frame.blend_free {
            self.state.blending = self.before.is_fresh(frame) as u32;
        }
        self.shift = self.state.goal.m.c.sub(self.state.anim.c);
        if self.state.blending != 0 {
            self.blend(bone, frame);
        }
    }

    /// `get_calculate_state`
    fn go_on(&mut self, bone: u32, frame: &Frame) {
        let (before, state) = (&self.before, &mut self.state);
        let fresh = before.is_fresh(frame);
        state.time = frame.now_ms;
        state.blending = (fresh && (before.blending != 0 || before.foot_step != state.foot_step)) as u32;
        state.stands = before.place_for(bone, &before.stands);
        (state.speed, state.turn_speed) = (before.speed, before.turn_speed);
        state.unstuck_time = before.unstuck_time;
    }
    /// `reset_blend_speed`
    fn start_speed(&mut self, frame: &Frame) {
        let of = |way: f32| if frame.paused { 0.0 } else { way / frame.frame };
        (self.state.speed, self.state.turn_speed) = (of(self.way), of(self.turn));
    }
    /// `blend_speed_accel`
    fn speed_up(&mut self, frame: &Frame) {
        if self.state.blending == 0 {
            return self.start_speed(frame);
        }
        self.state.speed += FASTER.0 * frame.frame;
        self.state.turn_speed += FASTER.1 * frame.frame;
        self.way = self.state.speed * frame.frame;
        self.turn = self.state.turn_speed * frame.frame;
    }
    /// `new_foot_matrix`
    fn stand_at(&mut self, place: Place, frame: &Frame) {
        self.state.stands = place;
        self.state.unstuck_time = frame.now_ms.wrapping_add(frame.random().rand_i_range(STANDS.0, STANDS.1) as u32);
        self.start_speed(frame);
    }
    /// `SetNewStepGoal`
    fn stand(&mut self, frame: &Frame) {
        let here = self.foot.step(&self.state.anim, &self.hit, false, true, true).0;
        if !self.before.is_fresh(frame) {
            return self.stand_at(here, frame);
        }
        if self.before.foot_step == 0 || !self.glue {
            self.stand_at(here, frame);
        }
        self.state.idle = 1;
        let is_off = |limits| !go(&mut self.state.stands.m.clone(), &here.m, limits, limits);
        if is_off(STUCK) || (frame.now_ms > self.state.unstuck_time && is_off((10.0 * EPS_L, EPS_L))) {
            self.stand_at(here, frame);
            self.state.blending = 1;
        }
        self.speed_up(frame);
        if self.state.blending != 0 {
            self.state.blend_to = self.state.stands;
        } else {
            self.state.goal = self.state.stands;
        }
    }
    /// `Blending`
    fn blend(&mut self, bone: u32, frame: &Frame) {
        let steps = (self.before.foot_step != 0, self.state.foot_step != 0);
        if steps.0 != steps.1 {
            self.start_speed(frame);
        }
        let to = self.state.blend_to;
        let from = self.before.place_for(bone, &self.before.goal);
        let there;
        if frame.local_blending && self.before.blending != 0 && steps == (false, false) {
            self.speed_up(frame);
            let old_to = self.before.place_for(bone, &self.before.blend_to);
            let mut left = Matrix::IDENTITY;
            there = go(&mut left, &old_to.m.invert().mul_43(&from.m), (self.way, self.turn), NEAR);
            let m = to.m.mul_43(&left);
            self.state.goal =
                if frame.collide_blend { self.foot.step(&m, &self.hit, true, true, true).0 } else { Place { state: to.state, m } };
        } else {
            let mut m = to.m;
            there = go(&mut m, &from.m, (self.way, self.turn), NEAR);
            self.state.goal =
                if frame.collide_blend { self.foot.step(&m, &self.hit, true, true, true).0 } else { Place { state: to.state, m } };
        }
        self.state.blending = !there as u32;
        if there {
            self.start_speed(frame);
        }
    }
}

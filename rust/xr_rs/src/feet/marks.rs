//! `ik_anim_state.cpp`: the marks in an animation say when a foot is on the ground.

use super::world::{Animation, World};
use crate::graphics::hands::{self as models, Moves};
use crate::graphics::motion_file::{pick_mark, time_to_next_mark, Interval};
use crate::math::{scalar, EPS_L, EPS_S};

/// `CBlend::ECurvature`
mod blend {
    pub const FREE: u32 = 0;
    pub const ACCRUE: u32 = 1;
    pub const FALLOFF: u32 = 2;
}

/// What is wrong with an animation: 0 for nothing, or the state, the motion, the times, the weights or speed, the
/// marks.
type Reason = u32;
/// It is not the model's any more, so nobody may look at it.
pub const STRANGER: Reason = 6;

/// `ik_anim_error`
#[derive(Clone, Copy, Debug)]
pub struct Wrong {
    pub reason: Reason,
    pub blend: Animation,
}

/// `validate_blend`: whether the numbers of an animation can be used.
#[derive(Clone, Copy, Debug, Default)]
pub struct Blend {
    pub state: u32,
    pub has_motion: bool,
    pub total: f32,
    pub now: f32,
    pub amount: f32,
    pub power: f32,
    pub speed: f32,
}

impl Blend {
    fn wrong(&self, marks: &[Interval]) -> Reason {
        let ok = |v: f32| scalar::is_valid(v) && !(v < 0.0);
        if self.state != blend::ACCRUE && self.state != blend::FALLOFF {
            1
        } else if !self.has_motion {
            2
        } else if !ok(self.total) || self.total <= 0.0 || scalar::is_zero(self.total, EPS_S) || !ok(self.now) {
            3
        } else if !ok(self.amount) || !ok(self.power) || !scalar::is_valid(self.speed) {
            4
        } else if marks.iter().flatten().any(|&v| !scalar::is_valid(v)) {
            5
        } else {
            0
        }
    }
}

/// An animation, and its marks for one leg
pub struct Playing {
    /// The model has it. If not, nothing else is filled in.
    is_there: bool,
    /// The person stands: `esmIdle`.
    is_idle: bool,
    /// It has marks for some leg.
    pub any_marks: bool,
    /// It has marks for this leg.
    has_marks: bool,
    /// `MotionID`
    motion: u32,
    blend: Blend,
    marks: *const Interval,
    marks_count: u32,
}

impl Default for Playing {
    fn default() -> Playing {
        let (blend, marks) = (Blend::default(), core::ptr::null());
        Playing { is_there: false, is_idle: false, any_marks: false, has_marks: false, motion: 0, blend, marks, marks_count: 0 }
    }
}

impl Playing {
    /// `m` is a model that has a place for this animation.
    pub unsafe fn look(&mut self, m: Moves, playing: &models::Blend, leg: u32) {
        const NO_MOTION: u32 = u32::MAX;
        self.is_there = true;
        self.motion = playing.motion_id;
        let has_motion = self.motion != NO_MOTION && models::has_motion(m, self.motion);
        self.blend = Blend {
            state: playing.state,
            has_motion,
            total: playing.time_total,
            now: playing.time_current,
            amount: playing.amount,
            power: playing.power,
            speed: playing.speed,
        };
        if !has_motion {
            return;
        }
        self.is_idle = models::stands(m, self.motion);
        self.any_marks = models::marked_feet(m, self.motion) != 0;
        self.marks = models::marks(m, self.motion, leg, &mut self.marks_count);
        self.has_marks = !self.marks.is_null();
    }
    pub fn has_ended(&self) -> bool {
        self.is_there && self.blend.state == blend::FREE
    }
    fn marks(&self) -> &[Interval] {
        if self.marks_count == 0 {
            return &[];
        }
        // SAFETY: they are the motion's, which stay as long as the model.
        unsafe { core::slice::from_raw_parts(self.marks, self.marks_count as usize) }
    }
    fn check(&self, blend: Animation) -> Result<(), Wrong> {
        match self.blend.wrong(self.marks()) {
            0 => Ok(()),
            reason => Err(Wrong { reason, blend }),
        }
    }
    /// `blend_in`: the foot is on the ground.
    fn steps(&self) -> bool {
        self.has_marks && pick_mark(self.marks(), time_in(self.blend.now, self.blend.total)).is_some()
    }
    /// `time_step_begin`: how long it is until the foot is on the ground again
    pub fn next_step(&self) -> Option<f32> {
        let marks = self.marks();
        if self.is_idle || marks.is_empty() {
            return None;
        }
        let now = time_in(self.blend.now, self.blend.total);
        next_mark(now, self.blend.total, time_to_next_mark(marks, now), time_to_next_mark(marks, EPS_S))
    }
}

/// `ik_anim_state`: what the animations want of a foot
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Marks {
    /// It is on the ground.
    pub step: bool,
    /// It stays where it is.
    pub glue: bool,
    idle: bool,
    blending: bool,
    current: Animation,
    /// Which motion that is: another animation may have taken its place.
    current_motion: u32,
}

impl Marks {
    pub const NEW: Marks = Marks { step: false, glue: true, idle: false, blending: false, current: Animation::NONE, current_motion: u32::MAX };

    pub fn update(&mut self, blend: Animation, leg: u32, world: &World) -> Result<(), Wrong> {
        (self.step, self.glue, self.idle, self.blending) = (false, false, false, false);
        if blend.is_null() {
            self.current = Animation::NONE;
            return Ok(());
        }
        let new = world.playing(blend, leg);
        if !new.is_there {
            self.current = Animation::NONE;
            return Err(Wrong { reason: STRANGER, blend });
        }
        let mut old = None;
        if !self.current.is_null() {
            old = Some(world.playing(self.current, leg)).filter(|old| old.is_there && !old.has_ended() && old.motion == self.current_motion);
        }
        if old.is_none() {
            self.current = Animation::NONE;
        }
        new.check(blend)?;
        if !new.has_marks {
            self.current = Animation::NONE;
            return Ok(());
        }
        let mut q = Together { new_step: new.steps(), new_idle: new.is_idle, ..Default::default() };
        match old.filter(|_| goes_over(self.current != blend, new.blend.amount, new.blend.power)) {
            Some(old) => {
                self.blending = true;
                old.check(self.current)?;
                (q.goes_over, q.old_step, q.old_idle) = (true, old.steps(), old.is_idle);
            }
            None => (self.current, self.current_motion) = (blend, new.motion),
        }
        (self.step, self.glue, self.idle) = q.decide();
        Ok(())
    }
}

/// `blend_time`: the time in an animation that may have been played more than once. In double precision, so
/// that no number is too large.
fn time_in(now: f32, total: f32) -> f32 {
    (f64::from(now) % f64::from(total)) as f32
}

/// `time_to_next_mark`: how long it is until a foot is on the ground again. `next` is the way to the next mark from now,
/// `first` the one from the start to the first; `f32::MAX` if there is none.
fn next_mark(now: f32, total: f32, next: f32, first: f32) -> Option<f32> {
    let time = if next < f32::MAX {
        next
    } else if first < f32::MAX {
        first + total - now
    } else {
        total - now
    };
    (scalar::is_valid(time) && time >= 0.0 && time < f32::MAX).then_some(time)
}

/// `b_is_blending`: one animation goes over into another.
fn goes_over(is_other: bool, amount: f32, power: f32) -> bool {
    is_other && amount < power - EPS_L
}

/// `ik_anim_state::update`: the two animations together.
#[derive(Clone, Copy, Debug, Default)]
struct Together {
    /// One goes over into the other. If not, only the new one counts.
    goes_over: bool,
    old_step: bool,
    new_step: bool,
    old_idle: bool,
    new_idle: bool,
}

impl Together {
    /// Whether the foot is on the ground, whether it stays there, and whether the person stands
    fn decide(&self) -> (bool, bool, bool) {
        let (old, new) = (self.old_step, self.new_step);
        let (old_idle, new_idle) = (self.old_idle, self.new_idle);
        if !self.goes_over {
            return (new, true, new_idle);
        }
        let any_idle = old_idle || new_idle;
        let idle = old_idle && new_idle;
        let glue = (old && new) || (any_idle && new);
        let step = if any_idle { glue } else { old || new };
        (step, glue, idle)
    }
}

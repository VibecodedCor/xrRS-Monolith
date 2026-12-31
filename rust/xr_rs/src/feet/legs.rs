//! `CIKLimbsController` and `CIKLimb`: the legs of somebody, and what is kept of them from one frame to the next.
//!
//! Every time the bones have been worked out, [`Legs::look`] finds out where the feet are in the animation and what is
//! under them. [`World::shift`] then moves the bones up or down, and [`Legs::stand`] puts the feet where they belong, bends the
//! legs and decides how far the body has to go next.

use super::goal::{Goal, State};
use super::ground::{Hit, Sole};
use super::guess::Track;
use super::leg::{down, in_object, joints, Bend, Bones, Made};
use super::marks::{Marks, Wrong, STRANGER};
use super::shape::{Foot, Place, Shape, FOOT};
use super::shift::{Shift, Standing, Walking};
use super::world::{Animation, Frame, Played, World};
use super::made::text_or_none;
use crate::graphics::hands as models;
use crate::ikan::Limb;
use crate::math::{Matrix, Vec3};

use core::ffi::c_char;
use core::ptr::null;

/// `max_size`
pub const MOST: usize = 4;

const DOWN: Vec3 = Vec3::new(0.0, -1.0, 0.0);

/// `ik_limb_state_predict`: the next step of a foot
#[derive(Clone, Copy, Debug)]
struct NextStep {
    time: f32,
    /// How far the ground will move the foot
    shift: f32,
    ground: Sole,
}

impl NextStep {
    const NONE: NextStep = NextStep { time: f32::MAX, shift: 0.0, ground: Sole::NEW };
}

#[derive(Clone, Copy, Debug)]
pub struct Leg {
    bones: Bones,
    foot: Shape,
    joints: Limb,
    ground: Sole,
    /// What the foot is on
    hit: Hit,
    marks: Marks,
    next: NextStep,
    /// The last frame
    before: State,
    /// This frame, from [`Legs::look`] to [`Legs::stand`]
    now: State,
    /// Its foot is put on the ground: `SCalculateData::do_collide`.
    collides: bool,
    /// How far the ground moves the foot up: `cl_shift`
    up: f32,
}

impl Leg {
    fn new(made: &Made, foot: &[Vec3], toe: &[Vec3]) -> Leg {
        let mut shape = made.foot;
        shape.measure(&[made.binds[2], made.binds[3]], foot, toe);
        let state = State { bone: shape.bone, ..State::NEW };
        Leg {
            bones: made.bones,
            foot: shape,
            joints: joints(made),
            ground: Sole::NEW,
            hit: Hit::NONE,
            marks: Marks::NEW,
            next: NextStep::NONE,
            before: state,
            now: state,
            collides: false,
            up: 0.0,
        }
    }

    /// `ResetAnimation`
    fn forget(&mut self) {
        self.marks = Marks::NEW;
        self.hit.collided = 0;
        self.next = NextStep::NONE;
        self.before = State { bone: self.foot.bone, ..State::NEW };
    }

    fn foot(&self, world: &World) -> Foot {
        Foot { shape: self.foot, foot: world.pose(self.bones.foot), toe: world.pose(self.bones.toe) }
    }

    /// The pose that the animation gives the bone in charge
    fn animated(&self, world: &World) -> Matrix {
        world.animated(if self.foot.bone == FOOT { self.bones.foot } else { self.bones.toe })
    }

    /// `CIKLimb::Update`
    fn look(&mut self, id: u32, blend: Animation, track: &Track, frame: &Frame, world: &World) -> Result<(), Wrong> {
        self.marks.update(blend, id, world)?;
        self.hit.collided = 0;
        if !self.before.is_fresh(frame) {
            return Ok(());
        }
        let points = self.foot(world).points(&self.animated(world), &frame.object);
        self.ground.look(&mut self.hit, &points, world);
        self.look_ahead(id, blend, track, frame, world);
        Ok(())
    }

    /// `step_predict`
    fn look_ahead(&mut self, id: u32, blend: Animation, track: &Track, frame: &Frame, world: &World) {
        if blend.is_null() {
            return;
        }
        self.next.time = world.playing(blend, id).next_step().unwrap_or(f32::INFINITY);
        if self.next.time == f32::INFINITY {
            return;
        }
        let object = track.later(frame.now + self.next.time);
        let (foot, toe) = world.later(&self.bones, self.next.time);
        let bone = self.foot.in_charge(&foot, &toe);
        // The bones themselves are still those of now, as in C++.
        let mut then = self.foot(world);
        then.shape.bone = bone;
        let pose = if bone == FOOT { foot } else { toe };
        let mut hit = Hit::NONE;
        self.next.ground.look(&mut hit, &then.points(&pose, &object), world);
        let anim = object.mul_43(&pose);
        let place = then.step(&anim, &hit, false, true, true).0;
        self.next.shift = place.m.c.y - anim.c.y;
    }

    /// `ApplyState`
    fn begin(&mut self, has_marks: bool, world: &World) {
        self.foot.bone = self.foot.in_charge(&world.pose(self.bones.foot), &world.pose(self.bones.toe));
        self.collides = has_marks;
        self.now = State { bone: self.foot.bone, foot_step: self.marks.step as u32, ..State::NEW };
    }

    /// `CIKLimb::SetGoal`
    fn put(&mut self, frame: &Frame, world: &World) {
        let anim = frame.object.mul_43(&self.animated(world));
        let place = Place { m: anim, ..Place::NONE };
        (self.now.anim, self.now.goal, self.now.blend_to) = (anim, place, place);
        self.up = 0.0;
        if !self.collides {
            return;
        }
        self.hit.pick = DOWN;
        self.now.toe = world.pose(self.bones.foot).invert().mul_43(&world.pose(self.bones.toe));
        let mut goal = Goal::new(self.foot(world), self.hit, self.before, self.marks.glue, self.now);
        goal.decide(frame);
        self.up = goal.shift.y;
        self.now = goal.state;
        self.before = goal.state;
    }

    /// `CIKLimb::Solve`
    fn bend(&mut self, frame: &Frame, world: &World) {
        let (above, bind) = world.hip(self.bones.hip);
        let mut bend = Bend::new(
            above,
            bind,
            [self.bones.hip, self.bones.knee, self.bones.foot].map(|bone| world.pose(bone).c),
            in_object(&self.foot(world), &frame.object, &self.now.goal.m),
        );
        bend.decide();
        (self.joints.goal, self.joints.knee) = (bend.goal, bend.to_knee);
        self.joints.decide();
        if self.joints.is_solved != 0 {
            world.bend(&self.bones, &self.joints.angles);
        }
    }

    /// `ObjShiftDown`: how far down the hip has to go for the leg to reach the foot
    fn down(&self, now: f32, frame: &Frame, world: &World) -> f32 {
        let mut hip = frame.object.transform_tiny(world.pose(self.bones.hip).c);
        hip.y -= now;
        down(hip, self.foot(world).to_foot(&self.now.goal.m).c, self.joints.length())
    }
}

/// `CIKLimbsController`
#[derive(Debug)]
pub struct Legs {
    legs: [Option<Leg>; MOST],
    /// What the legs play
    blend: Played,
    shift: Shift,
    track: Track,
    /// When it was last told that an animation is broken
    told: Option<u32>,
}

/// What C++ has to do after [`Legs::look`]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Looked {
    /// Nothing of the legs may be moved: 0, or what is wrong with the animation
    pub wrong: u32,
    /// The log has to say so.
    pub tell: bool,
    /// The animation that is wrong. Null if nobody may look at it any more
    pub blend: Animation,
    /// The foot that plays it
    pub bone: u16,
    /// How far the body has to go up
    pub shift: f32,
    /// If the log has to say so: names of the foot, the animation and the file it is from
    pub bone_name: *const c_char,
    pub animation: *const c_char,
    pub file: *const c_char,
}

impl Looked {
    pub(super) const NOTHING: Looked =
        Looked { wrong: 0, tell: false, blend: Animation::NONE, bone: u16::MAX, shift: 0.0, bone_name: null(), animation: null(), file: null() };
    /// # Safety
    /// `model` is the one that this is about.
    pub unsafe fn name(&mut self, model: models::Bones) {
        let mut file = null();
        let motion = if self.blend.is_null() { null() } else { models::motion_name(models::moves(model), (*self.blend.0).motion_id, &mut file) };
        [self.bone_name, self.animation, self.file] = [models::bone_name(model, self.bone), motion, file].map(text_or_none);
    }
}

/// A broken animation may come every frame: the log hears of it every five seconds.
const TOLD: u32 = 5000;

impl Legs {
    pub fn new(object: &Matrix, now_ms: u32, now: f32) -> Legs {
        Legs { legs: [None; MOST], blend: Played::default(), shift: Shift::default(), track: Track::new(object, now_ms, now), told: None }
    }

    /// One more leg
    pub fn add(&mut self, made: &Made, foot: &[Vec3], toe: &[Vec3]) {
        if let Some(free) = self.legs.iter_mut().find(|leg| leg.is_none()) {
            *free = Some(Leg::new(made, foot, toe));
        }
    }

    /// For any thread
    pub fn play(&self, blend: Animation) {
        self.blend.begin(blend);
    }

    /// The first half of `IKVisualCallback`
    pub fn look(&mut self, frame: &Frame, world: &World) -> Looked {
        self.track.update(&frame.object, frame.now_ms, frame.now);
        // An animation that has ended is nothing wrong.
        let mut blend = self.blend.now();
        if !blend.is_null() && world.playing(blend, 0).has_ended() {
            self.blend.end(blend);
            blend = Animation::NONE;
        }
        for (id, leg) in self.legs.iter_mut().flatten().enumerate() {
            if let Err(wrong) = leg.look(id as u32, blend, &self.track, frame, world) {
                let bone = leg.bones.foot;
                return self.skip(blend, wrong, bone, frame);
            }
        }
        let has_marks = !blend.is_null() && world.playing(blend, 0).any_marks;
        for leg in self.legs.iter_mut().flatten() {
            leg.begin(has_marks, world);
        }
        Looked { shift: self.shift.at(frame.now), ..Looked::NOTHING }
    }

    /// `SkipAnimation`: the animation stays as it is. The next frame tries again, unless the animation is not the
    /// model's any more.
    fn skip(&mut self, played: Animation, wrong: Wrong, bone: u16, frame: &Frame) -> Looked {
        if wrong.reason == STRANGER {
            self.blend.end(played);
        }
        for leg in self.legs.iter_mut().flatten() {
            leg.forget();
        }
        self.shift = Shift::default();
        self.track.start(&frame.object, frame.now_ms, frame.now);
        let tell = frame.warns && self.told.is_none_or(|told| frame.now_ms.wrapping_sub(told) >= TOLD);
        if tell {
            self.told = Some(frame.now_ms);
        }
        let blend = if wrong.reason == STRANGER { Animation::NONE } else { wrong.blend };
        Looked { wrong: wrong.reason, tell, blend, bone, ..Looked::NOTHING }
    }

    /// `Calculate`, after the bones have been moved
    pub fn stand(&mut self, frame: &Frame, world: &World) {
        for leg in self.legs.iter_mut().flatten() {
            leg.put(frame, world);
        }
        for leg in self.legs.iter_mut().flatten() {
            leg.bend(frame, world);
        }
        self.move_body(frame, world);
    }

    /// `ObjectShift`
    fn move_body(&mut self, frame: &Frame, world: &World) {
        self.shift.freeze = frame.paused as u32;
        let now = self.shift.at(frame.now);
        let legs = || self.legs.iter().flatten();

        if legs().any(|leg| leg.before.foot_step == 0) {
            let mut q = Walking { legs: legs().count() as u32, now, frame: frame.frame, is_eye: frame.is_eye as u32, ..Default::default() };
            for (i, leg) in legs().enumerate() {
                (q.on_ground[i], q.times[i], q.shifts[i]) = (leg.now.foot_step, leg.next.time, leg.next.shift);
            }
            q.decide();
            if q.goes != 0 {
                return self.shift.go(q.shift, q.time, frame.now, frame.frame);
            }
        }
        let mut q = Standing { legs: legs().count() as u32, now, is_eye: frame.is_eye as u32, ..Default::default() };
        for (i, leg) in legs().enumerate().filter(|(_, leg)| leg.now.foot_step != 0) {
            (q.on_ground[i], q.up[i], q.down[i]) = (1, leg.up, leg.down(now, frame, world));
        }
        q.decide();
        self.shift.go(q.shift, q.time, frame.now, frame.frame);
    }
}

/// Only for the rig `oracle/rules`: what is kept of a leg
#[repr(C)]
pub struct Peek {
    foot: Shape,
    least: [f32; 7],
    most: [f32; 7],
    length: f32,
    hit: Hit,
    marks: Marks,
    next_time: f32,
    next_shift: f32,
    state: State,
    shift: Shift,
}

impl Legs {
    pub fn peek(&self, leg: usize) -> Option<Peek> {
        let (leg, shift) = (self.legs.get(leg)?.as_ref()?, self.shift);
        let Leg { foot, joints, hit, marks, next, before, .. } = *leg;
        let (least, most, length) = (joints.least, joints.most, joints.length());
        Some(Peek { foot, least, most, length, hit, marks, next_time: next.time, next_shift: next.shift, state: before, shift })
    }
}

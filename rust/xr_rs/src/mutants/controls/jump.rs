//! How a mutant jumps: `CControlJump`
//!
//! It prepares, standing or on its way, flies and lands. Each stage has an animation, and most can be left out.

use super::host::{About, Ask, Place, Somebody, Whom};
use super::{event, part, velocity, Game, Motion, AT_ONCE, NO_MOTION};
use crate::math::{Vec3, PI_DIV_6};
use crate::mutants::control::{ahead, jump_may_land, jump_reaches, jump_share, jump_time, jump_waits, JumpLimits, Stages, Strike, ENDS, KEEPS_PLAYING};
use crate::mutants::control::strikes;
use crate::mutants::settings::{self, change, FromScript};
use core::cell::Cell;
use core::ptr::null;

/// `SControlJumpData::EFlags`
pub(super) mod flag {
    pub const PREPARE_SKIP: u32 = 1 << 1;
    pub const PREPARE_IN_MOVE: u32 = 1 << 2;
    /// If it is not there and preparing fails, it does not jump.
    pub const GLIDE_ON_PREPARE_FAILED: u32 = 1 << 3;
    pub const GLIDE_ONCE: u32 = 1 << 4;
    pub const GROUND_SKIP: u32 = 1 << 5;
    pub const USE_TARGET_POSITION: u32 = 1 << 6;
    pub const DONT_USE_VELOCITY_BOUNCE: u32 = 1 << 7;
    pub const USE_AUTO_AIM: u32 = 1 << 8;
}

/// `EStateAnimJump`
mod stage {
    pub const PREPARE: u32 = 0;
    pub const PREPARE_IN_MOVE: u32 = 1;
    pub const GLIDE: u32 = 2;
    pub const GROUND: u32 = 3;
    pub const NONE: u32 = 4;
}

/// `SJumpData`
#[repr(C)]
pub struct Plan {
    pub target: Cell<Somebody>,
    pub place: Cell<Vec3>,
    /// How many times faster than it would fall, if above 0
    pub force: Cell<f32>,
    pub flags: Cell<u32>,
    pub prepare: Cell<Motion>,
    pub prepare_in_move: Cell<Motion>,
    pub velocity_before: Cell<u32>,
    pub glide: Cell<Motion>,
    pub ground: Cell<Motion>,
    pub velocity_after: Cell<u32>,
}

impl Plan {
    pub fn set(&self, flag: u32, on: bool) {
        self.flags.set(if on { self.flags.get() | flag } else { self.flags.get() & !flag });
    }
}

/// `CControlJump`
#[repr(C)]
pub struct Jump {
    pub settings: Cell<settings::Jump>,
    pub plan: Plan,
    from: Cell<Vec3>,
    /// Flags that a script wants with every jump
    wanted: Cell<u32>,
    started: Cell<u32>,
    /// How long it takes
    time: Cell<f32>,
    /// Not if a mutant can jump that has read its settings before
    pub knows_reach: Cell<bool>,

    stages: Cell<Stages>,
    next: Cell<u32>,
    target: Cell<Vec3>,
    has_hit: Cell<bool>,
    has_bounced: Cell<bool>,
}

/// What scripts change
/// `SJumpAnimations`: those that are not there are not valid.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Animations {
    prepare: Motion,
    prepare_in_move: Motion,
    glide: Motion,
    ground: Motion,
    velocity_before: u32,
    velocity_after: u32,
    flags: u32,
    has_prepare: bool,
    has_prepare_in_move: bool,
    has_ground: bool,
}

impl Animations {
    /// To prepare, to prepare while it runs, in the air, and on the ground. The one in the air has to be there.
    pub fn new(motions: [Motion; 4], are_there: [bool; 4], velocity_before: u32, velocity_after: u32) -> Animations {
        let [prepare, prepare_in_move, glide, ground] = motions;
        let [has_prepare, has_prepare_in_move, _, has_ground] = are_there;
        Animations { prepare, prepare_in_move, glide, ground, velocity_before, velocity_after, flags: 0, has_prepare, has_prepare_in_move, has_ground }
    }
}

impl super::Controls {
    pub(in crate::mutants) fn set_jump(&self, with: &Animations) {
        let plan = &self.jump.plan;
        plan.flags.set(super::abilities::flags(with.flags, with.has_prepare, with.has_prepare_in_move, with.has_ground));
        plan.prepare.set(with.prepare);
        plan.prepare_in_move.set(with.prepare_in_move);
        plan.glide.set(with.glide);
        plan.ground.set(with.ground);
        plan.velocity_before.set(with.velocity_before);
        plan.velocity_after.set(with.velocity_after);
        plan.force.set(-1.0);
    }

    /// `get_max_distance`
    pub(in crate::mutants) fn jump_reach(&self) -> f32 {
        self.jump.reach()
    }
}

impl Jump {
    fn reach(&self) -> f32 {
        self.settings.get().max_distance
    }

    pub(super) fn set_reach(&self, [min_distance, max_distance, max_angle, max_height, delay]: [f32; 5]) {
        change(&self.settings, |all| {
            all.min_distance.take(min_distance);
            all.max_distance.take(max_distance);
            all.max_angle.take(max_angle);
            all.max_height.take(max_height);
            all.delay_after.take(delay);
        });
    }

    /// How it jumps from now on, whoever makes it jump, and how well it steers in the air: most mutants do not at all.
    pub(super) fn want(&self, aims: bool, prepares_in_move: bool, skips_ground: bool, aim: f32) {
        let flags = [(aims, flag::USE_AUTO_AIM), (prepares_in_move, flag::PREPARE_IN_MOVE), (skips_ground, flag::GROUND_SKIP)];
        self.wanted.set(flags.into_iter().filter(|(on, _)| *on).fold(0, |all, (_, flag)| all | flag));
        change(&self.settings, |all| all.aim.take(aim));
    }
}

impl Jump {
    pub fn new() -> Self {
        let motion = || Cell::new(NO_MOTION);
        let plan = Plan {
            target: Cell::new(null()),
            place: Vec3::ZERO.into(),
            force: 0.0.into(),
            flags: 0.into(),
            prepare: motion(),
            prepare_in_move: motion(),
            velocity_before: 0.into(),
            glide: motion(),
            ground: motion(),
            velocity_after: 0.into(),
        };
        Jump {
            settings: settings::Jump::NONE.into(),
            plan,
            from: Vec3::ZERO.into(),
            wanted: 0.into(),
            started: 0.into(),
            time: 0.0.into(),
            knows_reach: false.into(),
            stages: Stages { now: stage::NONE, before: stage::NONE }.into(),
            next: 0.into(),
            target: Vec3::ZERO.into(),
            has_hit: false.into(),
            has_bounced: false.into(),
        }
    }

    pub fn reset(&self) {
        self.started.set(0);
        self.next.set(0);
    }

    fn has(&self, flag: u32) -> bool {
        self.plan.flags.get() & flag != 0
    }

    fn target(&self) -> Option<Somebody> {
        let target = self.plan.target.get();
        (!target.is_null()).then_some(target)
    }

    /// `in_auto_aim`: does it steer towards the target?
    pub fn aims(&self) -> bool {
        self.target().is_some() && self.has(flag::USE_AUTO_AIM) && self.settings.get().aim != 0.0 && self.stages.get().before == stage::GLIDE
    }

    /// `relative_time`: how much of it is over
    pub fn share(&self, now: u32) -> f32 {
        jump_share(now, self.started.get(), self.time.get())
    }
}

impl Game<'_> {
    /// `activate`. A script can only add some flags to those of the jump.
    pub(super) fn begin_jump(self) {
        const WHO: u32 = part::JUMP;
        let jump = &self.own.jump;
        let wanted = jump.wanted.get();
        jump.plan.set(wanted & (flag::USE_AUTO_AIM | flag::GROUND_SKIP), true);
        if wanted & flag::PREPARE_IN_MOVE != 0 && jump.plan.prepare_in_move.get() != NO_MOTION {
            jump.plan.set(flag::PREPARE_IN_MOVE, true);
        }
        self.capture_body(WHO);
        self.listen(WHO, event::ANIMATION_END);
        self.listen(WHO, event::ANIMATION_START);
        if !jump.has(flag::DONT_USE_VELOCITY_BOUNCE) {
            self.listen(WHO, event::VELOCITY_BOUNCE);
        }
        let target = match jump.target().filter(|_| !jump.has(flag::USE_TARGET_POSITION)) {
            Some(target) => self.host.place_of(Place::RootBone, target),
            None => {
                jump.plan.set(flag::USE_TARGET_POSITION, false);
                jump.plan.place.get()
            }
        };
        self.jump_to(target);
    }

    /// `start_jump`
    fn jump_to(self, target: Vec3) {
        const WHO: u32 = part::JUMP;
        let jump = &self.own.jump;
        jump.has_bounced.set(false);
        jump.has_hit.set(false);
        jump.target.set(target);
        jump.from.set(self.host.place());
        jump.started.set(0);
        jump.time.set(0.0);
        self.host.act(Ask::IgnoreHits, 1);

        if jump.has(flag::PREPARE_SKIP) {
            jump.stages.set(Stages { now: stage::GLIDE, before: stage::PREPARE });
            self.go(WHO, false);
            self.stand(WHO);
        } else if jump.has(flag::PREPARE_IN_MOVE) && self.free_way().is_some_and(|there| self.finds_way(there, velocity::STAND | jump.plan.velocity_before.get())) {
            self.go_there(WHO);
            jump.stages.set(Stages { now: stage::PREPARE_IN_MOVE, before: stage::NONE });
            self.stop_turning(WHO);
        } else if jump.plan.prepare.get() != NO_MOTION {
            jump.stages.set(Stages { now: stage::PREPARE, before: stage::NONE });
            self.go(WHO, false);
            self.stand(WHO);
        } else {
            jump.stages.set(Stages { now: stage::GLIDE, before: stage::PREPARE });
        }
        self.next_stage();
    }

    /// Where it is when it has prepared on its way, if it can go there
    fn free_way(self) -> Option<Vec3> {
        let plan = &self.own.jump.plan;
        let time = self.host.float(Ask::MotionTime, plan.prepare_in_move.get());
        let speed = self.velocity_with(plan.velocity_before.get());
        let there = ahead(self.host.place(), self.host.dir(), time, speed);
        if self.host.about(About::IsAccessible, there, 0) == 0 {
            return None;
        }
        let node = self.host.about(About::NodeAhead, there, 0);
        (self.host.is(Ask::IsNodeValid, node) && self.host.is(Ask::IsNodeAccessible, node)).then_some(there)
    }

    /// `select_next_anim_state`
    fn next_stage(self) {
        let jump = &self.own.jump;
        let mut stages = jump.stages.get();
        let motion = match stages.next_of_jump(jump.has(flag::GLIDE_ONCE)) {
            ENDS => return self.end_jump(),
            KEEPS_PLAYING => return,
            stage::PREPARE => jump.plan.prepare.get(),
            stage::PREPARE_IN_MOVE => jump.plan.prepare_in_move.get(),
            stage::GLIDE => jump.plan.glide.get(),
            _ => jump.plan.ground.get(),
        };
        self.play(part::JUMP, motion);
        jump.stages.set(stages);
        if jump.aims() {
            self.host.act(Ask::SteerInAir, (100.0 * jump.settings.get().aim).to_bits());
        }
    }

    /// `stop`
    fn end_jump(self) {
        self.tell(event::JUMP_ENDS);
    }

    /// `update_frame`
    pub(super) fn fly(self) {
        const WHO: u32 = part::JUMP;
        let jump = &self.own.jump;
        if jump.has_bounced.get() && self.is_way_over(0.1) {
            self.end_jump();
            return;
        }
        if jump.stages.get().now == stage::GLIDE && jump.aims() {
            if let (Some(direction), Some(target)) = (self.direction(WHO), jump.target()) {
                direction.heading.set(self.heading_to(self.place_of(target)));
            }
            self.turn_within(WHO, jump.time.get());
        }
        self.hit_in_flight();
        if self.own.is_under_way() {
            self.run(WHO, self.velocity_of_way(), AT_ONCE);
        }
        if self.has_landed() {
            self.land();
        }
    }

    /// `hit_test`: a jump hits its target once.
    fn hit_in_flight(self) {
        let jump = &self.own.jump;
        let Some(target) = jump.target().filter(|_| !jump.has_hit.get()) else { return };
        let range = jump.settings.get().hit_range;
        let around = Strike { from_yaw: -PI_DIV_6, to_yaw: PI_DIV_6, from_pitch: -PI_DIV_6, to_pitch: PI_DIV_6, dist: range };
        if self.host.whom(Whom::IsHit, target, range.to_bits()) || strikes(self.host.place(), self.host.dir(), self.place_of(target), &around) {
            jump.has_hit.set(true);
            self.strike_in_jump(target);
        }
    }

    fn strike_in_jump(self, target: Somebody) {
        if let Some(name) = self.host.mutant().strike_in_jump() {
            let motion = self.host.motion_named(name.as_ptr(), false);
            self.host.strike(target, &self.own.motions.blow_of(motion).unwrap_or_default());
        }
    }

    /// `is_on_the_ground`
    fn has_landed(self) -> bool {
        let jump = &self.own.jump;
        jump_may_land(self.host.now, jump.started.get(), jump.time.get()) && self.host.is(Ask::IsGroundNear, jump.settings.get().ground_range.to_bits())
    }

    /// `grounding`: runs on, if there is an animation and a way for that.
    fn land(self) {
        const WHO: u32 = part::JUMP;
        let jump = &self.own.jump;
        let has_ground = jump.plan.velocity_after.get() != u32::MAX && jump.plan.ground.get() != NO_MOTION;
        if !has_ground || jump.has(flag::GROUND_SKIP) || !self.finds_way_after() {
            self.end_jump();
            return;
        }
        self.go_there(WHO);
        self.stop_turning(WHO);
        jump.started.set(0);
        jump.time.set(0.0);
        jump.stages.set(Stages { now: stage::GROUND, before: jump.stages.get().before });
        self.next_stage();
    }

    fn finds_way_after(self) -> bool {
        let jump = &self.own.jump;
        let there = self.host.place().mad(self.host.dir(), jump.settings.get().line_distance);
        self.finds_way(there, jump.plan.velocity_after.get() | velocity::STAND)
    }

    /// `on_event`. `bounce` tells how many times faster it is than before, negative for slower.
    pub(super) fn jump_goes_on(self, event: u32, bounce: Option<f32>) {
        let jump = &self.own.jump;
        match event {
            event::VELOCITY_BOUNCE => {
                if !bounce.is_some_and(|bounce| bounce < 0.0) || jump.has_bounced.get() || jump.time.get() == 0.0 {
                    return;
                }
                if self.has_landed() {
                    jump.has_bounced.set(true);
                    self.land();
                } else {
                    self.end_jump();
                }
            }
            event::ANIMATION_END => self.next_stage(),
            event::ANIMATION_START => {
                if jump.stages.get() == (Stages { now: stage::GLIDE, before: stage::GLIDE }) {
                    self.take_off();
                } else if let Some(animation) = self.animation(part::JUMP) {
                    animation.speed.set(-1.0);
                }
            }
            _ => {}
        }
    }

    fn take_off(self) {
        const WHO: u32 = part::JUMP;
        let jump = &self.own.jump;
        let target = jump.target.get();
        jump.time.set(self.time_to(target, jump.plan.force.get()));
        self.host.about(About::Jump, target, jump.time.get().to_bits());
        jump.started.set(self.host.now);
        jump.next.set(self.host.now.wrapping_add(jump.settings.get().delay_after));

        if !jump.has(flag::USE_AUTO_AIM) || jump.target().is_none() {
            if let Some(direction) = self.direction(WHO) {
                direction.heading.set(self.heading_to(target));
            }
        }
        self.turn_within(WHO, jump.time.get());
        if let Some(animation) = self.animation(WHO) {
            // The animation takes as long as the flight.
            animation.speed.set(self.own.animation.time().unwrap_or(1.0) / jump.time.get());
        }
    }

    /// `calculate_jump_time`
    fn time_to(self, target: Vec3, force: f32) -> f32 {
        let physical = f32::from_bits(self.host.about(About::JumpTime, target, 0));
        jump_time(physical, force, self.own.jump.settings.get().factor)
    }

    /// For the way of a jump there, to look for what is in it
    pub(in crate::mutants) fn plan_flight(self, target: Vec3) -> f32 {
        self.own.jump.time.set(self.time_to(target, 0.0));
        self.own.jump.time.get()
    }

    /// `can_jump`
    pub(super) fn reaches(self, target: Vec3, at_once: bool) -> bool {
        let jump = &self.own.jump;
        let settings = jump.settings.get();
        let limits = JumpLimits {
            min_distance: settings.min_distance,
            max_distance: settings.max_distance,
            max_angle: settings.max_angle,
            max_height: settings.max_height,
        };
        if jump_waits(self.host.now, jump.next.get(), settings.delay_after, at_once)
            || self.host.about(About::IsAccessible, target, 0) == 0
            || !jump_reaches(&limits, self.host.place(), target, self.heading(), at_once)
        {
            return false;
        }
        let prepares_on_its_way = jump.plan.flags.get() & (flag::PREPARE_SKIP | flag::GLIDE_ON_PREPARE_FAILED | flag::PREPARE_IN_MOVE) == flag::PREPARE_IN_MOVE;
        !prepares_on_its_way || self.free_way().is_some() || jump.plan.prepare.get() != NO_MOTION
    }

    pub(super) fn reaches_somebody(self, target: Somebody) -> bool {
        let at_once = self.host.whom(Whom::IsJumpedAtOnce, target, 0);
        self.reaches(self.host.place_of(Place::Middle, target), at_once)
    }

    /// `on_release`
    pub(super) fn leave_jump(self) {
        const WHO: u32 = part::JUMP;
        self.lock(part::PATH, false);
        self.turn_with_speed(WHO);
        self.release_body(WHO);
        self.stop_listening(WHO, event::VELOCITY_BOUNCE);
        self.stop_listening(WHO, event::ANIMATION_END);
        self.stop_listening(WHO, event::ANIMATION_START);

        let jump = &self.own.jump;
        if jump.target().is_some() && jump.has(flag::USE_AUTO_AIM) {
            self.host.act(Ask::SteerInAir, 0.0_f32.to_bits());
        }
        jump.plan.set(flag::USE_AUTO_AIM, false);
        self.prepare_search();
        self.host.act(Ask::IgnoreHits, 0);
    }
}

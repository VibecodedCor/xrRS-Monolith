//! When a mutant jumps, threatens or attacks on the run, and what others have it do: `CControlManagerCustom`

use super::host::{Ask, Somebody, Whom};
use super::jump::flag;
use super::{event, part, Game, Motion};
use crate::math::Vec3;

/// What tells that a part is done
const ENDS: [(u32, u32); 8] = [
    (part::SEQUENCER, event::SEQUENCE_ENDS),
    (part::TRIPLE, event::TRIPLE_CHANGED),
    (part::JUMP, event::JUMP_ENDS),
    (part::TURN, event::TURN_ENDS),
    (part::MELEE_JUMP, event::MELEE_JUMP_ENDS),
    (part::RUN_ATTACK, event::RUN_ATTACK_ENDS),
    (part::THREAT, event::THREAT_ENDS),
    (part::WOUND, event::WOUND_ENDS),
];

const WHO: u32 = part::ABILITIES;

/// `jump_if_possible`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Leap {
    place: Vec3,
    /// Null for nobody
    target: Somebody,
    aims: bool,
    bounces: bool,
    /// Only if it gets there
    has_to_reach: bool,
}

impl Leap {
    /// If it gets there
    pub fn at(place: Vec3, target: Option<Somebody>, aims: bool) -> Leap {
        Leap { place, target: target.unwrap_or(core::ptr::null()), aims, bounces: true, has_to_reach: true }
    }
}

impl Game<'_> {
    pub(super) fn watch(self, kind: u32, on: bool) {
        let Some(&(_, event)) = ENDS.iter().find(|end| end.0 == kind) else { return };
        if on {
            self.listen(WHO, event);
        } else {
            self.stop_listening(WHO, event);
        }
    }

    pub(super) fn ability_goes_on(self, event: u32, stage: Option<u32>) {
        let Some(&(kind, _)) = ENDS.iter().find(|end| end.1 == event) else { return };
        if event == event::TRIPLE_CHANGED && !stage.is_some_and(super::play::Triple::is_over) {
            return;
        }
        self.release(WHO, kind);
        if event == event::MELEE_JUMP_ENDS || event == event::RUN_ATTACK_ENDS {
            self.host.act(Ask::CallScript, event);
        }
    }

    fn may(self, kind: u32) -> bool {
        self.may_start(kind) && self.host.is(Ask::Wants, kind)
    }

    /// Takes a part and lets it begin
    fn take_over(self, kind: u32) {
        self.capture(WHO, kind);
        if kind == part::TURN {
            let count = self.own.turn.ways.borrow().len() as u32;
            let turn = self.host.number(Ask::Roll, count, 0);
            self.own.turn.way.set(self.own.turn.ways.borrow().get(turn as usize).copied());
        }
        self.activate(kind);
    }

    /// Takes a part unless it may not, prepares it and lets it begin.
    fn begin(self, kind: u32, unscripted: bool, prepare: impl FnOnce()) -> bool {
        if !self.may_start(kind) || (unscripted && self.host.is(Ask::IsScripted, 0)) {
            return false;
        }
        self.capture(WHO, kind);
        prepare();
        self.activate(kind);
        true
    }

    /// `script_try_*`
    pub fn tries(self, kind: u32) -> bool {
        let is_ready = || match kind {
            part::TURN => !self.own.turn.ways.borrow().is_empty(),
            part::THREAT => !self.own.threat.animation.get().is_null(),
            _ => true,
        };
        let does = self.find(kind).is_some() && !self.host.is(Ask::IsScripted, 0) && is_ready() && self.may(kind);
        if does {
            self.take_over(kind);
        }
        does
    }

    /// `update_schedule`
    pub(super) fn use_abilities(self) {
        for kind in [part::THREAT, part::JUMP, part::TURN, part::RUN_ATTACK, part::MELEE_JUMP] {
            if self.find(kind).is_none() {
                continue;
            }
            if kind == part::JUMP {
                self.jumps_at_enemy();
            } else if (kind != part::MELEE_JUMP || self.has_strikes()) && self.may(kind) {
                self.take_over(kind);
            }
        }
    }

    fn has_strikes(self) -> bool {
        self.own.strikes.iter().all(|motion| motion.get() != super::NO_MOTION)
    }

    // ---- jumps

    fn begin_usual_jump(self) -> bool {
        self.begin(part::JUMP, true, || self.own.jump.plan.force.set(-1.0))
    }

    /// `check_attack_jump`
    fn jumps_at_enemy(self) {
        let Some(enemy) = self.host.enemy() else { return };
        if self.host.is(Ask::IsScripted, 0)
            || !self.host.is(Ask::Wants, part::JUMP)
            || !self.host.is(Ask::SeesEnemy, 0)
            || !self.reaches_somebody(enemy)
            || !self.may_start(part::JUMP)
        {
            return;
        }
        let plan = &self.own.jump.plan;
        plan.set(flag::PREPARE_SKIP | flag::USE_TARGET_POSITION, false);
        plan.set(flag::USE_AUTO_AIM, true);
        plan.target.set(enemy);
        plan.place.set(self.place_of(enemy));
        self.begin_usual_jump();
    }

    /// `check_if_jump_possible`
    pub fn may_jump(self, place: Vec3, has_to_reach: bool) -> bool {
        self.host.is(Ask::Wants, part::JUMP) && (!has_to_reach || self.reaches(place, false)) && self.may_start(part::JUMP)
    }

    /// `jump_if_possible`
    pub fn jump_if_possible(self, leap: &Leap) -> bool {
        if !self.host.is(Ask::Wants, part::JUMP) {
            return false;
        }
        let at_once = !leap.target.is_null() && self.host.whom(Whom::IsJumpedAtOnce, leap.target, 0);
        if (leap.has_to_reach && !self.reaches(leap.place, at_once)) || !self.may_start(part::JUMP) {
            return false;
        }
        let plan = &self.own.jump.plan;
        plan.set(flag::USE_AUTO_AIM, leap.aims);
        plan.set(flag::DONT_USE_VELOCITY_BOUNCE, !leap.bounces);
        plan.set(flag::USE_TARGET_POSITION | flag::PREPARE_SKIP, true);
        plan.target.set(leap.target);
        plan.place.set(leap.place);
        self.begin_usual_jump()
    }

    /// `jump`, `script_jump`. Without a force it does not prepare.
    pub fn jump_there(self, place: Vec3, force: Option<f32>) {
        self.begin(part::JUMP, false, || {
            let plan = &self.own.jump.plan;
            plan.target.set(core::ptr::null());
            plan.place.set(place);
            plan.force.set(force.unwrap_or(-1.0));
            if force.is_none() {
                plan.set(flag::PREPARE_SKIP, true);
            }
        });
    }

    /// `script_try_jump`. Not while another script moves it (`mob_capture`, `logic`). What the mutant itself thinks of it
    /// does not matter: that is about its own pace.
    pub fn tries_jump(self, place: Vec3, force: f32, skips_prepare: bool) -> bool {
        if self.find(part::JUMP).is_none() || self.host.is(Ask::IsScripted, 0) || !self.may_start(part::JUMP) {
            return false;
        }
        self.capture(WHO, part::JUMP);
        let jump = &self.own.jump;
        jump.plan.target.set(core::ptr::null());
        jump.plan.place.set(place);
        jump.plan.force.set(force);
        jump.plan.set(flag::PREPARE_SKIP, skips_prepare); // the flags stay from jump to jump
        // It hits only its target, but flies to where it was told.
        let enemy = self.host.enemy();
        if let Some(enemy) = enemy {
            jump.plan.target.set(enemy);
            jump.plan.set(flag::USE_TARGET_POSITION, true);
        }
        let at_once = enemy.is_some_and(|enemy| self.host.whom(Whom::IsJumpedAtOnce, enemy, 0));
        // Whether it gets there depends on PREPARE_SKIP, and is not known for all: a bloodsucker learns to jump after the
        // settings have been read.
        let jumps = !jump.knows_reach.get() || self.reaches(place, at_once);
        if jumps {
            self.activate(part::JUMP);
        } else {
            self.release(WHO, part::JUMP);
        }
        jumps
    }

    // ---- what others have it play

    /// `ta_activate`
    pub fn plays_triple(self, motions: &super::play::Motions) {
        self.begin(part::TRIPLE, false, || self.own.triple.motions.set(*motions));
    }

    /// `ta_pointbreak`
    pub fn end_triple(self) {
        if self.is_active(part::TRIPLE) {
            self.finish_triple();
        }
    }

    /// `seq_run`
    pub fn plays_one(self, motion: Motion) {
        self.begin(part::SEQUENCER, false, || *self.own.sequence.motions.borrow_mut() = vec![motion]);
    }

    /// `critical_wound`
    pub fn suffers(self, animation: *const core::ffi::c_char) {
        self.begin(part::WOUND, false, || self.own.wound.set(animation));
    }
}

/// `load_jump_data`: which flags a jump has that has these animations
pub(super) fn flags(flags: u32, prepares: bool, prepares_in_move: bool, lands: bool) -> u32 {
    let mut flags = flags | flag::GLIDE_ONCE | flag::GLIDE_ON_PREPARE_FAILED;
    if prepares_in_move {
        flags |= flag::PREPARE_IN_MOVE;
    } else if !prepares {
        flags |= flag::PREPARE_SKIP;
    }
    if !lands {
        flags |= flag::GROUND_SKIP;
    }
    flags
}

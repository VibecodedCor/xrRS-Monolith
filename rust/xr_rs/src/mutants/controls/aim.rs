//! How a mutant defends itself against the actor aiming at it, by shaking the camera: `anti_aim_ability`

use super::host::Ask;
use super::{event, part, Game};
use crate::math::PI;
use crate::mutants::fight::{is_ahead, is_lasting, whole, Attention, AttentionSpeeds};
use crate::mutants::tables::Anim;
use core::cell::Cell;

const WHO: u32 = part::ANTI_AIM;

/// Besides turning, which it can go on with
const TAKEN: [u32; 3] = [part::ANIMATION, part::PATH, part::MOVEMENT];

/// Of somebody who does not aim at it
const UNSEEN: Attention = Attention { level: 0.0, angle: PI };

pub(super) struct Defence {
    /// In seconds, before it notices anything again
    pub timeout: Cell<f32>,
    pub speeds: Cell<AttentionSpeeds>,
    attention: Cell<Attention>,
    noticed: Cell<u32>,
    began: Cell<u32>,
    strikes_at: Cell<u32>,
    animation_ends: Cell<u32>,
    effect_ends: Cell<u32>,
    has_effect: Cell<bool>,
}

impl Defence {
    pub fn new() -> Self {
        Defence {
            timeout: 0.0.into(),
            speeds: AttentionSpeeds { max_angle: 0.5, gain: 0.0, loss: 0.0 }.into(),
            attention: UNSEEN.into(),
            noticed: 0.into(),
            began: 0.into(),
            strikes_at: 0.into(),
            animation_ends: 0.into(),
            effect_ends: 0.into(),
            has_effect: false.into(),
        }
    }
}

impl Game<'_> {
    /// `check_update_condition`: whether the actor could aim at it
    fn could_be_aimed_at(self) -> bool {
        self.host.is(Ask::IsAlive, 0) && self.host.is(Ask::FightsArmedActor, 0)
    }

    fn sees_ahead(self) -> bool {
        self.enemy_place().is_some_and(|enemy| is_ahead(self.host.place(), self.host.dir(), enemy))
    }

    /// `check_start_condition`
    pub(super) fn may_defend(self) -> bool {
        let is_forced = || self.host.mutant().is_defence_forced.get();
        if self.is_active(WHO) || self.host.is(Ask::IsScripted, 0) && !is_forced() {
            return false;
        }
        self.host.is(Ask::Wants, WHO)
            && !TAKEN.into_iter().any(|kind| self.is_taken(kind))
            && self.could_be_aimed_at()
            && !self.own.motion.is_ordered()
            && !(self.own.defence.attention.get().level < 1.0 && !is_forced())
            && self.sees_ahead()
    }

    /// `update_schedule`
    pub(super) fn defend(self) {
        let own = &self.own.defence;
        let now = self.host.now;
        if !self.could_be_aimed_at() {
            self.end_defence();
            return;
        }
        if self.may_defend() {
            self.activate(WHO);
        }
        if self.is_active(WHO) {
            if now < own.strikes_at.get() {
                return;
            }
            if !own.has_effect.get() {
                self.shake_aim();
            }
            if now < own.effect_ends.get() {
                return;
            }
            self.end_defence();
        }
        if !is_lasting(own.began.get(), whole(own.timeout.get() * 1000.0), now) {
            self.watch_aim();
        }
    }

    /// `activate`
    pub(super) fn begin_defence(self) {
        let own = &self.own.defence;
        let now = self.host.now;
        let after = |seconds: f32| now.wrapping_add(whole(seconds * 1000.0));
        TAKEN.into_iter().for_each(|kind| self.capture(WHO, kind));
        self.listen(WHO, event::ANIMATION_END);
        self.go(WHO, false);
        self.stand(WHO);
        own.began.set(now);
        own.strikes_at.set(after(self.hits_after(Anim::AntiAimAbility as u32, 0)));
        if let Some((motion, length)) = self.about_motion(Anim::AntiAimAbility as u32, 0) {
            self.play(WHO, motion);
            own.animation_ends.set(after(length));
        }
        self.host.mutant().is_defence_forced.set(false);
    }

    /// `start_camera_effector`
    fn shake_aim(self) {
        let own = &self.own.defence;
        own.has_effect.set(true);
        let length = self.host.float(Ask::ShakeAim, 0);
        let ends = self.host.now.wrapping_add(whole(length * 1000.0));
        own.effect_ends.set(ends.max(own.animation_ends.get()));
    }

    /// `do_deactivate`
    pub(super) fn end_defence(self) {
        if self.is_active(WHO) {
            // When the mutant is destroyed, its model can be gone before.
            if self.host.is(Ask::HasModel, 0) {
                self.deactivate(WHO);
            }
            self.host.mutant().is_defence_forced.set(false);
        }
    }

    /// `deactivate`
    pub(super) fn leave_defence(self) {
        let own = &self.own.defence;
        TAKEN.into_iter().for_each(|kind| self.release(WHO, kind));
        self.stop_listening(WHO, event::ANIMATION_END);
        self.host.act(Ask::StopShaking, 0);
        own.has_effect.set(false);
        own.noticed.set(self.host.now);
        own.attention.set(UNSEEN);
    }

    /// `watch_aim`
    fn watch_aim(self) {
        let own = &self.own.defence;
        let now = self.host.now;
        let before = own.noticed.replace(now);
        let time = if before == 0 { 0 } else { now.wrapping_sub(before) };
        let mut attention = own.attention.get();
        attention.notice(&own.speeds.get(), self.host.float(Ask::AimedPastBy, 0), self.sees_ahead(), time);
        own.attention.set(attention);
    }
}

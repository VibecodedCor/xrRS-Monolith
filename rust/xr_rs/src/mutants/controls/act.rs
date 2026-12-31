//! Threats (`CControlThreaten`), pain from a hit at a place that hurts (`CControlCriticalWound`) and attacks while it
//! runs (`CControlRunAttack`)

use super::host::Ask;
use super::{event, part, velocity, Game, Motion, AT_ONCE};
use crate::mutants::control::{ahead_to, faces, in_reach};
use crate::math::scalar::similar;
use crate::math::PI_DIV_6;
use core::cell::Cell;
use core::ffi::c_char;
use core::ptr::null;

pub(super) struct Threat {
    pub animation: Cell<*const c_char>,
    /// When it counts, as a share of the animation
    pub moment: Cell<f32>,
}

impl Threat {
    pub fn new() -> Self {
        Threat { animation: Cell::new(null()), moment: Cell::new(0.0) }
    }
}

/// `SAnimationSignalEventData`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Signal {
    pub motion: Motion,
    pub share: f32,
    pub id: u32,
}
/// `CControlAnimation::eAnimationCustom`
const OWN_SIGNAL: u32 = 1;

impl Game<'_> {
    pub(super) fn may_threaten(self) -> bool {
        !self.is_active(part::THREAT) && !self.is_body_taken() && self.enemy_place().is_some_and(|enemy| self.faces(enemy, PI_DIV_6))
    }

    pub(in crate::mutants) fn faces(self, place: crate::math::Vec3, angle: f32) -> bool {
        faces(self.host.place(), self.host.dir(), place, angle)
    }

    pub(super) fn threaten(self) {
        const WHO: u32 = part::THREAT;
        self.capture_body(WHO);
        self.listen(WHO, event::ANIMATION_SIGNAL);
        self.listen(WHO, event::ANIMATION_END);
        self.go(WHO, false);
        self.stand(WHO);
        self.face_enemy(WHO, Some(1.0));

        let animation = self.own.threat.animation.get();
        self.play(WHO, self.host.motion_named(animation, true));
        let motion = self.host.motion_named(animation, false);
        self.own.tracks.add_signal(motion, self.own.threat.moment.get(), OWN_SIGNAL);
    }

    fn face_enemy(self, who: u32, speed: Option<f32>) {
        let Some(direction) = self.direction(who) else { return };
        if let Some(speed) = speed {
            direction.speed.set(speed);
        }
        if let Some(enemy) = self.enemy_place() {
            direction.heading.set(self.heading_to(enemy));
        }
    }

    pub(super) fn watch_threatened(self) {
        self.face_enemy(part::THREAT, None);
    }

    pub(super) fn threat_goes_on(self, event: u32, signal: Option<Signal>) {
        self.end_of(event, event::THREAT_ENDS);
        if signal.is_some_and(|signal| signal.id == OWN_SIGNAL) {
            self.host.act(Ask::Threaten, 0);
        }
    }

    pub(super) fn leave_threat(self) {
        self.release_body(part::THREAT);
        self.stop_listening(part::THREAT, event::ANIMATION_END);
        self.stop_listening(part::THREAT, event::ANIMATION_SIGNAL);
    }

    pub(super) fn suffer(self) {
        const WHO: u32 = part::WOUND;
        self.capture_body(WHO);
        self.listen(WHO, event::ANIMATION_END);
        self.go(WHO, false);
        self.stand(WHO);
        self.stop_turning(WHO);
        self.play(WHO, self.host.motion_named(self.own.wound.get(), true));
    }

    pub(super) fn leave_wound(self) {
        self.release_body(part::WOUND);
        self.stop_listening(part::WOUND, event::ANIMATION_END);
        self.host.act(Ask::EndWound, 0);
    }

    /// Whether it is about as fast as when it runs
    pub(super) fn runs(self) -> bool {
        const ABOUT: f32 = 2.0;
        let run = self.velocity_with(velocity::RUN);
        similar(self.velocity(), run, ABOUT)
    }

    pub(super) fn may_run_attack(self) -> bool {
        if self.is_active(part::RUN_ATTACK) || self.is_body_taken() {
            return false;
        }
        let Some(enemy) = self.enemy_place() else { return false };
        let [least, most] = self.own.run_attack.get().distance;
        self.faces(enemy, PI_DIV_6)
            && in_reach(self.host.place(), enemy, least, most)
            && self.runs()
            && self.own.next_run_attack.get() <= self.host.now
    }

    pub(super) fn attack_running(self) {
        const WHO: u32 = part::RUN_ATTACK;
        self.capture_body(WHO);
        self.listen(WHO, event::ANIMATION_END);
        self.listen(WHO, event::ANIMATION_START);
        self.go(WHO, false);
        self.stand(WHO);
        self.face_enemy(WHO, Some(3.0));
        self.play(WHO, self.host.motion_named(c"stand_attack_run_0".as_ptr(), true));
    }

    pub(super) fn run_attack_goes_on(self, event: u32) {
        const WHO: u32 = part::RUN_ATTACK;
        match event {
            event::ANIMATION_START => {
                if self.finds_way_past_enemy() {
                    self.go_there(WHO);
                    self.run(WHO, self.velocity_with(velocity::RUN), AT_ONCE);
                } else {
                    self.tell(event::RUN_ATTACK_ENDS);
                }
            }
            event::ANIMATION_END => {
                let [least, most] = self.own.run_attack.get().delay;
                let wait = self.host.number(Ask::RollBetween, least, most);
                self.own.next_run_attack.set(self.host.now.wrapping_add(wait));
                self.tell(event::RUN_ATTACK_ENDS);
            }
            _ => {}
        }
    }

    /// As far as it runs while the animation plays
    fn finds_way_past_enemy(self) -> bool {
        let time = self.own.animation.time().unwrap_or(0.0);
        let speed = self.velocity_with(velocity::RUN);
        let Some(enemy) = self.enemy_place() else { return false };
        let there = ahead_to(self.host.place(), enemy, time, speed);
        self.finds_way(there, velocity::RUN | velocity::STAND)
    }

    pub(super) fn leave_run_attack(self) {
        const WHO: u32 = part::RUN_ATTACK;
        self.lock(part::PATH, false);
        self.release_body(WHO);
        self.stop_listening(WHO, event::ANIMATION_END);
        self.stop_listening(WHO, event::ANIMATION_START);
    }
}

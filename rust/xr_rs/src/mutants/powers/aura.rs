//! What a mutant does to the actor who comes near, seen, heard and measured by the detector: `monster_aura`

use crate::math::scalar::clamp;
use crate::mutants::settings::{self, change};
use crate::rules::{questions, Game};
use core::cell::Cell;

/// `SAura`
#[repr(C)]
pub struct Aura {
    settings: Cell<settings::Aura>,
    /// The effect on the screen, or 0
    effect: Cell<u32>,
    /// Since the last beep of the detector, in seconds
    waited: Cell<f32>,
}

questions! {
    /// `EAuraAsk`
    pub enum AuraAsk {
        IsAlive,
        HasActor,
        IsActorAlive,
        /// To the actor (float)
        Distance,
        /// How loud (float)
        Sound,
        /// Its number
        StartEffect,
        /// Number
        EndEffect,
        StopSounds,
        Beep,
    }
}

type Host<'a> = Game<'a, AuraAsk>;

/// The effect on the screen begins with this share.
const LEAST_SHARE: f32 = 0.01;

impl Aura {
    /// Before the config is read. It is not enabled.
    pub(in crate::mutants) fn none() -> Self {
        // SAFETY: numbers, flags and names that are not there
        Aura { settings: Cell::new(unsafe { core::mem::zeroed() }), effect: Cell::new(0), waited: Cell::new(0.0) }
    }

    pub(in crate::mutants) fn read(&self, settings: &settings::Aura) {
        self.settings.set(*settings);
    }

    /// The section that says what the player sees, or null
    pub(in crate::mutants) fn effect(&self) -> *const core::ffi::c_char {
        self.settings.get().effect
    }

    /// `set_params`, by a script
    pub(crate) fn set(&self, params: [f32; 4]) {
        change(&self.settings, |all| all.take(params));
    }

    /// `calculate`
    pub(crate) fn power(&self, distance: f32) -> f32 {
        const CLOSE: f32 = 0.0001;
        let aura = self.settings.get();
        if distance > aura.max_distance {
            return 0.0;
        }
        if distance < CLOSE {
            return if aura.linear > CLOSE || aura.quadratic > CLOSE { aura.max_power } else { 0.0 };
        }
        let power = aura.linear / distance + aura.quadratic / distance * distance;
        if power < aura.max_power { power } else { aura.max_power }
    }

    /// `get_post_process_factor`: from 0 to 1
    pub(in crate::mutants) fn share(&self, distance: f32) -> f32 {
        clamp(self.power(distance) / self.settings.get().highest_at, 0.0, 1.0)
    }

    /// `check_work_condition`
    fn works(&self, game: Host) -> bool {
        let aura = self.settings.get();
        (aura.works_for_dead || game.is(AuraAsk::IsAlive)) && aura.enabled && game.is(AuraAsk::IsActorAlive)
    }

    /// `update_schedule`
    pub(in crate::mutants) fn update(&self, game: Host) {
        if !self.works(game) {
            self.end(game);
            return;
        }
        let share = self.share(game.float(AuraAsk::Distance));
        game.act(AuraAsk::Sound, share.to_bits());
        if !self.settings.get().effect.is_null() {
            match (share > LEAST_SHARE, self.effect.get()) {
                (true, 0) => self.effect.set(game.number(AuraAsk::StartEffect)),
                (false, 1..) => game.act(AuraAsk::EndEffect, self.effect.take()),
                _ => {}
            }
        }
    }

    /// `remove_pp_effector`
    pub(in crate::mutants) fn end(&self, game: Host) {
        if self.effect.get() != 0 && game.is(AuraAsk::HasActor) {
            game.act(AuraAsk::EndEffect, self.effect.take());
            game.act(AuraAsk::StopSounds, 0);
        }
    }

    /// `play_detector_sound`
    pub(in crate::mutants) fn detect(&self, dt: f32, game: Host) {
        if self.works(game) && self.beeps(game.float(AuraAsk::Distance), dt) {
            game.act(AuraAsk::Beep, 0);
        }
    }

    /// Is it time for the next beep?
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // as in C++: it decides what NaN does
    fn beeps(&self, distance: f32, dt: f32) -> bool {
        let settings::Aura { max_distance, max_power, .. } = self.settings.get();
        if !(distance < max_distance) {
            return false;
        }
        let share = self.share(distance);
        let mut frequency = (distance / max_distance) * (max_power / if share != 0.0 { share } else { 1.0 });
        if distance > 0.65 * max_distance {
            frequency *= 0.5;
        }
        let waited = self.waited.get();
        let beeps = waited > 0.1 + (2.0 - 0.1) * frequency;
        self.waited.set(if beeps { 0.0 } else { waited + dt });
        beeps
    }
}

// ---- C interface: src/xrGame/ai/monsters/monster_aura.cpp --------------------------------


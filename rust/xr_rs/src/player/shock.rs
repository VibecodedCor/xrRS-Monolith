//! After a hard hit they hear and see badly for a while. Port of `SndShockEffector` (`src/xrGame/ActorEffector.cpp`).

use super::Player;
use crate::engine_device as device;
use crate::sound::engine::game::{set_volume_of_effects as set_volume, volume_of_effects as volume};
use crate::view_effects::ffi::{self, StrengthOf};
use crate::view_effects::LoudNoise;

pub(super) struct Shock(*const LoudNoise);

const EFFECT: i32 = super::kinds::HIT;

impl Drop for Shock {
    fn drop(&mut self) {
        // SAFETY: from `xr_rs_shock_new`, and only here
        unsafe {
            set_volume(ffi::xr_rs_shock_volume(&*self.0));
            ffi::xr_rs_shock_free(self.0);
        }
    }
}

impl Player {
    pub(super) fn is_shocked(self) -> bool {
        self.all().shock.is_some()
    }

    /// For `length` milliseconds, unless they are already
    pub(super) fn shock_begins(self, length: f32, power: f32) {
        if self.is_shocked() {
            return;
        }
        let noise = ffi::xr_rs_shock_new();
        // SAFETY: it has just been made.
        unsafe { set_volume(ffi::xr_rs_shock_start(&*noise, length, power, volume(), (*device::data()).time.global)) };
        self.all().shock = Some(Shock(noise));
        self.effects().add_named(EFFECT, c"snd_shock_effector", &StrengthOf::noise(noise));
    }

    /// Whether it goes on
    pub(super) fn shock_goes_on(self) -> bool {
        let Some(Shock(noise)) = self.all().shock else { return false };
        // SAFETY: as long as they are shocked
        unsafe {
            let mut volume = volume();
            ffi::xr_rs_shock_update(&*noise, (*device::data()).time.delta_ms, &mut volume);
            set_volume(volume);
            ffi::xr_rs_shock_is_shown(&*noise)
        }
    }

    pub(super) fn shock_ends(self) {
        let Some(shock) = self.all().shock.take() else { return };
        // SAFETY: it goes at the end of this.
        let is_shown = unsafe { ffi::xr_rs_shock_is_shown(&*shock.0) };
        if is_shown {
            self.effects().remove(EFFECT);
        }
    }
}

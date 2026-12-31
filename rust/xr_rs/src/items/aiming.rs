//! Aiming, the choice of the sights, the change to the launcher under the barrel, and what a weapon gains and loses with its addons.
//! From `CWeapon`, `CWeaponMagazined` and `CWeaponMagazinedWGrenade`. What the numbers become is in [`super::numbers`], which addons
//! fit in [`super::addons`].

use super::addons::{Fit, Kept, Sights, LAUNCHER, SCOPE, SILENCER};
use super::motions::Act;
use super::numbers::{Addon, Silencer, ATTACHABLE, PERMANENT};
use super::states::{kind, option, state, Deed, States};
use crate::gunplay::sights_after;
use crate::mutants::settings::if_there;
use crate::stop::until_thrown;
use crate::weather_config::Section;
use core::ffi::CStr;

/// What `work` answers, or `other` if the game threw
fn asked<T>(other: T, work: impl FnOnce() -> T) -> T {
    let mut answer = other;
    until_thrown(|| answer = work());
    answer
}

/// What comes of [`States::take_off`]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TakenOff {
    /// The game goes on as with any item.
    Usual,
    /// It was not on the weapon.
    Nothing,
}

impl States {
    /// Never to be kept over a deed
    fn addons(&mut self) -> &mut Kept {
        self.game.addons()
    }

    fn fit(&mut self) -> Fit {
        Fit::of(self.numbers())
    }

    fn is_on(&mut self, addon: u8) -> bool {
        let fit = self.fit();
        self.addons().has(&fit, addon)
    }

    /// A weapon at rest rests as it now should.
    fn rests(&mut self) {
        if self.state() == state::IDLE {
            self.play(Act::Idle);
        }
    }

    // ---- aiming ----

    /// `OnZoomIn`
    pub fn zoom_in(&mut self) {
        self.act_with(Deed::Sights, true);
        let scope = self.is_on(SCOPE);
        let focuses = self.numbers().zoom.has_focus && !scope;
        self.act_with(Deed::Focus, focuses);
        if scope {
            self.act_with(Deed::ScopeEffects, true);
        }
        self.act(Deed::HandsMove);
        if self.is(kind::MAGAZINED) {
            self.rests();
            self.act_with(Deed::TellZoom, true);
            self.act_with(Deed::Sway, true);
        }
    }

    /// `OnZoomOut`
    pub fn zoom_out(&mut self) {
        let magazined = self.is(kind::MAGAZINED);
        if magazined && !self.numbers().zoom.on {
            return;
        }
        self.act_with(Deed::Sights, false);
        self.act(Deed::NoFocus);
        self.act_with(Deed::ScopeEffects, false);
        self.act(Deed::HandsMove);
        self.act(Deed::NoLens);
        if magazined {
            self.rests();
            self.act_with(Deed::TellZoom, false);
            self.act_with(Deed::Sway, false);
        }
    }

    // ---- sights ----

    /// `SwitchZoomType`
    pub fn next_sights(&mut self) {
        if !self.numbers().engine_zoom {
            return;
        }
        let has_other = self.numbers().other_aim || self.may(option::ADJUSTS_HANDS);
        let (fit, separate_key, config) = (self.fit(), self.may(option::LAUNCHER_HAS_KEY), self.game.config());
        match asked(Sights::Stay, || self.addons().next_sights(&fit, &config, has_other, separate_key)) {
            Sights::Other => self.choose_sights(1),
            Sights::Usual => self.choose_sights(0),
            Sights::Launcher => return self.launcher_wanted(),
            Sights::Stay => {}
        }
        self.act(Deed::SightsWindow);
    }

    /// `ToggleGrenadeLauncher`
    pub fn launcher_wanted(&mut self) {
        let fit = self.fit();
        if self.addons().toggle_launcher(&fit) {
            self.wants(state::SWITCH);
        }
    }

    /// `SetZoomTypeAndParams`, for the usual sights and the other ones
    fn choose_sights(&mut self, sights: u8) {
        self.look_through(sights);
        let zoom = &self.numbers().zoom;
        let (changes, key) = if sights == 1 { (zoom.changes_second, c"scope_dynamic_zoom_alt") } else { (zoom.changes_first, c"scope_dynamic_zoom") };
        let by_config = || if_there(&Section::new(&self.game.config(), self.game.section()), key).unwrap_or(false);
        let changes = changes != 0 || asked(false, by_config);
        self.numbers().zoom.changes = changes.into();
    }

    /// `SetZoomType`
    fn look_through(&mut self, sights: u8) {
        let before = core::mem::replace(&mut self.addons().now.sights, sights);
        self.act_with(Deed::TellSights, before);
    }

    // ---- the launcher under the barrel ----

    /// `PerformSwitchGL`: to the launcher or back
    pub fn change_barrel(&mut self) {
        let to_launcher = !self.head().launcher;
        self.head().launcher = to_launcher;
        let before = self.addons().now.sights_before;
        let sights = sights_after(to_launcher, self.may(option::LAUNCHER_HAS_KEY), self.may(option::REMEMBERS_AIM), before.into());
        self.look_through(sights as u8);
        self.act(Deed::SightsWindow);
        self.act(Deed::SwapAmmo);
        self.ammo().switch(to_launcher);
        if to_launcher && !self.ask(Deed::Rockets) {
            self.act_with(Deed::SpawnRockets, 1);
        }
        self.changed();
    }

    /// A grenade has left the launcher.
    pub fn launched(&mut self) {
        self.play(Act::Shoot);
        self.act(Deed::LauncherFlame);
    }

    // ---- addons ----

    /// `InitAddons`: the numbers of the weapon with what is on it
    pub fn count_addons(&mut self) {
        if !self.numbers().engine_addons {
            return;
        }
        if self.is(kind::MAGAZINED) {
            self.count_scope();
            let silencer = self.is_on(SILENCER);
            self.act_with(Deed::Silenced, silencer);
            let n = self.numbers();
            n.silencer_now = if silencer { n.silencer } else { Silencer::NONE };
        }
        self.act(Deed::SightsWindow);
        if self.is(kind::LAUNCHER) && self.numbers().launcher_status == ATTACHABLE {
            let launcher = self.is_on(LAUNCHER);
            if launcher {
                self.act(Deed::ReadLauncher);
            }
            let n = self.numbers();
            n.launcher_now = if launcher { n.launcher } else { Addon::NONE };
        }
    }

    fn count_scope(&mut self) {
        let status = self.numbers().scope_status;
        let scope = self.is_on(SCOPE);
        if scope && status == ATTACHABLE {
            self.act_with(Deed::ScopeWindow, true);
        } else if !scope && status != PERMANENT {
            self.act_with(Deed::ScopeWindow, false);
        }
        let n = self.numbers();
        n.scope_now = if scope { n.scope } else { Addon::NONE };
    }

    /// `Attach`. `is`: what the class of the item is; `used`: it is on the weapon, and whether it is its launcher. False if it does
    /// not go on this weapon.
    pub fn put_on(&mut self, item: &CStr, is: u8, used: impl FnOnce(bool)) -> bool {
        let (fit, config) = (self.fit(), self.game.config());
        if self.is(kind::LAUNCHER) && is & LAUNCHER != 0 && self.addons().launcher_fits(&fit, item, true) {
            self.addons().now.on |= LAUNCHER;
            used(true);
            self.count_addons();
            self.act(Deed::ShowAddons);
            self.rests();
            return true;
        }
        let Some(kind) = asked(None, || self.addons().put(&fit, &config, item, is)) else { return false };
        if kind == SCOPE && self.numbers().modular {
            self.act_with(Deed::HandsScope, true);
        }
        used(false);
        self.act(Deed::ShowAddons);
        self.count_addons();
        true
    }

    /// `Detach`
    pub fn take_off(&mut self, item: &CStr) -> TakenOff {
        let (fit, config) = (self.fit(), self.game.config());
        if self.is(kind::LAUNCHER) && self.addons().launcher_fits(&fit, item, false) {
            self.addons().now.on &= !LAUNCHER;
            // The launcher goes without its grenade.
            if !self.head().launcher {
                self.change_barrel();
            }
            self.act(Deed::Unload);
            self.change_barrel();
            self.act(Deed::ShowAddons);
            self.rests();
            self.count_addons();
            return TakenOff::Usual;
        }
        let Some((kind, was_on)) = asked(None, || self.addons().take(&fit, &config, item)) else { return TakenOff::Usual };
        if !was_on {
            self.act_with(Deed::AlreadyOff, kind);
            return TakenOff::Nothing;
        }
        if kind == SCOPE {
            self.act_with(Deed::HandsScope, false);
        }
        self.act(Deed::ShowAddons);
        self.count_addons();
        if kind == SCOPE && self.numbers().modular && self.addons().now.sights == 1 {
            self.choose_sights(0);
        }
        TakenOff::Usual
    }
}

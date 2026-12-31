//! What is on a weapon: its scope, silencer and grenade launcher, which others would fit, what is seen of them and which sights
//! the player looks through. From `CWeapon`, `CWeaponMagazined` and `CWeaponMagazinedWGrenade`. What an addon changes in the
//! numbers of a weapon is in [`super::numbers`]; windows, models and items stay C++.

use super::numbers::Numbers;
use crate::core_math::class_of;
use crate::math::random::Shared;
use crate::mutants::settings::if_there;
use crate::weather_config::{Config, Section};
use core::ffi::CStr;
use std::ffi::CString;

/// `eWeaponAddon...`: kinds of addons, and bits of [`Now::on`]
pub const SCOPE: u8 = 1;
pub const LAUNCHER: u8 = 2;
pub const SILENCER: u8 = 4;

/// `EWeaponAddonStatus`
const DISABLED: u8 = 0;
const PERMANENT: u8 = 1;
const ATTACHABLE: u8 = 2;

/// `XrRsAddonsNow`: what scripts, saved games and packets see or change
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    /// `m_flagsAddOnState`: the removable ones that are on it
    pub on: u8,
    /// `m_cur_scope`: which of the scopes
    pub scope: u8,
    /// `m_zoomtype`: 0 the usual sights, 1 the other ones, 2 those of the launcher
    pub sights: u8,
    /// `zoomTypeBeforeLauncher`
    pub sights_before: u8,
    /// `isGrenadeLauncherActive`
    pub uses_launcher: bool,
    /// `m_bSilencerBoneHidden`
    pub hides_silencer: bool,
}

/// `XrRsAddonsFit`: what the weapon can have
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    scope: u8,
    silencer: u8,
    launcher: u8,
    /// `m_bUseEngineAttachments`. Without that, scripts do it all.
    by_engine: bool,
    /// `m_modular_attachments`: the scopes in the list are items. Else each is a section that names one.
    modular: bool,
}

impl Fit {
    pub fn of(n: &Numbers) -> Fit {
        Fit { scope: n.scope_status as u8, silencer: n.silencer_status as u8, launcher: n.launcher_status as u8, by_engine: n.engine_addons, modular: n.modular }
    }

    pub const NOTHING: Fit = Fit { scope: 0, silencer: 0, launcher: 0, by_engine: false, modular: false };

    fn status(&self, kind: u8) -> u8 {
        match kind {
            SCOPE => self.scope,
            SILENCER => self.silencer,
            _ => self.launcher,
        }
    }
    /// `ScopeAttachable` and the others
    pub fn takes(&self, kind: u8) -> bool {
        self.by_engine && self.status(kind) == ATTACHABLE
    }
    /// `RemovableAddons`
    fn removable(&self) -> u8 {
        [SCOPE, SILENCER, LAUNCHER].into_iter().filter(|&kind| self.status(kind) == ATTACHABLE).sum()
    }
}

/// Answers of [`Kept::can_put`] and [`Kept::can_take`]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fits {
    /// Not an addon of this weapon
    Unknown,
    Yes,
    No,
}

/// What becomes of a bone of the model
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Bone {
    #[default]
    Stays,
    Shown,
    Hidden,
    /// If the model has it at all
    HiddenIfThere,
}

/// `XrRsHandsBone`: a bone of the weapon in the hands
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HandsBone {
    /// Of `NAMES` in C++
    pub name: u8,
    pub is_shown: bool,
    /// A model without this bone says nothing.
    pub is_quiet: bool,
}
const SCOPE_BONE: u8 = 0;
const SILENCER_BONE: u8 = 1;
const LAUNCHER_BONE: u8 = 2;
const WITHOUT_SCOPE: u8 = 3;
const WITH_SCOPE: u8 = 4;
/// So many bones there are at most.
pub const HANDS_BONES: usize = 5;

/// What the key for other sights does
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sights {
    Stay,
    Usual,
    Other,
    Launcher,
}

/// What Rust holds of the addons
#[repr(C)]
#[derive(Default)]
pub struct Kept {
    pub now: Now,
    /// `m_scopes`
    scopes: Vec<CString>,
    /// Sections of the silencer and the launcher that fit
    silencer: Option<CString>,
    launcher: Option<CString>,
    /// Textures of the usual and of the other sights
    textures: [Option<CString>; 2],
}

/// Names that the config gives. `text` is None for a null.
pub enum Name {
    Silencer,
    Launcher,
    Texture,
    OtherTexture,
}

impl Kept {
    fn slot(&mut self, name: Name) -> &mut Option<CString> {
        match name {
            Name::Silencer => &mut self.silencer,
            Name::Launcher => &mut self.launcher,
            Name::Texture => &mut self.textures[0],
            Name::OtherTexture => &mut self.textures[1],
        }
    }
    pub fn set_name(&mut self, name: Name, text: Option<&CStr>) {
        *self.slot(name) = text.map(Into::into);
    }
    pub fn name(&self, kind: u8) -> Option<&CStr> {
        if kind == SILENCER { &self.silencer } else { &self.launcher }.as_deref()
    }
    pub fn clear_scopes(&mut self) {
        self.scopes.clear();
    }
    pub fn add_scope(&mut self, section: &CStr) {
        self.scopes.push(section.into());
    }
    pub fn scope_count(&self) -> usize {
        self.scopes.len()
    }

    /// `m_scopes[m_cur_scope]`. An upgrade can make the list shorter than the number of the scope that is on it. The first
    /// counts then, where C++ read past the end.
    pub fn scope(&self) -> Option<&CStr> {
        self.scopes.get(usize::from(self.now.scope)).or(self.scopes.first()).map(|s| &**s)
    }

    /// The item that a section of the list stands for
    fn item_of<'a>(fit: &Fit, config: &'a Config, scope: &'a CStr) -> &'a CStr {
        if fit.modular { scope } else { Section::new(config, scope).ask_text(c"scope_name", true).unwrap_or(c"") }
    }

    /// `GetScopeName`: the item of the scope that is on it, or that would be the first
    pub fn scope_item<'a>(&'a self, fit: &Fit, config: &'a Config) -> Option<&'a CStr> {
        self.scope().map(|scope| Self::item_of(fit, config, scope))
    }

    /// `IsScopeAttached` and the others
    pub fn has(&self, fit: &Fit, kind: u8) -> bool {
        fit.by_engine
            && match fit.status(kind) {
                ATTACHABLE => self.now.on & kind != 0,
                status => status == PERMANENT,
            }
    }

    /// The addon that an item is, if it can be put on now. `is`: what the class of the item is
    fn to_put(&self, fit: &Fit, item: &CStr, is: u8) -> Option<u8> {
        let same = |kind| is & kind != 0 && (kind == SCOPE || self.name(kind) == Some(item));
        [SCOPE, SILENCER, LAUNCHER].into_iter().find(|&kind| same(kind) && fit.removable() & !self.now.on & kind != 0)
    }

    /// `CanAttach`
    pub fn can_put(&self, fit: &Fit, config: &Config, item: &CStr, is: u8) -> Fits {
        if !fit.by_engine {
            return Fits::No;
        }
        match self.to_put(fit, item, is) {
            Some(SCOPE) if !self.scopes.iter().any(|s| Self::item_of(fit, config, s) == item) => Fits::No,
            Some(_) => Fits::Yes,
            None => Fits::Unknown,
        }
    }

    /// `CanDetach`. While there is a scope that names an item, only that comes off, and the launcher of a weapon that shoots with it
    /// (`shoots_launcher`).
    pub fn can_take(&self, fit: &Fit, config: &Config, item: &CStr, shoots_launcher: bool) -> Fits {
        if !fit.by_engine {
            return Fits::No;
        }
        if shoots_launcher && self.launcher_fits(fit, item, false) {
            return Fits::Yes;
        }
        let removable = fit.removable() & self.now.on;
        if removable & SCOPE != 0 && (!fit.modular || self.scope() == Some(item)) {
            let known = self.scopes.iter().any(|s| Self::item_of(fit, config, s) == item);
            return if known { Fits::Yes } else { Fits::No };
        }
        let one = [SILENCER, LAUNCHER].into_iter().any(|kind| removable & kind != 0 && self.name(kind) == Some(item));
        if one { Fits::Yes } else { Fits::Unknown }
    }

    /// `Attach`: the kind that is on it now
    pub fn put(&mut self, fit: &Fit, config: &Config, item: &CStr, is: u8) -> Option<u8> {
        let kind = self.to_put(fit, item, is)?;
        if kind == SCOPE {
            if let Some(at) = self.scopes.iter().rposition(|s| Self::item_of(fit, config, s) == item) {
                self.now.scope = at as u8;
            }
        }
        self.now.on |= kind;
        Some(kind)
    }

    /// `Detach`: the kind that this item is, and whether it was on
    pub fn take(&mut self, fit: &Fit, config: &Config, item: &CStr) -> Option<(u8, bool)> {
        let is_scope = fit.scope == ATTACHABLE && self.scopes.iter().filter(|s| Self::item_of(fit, config, s) == item).count() != 0;
        let kind = if is_scope {
            self.now.scope = 0;
            SCOPE
        } else {
            [SILENCER, LAUNCHER].into_iter().find(|&kind| fit.status(kind) == ATTACHABLE && self.name(kind) == Some(item))?
        };
        let was_on = self.now.on & kind != 0;
        self.now.on &= !kind;
        Some((kind, was_on))
    }

    /// `CWeaponMagazinedWGrenade` looks for its launcher first. An item without a name is one that no launcher has.
    pub fn launcher_fits(&self, fit: &Fit, item: &CStr, puts: bool) -> bool {
        let on = self.now.on & LAUNCHER != 0;
        fit.launcher == ATTACHABLE && on != puts && self.launcher.as_deref().unwrap_or(c"") == item
    }

    /// `AddonsNow`: the items on it that count for weight and price
    pub fn items<'a>(&'a self, fit: &Fit, config: &'a Config) -> impl Iterator<Item = &'a CStr> {
        let named = |kind| self.name(kind).filter(|n| self.has(fit, kind) && !n.is_empty());
        let scope = if self.has(fit, SCOPE) { self.scope_item(fit, config) } else { None };
        [named(LAUNCHER), scope, named(SILENCER)].into_iter().flatten()
    }

    /// `net_Spawn`: the configs can have fewer scopes than when the game was saved. The upgrades, which can add some, are on by
    /// now. Gives the number of a scope that was on it and is gone.
    pub fn lose_scope(&mut self, fit: &Fit) -> Option<u8> {
        let number = self.now.scope;
        if usize::from(number) < self.scopes.len() {
            return None;
        }
        self.now.scope = 0;
        let was_on = fit.scope == ATTACHABLE && self.now.on & SCOPE != 0;
        if was_on {
            self.now.on &= !SCOPE;
        }
        was_on.then_some(number)
    }

    /// `net_Spawn`: a weapon that comes with a scope, but nobody said with which. The first in the list stands for none.
    pub fn choose_scope(&mut self, fit: &Fit, random: &Shared) -> bool {
        let chooses = fit.modular && self.now.scope == 0 && self.now.on & SCOPE != 0 && self.scopes.len() > 1;
        if chooses {
            self.now.scope = random.rand_i_range(1, self.scopes.len() as i32) as u8;
        }
        chooses
    }

    /// `SetSilencerName`. One that is on it is only renamed while the weapon appears. The item that comes off is made from this
    /// name, so it must be of the same class.
    pub fn rename_silencer(&mut self, fit: &Fit, config: &Config, section: &CStr, appears: bool) -> bool {
        if fit.silencer != ATTACHABLE {
            return false;
        }
        let class = |name: &CStr| Section::new(config, name).ask_text(c"class", false).map(|c| class_of(c.to_bytes()));
        let new = class(section);
        if new.is_none() || new != class(self.silencer.as_deref().unwrap_or(c"")) || (self.has(fit, SILENCER) && !appears) {
            return false;
        }
        self.silencer = Some(section.into());
        true
    }

    // ---- what is seen ----

    fn shows_silencer(&self, fit: &Fit) -> bool {
        self.has(fit, SILENCER) && !self.now.hides_silencer
    }

    /// `UpdateHUDAddonsVisibility`
    pub fn hands_bones(&self, fit: &Fit) -> Vec<HandsBone> {
        let mut bones = Vec::with_capacity(HANDS_BONES);
        if !fit.by_engine {
            return bones;
        }
        let mut set = |name, is_shown, is_quiet| bones.push(HandsBone { name, is_shown, is_quiet });
        if fit.modular {
            set(SCOPE_BONE, false, true);
            if fit.takes(SCOPE) {
                let has = self.has(fit, SCOPE);
                set(WITHOUT_SCOPE, !has, true);
                set(WITH_SCOPE, has, true);
            }
        }
        let shown = [(SCOPE_BONE, SCOPE, self.has(fit, SCOPE)), (SILENCER_BONE, SILENCER, self.shows_silencer(fit)), (LAUNCHER_BONE, LAUNCHER, self.has(fit, LAUNCHER))];
        for (bone, kind, is_shown) in shown.into_iter().skip(fit.modular.into()) {
            match fit.status(kind) {
                ATTACHABLE => set(bone, is_shown, false),
                DISABLED => set(bone, false, true),
                PERMANENT => set(bone, true, true),
                _ => (),
            }
        }
        bones
    }

    /// `UpdateAddonsVisibility`: scope, silencer and launcher of the weapon that others see. Without a launcher, the rifle is used.
    pub fn bones(&mut self, fit: &Fit) -> [Bone; 3] {
        if fit.takes(LAUNCHER) && !self.has(fit, LAUNCHER) {
            self.now.uses_launcher = false;
        }
        [(SCOPE, self.has(fit, SCOPE)), (SILENCER, self.shows_silencer(fit)), (LAUNCHER, self.has(fit, LAUNCHER))].map(|(kind, is_shown)| {
            match fit.status(kind) {
                _ if !fit.by_engine => Bone::Stays,
                ATTACHABLE if is_shown => Bone::Shown,
                ATTACHABLE => Bone::Hidden,
                DISABLED => Bone::HiddenIfThere,
                _ => Bone::Stays,
            }
        })
    }

    // ---- sights ----

    fn has_listed_scope(&self) -> bool {
        self.now.on & SCOPE != 0 && !self.scopes.is_empty()
    }

    /// `UpdateUIScope`: the texture of the sights, which is asked for once
    pub fn texture(&mut self, fit: &Fit, config: &Config, own: &CStr) -> Option<&CStr> {
        let own = Section::new(config, own);
        let there = |from: &Section, key| from.ask_text(key, false).filter(|t| !t.is_empty()).map(CString::from);
        match self.now.sights {
            0 if self.has_listed_scope() => {
                if self.textures[0].is_none() || fit.modular {
                    let item = self.scope_item(fit, config).unwrap_or(c"");
                    let texture = Section::new(config, item).ask_text(c"scope_texture", true).filter(|t| !t.is_empty()).map(CString::from);
                    self.textures[0] = texture;
                }
                self.textures[0].as_deref()
            }
            0 => {
                let texture = there(&own, c"scope_texture");
                let has = texture.is_some();
                if self.textures[0].is_none() {
                    self.textures[0] = texture;
                }
                self.textures[0].as_deref().filter(|_| has) // else that of a scope that is gone would stay
            }
            1 => {
                if self.textures[1].is_none() {
                    self.textures[1] = there(&own, c"scope_texture_alt");
                }
                self.textures[1].as_deref()
            }
            _ => None,
        }
    }

    /// `SDS_Radius`: the texture that says how wide the lens is
    pub fn lens_texture(&self, config: &Config, own: &CStr, other: bool) -> Option<&CStr> {
        if self.now.sights == 2 {
            return None;
        }
        let texture = self.textures[usize::from(other)].as_deref();
        let has = self.has_listed_scope() || Section::new(config, own).ask_text(c"scope_texture", false).is_some_and(|t| !t.is_empty());
        texture.filter(|_| has)
    }

    /// `SwitchZoomType`. `has_other`: the weapon has other sights of its own; `separate_key`: the launcher has a key of its own
    pub fn next_sights(&self, fit: &Fit, config: &Config, has_other: bool, separate_key: bool) -> Sights {
        let of_scope = || {
            let item = || self.scope_item(fit, config).unwrap_or(c"");
            fit.modular && self.has(fit, SCOPE) && if_there(&Section::new(config, item()), c"use_alt_aim_hud").unwrap_or(false)
        };
        match () {
            _ if self.now.sights == 0 && (has_other || of_scope()) => Sights::Other,
            _ if !separate_key && self.has(fit, LAUNCHER) => Sights::Launcher,
            _ if self.now.sights != 0 => Sights::Usual,
            _ => Sights::Stay,
        }
    }

    /// `ToggleGrenadeLauncher`: false if there is none
    pub fn toggle_launcher(&mut self, fit: &Fit) -> bool {
        if !self.now.uses_launcher {
            self.now.sights_before = self.now.sights;
        }
        let has = self.has(fit, LAUNCHER);
        self.now.uses_launcher ^= has;
        has
    }
}

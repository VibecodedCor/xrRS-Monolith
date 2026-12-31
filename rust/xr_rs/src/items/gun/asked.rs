//! What the menus, the cards of things and upgrades want to know of a weapon and do with it.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{kind, Arm, CStr, Item, Section};
use crate::configs::{self, SharedStr};
use crate::items::addons::{Fits, LAUNCHER, SCOPE, SILENCER};
use crate::object::{Kind, Object};
use crate::items::bag::Carried;
use crate::mutants::settings::needed;
use core::ffi::{c_char, c_void};
use core::ptr::null;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addon {
    Scope,
    Silencer,
    Launcher,
}

/// What is seen on its icon. Lists are in the order of [`Addon`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Looks {
    /// `GetAddonsState`
    pub flags: u32,
    /// Where an addon that can be on it is on the icon
    pub at: [[i32; 2]; 3],
    pub can_be: [bool; 3],
    pub is_on: [bool; 3],
    pub is_rpg7: bool,
}

impl Addon {
    fn bit(self) -> u8 {
        match self {
            Addon::Scope => SCOPE,
            Addon::Silencer => SILENCER,
            Addon::Launcher => LAUNCHER,
        }
    }
}

/// What addon the class of a thing makes it
fn sort_of(thing: Object) -> u8 {
    let is = |kind, bit| if thing.is(kind) { bit } else { 0 };
    is(Kind::Scope, SCOPE) | is(Kind::Silencer, SILENCER) | is(Kind::GrenadeLauncher, LAUNCHER)
}

/// Something to shoot with
#[derive(Clone, Copy)]
pub struct Gun(Object, Arm);

/// The safety of all of these: the weapon is there, and only the main thread asks.
impl Gun {
    pub(crate) fn of(object: Object) -> Option<Gun> {
        object.whole().map(|gun| Gun(object, Arm(gun)))
    }
    /// Of a `CInventoryItem`, which may be null
    pub(crate) fn of_item(item: *mut c_void) -> Option<Gun> {
        let item = Carried::of_class(item);
        if item.is_there() { Gun::of(item.object()) } else { None }
    }
    pub(crate) fn has_magazine(self) -> bool {
        self.1.is(kind::MAGAZINED)
    }
    /// It is on, and can come off.
    pub(crate) unsafe fn has(self, addon: Addon) -> bool {
        self.1.fit().takes(addon.bit()) && self.1.has(addon.bit())
    }
    /// It goes into the bag.
    pub(crate) unsafe fn take_off(self, addon: Addon) {
        let Some(section) = self.section_of(addon) else { return };
        if self.1.take_off(&section) {
            Item::give(self.1.item(), &section);
        }
    }
    /// Whether there is a launcher on it that has its own magazine
    pub(crate) unsafe fn has_launcher_on(self) -> bool {
        self.1.is(kind::LAUNCHER) && self.1.has(LAUNCHER)
    }
    /// From the magazine to the launcher and back
    pub(crate) unsafe fn switch_barrel(self) {
        self.1.does().change_barrel();
    }
    pub(crate) unsafe fn unload(self, keep: bool) {
        self.1.unload(keep);
    }
    /// What is in the magazine
    pub(crate) unsafe fn rounds(self) -> i32 {
        self.1.ammo().head.loaded
    }
    /// How much fits into it
    pub(crate) unsafe fn room(self) -> i32 {
        self.1.ammo().head.size
    }
    /// The sections of what it shoots
    pub(crate) unsafe fn ammo<'a>(self) -> &'a [SharedStr] {
        self.1.kinds(false)
    }
    /// The same of the launcher, if one is on
    pub(crate) unsafe fn grenades<'a>(self) -> &'a [SharedStr] {
        if self.has_launcher_on() { self.1.kinds(true) } else { &[] }
    }
    pub(crate) unsafe fn looks(self) -> Looks {
        let (gun, fit, numbers) = (self.1, self.1.fit(), self.1.numbers());
        let all = [Addon::Scope, Addon::Silencer, Addon::Launcher].map(Addon::bit);
        let can_be = all.map(|kind| fit.takes(kind));
        let mut at = [[0; 2], numbers.silencer_icon, numbers.launcher_icon];
        if can_be[0] {
            let (config, scope) = (gun.config(), gun.addons().scope().unwrap_or_default().to_owned());
            let scope = Section::new(&config, &scope);
            at[0] = [c"scope_x", c"scope_y"].map(|line| needed::<i32>(&scope, line));
        }
        for (at, can_be) in at.iter_mut().zip(can_be) {
            if !can_be {
                *at = [0; 2];
            }
        }
        Looks { flags: gun.addons().now.on.into(), at, can_be, is_on: all.map(|kind| gun.has(kind)), is_rpg7: gun.is(kind::RPG7) }
    }
    /// The conditions from which on it misfires, and does so most often
    pub(crate) unsafe fn misfires(self) -> [f32; 2] {
        [self.1.numbers().jams_from, self.1.numbers().jams_to]
    }
    /// The section of an addon that is on it, or that could be. The game keeps the text. Null if there is none
    pub(crate) unsafe fn addon(self, addon: Addon) -> *const c_char {
        self.section_of(addon).map_or(null(), |name| configs::shared(name.to_bytes()).c_text())
    }
    fn section_of(self, addon: Addon) -> Option<super::CString> {
        match addon {
            Addon::Scope => self.1.scope_item(),
            _ => self.1.addons().name(addon.bit()).map(CStr::to_owned),
        }
    }

    // ---- what those want to know who shoot with it, or look for something to shoot with ----

    /// The same, with what the bag is to get yet
    pub(crate) unsafe fn all_ammo_to_come(self) -> i32 {
        self.1.all_ammo(true)
    }
    /// `GetAmmoMagSize`
    pub(crate) fn magazine_size(self) -> i32 {
        self.1.ammo().head.size
    }
    pub(crate) fn object(self) -> Object {
        self.0
    }
    pub(crate) fn numbers<'a>(self) -> &'a crate::items::numbers::Numbers {
        self.1.numbers()
    }
    /// A key of the player, `EGameActions`, goes down.
    pub(crate) unsafe fn press(self, key: u32) {
        self.1.key(key, 1);
    }
    // ---- what scripts want ----

    /// `CanAttach`, `Attach`, `CanDetach` and `Detach`. The one who has it gets what comes off if `gives`.
    pub(crate) unsafe fn takes_addon(self, addon: Object) -> bool {
        self.has_magazine() && self.1.can_put(addon.section().c_str().unwrap_or_default(), sort_of(addon)) == Fits::Yes
    }
    pub(crate) unsafe fn put_on(self, addon: Object) {
        if self.has_magazine() {
            self.1.put_on(addon, sort_of(addon), true);
        }
    }
    pub(crate) unsafe fn takes_off(self, addon: &CStr, gives: bool) {
        if (!self.has_magazine() || self.1.take_off(addon)) && gives {
            Item::give(self.1.item(), addon);
        }
    }

    /// What the display shows of the ammunition is counted again.
    pub(crate) unsafe fn count_again(self) {
        self.1.gun().head.text_frame = 0;
    }
}


//! The cartridges of a weapon and of who has it.

use super::{now, Arm};
use crate::items::boxes;
use crate::items::owner::Owner;
use crate::items::magazine::{AmmoBox, Cartridge, Loader, Supplies, NONE};
use crate::items::states::kind;
use crate::gear::items::cartridge_weight;
use crate::mutants::settings::needed;
use crate::configs::SharedStr;
use crate::weather_config::Section;
use crate::weapon::{all_ammo, pick_ammo, Stock};
use crate::interface::hud_page::{words, Weapon, NO_AMMO};
use crate::object::Object;
use core::ffi::{c_char, CStr};
use core::ptr::null;
use std::ffi::CString;

/// `CCartridge::cfCanBeUnlimited`
const CAN_BE_UNLIMITED: u8 = 1 << 2;

/// What the owner of a weapon has for it
#[derive(Clone, Copy)]
pub struct Pouch(Arm);

/// The same, but it only says whether there is a box
struct BoxesInReach(Arm);

impl Arm {
    /// What it shoots: with the barrel in use, or with the other one
    pub(super) fn kinds<'a>(self, other: bool) -> &'a [SharedStr] {
        &self.gun().kinds[usize::from(other)]
    }

    pub(super) fn kinds_to_change<'a>(self, other: usize) -> &'a mut Vec<SharedStr> {
        &mut self.gun().kinds[other]
    }

    /// The launcher is used instead of the barrel, or the barrel again.
    pub(super) fn swap_kinds(self) {
        self.gun().kinds.swap(0, 1);
    }

    /// The name of its section, as the game keeps it. Null for none
    pub(super) fn kind_name(self, other: bool, kind: u8) -> *const c_char {
        self.kinds(other).get(usize::from(kind)).map_or(null(), |name| name.c_text())
    }

    pub(super) fn make_cartridge(self, other: bool, kind: u8, armor_piercing: f32) -> Cartridge {
        unsafe { boxes::cartridge(self.kind_name(other, kind), kind, armor_piercing) }
    }

    pub(in crate::items) fn pouch(self) -> Pouch {
        Pouch(self)
    }

    pub(super) fn with_loader<R>(self, work: impl FnOnce(&mut Loader<Pouch>) -> R) -> R {
        work(&mut unsafe { Loader::new(self.gun().parts.ammo, &mut Pouch(self)) })
    }

    /// `GetAmmoCount_forType`
    pub(super) fn count_of(self, name: *const c_char) -> u32 {
        unsafe { boxes::xr_rs_bag_cartridges(self.bag(), name) }
    }

    /// `unlimited_ammo`
    pub(super) fn is_unlimited(self) -> bool {
        self.bag().is_some() && self.has_endless_owner() && self.ammo().usual.flags & CAN_BE_UNLIMITED != 0
    }

    /// `GetSuitableAmmoTotal`
    pub(crate) fn all_ammo(self, with_coming: bool) -> i32 {
        if self.is_unlimited() {
            return 999;
        }
        let loaded = self.ammo().head.loaded;
        let Some(bag) = self.bag() else { return loaded };
        // Only if something has changed there
        let made = &mut self.gun().head.text_frame;
        if bag.changed_on_frame() <= *made {
            return loaded + self.gun().carried;
        }
        *made = now();
        let coming = if with_coming && !self.kinds(false).is_empty() { self.owner().map_or(0, |owner| unsafe { Owner::rounds_to_come(owner) }) } else { 0 };
        self.gun().carried = all_ammo(&mut self.pouch(), coming);
        loaded + self.gun().carried
    }

    /// `CheckAmmoBeforeReload`: how many there are of the kind that comes next, and which that is
    pub(super) fn next_ammo(self) -> (u8, i32) {
        let head = &self.ammo().head;
        let kind = if head.next != NONE { head.next } else { head.kind };
        if self.kinds(false).get(usize::from(kind)).is_none_or(|name| name.c_str().is_none()) {
            return (kind, 0);
        }
        let kind = pick_ammo(&mut BoxesInReach(self), kind.into(), head.locked != 0) as u8;
        (kind, self.count_of(self.kind_name(false, kind)) as i32)
    }

    /// `UnloadMagazine`
    pub(super) fn unload(self, keep: bool) {
        self.gun().belt_hidden = -1;
        self.show_belt(false);
        self.with_loader(|loader| loader.unload(keep, false));
        self.show_rocket();
    }

    /// `AmmoNow`: what it is loaded with, or would be
    pub(super) fn loaded_kind(self) -> *const c_char {
        let ammo = self.ammo();
        let kind = ammo.rounds.last().filter(|_| ammo.head.loaded != 0).map_or(ammo.head.kind, |round| round.kind);
        self.kind_name(false, kind)
    }
}

impl Stock for Pouch {
    fn types(&self) -> u32 {
        (self.0.kinds(false).len() as u8).into()
    }
    fn count(&mut self, kind: u32) -> u32 {
        self.0.count_of(self.0.kind_name(false, kind as u8))
    }
}

impl Stock for BoxesInReach {
    fn types(&self) -> u32 {
        Pouch(self.0).types()
    }
    fn count(&mut self, kind: u32) -> u32 {
        (!Pouch(self.0).find_box(kind).is_null()).into()
    }
}

// SAFETY of all of these: boxes are there, and names are those of sections.
impl Supplies for Pouch {
    fn find_box(&mut self, kind: u32) -> AmmoBox {
        self.box_named(self.0.kind_name(false, kind as u8)).map_or(core::ptr::null_mut(), |found| found.0)
    }
    fn has_kind(&mut self, kind: u8) -> bool {
        self.0.kinds(false).get(usize::from(kind)).is_some_and(|name| name.c_str().is_some())
    }
    fn load(&mut self, kind: u8) -> Cartridge {
        self.0.make_cartridge(false, kind, self.0.numbers().armor_piercing)
    }
    fn load_other(&mut self, kind: u8, plain: bool) -> Cartridge {
        self.0.make_cartridge(true, kind, if plain { 1.0 } else { self.0.numbers().armor_piercing })
    }
    fn weight(&mut self, section: *const c_char) -> f32 {
        if section.is_null() {
            return 0.0;
        }
        let config = self.0.config();
        let own = Section::new(&config, unsafe { CStr::from_ptr(section) });
        cartridge_weight(needed(&own, c"inv_weight"), needed(&own, c"box_size"))
    }
    fn unlimited(&mut self) -> bool {
        self.0.is_unlimited()
    }
    fn has_inventory(&mut self) -> bool {
        self.0.bag().is_some()
    }
    fn in_box(&mut self, b: AmmoBox) -> u16 {
        boxes::left(b)
    }
    fn section(&mut self, b: AmmoBox) -> *const c_char {
        boxes::section(b)
    }
    fn take(&mut self, b: AmmoBox, one: &mut Cartridge) -> bool {
        unsafe { boxes::take(b, one) }
    }
    fn throw_away(&mut self, b: AmmoBox) {
        unsafe { boxes::throw_away(b) }
    }
    fn box_named(&mut self, section: *const c_char) -> Option<(AmmoBox, u16, u16)> {
        unsafe { boxes::find_with_size(self.0.bag(), section) }
    }
    fn put_back(&mut self, b: AmmoBox, count: u16) {
        boxes::put_back(b, count);
    }
    fn new_box(&mut self, count: u32, section: *const c_char) {
        let usual = self.0.kinds(false).first();
        if let (Some(usual), Some(owner)) = (usual, self.0.owner()) {
            unsafe { boxes::give(owner, if section.is_null() { usual.c_text() } else { section }, count) };
        }
    }
    fn take_out_rockets(&mut self) {
        let launcher = self.0.is(kind::LAUNCHER) && self.0.has_launcher() && self.0.states().launcher;
        if launcher || self.0.is(kind::RG6) {
            self.0.unload_rockets();
        }
    }
    fn emptied(&mut self) {
        self.0.tell_empty();
    }
    fn unload(&mut self, keep: bool) {
        self.0.unload(keep);
    }
    fn reload(&mut self) {
        self.0.does().load();
    }

}

impl Arm {
    // ---- the text about it on the screen: `GetBriefInfo` ----

    /// `anew`: nothing was said yet.
    unsafe fn brief(self, to: &mut Weapon, anew: bool) {
        if anew {
            self.gun().head.text_frame = 0;
        }
        if !self.is(kind::MAGAZINED) || self.is(kind::BINOCULARS) {
            to.clear();
            to.icon = self.section().to_owned();
            to.kind = if self.is(kind::MAGAZINED) { self.ammo().head.kind.into() } else { NO_AMMO };
            return;
        }
        let (loaded, launcher) = (self.ammo().head.loaded, self.is(kind::LAUNCHER) && self.states().launcher);
        to.kind = self.ammo().head.kind.into();
        to.throws_grenades = launcher;
        to.ammo = words(loaded);
        if !launcher {
            self.fill_belt(loaded);
        }
        let queue = self.states().queue;
        if self.states().has_modes {
            to.fire_mode = if queue == ENDLESS { c"A".into() } else { words(queue) };
        } else if !self.is(kind::LAUNCHER) {
            to.fire_mode = CString::default();
        }
        if self.bag().is_some_and(|bag| bag.changed_on_frame() <= self.gun().head.text_frame) {
            return;
        }
        self.all_ammo(false); // It keeps when that was.
        let kinds = self.kinds(launcher); // those of the rifle
        to.tell_kinds(if self.is_unlimited() { 0 } else { kinds.len() }, self.loaded_kind(), |kind| self.count_of(kinds[kind].c_text()));
        to.grenades = CString::default();
        if self.is(kind::LAUNCHER) && self.has(super::super::addons::LAUNCHER) {
            let grenades = self.kinds(!launcher).first().map_or(0, |kind| self.count_of(kind.c_text()));
            to.grenades = match grenades {
                _ if self.is_unlimited() => c"--".into(),
                0 => c"X".into(),
                _ => words(grenades),
            };
        }
    }

    /// As much of the belt as there are cartridges is seen when it is drawn next.
    pub(super) fn fill_belt(self, loaded: i32) {
        if self.numbers().has_belt {
            let bones = self.gun().belt.len() as i32;
            self.gun().belt_hidden = crate::gunplay::belt(loaded, bones, true);
        }
    }
}

/// `WEAPON_ININITE_QUEUE`
const ENDLESS: i32 = -1;

/// Tells about this weapon, if it is one.
pub(crate) unsafe fn tell(object: Object, to: &mut Weapon, anew: bool) -> bool {
    let gun = object.whole::<super::Gun>();
    if let Some(gun) = gun {
        Arm(gun).brief(to, anew);
    }
    gun.is_some()
}

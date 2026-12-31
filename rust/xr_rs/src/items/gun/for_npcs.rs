//! What somebody who is not the player sees in a weapon, and does with it.

use super::Arm;
use crate::configs::SharedStr;
use crate::items::addons::SCOPE;
use crate::items::magazine;
use crate::items::states::{self, kind};
use crate::math::Vec3;
use crate::object::Object;
use crate::weapon::CameraRecoil;
use core::ffi::c_char;

/// `CWeapon::eIdle`, `eFire` and `eFire2`
const READY: [u32; 3] = [0, 5, 6];

/// How a weapon is now
#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub has_scope: bool,
    /// `ef_weapon_type`
    pub kind: u32,
    pub state: u32,
    /// `GetReloadState`
    pub step: u32,
    pub loaded: i32,
    pub size: i32,
    pub animation: u32,
}

impl Arm {
    pub(crate) fn look(self) -> Look {
        let (hands, ammo) = (self.state(), &self.ammo().head);
        Look {
            has_scope: self.has(SCOPE),
            kind: self.numbers().kind,
            state: hands.state,
            step: self.states().step.into(),
            loaded: ammo.loaded,
            size: ammo.size,
            animation: hands.animation_slot,
        }
    }

    /// Where the head of what it does and of its magazine are, for as long as it is there
    pub(crate) fn heads(self) -> (*mut states::Head, *const magazine::Head) {
        (self.states(), &raw const self.ammo().head)
    }

    pub(crate) fn is_magazined(self) -> bool {
        self.is(kind::MAGAZINED)
    }

    pub(crate) fn is_shotgun(self) -> bool {
        self.is(kind::SHOTGUN | kind::AUTO_SHOTGUN)
    }

    /// Who has it looks through a scope that is on it.
    pub(crate) fn is_sniping(self) -> bool {
        self.is_magazined() && self.zoom().on && self.has(SCOPE)
    }

    /// What is on it counts and is seen again: `InitAddons`, `UpdateAddonsVisibility`.
    pub(crate) fn looks_anew(self) {
        self.does().count_addons();
        self.show_addons();
    }

    /// `get_LastFP` and `get_LastFD`: where its shots begin, and where to
    pub(crate) fn line(self) -> (Vec3, Vec3) {
        let points = self.points();
        (points.muzzle, points.dir)
    }

    /// `ready_to_kill`: who has it needs only to pull the trigger.
    pub(crate) fn is_ready(self, is_in_hands: bool) -> bool {
        is_in_hands && !self.states().jammed && READY.contains(&self.state().state) && self.ammo().head.loaded != 0
    }

    /// `m_ammoTypes`: the names of what it shoots
    pub(crate) fn ammo_kinds<'a>(self) -> &'a [SharedStr] {
        self.kinds(false)
    }

    pub(crate) fn takes(self, thing: Object) -> bool {
        let section = thing.section();
        self.kinds(false).iter().any(|kind| kind.c_text() == section.c_text())
    }

    /// `can_kill`: has who carries it something to shoot with it, or needs it nothing?
    pub(crate) fn can_kill(self) -> bool {
        !self.is(kind::BINOCULARS) && (self.all_ammo(true) != 0 || self.kinds(false).is_empty())
    }

    /// Does it kill without a box from there? `with_loaded`: what is in it counts, too
    pub(crate) fn needs_no_box(self, with_loaded: bool) -> bool {
        self.is_unlimited() || with_loaded && self.ammo().head.loaded != 0 || self.kinds(false).is_empty()
    }

    /// `GetSuitableAmmoTotal`
    pub(crate) fn ammo_left(self) -> i32 {
        self.all_ammo(false)
    }

    /// `SetQueueSize`
    pub(crate) fn shoot_at_once(self, shots: i32) {
        self.states().queue = shots;
    }

    /// `strapped_mode`: it hangs on the back.
    pub(crate) fn is_strapped(self) -> bool {
        self.gun().head.is_strapped
    }
    pub(crate) fn strap(self, on: bool) {
        self.gun().head.is_strapped = on;
    }
    pub(crate) fn can_be_strapped(self) -> bool {
        self.numbers().can_hang
    }
    /// The two bones that it hangs on
    pub(crate) fn strap_bones(self) -> [*const c_char; 2] {
        self.numbers().strap_bones
    }

    /// `SetActivationSpeedOverride`: that fast when it is let go
    pub(crate) fn flies(self, speed: Vec3) {
        self.gun().throw_speed = Some(speed);
    }
    pub(crate) fn recoil<'a>(self) -> &'a CameraRecoil {
        // SAFETY: the two are the same, field by field.
        unsafe { &*(&raw const self.numbers().recoil).cast() }
    }
    pub(super) fn aimed_recoil<'a>(self) -> &'a CameraRecoil {
        // SAFETY: as above
        unsafe { &*(&raw const self.numbers().aimed_recoil).cast() }
    }
    pub(crate) fn magazine_size(self) -> i32 {
        self.ammo().head.size
    }

    /// `MotionTimeLeft`, in seconds
    pub(crate) fn motion_time_left(self) -> f32 {
        let clock = &self.state().clock;
        if clock.speed > 0.0 { crate::math::scalar::max(clock.end - clock.now, 0.0) / clock.speed } else { 0.0 }
    }

    /// `modify_holder_params`: how much farther and wider one sees with it
    pub(crate) fn sight(self) -> (f32, f32) {
        if self.has(SCOPE) {
            (self.numbers().sight_range, self.numbers().sight_fov)
        } else {
            // SAFETY: the thing is as old as the weapon.
            let thing = unsafe { &(*self.item()).thing };
            (thing.sight_range, thing.sight_fov)
        }
    }
}

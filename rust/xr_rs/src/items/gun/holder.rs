//! What a weapon does to the player who holds it: the camera, the sprint, and what they see at night.

use super::{copy, now, Arm};
use crate::camera_lists::CameraWork;
use crate::player::Player;
use crate::view_effects::ffi as views;
use crate::whole::config;

const SHOT: i32 = 4;
const AIMING: i32 = 5;
const NIGHT_VISION: i32 = 55;
const FIRE: u32 = 30;

impl Arm {
    pub(super) fn holder(self) -> Option<Player> {
        self.owner().and_then(Player::of)
    }
    pub(super) fn is_lowered(self) -> bool {
        self.holder().is_some_and(|player| player.update().is_lowered())
    }
    pub(super) fn set_lowered(self, on: bool) {
        if let Some(player) = Player::current() {
            // SAFETY: the main thread, and nothing of the weapon is borrowed.
            unsafe { player.lowers(on) };
        }
    }
    pub(super) fn stops_sprint(self) {
        if let Some(player) = Player::current() {
            player.stops_sprint();
        }
    }
    pub(super) fn fire_key_is_held(self) -> bool {
        self.holder().is_some() && crate::key_bindings::bound(FIRE, 0).is_some_and(|key| key.number() != 0 && crate::typing::is_down(key.number()))
    }
    /// The camera is at rest after shots.
    pub(super) fn kicks_no_more(self) {
        if let Some(player) = self.holder() {
            player.effects().remove_camera(SHOT);
        }
    }
    /// The aim sways, or no longer.
    pub(super) fn sways(self, on: bool) {
        let Some(player) = self.holder() else { return };
        let effects = player.effects();
        if !on {
            return effects.remove_camera(AIMING);
        }
        if effects.camera(AIMING).is_none() {
            let section = self.object().section();
            // SAFETY: the main thread, and texts that stay
            let sway = unsafe {
                let seed = (*crate::engine_device::data()).time_continual as i32;
                views::xr_rs_view_sway(&config(), section.c_str().unwrap_or_default().as_ptr(), seed)
            };
            effects.add_camera(CameraWork::new(AIMING, 100_000.0, *sway.expect("the config says how the aim sways")));
        }
        if let Some(work) = effects.camera(AIMING) {
            views::xr_rs_view_sway_seed(work.does(), player.update().zoom_seed());
        }
    }

    // ---- night vision: that of the player, and that of the scope ----

    /// The night vision that its scope has switched off goes on again.
    pub(super) fn night_vision_goes_on(self) {
        if let Some(player) = self.holder().or_else(Player::current) {
            // SAFETY: as above
            unsafe { player.sees_at_night_again() };
        }
    }
    pub(super) fn scope_sees_at_night(self) {
        self.gun().night = true;
    }
    pub(super) fn scope_sees_no_longer(self) {
        if core::mem::take(&mut self.gun().night) {
            if let Some(picture) = night_picture() {
                picture.stop(100_000.0);
            }
        }
    }
    /// It begins if it does not work yet. Whether that of the player went out for it
    pub(super) fn scope_night_begins(self) -> bool {
        if night_picture().is_some() {
            return false;
        }
        let player = self.holder().expect("the player holds what has night vision");
        let sees = player.update().night_vision;
        if sees {
            // SAFETY: as above
            unsafe { player.night_vision(false, false, false) };
        }
        player.effects().add_named(NIGHT_VISION, &copy(&self.gun().names.zoom_effect), &Default::default());
        sees
    }
    /// `need_renderable`
    pub(super) fn is_drawn(self) -> bool {
        !unsafe { (*crate::engine_device::device::device()).second.is_drawn_in(now()) } && !self.looks_through_picture()
    }
}

/// What they see at night, if it is the player who is controlled
fn night_picture<'a>() -> Option<&'a mut crate::camera_lists::PictureWork> {
    // SAFETY: the main thread, and the effect stays while it is used here.
    unsafe { crate::player::controlled()?.night_picture() }
}

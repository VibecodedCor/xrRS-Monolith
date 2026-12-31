//! What a weapon asks of the game and of the one who has it.

use super::Arm;
use crate::camera_lists::{self, CameraWork};
use crate::creatures;
use crate::engine_device::data;
use crate::game_around::focus_at;
use crate::items::addons::SCOPE;
use crate::items::boxes;
use crate::items::hand_calls::Hand;
use crate::items::motions;
use crate::items::numbers::ATTACHABLE;
use crate::items::both_hands::RIGHT;
use crate::items::on_screen::Hands;
use crate::items::states::Key;
use crate::level_input;
use crate::math::Vec3;
use crate::key_bindings;
use crate::object::{Kind, Object};
use crate::game_settings::{flags::AF_UNLIMITEDAMMO, psActorFlags};
use crate::player::Player;
use crate::stalkers::parts::Parts;
use crate::scripts::listeners::Event;
use crate::view_effects::ffi::xr_rs_view_focus;
use crate::work_lists::{xr_rs_later, xr_rs_not_later};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// `EGameActions`, as far as a weapon hears them
pub const ZOOM: u32 = 31;
const FIRE: u32 = 30;

/// `kSAFEMODE`
pub(crate) const LOWER_WEAPON: u32 = 92;

pub fn key(command: u32) -> Key {
    match command {
        29 => Key::NextAmmo,
        FIRE => Key::Fire,
        ZOOM => Key::Zoom,
        32 => Key::Closer,
        33 => Key::Wider,
        34 => Key::Reload,
        35 => Key::ZoomType,
        36 => Key::ModeBefore,
        37 => Key::ModeAfter,
        87 => Key::Launcher,
        LOWER_WEAPON => Key::Lower,
        _ => Key::Other,
    }
}

/// The game has loaded, and is not behind its loading screen: `g_bootComplete`
pub fn is_loaded() -> bool {
    crate::loading_screen::is_complete()
}

/// `ECamEffectorType`
pub(in crate::items) mod effect {
    pub const SHOT: i32 = 4;
    pub const FOCUS: i32 = 17;
}
/// Of an effect that goes on until it is taken away
const FOR_LONG: f32 = 100_000.0;

unsafe extern "C-unwind" fn moves_sounds(gun: *mut c_void) {
    let gun = Arm(gun.cast());
    gun.sounds_are_at(gun.points().muzzle);
}

/// `g_fireParams`: from where and which way this one shoots or throws
pub(crate) fn aim_of(owner: Object) -> (Vec3, Vec3) {
    unsafe {
        if let Some(player) = Player::of(owner) {
            player.aims()
        } else if let Some(him) = Parts::of(owner) {
            him.aims()
        } else {
            (Vec3::ZERO, Vec3::ZERO)
        }
    }
}
/// `GetWeaponAccuracy`: how far their shots spread as they move
pub(crate) fn spread_of(owner: Object) -> f32 {
    unsafe {
        if let Some(player) = Player::of(owner) {
            player.spread()
        } else {
            Parts::of(owner).map_or(0.0, |him| him.accuracy())
        }
    }
}

/// The weapon that the player holds
pub(super) fn in_hands() -> Option<Arm> {
    // SAFETY: only the main thread asks.
    let held = unsafe { boxes::bag_of(creatures::player()?) }?.in_hands();
    if held.is_there() { held.object().whole().map(Arm) } else { None }
}

impl Arm {
    /// `SetActivationSpeedOverride`: it is thrown away with this speed.
    pub(crate) fn flies_with(self, speed: Vec3) {
        self.gun().throw_speed = Some(speed);
    }
    /// The player pulls the trigger, as if they pressed the key for it.
    pub(super) fn presses_fire(self) {
        if self.player().is_some() {
            level_input::xr_rs_level_input(level_input::Input::Press, key_bindings::bound(FIRE, -1).map_or(0, |key| key.number()), 0);
        }
    }
    /// `unlimited_ammo` of the one who has it
    pub(super) fn has_endless_owner(self) -> bool {
        self.owner().is_some_and(|owner| match Parts::of(owner) {
            Some(him) => him.has_endless_ammo() && unsafe { him.does_live() },
            None => owner.is(Kind::Actor) && psActorFlags.get() & AF_UNLIMITEDAMMO != 0,
        })
    }

    // ---- sounds ----

    /// On another thread, while the picture is drawn
    pub(super) fn moves_sounds_later(self) {
        xr_rs_later(self.0.cast(), moves_sounds);
    }

    // ---- the camera of the player ----

    /// What is near the hands is not sharp while it is reloaded, for as long as the fourth number says.
    pub(super) fn focus_for(self, [near, sharp, far, time]: [f32; 4]) {
        focus_at(Some(Vec3::new(near, sharp, far)));
        if let Some(cameras) = camera_lists::of_player() {
            // SAFETY: the engine runs.
            let until = unsafe { (*data()).time.global } + time;
            cameras.add_camera(CameraWork::new(effect::FOCUS, FOR_LONG, *xr_rs_view_focus(until)));
        }
    }

    // ---- what scripts hear ----

    /// The one who has it, about this weapon
    pub(super) fn tell_owner(self, event: Event) {
        if let Some(owner) = self.owner() {
            unsafe { owner.tell(event, (owner.for_scripts(), self.object().for_scripts())) };
        }
    }
    /// The player, with a number of cartridges
    pub(super) fn tell_player(self, event: Event, count: i32) {
        if let Some(player) = creatures::player() {
            unsafe { player.tell(event, (self.object().for_scripts(), f64::from(count))) };
        }
    }

    // ---- the scope in the hands ----

    pub(super) fn make_scope(self) {
        let section = self.addons().scope().map(CStr::to_owned).unwrap_or_default();
        self.gun().scope = Hand::hanging(&section).item();
    }
    pub(super) fn hold_scope(self) {
        if self.gun().scope.is_null() {
            self.make_scope();
        }
        let Some(hands) = Hands::now().filter(|hands| unsafe { hands.seen().items[RIGHT].as_ref() }.is_some_and(|held| held.owner == self.hand().item())) else { return };
        let scope = Hand::new(self.gun().scope);
        hands.take(scope.on_screen());
        motions::play(scope, motions::Act::Idle);
    }
    pub(super) fn lower_scope(self) {
        let scope = self.gun().scope;
        if let Some(hands) = Hands::now().filter(|_| !scope.is_null()) {
            hands.let_go_of(scope);
        }
    }
    pub(super) fn drop_scope(self) {
        self.lower_scope();
        let scope = core::mem::replace(&mut self.gun().scope, null_mut());
        if !scope.is_null() {
            unsafe { Hand::new(scope).goes() };
        }
    }
    /// `on_a_hud_attach`: the player holds it now.
    pub(super) fn is_held(self) {
        if self.numbers().scope_status == ATTACHABLE && self.addons().now.on & SCOPE != 0 && self.numbers().modular {
            self.hold_scope();
        }
        self.show_rocket();
    }

    /// `on_weapon_shot_start`, `on_weapon_shot_stop`: how the camera of the one who has it moves
    pub(super) fn owner_shoots(self, begins: bool) {
        let Some(owner) = self.owner() else { return };
        if let Some(player) = Player::of(owner) {
            if begins { player.shot_begins(self.object(), self.recoil(), self.aimed_recoil()) } else { player.shot_ends() }
        } else if let Some(him) = Parts::of(owner) {
            unsafe { if begins { him.whole().fires(Some(self.object())) } else { him.tell_shots_end() } }
        }
    }

    /// The weapon goes, and all of it is still there.
    pub(super) fn goes(self) {
        self.drop_scope();
        self.scope_sees_no_longer();
        xr_rs_not_later(self.0.cast(), moves_sounds);
    }
}

//! What things that shoot and fly ask of whoever has them: where that one aims, how exactly, and how hard they throw. Only the player and
//! stalkers know that.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::gun::Arm;
use super::on_screen::Hands;
use super::owner::Owner;
use super::thrown::Thrown;
use crate::game_settings::{flags::AF_UNLIMITEDAMMO, psActorFlags};
use crate::math::Vec3;
use crate::object::Object;
use crate::player::Player;
use crate::stalkers::parts::Parts;

/// `g_fireParams`: from where and which way they shoot and throw. Zero for all others.
///
/// # Safety
/// The main thread calls all of these, and whoever is asked is there.
pub(crate) unsafe fn aim(who: Object) -> (Vec3, Vec3) {
    if Player::of(who).is_some() {
        return Hands::now().and_then(|hands| hands.aim()).unwrap_or_else(|| {
            let ahead = &*crate::interface::overlay::xr_rs_overlay_ahead();
            (ahead.start, ahead.dir)
        });
    }
    let (mut from, mut way) = (Vec3::ZERO, Vec3::ZERO);
    if let Some(him) = Parts::of(who) {
        him.line_of_fire(&mut from, &mut way);
    }
    (from, way)
}

/// `GetWeaponAccuracy`: how far shots spread as they move, in radians
pub(crate) unsafe fn spread(who: Object) -> f32 {
    match Player::of(who) {
        Some(player) => player.spread(),
        None => Parts::of(who).map_or(0.0, |him| him.accuracy()),
    }
}

/// `unlimited_ammo`
pub(crate) unsafe fn has_endless_ammo(who: Object) -> bool {
    match Player::of(who) {
        Some(_) => psActorFlags.get() & AF_UNLIMITEDAMMO != 0,
        None => Parts::of(who).is_some_and(|him| him.shoots_endlessly()),
    }
}

/// `CanPlayShHdRldSounds`: whether drawing, hiding and reloading is heard. None: nobody who has things
pub(crate) unsafe fn is_heard(who: Object) -> Option<bool> {
    Owner::of(who).map(|owner| (*owner).is_heard)
}

/// `on_weapon_shot_start`, `on_weapon_shot_stop`
pub(crate) unsafe fn shoots(who: Object, gun: Arm, begins: bool) {
    if let Some(player) = Player::of(who) {
        if begins {
            let numbers = gun.numbers();
            player.shot_begins(gun.object(), numbers.recoil.for_camera(), numbers.aimed_recoil.for_camera());
        } else {
            player.shot_ends();
        }
    } else if let Some(him) = Parts::of(who) {
        if begins {
            him.fires(gun.object());
        } else {
            him.tell_shots_end();
        }
    }
}

/// `throw_force`: how hard they throw this
pub(crate) unsafe fn throw_force(who: Object, missile: Object, seen: &Thrown) -> f32 {
    let usual = if seen.usual_force { seen.force_const } else { seen.force };
    if let Some(player) = Player::of(who) {
        player.throw_force(missile, usual)
    } else if let Some(him) = Parts::of(who) {
        him.throw_force()
    } else {
        usual
    }
}

/// Whether they have this in their hands
pub(crate) unsafe fn holds(who: Object, thing: Object) -> bool {
    Owner::of(who).is_some_and(|owner| {
        let item = Owner::bag(owner).in_hands();
        item.is_there() && item.object() == thing
    })
}

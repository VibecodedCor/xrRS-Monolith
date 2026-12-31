//! What C++ asks of a weapon: `src/xrGame/Weapon.h`, keep it in step.

use super::{kind, Arm, Gun, LauncherKept, Numbers, SCOPE};
use crate::items::owner::Owner;
use crate::object::Object;

impl Arm {
    /// Its class says what it is, just after it is made: bits of [`kind`], and what those hear who hear it.
    unsafe fn is_made_as(self, is: u32, sound: u32) {
        let states = self.states();
        (states.kind, states.has_sounds) = (is, is & kind::MAGAZINED != 0);
        if states.has_sounds {
            states.queue = -1;
        }
        let gun = self.gun();
        gun.parts.sound = sound;
        gun.launcher = (is & (kind::LAUNCHER | kind::RG6 | kind::RPG7 | kind::SSRS) != 0).then(LauncherKept::default);
        gun.knife = (is & kind::KNIFE != 0).then(Box::default);
    }

    /// A shotgun, or one whose sights are looked through: what the dead fall from
    pub(crate) fn kills_as(self) -> (bool, bool) {
        let is_shotgun = self.is(kind::SHOTGUN | kind::AUTO_SHOTGUN);
        (is_shotgun, self.is(kind::MAGAZINED) && self.numbers().zoom.on && self.has(SCOPE))
    }

    /// `ef_weapon_type`, `ef_main_weapon_type`, and how worn it is
    pub(crate) fn rating(self) -> (u32, u32, f32) {
        let Numbers { kind, main_kind, .. } = self.numbers();
        (*kind, *main_kind, 1.0 - self.condition())
    }

    /// `m_bCanBeLowered`: it is lowered or raised as if by the key.
    pub(crate) fn is_told_to_lower(self) -> bool {
        const LOWERS: u32 = 92;
        let may = self.numbers().can_be_lowered;
        if may {
            self.key(LOWERS, 1);
        }
        may
    }
}

crate::rules::ffi::exports! {
    fn xr_rs_gun_is(gun: *mut Gun, kind: u32, sound: u32) {
        Arm(gun).is_made_as(kind, sound);
    }

    /// `GetGlowing`: how hot the silencer is. Of a weapon, or of what somebody holds
    fn xr_rs_guns_glow(object: Object) -> f32 {
        let gun = Arm::of(object).or_else(|| unsafe { Arm::in_hands_of(object) });
        gun.map_or(0.0, |gun| gun.gun().head.heat)
    }

    /// `On_B_NotCurrentEntity`: what is on the weapons of somebody is counted and shown again.
    fn xr_rs_guns_look_again(who: Object) {
        let Some(owner) = Owner::of(who) else { return };
        for at in 0.. {
            let Some(thing) = Owner::bag(owner).all.get(at) else { break };
            if let Some(gun) = Arm::of(thing.object()) {
                gun.does().count_addons();
                gun.show_addons();
            }
        }
    }
}

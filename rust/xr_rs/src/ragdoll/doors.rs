//! What somebody's body and movement ask of others
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use core::ffi::c_void;
use super::body::Killer;
use crate::items::gun::Arm;
use crate::object::{Kind, Object};
use crate::things;
use crate::whole;

/// Who killed somebody, if it was the player, and what with
pub(super) unsafe fn killer(who: *mut c_void, weapon: u16) -> Killer {
    let Some(who) = Object::new(who).filter(|&who| things::controlled() == Some(who)) else { return Killer::default() };
    let killer = Killer { place: who.position(), is_player: true, ..Killer::default() };
    let Some(weapon) = whole::game().find_any(weapon) else { return killer };
    let (has_shotgun, has_sniper) = Arm::of(weapon).map_or((false, false), Arm::kills_as);
    Killer {
        has_shotgun,
        has_sniper,
        has_grenade: weapon.is(Kind::Explosive),
        ..killer
    }
}

//! What an object answers when A-Life asks if it may do something, in place of a virtual function for each question. A class of a script may answer
//! in its own way. It is asked first, and may ask here too, as the class that it is made from (`xr_rs_entity_script.cpp`).
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::fields::*;
use super::kinds::Kind::{self, *};
use crate::math::EPS_L;
use crate::num::atoi;
use crate::weather_config::{Config, Section};
use core::ffi::CStr;

// `CSE_ALifeObject::m_flags`
const SWITCH_ONLINE: u32 = 1 << 1;
const SWITCH_OFFLINE: u32 = 1 << 2;
const INTERACTIVE: u32 = 1 << 3;
const VISIBLE_FOR_AI: u32 = 1 << 4;
const USEFUL_FOR_AI: u32 = 1 << 5;
const USED_AI_LOCATIONS: u32 = 1 << 7;
const CAN_SAVE: u32 = 1 << 9;

/// `INVALID_STORY_ID`
const NO_STORY: u32 = u32::MAX;

/// `CSE_PHSkeleton::flNotSave`
const SKELETON_NOT_SAVED: u8 = 1 << 3;

// `CSE_ALifeObjectHangingLamp::flags`: for which renderers a lamp is
const LAMP_R1: u16 = 1 << 2;
const LAMP_R2: u16 = 1 << 3;
// `IRender_interface::GenerationLevel`

/// The names are those of the functions that scripts know. C++ has the same in `xr_rs_entity_packets.h`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
#[allow(dead_code)] // C++ makes them.
pub enum Question {
    UsedAiLocations,
    CanSave,
    CanSwitchOnline,
    CanSwitchOffline,
    Interactive,
    KeepSavedDataAnyway,
}

impl Kind {
    fn is_one_of(self, classes: &[Self]) -> bool {
        classes.iter().any(|&class| self.is(class))
    }
}

/// The answer of `class`, which the object is, or which is a base of what it is. `fits`: it is for this renderer.
pub(super) fn answer(class: Kind, e: Entity, question: Question, fits: bool) -> bool {
    let has = |flags: u32| e.of::<ALifeObjectFields>().flags & flags == flags;
    match question {
        Question::UsedAiLocations => {
            if class.is_one_of(&[ALifeCreatureCrow, ALifeCreaturePhantom]) {
                false
            } else if class.is_one_of(&[ALifeCreatureAbstract, ALifeSmartZone, SmartCover]) {
                true
            } else {
                let has_no_place = [ALifeSpaceRestrictor, ALifeObjectHangingLamp, ALifeObjectBreakable, ALifeObjectClimable, ALifeItemBolt];
                !is_thing_with_bones(class) && !class.is_one_of(&has_no_place) && has(USED_AI_LOCATIONS)
            }
        }
        Question::CanSave if is_thing_with_bones(class) => e.of::<PHSkeletonFields>().flags & SKELETON_NOT_SAVED == 0,
        Question::CanSave => class.is_one_of(&[ALifeCreatureActor, SmartCover]) || !class.is(ALifeItemBolt) && has(CAN_SAVE),
        Question::CanSwitchOnline => class.is(SmartCover) || fits && has(SWITCH_ONLINE),
        Question::CanSwitchOffline => {
            !class.is_one_of(&[ALifeSpaceRestrictor, ALifeObjectBreakable, ALifeObjectClimable, SmartCover])
                && (!fits || has(SWITCH_OFFLINE))
                && (!class.is(ALifeItemAmmo) || e.of::<ALifeItemAmmoFields>().elapsed != 0)
                && (!class.is(ALifeCreatureAbstract) || e.of::<ALifeCreatureAbstractFields>().health > 0.0)
        }
        Question::Interactive => !class.is_one_of(&[ALifeTrader, SmartCover]) && has(INTERACTIVE | VISIBLE_FOR_AI | USEFUL_FOR_AI),
        Question::KeepSavedDataAnyway => class.is(ALifeAnomalousZone),
    }
}

/// `bfActive`: does it go on living where nobody sees it? `interactive` is its answer to that question.
pub(super) fn is_active(e: Entity, interactive: bool) -> bool {
    interactive
        && if e.is(ALifeGroupAbstract) { e.of::<ALifeGroupAbstractFields>().count > 0 } else { e.of::<ALifeCreatureAbstractFields>().health > EPS_L }
}

/// The dead who are offline and not part of a story go after some time. Only the dead are asked.
pub(super) fn is_outdated(e: Entity, now: u64) -> bool {
    let (object, body) = (e.of::<ALifeObjectFields>(), e.of::<ALifeCreatureAbstractFields>());
    if object.online || object.story_id != NO_STORY {
        return false;
    }
    let stays = e.of::<ALifeMonsterAbstractFields>().stay_after_death_time_interval;
    body.game_death_time != 0 && body.game_death_time.wrapping_add(stays) <= now
}

/// Is saved if its bones are, and is at no place that people walk to
fn is_thing_with_bones(class: Kind) -> bool {
    class.is_one_of(&[ALifePHSkeletonObject, ALifeObjectPhysic, ALifeObjectProjector, ALifeHelicopter, ALifeCar, ALifeStationaryMgun])
}

/// What the ratings of A-Life (`ef_*`) want to know of an object: a number that its section has. C++ has the same in `xr_rs_entity_packets.h`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
#[allow(dead_code)] // C++ makes them.
pub enum Rated {
    Creature,
    Equipment,
    MainWeapon,
    Weapon,
    Detector,
    Anomaly,
    /// The weapon that somebody is himself
    OwnWeapon,
    /// Does he have a weapon and a detector in him? People do not.
    IsOwnWeapon,
}

/// What the object has none of
pub(crate) fn rated(e: Entity, what: Rated, config: &Config) -> Result<u32, &'static CStr> {
    let creature = || e.is(ALifeCreatureAbstract).then(|| e.of::<ALifeCreatureAbstractFields>());
    let weapon = || e.is(ALifeItemWeapon).then(|| e.of::<ALifeItemWeaponFields>());
    match what {
        Rated::Creature => creature().map(|own| own.ef_creature_type).ok_or(c"Invalid alife creature type request, the object has none!"),
        Rated::Equipment if e.is(ALifeItemCustomOutfit) => Ok(e.of::<ALifeItemCustomOutfitFields>().ef_equipment_type),
        Rated::Equipment => Err(c"Invalid alife equipment type request, the object has none!"),
        Rated::MainWeapon => weapon().map(|own| own.ef_main_weapon_type).ok_or(c"Invalid alife main weapon type request, the object has none!"),
        Rated::Weapon => Ok(if let Some(weapon) = weapon() {
            weapon.ef_weapon_type
        } else if e.is(ALifeItemGrenade) {
            e.of::<ALifeItemGrenadeFields>().ef_weapon_type
        } else if e.is(ALifeItemBolt) {
            e.of::<ALifeItemBoltFields>().ef_weapon_type
        } else if let Some(creature) = creature() {
            creature.ef_weapon_type
        } else if e.is(ALifeAnomalousZone) {
            // SAFETY: an object has the name of its section.
            let name = unsafe { CStr::from_ptr(e.of::<AbstractFields>().name.c_text()) };
            atoi(Section::new(config, name).text(c"ef_weapon_type")) as u32
        } else {
            0
        }),
        Rated::Detector if e.is(ALifeItemDetector) => Ok(e.of::<ALifeItemDetectorFields>().ef_detector_type),
        Rated::Detector => creature().map(|own| own.ef_detector_type).ok_or(c"Invalid alife detector type request, the object has none!"),
        Rated::Anomaly => Err(c"Invalid alife anomaly type request, the object has none!"),
        Rated::OwnWeapon => creature().map(|own| own.ef_weapon_type).ok_or(c"Invalid alife weapon type request, the object has none!"),
        Rated::IsOwnWeapon => Ok((!e.is(ALifeHumanAbstract)).into()),
    }
}

/// If a lamp is for a renderer. C++ has the same in `xr_rs_entity_packets.h`.
#[derive(PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum LampFits {
    No,
    Yes,
    /// It does not say for which it is.
    NotSaid,
}

pub(super) fn lamp_fits(flags: u16) -> LampFits {
    match (flags & LAMP_R1 != 0, flags & LAMP_R2 != 0) {
        (_, true) => LampFits::Yes,
        (false, false) => LampFits::NotSaid,
        (true, false) => LampFits::No,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamps_of_a_renderer() {
        assert_eq!(lamp_fits(LAMP_R1 | LAMP_R2), LampFits::Yes);
        assert_eq!(lamp_fits(LAMP_R1), LampFits::No);
        assert_eq!(lamp_fits(0), LampFits::NotSaid);
    }
}

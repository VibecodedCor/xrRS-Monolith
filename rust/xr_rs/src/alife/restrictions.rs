//! Where a creature has to stay and where it may not go while the game runs, from `alife_update_manager.cpp`: numbers of zones
//! (`CSE_ALifeSpaceRestrictor`) that scripts and the game gave it.

use super::life::Life;
use crate::entities::fields::{ALifeCreatureAbstractFields, AbstractFields, Entity, List};
use crate::entities::kinds::Kind;
use core::ffi::{c_char, CStr};
use std::ffi::CString;

/// Which of the two lists of a creature: `RestrictionSpace::ERestrictorTypes`, of which the others are for the level itself
#[derive(Clone, Copy, PartialEq)]
pub enum Zones {
    Stay = 4,
    KeepOut = 5,
}

impl Zones {
    pub(super) fn from(kind: i32) -> Option<Zones> {
        [Zones::Stay, Zones::KeepOut].into_iter().find(|zones| *zones as i32 == kind)
    }
}

/// Writes a line to the log.
pub type Log = unsafe extern "C" fn(*const c_char);

pub fn tell(log: Log, line: impl Into<Vec<u8>>) {
    if let Ok(line) = CString::new(line) {
        // SAFETY: a text that ends with a zero
        unsafe { log(line.as_ptr()) }
    }
}

fn zones_of<'a>(creature: &Entity<'a>, zones: Zones) -> &'a mut List<u16> {
    let creature = creature.of::<ALifeCreatureAbstractFields>();
    match zones {
        Zones::Stay => &mut creature.in_restrictions,
        Zones::KeepOut => &mut creature.out_restrictions,
    }
}

fn name<'a>(object: &Entity<'a>) -> &'a [u8] {
    let name = object.of::<AbstractFields>().name_replace;
    if name.is_null() {
        b"(null)"
    } else {
        // SAFETY: the name of a living object
        unsafe { CStr::from_ptr(name) }.to_bytes()
    }
}

/// Adds a zone to those of a creature or removes it. The last one takes the place of one that goes.
///
/// # Safety
/// The objects in the lists exist.
pub unsafe fn change(life: &Life, log: Log, adds: bool, id: u16, zone: u16, zones: Option<Zones>) {
    let (creature, restrictor) = (life.entity(id), life.entity(zone));
    let because = match (creature, restrictor) {
        (None, _) => "no creature with the specified id",
        (_, None) => "no space restrictor with the specified id",
        (Some(creature), _) if !creature.is(Kind::ALifeCreatureAbstract) => "an object with the specified id, but it is not a creature",
        (_, Some(zone)) if !zone.is(Kind::ALifeSpaceRestrictor) => "an object with the specified id, but it is not a space restrictor",
        (Some(creature), Some(restrictor)) => {
            let Some(zones) = zones else { return tell(log, "! Invalid restriction type!") };
            let list = zones_of(&creature, zones);
            let count = list.all().len();
            if adds {
                list.resize(count + 1)[count] = zone;
            } else if let Some(at) = list.all().iter().position(|there| *there == zone) {
                list.resize(count).swap(at, count - 1);
                list.resize(count - 1);
            } else {
                let start = format!("~ cannot remove restriction with id [{zone}][");
                let middle = format!("] to the entity with id [{id}][");
                tell(log, [start.as_bytes(), name(&restrictor), middle.as_bytes(), name(&creature), b"], because it is not added"].concat());
            }
            return;
        }
    };
    let what = if adds { "add" } else { "remove" };
    tell(log, format!("! cannot {what} restriction with id {zone} to the entity with id {id}, because there is {because}"));
}

/// The creature gets rid of all zones of a kind.
///
/// # Safety
/// The objects in the lists exist.
pub unsafe fn remove_all(life: &Life, log: Log, id: u16, kind: i32) {
    match (life.entity(id), Zones::from(kind)) {
        (None, _) => {
            tell(log, format!("! cannot remove restrictions to the entity with id {id}, because there is no creature with the specified id"));
        }
        (Some(object), _) if !object.is(Kind::ALifeCreatureAbstract) => tell(
            log,
            format!(
                "! cannot remove restriction to the entity with id {id}, because there is an object with the specified id, but it is not a creature"
            ),
        ),
        (_, None) => tell(log, "! Invalid restriction type!"),
        (Some(creature), Some(zones)) => {
            zones_of(&creature, zones).resize(0);
        }
    }
}

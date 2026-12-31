//! The dangers an NPC knows about: `CDangerManager`.

use super::{Fields, Object};
use crate::math::Vec3;

// CDangerObject::EDangerType
const RICOCHET: u32 = 0;
const ATTACK_SOUND: u32 = 1;
const ENTITY_ATTACKED: u32 = 2;
const ENTITY_DEATH: u32 = 3;
pub const FRESH_CORPSE: u32 = 4;
pub const ATTACKED: u32 = 5;
pub const GRENADE: u32 = 6;
pub const ENEMY_SOUND: u32 = 7;
const TYPES: usize = 8;

/// How bad each type is. The one with the lowest number is chosen.
const SCORES: [f32; TYPES] = [3000.0, 2500.0, 2000.0, 3000.0, 2250.0, 2000.0, 1000.0, 1000.0];

/// `CDangerObject`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Danger {
    /// Of C++: the functions of the class.
    pub virtual_table: usize,
    pub object: Object,
    /// Such as a grenade
    pub dependent_object: Object,
    pub position: Vec3,
    pub time: u32,
    pub kind: u32,
    pub perceived: u32,
}

/// `CDangerManager::useful`
pub fn is_useful(danger: &Danger, ignored: &[u16], time_line: u32, fields: &Fields) -> bool {
    let is_ignored = danger.object != 0 && danger.dependent_object == 0 && ignored.contains(&fields.id(danger.object));
    !is_ignored && danger.time >= time_line
}

/// Drops dangers that are over, and ignores the corpses among them from now on.
pub fn tidy(dangers: &mut Vec<Danger>, ignored: &mut Vec<u16>, time_line: u32, fields: &Fields) {
    dangers.retain(|danger| {
        let is_kept = is_useful(danger, ignored, time_line, fields);
        if !is_kept && danger.object != 0 && danger.kind == FRESH_CORPSE {
            ignore(ignored, fields.id(danger.object));
        }
        is_kept
    });
}

/// An object is no danger any more.
pub fn ignore(ignored: &mut Vec<u16>, id: u16) {
    if !ignored.contains(&id) {
        ignored.push(id);
    }
}

/// `do_evaluate`: lower is worse. The factors are set by scripts, one for each type.
pub fn score(danger: &Danger, factors: &[f32; TYPES], now: u32) -> f32 {
    let kind = danger.kind as usize;
    let base = if kind < TYPES { SCORES[kind] * factors[kind] } else { 0.0 };
    base * 10.0 + now.wrapping_sub(danger.time) as f32
}

/// The worst danger, the first of equals.
pub fn worst(dangers: &[Danger], factors: &[f32; TYPES], now: u32) -> Option<usize> {
    let mut best = f32::MAX;
    let mut found = None;
    for (i, danger) in dangers.iter().enumerate() {
        let value = score(danger, factors, now);
        if best > value {
            best = value;
            found = Some(i);
        }
    }
    found
}

/// The same danger as this one, if the NPC knows it already.
pub fn find(dangers: &[Danger], danger: &Danger, fields: &Fields) -> Option<usize> {
    dangers.iter().position(|d| {
        (d.object == 0) == (danger.object == 0)
            && fields.id(d.object) == fields.id(danger.object)
            && (d.kind, d.perceived) == (danger.kind, danger.perceived)
    })
}

/// An object is destroyed: nothing may point to it.
pub fn remove_object(dangers: &mut Vec<Danger>, object: Object) {
    dangers.retain_mut(|danger| {
        if danger.dependent_object == object {
            danger.dependent_object = 0;
        }
        danger.object != object
    });
}

/// The type of danger that a sound tells of, whoever made it.
pub fn of_sound(sound_type: u32) -> Option<u32> {
    // ESoundTypes, with the type of danger
    const KINDS: [(u32, u32); 4] = [
        (0x0008_0000, RICOCHET),
        (0x8020_0000, ATTACK_SOUND),
        (0x0001_0000, ENTITY_ATTACKED),
        (0x0002_0000, ENTITY_DEATH),
    ];
    KINDS.into_iter().find(|&(sound, _)| sound_type & sound == sound).map(|(_, danger)| danger)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worst_is_the_first_of_equals() {
        let danger = |kind, time| Danger {
            virtual_table: 0,
            object: 0,
            dependent_object: 0,
            position: Vec3::new(0.0, 0.0, 0.0),
            time,
            kind,
            perceived: 0,
        };
        let dangers = [danger(RICOCHET, 100), danger(6, 50), danger(7, 50), danger(6, 10)];
        assert_eq!(worst(&dangers, &[1.0; 8], 200), Some(1));
        assert_eq!(worst(&dangers, &[0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0], 200), Some(0));
        assert_eq!(worst(&[], &[1.0; 8], 200), None);
    }
}

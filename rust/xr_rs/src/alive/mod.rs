//! What everybody who can die has besides a condition: team and killer, death, and the spots of the body that others look at
//! ([`spots`]), the blood and fire of their wounds ([`traces`]), and what happens to them in which order ([`deeds`]). From `CEntity` and `CEntityAlive` in `src/xrGame`, which
//! are faces of [`Being`]. The condition itself is in [`crate::condition`].
//!
//! C++ reads and writes the numbers in place (`SBeing` in `src/xrGame/xr_rs_being.h`).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub mod deeds;
pub mod ffi;
pub mod spots;
pub mod traces;

use crate::condition::number;
use crate::math::{Matrix, Vec3};
use crate::num::atoi;
use crate::weather_config::Section;
use crate::world_things::Scale;
use core::ffi::CStr;
use spots::Spots;

/// `ALife::_OBJECT_ID(-1)`
const NOBODY: u16 = u16::MAX;
/// `BODY_REMOVE_TIME`
const BODY_REMOVE_TIME: i32 = 600_000;
/// `FORGET_KILLER_TIME`: three minutes
const FORGET_KILLER_TIME: u32 = 180_000;
/// The team of species that leave it to the one who belongs to them
const ANY_TEAM: i32 = 255;

/// `SBeing`. C++ sees everything up to `spots`.
#[repr(C)]
#[derive(Debug)]
pub struct Being {
    /// When it died, in the time of the game world
    pub(crate) game_death: u64,
    body_remove_time: u64,
    /// When it died on this level. 0: it has not.
    pub(crate) level_death: u32,
    pub(crate) team: i32,
    pub(crate) squad: i32,
    pub(crate) group: i32,
    pub(crate) morale: f32,
    pub(crate) food: f32,
    pub(crate) accuracy: f32,
    pub(crate) intelligence: f32,
    /// Until when somebody ate it, and how long nobody else may then
    used_time: u32,
    pub(crate) use_timeout: u32,
    pub(crate) creature_type: u32,
    pub(crate) weapon_type: u32,
    pub(crate) detector_type: u32,
    killer: u16,
    pub(crate) squad_index: u8,
    pub(crate) is_eaten: bool,
    pub(crate) is_aggressive: bool,
    pub(crate) starts_attack: bool,
    /// It is in the list of its group.
    is_member: bool,
    /// What a hit does that is on no bone
    pub(crate) scale: Scale,
    /// Its place among the species. -1: none
    pub(crate) species: i32,
    /// Of its body, and of what it stood on last
    pub(crate) material: u16,
    pub(crate) ground: u16,
    pub(crate) spots: Spots,
}

/// What is read of the section of an entity
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// `CEntity::Load`
    Teams,
    /// `CEntityAlive::Load`
    Food,
    /// `CEntityAlive::reload`
    Types,
}

/// What `ChangeTeam` has to do
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Nothing,
    /// It is in no list, because it is dead or was never in one: it has the new team already.
    Done,
    /// It has to leave the list of its group, and go into the new one.
    Lists,
}

impl Being {
    pub fn new(now: u32) -> Self {
        Self {
            game_death: 0,
            body_remove_time: 0,
            level_death: 0,
            team: 0,
            squad: 0,
            group: 0,
            morale: 0.0,
            food: 0.0,
            accuracy: 25.0,
            intelligence: 25.0,
            used_time: now,
            use_timeout: 5000,
            creature_type: 0,
            weapon_type: u32::MAX,
            detector_type: u32::MAX,
            killer: NOBODY,
            squad_index: u8::MAX,
            is_eaten: false,
            is_aggressive: false,
            starts_attack: false,
            is_member: false,
            scale: Scale::USUAL,
            species: -1,
            material: u16::MAX,
            ground: 0,
            spots: Spots::default(),
        }
    }

    pub(crate) fn read(&mut self, part: Part, from: &Section) {
        // `r_s32` and `r_u32` are the same
        let whole = |key: &CStr| atoi(from.text(key));
        let whole_or = |key: &CStr, usual: i32| from.ask_text(key, false).map_or(usual, |text| atoi(text.to_bytes()));
        match part {
            Part::Teams => {
                self.team = whole_or(c"team", -1);
                self.squad = whole_or(c"squad", -1);
                self.group = whole_or(c"group", -1);
                self.morale = 66.0;
                self.body_remove_time = (whole_or(c"body_remove_time", BODY_REMOVE_TIME) as u32).into();
            }
            Part::Food => self.food = 100.0 * number(from, c"ph_mass"),
            Part::Types => {
                self.creature_type = whole(c"ef_creature_type") as u32;
                self.weapon_type = whole_or(c"ef_weapon_type", -1) as u32;
                self.detector_type = whole_or(c"ef_detector_type", -1) as u32;
                self.food = 100.0 * number(from, c"ph_mass");
            }
        }
    }

    /// `net_Spawn`: comes into the world.
    pub fn begin(&mut self) {
        self.level_death = 0;
        self.game_death = 0;
        self.killer = NOBODY;
    }

    /// Who killed it before it came into the world: nobody if it lives. False if the server says something else.
    pub(crate) fn killer(&self) -> u16 {
        self.killer
    }

    pub fn take_killer(&mut self, killer: u16, alive: bool) -> bool {
        self.killer = if alive { NOBODY } else { killer };
        self.killer == killer
    }

    /// The team of its species goes before its own.
    pub fn take_species(&mut self, team: i32) {
        if team != ANY_TEAM {
            self.team = team;
        }
    }

    fn was_dead(&self) -> bool {
        self.level_death != 0
    }

    /// `set_death_time`
    pub fn die(&mut self, now: u32, game: u64) {
        self.level_death = now;
        self.game_death = game;
    }

    /// Whether it is to be killed now. After a hit only if nobody else has killed it already.
    pub fn has_to_die(&self, is_local: bool, alive: bool, by_hit: bool) -> bool {
        is_local && !alive && !self.was_dead() && !(by_hit && self.killer != NOBODY)
    }

    /// Out of the list of its group. Was it there?
    pub fn leave(&mut self) -> bool {
        core::mem::take(&mut self.is_member)
    }

    /// The killer of a corpse is forgotten after a while.
    pub fn forget_killer(&mut self, goes: bool, alive: bool, now: u32) -> bool {
        let forgets = !goes && !alive && self.killer != NOBODY && now > self.level_death.wrapping_add(FORGET_KILLER_TIME);
        if forgets {
            self.killer = NOBODY;
        }
        forgets
    }

    /// `ChangeTeam`
    pub fn change_team(&mut self, team: i32, squad: i32, group: i32) -> Move {
        if (team, squad, group) == (self.team, self.squad, self.group) {
            Move::Nothing
        } else if self.is_member {
            Move::Lists
        } else {
            (self.team, self.squad, self.group) = (team, squad, group);
            Move::Done
        }
    }

    /// `GetHotness`: how warm it looks. A corpse gets cold in `time` milliseconds, if corpses do.
    pub fn hotness(&self, cools: bool, alive: bool, now: u32, time: f32) -> f32 {
        if cools && (self.was_dead() || !alive) {
            1.0 - now.wrapping_sub(self.level_death).min(time as u32) as f32 / time
        } else {
            1.0
        }
    }

    /// `set_lock_corpse`
    pub fn eat(&mut self, eats: bool, now: u32) {
        if self.is_eaten && !eats {
            self.used_time = now;
        }
        self.is_eaten = eats;
    }

    /// `is_locked_corpse`: somebody eats it, or has until a moment ago.
    pub fn is_taken(&self, now: u32) -> bool {
        self.is_eaten || self.used_time.wrapping_add(self.use_timeout) > now
    }
}

/// Of `CEntity::Hit`: where a hit comes from, as the one who is hit sees it
pub fn hit_from(form: &Matrix, dir: Vec3) -> Vec3 {
    -form.invert().transform_dir(dir)
}

/// `CEntity::CalcCondition`: what a hit leaves of the health of somebody without wounds
pub fn health_after(health: f32, hit: f32) -> f32 {
    let left = health - hit;
    if left < -1000.0 { -1000.0 } else { left }
}

/// `CEntityAlive::tfGetRelationType`: `ALife::ERelationType` from how two species get along
pub fn relation(relation: i32) -> i32 {
    match relation {
        1 => 0,
        0 => 1,
        -1 => 2,
        -2 => 3,
        _ => -1, // `eRelationTypeDummy`
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_killer_is_forgotten_after_three_minutes() {
        let mut being = Being::new(0);
        assert!(!being.take_killer(5, true));
        assert!(being.take_killer(5, false));
        being.die(100, 7);
        assert!(!being.forget_killer(false, false, 180_100));
        assert!(!being.forget_killer(true, false, 180_101) && !being.forget_killer(false, true, 180_101));
        assert!(being.forget_killer(false, false, 180_101));
        assert_eq!(being.killer, NOBODY);
    }

    #[test]
    fn dies_once() {
        let mut being = Being::new(0);
        assert!(being.has_to_die(true, false, true) && !being.has_to_die(true, true, false) && !being.has_to_die(false, false, false));
        being.killer = 3;
        assert!(!being.has_to_die(true, false, true) && being.has_to_die(true, false, false));
        being.die(1, 1);
        assert!(!being.has_to_die(true, false, false));
    }

    #[test]
    fn teams_and_lists() {
        let mut being = Being::new(0);
        assert_eq!(being.change_team(0, 0, 0), Move::Nothing);
        assert_eq!(being.change_team(1, 0, 0), Move::Done);
        being.is_member = true;
        assert_eq!((being.change_team(2, 0, 0), being.team), (Move::Lists, 1));
        assert!(being.leave() && !being.leave());
        being.take_species(255);
        assert_eq!(being.team, 1);
    }

    #[test]
    fn corpses_cool_and_are_eaten() {
        let mut being = Being::new(0);
        being.die(25, 0);
        assert_eq!([50, 500].map(|now| being.hotness(true, false, now, 100.0)), [0.75, 0.0]);
        assert_eq!(being.hotness(false, false, 50, 100.0), 1.0);
        being.eat(true, 0);
        assert!(being.is_taken(100_000));
        being.eat(false, 100_000);
        assert!(being.is_taken(104_999) && !being.is_taken(105_000));
        assert_eq!(health_after(1.0, 5000.0), -1000.0);
    }
}

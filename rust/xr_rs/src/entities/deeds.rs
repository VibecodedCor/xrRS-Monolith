//! What changes in an object when something happens to it: when it starts, is spawned, dies or is about to be known to A-Life.
//! What it carries changes here too. C++ does what goes to others: brains, registries, new objects.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::fields::*;
use super::kinds::Kind;
use crate::game_logic::date_time::{generate_time, DateTime};
use crate::math::random::Random;
use crate::math::EPS;
use crate::num::atoi;
use crate::weather_config::Section;
use core::array;
use core::ffi::CStr;

/// `CSE_ALifeObject::flUsedAI_Locations`
const USED_AI_LOCATIONS: u32 = 1 << 7;
/// The team of species that do not decide it
const ANY_TEAM: u8 = 255;
/// `init` puts the config of a trader together in a buffer of so many bytes, with a zero behind it.
const LONGEST_INI: usize = 4095;
const NOBODY: u16 = u16::MAX;

/// `init` of `class`, before its brain is made
pub(super) fn start(class: Kind, e: Entity) {
    if class.is(Kind::ALifeTraderAbstract) {
        let all = e.of::<AbstractFields>();
        let mut ini = all.ini_string.text().to_vec();
        ini.extend(b"\r\n[game_info]\r\n");
        ini.truncate(LONGEST_INI);
        ini.push(0);
        set_text(&mut all.ini_string, ini.as_ptr().cast());
    }
    if class.is(Kind::ALifeOnlineOfflineGroup) {
        e.of::<ALifeObjectFields>().flags &= !USED_AI_LOCATIONS;
    }
}

/// `on_before_register`: a squad is nowhere before it has members.
pub(super) fn before_register(class: Kind, e: Entity) {
    if class.is(Kind::ALifeOnlineOfflineGroup) {
        let squad = e.of::<ALifeObjectFields>();
        squad.graph_id = u16::MAX;
        squad.flags &= !USED_AI_LOCATIONS;
    }
}

impl ALifeCreatureAbstractFields {
    /// `on_spawn`. `team` is that of its species, none for a group.
    pub(super) fn spawned(&mut self, team: Option<u8>) {
        self.out_restrictions.resize(0);
        self.in_restrictions.resize(0);
        let Some(team) = team else { return };
        if team != ANY_TEAM {
            self.team = team;
        }
        if !(self.health > 0.0) {
            self.game_death_time = 0;
        }
    }

    pub(super) fn died(&mut self, time: u64) {
        self.game_death_time = time;
        self.health = -1.0;
    }
}

/// `attach`: `holder` has the item now, on its list too if that is wanted. False: it has it already.
#[must_use]
pub(super) fn attach(holder: Entity, item: Entity, to_list: bool) -> bool {
    let (all, id) = (holder.of::<AbstractFields>(), item.of::<AbstractFields>().id);
    item.of::<AbstractFields>().id_parent = all.id;
    if !to_list {
        return true;
    }
    if all.children.all().contains(&id) {
        return false;
    }
    let count = all.children.all().len();
    all.children.resize(count + 1)[count] = id;
    true
}

/// `detach`: the item falls where `holder` is. If A-Life wants it, nobody has it then. False: he does not have it.
#[must_use]
pub(super) fn detach(holder: Entity, item: Entity, by_alife: bool, from_list: bool) -> bool {
    let (from, to) = (holder.of::<ALifeObjectFields>(), item.of::<ALifeObjectFields>());
    let (all, its) = (holder.of::<AbstractFields>(), item.of::<AbstractFields>());
    its.position = all.position;
    (to.node_id, to.graph_id, to.distance) = (from.node_id, from.graph_id, from.distance);
    if !by_alife {
        return true;
    }
    its.id_parent = NOBODY;
    if !from_list {
        return true;
    }
    let children = all.children.all_mut();
    let Some(at) = children.iter().position(|&id| id == its.id) else { return false };
    let last = children.len() - 1;
    children[at] = children[last]; // as erase_fast
    all.children.resize(last);
    true
}

/// `remap_legacy`: an object of a saved game from an older map gets the numbers of today. None: one of its places is gone.
#[must_use]
pub(crate) fn translate(e: Entity, places: &[u16], spawns: &[u16]) -> Option<()> {
    let to_new = |place: &mut u16| -> Option<()> {
        *place = *places.get(*place as usize).filter(|&&new| new != u16::MAX)?;
        Some(())
    };
    to_new(&mut e.of::<ALifeObjectFields>().graph_id)?;
    let spawn = &mut e.of::<AbstractFields>().spawn_id;
    *spawn = spawns.get(*spawn as usize).copied().unwrap_or(u16::MAX);
    if e.is(Kind::ALifeLevelChanger) {
        to_new(&mut e.of::<ALifeLevelChangerFields>().next_graph_id)?;
    }
    if e.is(Kind::ALifeMonsterAbstract) {
        let way = e.of::<MovementFields>();
        for place in [&mut way.next_graph_id, &mut way.prev_graph_id] {
            if (*place as usize) < places.len() {
                to_new(place)?;
            }
        }
    }
    Some(())
}

/// What a monster carries from its birth, if it is lucky. Its own random numbers decide.
pub(super) fn item_from_birth<'a>(monster: &Section<'a>, random: &mut Random) -> Option<&'a CStr> {
    let item = monster.ask_name(c"Spawn_Inventory_Item_Section", false)?;
    let chance = monster.float(c"Spawn_Inventory_Item_Probability");
    let drawn = random.rand_f();
    (!(drawn >= chance) || (chance - 1.0).abs() < EPS).then_some(item)
}

/// What a human likes among equipment and weapons, from 0 to 2
pub(super) fn draw_preferences(random: &mut Random) -> HumanPreferences {
    let mut one = |_| random.rand_i_max(3) as u8;
    HumanPreferences { equipment: ShortList::full(array::from_fn(&mut one)), main_weapon: ShortList::full(array::from_fn(&mut one)) }
}

/// Hours, minutes and seconds with colons between them, in milliseconds
pub(super) fn interval(time: &[u8]) -> u32 {
    let mut parts = time.split(|&c| c == b':').map(|part| atoi(part) as u32);
    let mut next = || parts.next().unwrap_or(0);
    let (hours, minutes, seconds) = (next(), next(), next());
    generate_time(&DateTime { years: 1, months: 1, days: 1, hours, minutes, seconds, milliseconds: 0 }) as u32
}


//! Who likes whom, from `relation_registry*`, `character_rank` and `character_reputation`.
//!
//! The attitude of one character to another is a sum: how much it likes this one, what its
//! community thinks of this one, and what the tables say about their communities, ranks and
//! reputations. It makes the other a friend, a neutral or an enemy.

use crate::entities::fields::ALifeTraderAbstractFields;
use crate::interface::map_doors;
use crate::npc_memory::mind::World;
use crate::object::{Kind, Object};
use crate::scripts::owners::{complain, Carrier};
use crate::scripts::stalkers;
use crate::{crews, engine_device, whole};
use crate::core_code::stream::{Reader, Writer};
use crate::game_sound::{item, item_count};
use crate::math::scalar::trunc;
use crate::mutants::settings::needed;
use crate::num;
use crate::save_game::{self, Relations as Liking, Saved};
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use core::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// `ALife::ERelationType`
pub const FRIEND: u32 = 0;
pub const NEUTRAL: u32 = 1;
pub const ENEMY: u32 = 2;
pub const WORST_ENEMY: u32 = 3;

/// `NO_GOODWILL`
const NO_GOODWILL: i32 = -i32::MAX;

/// The parts of an attitude
struct Attitude {
    personal: i32,
    reputation: i32,
    rank: i32,
    community: i32,
    communities: i32,
}

impl Attitude {
    /// `RELATION_REGISTRY::GetAttitude`
    fn sum(&self) -> i32 {
        [self.reputation, self.rank, self.community, self.communities].into_iter().fold(self.personal, i32::wrapping_add)
    }
}

/// `RELATION_REGISTRY::GetRelationType`: `neutral` and `friendly` are the lowest attitudes for that.
fn relation_type(attitude: i32, neutral: i32, friendly: i32) -> u32 {
    if attitude == NO_GOODWILL {
        NEUTRAL
    } else if attitude < neutral {
        ENEMY
    } else if attitude < friendly {
        NEUTRAL
    } else {
        FRIEND
    }
}

/// `RELATION_REGISTRY::ChangeGoodwill`, `ChangeCommunityGoodwill`
fn change(goodwill: i32, delta: i32, [min, max]: [i32; 2]) -> i32 {
    let goodwill = goodwill.wrapping_add(delta);
    // Not `clamp`, which wants the limits in order.
    if goodwill < min {
        min
    } else if goodwill > max {
        max
    } else {
        goodwill
    }
}

/// `RELATION_REGISTRY::ForceSetGoodwill`: the personal goodwill with which the sum is `wanted`.
fn personal(wanted: i32, community: i32, communities: i32) -> i32 {
    wanted.wrapping_sub(community).wrapping_sub(communities)
}

/// `RELATION_REGISTRY::FIGHT_DATA`
struct Fight {
    attacker: u16,
    defender: u16,
    /// Of the last hit
    time: u32,
    /// When the attacker last had to pay for an attack.
    attack_time: u32,
}

/// `RELATION_REGISTRY::FightRegister`: a hit begins a fight or goes on with it. Fights that were longer ago than `remembered` are
/// forgotten.
fn note(fights: &mut Vec<Fight>, attacker: u16, defender: u16, now: u32, remembered: u32) {
    fights.retain(|fight| now.wrapping_sub(fight.time) <= remembered);
    match fights.iter_mut().find(|fight| fight.attacker == attacker && fight.defender == defender) {
        Some(fight) => fight.time = now,
        None => fights.push(Fight { attacker, defender, time: now, attack_time: 0 }),
    }
}

/// What one kind of action costs or brings.
#[derive(Clone, Copy, Default)]
struct Costs {
    /// By relation: friend, neutral, enemy.
    goodwill: [i32; 3],
    community_goodwill: i32,
    reputation: [i32; 3],
}

impl Costs {
    /// The lines of `[action_points]` for one kind of action: `<prefix>friend_<action>_goodwill` and so on
    fn read(from: &Section, prefix: &str, action: &str) -> Costs {
        let line = |who, what| needed(from, &CString::new(format!("{prefix}{who}_{action}_{what}")).unwrap());
        let all = |what| ["friend", "neutral", "enemy"].map(|who| line(who, what));
        Costs { goodwill: all("goodwill"), community_goodwill: line("community_member", "goodwill"), reputation: all("reputation") }
    }

    /// Goodwill and reputation.
    fn for_relation(&self, relation: u32) -> (i32, i32) {
        let of = |list: [i32; 3]| list.get(relation as usize).copied().unwrap_or(0);
        (of(self.goodwill), of(self.reputation))
    }
}

/// `RELATION_REGISTRY::ERelationAction`
const KILL: u32 = 0;
const ATTACK: u32 = 1;
const HELP_HUMAN: u32 = 2;
const HELP_MONSTER: u32 = 4;

/// What somebody does to somebody
struct Action {
    attacker: Carrier,
    victim: Object,
    action: u32,
    /// Milliseconds.
    now: u32,
    by: Person,
    /// Only if it is an NPC, as the fields below
    to: Person,
    /// How much the victim cares for its community.
    victim_sympathy: f32,
    by_actor: bool,
    by_npc: bool,
    to_npc: bool,
    is_victim_alive: bool,
}

/// Somebody has hit or killed another, who bears a grudge now.
pub(crate) unsafe fn blame(victim: Object, who: Option<Object>, is_killed: bool) {
    let Some(who) = who.filter(|who| who.is(Kind::EntityAlive)) else { return };
    if is_killed {
        return act(who, victim, KILL);
    }
    if crews::is_alive(who) && who.id() != victim.id() {
        note(&mut people().fights(), who.id(), victim.id(), now(), people().remember_fights);
        act(who, victim, ATTACK);
    }
}

fn now() -> u32 {
    // SAFETY: the engine keeps it.
    unsafe { (*engine_device::data()).time.global_ms }
}

/// `RELATION_REGISTRY::Action`
unsafe fn act(who: Object, victim: Object, action: u32) {
    let Some(attacker) = Carrier::of(who).filter(|_| !who.is(Kind::BaseMonster)) else { return };
    let mut deed = Action {
        attacker,
        victim,
        action,
        now: now(),
        by: attacker.person(),
        to: Person::new(-1, 0, 0, victim.id()),
        victim_sympathy: 0.0,
        by_actor: who.is(Kind::Actor),
        by_npc: who.is(Kind::Stalker),
        to_npc: victim.is(Kind::Stalker),
        is_victim_alive: false,
    };
    if let Some(him) = Carrier::of(victim).filter(|_| deed.to_npc) {
        stalkers::note_deed(victim, action);
        deed.to = him.person();
        deed.victim_sympathy = him.sympathy();
        deed.is_victim_alive = crews::is_alive(victim);
    }
    react(&deed);
}

/// The human whom the victim fights
unsafe fn human_enemy(victim: Object) -> Option<Person> {
    let mind = crews::mind(victim)?;
    let enemy = Object::new(mind.enemy(World::of(mind)) as *mut c_void)?;
    if enemy.is(Kind::Actor) || enemy.is(Kind::Stalker) { Some(Carrier::of(enemy)?.person()) } else { None }
}

/// Nothing here is locked while the game is asked: help comes back here.
unsafe fn react(deed: &Action) {
    // What the victim thought of who does it, before
    let relation = if deed.to_npc { relation(&deed.to, &deed.by) } else { NEUTRAL };
    let all = people();
    match deed.action {
        ATTACK => attack(deed, relation),
        KILL if deed.to_npc => {
            deed.pay(&all.kill, relation, deed.by_npc && deed.by.community == deed.to.community);
            let points = all.kill_points(deed.to.rank);
            if points != 0 {
                deed.attacker.change_rank(points);
            }
        }
        HELP_HUMAN | HELP_MONSTER if deed.to_npc && deed.is_victim_alive => deed.pay(&all.help, relation, false),
        _ => {}
    }
}

unsafe fn attack(deed: &Action, relation: u32) {
    let all = people();
    if deed.by_actor {
        if !all.costs_again(deed.by.id, deed.now) {
            return;
        }
        // Who attacks an attacker helps the one who defends himself.
        let defended = all.fights().iter().find(|fight| fight.attacker == deed.to.id).map(|fight| fight.defender);
        let npc = defended.and_then(|id| whole::game().find_any(id)).filter(|npc| npc.is(Kind::Stalker));
        if let (Some(npc), Some(attacker)) = (npc, whole::game().find_any(deed.by.id)) {
            act(attacker, npc, if deed.to_npc { HELP_HUMAN } else { HELP_MONSTER });
        }
    }
    if deed.to_npc {
        let danger = deed.by_actor && human_enemy(deed.victim).is_some_and(|enemy| self::relation(&enemy, &deed.by) == ENEMY);
        deed.pay(if danger { &all.danger } else { &all.free }, relation, deed.by_npc);
    }
}

impl Action {
    /// What it costs or brings. No goodwill is lost by `accident`: NPCs are thought to hit their own people by
    /// accident.
    unsafe fn pay(&self, costs: &Costs, relation: u32, accident: bool) {
        let (goodwill, reputation) = costs.for_relation(relation);
        if goodwill != 0 && !accident {
            self.change_goodwill(goodwill, costs);
        }
        if reputation != 0 {
            self.attacker.change_reputation(reputation);
        }
    }

    /// Changes that of the group and, if the victim cares, that of its community.
    unsafe fn change_goodwill(&self, change: i32, costs: &Costs) {
        let mut index = 0;
        // Asked anew each time: what is told may change the group.
        while let Some(member) = crews::crew_of(self.victim).members().get(index).map(|who| who.id()) {
            // The dead do not mind.
            if self.action != KILL || member != self.to.id {
                change_goodwill(member, self.by.id, change);
            }
            index += 1;
        }
        let community = trunc(self.victim_sympathy * costs.community_goodwill as f32);
        if community != 0 {
            change_community_goodwill(self.to.community, self.by.id, community);
        }
    }
}

impl People {
    /// Never held while the game is called
    fn fights(&self) -> MutexGuard<'_, Vec<Fight>> {
        self.fights.lock().unwrap()
    }

    /// Does the attacker have to pay for an attack? Not again until some time has gone.
    fn costs_again(&self, attacker: u16, now: u32) -> bool {
        let mut fights = self.fights();
        let Some(fight) = fights.iter_mut().find(|fight| fight.attacker == attacker) else { return true };
        if now.wrapping_sub(fight.attack_time) < self.min_attack_delta_time {
            return false;
        }
        fight.attack_time = now;
        true
    }
}

// ---- What the game knows about all people: `[game_relations]`, `[action_points]` and the tables ----

/// What people are sorted by, `XrRsPeopleBy`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum By {
    Community,
    Rank,
    Reputation,
    /// Of mutants
    Species,
}

/// `CIni_IdToIndex` and `CIni_Table`: communities, ranks, reputations or species, and what each thinks of each
struct Sorts {
    table: &'static CStr,
    /// With each goes its team, or for ranks and reputations how many points are too many for it.
    all: Vec<(CString, i32)>,
    /// A row for each, whose goodwill it is
    goodwill: Vec<AtomicI32>,
}

/// The items of a line. C++ took them through buffers of 64 bytes.
fn part(list: &[u8], index: usize) -> &[u8] {
    item(list, index, 64)
}

fn numbers(count: usize) -> Vec<AtomicI32> {
    (0..count).map(|_| AtomicI32::new(0)).collect()
}

impl Sorts {
    fn new(config: &Config, section: &CStr, line: &CStr, table: &'static CStr) -> Sorts {
        let list = Section::new(config, section).text(line);
        let all: Vec<_> = (0..item_count(list))
            .step_by(2)
            .map(|i| (CString::new(part(list, i)).unwrap_or_default(), num::atoi(part(list, i + 1))))
            .collect();
        let goodwill = numbers(all.len() * all.len());
        Sorts { table, all, goodwill }
    }

    /// Scripts change goodwill. A new level begins with that of the config.
    fn read_table(&self, config: &Config) {
        let count = self.all.len();
        for (row, (name, _)) in self.all.iter().enumerate() {
            let list = Section::new(config, self.table).text(name);
            for column in 0..count {
                self.goodwill[row * count + column].store(num::atoi(part(list, column)), Relaxed);
            }
        }
    }

    fn goodwill(&self, of: i32, to: i32) -> Option<&AtomicI32> {
        let count = self.all.len();
        let (of, to) = (usize::try_from(of).ok()?, usize::try_from(to).ok()?);
        if of < count && to < count { self.goodwill.get(of * count + to) } else { None }
    }

    /// 0 for those that are none
    fn relation(&self, of: i32, to: i32) -> i32 {
        self.goodwill(of, to).map_or(0, |it| it.load(Relaxed))
    }

    /// `ValueToIndex`: the rank or reputation with so many points. The last one has no end.
    fn level(&self, points: i32) -> i32 {
        self.all.iter().position(|&(_, end)| points < end).unwrap_or(self.all.len().wrapping_sub(1)) as i32
    }

    fn get(&self, index: i32) -> Option<&(CString, i32)> {
        self.all.get(usize::try_from(index).ok()?)
    }
}

pub struct People {
    /// As in [`By`]
    sorts: [Sorts; 4],
    /// How much a community cares for its people, as the bits of an `f32`, and what killing somebody of a rank brings
    sympathy: Vec<AtomicI32>,
    kill_points: Vec<AtomicI32>,
    /// The lowest attitude of neutrals and of friends
    neutral: i32,
    friendly: i32,
    /// The personal goodwill for being friends, neutral, enemies
    goodwill: [i32; 3],
    personal_limits: [i32; 2],
    community_limits: [i32; 2],
    /// What attacks cost, also on somebody who fights an enemy of the attacker, and the others
    free: Costs,
    danger: Costs,
    kill: Costs,
    help: Costs,
    /// How long an attacker does not pay again, and how long fights are remembered, in milliseconds
    min_attack_delta_time: u32,
    remember_fights: u32,
    fights: Mutex<Vec<Fight>>,
}

/// `XrRsRelationsPerson`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Person {
    community: i32,
    /// Points
    rank: i32,
    reputation: i32,
    /// The number of the object
    id: u16,
}

impl Person {
    pub fn id(&self) -> u16 {
        self.id
    }

    pub const NOBODY: Person = Person { community: -1, rank: 0, reputation: 0, id: 0 };

    pub const fn new(community: i32, rank: i32, reputation: i32, id: u16) -> Person {
        Person { community, rank, reputation, id }
    }

    pub fn community(&self) -> i32 {
        self.community
    }

    pub fn rank(&self) -> i32 {
        self.rank
    }

    pub fn reputation(&self) -> i32 {
        self.reputation
    }
}

impl People {
    fn new(config: &Config) -> People {
        const RELATIONS: &CStr = c"game_relations";
        let (game, points) = (Section::new(config, RELATIONS), Section::new(config, c"action_points"));
        let small = |key| needed::<i32>(&game, key) as i16 as i32;
        let limits = |key| {
            let list = points.text(key);
            [0, 1].map(|i| num::atoi(part(list, i)))
        };
        let time = |key| (1000.0 * points.float(key)) as i64 as u32;
        let sorts = [
            Sorts::new(config, RELATIONS, c"communities", c"communities_relations"),
            Sorts::new(config, RELATIONS, c"rating", c"rank_relations"),
            Sorts::new(config, RELATIONS, c"reputation", c"reputation_relations"),
            Sorts::new(config, c"monster_communities", c"communities", c"monster_relations"),
        ];
        let people = People {
            sympathy: numbers(sorts[By::Community as usize].all.len()),
            kill_points: numbers(sorts[By::Rank as usize].all.len()),
            sorts,
            neutral: small(c"attitude_neutal_threshold"),
            friendly: small(c"attitude_friend_threshold"),
            goodwill: [small(c"goodwill_friend"), small(c"goodwill_neutal"), small(c"goodwill_enemy")],
            personal_limits: limits(c"personal_goodwill_limits"),
            community_limits: limits(c"community_goodwill_limits"),
            free: Costs::read(&points, "free_", "attack"),
            danger: Costs::read(&points, "danger_", "attack"),
            kill: Costs::read(&points, "", "kill"),
            help: Costs::read(&points, "", "fight_help"),
            min_attack_delta_time: time(c"min_attack_delta_time"),
            remember_fights: time(c"fight_remember_time"),
            fights: Mutex::default(),
        };
        people.read_tables(config);
        people
    }

    fn read_tables(&self, config: &Config) {
        for sorts in &self.sorts {
            sorts.read_table(config);
        }
        let (sympathy, points) = (Section::new(config, c"communities_sympathy"), Section::new(config, c"rank_kill_points"));
        for (to, (name, _)) in self.sympathy.iter().zip(&self.by(By::Community).all) {
            to.store((num::atof(part(sympathy.text(name), 0)) as f32).to_bits() as i32, Relaxed);
        }
        for (to, (name, _)) in self.kill_points.iter().zip(&self.by(By::Rank).all) {
            to.store(num::atoi(part(points.text(name), 0)), Relaxed);
        }
    }

    fn by(&self, by: By) -> &Sorts {
        &self.sorts[by as usize]
    }

    /// Which one has this name
    pub fn find(&self, by: By, name: &CStr) -> Option<i32> {
        self.by(by).all.iter().position(|(own, _)| own.as_c_str() == name).map(|i| i as i32)
    }

    /// 255: none
    pub fn team(&self, by: By, index: i32) -> u8 {
        self.by(by).get(index).map_or(255, |&(_, team)| team as u8)
    }

    /// How much a community cares for its people
    pub fn sympathy(&self, community: i32) -> f32 {
        usize::try_from(community).ok().and_then(|i| self.sympathy.get(i)).map_or(0.0, |it| f32::from_bits(it.load(Relaxed) as u32))
    }

    fn kill_points(&self, rank: i32) -> i32 {
        self.kill_points.get(self.by(By::Rank).level(rank) as usize).map_or(0, |it| it.load(Relaxed))
    }

    /// `RELATION_REGISTRY::GetAttitude`. `of` likes others by `liked`, and `to` is known to communities by `known`.
    fn attitude(&self, of: &Person, to: &Person, liked: Option<&Liking>, known: Option<&Liking>) -> i32 {
        let by_points = |by, of, to| {
            let levels = self.by(by);
            levels.relation(levels.level(of), levels.level(to))
        };
        Attitude {
            personal: liked.map_or(0, |liked| personal_of(liked, to.id)),
            reputation: by_points(By::Reputation, of.reputation, to.reputation),
            rank: by_points(By::Rank, of.rank, to.rank),
            community: known.map_or(0, |known| community_of(known, of.community)),
            communities: self.by(By::Community).relation(of.community, to.community),
        }
        .sum()
    }

}

// ---- whom somebody likes, and which communities like somebody: `RELATION_DATA` ----

fn personal_of(liked: &Liking, who: u16) -> i32 {
    liked.personal.get(&who).copied().unwrap_or(0)
}
fn community_of(known: &Liking, community: i32) -> i32 {
    known.communities.get(&community).copied().unwrap_or(0)
}

/// By the number of the object. Marks on the map look at it from any thread.
struct Likings {
    /// Those of the simulation, which are saved. None: there is no simulation
    life: Option<BTreeMap<u16, Liking>>,
    /// Without a simulation
    alone: BTreeMap<u16, Liking>,
}
static LIKINGS: Mutex<Likings> = Mutex::new(Likings { life: None, alone: BTreeMap::new() });

impl Likings {
    /// Never held while the game is called
    fn now() -> MutexGuard<'static, Likings> {
        LIKINGS.lock().unwrap()
    }
    fn all(&mut self) -> &mut BTreeMap<u16, Liking> {
        self.life.as_mut().unwrap_or(&mut self.alone)
    }
    fn of(&mut self, id: u16) -> &mut Liking {
        self.all().entry(id).or_default()
    }
}

static PEOPLE: OnceLock<People> = OnceLock::new();

/// They are read when the game starts.
pub fn people() -> &'static People {
    PEOPLE.get().expect("people are asked for before the settings are read")
}
/// `RELATION_REGISTRY::GetAttitude`
pub fn attitude(of: &Person, to: &Person) -> i32 {
    let mut likings = Likings::now();
    let all = likings.all();
    people().attitude(of, to, all.get(&of.id), all.get(&to.id))
}
/// `RELATION_REGISTRY::GetRelationType`
pub fn relation(of: &Person, to: &Person) -> u32 {
    relation_type(attitude(of, to), people().neutral, people().friendly)
}
/// The type of the mark on the map for somebody who stands so to the player: `RELATION_MAP_SPOTS`
pub fn mark(relation: u32) -> &'static CStr {
    match relation {
        FRIEND => c"friend_location",
        ENEMY | WORST_ENEMY => c"enemy_location",
        _ => c"neutral_location",
    }
}

pub fn goodwill(from: u16, to: u16) -> i32 {
    Likings::now().all().get(&from).map_or(0, |liked| personal_of(liked, to))
}
pub fn set_goodwill(from: u16, to: u16, goodwill: i32) {
    Likings::now().of(from).personal.insert(to, change(goodwill, 0, people().personal_limits));
}
pub fn change_goodwill(from: u16, to: u16, delta: i32) {
    let mut likings = Likings::now();
    let liked = likings.of(from);
    let now = personal_of(liked, to);
    liked.personal.insert(to, change(now, delta, people().personal_limits));
}

/// How a community likes somebody
pub fn community_goodwill(community: i32, to: u16) -> i32 {
    Likings::now().all().get(&to).map_or(0, |known| community_of(known, community))
}
pub fn set_community_goodwill(community: i32, to: u16, goodwill: i32) {
    Likings::now().of(to).communities.insert(community, change(goodwill, 0, people().community_limits));
}
pub fn change_community_goodwill(community: i32, to: u16, delta: i32) {
    let mut likings = Likings::now();
    let known = likings.of(to);
    let now = community_of(known, community);
    known.communities.insert(community, change(now, delta, people().community_limits));
}

/// How a community likes another one
pub fn between_communities(of: i32, to: i32) -> i32 {
    people().by(By::Community).relation(of, to)
}
pub fn set_between_communities(of: i32, to: i32, goodwill: i32) {
    if let Some(place) = people().by(By::Community).goodwill(of, to) {
        place.store(goodwill, Relaxed);
    }
}

/// `SetRelationType`
pub fn stand(from: u16, to: u16, relation: u32) {
    let mut likings = Likings::now();
    let liked = likings.of(from);
    if let Some(&goodwill) = people().goodwill.get(relation as usize) {
        liked.personal.insert(to, change(goodwill, 0, people().personal_limits));
    }
}

/// The community of somebody, among all that the simulation knows
pub unsafe fn community(id: u16) -> Option<i32> {
    let who = map_doors::on_server(id).filter(|who| who.is(crate::entities::kinds::Kind::ALifeTraderAbstract))?;
    Some(who.of::<ALifeTraderAbstractFields>().community_index)
}

/// `ForceSetGoodwill`: with what their communities think it is `wanted`. There are no limits.
pub unsafe fn force(from: u16, to: u16, wanted: i32) {
    Likings::now().of(from);
    let (Some(of), Some(who)) = (community(from), community(to)) else {
        complain("RELATION_REGISTRY::ForceSetGoodwill  : cannot convert obj to CSE_ALifeTraderAbstract!".into());
        return;
    };
    let mut likings = Likings::now();
    let by_community = likings.all().get(&to).map_or(0, |known| community_of(known, of));
    likings.of(from).personal.insert(to, personal(wanted, by_community, between_communities(of, who)));
}

/// `get_general_goodwill_between`: of both persons and of what they belong to
pub unsafe fn goodwill_between(from: u16, to: u16) -> i32 {
    let personal = goodwill(from, to);
    let (Some(of), Some(other)) = (community(from), community(to)) else {
        complain("RELATION_REGISTRY::get_general_goodwill_between  : cannot convert obj to CSE_ALifeTraderAbstract!".into());
        return 0;
    };
    personal.wrapping_add(community_goodwill(of, to)).wrapping_add(between_communities(of, other))
}

// ---- C interface, declared for C++ in src/xrGame/xr_rs_relations.h ----

/// When the game starts
///
/// # Safety
/// Here and below: `config` is a config, and texts end with a zero byte.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_people_start() {
    PEOPLE.get_or_init(|| People::new(&whole::config()));
}

/// For a new level: what scripts have changed in the tables is gone.
///
/// # Safety
/// See above.
pub(crate) fn read_tables(config: &Config) {
    people().read_tables(config);
}

/// Null if there is none. The text stays as long as the game.
#[no_mangle]
pub extern "C" fn xr_rs_people_name(by: By, index: i32) -> *const c_char {
    people().by(by).get(index).map_or(null(), |(name, _)| name.as_ptr())
}

/// -1 if there is none
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_people_find(by: By, name: *const c_char) -> i32 {
    if name.is_null() {
        return -1;
    }
    people().find(by, CStr::from_ptr(name)).unwrap_or(-1)
}

/// 255 if there is none
#[no_mangle]
pub extern "C" fn xr_rs_people_team(by: By, index: i32) -> u8 {
    people().team(by, index)
}

#[no_mangle]
pub extern "C" fn xr_rs_people_level(by: By, points: i32) -> i32 {
    people().by(by).level(points)
}

#[no_mangle]
pub extern "C" fn xr_rs_people_goodwill(by: By, of: i32, to: i32) -> i32 {
    people().by(by).relation(of, to)
}

#[no_mangle]
pub extern "C" fn xr_rs_people_sympathy(community: i32) -> f32 {
    people().sympathy(community)
}

#[no_mangle]
pub extern "C" fn xr_rs_people_attitude(of: &Person, to: &Person) -> i32 {
    attitude(of, to)
}

#[no_mangle]
pub extern "C" fn xr_rs_people_relation(of: &Person, to: &Person) -> u32 {
    relation(of, to)
}

/// `ClearRelations`: somebody is nobody any more.
pub(crate) fn clear(id: u16) {
    if let Some(liking) = Likings::now().all().get_mut(&id) {
        *liking = Liking::default();
    }
}

/// A simulation begins, or ends.
pub(crate) fn set_life(is_there: bool) {
    Likings::now().life = is_there.then(BTreeMap::new);
}

/// Those of a saved game
pub fn load(r: &mut Reader) -> save_game::Result<()> {
    *Likings::now().all() = Saved::load(r, 0)?;
    Ok(())
}
pub fn save(w: &mut Writer) -> save_game::Result<()> {
    Likings::now().all().save(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attitude_and_type() {
        let parts = Attitude { personal: 100, reputation: -20, rank: 5, community: 300, communities: -1000 };
        assert_eq!(parts.sum(), -615);
        assert_eq!([-501, -500, 499, 500, NO_GOODWILL].map(|a| relation_type(a, -500, 500)), [ENEMY, NEUTRAL, NEUTRAL, FRIEND, NEUTRAL]);
        assert_eq!(change(-990, -50, [-1000, 1000]), -1000);
        assert_eq!(personal(400, 100, -200), 500);
    }

    #[test]
    fn ranks() {
        let all = [300, 600, 0].map(|end| (CString::default(), end)).to_vec();
        let ranks = Sorts { table: c"", all, goodwill: numbers(9) };
        assert_eq!([-5, 299, 300, 600, 9000].map(|points| ranks.level(points)), [0, 0, 1, 2, 2]);
        ranks.goodwill(1, 2).unwrap().store(7, Relaxed);
        assert_eq!([(1, 2), (2, 1), (-1, 2), (1, 3)].map(|(of, to)| ranks.relation(of, to)), [7, 0, 0, 0]);
    }

    #[test]
    fn a_hit_goes_on_with_a_fight() {
        let mut list = Vec::new();
        [(2, 4000), (3, 4300), (3, 5200), (4, 14100)].map(|(attacker, now)| note(&mut list, attacker, 9, now, 10_000));
        assert_eq!(list.iter().map(|fight| (fight.attacker, fight.time)).collect::<Vec<_>>(), [(3, 5200), (4, 14100)]);
    }
}

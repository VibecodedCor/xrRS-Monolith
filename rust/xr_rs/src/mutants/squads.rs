//! The squads of mutants: who is in one and who leads it, what every member is up to and what it is told
//! to do, and what the squad keeps for one of them alone (covers and corpses).
//!
//! Port of `CMonsterSquad` and `CMonsterSquadManager` in `src/xrGame/ai/monsters/ai_monster_squad*.cpp`,
//! and of what `steering_behaviour.cpp` did for them. C++ reads and writes what is in [`Shown`] by itself.
//!
//! Nothing is borrowed while the game is asked: a mutant that gets an enemy may ask its squad something.

use super::knows::Who;
use super::squad::{farthest_first, follow, surround, Leader, Scatter};
use crate::math::Vec3;
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null;
use std::collections::HashMap;

/// `EMemberGoalType`
mod goal {
    pub const ATTACK_ENEMY: u32 = 0;
    pub const WALK_GRAPH: u32 = 4;
    pub const REST: u32 = 5;
    pub const NONE: u32 = 6;
}

/// `ESquadCommandType`
mod order {
    pub const ATTACK: u32 = 1;
    pub const FOLLOW: u32 = 4;
    pub const REST: u32 = 7;
    pub const NONE: u32 = 8;
}

/// `SMemberGoal`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Goal {
    pub(super) kind: u32,
    pub(super) who: Who,
    pub(super) place: Vec3,
    pub(super) node: u32,
}

/// `SSquadCommand`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Order {
    pub(super) kind: u32,
    who: Who,
    pub(super) place: Vec3,
    node: u32,
    pub(super) dir: Vec3,
}

pub(super) const NO_GOAL: Goal = Goal { kind: goal::NONE, who: null(), place: Vec3::ZERO, node: 0 };
const NO_ORDER: Order = Order { kind: order::NONE, who: null(), place: Vec3::ZERO, node: 0, dir: Vec3::ZERO };

/// `SSquadSomebody`: a member, or whom it is after
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Somebody {
    pub(super) place: Vec3,
    pub(super) is_alive: u32,
    /// The game is about to remove it.
    pub(super) is_gone: u32,
}

/// `SSquadLeader`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Head {
    pub(super) at: Leader,
    pub(super) node: u32,
}

/// `SSquadHost`: the game
#[repr(C)]
pub struct Host {
    pub(super) ctx: *mut c_void,
    pub(super) look: unsafe extern "C-unwind" fn(ctx: *mut c_void, who: Who, somebody: &mut Somebody),
    pub(super) look_at_leader: unsafe extern "C-unwind" fn(ctx: *mut c_void, who: Who, leader: &mut Head),
    /// Draws random numbers for every element in turn.
    pub(super) scatter: unsafe extern "C-unwind" fn(ctx: *mut c_void, all: *mut Scatter, count: u32),
    pub(super) set_number: unsafe extern "C-unwind" fn(ctx: *mut c_void, who: Who, number: u32),
    pub(super) set_enemy: unsafe extern "C-unwind" fn(ctx: *mut c_void, who: Who, enemy: Who),
}

// SAFETY of all of these: C++ promises it, see `xr_rs_squad_think`.
impl Host {
    fn look(&self, who: Who) -> Somebody {
        let mut somebody = Somebody::default();
        unsafe { (self.look)(self.ctx, who, &mut somebody) };
        somebody
    }

    fn is_alive(&self, who: Who) -> bool {
        self.look(who).is_alive != 0
    }

    fn places(&self, all: &[Who]) -> Vec<Vec3> {
        all.iter().map(|&who| self.look(who).place).collect()
    }

    fn look_at_leader(&self, who: Who) -> Head {
        let mut head = Head::default();
        unsafe { (self.look_at_leader)(self.ctx, who, &mut head) };
        head
    }

    fn scatter(&self, count: usize) -> Vec<Scatter> {
        let mut all = vec![Scatter::default(); count];
        unsafe { (self.scatter)(self.ctx, all.as_mut_ptr(), count as u32) };
        all
    }

    fn set_number(&self, who: Who, number: u32) {
        unsafe { (self.set_number)(self.ctx, who, number) }
    }

    fn set_enemy(&self, who: Who, enemy: Who) {
        unsafe { (self.set_enemy)(self.ctx, who, enemy) }
    }
}

#[derive(Clone, Copy)]
struct Member {
    who: Who,
    goal: Goal,
    order: Order,
}

/// What C++ reads and writes: the first members of `CMonsterSquad`
#[repr(C)]
struct Shown {
    leader: Cell<Who>,
    /// Until when (in ms) the home is in danger
    danger_end: Cell<u32>,
}

/// `CMonsterSquad`
#[repr(C)]
pub struct Squad {
    shown: Shown,
    /// By address, as the maps of C++ had them: the first one leads next.
    members: RefCell<Vec<Member>>,
    covers: RefCell<Vec<u32>>,
    corpses: RefCell<Vec<Who>>,
}

/// Takes one of them out, and puts the last one in its place.
fn unlock<T: PartialEq>(all: &RefCell<Vec<T>>, one: T) {
    let mut all = all.borrow_mut();
    if let Some(at) = all.iter().position(|x| *x == one) {
        all.swap_remove(at);
    }
}

/// `detail::random_vec`, before it gets its length. C++ drew the last number first.
fn anywhere() -> Vec3 {
    extern "C" {
        fn rand() -> i32;
    }
    const MOST: i32 = if cfg!(windows) { 0x7fff } else { i32::MAX };
    // SAFETY: it only touches the runtime's own state.
    let part = || -1.0 + 2.0 * (unsafe { rand() } as f32 / MOST as f32);
    let (z, y, x) = (part(), part(), part());
    Vec3::new(x, y, z)
}

// SAFETY: nothing is behind the context of those that are shared, and only the thread of the game calls them.
unsafe impl Sync for Host {}

impl Squad {
    pub(super) fn new() -> Self {
        Self {
            shown: Shown { leader: Cell::new(null()), danger_end: Cell::new(0) },
            members: RefCell::default(),
            covers: RefCell::default(),
            corpses: RefCell::default(),
        }
    }

    pub(super) fn join(&self, who: Who) {
        let mut members = self.members.borrow_mut();
        if let Err(at) = members.binary_search_by_key(&who, |m| m.who) {
            members.insert(at, Member { who, goal: NO_GOAL, order: NO_ORDER });
        }
        if self.shown.leader.get().is_null() {
            self.shown.leader.set(who);
        }
    }

    pub(super) fn leave(&self, who: Who) {
        let mut members = self.members.borrow_mut();
        let Ok(at) = members.binary_search_by_key(&who, |m| m.who) else { return };
        members.remove(at);
        if self.shown.leader.get() == who {
            self.shown.leader.set(members.first().map_or(null(), |m| m.who));
        }
        if members.is_empty() {
            self.covers.borrow_mut().clear();
            self.corpses.borrow_mut().clear();
        }
    }

    /// Does something with one member, if it is there.
    fn with<T>(&self, who: Who, f: impl FnOnce(&mut Member) -> T) -> Option<T> {
        let mut members = self.members.borrow_mut();
        let at = members.binary_search_by_key(&who, |m| m.who).ok()?;
        Some(f(&mut members[at]))
    }

    fn tell(&self, who: Who, order: Order) {
        self.with(who, |m| m.order = order);
    }

    /// One after the other, so that the game may be asked in between
    fn all(&self) -> impl Iterator<Item = Member> + '_ {
        (0..).map_while(|i| self.members.borrow().get(i).copied())
    }

    fn alive<'a>(&'a self, host: &'a Host) -> impl Iterator<Item = Who> + 'a {
        self.all().map(|m| m.who).filter(|&who| host.is_alive(who))
    }

    /// `squad_alife_count`: one alone is no squad.
    pub(super) fn count(&self, host: &Host) -> u32 {
        if self.shown.leader.get().is_null() {
            return 0;
        }
        let alive = self.alive(host).count() as u32;
        if alive < 2 {
            0
        } else {
            alive
        }
    }

    /// `get_count`: how many are after somebody near this one
    pub(super) fn near(&self, who: Who, radius: f32, host: &Host) -> u32 {
        let is_near = |m: &Member| {
            if m.goal.who.is_null() || m.goal.who == who {
                return false;
            }
            let target = host.look(m.goal.who);
            target.is_alive != 0 && target.place.distance_to(host.look(who).place) < radius
        };
        self.all().filter(is_near).count() as u32
    }

    /// `set_squad_index`: gives those who live numbers from 1, the nearest one first, and the enemy if they
    /// are to take it.
    pub(super) fn rank(&self, enemy: Who, take_it: bool, host: &Host) {
        let alive: Vec<Who> = self.alive(host).collect();
        if alive.is_empty() {
            return;
        }
        let sorted = farthest_first(&host.places(&alive), host.look(enemy).place);
        let nearest_first = || sorted.iter().rev().map(|place| alive[place.member as usize]);
        for (i, who) in nearest_first().enumerate() {
            host.set_number(who, i as u32 + 1);
        }
        if take_it {
            nearest_first().for_each(|who| host.set_enemy(who, enemy));
        }
    }

    /// `UpdateGoal`
    pub(super) fn is_up_to(&self, who: Who, goal: Goal) {
        self.with(who, |m| m.goal = goal);
    }

    pub(super) fn is_locked_cover(&self, node: u32) -> bool {
        self.covers.borrow().contains(&node)
    }

    // ---- what the states of its members ask and do

    /// The kind of the order that one without a squad has
    pub(super) const NOTHING_TO_DO: u32 = order::NONE;

    pub(super) fn leader(&self) -> Who {
        self.shown.leader.get()
    }

    pub(super) fn set_leader(&self, who: Who) {
        self.shown.leader.set(who);
    }

    /// `GetCommand`
    pub(super) fn order_of(&self, who: Who) -> Order {
        self.with(who, |m| m.order).unwrap_or(NO_ORDER)
    }

    pub(super) fn attacks(&self, who: Who, enemy: Who) {
        self.with(who, |m| m.goal = Goal { kind: goal::ATTACK_ENEMY, who: enemy, ..NO_GOAL });
    }

    /// `enemy`: it may still have one.
    pub(super) fn rests(&self, who: Who, enemy: Who) {
        self.with(who, |m| m.goal = Goal { kind: goal::REST, who: enemy, ..NO_GOAL });
    }

    pub(super) fn is_home_in_danger(&self, now: u32) -> bool {
        now < self.shown.danger_end.get()
    }

    pub(super) fn warn_home(&self, now: u32) {
        self.shown.danger_end.set(now.wrapping_add(8000));
    }

    pub(super) fn lock_cover(&self, node: u32, lock: bool) {
        if lock {
            self.covers.borrow_mut().push(node);
        } else {
            unlock(&self.covers, node);
        }
    }

    pub(super) fn lock_corpse(&self, who: Who, lock: bool) {
        if lock {
            self.corpses.borrow_mut().push(who);
        } else {
            unlock(&self.corpses, who);
        }
    }

    pub(super) fn is_locked_corpse(&self, who: Who) -> bool {
        self.corpses.borrow().contains(&who)
    }

    /// `CMonsterSquadManager::update`: the leader thinks for all.
    pub(super) fn think(&self, who: Who, host: &Host) {
        if self.count(host) != 0 && self.shown.leader.get() == who {
            self.update(host);
        }
    }

    /// `UpdateSquadCommands`
    pub(super) fn update(&self, host: &Host) {
        for Member { who, goal, .. } in self.all() {
            let is_lost = goal.who.is_null() || host.look(goal.who).is_gone != 0;
            self.with(who, |m| {
                m.order.kind = order::NONE;
                if is_lost {
                    m.goal.kind = goal::NONE;
                }
            });
        }
        self.attack(host);
        self.idle(host);
    }

    /// `ProcessAttack`: those with the same enemy attack it from all sides.
    fn attack(&self, host: &Host) {
        let mut groups: Vec<(Who, Vec<Who>)> = Vec::new();
        // Those who are the first with their enemy. They are in every group that begins later, too.
        let mut first = Vec::new();
        for m in self.all().filter(|m| m.goal.kind == goal::ATTACK_ENEMY) {
            if let Some((_, group)) = groups.iter_mut().find(|(enemy, _)| *enemy == m.goal.who) {
                group.push(m.who);
            } else {
                first.push(m.who);
                groups.push((m.goal.who, first.clone()));
            }
        }
        // By address, as the map of C++ had them: of those in several groups, the last one counts.
        groups.sort_unstable_by_key(|(enemy, _)| *enemy);
        for (enemy, group) in groups {
            for line in surround(&host.places(&group), host.look(enemy).place) {
                let order = Order { kind: order::ATTACK, who: enemy, dir: line.at, ..NO_ORDER };
                self.tell(group[line.member as usize], order);
            }
        }
    }

    /// `ProcessIdle`: those with nothing to do do what the leader does.
    fn idle(&self, host: &Host) {
        let leader = self.shown.leader.get();
        let Some(goal) = self.with(leader, |m| m.goal.kind) else { return };
        if !matches!(goal, goal::REST | goal::WALK_GRAPH) {
            return;
        }
        let is_idle = |m: &&Member| matches!(m.goal.kind, goal::REST | goal::WALK_GRAPH) && m.who != leader;
        let idle: Vec<Who> = self.members.borrow().iter().filter(is_idle).map(|m| m.who).collect();
        let head = host.look_at_leader(leader);
        if goal == goal::REST {
            for who in idle {
                self.tell(who, Order { kind: order::REST, place: head.at.place, node: head.node, ..NO_ORDER });
            }
            return;
        }
        for place in follow(&host.places(&idle), &host.scatter(idle.len()), &head.at) {
            let order = Order { kind: order::FOLLOW, who: leader, place: place.at, dir: head.at.dir, node: 0 };
            self.tell(idle[place.member as usize], order);
        }
    }

    /// `remove_links`: somebody is gone.
    pub(super) fn forget(&self, who: Who) {
        for m in self.members.borrow_mut().iter_mut() {
            if m.goal.who == who {
                m.goal = Goal { who: null(), kind: goal::NONE, ..m.goal };
            }
            if m.order.who == who {
                m.order = Order { who: null(), kind: order::NONE, ..m.order };
            }
        }
    }

    /// `grouping::calc_acceleration` of `steering_behaviour.cpp`: which way the others push this one, if they are
    /// nearer than `range`. The nearer the stronger, but not below a metre.
    pub(super) fn push(&self, who: Who, place: Vec3, strength: f32, range: f32, host: &Host) -> Vec3 {
        let others: Vec<Who> = self.members.borrow().iter().map(|m| m.who).filter(|&other| other != who).collect();
        others.into_iter().fold(Vec3::ZERO, |sum, other| {
            let offset = place.sub(host.look(other).place);
            let distance = offset.magnitude();
            if distance < range {
                let away = if distance > 0.0001 { offset.mul(1.0 / distance) } else { anywhere().normalize() };
                let r = if distance < 1.0 { distance } else { 1.0 };
                // Not a number for two in the very same place, as it was in C++ (its third factor was zero)
                sum.add(away.mul(strength / r + 0.0 / (r * r)))
            } else {
                sum
            }
        })
    }
}

/// `CMonsterSquadManager`: all squads, by team, squad and group. They stay where they are until the end:
/// mutants keep pointers to them.
#[derive(Default)]
pub struct Squads(pub(super) RefCell<HashMap<[u8; 3], Box<Squad>>>);

// ---- C interface: src/xrGame/ai/monsters/ai_monster_squad.cpp ----------------------------

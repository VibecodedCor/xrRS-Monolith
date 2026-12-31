//! Who belongs together on a level: teams of squads of groups. A group knows its members and its leader, what its members share of what they
//! see, and, if there are stalkers in it, what they do together ([`Squad`]). Takes the place of `CSeniorityHierarchyHolder`,
//! `CTeamHierarchyHolder`, `CSquadHierarchyHolder`, `CGroupHierarchyHolder` and `CAgentManager` in `src/xrGame`. The rules of who leads are in
//! [`rules::groups`](crate::rules::groups).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub mod choices;
pub mod ffi;
pub mod ratings;

use crate::alive::Being;
use crate::condition::Condition;
use crate::engine_device::data;
use crate::common_npc::Npc;
use crate::npc_memory::mind::{Mind, Shared, World};
use crate::npc_memory::Fields;
use crate::object::{Kind, Object};
use crate::rules::groups::{self, Ask};
use crate::rules::world::Decision;
use crate::rules::Game;
use crate::mutants::beast::Beast;
use crate::player::Player;
use crate::stalkers::fighter::Setting;
use crate::stalkers::parts::Parts;
use crate::stalkers::squads::{self, Squad};
use crate::stalkers::world::thrower_of;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::*};

/// Is this entity alive?
pub(crate) fn is_alive(who: Object) -> bool {
    condition(who).health > 0.0
}

/// Of an entity
pub(crate) fn condition<'a>(who: Object) -> &'a mut Condition {
    // SAFETY: an entity has one as long as it is there. Nobody holds it while others are asked.
    unsafe { &mut *who.as_living().condition }
}

pub(crate) fn being<'a>(who: Object) -> &'a Being {
    // SAFETY: as above
    unsafe { &*being_at(who) }
}

/// The same, to change it
pub(crate) fn being_at(who: Object) -> *mut Being {
    // SAFETY: as above
    unsafe { who.as_living().being }
}

/// What an NPC or the player knows. Nobody else has one
pub(crate) fn mind<'a>(who: Object) -> Option<&'a Mind> {
    // SAFETY: it stays as long as he is there.
    match Npc::of(who) {
        Some(npc) => unsafe { npc.mind.as_ref() },
        None => Player::of(who).map(|player| player.mind()),
    }
}

/// What a monster or a stalker knows
fn mind_of<'a>(who: Object) -> &'a Mind {
    mind(who).expect("every NPC knows something")
}

/// Is it a stalker who lies on the ground?
pub(crate) fn is_wounded(who: Object) -> bool {
    Parts::of(who).is_some_and(|him| him.fighter.get(Setting::IsWounded) != 0)
}

/// Is it a mutant that hides?
pub(crate) fn is_hidden(who: Object) -> bool {
    // SAFETY: it is there.
    unsafe { who.whole::<Beast>().is_some_and(|beast| !(*beast).is_seen()) }
}

fn now() -> u32 {
    // SAFETY: the engine has it from the start.
    unsafe { (*data()).time.global_ms }
}

/// Makes what is not there yet. There are none until somebody asks for them.
fn made<T>(place: &AtomicPtr<T>, new: impl FnOnce() -> T) -> &T {
    let mut at = place.load(Acquire);
    if at.is_null() {
        let new = Box::into_raw(Box::new(new()));
        at = match place.compare_exchange(null_mut(), new, AcqRel, Acquire) {
            Ok(_) => new,
            Err(others) => {
                // SAFETY: nobody else has seen it.
                drop(unsafe { Box::from_raw(new) });
                others
            }
        };
    }
    // SAFETY: it stays until the level ends.
    unsafe { &*at }
}

fn none<T, const N: usize>() -> [AtomicPtr<T>; N] {
    [const { AtomicPtr::new(null_mut()) }; N]
}

fn drop_all<T>(all: &mut [AtomicPtr<T>]) {
    for one in all {
        let at = core::mem::replace(one.get_mut(), null_mut());
        if !at.is_null() {
            // SAFETY: `made` has made it, and its owner goes.
            drop(unsafe { Box::from_raw(at) });
        }
    }
}

/// A number that a config has wrong goes to one of those that there are.
fn at<T>(all: &[T], i: i32) -> &T {
    &all[i as u32 as usize % all.len()]
}

struct Team {
    squads: [AtomicPtr<Groups>; 256],
}

impl Drop for Team {
    fn drop(&mut self) {
        drop_all(&mut self.squads);
    }
}

/// `CSquadHierarchyHolder`
struct Groups {
    leader: AtomicPtr<c_void>,
    groups: [AtomicPtr<Crew>; 32],
}

impl Drop for Groups {
    fn drop(&mut self) {
        drop_all(&mut self.groups);
    }
}

static TEAMS: [AtomicPtr<Team>; 64] = [const { AtomicPtr::new(null_mut()) }; 64];

/// The level ends, and everybody on it has gone.
fn end() {
    for team in &TEAMS {
        let at = team.swap(null_mut(), AcqRel);
        if !at.is_null() {
            // SAFETY: as in `drop_all`. Those who asked for groups are gone.
            drop(unsafe { Box::from_raw(at) });
        }
    }
}

/// `CGroupHierarchyHolder`. C++ sees what is before `who`.
#[repr(C)]
pub struct Crew {
    last: UnsafeCell<Decision>,
    /// Of rats: how many are awake, and how many live
    active: UnsafeCell<u32>,
    alive: UnsafeCell<u32>,
    who: UnsafeCell<Who>,
}

struct Who {
    leader: Option<Object>,
    members: Vec<Object>,
    /// What they share of what they know. There while there are members
    shared: *mut Shared,
    /// What the stalkers do together. There while there are any
    stalkers: *mut Squad,
}

/// Where somebody belongs: team, squad and group
pub type Place = [i32; 3];

fn groups<'a>([team, squad, _]: Place) -> &'a Groups {
    let team = made(at(&TEAMS, team), || Team { squads: none() });
    made(at(&team.squads, squad), || Groups { leader: AtomicPtr::new(null_mut()), groups: none() })
}

pub fn crew<'a>(place: Place) -> &'a Crew {
    made(at(&groups(place).groups, place[2]), || Crew {
        last: UnsafeCell::new(Decision { time: 0, action: 0 }),
        active: UnsafeCell::new(0),
        alive: UnsafeCell::new(0),
        who: UnsafeCell::new(Who { leader: None, members: Vec::new(), shared: null_mut(), stalkers: null_mut() }),
    })
}

/// The group of somebody
pub(crate) fn crew_of<'a>(who: Object) -> &'a Crew {
    let being = being(who);
    crew([being.team, being.squad, being.group])
}

/// Joins his group on the level
pub fn join(him: Object, place: Place) {
    groups::join(Game(&|what, _, _| crew(place).answer(groups(place), what, him)));
}

/// Leaves it, because he dies, goes or changes sides
pub fn leave(him: Object, place: Place) {
    groups::leave(Game(&|what, _, _| crew(place).answer(groups(place), what, him)));
}

/// One more is alive in the group: he has come into the world.
pub fn count_in(place: Place) {
    // SAFETY: only the main thread counts.
    unsafe { *crew(place).alive.get() += 1 }
}

impl Groups {
    fn leader(&self) -> Option<Object> {
        Object::new(self.leader.load(Relaxed))
    }

    fn lead(&self, him: Option<Object>) {
        self.leader.store(him.map_or(null_mut(), Object::address), Relaxed);
    }

    fn find_leader(&self) {
        // SAFETY: as in `made`
        let crew = |i: u32| unsafe { self.groups[i as usize].load(Acquire).as_ref() };
        let leader = |i| crew(i).and_then(|crew| crew.who().leader);
        groups::find_squad_leader(Game(&|what, i, _| {
            match what {
                Ask::NobodyLeadsSquad => self.lead(None),
                Ask::GroupCount => return self.groups.len() as u32,
                Ask::HasGroupLeader => return leader(i).is_some().into(),
                Ask::GroupLeadsSquad => self.lead(leader(i)),
                _ => {}
            }
            0
        }));
    }
}

impl Crew {
    /// Only for as long as nobody is asked
    #[allow(clippy::mut_from_ref)]
    fn who(&self) -> &mut Who {
        // SAFETY: only the main thread changes it, and nobody holds it while something else is asked.
        unsafe { &mut *self.who.get() }
    }

    pub fn members(&self) -> &[Object] {
        &self.who().members
    }

    /// Null if there is no stalker in it
    pub fn stalkers(&self) -> *const Squad {
        self.who().stalkers
    }

    fn find_leader(&self) {
        groups::find_leader(Game(&|what, i, _| {
            match what {
                Ask::NobodyLeads => self.who().leader = None,
                Ask::MemberCount => return self.members().len() as u32,
                Ask::IsMemberAlive => return is_alive(self.members()[i as usize]).into(),
                Ask::MemberLeads => self.who().leader = Some(self.members()[i as usize]),
                _ => {}
            }
            0
        }));
    }

    fn answer(&self, groups: &Groups, what: Ask, him: Object) -> u32 {
        let stalkers = || unsafe { self.who().stalkers.as_ref() };
        let is_him = |leader: Option<Object>| leader.is_some_and(|leader| leader.id() == him.id());
        let share = |shared: *const Shared| mind_of(him).join(shared);
        match what {
            Ask::IsEmpty => return self.members().is_empty().into(),
            Ask::MakeLists => self.who().shared = Box::into_raw(Box::new(Shared::new(*Fields::of_game()))),
            Ask::DropLists => {
                let shared = core::mem::replace(&mut self.who().shared, null_mut());
                if !shared.is_null() {
                    // SAFETY: `MakeLists` has made it, and the last member goes.
                    drop(unsafe { Box::from_raw(shared) });
                }
            }
            Ask::AddHim => self.who().members.push(him),
            Ask::RemoveHim => {
                let members = &mut self.who().members;
                if let Some(at) = members.iter().position(|&member| member == him) {
                    members.remove(at);
                }
            }
            Ask::HasLeader => return self.who().leader.is_some().into(),
            Ask::IsLeader => return is_him(self.who().leader).into(),
            Ask::IsAlive => return is_alive(him).into(),
            Ask::Leads => self.who().leader = Some(him),
            Ask::FindLeader => self.find_leader(),

            Ask::HasSquadLeader => return groups.leader().is_some().into(),
            Ask::IsSquadLeader => return is_him(groups.leader()).into(),
            Ask::LeadsSquad => groups.lead(Some(him)),
            Ask::LeaderLeadsSquad => groups.lead(self.who().leader),
            Ask::FindSquadLeader => groups.find_leader(),

            Ask::HasManager => return stalkers().is_some().into(),
            Ask::IsStalker => return him.is(Kind::Stalker).into(),
            Ask::MakeManager => self.who().stalkers = Squad::begin(self.who().shared),
            // SAFETY: `MakeManager` has made it, and it is empty.
            Ask::DropManager => unsafe { Squad::end(core::mem::replace(&mut self.who().stalkers, null_mut())) },
            Ask::AddToManager => {
                if let Some(stalkers) = stalkers().filter(|_| him.is(Kind::Stalker) && is_alive(him)) {
                    with(|w| stalkers.add(him.address(), mind_of(him), w));
                }
            }
            Ask::RemoveFromManager => {
                if let Some(stalkers) = stalkers().filter(|_| him.is(Kind::Stalker)) {
                    stalkers.remove(him.address());
                }
            }
            Ask::IsManagerEmpty => return stalkers().is_none_or(|stalkers| stalkers.member_count() == 0).into(),
            Ask::HasSenses => return him.is(Kind::CustomMonster).into(),
            Ask::ShareLists => share(self.who().shared),
            Ask::UnshareLists => share(null()),
            _ => {}
        }
        0
    }
}

/// Something that stalkers do together, with the game that they are in
fn with<T>(work: impl FnOnce(squads::World) -> T) -> T {
    let game = own_host();
    // SAFETY: it answers all questions, and lives until the end.
    work(unsafe { squads::World::new(&game) })
}

/// The game for [`squads`]
pub(crate) fn own_host() -> squads::CHost {
    squads::CHost::new(ask, now())
}

unsafe extern "C" fn ask(_: *mut c_void, address: squads::Address, what: squads::Ask, a: u64) -> u64 {
    use squads::Ask;
    let object = Object::new(address).expect("squads ask about something");
    match what {
        Ask::Id => object.id().into(),
        Ask::Place => &raw const (*object.form()).place.c as u64,
        Ask::IsAlive => is_alive(object).into(),
        Ask::NextEnemy => {
            let him = mind_of(object);
            him.next_enemy(&mut *(a as *mut u32), World::of(him)) as u64
        }
        Ask::MakeKnown => {
            let him = mind_of(object);
            him.be_told_by(him, a as usize, World::of(him));
            0
        }
        Ask::EnemyWins | Ask::MemberWins => ratings::chance_to_win(object, Object::new(a as *mut c_void)).to_bits().into(),
        Ask::IsWounded => is_wounded(object).into(),
        Ask::IsHidden => is_hidden(object).into(),
        Ask::Holder if crate::items::missile::grenade(object).is_some() => thrower_of(object).into(),
        Ask::Holder => u64::MAX,
        _ => {
            let him = Parts::of(object).expect("only stalkers are in it");
            match what {
                Ask::BeginAvoiding | Ask::StopAvoiding => {
                    let &squads::Danger { place, radius } = &*(a as *const squads::Danger);
                    if matches!(what, Ask::BeginAvoiding) { him.fear_place(place, radius) } else { him.trust_place(place, radius) }
                    0
                }
                Ask::LoseCover => {
                    him.fighter.doubt_cover();
                    0
                }
                Ask::IsTalking => him.is_talking().into(),
                _ => 0,
            }
        }
    }
}

/// The record of a `CSE_ALifeObject`
///
/// # Safety
/// It is one.
pub unsafe fn record_of(object: *mut c_void) -> *mut crate::entities::fields::AbstractFields {
    object.cast()
}

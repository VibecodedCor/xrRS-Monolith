//! What a squad of stalkers does together: `CAgentManager` with its managers of members, enemies, corpses, grenades and
//! dangerous places, and its planner. The rules are in [`rules::squad`](crate::rules::squad). What is here keeps who
//! belongs to it, who fights, who takes which enemy and cover, and what each has to react to. What the members know of
//! others is in [`npc_memory`](crate::npc_memory).
//!
//! A member is a bit in a mask, by its place in the squad. Nothing is borrowed while the game is asked: scripts may
//! change the squad then.

use super::plans::Object;
pub(crate) use super::plans::Object as Address;
use crate::math::Vec3;
use crate::npc_memory::mind::{peek, Mind, Shared};
use crate::npc_memory::{recall_previous, NO_ID};
use crate::rules::plans::{operators, GroupAct, GroupProperty, Plan};
use crate::rules::squad::{self, DangerPlace, Finisher, Post, Thing, Witness};
use crate::rules::{dangers, groups, voices, Game};
use crate::stop::{if_thrown, until_thrown};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::{null, null_mut};

/// What the game is asked, or has to do. Every question is about an object, most of them about a member.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    /// Its number.
    Id,
    /// The address of where it is, which is good as long as the object is there.
    Place,
    /// The next enemy that he has seen. The answer is null after the last one. `a`: where to go on in what he has seen
    NextEnemy,
    /// Is this enemy a stalker who lies on the ground?
    IsWounded,
    /// How likely the enemy is to win against `a`, a member. The bits of a float.
    EnemyWins,
    /// How likely he is to win against `a`.
    MemberWins,
    /// Is it a mutant that hides?
    IsHidden,
    /// Asked about an enemy that he was given
    IsAlive,
    /// He gets to know the enemy `a`.
    MakeKnown,
    /// (member, [`Danger`]) A place that he has to avoid is new, or safe again.
    BeginAvoiding,
    StopAvoiding,
    /// Somebody else has taken his cover.
    LoseCover,
    /// The number of who holds a grenade, or -1 if it is something else that explodes.
    Holder,
    IsTalking,
}

/// The game, for one call.
#[repr(C)]
pub struct CHost {
    ctx: *mut c_void,
    ask: unsafe extern "C" fn(ctx: *mut c_void, object: Object, what: Ask, a: u64) -> u64,
    /// `Device.dwTimeGlobal`
    now: u32,
    /// Something was thrown, and nothing more is to be asked.
    thrown: Cell<i32>,
}

impl CHost {
    pub(crate) fn new(ask: unsafe extern "C" fn(*mut c_void, Object, Ask, u64) -> u64, now: u32) -> Self {
        CHost { ctx: null_mut(), ask, now, thrown: Cell::new(0) }
    }
}

#[derive(Clone, Copy)]
pub struct World<'a>(&'a CHost);

impl World<'_> {
    /// # Safety
    /// The host answers every question.
    pub unsafe fn new(host: *const CHost) -> Self {
        World(&*host)
    }

    fn ask(self, object: Object, what: Ask, a: u64) -> u64 {
        // SAFETY: as promised to new()
        let answer = unsafe { (self.0.ask)(self.0.ctx, object, what, a) };
        if_thrown(self.0.thrown.get() != 0);
        answer
    }

    fn is(self, object: Object, what: Ask) -> bool {
        self.ask(object, what, 0) != 0
    }

    fn about(self, object: Object, what: Ask, other: Object) -> u64 {
        self.ask(object, what, other as u64)
    }

    fn being(self, object: Object) -> Being {
        Being { object, id: self.ask(object, Ask::Id, 0) as u16, place: Place(self.ask(object, Ask::Place, 0) as *const Vec3) }
    }
}

/// Where the engine keeps the position of something.
#[derive(Clone, Copy)]
struct Place(*const Vec3);

impl Place {
    fn get(self) -> Vec3 {
        // SAFETY: the game says when an object goes (`remove_links`), and covers stay as long as the level. As in the
        // C++, the enemies in the list are only looked at right after it was made.
        unsafe { self.0.read_unaligned() }
    }
}

/// An object, and what never changes about it.
#[derive(Clone, Copy)]
struct Being {
    object: Object,
    id: u16,
    place: Place,
}

#[derive(Clone, Copy)]
struct Cover {
    point: Object,
    place: Place,
}

/// What a member has to react to: `CMemberDeathReaction` or `CGrenadeReaction`
#[derive(Clone, Copy)]
struct Reaction {
    to: Being,
    since: u32,
}

/// `CMemberOrder`
struct Member {
    who: Being,
    /// What he knows, or null: nothing
    mind: *const Mind,
    cover: Option<Cover>,
    /// How likely he is to win against the enemy he takes, 1 as long as he has none.
    chance: f32,
    is_done: bool,
    /// Its place in the list
    enemy: u32,
    is_in_detour: bool,
    corpse: Option<Reaction>,
    grenade: Option<Reaction>,
}

impl Member {
    fn reaction(&mut self, to: Sort) -> &mut Option<Reaction> {
        match to {
            Sort::Corpse => &mut self.corpse,
            Sort::Grenade => &mut self.grenade,
        }
    }
}

/// What a member can react to.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    Corpse,
    Grenade,
}

/// `CMemberEnemy`
#[derive(Clone, Copy)]
struct Enemy {
    who: Being,
    known_by: u64,
    taken_by: u64,
    /// How likely it is to win.
    chance: f32,
    /// Where the squad last knew it before now
    place: Vec3,
}

/// Who finishes a wounded enemy, `WOUNDED_ENEMY`.
#[derive(Clone, Copy)]
struct Finish {
    enemy: Object,
    member: u16,
    is_done: bool,
}

/// `CDangerLocation`
#[derive(Clone, Copy)]
struct Avoided {
    place: Place,
    /// The number of the object there, unless it is a cover.
    object: Option<u16>,
    since: u32,
    lasts: u32,
    radius: f32,
    by: u64,
}

/// What a member has to know of a place to avoid.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Danger {
    pub(crate) place: Vec3,
    pub(crate) radius: f32,
}

impl Avoided {
    fn danger(&self) -> Danger {
        Danger { place: self.place.get(), radius: self.radius }
    }
}

#[derive(Default)]
struct Inner {
    members: Vec<Member>,
    /// `m_combat_mask`: who fights.
    in_fight: u64,
    /// `m_combat_members`: they as places in the squad, as of when somebody asked last.
    fighters: Vec<usize>,
    /// Has nothing changed since?
    are_fighters_known: bool,
    last_throw: u32,
    throw_pause: u32,
    enemies: Vec<Enemy>,
    finishers: Vec<Finish>,
    only_wounded: bool,
    corpses: Vec<Reaction>,
    grenades: Vec<Reaction>,
    /// `m_explosives_to_remove`: the numbers of grenades that somebody has reported.
    reported: Vec<u16>,
    avoided: Vec<Avoided>,
}

fn bit(i: usize) -> u64 {
    1u64.wrapping_shl(i as u32)
}

impl Inner {
    /// `mask`. Who does not belong to the squad gets the bit of the next one to come.
    fn mask(&self, member: Object) -> u64 {
        bit(self.members.iter().position(|m| m.who.object == member).unwrap_or(self.members.len()))
    }

    fn member(&mut self, member: Object) -> Option<&mut Member> {
        self.members.iter_mut().find(|m| m.who.object == member)
    }

    /// The members and their covers. More do not fit into a mask.
    fn posts(&self, but: Option<Object>) -> impl Iterator<Item = Post> + '_ {
        let me = but.and_then(|me| self.members.iter().find(|m| m.who.object == me)).map(|m| m.who.id);
        self.members.iter().take(64).enumerate().map(move |(i, m)| Post {
            position: m.who.place.get(),
            cover: m.cover.map(|cover| cover.place.get()),
            in_combat: self.in_fight & bit(i) != 0,
            is_self: me == Some(m.who.id),
        })
    }

    /// `register_in_combat`, `unregister_in_combat`
    fn set_fighting(&mut self, member: Object, fights: bool) {
        let mask = self.mask(member);
        let after = if fights { self.in_fight | mask } else { self.in_fight & !mask };
        self.are_fighters_known &= after == self.in_fight;
        self.in_fight = after;
    }

    fn things(&mut self, sort: Sort) -> &mut Vec<Reaction> {
        match sort {
            Sort::Corpse => &mut self.corpses,
            Sort::Grenade => &mut self.grenades,
        }
    }

    /// For the rules, which name an enemy by its place in the list as it is now.
    fn table(&self) -> (Vec<squad::Enemy>, Vec<squad::Member>) {
        let everybody = bit(self.members.len()).wrapping_sub(1);
        let enemies = self.enemies.iter().enumerate().map(|(i, enemy)| squad::Enemy {
            known_by: enemy.known_by & everybody,
            taken_by: enemy.taken_by & everybody,
            position: enemy.who.place.get(),
            chance: enemy.chance,
            who: i as u32,
            is_wounded: false,
        });
        let members = self.members.iter().enumerate().map(|(i, member)| squad::Member {
            position: member.who.place.get(),
            chance: member.chance,
            enemy: member.enemy,
            is_done: member.is_done,
            in_combat: self.in_fight & bit(i) != 0,
        });
        (enemies.collect(), members.collect())
    }

    fn take_over(&mut self, enemies: &[squad::Enemy], members: &[squad::Member]) {
        let before = core::mem::take(&mut self.enemies);
        self.enemies.extend(enemies.iter().filter_map(|enemy| {
            before.get(enemy.who as usize).map(|&was| Enemy { taken_by: enemy.taken_by, chance: enemy.chance, ..was })
        }));
        for (member, now) in self.members.iter_mut().zip(members) {
            (member.chance, member.enemy, member.is_done) = (now.chance, now.enemy, now.is_done);
        }
    }

    fn enemy_place(&self, enemy: Object) -> Option<usize> {
        self.enemies.iter().position(|e| e.who.object == enemy)
    }
}

/// `CAgentManager`
pub struct Squad {
    /// What the members know, which belongs to the group and stays longer than this. Null for those of some rigs
    memory: *const Shared,
    inner: RefCell<Inner>,
    last_update: Cell<u32>,
    act: Cell<Option<GroupAct>>,
}

/// So often a squad thinks.
const PAUSE: u32 = 1000;
/// `GRENADE_RADIUS`, `AFTER_GRENADE_DESTROYED_INTERVAL`
const GRENADE_RADIUS: f32 = 10.0;
const AFTER_GRENADE: u32 = 1000;

/// What [`himself`](super::himself) and C++ ask without the game
impl Squad {
    pub(super) fn enemy_count(&self) -> u32 {
        self.look(|s| s.enemies.len() as u32)
    }

    pub(crate) fn member_count(&self) -> u32 {
        self.look(|s| s.members.len() as u32)
    }

    /// The id of the one at this place in the squad
    pub(super) fn member_id(&self, at: u32) -> Option<u16> {
        self.look(|s| s.members.get(at as usize).map(|m| m.who.id))
    }

    /// `throw_time_interval`: for so long nobody of them throws a grenade after another
    pub(crate) fn throw_pause(&self) -> u32 {
        self.look(|s| s.throw_pause)
    }

    pub(crate) fn set_throw_pause(&self, pause: u32) {
        self.change(|s| s.throw_pause = pause)
    }

    pub(crate) fn set_fighting(&self, member: Object, fights: bool) {
        self.change(|s| s.set_fighting(member, fights));
    }

    pub(super) fn fighter_count(&self) -> u32 {
        self.fighters().len() as u32
    }

    /// The number of who finishes a wounded enemy, or -1.
    pub(super) fn finisher(&self, enemy: Object) -> u16 {
        self.look(|s| s.finishers.iter().find(|f| f.enemy == enemy).map_or(u16::MAX, |f| f.member))
    }

    pub(super) fn is_finished(&self, enemy: Object) -> bool {
        self.look(|s| s.finishers.iter().find(|f| f.enemy == enemy).is_some_and(|f| f.is_done))
    }

    pub(super) fn finish(&self, enemy: Object) {
        self.change(|s| s.finishers.iter_mut().find(|f| f.enemy == enemy).into_iter().for_each(|f| f.is_done = true));
    }

    pub(super) fn leave_cover(&self, member: Object) {
        self.change(|s| s.member(member).into_iter().for_each(|m| m.cover = None));
    }

    pub(super) fn cover_place(&self, member: Object) -> Option<Vec3> {
        self.look(|s| s.members.iter().find(|m| m.who.object == member).and_then(|m| m.cover)).map(|cover| cover.place.get())
    }

    pub(super) fn detour_count(&self) -> u32 {
        self.look(|s| s.members.iter().filter(|m| m.is_in_detour).count() as u32)
    }

    /// Less than half of the squad may go round the enemy at a time, or one.
    pub(super) fn can_detour(&self) -> bool {
        let count = self.detour_count();
        count == 0 || count < self.member_count() / 2
    }

    /// A new one, of those who share this. It stays longer than the squad.
    pub(crate) fn begin(memory: *const Shared) -> *mut Squad {
        let squad = Box::into_raw(Box::new(Squad::new(memory)));
        // SAFETY: whoever has members has what they share.
        if let Some(memory) = unsafe { memory.as_ref() } {
            memory.squad.set(squad);
        }
        squad
    }

    /// # Safety
    /// It is from `begin`, and nobody uses it any more.
    pub(crate) unsafe fn end(squad: *mut Squad) {
        if let Some(memory) = (*squad).memory() {
            memory.squad.set(null());
        }
        drop(Box::from_raw(squad));
    }

    pub(super) fn set_detour(&self, member: Object, is_in_detour: bool) {
        self.change(|s| s.member(member).into_iter().for_each(|m| m.is_in_detour = is_in_detour));
    }
}

impl Squad {
    fn new(memory: *const Shared) -> Self {
        let inner = Inner { are_fighters_known: true, ..Inner::default() };
        Squad { memory, inner: RefCell::new(inner), last_update: Cell::new(0), act: Cell::new(None) }
    }

    fn memory(&self) -> Option<&Shared> {
        // SAFETY: C++ promises that it stays, see `memory`.
        unsafe { self.memory.as_ref() }
    }

    fn mind(&self, member: Object) -> Option<&Mind> {
        let mind = self.look(|s| s.members.iter().find(|m| m.who.object == member).map(|m| m.mind))?;
        // SAFETY: a member leaves the squad before his mind goes.
        unsafe { mind.as_ref() }
    }

    /// `visible_now`. Everybody who does not belong to the squad has the bit of the next one to come.
    fn sees(&self, member: Object, object: Object, w: World) -> bool {
        let mask = self.mask(member);
        let is_in_view = self.mind(member).is_some_and(|mind| mind.remembers_in_view(object as usize, mask));
        is_in_view && !w.is(object, Ask::IsHidden)
    }

    /// What the mind of a member asks as well
    pub(crate) fn mask(&self, member: Object) -> u64 {
        self.look(|s| s.mask(member))
    }

    pub(crate) fn is_fighting(&self, member: Object) -> bool {
        self.look(|s| s.in_fight & s.mask(member) != 0)
    }

    fn change<R>(&self, change: impl FnOnce(&mut Inner) -> R) -> R {
        change(&mut self.inner.borrow_mut())
    }

    /// Other threads may do this as well: who sees whom also depends on the place in the squad.
    fn look<R>(&self, look: impl FnOnce(&Inner) -> R) -> R {
        look(peek(&self.inner))
    }

    // ---- members ----

    pub(crate) fn add(&self, member: Object, mind: *const Mind, w: World) {
        let who = w.being(member);
        self.change(|s| {
            s.members.push(Member {
                who,
                mind,
                cover: None,
                chance: 1.0,
                is_done: false,
                enemy: 0,
                is_in_detour: false,
                corpse: None,
                grenade: None,
            })
        });
    }

    pub(crate) fn remove(&self, member: Object) {
        let Some(at) = self.look(|s| s.members.iter().position(|m| m.who.object == member)) else { return };
        let gone = bit(at);
        self.change(|s| {
            s.in_fight &= !gone;
            s.are_fighters_known = false;
            s.fighters.clear();
        });
        if let Some(memory) = self.memory() {
            memory.change(|lists| lists.drop_member(gone));
        }
        self.change(|s| {
            let below = gone - 1;
            s.in_fight = s.in_fight >> 1 & !below | s.in_fight & below;
            if at < s.members.len() {
                s.members.remove(at);
            }
        });
    }

    /// `combat_members`
    fn fighters(&self) -> Vec<usize> {
        self.change(|s| {
            if !s.are_fighters_known {
                s.are_fighters_known = true;
                s.fighters = (0..s.members.len()).filter(|&i| s.in_fight & bit(i) != 0).collect();
            }
            s.fighters.clone()
        })
    }

    fn at(&self, i: usize) -> Option<Object> {
        self.look(|s| s.members.get(i).map(|m| m.who.object))
    }

    /// The members one after the other, while the game may change them.
    fn everybody(&self) -> impl Iterator<Item = Object> + '_ {
        (0..).map_while(|i| self.at(i))
    }

    /// `remove_links`: something will not be there any more.
    fn forget(&self, object: Object, id: u16, w: World) {
        self.change(|s| {
            s.corpses.retain(|corpse| corpse.to.id != id);
            s.finishers.retain(|finish| finish.enemy != object && finish.member != id);
            if let Some(at) = s.reported.iter().position(|&reported| reported == id) {
                s.reported.swap_remove(at);
            }
            if let Some(at) = s.grenades.iter().position(|grenade| grenade.to.id == id) {
                s.grenades.swap_remove(at);
            }
            s.avoided.retain(|avoided| avoided.object != Some(id));
        });
        for i in 0..self.look(|s| s.members.len()) {
            let Some(grenade) = self.look(|s| s.members.get(i).map(|m| m.grenade)) else { break };
            let is_gone = grenade.is_some_and(|grenade| {
                grenade.to.id == id || w.ask(grenade.to.object, Ask::Holder, 0) == id as u64
            });
            self.change(|s| {
                let Some(member) = s.members.get_mut(i) else { return };
                if is_gone {
                    member.grenade = None;
                }
                member.corpse = member.corpse.filter(|corpse| corpse.to.id != id);
            });
        }
    }

    // ---- enemies ----

    /// `distribute_enemies`
    /// With the real game
    pub(crate) fn share_enemies_now(&self) {
        // SAFETY: it answers all questions, and lives until the end.
        self.share_enemies(unsafe { World::new(&crate::crews::own_host()) })
    }

    fn share_enemies(&self, w: World) {
        if self.look(|s| s.in_fight) == 0 {
            return;
        }
        self.find_enemies(w);
        if self.look(|s| s.enemies.is_empty()) {
            return;
        }
        if self.look(|s| s.only_wounded) {
            self.share_wounded();
        } else {
            self.share_standing(w);
        }
        let enemies = self.look(|s| s.enemies.clone());
        for enemy in &enemies {
            for member in self.fighters().into_iter().filter_map(|i| self.at(i)) {
                w.about(member, Ask::MakeKnown, enemy.who.object);
            }
        }
        for enemy in &enemies {
            if let Some(memory) = self.memory() {
                memory.change(|lists| lists.tell(enemy.who.id, enemy.taken_by, &memory.fields));
            }
        }
    }

    /// `fill_enemies`
    fn find_enemies(&self, w: World) {
        self.change(|s| s.enemies.clear());
        for i in self.fighters() {
            let is_leaving = |member: Object| self.mind(member).is_some_and(|mind| mind.fields().is_destroyed(member as usize));
            let Some(member) = self.at(i).filter(|&member| !is_leaving(member)) else { continue };
            self.change(|s| s.member(member).into_iter().for_each(|m| m.chance = 1.0));
            let known_by = self.look(|s| s.mask(member));
            let mut from = 0u32;
            loop {
                let enemy = w.ask(member, Ask::NextEnemy, &raw mut from as u64) as Object;
                if enemy.is_null() {
                    break;
                }
                if let Some(at) = self.look(|s| s.enemy_place(enemy)) {
                    self.change(|s| s.enemies[at].known_by |= known_by);
                    continue;
                }
                let who = w.being(enemy);
                self.change(|s| s.enemies.push(Enemy { who, known_by, taken_by: 0, chance: 1.0, place: Vec3::default() }));
            }
        }
        if self.look(|s| s.enemies.is_empty()) {
            return;
        }
        self.change(|s| {
            let mut i = 0;
            while let Some(finish) = s.finishers.get(i) {
                if s.enemy_place(finish.enemy).is_some() {
                    i += 1;
                } else {
                    s.finishers.swap_remove(i);
                }
            }
        });
        let enemies = self.look(|s| s.enemies.clone());
        for (i, enemy) in enemies.iter().enumerate() {
            let last = |memory: &Shared| {
                memory.look(|s| recall_previous(&s.seen, &s.heard, &s.hits, enemy.who.id, 0, &memory.fields).copied())
            };
            let Some(last) = self.memory().and_then(last) else { continue };
            self.change(|s| s.enemies.get_mut(i).into_iter().for_each(|e| e.place = last.object_place.position));
        }
        let (mut enemies, members) = self.look(Inner::table);
        let known = self.known();
        for enemy in &mut enemies {
            enemy.is_wounded = w.is(known[enemy.who as usize].object, Ask::IsWounded);
        }
        let (left, only_wounded) = squad::leave_wounded(&mut enemies);
        self.change(|s| {
            s.take_over(&enemies[..left], &members);
            s.only_wounded = only_wounded;
        });
    }

    /// The enemies as the table for the rules knows them.
    fn known(&self) -> Vec<Being> {
        self.look(|s| s.enemies.iter().map(|enemy| enemy.who).collect())
    }

    /// Who takes which enemy that stands.
    fn share_standing(&self, w: World) {
        self.fighters(); // in case somebody asks for them later
        let (mut enemies, mut members) = self.look(Inner::table);
        let known = self.known();
        let squad: Vec<Object> = self.everybody().collect();
        let game = |what: squad::Ask, a: u32, b: u32| -> u32 {
            let (a, b) = (a as usize, b as usize);
            match what {
                squad::Ask::EnemyWins => w.about(known[a].object, Ask::EnemyWins, squad[b]) as u32,
                squad::Ask::MemberWins => w.about(squad[a], Ask::MemberWins, known[b].object) as u32,
                squad::Ask::Sees => self.sees(squad[a], known[b].object, w).into(),
                squad::Ask::WasHitBy => {
                    (self.mind(squad[a]).map_or(NO_ID, |mind| mind.shown.last_hit_by.get()) == known[b].id).into()
                }
                squad::Ask::SeesThing => 0,
            }
        };
        squad::share_enemies(&mut enemies, &mut members, Game(&game));
        self.change(|s| s.take_over(&enemies, &members));
    }

    /// `assign_wounded`
    fn share_wounded(&self) {
        self.change(|s| {
            let (mut enemies, members) = s.table();
            let place = |finish: &Finish| {
                let member = s.members.iter().position(|m| m.who.id == finish.member)?;
                Some(Finisher { enemy: s.enemy_place(finish.enemy)?, member })
            };
            let before: Vec<Finisher> = s.finishers.iter().filter_map(place).collect();
            let after = squad::share_wounded(&mut enemies, &members, &before);
            s.take_over(&enemies, &members);
            s.finishers = after
                .iter()
                .map(|f| Finish { enemy: s.enemies[f.enemy].who.object, member: s.members[f.member].who.id, is_done: false })
                .collect();
        });
    }

    /// Whether the squad has given him this enemy, if it has.
    pub(crate) fn is_taken(&self, enemy: Object, member: Object) -> Option<bool> {
        self.look(|s| s.enemy_place(enemy).map(|at| s.enemies[at].taken_by & s.mask(member) != 0))
    }

    // ---- corpses and grenades ----

    /// `register_corpse`
    fn add_corpse(&self, corpse: Object, w: World) {
        if self.look(|s| s.corpses.iter().any(|known| known.to.object == corpse)) {
            return;
        }
        let corpse = Reaction { to: w.being(corpse), since: w.0.now };
        self.change(|s| s.corpses.push(corpse));
    }

    /// `register_explosive`. `until`: when it explodes, or 0
    fn add_grenade(&self, grenade: Object, until: u32, w: World) {
        let (to, since) = (w.being(grenade), w.0.now);
        if self.look(|s| s.grenades.iter().any(|known| known.to.object == grenade) || s.reported.contains(&to.id)) {
            return;
        }
        self.change(|s| {
            s.reported.push(to.id);
            s.grenades.push(Reaction { to, since });
        });
        let lasts = until.saturating_sub(since).wrapping_add(AFTER_GRENADE);
        self.avoid(Avoided { place: to.place, object: Some(to.id), since, lasts, radius: GRENADE_RADIUS, by: u64::MAX }, w);
    }

    /// `react_on_member_death`, `react_on_explosives`: who has to react to what.
    fn react(&self, to: Sort, w: World) {
        let things = self.change(|s| s.things(to).clone());
        if things.is_empty() {
            return;
        }
        let fighters = self.fighters();
        let (squad, witnesses): (Vec<Object>, Vec<Witness>) = self.change(|s| {
            let fighter = |&i: &usize| {
                let member = &mut s.members[i];
                let is_busy = member.reaction(to).is_some();
                (member.who.object, Witness { position: member.who.place.get(), is_busy })
            };
            fighters.iter().map(fighter).unzip()
        });
        let mut table: Vec<Thing> = things.iter().map(|t| Thing { position: t.to.place.get(), member: None }).collect();
        let game = |_: squad::Ask, member: u32, thing: u32| -> u32 {
            self.sees(squad[member as usize], things[thing as usize].to.object, w).into()
        };
        squad::react(&mut table, &witnesses, Game(&game));
        self.change(|s| {
            for (thing, member) in things.iter().zip(&table).filter_map(|(thing, t)| Some((thing, t.member?))) {
                s.member(squad[member]).into_iter().for_each(|m| *m.reaction(to) = Some(*thing));
            }
            let mut taken = table.iter().map(|t| t.member.is_some());
            s.things(to).retain(|_| !taken.next().unwrap_or(false));
        });
    }

    // ---- places ----

    /// `CAgentLocationManager::add`
    fn avoid(&self, new: Avoided, w: World) {
        for (i, member) in self.everybody().enumerate() {
            if new.by & bit(i) != 0 {
                let danger = new.danger();
                w.ask(member, Ask::BeginAvoiding, &raw const danger as u64);
            }
        }
        self.change(|s| {
            let at = new.place.get();
            match s.avoided.iter_mut().find(|known| squad::is_known_place(at, known.place.get())) {
                None => s.avoided.push(new),
                Some(known) => {
                    known.since = new.since;
                    known.lasts = known.lasts.max(new.lasts);
                    if known.radius < new.radius {
                        known.radius = new.radius;
                    }
                }
            }
        });
    }

    /// `remove_old_danger_covers`. Where an object is stays dangerous until the object is gone.
    fn drop_old_dangers(&self, w: World) {
        let is_old = |a: &Avoided| a.object.is_none() && !dangers::is_place_dangerous(a.since, a.lasts, w.0.now);
        for old in self.look(|s| s.avoided.iter().filter(|a| is_old(a)).copied().collect::<Vec<_>>()) {
            for (_, member) in self.everybody().enumerate().filter(|(i, _)| old.by & bit(*i) != 0) {
                let danger = old.danger();
                w.ask(member, Ask::StopAvoiding, &raw const danger as u64);
            }
        }
        self.change(|s| s.avoided.retain(|a| !is_old(a)));
    }

    /// `danger`: what a cover is worth for him, from 0 to 1.
    pub(super) fn safety(&self, cover: Vec3, member: Object, now: u32) -> f32 {
        self.look(|s| {
            let mask = s.mask(member);
            let places = s.avoided.iter().filter(|a| a.by & mask != 0);
            let places = places.map(|a| DangerPlace { position: a.place.get(), time: a.since, interval: a.lasts, radius: a.radius });
            squad::safety(cover, places, now)
        })
    }

    /// `suitable`
    pub(super) fn is_cover_free(&self, position: Vec3, member: Object, cover: Vec3, minds_enemies: bool) -> bool {
        self.look(|s| {
            let enemies = s.enemies.iter().filter(|_| minds_enemies).map(|enemy| enemy.place);
            squad::is_cover_free(position, cover, s.posts(Some(member)), enemies)
        })
    }

    /// `make_suitable`: he takes a cover, or none, and whoever has one too near to it loses that.
    fn take_cover(&self, member: Object, cover: Option<Cover>, w: World) {
        let id = self.change(|s| {
            let member = s.member(member)?;
            member.cover = cover;
            Some(member.who.id)
        });
        let Some(cover) = cover else { return };
        for (i, other) in self.everybody().enumerate() {
            let theirs = self.look(|s| s.members.get(i).filter(|m| Some(m.who.id) != id).and_then(|m| m.cover));
            if theirs.is_some_and(|theirs| squad::is_cover_blocked(theirs.place.get(), cover.place.get())) {
                w.ask(other, Ask::LoseCover, 0);
                self.change(|s| s.members.get_mut(i).into_iter().for_each(|m| m.cover = None));
            }
        }
    }

    pub(super) fn can_throw(&self, at: Vec3, now: u32) -> bool {
        self.look(|s| now > s.last_throw.wrapping_add(s.throw_pause) && squad::is_safe_to_throw(at, s.posts(None)))
    }

    /// How many others are within one and a half metres.
    pub(super) fn teammates_near(&self, member: Object, at: Vec3) -> u32 {
        self.look(|s| s.posts(Some(member)).filter(|post| !post.is_self && post.position.distance_to_sqr(at) < 2.25).count() as u32)
    }

    /// `can_cry_noninfo_phrase`
    fn may_talk(&self, w: World) -> bool {
        let game = |what: voices::Ask, i: u32, _: u32| -> u32 {
            let i = i as usize;
            match what {
                voices::Ask::IsFighting => self.look(|s| s.in_fight & bit(i) != 0),
                _ => self.at(i).is_some_and(|member| w.is(member, Ask::IsTalking)),
            }
            .into()
        };
        voices::may_talk(self.look(|s| s.members.len()) as u32, Game(&game))
    }

    // ---- what they do together ----

    fn update(&self, w: World) {
        if !groups::is_due(self.last_update.get(), PAUSE, w.0.now) {
            return;
        }
        self.last_update.set(w.0.now);
        if let Some(memory) = self.memory() {
            memory.change(|lists| lists.share(self.look(|s| s.in_fight)));
        }
        self.drop_old_dangers(w);
        self.think(w);
    }

    fn is_so(&self, property: u32, w: World) -> bool {
        const ITEM: u32 = GroupProperty::Item as u32;
        const ENEMY: u32 = GroupProperty::Enemy as u32;
        const DANGER: u32 = GroupProperty::Danger as u32;
        let knows = |members: &[Object], is: &dyn Fn(&Mind) -> bool| members.iter().any(|&member| self.mind(member).is_some_and(is));
        match property {
            ITEM => knows(&self.everybody().collect::<Vec<_>>(), &|mind| mind.shown.item.get() != 0),
            ENEMY => knows(&self.fighters().into_iter().filter_map(|i| self.at(i)).collect::<Vec<_>>(), &|mind| {
                mind.fights(|given| w.is(given as Object, Ask::IsAlive)) != 0
            }),
            DANGER => knows(&self.everybody().collect::<Vec<_>>(), &|mind| !mind.shown.danger.get().is_null()),
            _ => false, // nobody gives orders
        }
    }

    /// `CAgentManagerPlanner`. For whatever they know there is exactly one thing to do, which is also where a search
    /// for the way to [`GroupProperty::Orders`] would begin. So nothing has to be searched.
    fn think(&self, w: World) {
        let possible = operators(Plan::Group).iter().find(|o| o.needs.iter().all(|&(property, value)| self.is_so(property, w) == value));
        let Some(act) = possible.and_then(|o| ACTS.into_iter().find(|&act| act as u32 == o.id)) else { return };
        let before = self.act.get();
        if before != Some(act) {
            if before == Some(GroupAct::NoOrders) {
                self.change(|s| s.corpses.clear());
            }
            self.act.set(Some(act));
            if matches!(act, GroupAct::KillEnemy | GroupAct::ReactOnDanger) {
                self.change(|s| s.avoided.clear());
            }
        }
        if act == GroupAct::KillEnemy {
            self.share_enemies(w);
        }
        if matches!(act, GroupAct::KillEnemy | GroupAct::ReactOnDanger) {
            self.react(Sort::Grenade, w);
            self.react(Sort::Corpse, w);
        }
    }
}

const ACTS: [GroupAct; 4] = [GroupAct::NoOrders, GroupAct::GatherItem, GroupAct::KillEnemy, GroupAct::ReactOnDanger];

pub(super) mod ffi {
    //! For `src/xrGame/agent_manager.cpp`, declared in `src/xrGame/xr_rs_stalker_squad.h`.
    use super::*;

    /// `memory`: what its members know, which knows the squad from now on
    ///
    /// # Safety
    /// Only for the rig `squad`, as is `xr_rs_stalker_squad_free`.
    #[cfg(not(windows))]
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_squad_new(memory: *const Shared) -> *mut Squad {
        Squad::begin(memory)
    }

    /// # Safety
    /// Nobody may use it any more.
    #[cfg(not(windows))]
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_squad_free(squad: *mut Squad) {
        Squad::end(squad)
    }

    /// With the game, until it throws. `host`: null for the real one
    unsafe fn play(host: *const CHost, work: impl FnOnce(World)) {
        match host.as_ref() {
            Some(host) => until_thrown(|| work(World::new(host))),
            None => work(World::new(&crate::crews::own_host())),
        }
    }

    /// Entries that only need the squad: it, and what the game passes, are good for the call.
    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($squad:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
            $(#[$doc])*
            /// # Safety
            /// The squad is from `xr_rs_stalker_squad_new`, and every pointer is good for the call.
            #[no_mangle]
            pub unsafe extern "C" fn $name($squad: &Squad $(, $arg: $type)*) $(-> $result)? $body
        )*};
    }

    entries! {
        fn xr_rs_stalker_squad_update(squad, host: *const CHost) {
            play(host, |w| squad.update(w))
        }
        /// `mind`: what he knows. He leaves the squad before it goes. Null in some rigs
        fn xr_rs_stalker_squad_add(squad, member: Object, mind: *const Mind, host: *const CHost) {
            play(host, |w| squad.add(member, mind, w))
        }
        fn xr_rs_stalker_squad_forget(squad, object: Object, id: u16, host: *const CHost) {
            play(host, |w| squad.forget(object, id, w))
        }
        fn xr_rs_stalker_squad_count(squad) -> u32 {
            squad.member_count()
        }
        fn xr_rs_stalker_squad_member(squad, i: u32) -> Object {
            squad.at(i as usize).unwrap_or(null_mut())
        }
        fn xr_rs_stalker_squad_mask(squad, member: Object) -> u64 {
            squad.mask(member)
        }

        fn xr_rs_stalker_squad_set_fighting(squad, member: Object, fights: i32) {
            squad.set_fighting(member, fights != 0)
        }
        fn xr_rs_stalker_squad_is_fighting(squad, member: Object) -> i32 {
            squad.is_fighting(member).into()
        }
        fn xr_rs_stalker_squad_fighter_count(squad) -> u32 {
            squad.fighter_count()
        }

        fn xr_rs_stalker_squad_share_enemies(squad, host: *const CHost) {
            play(host, |w| squad.share_enemies(w))
        }
        fn xr_rs_stalker_squad_enemy_count(squad) -> u32 {
            squad.enemy_count()
        }
        /// Did he get this enemy? -1: the squad does not know of it.
        fn xr_rs_stalker_squad_is_taken(squad, enemy: Object, member: Object) -> i32 {
            squad.is_taken(enemy, member).map_or(-1, i32::from)
        }
        /// The number of who finishes a wounded enemy, or -1.
        fn xr_rs_stalker_squad_finisher(squad, enemy: Object) -> u16 {
            squad.finisher(enemy)
        }
        fn xr_rs_stalker_squad_is_finished(squad, enemy: Object) -> i32 {
            squad.is_finished(enemy).into()
        }
        fn xr_rs_stalker_squad_finish(squad, enemy: Object) {
            squad.finish(enemy)
        }

        fn xr_rs_stalker_squad_add_corpse(squad, corpse: Object, host: *const CHost) {
            play(host, |w| squad.add_corpse(corpse, w))
        }
        fn xr_rs_stalker_squad_add_grenade(squad, grenade: Object, until: u32, host: *const CHost) {
            play(host, |w| squad.add_grenade(grenade, until, w))
        }
        /// What he has to react to and since when, or null.
        fn xr_rs_stalker_squad_reaction(squad, member: Object, to: Sort, since: *mut u32) -> Object {
            let reaction = squad.change(|s| s.member(member).and_then(|m| *m.reaction(to)));
            reaction.map_or(null_mut(), |reaction| {
                *since = reaction.since;
                reaction.to.object
            })
        }
        fn xr_rs_stalker_squad_has_reacted(squad, member: Object, to: Sort) {
            squad.change(|s| s.member(member).into_iter().for_each(|m| *m.reaction(to) = None))
        }

        /// `object`: what is there, or null if it is a cover. `place`: where the engine keeps its position
        fn xr_rs_stalker_squad_avoid(squad, object: Object, place: *const Vec3, lasts: u32, radius: f32, by: u64, host: *const CHost) {
            play(host, |w| {
                let object = (!object.is_null()).then(|| w.ask(object, Ask::Id, 0) as u16);
                squad.avoid(Avoided { place: Place(place), object, since: w.0.now, lasts, radius, by }, w)
            })
        }
        fn xr_rs_stalker_squad_safety(squad, cover: *const Vec3, member: Object, now: u32) -> f32 {
            squad.safety(cover.read_unaligned(), member, now)
        }
        fn xr_rs_stalker_squad_is_cover_free(squad, position: *const Vec3, member: Object, cover: *const Vec3, minds_enemies: i32) -> i32 {
            squad.is_cover_free(position.read_unaligned(), member, cover.read_unaligned(), minds_enemies != 0).into()
        }
        fn xr_rs_stalker_squad_cover(squad, member: Object) -> Object {
            squad.change(|s| s.member(member).and_then(|m| m.cover)).map_or(null_mut(), |cover| cover.point)
        }
        /// He has this cover now, or none. Nobody else loses his.
        fn xr_rs_stalker_squad_set_cover(squad, member: Object, point: Object, place: *const Vec3) {
            squad.change(|s| s.member(member).into_iter().for_each(|m| m.cover = cover(point, place)))
        }
        fn xr_rs_stalker_squad_take_cover(squad, member: Object, point: Object, place: *const Vec3, host: *const CHost) {
            play(host, |w| squad.take_cover(member, cover(point, place), w))
        }
        fn xr_rs_stalker_squad_teammates_near(squad, member: Object, at: *const Vec3) -> u32 {
            squad.teammates_near(member, at.read_unaligned())
        }

        fn xr_rs_stalker_squad_detour_count(squad) -> u32 {
            squad.detour_count()
        }
        fn xr_rs_stalker_squad_set_detour(squad, member: Object, is_in_detour: i32) {
            squad.set_detour(member, is_in_detour != 0)
        }

        fn xr_rs_stalker_squad_may_talk(squad, host: *const CHost) -> i32 {
            let mut may = false;
            play(host, |w| may = squad.may_talk(w));
            may.into()
        }
        /// Only for the rig `squad`.
        fn xr_rs_stalker_squad_can_throw(squad, at: *const Vec3, now: u32) -> i32 {
            squad.can_throw(at.read_unaligned(), now).into()
        }
        fn xr_rs_stalker_squad_has_thrown(squad, now: u32) {
            squad.change(|s| s.last_throw = now)
        }
        fn xr_rs_stalker_squad_set_throw_pause(squad, pause: u32) {
            squad.set_throw_pause(pause)
        }
    }

    fn cover(point: Object, place: *const Vec3) -> Option<Cover> {
        (!point.is_null()).then_some(Cover { point, place: Place(place) })
    }
}

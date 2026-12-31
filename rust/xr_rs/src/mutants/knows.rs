//! What a mutant knows: whom it remembers as an enemy or a corpse, who hit it, what it heard, which
//! enemy and which corpse it has chosen, and its morale.
//!
//! Port of `CMonsterEnemyMemory`, `CMonsterCorpseMemory`, `CMonsterHitMemory`, `CMonsterSoundMemory`,
//! `CMonsterEnemyManager`, `CMonsterCorpseManager` and `CMonsterMorale` in `src/xrGame/ai/monsters`.
//! C++ reads what is in [`Shown`] by itself, and never writes to it.
//!
//! Scripts take part in some answers of the game, and may ask the mutant something meanwhile. So nothing
//! is borrowed while the game is asked.

use super::fight::{enemy_flags, is_beside, is_lasting, is_older, is_over, morale, morale_later, Watch};
use super::memory::{calls_for_help, danger, is_alarming, latest, most_dangerous, nearest, next_replaced, worst, Hit, Noise, Threat};
use super::settings::Morale;
use crate::math::Vec3;
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null;

/// A `CObject`. It is only compared, and given back to the game.
pub type Who = *const c_void;

/// For how long a mutant remembers that somebody called for help
const HELP_TIME: u32 = 10000;

const NOWHERE: u32 = u32::MAX;

/// `SKnownEnemy`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Enemy {
    who: Who,
    place: Vec3,
    node: u32,
    time: u32,
    danger: f32,
}

#[derive(Clone, Copy)]
struct Corpse {
    who: Who,
    place: Vec3,
    time: u32,
}

/// `SKnows::SList`
#[repr(C)]
struct List<T> {
    data: Cell<*const T>,
    count: Cell<u32>,
}

/// `SKnows`: what C++ reads
#[repr(C)]
pub struct Shown {
    enemies: List<Enemy>,
    hits: List<Hit>,
    noises: List<Noise>,
    /// One of the hits, or null
    last_hit: Cell<*const Hit>,
    /// One of the noises, or null
    worst_noise: Cell<*const Noise>,

    pub(super) enemy: Cell<Who>,
    pub(super) script_enemy: Cell<Who>,
    pub(super) enemy_place: Cell<Vec3>,
    pub(super) enemy_node: Cell<u32>,
    pub(super) enemy_time: Cell<u32>,
    /// `FLAG_ENEMY_...`
    pub(super) enemy_flags: Cell<u32>,
    /// `EDangerType`
    pub(super) danger: Cell<u32>,
    /// Where both were when it saw the enemy last
    pub(super) own_node: Cell<u32>,
    seen_node: Cell<u32>,
    /// 0 if it does not see it now
    sees_since: Cell<u32>,

    pub(super) corpse: Cell<Who>,
    pub(super) corpse_place: Cell<Vec3>,

    /// 0 for never
    help_time: Cell<u32>,
    pub(super) help_node: Cell<u32>,

    pub(super) morale: Cell<f32>,
    pub(super) despondent_below: Cell<f32>,

    /// The corpse that it eats: the states choose it.
    pub(super) eaten: Cell<Who>,
}

/// For scripts
impl Shown {
    /// For how long it sees its enemy now
    pub(super) fn sees_for(&self, now: u32) -> u32 {
        match self.sees_since.get() {
            0 => 0,
            since => now.wrapping_sub(since),
        }
    }

    /// The one that matters most, and how many there are
    pub(crate) fn noise(&self) -> Option<(Noise, u32)> {
        let count = self.noises.count.get();
        (count != 0).then(|| self.worst_noise()).flatten().map(|noise| (noise, count))
    }

    /// The last one, if any counts, and how many there are
    pub(crate) fn hit(&self) -> Option<(Option<Hit>, u32)> {
        self.is_hit().then(|| (self.last_hit(), self.hits.count.get()))
    }

    /// Whom it fights, or null, with where and when it saw that one last: its place and node, the nodes of both then, and the time
    pub(crate) fn chosen(&self) -> (Who, Vec3, [u32; 3], u32) {
        let nodes = [&self.enemy_node, &self.own_node, &self.seen_node].map(Cell::get);
        (self.enemy.get(), self.enemy_place.get(), nodes, self.enemy_time.get())
    }

    /// When it last saw that one, 0 if never
    pub(super) fn saw(&self, whom: Who) -> u32 {
        // SAFETY: as in `enemy_at`
        let all = unsafe { super::control::list(self.enemies.data.get(), self.enemies.count.get()) };
        all.iter().filter(|enemy| enemy.who == whom).map(|enemy| enemy.time).max().unwrap_or(0)
    }

    pub(crate) fn feels(&self) -> f32 {
        self.morale.get()
    }

    pub(crate) fn count_enemies(&self) -> u32 {
        self.enemies.count.get()
    }
}

impl Shown {
    pub(super) fn enemies_count(&self) -> u32 {
        self.enemies.count.get()
    }

    pub(super) fn enemy_at(&self, i: u32) -> Option<Who> {
        // SAFETY: there are so many, and this is over before anybody changes them.
        let all = unsafe { super::control::list(self.enemies.data.get(), self.enemies.count.get()) };
        all.get(i as usize).map(|enemy| enemy.who)
    }

    pub(super) fn is_hit(&self) -> bool {
        self.hits.count.get() != 0
    }

    pub(super) fn last_hit(&self) -> Option<Hit> {
        // SAFETY: it is null or one of the hits.
        unsafe { self.last_hit.get().as_ref().copied() }
    }

    pub(super) fn worst_noise(&self) -> Option<Noise> {
        // SAFETY: as above
        unsafe { self.worst_noise.get().as_ref().copied() }
    }

    pub(super) fn hears_help(&self, now: u32) -> bool {
        let since = self.help_time.get();
        since != 0 && !is_over(since, HELP_TIME, now)
    }
}

/// `EKnown`: what is forgotten
pub mod known {
    pub const ENEMIES: u32 = 1 << 0;
    pub const CORPSES: u32 = 1 << 1;
    pub const HITS: u32 = 1 << 2;
    pub const NOISES: u32 = 1 << 3;
    /// The enemy that it has chosen
    pub const ENEMY: u32 = 1 << 4;
    pub const CORPSE: u32 = 1 << 5;
}

/// `EDangerType`
mod threat {
    pub const WEAK: u32 = 0;
    pub const STRONG: u32 = 2;
    pub const NONE: u32 = 4;
}

/// `EFeels`: what [`Knows::update`] comes to
pub mod feels {
    pub const HEARS_DANGER: u32 = 1 << 0;
    pub const HEARS_SOMETHING: u32 = 1 << 1;
    pub const IS_DAMAGED: u32 = 1 << 2;
    pub const IS_AGGRESSIVE: u32 = 1 << 3;
}

/// What the mutant itself is like while it thinks: `SMutantNow`
#[repr(C)]
pub struct Now {
    pub(super) time: u32,
    pub(super) place: Vec3,
    pub(super) node: u32,
    pub(super) team: u32,
    /// How near those are whom it takes for enemies: who has just hit it, whom it heard, and anybody
    pub(super) hit_range: f32,
    pub(super) noise_range: f32,
    pub(super) range: f32,
    pub(super) actor: Who,
    /// Whom it sees or saw
    pub(super) enemies: *const Who,
    pub(super) enemies_count: u32,
    pub(super) things_count: u32,
    pub(super) things: *const Who,
}

/// `SSomebody`: how somebody is
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Somebody {
    place: Vec3,
    node: u32,
    /// [`is`]
    is: u32,
    team: u32,
    food: f32,
}

mod is {
    /// It goes with this frame.
    pub const GONE: u32 = 1 << 0;
    /// Somebody who lives or did
    pub const PERSON: u32 = 1 << 1;
    pub const ALIVE: u32 = 1 << 2;
}

impl Somebody {
    /// `person`: is it alive, its node, its team and its food
    pub(super) fn of(place: Vec3, is_gone: bool, person: Option<(bool, u32, u32, f32)>) -> Self {
        let gone = if is_gone { is::GONE } else { 0 };
        let Some((is_alive, node, team, food)) = person else { return Self { place, is: gone, ..Self::default() } };
        Self { place, node, is: gone | is::PERSON | if is_alive { is::ALIVE } else { 0 }, team, food }
    }

    fn is_gone(&self) -> bool {
        self.is & is::GONE != 0
    }

    fn is_alive(&self) -> bool {
        self.is & is::ALIVE != 0
    }

    fn is_person(&self) -> bool {
        self.is & is::PERSON != 0
    }

    fn is_dead(&self) -> bool {
        self.is_person() && !self.is_alive()
    }
}

/// `EKnowAsk`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum Ask {
    /// Worth fighting. Scripts are asked too.
    IsUseful,
    /// The same, but it goes through the mutant
    IsWorthIt,
    Sees,
    SeesRightNow,
    IsSeenByActor,
    /// `ALife::ERelationType`
    Relation,
    /// The place
    IsAtHome,
    /// By somebody else
    IsEaten,
    /// Does that one look at the mutant?
    IsFaced,
    /// Of fight or flee: up to 4, 0 is the least
    Threat,
    IsDamaged,
    /// Dogs tell the others of their squad.
    DoWarnHome,
}

/// `SKnowHost`: the mutant and the game around it
#[repr(C)]
pub struct Host {
    pub(super) ctx: *mut c_void,
    pub(super) look: unsafe extern "C-unwind" fn(ctx: *mut c_void, who: Who, somebody: &mut Somebody),
    pub(super) ask: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Ask, who: Who, place: &Vec3) -> u32,
    pub(super) now: Now,
}

impl Host {
    /// Nobody is neither alive nor dead.
    fn look(&self, who: Who) -> Somebody {
        let mut somebody = Somebody::default();
        if !who.is_null() {
            // SAFETY: C++ promises it, see `xr_rs_mutant_knows_do`.
            unsafe { (self.look)(self.ctx, who, &mut somebody) };
        }
        somebody
    }

    fn number(&self, what: Ask, who: Who, place: &Vec3) -> u32 {
        // SAFETY: as above
        unsafe { (self.ask)(self.ctx, what, who, place) }
    }

    fn is(&self, what: Ask, who: Who) -> bool {
        self.number(what, who, &self.now.place) != 0
    }
}

/// Everything that one mutant knows.
#[repr(C)]
pub struct Knows {
    pub(super) shown: Shown,

    /// By address, as the maps of C++ had them
    enemies: RefCell<Vec<Enemy>>,
    corpses: RefCell<Vec<Corpse>>,
    hits: RefCell<Vec<Hit>>,
    noises: RefCell<Vec<Noise>>,
    /// For how long it remembers them, by the bits of [`known`]
    times: [Cell<u32>; 4],

    is_forced: Cell<bool>,
    enemy_before: Cell<Who>,
    enemy_place_before: Cell<Vec3>,

    is_corpse_forced: Cell<bool>,

    morale: Cell<Morale>,
}

fn put<T: Copy>(list: &mut Vec<T>, who: impl Fn(&T) -> Who, new: T) {
    match list.binary_search_by(|old| who(old).cmp(&who(&new))) {
        Ok(i) => list[i] = new,
        Err(i) => list.insert(i, new),
    }
}

impl Default for Knows {
    fn default() -> Self {
        fn list<T>() -> List<T> {
            List { data: Cell::new(null()), count: Cell::new(0) }
        }
        let zero = Vec3::default();
        Knows {
            shown: Shown {
                enemies: list(),
                hits: list(),
                noises: list(),
                last_hit: Cell::new(null()),
                worst_noise: Cell::new(null()),
                enemy: Cell::new(null()),
                script_enemy: Cell::new(null()),
                enemy_place: Cell::new(zero),
                enemy_node: Cell::new(0),
                enemy_time: Cell::new(0),
                enemy_flags: Cell::new(0),
                danger: Cell::new(threat::NONE),
                own_node: Cell::new(NOWHERE),
                seen_node: Cell::new(NOWHERE),
                sees_since: Cell::new(0),
                corpse: Cell::new(null()),
                corpse_place: Cell::new(zero),
                help_time: Cell::new(0),
                help_node: Cell::new(NOWHERE),
                morale: Cell::new(1.0),
                despondent_below: Cell::new(0.0),
                eaten: Cell::new(null()),
            },
            enemies: RefCell::default(),
            corpses: RefCell::default(),
            hits: RefCell::default(),
            noises: RefCell::default(),
            times: [20000, 20000, 50000, 20000].map(Cell::new),
            is_forced: Cell::new(false),
            enemy_before: Cell::new(null()),
            enemy_place_before: Cell::new(zero),
            is_corpse_forced: Cell::new(false),
            morale: Cell::new(Morale { hit: 0.0, strike: 0.0, speed: 0.0, despondent_below: 0.0 }),
        }
    }
}

impl Knows {
    // ---- the lists

    fn change<T>(all: &RefCell<Vec<T>>, shown: &List<T>, change: impl FnOnce(&mut Vec<T>)) {
        let mut all = all.borrow_mut();
        change(&mut all);
        shown.data.set(all.as_ptr());
        shown.count.set(all.len() as u32);
    }

    fn change_enemies(&self, change: impl FnOnce(&mut Vec<Enemy>)) {
        Self::change(&self.enemies, &self.shown.enemies, change);
    }

    fn change_hits(&self, change: impl FnOnce(&mut Vec<Hit>)) {
        Self::change(&self.hits, &self.shown.hits, change);
        let hits = self.hits.borrow();
        self.shown.last_hit.set(latest(&hits).map_or(null(), |i| &hits[i]));
    }

    fn change_noises(&self, change: impl FnOnce(&mut Vec<Noise>)) {
        Self::change(&self.noises, &self.shown.noises, change);
        let noises = self.noises.borrow();
        self.shown.worst_noise.set(if noises.is_empty() { null() } else { &noises[worst(&noises)] });
    }

    fn last_hit(&self) -> Option<Hit> {
        let hits = self.hits.borrow();
        latest(&hits).map(|i| hits[i])
    }

    fn worst_noise(&self) -> Option<Noise> {
        let noises = self.noises.borrow();
        if noises.is_empty() { None } else { Some(noises[worst(&noises)]) }
    }

    fn time(&self, what: u32) -> u32 {
        self.times[what.trailing_zeros() as usize].get()
    }

    // ---- enemies

    fn note_enemy(&self, who: Who, game: &Host) {
        let somebody = game.look(who);
        let new = Enemy { who, place: somebody.place, node: somebody.node, time: game.now.time, danger: 0.0 };
        self.change_enemies(|all| put(all, |e| e.who, new));
    }

    /// What another one knows, if it is news
    fn hear_of_enemy(&self, new: Enemy) {
        self.change_enemies(|all| {
            if !all.iter().any(|old| old.who == new.who && old.time >= new.time) {
                put(all, |e| e.who, new);
            }
        });
    }

    /// `transfer_enemy`: what another one knows about its enemy
    pub(super) fn learn_from(&self, other: &Knows) {
        let other = &other.shown;
        let who = other.enemy.get();
        if !who.is_null() {
            self.hear_of_enemy(Enemy {
                who,
                place: other.enemy_place.get(),
                node: other.enemy_node.get(),
                time: other.enemy_time.get(),
                danger: 0.0,
            });
        }
    }

    fn recall_enemies(&self, game: &Host) {
        let now = &game.now;
        if let Some(hit) = self.last_hit().filter(|hit| is_lasting(hit.time, 1000, now.time)) {
            let hitter = game.look(hit.who);
            if hitter.is_person() && game.is(Ask::IsWorthIt, hit.who) && now.place.distance_to(hitter.place) < now.hit_range {
                self.note_enemy(hit.who, game);
                game.is(Ask::DoWarnHome, null());
            }
        }
        if let Some(noise) = self.worst_noise() {
            let is_threat = !now.actor.is_null()
                && game.is(Ask::IsSeenByActor, null())
                && is_alarming(noise.danger)
                && is_lasting(noise.time, 2000, now.time);
            if is_threat {
                let noisy = game.look(noise.who);
                if noisy.is_person() && game.is(Ask::IsWorthIt, noise.who) && is_beside(now.place, noisy.place, now.noise_range) {
                    self.note_enemy(noise.who, game);
                    game.is(Ask::DoWarnHome, null());
                }
            }
        }
        // SAFETY: C++ has given them for as long as this runs.
        for &who in unsafe { super::control::list(now.enemies, now.enemies_count) } {
            if now.place.distance_to(game.look(who).place) < now.range || game.is(Ask::Sees, who) {
                self.note_enemy(who, game);
            }
        }
        let actor = now.actor;
        if !actor.is_null()
            && is_beside(now.place, game.look(actor).place, now.range)
            && game.is(Ask::IsUseful, actor)
            && game.is(Ask::IsSeenByActor, null())
        {
            self.note_enemy(actor, game);
        }
        self.forget_enemies(game);
        for i in 0.. {
            let Some(enemy) = self.enemy(i) else { break };
            let danger = danger(game.number(Ask::Relation, enemy.who, &enemy.place) as u8, now.place, enemy.place);
            self.change_enemies(|all| all[i].danger = danger);
        }
    }

    fn enemy(&self, i: usize) -> Option<Enemy> {
        self.enemies.borrow().get(i).copied()
    }

    fn forget_enemies(&self, game: &Host) {
        let mut i = 0;
        while let Some(enemy) = self.enemy(i) {
            let somebody = game.look(enemy.who);
            let is_old = somebody.is_gone()
                || !somebody.is_alive()
                || is_over(enemy.time, self.time(known::ENEMIES), game.now.time)
                || somebody.team == game.now.team
                || !game.is(Ask::IsUseful, enemy.who);
            if is_old {
                self.change_enemies(|all| {
                    all.remove(i);
                });
            } else {
                i += 1;
            }
        }
    }

    fn worst_enemy(&self, game: &Host) -> Option<Enemy> {
        let all = self.enemies.borrow().clone();
        let threats: Vec<Threat> =
            all.iter().map(|e| Threat::new(e.danger, game.number(Ask::IsAtHome, e.who, &e.place) != 0)).collect();
        most_dangerous(&threats).map(|i| all[i])
    }

    fn take(&self, enemy: &Enemy) {
        self.shown.enemy.set(enemy.who);
        self.shown.enemy_place.set(enemy.place);
        self.shown.enemy_node.set(enemy.node);
        self.shown.enemy_time.set(enemy.time);
    }

    /// `CMonsterEnemyManager::update`
    fn watch_enemy(&self, game: &Host) {
        let (shown, now) = (&self.shown, &game.now);
        let is_lost = |who: Who| {
            let somebody = game.look(who);
            somebody.is_gone() || !somebody.is_alive()
        };
        let scripted = shown.script_enemy.get();
        if !scripted.is_null() && is_lost(scripted) {
            shown.script_enemy.set(null());
        }
        if self.is_forced.get() {
            let enemy = shown.enemy.get();
            if enemy.is_null() || is_lost(enemy) {
                shown.enemy.set(null());
                return;
            }
        } else {
            let scripted = shown.script_enemy.get();
            let worst = self.worst_enemy(game);
            if scripted.is_null() && worst.is_none() {
                shown.enemy.set(null());
                return;
            }
            // The place and the time are those of the worst one that it knows itself, as they always were.
            let mut enemy = worst.unwrap_or_else(|| {
                let somebody = game.look(scripted);
                Enemy { who: scripted, place: somebody.place, node: somebody.node, time: 0, danger: 0.0 }
            });
            if !scripted.is_null() {
                enemy.who = scripted;
            }
            self.take(&enemy);
        }
        let enemy = shown.enemy.get();
        let heard = self.noises.borrow().iter().find(|noise| noise.who == enemy).copied();
        if let Some(noise) = heard.filter(|noise| noise.time > shown.enemy_time.get()) {
            shown.enemy_place.set(noise.place);
            shown.enemy_node.set(NOWHERE);
            shown.enemy_time.set(noise.time);
        }
        let sees_me = game.is(Ask::IsFaced, enemy);
        shown.danger.set(match game.number(Ask::Threat, enemy, &now.place) {
            0 => threat::WEAK,
            1..=4 => threat::STRONG,
            _ => threat::NONE,
        });
        let (before, place) = (self.enemy_before.get(), shown.enemy_place.get());
        shown.enemy_flags.set(enemy_flags(&Watch {
            place,
            place_before: self.enemy_place_before.get(),
            me: now.place,
            the_same: before == enemy,
            noticed_now: shown.enemy_time.get() == now.time,
            last_one_died: game.look(before).is_dead(),
            sees_me,
        }));
        self.enemy_before.set(enemy);
        self.enemy_place_before.set(place);
        if !game.is(Ask::SeesRightNow, enemy) {
            shown.sees_since.set(0);
        } else {
            shown.own_node.set(now.node);
            shown.seen_node.set(game.look(enemy).node);
            if shown.sees_since.get() == 0 {
                shown.sees_since.set(now.time);
            }
        }
    }

    fn force_enemy(&self, who: Who, game: &Host) {
        let somebody = game.look(who);
        self.take(&Enemy { who, place: somebody.place, node: somebody.node, time: game.now.time, danger: 0.0 });
        self.is_forced.set(true);
        self.watch_enemy(game);
    }

    fn unforce_enemy(&self, game: &Host) {
        match self.worst_enemy(game) {
            Some(enemy) => self.take(&enemy),
            None => self.shown.enemy.set(null()),
        }
        self.is_forced.set(false);
        self.watch_enemy(game);
    }

    // ---- corpses

    fn note_corpse(&self, who: Who, game: &Host) {
        if game.is(Ask::IsEaten, who) {
            return;
        }
        let new = Corpse { who, place: game.look(who).place, time: game.now.time };
        put(&mut self.corpses.borrow_mut(), |c| c.who, new);
    }

    fn recall_corpses(&self, game: &Host) {
        // SAFETY: C++ has given them for as long as this runs.
        for &who in unsafe { super::control::list(game.now.things, game.now.things_count) } {
            if game.is(Ask::Sees, who) && game.look(who).is_dead() {
                self.note_corpse(who, game);
            }
        }
        let mut i = 0;
        while let Some(corpse) = self.corpse(i) {
            let somebody = game.look(corpse.who);
            let is_old = somebody.is_gone()
                || somebody.is_alive()
                || is_over(corpse.time, self.time(known::CORPSES), game.now.time)
                || somebody.food < 1.0
                || game.is(Ask::IsEaten, corpse.who);
            if is_old {
                self.corpses.borrow_mut().remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn corpse(&self, i: usize) -> Option<Corpse> {
        self.corpses.borrow().get(i).copied()
    }

    /// `CMonsterCorpseManager`: `update`, and `unforce_corpse`
    fn watch_corpse(&self, unforces: bool, game: &Host) {
        let shown = &self.shown;
        if !unforces && self.is_corpse_forced.get() {
            let corpse = shown.corpse.get();
            // C++ did not ask whether there is still one.
            if !corpse.is_null() && game.look(corpse).food < 1.0 {
                shown.corpse.set(null());
            }
            return;
        }
        let places: Vec<Vec3> = self.corpses.borrow().iter().map(|corpse| corpse.place).collect();
        let nearest = nearest(&places, game.now.place).and_then(|i| self.corpse(i));
        match nearest.filter(|corpse| !game.is(Ask::IsEaten, corpse.who)) {
            Some(corpse) => self.take_corpse(corpse.who, corpse.place),
            None => shown.corpse.set(null()),
        }
        if unforces {
            self.is_corpse_forced.set(false);
        }
    }

    fn take_corpse(&self, who: Who, place: Vec3) {
        self.shown.corpse.set(who);
        self.shown.corpse_place.set(place);
    }

    fn force_corpse(&self, who: Who, game: &Host) {
        self.take_corpse(who, game.look(who).place);
        self.is_corpse_forced.set(true);
    }

    // ---- hits and noises

    pub(super) fn note_hit(&self, new: Hit) {
        self.change_hits(|all| match all.iter_mut().find(|old| old.who == new.who) {
            Some(old) => *old = new,
            None => all.push(new),
        });
    }

    fn recall_hits(&self, game: &Host) {
        let (now, time) = (game.now.time, self.time(known::HITS));
        let is_old = |hit: &Hit| is_over(hit.time, time, now) || game.look(hit.who).is_dead();
        let mut kept = self.hits.borrow().clone();
        kept.retain(|hit| !is_old(hit));
        self.change_hits(|all| *all = kept);
    }

    /// `HearSound`: the same noise once more takes the place of the old one.
    pub(super) fn note_noise(&self, new: Noise) {
        if !new.is_remembered() {
            return;
        }
        self.change_noises(|all| {
            let mut from = 0;
            while let Some(i) = next_replaced(all, from, &new) {
                all[i] = new;
                from = i as u32 + 1;
            }
            if from == 0 {
                all.push(new);
            }
        });
    }

    fn recall_noises(&self, game: &Host) {
        let (now, time) = (&game.now, self.time(known::NOISES));
        let is_lost = |who: Who| {
            let somebody = game.look(who);
            somebody.is_gone() || somebody.is_dead()
        };
        let mut kept = self.noises.borrow().clone();
        kept.retain(|noise| !is_older(noise.time, time, now.time) && !is_lost(noise.who));
        for noise in &mut kept {
            noise.value = noise.worth(now.time, now.place);
        }
        self.change_noises(|all| *all = kept);
        if is_over(self.shown.help_time.get(), HELP_TIME, now.time) {
            self.shown.help_time.set(0);
        }
    }

    /// `check_help_sound`
    pub(super) fn note_help(&self, kind: u32, node: u32, now: u32) {
        let shown = &self.shown;
        if calls_for_help(kind) && shown.help_time.get() == 0 {
            shown.help_time.set(now);
            shown.help_node.set(node);
        }
    }

    // ---- morale

    pub(super) fn is_hurt(&self) {
        self.changes_morale(-self.morale.get().hit);
    }

    pub(super) fn has_struck(&self) {
        self.changes_morale(self.morale.get().strike);
    }

    fn changes_morale(&self, change: f32) {
        self.shown.morale.set(morale(self.shown.morale.get(), change));
    }

    // ---- all of it

    /// `CBaseMonster::UpdateMemory`. Returns what it [`feels`].
    fn update(&self, game: &Host) -> u32 {
        self.recall_enemies(game);
        self.recall_noises(game);
        self.recall_corpses(game);
        self.recall_hits(game);
        self.watch_enemy(game);
        self.watch_corpse(false, game);

        let noise = self.worst_noise();
        let hears_danger = noise.is_some_and(|noise| is_alarming(noise.danger));
        let mut result = match noise {
            None => 0,
            Some(_) if hears_danger => feels::HEARS_DANGER,
            Some(_) => feels::HEARS_SOMETHING,
        };
        if game.is(Ask::IsDamaged, null()) {
            result |= feels::IS_DAMAGED;
        }
        if hears_danger || !self.enemies.borrow().is_empty() || !self.hits.borrow().is_empty() {
            result |= feels::IS_AGGRESSIVE;
        }
        result
    }

    pub(super) fn forgets_noises(&self) {
        self.change_noises(Vec::clear);
    }

    pub(super) fn reinit(&self, node: u32) {
        self.change_enemies(Vec::clear);
        self.corpses.borrow_mut().clear();
        self.change_hits(Vec::clear);
        self.change_noises(Vec::clear);

        let shown = &self.shown;
        shown.enemy.set(null());
        shown.script_enemy.set(null());
        shown.enemy_time.set(0);
        shown.enemy_flags.set(0);
        shown.danger.set(threat::NONE);
        shown.own_node.set(node);
        shown.seen_node.set(NOWHERE);
        shown.sees_since.set(0);
        self.is_forced.set(false);
        self.enemy_before.set(null());

        shown.corpse.set(null());
        self.is_corpse_forced.set(false);

        shown.morale.set(1.0);
    }

    /// Forgets somebody. `what`: bits of [`known`]
    pub(super) fn forget(&self, what: u32, who: Who) {
        let is = |bit| what & bit != 0;
        if is(known::ENEMIES) {
            self.change_enemies(|all| all.retain(|e| e.who != who));
        }
        if is(known::CORPSES) {
            self.corpses.borrow_mut().retain(|c| c.who != who);
        }
        if is(known::HITS) {
            self.change_hits(|all| all.retain(|h| h.who != who));
        }
        if is(known::NOISES) {
            self.change_noises(|all| all.retain(|n| n.who != who));
        }
        let lose = |whom: &Cell<Who>| {
            if whom.get() == who {
                whom.set(null());
            }
        };
        if is(known::ENEMY) {
            lose(&self.shown.enemy);
            lose(&self.enemy_before);
            lose(&self.shown.script_enemy);
        }
        if is(known::CORPSE) {
            lose(&self.shown.corpse);
        }
    }
}

// ---- C interface: src/xrGame/ai/monsters/mutant_knows.cpp --------------------------------

/// `EKnowDeed`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// Returns what it [`feels`]
    Update,
    NoteEnemy,
    ForceEnemy,
    UnforceEnemy,
    NoteCorpse,
    ForceCorpse,
    UnforceCorpse,
}

impl Knows {
    pub(super) fn does(&self, deed: Deed, who: Who, host: &Host) -> u32 {
        match deed {
            Deed::Update => return self.update(host),
            Deed::NoteEnemy => self.note_enemy(who, host),
            Deed::ForceEnemy => self.force_enemy(who, host),
            Deed::UnforceEnemy => self.unforce_enemy(host),
            Deed::NoteCorpse => self.note_corpse(who, host),
            Deed::ForceCorpse => self.force_corpse(who, host),
            Deed::UnforceCorpse => self.watch_corpse(true, host),
        }
        0
    }
}

/// `what`: one of the lists of [`known`]
#[no_mangle]
pub extern "C" fn xr_rs_mutant_knows_set_time(knows: &Knows, what: u32, time: u32) {
    knows.times[what.trailing_zeros() as usize].set(time);
}

impl Knows {
    pub(super) fn learns_morale(&self, morale: &Morale) {
        self.morale.set(*morale);
        self.shown.despondent_below.set(morale.despondent_below);
    }

    pub(super) fn time_passes(&self, milliseconds: u32) {
        let now = self.shown.morale.get();
        self.shown.morale.set(morale_later(now, self.morale.get().speed, milliseconds));
    }

    /// The corpse that it eats may be gone.
    pub(super) fn checks_eaten(&self) {
        let eaten = &self.shown.eaten;
        if !self.corpses.borrow().iter().any(|corpse| corpse.who == eaten.get()) {
            eaten.set(null());
        }
    }
}


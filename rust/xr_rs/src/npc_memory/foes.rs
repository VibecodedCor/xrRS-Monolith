//! Whom an NPC fights, what it picks up and what it is afraid of: `CEnemyManager`, `CItemManager` and
//! `CDangerManager`. How it decides is in [`crate::rules::enemies`], [`crate::rules::npc_items`] and
//! [`super::dangers`].

use super::dangers::{self, Danger};
use super::mind::{Ask, Mind, World};
use super::sounds::Heard;
use super::{Hit, Object, Seen};
use crate::math::scalar::is_zero;
use crate::math::{Vec3, EPS_S};
use crate::rules::enemies::{self, Ask as EnemiesAsk, Bias, Caution, Patience, NOBODY};
use crate::rules::npc_items::{self, Ask as ItemsAsk};
use crate::rules::Game;
use core::cell::Cell;

// CDangerObject::EDangerPerceiveType
const SEEN: u32 = 0;
const HEARD: u32 = 1;
const FELT: u32 = 2;

impl Mind {
    // ---- enemies ----

    /// `CEnemyManager::selected`: whom it fights. A smart cover may say that, as long as that one lives.
    pub fn enemy(&self, w: World) -> Object {
        self.fights(|given| w.is(Ask::IsAlive, given))
    }

    pub(crate) fn fights(&self, is_alive: impl Fn(Object) -> bool) -> Object {
        let given = self.shown.given_enemy.get();
        if given != 0 && is_alive(given) { given } else { self.shown.enemy.get() }
    }

    /// `EnemiesAsk::SelectedKind` and its likes
    pub(super) fn kind_of(&self, enemy: Object, w: World) -> u32 {
        w.ask(Ask::AboutEnemy, enemy as u64, EnemiesAsk::SelectedKind as u64) as u32
    }

    /// `add`: does it count as an enemy?
    pub fn add_enemy(&self, enemy: Object, w: World) -> bool {
        let is_useful = w.is(Ask::IsUsefulEnemy, enemy);
        if is_useful {
            self.change(|inner| {
                if !inner.enemies.contains(&enemy) {
                    inner.enemies.push(enemy);
                }
            });
        }
        is_useful
    }

    /// `CEnemyManager::useful`
    pub fn is_useful_enemy(&self, enemy: Object, w: World) -> bool {
        let id = self.fields.id(enemy);
        let caution = Caution {
            from: w.fill::<Vec3>(Ask::Position, self.own),
            to: w.fill::<Vec3>(Ask::Position, enemy),
            max_rating: self.shown.ignored_rating.get(),
            max_distance: self.shown.ignored_distance.get(),
        };
        let known = || self.look(|inner| inner.known_answers.get(&id).copied().unwrap_or_default());
        let answer = |what, a: u32, b: u32| match what {
            EnemiesAsk::KnownUntil => known().1,
            EnemiesAsk::KnownAnswer => known().0 as u32,
            EnemiesAsk::Remember => {
                self.change(|inner| inner.known_answers.insert(id, (a != 0, b)));
                0
            }
            EnemiesAsk::TheirRating => self.rate_enemy(enemy, w).to_bits(),
            _ => w.ask(Ask::AboutEnemy, enemy as u64, what as u64) as u32,
        };
        let patience = w.number(Ask::TrustScriptFor) as i32;
        enemies::is_useful(&caution, id, w.now(), patience, Game(&answer))
    }

    /// The next one that it has seen and wants to fight, or 0. `from`: where to go on in what it has seen
    pub fn next_enemy(&self, from: &mut u32, w: World) -> Object {
        while let Some(seen) = self.shared().and_then(|shared| shared.look(|lists| lists.seen.get(*from as usize).copied())) {
            *from += 1;
            let enemy = if seen.memory.enabled { w.ask(Ask::AsEntity, seen.memory.object as u64, 0) as Object } else { 0 };
            if enemy != 0 && self.is_useful_enemy(enemy, w) {
                return enemy;
            }
        }
        0
    }

    /// `CEnemyManager::evaluate`
    pub fn rate_enemy(&self, enemy: Object, w: World) -> f32 {
        let [hit, hit_distance, actor_sees, npc_sees] = self.shown.bias.get();
        let bias = Bias {
            from: w.fill::<Vec3>(Ask::Position, self.own),
            to: w.fill::<Vec3>(Ask::Position, enemy),
            hit,
            hit_distance,
            actor_sees,
            npc_sees,
        };
        let is_wounded = Cell::new(false);
        let answer = |what, _, _| match what {
            EnemiesAsk::HaveTheyHitLast => (self.fields.id(enemy) == self.shown.last_hit_by.get()) as u32,
            EnemiesAsk::SeesThem => self.sees(enemy, false, w) as u32,
            EnemiesAsk::IsTheActor => w.is(Ask::IsActor, enemy) as u32,
            EnemiesAsk::AreTheyWounded => {
                is_wounded.set(w.ask(Ask::AboutEnemy, enemy as u64, what as u64) != 0);
                is_wounded.get() as u32
            }
            _ => w.ask(Ask::AboutEnemy, enemy as u64, what as u64) as u32,
        };
        let rating = enemies::rating(&bias, Game(&answer));
        if !is_wounded.get() {
            w.is(Ask::PrepareEstimates, enemy);
        }
        rating
    }

    /// `CEnemyManager::update`
    pub(super) fn choose_enemy(&self, w: World) {
        let shown = &self.shown;
        self.try_change_enemy(w);

        let enemy = self.enemy(w);
        if enemy != 0 {
            shown.last_enemy_time.set(w.now());
            shown.last_enemy.set(self.enemy(w));
        }
    }

    fn try_change_enemy(&self, w: World) {
        let shown = &self.shown;
        let now = w.now();
        let previous = self.enemy(w);
        let mut patience = Patience { to_somebody: 0, to_actor: 0, from_actor: 0 };
        w.ask(Ask::Patience, &raw mut patience as u64, 0);
        let at = |i: u32| self.look(|inner| inner.enemies.get(i as usize).copied().unwrap_or(0));
        let selected = || self.enemy(w);
        let is = |what, object| w.is(what, object) as u32;
        let answer = |what, a: u32, b: u32| {
            match what {
                EnemiesAsk::Count => return self.look(|inner| inner.enemies.len() as u32),
                EnemiesAsk::IsWounded => return (self.kind_of(at(a), w) == enemies::WOUNDED_STALKER) as u32,
                EnemiesAsk::Move => self.change(|inner| inner.enemies[b as usize] = inner.enemies[a as usize]),
                EnemiesAsk::Keep => self.change(|inner| inner.enemies.truncate(a as usize)),
                EnemiesAsk::Rating => return self.rate_enemy(at(a), w).to_bits(),
                EnemiesAsk::Choose => shown.enemy.set(if a == NOBODY { 0 } else { at(a) }),
                EnemiesAsk::HasSelected => return (selected() != 0) as u32,
                EnemiesAsk::IsSelectedAlive => return is(Ask::IsAlive, selected()),
                EnemiesAsk::IsSelectedEnemy => return is(Ask::IsEnemy, selected()),
                EnemiesAsk::IsSelectedVisible => return self.sees(selected(), false, w) as u32,
                EnemiesAsk::SelectedKind => return self.kind_of(selected(), w),
                EnemiesAsk::MayChange => return shown.may_change_enemy.get() as u32,
                EnemiesAsk::LastHitTime => return shown.last_hit_time.get(),
                EnemiesAsk::IsLastHitterEnemy => return is(Ask::IsEnemyWithId, shown.last_hit_by.get() as Object),
                EnemiesAsk::LastChange => return shown.last_enemy_change.get(),
                EnemiesAsk::NoteChange => shown.last_enemy_change.set(now),
                EnemiesAsk::IsChanged => return (selected() != previous) as u32,
                EnemiesAsk::HadPrevious => return (previous != 0) as u32,
                EnemiesAsk::IsPreviousAlive => return is(Ask::IsAlive, previous),
                EnemiesAsk::PreviousKind => return self.kind_of(previous, w),
                EnemiesAsk::IsChosenActor => return is(Ask::IsActor, shown.enemy.get()),
                EnemiesAsk::IsPreviousActor => return is(Ask::IsActor, previous),
                EnemiesAsk::ChoosePrevious => shown.enemy.set(previous),
                EnemiesAsk::TellNpc => return is(Ask::TellEnemyChanged, previous),
                EnemiesAsk::TellScript => return is(Ask::TellScriptEnemyChanged, selected()),
                _ => {}
            }
            0
        };
        enemies::choose(&patience, now, Game(&answer));
    }

    pub(super) fn remove_enemy(&self, object: Object) {
        self.change(|inner| {
            if let Some(i) = inner.enemies.iter().position(|enemy| *enemy == object) {
                inner.enemies.swap_remove(i);
            }
        });
        // The one that a smart cover gave was forgotten in C++, which read it once more after that
        for enemy in [&self.shown.enemy, &self.shown.last_enemy, &self.shown.given_enemy] {
            if enemy.get() == object {
                enemy.set(0);
            }
        }
    }

    // ---- things ----

    pub fn add_item(&self, item: Object, w: World) -> bool {
        let is_useful = w.is(Ask::IsUsefulItem, item);
        if is_useful {
            self.change(|inner| {
                if !inner.items.contains(&item) {
                    inner.items.push(item);
                }
            });
        }
        is_useful
    }

    /// `CItemManager::update`
    pub(super) fn choose_item(&self, w: World) {
        self.shown.item.set(0);
        let at = |i: u32| self.look(|inner| inner.items.get(i as usize).copied().unwrap_or(0));
        let answer = |what, i, _| match what {
            ItemsAsk::SeenCount => self.look(|inner| inner.items.len() as u32),
            ItemsAsk::Rating => w.float(Ask::RateItem, at(i)).to_bits(),
            _ => 0,
        };
        if let Some(best) = npc_items::pick(Game(&answer)) {
            self.shown.item.set(at(best));
        }
    }

    /// `on_restrictions_change`: other places are allowed now.
    pub fn check_item(&self, w: World) {
        let item = self.shown.item.get();
        if item != 0 && !w.is(Ask::IsItemAllowed, item) {
            self.shown.item.set(0);
        }
    }

    pub(super) fn remove_item(&self, object: Object) {
        self.change(|inner| {
            if let Some(i) = inner.items.iter().position(|item| *item == object) {
                inner.items.remove(i);
            }
        });
        if self.shown.item.get() != 0 && self.fields.id(self.shown.item.get()) == self.fields.id(object) {
            self.shown.item.set(0);
        }
    }

    // ---- dangers ----

    fn fear(&self, kind: u32, perceived: u32, object: Object, position: Vec3, time: u32, w: World) {
        let virtual_table = self.danger_table;
        self.add_danger(&Danger { virtual_table, object, dependent_object: 0, position, time, kind, perceived }, w);
    }

    /// `CDangerManager::add` for what it sees: a corpse of somebody who was killed.
    pub(super) fn fear_seen(&self, seen: &Seen, w: World) {
        let object = seen.memory.object;
        if w.is(Ask::IsEntity, object) && !w.is(Ask::IsAlive, object) && w.is(Ask::HasKiller, object) {
            self.fear(dangers::FRESH_CORPSE, SEEN, object, w.fill(Ask::Position, object), seen.memory.time, w);
        }
    }

    /// The same for what it hears.
    pub(super) fn fear_heard(&self, heard: &Heard, w: World) {
        let object = heard.memory.object;
        let is_entity = || w.is(Ask::IsEntity, object);
        let kind = dangers::of_sound(heard.sound_type)
            .or_else(|| (is_entity() && w.is(Ask::IsEnemy, object)).then_some(dangers::ENEMY_SOUND));
        if let Some(kind) = kind {
            let source = if is_entity() { object } else { 0 };
            self.fear(kind, HEARD, source, heard.memory.object_place.position, heard.memory.time, w);
        }
    }

    /// The same for what hit it.
    pub(super) fn fear_hit(&self, hit: &Hit, w: World) {
        let object = hit.memory.object;
        if !is_zero(hit.amount, EPS_S) && self.fields.id(object) != self.fields.id(self.own) {
            self.fear(dangers::ATTACKED, FELT, object, w.fill(Ask::Position, object), hit.memory.time, w);
        }
    }

    /// `CDangerManager::add`: remembers a danger. If it knows of it, it is as new.
    pub fn add_danger(&self, danger: &Danger, w: World) {
        // Whoever has an enemy does not need to be warned any more
        if self.enemy(w) != 0 && danger.object != 0 {
            self.ignore_danger(danger.object);
        }
        if !self.is_useful_danger(danger) {
            return;
        }
        self.change(|inner| match dangers::find(&inner.dangers, danger, &self.fields) {
            Some(i) => inner.dangers[i] = *danger,
            None => inner.dangers.push(*danger),
        });
    }

    /// `CDangerManager::useful`
    pub fn is_useful_danger(&self, danger: &Danger) -> bool {
        self.look(|inner| dangers::is_useful(danger, &inner.ignored, self.shown.time_line.get(), &self.fields))
    }

    /// `CDangerManager::do_evaluate`
    pub fn rate_danger(&self, danger: &Danger, w: World) -> f32 {
        dangers::score(danger, &w.fill(Ask::DangerFactors, 0), w.now())
    }

    pub fn ignore_danger(&self, object: Object) {
        self.change(|inner| dangers::ignore(&mut inner.ignored, self.fields.id(object)));
    }

    /// `CDangerManager::update`
    pub(super) fn choose_danger(&self, w: World) {
        let factors = w.fill(Ask::DangerFactors, 0);
        self.change(|inner| {
            dangers::tidy(&mut inner.dangers, &mut inner.ignored, self.shown.time_line.get(), &self.fields);
            inner.danger = dangers::worst(&inner.dangers, &factors, w.now());
        });
    }

    /// `CDangerManager::reset`
    pub fn forget_dangers(&self) {
        self.change(|inner| {
            inner.dangers.clear();
            inner.danger = None;
        });
    }

    pub(super) fn remove_danger(&self, object: Object) {
        self.change(|inner| {
            // The worst one moves in the list if others are removed before it
            inner.danger = inner.danger.filter(|i| inner.dangers[*i].object != object).map(|i| {
                i - inner.dangers[..i].iter().filter(|danger| danger.object == object).count()
            });
            dangers::remove_object(&mut inner.dangers, object);
            if let Some(i) = inner.ignored.iter().position(|id| *id == self.fields.id(object)) {
                inner.ignored.swap_remove(i);
            }
        });
    }
}

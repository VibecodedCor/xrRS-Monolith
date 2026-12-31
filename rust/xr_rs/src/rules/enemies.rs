//! Whom an NPC fights, from `enemy_manager.cpp` and `memory_manager.cpp`.

use super::{questions, Game};
use crate::math::Vec3;

questions! {
    /// What these rules ask of the game. "They" is the one that it is about.
    pub enum Ask {
        // ---- is somebody an enemy to fight? ----
        IsAlive,
        IsVisible,
        IsSelf,
        IsEnemy,
        /// Are they at a valid place on the level?
        IsOnLevel,
        IsHuman,
        AreTheyHuman,
        IsExpedient,
        /// [`rating`] of them, the bits of a float.
        TheirRating,
        /// Until when the last answer of the script counts.
        KnownUntil,
        KnownAnswer,
        /// What the script says. It may do anything.
        AskScript,
        /// (answer, until when it counts)
        Remember,

        // ---- how much it wants to fight them ----
        AreTheyWounded,
        /// Has the squad told the NPC to finish them?
        IsFinisher,
        HaveTheyHitLast,
        SeesThem,
        IsTheActor,
        DoesActorSee,
        /// Are they an NPC that sees this one?
        DoTheySee,

        // ---- the choice. (enemy) is the place in the list ----
        Count,
        /// (enemy)
        IsWounded,
        /// (from, to) In the list.
        Move,
        /// (how many) Of the list, the first ones.
        Keep,
        /// (enemy) The bits of a float.
        Rating,
        /// (enemy) [`NOBODY`] for none.
        Choose,
        /// Whom the NPC fights now: the one it has chosen, or one that a smart cover gave it.
        HasSelected,
        IsSelectedAlive,
        IsSelectedEnemy,
        IsSelectedVisible,
        /// Like [`WOUNDED_STALKER`].
        SelectedKind,
        MayChange,
        LastHitTime,
        IsLastHitterEnemy,
        /// When it last changed whom it fights.
        LastChange,
        NoteChange,
        /// Is the one it fights now another than before?
        IsChanged,
        HadPrevious,
        IsPreviousAlive,
        PreviousKind,
        IsChosenActor,
        IsPreviousActor,
        ChoosePrevious,
        TellNpc,
        TellScript,

        // ---- going through what it remembers. (memory) is the place in the list ----
        MemoryCount,
        /// (memory) The bits of [`Glance`].
        Look,
        /// (memory)
        AddDanger,
        /// (memory) Is it an enemy to fight?
        AddEnemy,
        /// (memory)
        IsStalker,
        /// (memory)
        AddItem,
        IsSelfStalker,
        ChooseEnemy,
        /// The squad shares its enemies anew, and the NPC goes through its memories again.
        ShareEnemies,
    }
}

pub const NOBODY: u32 = u32::MAX;

// What kind of enemy somebody is. 0: no stalker
pub const OTHER_KIND: u32 = 0;
pub const STANDING_STALKER: u32 = 1;
pub const WOUNDED_STALKER: u32 = 2;

/// When an NPC does not care about a monster.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Caution {
    pub from: Vec3,
    pub to: Vec3,
    pub max_rating: f32,
    pub max_distance: f32,
}

/// `CEnemyManager::useful`. The script is asked again only after `patience` milliseconds or so. Less
/// than 0 is always.
pub fn is_useful(caution: &Caution, id: u16, now: u32, patience: i32, game: Game<Ask>) -> bool {
    if !game.is(Ask::IsAlive) || !game.is(Ask::IsVisible) || game.is(Ask::IsSelf) || !game.is(Ask::IsEnemy) || !game.is(Ask::IsOnLevel) {
        return false;
    }
    if game.is(Ask::IsHuman)
        && !game.is(Ask::AreTheyHuman)
        && !game.is(Ask::IsExpedient)
        && game.float(Ask::TheirRating) >= caution.max_rating
        && caution.from.distance_to(caution.to) >= caution.max_distance
    {
        return false;
    }
    if patience < 0 {
        return game.is(Ask::AskScript);
    }
    if now < game.number(Ask::KnownUntil) {
        return game.is(Ask::KnownAnswer);
    }
    let answer = game.is(Ask::AskScript);
    // So that the script is not asked about everybody in the same frame
    let jitter = (i32::from(id) % 97 + 1) * if id & 1 != 0 { -1 } else { 1 };
    let until = now.wrapping_add(patience.wrapping_add(jitter).max(0) as u32);
    game.act_on(Ask::Remember, answer as u32, until);
    answer
}

/// What counts for [`rating`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bias {
    pub from: Vec3,
    pub to: Vec3,
    /// For the one that hit the NPC last. Less than 0 if scripts have not set it.
    pub hit: f32,
    /// How far away that counts.
    pub hit_distance: f32,
    /// For the player who sees the NPC. Less than 0 if scripts have not set it.
    pub actor_sees: f32,
    /// The same for NPCs.
    pub npc_sees: f32,
}

/// `CEnemyManager::evaluate`: the enemy with the lowest rating is chosen.
pub fn rating(bias: &Bias, game: Game<Ask>) -> f32 {
    if game.is(Ask::AreTheyWounded) {
        return if game.is(Ask::IsFinisher) { 0.0 } else { bias.from.distance_to_sqr(bias.to) };
    }
    let distance_sqr = bias.from.distance_to_sqr(bias.to);
    let or = |set: f32, usual: f32| if set >= 0.0 { set } else { usual };
    let mut rating = 10000.0;
    if game.is(Ask::HaveTheyHitLast) {
        if bias.hit >= 0.0 {
            let reach = bias.hit_distance * bias.hit_distance;
            if distance_sqr < reach {
                rating -= bias.hit * (1.0 - distance_sqr / reach);
            }
        } else if bias.from.distance_to(bias.to) < 30.0 {
            // Enough to turn to somebody at the side, but not away from a fight at close range
            rating -= 5.0;
        } else {
            rating -= 100.0;
        }
    }
    if game.is(Ask::SeesThem) {
        rating -= 1000.0;
    }
    if game.is(Ask::IsTheActor) {
        if game.is(Ask::DoesActorSee) {
            rating -= or(bias.actor_sees, 900.0);
        }
    } else if game.is(Ask::DoTheySee) {
        rating -= or(bias.npc_sees, 300.0);
    }
    rating + distance_sqr / 100.0
}

/// How long an NPC stays with an enemy, in milliseconds.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Patience {
    pub to_somebody: u32,
    pub to_actor: u32,
    pub from_actor: u32,
}

/// `CEnemyManager::try_change_enemy`
pub fn choose(patience: &Patience, now: u32, game: Game<Ask>) {
    let only_wounded = leave_wounded(game);
    if !is_change_due(only_wounded, game) {
        return;
    }
    let mut best = f32::MAX;
    game.act(Ask::Choose, NOBODY);
    for i in 0..game.number(Ask::Count) {
        let rating = game.float_of(Ask::Rating, i, 0);
        if best > rating {
            best = rating;
            game.act(Ask::Choose, i);
        }
    }

    if game.is(Ask::IsChanged) {
        if game.is(Ask::HasSelected) && game.is(Ask::HadPrevious) && is_too_soon(patience, now, game) {
            game.act(Ask::ChoosePrevious, 0);
        } else {
            game.act(Ask::NoteChange, 0);
        }
    }
    if game.is(Ask::IsChanged) {
        game.act(Ask::TellNpc, 0);
    }
    if game.is(Ask::IsChanged) {
        game.act(Ask::TellScript, 0);
    }
}

/// `process_wounded`: the wounded only count if there is nobody else. Is that so?
fn leave_wounded(game: Game<Ask>) -> bool {
    let count = game.number(Ask::Count);
    if (0..count).all(|i| game.of(Ask::IsWounded, i)) {
        return true;
    }
    let mut kept = 0;
    for i in 0..count {
        if !game.of(Ask::IsWounded, i) {
            game.act_on(Ask::Move, i, kept);
            kept += 1;
        }
    }
    game.act(Ask::Keep, kept);
    false
}

/// `need_update`
fn is_change_due(only_wounded: bool, game: Game<Ask>) -> bool {
    if !game.is(Ask::HasSelected) || !game.is(Ask::IsSelectedAlive) || !game.is(Ask::IsSelectedEnemy) {
        return true;
    }
    if game.is(Ask::MayChange) && !game.is(Ask::IsSelectedVisible) {
        return true;
    }
    if only_wounded {
        return false;
    }
    if game.number(Ask::SelectedKind) == WOUNDED_STALKER {
        return true;
    }
    let hit = game.number(Ask::LastHitTime);
    hit != 0 && hit > game.number(Ask::LastChange) && game.is(Ask::IsLastHitterEnemy)
}

/// `on_enemy_change`: does the NPC stay with its previous enemy for now?
fn is_too_soon(patience: &Patience, now: u32, game: Game<Ask>) -> bool {
    if !game.is(Ask::IsPreviousAlive) {
        return false;
    }
    if game.number(Ask::SelectedKind) == STANDING_STALKER && game.number(Ask::PreviousKind) == WOUNDED_STALKER {
        return false;
    }
    let time = if game.is(Ask::IsChosenActor) {
        patience.to_actor
    } else if game.is(Ask::IsPreviousActor) {
        patience.from_actor
    } else {
        patience.to_somebody
    };
    now <= game.number(Ask::LastChange).wrapping_add(time)
}

/// What [`Ask::Look`] sees.
struct Glance;
impl Glance {
    /// It counts, for this NPC, and is still there.
    const GOOD: u32 = 1 | 2 | 4;
    const IS_DESTROYED: u32 = 8;
}

/// `CMemoryManager::update` for one kind of memory: what is remembered is a danger, an enemy or an item.
pub fn go_through(with_enemies: bool, game: Game<Ask>) {
    for i in 0..game.number(Ask::MemoryCount) {
        if game.number_of(Ask::Look, i) & (Glance::GOOD | Glance::IS_DESTROYED) != Glance::GOOD {
            continue;
        }
        game.act(Ask::AddDanger, i);
        if with_enemies && game.of(Ask::AddEnemy, i) {
            continue;
        }
        if game.is(Ask::IsSelfStalker) && game.of(Ask::IsStalker, i) {
            continue;
        }
        game.act(Ask::AddItem, i);
    }
}

/// `update_enemies`: in a fight, an NPC without an enemy that stands gets one from its squad.
pub fn update(is_in_combat: bool, game: Game<Ask>) {
    game.act(Ask::ChooseEnemy, 0);
    if game.is(Ask::IsSelfStalker)
        && (!game.is(Ask::HasSelected) || game.number(Ask::SelectedKind) == WOUNDED_STALKER)
        && is_in_combat
    {
        game.act(Ask::ShareEnemies, 0);
        game.act(Ask::ChooseEnemy, 0);
    }
}

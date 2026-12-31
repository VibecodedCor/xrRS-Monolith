//! What stalkers know about the world: the yes/no questions of their planners, from
//! `stalker_property_evaluators.cpp`, `stalker_danger_property_evaluators.cpp` and
//! `smart_cover_evaluators.cpp`, and whether a group is strong enough, from `ai_monsters_misc.cpp`.
//!
//! [`Question`] lists all that the planners of [`super::stalker::makeup`] ask.

use super::plans::Property;
use super::{questions, Game};
use crate::math::Vec3;

questions! {
    /// What the questions ask of the game. Numbers with a fraction are given and answered as their
    /// bits.
    pub enum Ask {
        // ---- enemies ----
        /// (x y or z)
        EnemyAt,
        IsPlayerEnemy,
        IsPlayerVisible,
        IsPlayerInTheWay,
        /// Is the group too weak? See [`choose`].
        IsPanic,
        /// Does an animation of the whole body play?
        IsAnimated,

        // ---- weapons ----
        IsReadyToKill,
        HasWeapon,
        Ammo,
        MagazineSize,
        IsReloading,

        // ---- anomalies ----
        IsNearAnomaly,
        IsInAnomaly,

        // ---- grenades to throw ----
        HasGrenade,
        IsEnemyHuman,
        SetThrowTarget,
        HoldsGrenade,
        IsThrowFree,
        DoesScriptAllow,

        // ---- cover from danger ----
        /// Looks for cover from here from now on.
        SearchFromHere,
        IsSearchFromHere,
        HasFoundCover,
        ForgetFoundCover,
        /// (radius) Looks for the best cover. 0: there is none, 1: the one it has, 2: another.
        FindCover,
        /// (x y or z)
        FoundCoverAt,
        KeepCover,
        /// Takes the cover that was found.
        TakeCover,

        // ---- smart covers ----
        HasOrders,
        HasFirePosition,
        IsEnemyInView,
        IsIdle,
        /// (1 or 0)
        SetIdle,
        /// Since when it is idle or looks out.
        Since,
        /// Notes that the other of the two begins.
        BeginOther,
        NewInterval,

        // ---- strength of a group ----
        MemberCount,
        /// (member) Is he alive and can be seen?
        IsMemberThere,
        IsMemberStalker,
        IsMemberFighting,
        IsMemberMe,
        /// (member, x y or z)
        MemberAt,
        EnemyCount,
        /// (member) and (enemy) Whom the next estimate is about. Is he alive?
        ChooseMember,
        ChooseEnemy,
        /// Estimates the chance to win, in percent.
        Victory,

        // ---- tables of the planners ----
        /// (property, 1 or 0)
        AddCondition,
        AddEffect,

        // ---- facts that are answers already ----
        HasALife,
        /// Chooses his task anew. Does he belong to a smart terrain?
        HasTask,
        DoesEnemySeeMe,
        /// Is it a stalker who lies wounded, where this one may go?
        IsEnemyWounded,
        IsEnemyDying,
        HasItemToKill,
        CanItemKill,
        /// Does he remember one that lies somewhere?
        FindItemToKill,
        FindAmmo,
        IsReadyToDetour,

        // ======== Rust answers these for a stalker: crate::stalkers::himself. C++ does not know them ========
        HasArrived,
        IsAlive,
        IsInSmartCover,

        // ---- enemies ----
        HasEnemy,
        LastEnemyTime,
        /// Is the wounded enemy this stalker's to kill?
        IsMyWounded,

        // ---- grenades to throw ----
        /// (property) What the planner has noted.
        Property,
        LastThrowTime,
        ThrowInterval,
        IsEnemyVisible,
        IsEnemyRemembered,
        /// (x y or z) Where the enemy was seen last.
        RememberedAt,
        MayGroupThrow,

        // ---- danger ----
        HasDanger,
        DangerType,
        /// Is the grenade still there?
        IsGrenadeThere,

        // ---- cover from danger ----
        HasCover,
        CoverAt,
        LeaveCover,

        // ---- facts that are answers already ----
        /// (property) What his first planner has noted.
        FirstProperty,
        HasItem,
        IgnoresAnomaliesUntil,
    }
}

/// What an evaluator asks. A number goes with some.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Question {
    /// (the answer)
    Always,
    /// (property) What the planner has noted.
    Noted,
    /// (property) What the first planner has noted.
    FirstNoted,
    IsAlive,
    HasALife,
    HasTask,
    HasItem,
    /// (time to wait after the last one)
    HasEnemies,
    SeesEnemy,
    DoesEnemySeeMe,
    IsEnemyWounded,
    IsEnemyDying,
    HasReachedEnemy,
    IsPlayerInTheWay,
    HasItemToKill,
    CanItemKill,
    HasFoundItemToKill,
    HasFoundAmmo,
    /// (rounds that are not enough)
    IsReadyToKill,
    IsReadyToDetour,
    IsTooFarToKill,
    ShouldThrowGrenade,
    Panics,
    MindsAnomaly,
    MindsBeingInAnomaly,
    IsInSmartCover,
    HasDanger,
    IsDangerUnknown,
    IsDangerInDirection,
    IsDangerGrenade,
    HasGrenadeExploded,
    WillGrenadeExplode,
    IsCoverGood,
}

impl Question {
    pub fn answer(self, number: u32, position: Vec3, now: u32, game: Game<Ask>) -> bool {
        match self {
            Question::Always => number != 0,
            Question::Noted => game.of(Ask::Property, number),
            Question::FirstNoted => game.of(Ask::FirstProperty, number),
            Question::IsAlive => game.is(Ask::IsAlive),
            Question::HasALife => game.is(Ask::HasALife),
            Question::HasTask => game.is(Ask::HasTask),
            Question::HasItem => game.is(Ask::HasItem),
            Question::HasEnemies => has_enemies(now, number, game),
            Question::SeesEnemy => game.is(Ask::HasEnemy) && game.is(Ask::IsEnemyVisible),
            Question::DoesEnemySeeMe => game.is(Ask::HasEnemy) && game.is(Ask::DoesEnemySeeMe),
            Question::IsEnemyWounded => game.is(Ask::HasEnemy) && game.is(Ask::IsEnemyWounded),
            Question::IsEnemyDying => game.is(Ask::HasEnemy) && game.is(Ask::IsEnemyDying),
            Question::HasReachedEnemy => has_reached_enemy(position, game),
            Question::IsPlayerInTheWay => is_player_in_the_way(game),
            Question::HasItemToKill => game.is(Ask::HasItemToKill),
            Question::CanItemKill => game.is(Ask::CanItemKill),
            Question::HasFoundItemToKill => game.is(Ask::FindItemToKill),
            Question::HasFoundAmmo => game.is(Ask::FindAmmo),
            Question::IsReadyToKill => is_ready_to_kill(number, game),
            Question::IsReadyToDetour => game.is(Ask::IsReadyToDetour),
            // The distances that there once were for every kind of weapon are switched off
            Question::IsTooFarToKill => false,
            Question::ShouldThrowGrenade => should_throw_grenade(position, now, game),
            Question::Panics => panics(game),
            Question::MindsAnomaly => minds_anomaly(now, game.number(Ask::IgnoresAnomaliesUntil), game),
            Question::MindsBeingInAnomaly => minds_being_in_anomaly(game),
            Question::IsInSmartCover => game.is(Ask::IsInSmartCover),
            Question::HasDanger => game.is(Ask::HasDanger),
            Question::IsDangerUnknown => is_danger(Danger::Unknown, game),
            Question::IsDangerInDirection => is_danger(Danger::InDirection, game),
            Question::IsDangerGrenade => is_danger(Danger::Grenade, game),
            Question::HasGrenadeExploded => is_danger(Danger::Exploded, game),
            Question::WillGrenadeExplode => is_danger(Danger::ToExplode, game),
            Question::IsCoverGood => is_cover_good(game),
        }
    }
}

fn place(what: Ask, of: impl Fn(Ask, u32) -> u32) -> Vec3 {
    let [x, y, z] = [0, 1, 2].map(|i| f32::from_bits(of(what, i)));
    Vec3::new(x, y, z)
}

/// `CStalkerPropertyEvaluatorEnemies`: there is an enemy, or was one up to `time_to_wait` ago.
pub fn has_enemies(now: u32, time_to_wait: u32, game: Game<Ask>) -> bool {
    game.is(Ask::HasEnemy) || now < game.number(Ask::LastEnemyTime).wrapping_add(time_to_wait)
}

/// `CStalkerPropertyEvaluatorReadyToKill`: the weapon is in the hands and has more than `min_ammo`
/// rounds, or as many as fit.
pub fn is_ready_to_kill(min_ammo: u32, game: Game<Ask>) -> bool {
    if !game.is(Ask::IsReadyToKill) {
        return false;
    }
    if min_ammo == 0 {
        return true;
    }
    game.is(Ask::HasWeapon)
        && (game.number(Ask::Ammo) as i32 > min_ammo as i32 || game.number(Ask::MagazineSize) as i32 <= min_ammo as i32)
        && !game.is(Ask::IsReloading)
}

/// `CStalkerPropertyEvaluatorAnomaly`: somebody who fights and is strong enough minds anomalies
/// too, but not one who has to run. Until `ignored_until` only the one he is in counts.
pub fn minds_anomaly(now: u32, ignored_until: u32, game: Game<Ask>) -> bool {
    game.is(Ask::IsNearAnomaly) && (game.is(Ask::IsInAnomaly) || now >= ignored_until) && has_time_for_anomaly(game)
}

/// `CStalkerPropertyEvaluatorInsideAnomaly`
pub fn minds_being_in_anomaly(game: Game<Ask>) -> bool {
    game.is(Ask::IsInAnomaly) && has_time_for_anomaly(game)
}

fn has_time_for_anomaly(game: Game<Ask>) -> bool {
    !game.is(Ask::HasEnemy) || !game.is(Ask::IsPanic)
}

/// `CStalkerPropertyEvaluatorPanic`
pub fn panics(game: Game<Ask>) -> bool {
    !game.is(Ask::IsAnimated) && game.is(Ask::IsPanic)
}

/// `CStalkerPropertyEvaluatorEnemyReached`: near enough to the wounded enemy to kill him.
pub fn has_reached_enemy(position: Vec3, game: Game<Ask>) -> bool {
    game.is(Ask::HasEnemy)
        && game.is(Ask::IsMyWounded)
        && position.distance_to_sqr(place(Ask::EnemyAt, |what, i| game.number_of(what, i))) <= 3.0 * 3.0
}

/// `CStalkerPropertyEvaluatorPlayerOnThePath`
pub fn is_player_in_the_way(game: Game<Ask>) -> bool {
    game.is(Ask::HasEnemy)
        && game.is(Ask::IsPlayerEnemy)
        && game.is(Ask::IsPlayerVisible)
        && game.is(Ask::IsPlayerInTheWay)
}

/// `CStalkerPropertyEvaluatorShouldThrowGrenade`
pub fn should_throw_grenade(position: Vec3, now: u32, game: Game<Ask>) -> bool {
    let has = |property| game.of(Ask::Property, property as u32);
    if has(Property::StartedToThrowGrenade) {
        return true;
    }
    if !has(Property::InCover) && !has(Property::PositionHolded) && !has(Property::EnemyDetoured) {
        return false;
    }
    let not_too_often = game.number(Ask::LastThrowTime).wrapping_add(game.number(Ask::ThrowInterval)) < now;
    let is_near = || {
        let enemy = place(Ask::RememberedAt, |what, i| game.number_of(what, i));
        position.distance_to_sqr(enemy) < 10.0 * 10.0
    };
    // Only at people who are hidden and far enough away.
    let has_target = not_too_often
        && game.is(Ask::HasGrenade)
        && game.is(Ask::HasEnemy)
        && game.is(Ask::IsEnemyHuman)
        && !game.is(Ask::IsEnemyVisible)
        && game.is(Ask::IsEnemyRemembered)
        && !is_near()
        && game.is(Ask::MayGroupThrow);
    if !has_target {
        return false;
    }
    game.act(Ask::SetThrowTarget, 0);
    // With the grenade in the hands there is no way back.
    game.is(Ask::HoldsGrenade) || (game.is(Ask::IsThrowFree) && game.is(Ask::DoesScriptAllow))
}

/// `CDangerObject::EDangerType`
mod danger {
    pub const BULLET_RICOCHET: u32 = 0;
    pub const ATTACK_SOUND: u32 = 1;
    pub const ENTITY_ATTACKED: u32 = 2;
    pub const ENTITY_DEATH: u32 = 3;
    pub const FRESH_ENTITY_CORPSE: u32 = 4;
    pub const ATTACKED: u32 = 5;
    pub const GRENADE: u32 = 6;
    pub const ENEMY_SOUND: u32 = 7;
}

/// The kinds of danger that a planner asks for, `CStalkerPropertyEvaluatorDanger*`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Danger {
    /// From who knows where.
    Unknown,
    InDirection,
    Grenade,
    /// A grenade that has exploded.
    Exploded,
    /// A grenade that has not.
    ToExplode,
}

pub fn is_danger(kind: Danger, game: Game<Ask>) -> bool {
    if kind == Danger::ToExplode && game.is(Ask::IsAnimated) || !game.is(Ask::HasDanger) {
        return false;
    }
    let found = game.number(Ask::DangerType);
    match kind {
        Danger::Unknown => {
            matches!(found, danger::BULLET_RICOCHET | danger::ENTITY_DEATH | danger::FRESH_ENTITY_CORPSE)
        }
        Danger::InDirection => matches!(
            found,
            danger::ATTACK_SOUND | danger::ENTITY_ATTACKED | danger::ATTACKED | danger::ENEMY_SOUND
        ),
        Danger::Grenade => found == danger::GRENADE,
        Danger::Exploded => found == danger::GRENADE && !game.is(Ask::IsGrenadeThere),
        Danger::ToExplode => found == danger::GRENADE && game.is(Ask::IsGrenadeThere),
    }
}

/// `CStalkerPropertyEvaluatorDangerUnknownCoverActual`: is the cover still the best? If not the
/// stalker gets another one.
pub fn is_cover_good(game: Game<Ask>) -> bool {
    if !game.is(Ask::HasDanger) {
        return false;
    }
    if !game.is(Ask::HasCover) {
        game.act(Ask::SearchFromHere, 0);
    }
    if !game.of(Ask::Property, Property::CoverReached as u32) && game.is(Ask::HasArrived) {
        game.act(Ask::SearchFromHere, 0);
    }
    if game.is(Ask::HasFoundCover) && !game.is(Ask::HasCover) {
        game.act(Ask::ForgetFoundCover, 0);
    }

    let mut is_good = false;
    for is_first in [true, false] {
        let mut found = game.number_of(Ask::FindCover, 10f32.to_bits());
        if found == 0 {
            found = game.number_of(Ask::FindCover, 30f32.to_bits());
        }
        if !is_first {
            break;
        }
        if found == 1 || (found == 0 && !game.is(Ask::HasCover)) {
            is_good = true;
            break;
        }
        if found != 0 && game.is(Ask::HasCover) {
            let at = |what| place(what, |what, i| game.number_of(what, i));
            if at(Ask::FoundCoverAt).distance_to_sqr(at(Ask::CoverAt)) <= 1.0 {
                game.act(Ask::KeepCover, 0);
                is_good = true;
                break;
            }
        }
        if game.is(Ask::IsSearchFromHere) {
            break;
        }
        game.act(Ask::SearchFromHere, 0);
    }
    game.act(Ask::TakeCover, 0);
    if !is_good {
        game.act(Ask::LeaveCover, 0);
    }
    is_good
}

/// `can_fire_at_enemy_evaluator`
pub fn can_fire_from_smart_cover(game: Game<Ask>) -> bool {
    game.is(Ask::HasOrders) || game.is(Ask::HasFirePosition) || game.is(Ask::IsEnemyInView)
}

/// `idle_time_interval_passed_evaluator` and `lookout_time_interval_passed_evaluator`: does the
/// stalker go on being idle, or looking out if `is_idle` is not set? Otherwise the other begins.
pub fn goes_on(is_idle: bool, interval: &mut u32, now: u32, game: Game<Ask>) -> bool {
    if game.is(Ask::IsIdle) != is_idle {
        return false;
    }
    if now <= game.number(Ask::Since).wrapping_add(*interval) {
        return true;
    }
    game.act(Ask::BeginOther, 0);
    *interval = game.number(Ask::NewInterval);
    game.act(Ask::SetIdle, !is_idle as u32);
    false
}

/// What a group last decided, `CGroupHierarchyHolder`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Decision {
    pub time: u32,
    /// 0 to 3: attack, for sure or less so. 4: retreat.
    pub action: u32,
}

/// `dwfChooseAction`: the first of the four chances that the group reaches with those members who
/// are up to `max_distance` away. Within `refresh_time` it stays with what it decided last.
pub fn choose(
    decision: &mut Decision,
    now: u32,
    refresh_time: u32,
    chances: &[f32; 4],
    (position, max_distance, is_stalker): (Vec3, f32, bool),
    game: Game<Ask>,
) -> u32 {
    if now.wrapping_sub(decision.time) < refresh_time {
        return decision.action.min(4);
    }
    let counts = |k: &u32| {
        let k = *k;
        let at = || place(Ask::MemberAt, |what, i| game.ask(what, k, i));
        game.of(Ask::IsMemberThere, k)
            && position.distance_to(at()) < max_distance
            && (!is_stalker
                || !game.of(Ask::IsMemberStalker, k)
                || game.of(Ask::IsMemberFighting, k)
                || game.of(Ask::IsMemberMe, k))
    };
    let members: Vec<u32> = (0..game.number(Ask::MemberCount)).filter(counts).collect();
    let action = chances.iter().position(|chance| can_win(&members, *chance, game)).unwrap_or(4) as u32;
    *decision = Decision { time: now, action };
    action
}

/// `bfGetActionSuccessProbability`: do the members win against all enemies with that chance? One
/// member after the other takes on as many enemies as he can, or some take on one together.
///
/// Kept from C++: a member goes on against the same enemy instead of the next ones, and after
/// somebody who is dead one more is left out.
fn can_win(members: &[u32], chance: f32, game: Game<Ask>) -> bool {
    let enemies = game.number(Ask::EnemyCount) as usize;
    let choose_member = |i: usize| game.of(Ask::ChooseMember, members[i]);
    let choose_enemy = |e: usize| game.of(Ask::ChooseEnemy, e as u32);
    let victory = || game.float(Ask::Victory) / 100.0;
    // `enemy` is whom they fight, `beaten` how many are done with.
    let (mut i, mut beaten, mut enemy) = (0, 0, 0);
    while i < members.len() && beaten < enemies {
        if !choose_member(i) {
            i += 1;
            continue;
        }
        if !choose_enemy(enemy) {
            beaten += 1;
            enemy += 1;
            continue;
        }
        let now = victory();
        if now > chance {
            let mut all = now;
            beaten += 1;
            while beaten < enemies {
                if !choose_enemy(enemy) {
                    beaten += 2;
                    enemy += 1;
                    continue;
                }
                let now = victory();
                if all * now < chance {
                    i += 1;
                    break;
                }
                all *= now;
                beaten += 1;
            }
        } else {
            let mut all_lose = 1.0 - now;
            i += 1;
            while i < members.len() {
                if !choose_member(i) {
                    i += 2;
                    continue;
                }
                let loses = 1.0 - victory();
                if all_lose * loses < 1.0 - chance {
                    enemy += 1;
                    beaten += 1;
                    break;
                }
                all_lose *= loses;
                i += 1;
            }
        }
    }
    beaten >= enemies
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn a_fight_goes_on_for_a_while() {
        let game = |what: Ask, _: u32, _: u32| if what == Ask::LastEnemyTime { 1000 } else { 0 };
        assert!(has_enemies(1499, 500, Game(&game)));
        assert!(!has_enemies(1500, 500, Game(&game)));
    }

    #[test]
    fn a_full_magazine_is_enough() {
        let ready = |ammo: u32, size: u32| {
            let game = move |what: Ask, _: u32, _: u32| match what {
                Ask::Ammo => ammo,
                Ask::MagazineSize => size,
                Ask::IsReloading => 0,
                _ => 1,
            };
            is_ready_to_kill(6, Game(&game))
        };
        assert!(ready(7, 30));
        assert!(!ready(6, 30));
        assert!(ready(2, 5));
    }

    #[test]
    fn finds_the_better_cover_and_takes_it() {
        let log = RefCell::new(vec![]);
        let game = |what: Ask, a: u32, _: u32| {
            log.borrow_mut().push(what);
            match what {
                Ask::HasDanger | Ask::HasCover | Ask::IsSearchFromHere => 1,
                Ask::FindCover => 2,
                Ask::FoundCoverAt => (a as f32 * 5.0).to_bits(),
                _ => 0,
            }
        };
        assert!(!is_cover_good(Game(&game)));
        assert_eq!(log.borrow()[log.borrow().len() - 2..], [Ask::TakeCover, Ask::LeaveCover]);
    }

    /// Everybody is alive and wins with `percent`.
    fn wins(members: u32, enemies: u32, percent: f32, chance: f32) -> bool {
        let all: Vec<u32> = (0..members).collect();
        let game = |what: Ask, _: u32, _: u32| match what {
            Ask::EnemyCount => enemies,
            Ask::Victory => percent.to_bits(),
            _ => 1,
        };
        can_win(&all, chance, Game(&game))
    }

    #[test]
    fn more_members_win() {
        assert!(wins(1, 1, 60.0, 0.5));
        assert!(!wins(1, 1, 40.0, 0.5));
        assert!(wins(2, 1, 40.0, 0.5));
        assert!(!wins(1, 2, 60.0, 0.5));
        assert!(wins(2, 0, 0.0, 0.5));
    }

    #[test]
    fn a_decision_stays_for_a_while() {
        let asked = Cell::new(0);
        let game = |_: Ask, _: u32, _: u32| {
            asked.set(asked.get() + 1);
            0
        };
        let mut decision = Decision { time: 100, action: 7 };
        let me = (Vec3::ZERO, 300.0, true);
        assert_eq!(choose(&mut decision, 2099, 2000, &[0.5; 4], me, Game(&game)), 4);
        assert_eq!(asked.get(), 0);
        assert_eq!(choose(&mut decision, 2100, 2000, &[0.5; 4], me, Game(&game)), 0); // no enemies
        assert_eq!(decision, Decision { time: 2100, action: 0 });
    }
}

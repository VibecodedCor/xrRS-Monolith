//! When a state may start, and when it has ended.

use super::next::is_hungry;
use super::state::*;
use super::{own, Ask, Mind, Mutant, Rule, Setting, NOWHERE};
use crate::math::scalar::deg2rad;
use crate::math::Vec3;

/// `EnemyFlags`: what is known about the enemy
mod known {
    pub const GOES_FARTHER_FAST: u32 = 1 << 5;
    pub const IS_UNAWARE: u32 = 1 << 9;
    pub const NOTHING_YET: u32 = 1 << 12;
}

fn distance(from: Ask, to: Ask, game: Mutant) -> f32 {
    game.place(from).distance_to(game.place(to))
}

fn is_worth_a_run(game: Mutant) -> bool {
    let distance = game.float(Ask::EnemyDistance);
    !(distance > game.setting_of(Setting::RunAttackDistance))
        && !(distance < game.float(Ask::ReachMin))
        && game.faces_enemy(deg2rad(30.0))
}

/// Not if there are others, or if the enemy knows or runs.
fn may_steal(game: Mutant) -> bool {
    if !game.is(Ask::SeesEnemy) || game.number(Ask::Enemies) > 1 {
        return false;
    }
    let flags = game.number(Ask::EnemyFlags);
    if flags & known::NOTHING_YET == 0 && (flags & known::GOES_FARTHER_FAST != 0 || flags & known::IS_UNAWARE == 0) {
        return false;
    }
    if game.is(Ask::HearsDanger) || game.is(Ask::IsHit) {
        return false;
    }
    let distance = game.float(Ask::EnemyDistance);
    !(distance < 4.0) && !(distance > 15.0)
}

fn danger_place(game: Mutant) -> Vec3 {
    if game.is(Ask::IsHit) {
        game.place(Ask::HitPlace)
    } else if game.is(Ask::HearsDanger) {
        game.place(Ask::NoisePlace)
    } else {
        Vec3::ZERO
    }
}

fn has_corpse_at_home(game: Mutant) -> bool {
    game.is(Ask::HasCorpse) && game.is_at_home(game.place(Ask::CorpsePlace))
}

/// Is the corpse near enough to eat?
fn is_in_reach(bone: Ask, game: Mutant) -> bool {
    distance(bone, Ask::Place, game) + 0.5 < game.setting_of(Setting::CorpseDistance)
}

/// Is what it eats gone, or has it had enough?
fn is_eaten(bone: Ask, mind: &Mind, game: Mutant) -> bool {
    // Without the flag it is another corpse now.
    mind.is_over(20000)
        || mind.flag == 0
        || distance(bone, Ask::Place, game) > game.setting_of(Setting::CorpseDistance) + 0.5
}

/// Has it dragged the corpse to where it wants it or, if it wants it nowhere, `far_enough`?
fn is_dragged(far_enough: f32, mind: &Mind, game: Mutant) -> bool {
    let distance = mind.place.distance_to(game.place(Ask::Place));
    if mind.node != NOWHERE { distance < 2.0 } else { distance > far_enough }
}

/// May a state start?
pub(super) fn starts(rule: Rule, mind: &mut Mind, game: Mutant) -> bool {
    match rule {
        Rule::Melee => game.is(Ask::CanStrike) && game.is(Ask::SeesEnemy),
        Rule::Run => {
            let farthest = game.float(Ask::ReachMax);
            game.float(Ask::EnemyDistance) > farthest
        }
        Rule::RunAttack => is_worth_a_run(game),
        Rule::Camp => {
            if !game.is(Ask::FeelsFar) || !game.is(Ask::HasEnemy) {
                return false;
            }
            let enemy = game.place(Ask::EnemyKnownPlace);
            if game.place(Ask::Place).distance_to(enemy) < 20.0 {
                return false;
            }
            let node = game.cover(enemy, 10.0, 30.0);
            if node != NOWHERE {
                mind.node = node;
            }
            node != NOWHERE
        }
        Rule::StealOut => game.number(Ask::NodeEnemySeenFrom) != NOWHERE && !game.is(Ask::SeesEnemy),
        Rule::Steal => may_steal(game),
        Rule::HomeAttack => {
            !game.is(Ask::IsAtHomeLately) || (game.is(Ask::RunsHome) && !game.is(Ask::EnemyInReach))
        }
        Rule::HomeDanger => !game.is(Ask::IsAtHome) && !game.is_at_home(danger_place(game)),
        Rule::HomeRest => !game.is_in(Ask::AtMidHome, game.place(Ask::Place)),
        Rule::Restrictor => !game.is(Ask::MayStay),
        Rule::HittedHide => game.is(Ask::IsHit) && !game.is(Ask::HasEnemy),
        Rule::RestFun => has_corpse_at_home(game),
        Rule::Eat => has_corpse_at_home(game) && is_hungry(mind) && !game.is(Ask::CorpseIsLocked),
        Rule::Eating => is_in_reach(Ask::CorpseBone, game),
        Rule::GroupEat => {
            game.is(Ask::HasEaten)
                || (has_corpse_at_home(game) && is_hungry(mind) && !game.is(Ask::CorpseIsTaken))
        }
        Rule::GroupEating => is_in_reach(Ask::EatenBone, game),
        Rule::Help => {
            game.is(Ask::HearsHelp)
                && (!game.is(Ask::HasHome) || game.is_at_home(game.node_place(game.number(Ask::HelpNode))))
        }
        Rule::Terrain => {
            if !game.is(Ask::HasAlife) || game.is(Ask::IsPhantom) {
                return false;
            }
            game.act(Ask::DoSelectTask, 0);
            game.is(Ask::HasTerrain) && !game.is(Ask::HasArrived)
        }
        Rule::TerrainWalk => {
            if !game.is(Ask::HasTerrain) {
                return false;
            }
            game.act(Ask::DoTakeTask, 0);
            !game.is(Ask::IsTaskNode)
        }
        _ => own::starts(rule, mind, game),
    }
}

/// Has a state ended?
pub(super) fn ends(rule: Rule, mind: &Mind, game: Mutant) -> bool {
    let is_hit_since = |time: u32| game.number(Ask::HitAt) > time;
    match rule {
        Rule::Melee => game.is(Ask::StopsStriking),
        Rule::Run => {
            let nearest = game.float(Ask::ReachMin);
            game.float(Ask::EnemyDistance) < nearest
        }
        // The time is when it hit somebody.
        Rule::RunAttack => !game.is(Ask::MovesOnPath) || mind.time != 0,
        Rule::Camp => match mind.chosen {
            CAMP_STEAL_OUT => game.of(Ask::Ends, CAMP_STEAL_OUT),
            // The time is since when it camps.
            CAMP_CAMP if game.is(Ask::SeesEnemy) || is_hit_since(mind.time) => true,
            _ => distance(Ask::EnemyPlace, Ask::Place, game) < 5.0,
        },
        Rule::StealOut => {
            let node = game.number(Ask::NodeEnemySeenFrom);
            node == NOWHERE
                || game.is(Ask::SeesEnemy)
                || is_hit_since(mind.since)
                || mind.is_over(8000)
                || (game.place(Ask::Place).distance_to(game.node_place(node)) < 2.0 && game.is_path_end(0.0))
        }
        Rule::Steal => !may_steal(game),
        Rule::HomeAttack => {
            game.is(Ask::IsAtHomeLately) && !(game.is(Ask::RunsHome) && !game.is(Ask::EnemyInReach))
        }
        Rule::HomeDanger => {
            is_hit_since(mind.since) || (mind.flag != 0 && mind.before != NONE && mind.before != DANGER_HIDE)
        }
        Rule::HomeRest | Rule::FindRun => game.number(Ask::Node) == mind.node && !game.is(Ask::MovesOnPath),
        Rule::Restrictor => game.is(Ask::MayStay),
        Rule::FindAngry => mind.since.wrapping_add(4000) <= mind.now,
        // Three milliseconds: a slip of the original, which means seconds.
        Rule::HittedHide => {
            !(distance(Ask::Place, Ask::HitPlace, game) < 15.0) && !(mind.since as f32 + 3.0 > mind.now as f32)
        }
        Rule::HittedMoveOut => is_hit_since(mind.since) || distance(Ask::HitPlace, Ask::Place, game) < 3.0,
        Rule::RestFun => !game.is(Ask::HasCorpse) || mind.is_over(8000),
        // Without the flag it is another corpse now.
        Rule::Eat | Rule::GroupEat => mind.flag == 0 || !is_hungry(mind),
        Rule::Eating => is_eaten(Ask::CorpseBone, mind, game),
        Rule::GroupEating => {
            let gives_way = game.is(Ask::IsSquadActive)
                && !game.is(Ask::IsLeader)
                && distance(Ask::Place, Ask::LeaderPlace, game) < 5.0;
            if gives_way {
                game.act(Ask::DoAnimation, 6);
            }
            gives_way || is_eaten(Ask::EatenBone, mind, game)
        }
        Rule::Drag => is_dragged(20.0, mind, game),
        Rule::GroupDrag => is_dragged(game.float(Ask::HomeRadius), mind, game),
        Rule::PanicRun => {
            let distance = distance(Ask::Place, Ask::EnemyKnownPlace, game);
            let unseen_for = mind.now.wrapping_sub(game.number(Ask::EnemySeenAt));
            !(distance < 15.0) && unseen_for >= 15000
        }
        Rule::Help => mind.chosen == NONE,
        Rule::Terrain => !game.is(Ask::HasTerrain) || game.is(Ask::HasArrived),
        Rule::TerrainWalk => game.is(Ask::IsTaskNode),
        _ => own::ends(rule, mind, game),
    }
}

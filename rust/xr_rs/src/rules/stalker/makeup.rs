//! What the planners of stalkers are made of, from the `stalker_*_planner.cpp` files: what each asks about the world, and
//! what it can have done. What an action needs and changes is in [`plans`](crate::rules::plans). And what a planner does
//! by itself, besides having the best of its actions done.
//!
//! The order counts: scripts can list what a planner has, and random numbers are drawn in this order.

use super::{paths, sounds, Ask, Deed, DANGER, FIGHT, STAY};
use crate::rules::plans::{Act, Plan, Property};
use crate::rules::voices::Occasion;
use crate::rules::world::Question;
use crate::rules::Game;
use core::ffi::{c_char, CStr};

/// For how long he stays in a fight after its last enemy is gone
const WAIT_AFTER_FIGHT: u32 = 3000;

/// [`Does::inertia`] of who waits in an ambush: what the console says
pub const AMBUSH: u32 = u32::MAX;

/// One evaluator: how the answer to `question` is called, by its number and its name.
#[repr(C)]
pub struct Says {
    pub property: Property,
    pub question: Question,
    pub number: u32,
    pub name: *const c_char,
}

/// One action. It is a planner itself if `deed` is none.
#[repr(C)]
pub struct Does {
    pub act: Act,
    pub deed: u32,
    pub plan: u32,
    /// For how long it goes on at least, if it does not decide that when it begins
    pub inertia: u32,
    pub name: *const c_char,
}

#[repr(C)]
pub struct Makeup {
    says: *const Says,
    says_count: u32,
    does: *const Does,
    does_count: u32,
}

/// SAFETY: everything is constant.
unsafe impl Sync for Makeup {}

impl Makeup {
    pub fn says(&self) -> &'static [Says] {
        // SAFETY: both are parts of constants.
        unsafe { core::slice::from_raw_parts(self.says, self.says_count as usize) }
    }
    pub fn does(&self) -> &'static [Does] {
        // SAFETY: as above
        unsafe { core::slice::from_raw_parts(self.does, self.does_count as usize) }
    }
}

/// [`Does::deed`] of an action that is a planner
pub const NONE: u32 = u32::MAX;

const fn says(property: Property, question: Question, number: u32, name: &'static CStr) -> Says {
    Says { property, question, number, name: name.as_ptr() }
}

const fn noted(property: Property, name: &'static CStr) -> Says {
    says(property, Question::Noted, property as u32, name)
}

const fn does(act: Act, deed: Deed, name: &'static CStr) -> Does {
    does_for(act, deed, 0, name)
}

const fn does_for(act: Act, deed: Deed, inertia: u32, name: &'static CStr) -> Does {
    Does { act, deed: deed as u32, plan: NONE, inertia, name: name.as_ptr() }
}

const fn plans(act: Act, plan: Plan, name: &'static CStr) -> Does {
    Does { act, deed: NONE, plan: plan as u32, inertia: 0, name: name.as_ptr() }
}

const fn makeup(says: &'static [Says], does: &'static [Does]) -> Makeup {
    Makeup { says: says.as_ptr(), says_count: says.len() as u32, does: does.as_ptr(), does_count: does.len() as u32 }
}

static STALKER: Makeup = makeup(
    &[
        says(Property::AlreadyDead, Question::Always, 0, c"is_already_dead"),
        says(Property::PuzzleSolved, Question::Always, 0, c"is_zone_puzzle_solved"),
        says(Property::Alive, Question::IsAlive, 0, c"is_alive"),
        says(Property::Enemy, Question::HasEnemies, WAIT_AFTER_FIGHT, c"is_there_enemies"),
        says(Property::Danger, Question::HasDanger, 0, c"is_there_danger"),
        says(Property::Anomaly, Question::MindsAnomaly, 0, c"is_there_anomalies"),
        says(Property::Items, Question::HasItem, 0, c"is_there_items_to_pick_up"),
    ],
    &[
        plans(Act::DeathPlanner, Plan::Death, c"death_planner"),
        plans(Act::ALifePlanner, Plan::Alife, c"alife_planner"),
        plans(Act::CombatPlanner, Plan::Combat, c"combat_planner"),
        plans(Act::DangerPlanner, Plan::Danger, c"danger_planner"),
        plans(Act::AnomalyPlanner, Plan::Anomaly, c"anomaly_planner"),
        does(Act::GatherItems, Deed::GatherItems, c"gather_items"),
    ],
);

static DEATH: Makeup = makeup(
    &[
        says(Property::PuzzleSolved, Question::Always, 0, c"resurrecting"),
        noted(Property::Dead, c"completely dead"),
    ],
    &[
        does(Act::Dying, Deed::Die, c"dying"),
        does(Act::Dead, Deed::LieStill, c"dead"),
    ],
);

static ALIFE: Makeup = makeup(
    &[
        says(Property::PuzzleSolved, Question::Always, 0, c"zone puzzle solved"),
        says(Property::SmartTerrainTask, Question::HasTask, 0, c"under smart terrain"),
        says(Property::ALife, Question::HasALife, 0, c"ALife Simulator"),
    ],
    &[
        does(Act::ALifeEmulation, Deed::LiveOn, c"free_no_alife"),
        does(Act::SmartTerrainTask, Deed::SmartTerrain, c"smart terrain : get task location"),
        does(Act::SolveZonePuzzle, Deed::SolvePuzzle, c"solve_zone_puzzle"),
    ],
);

static COMBAT: Makeup = makeup(
    &[
        says(Property::PureEnemy, Question::HasEnemies, 0, c"is_there_enemies"),
        says(Property::Enemy, Question::HasEnemies, WAIT_AFTER_FIGHT, c"is_there_enemies_delayed"),
        says(Property::SeeEnemy, Question::SeesEnemy, 0, c"see enemy"),
        says(Property::EnemySeeMe, Question::DoesEnemySeeMe, 0, c"enemy see me"),
        says(Property::ItemToKill, Question::HasItemToKill, 0, c"item to kill"),
        says(Property::ItemCanKill, Question::CanItemKill, 0, c"item can kill"),
        says(Property::FoundItemToKill, Question::HasFoundItemToKill, 0, c"found item to kill"),
        says(Property::FoundAmmo, Question::HasFoundAmmo, 0, c"found ammo"),
        says(Property::ReadyToKill, Question::IsReadyToKill, 0, c"ready to kill"),
        says(Property::ReadyToDetour, Question::IsReadyToDetour, 0, c"ready to detour"),
        says(Property::Panic, Question::Panics, 0, c"panic"),
        says(Property::DangerGrenade, Question::WillGrenadeExplode, 0, c"is there grenade to explode"),
        says(Property::EnemyWounded, Question::IsEnemyWounded, 0, c"is enemy wounded"),
        says(Property::PlayerOnThePath, Question::IsPlayerInTheWay, 0, c"player on the path"),
        says(Property::EnemyCriticallyWounded, Question::IsEnemyDying, 0, c"enemy_critically_wounded"),
        says(Property::TooFarToKillEnemy, Question::IsTooFarToKill, 0, c"too far to kill"),
        noted(Property::InCover, c"in cover"),
        noted(Property::LookedOut, c"looked out"),
        noted(Property::PositionHolded, c"position holded"),
        noted(Property::EnemyDetoured, c"enemy detoured"),
        noted(Property::UseSuddenness, c"use suddenness"),
        says(
            Property::CriticallyWounded,
            Question::FirstNoted,
            Property::CriticallyWounded as u32,
            c"critically wounded",
        ),
        says(
            Property::KilledWounded,
            Question::FirstNoted,
            Property::KilledWounded as u32,
            c"killed critically wounded",
        ),
        says(Property::ShouldThrowGrenade, Question::ShouldThrowGrenade, 0, c"should throw grenade"),
        says(Property::LowCover, Question::Always, 0, c"using low cover"),
        says(Property::InSmartCover, Question::IsInSmartCover, 0, c"in smart cover"),
    ],
    &[
        does(Act::GetItemToKill, Deed::GetItemToKill, c"get_item_to_kill"),
        does(Act::MakeItemKilling, Deed::MakeItemKilling, c"make_item_killing"),
        does(Act::RetreatFromEnemy, Deed::Retreat, c"retreat_from_enemy"),
        does(Act::GetReadyToKill, Deed::GetReadyToKill, c"get_ready_to_kill"),
        does(Act::GetReadyToDetour, Deed::GetReadyToDetour, c"get_ready_to_detour"),
        does(Act::KillEnemy, Deed::KillEnemy, c"kill_enemy"),
        does(Act::TakeCover, Deed::TakeCover, c"take_cover"),
        does(Act::LookOut, Deed::LookOut, c"look_out"),
        does(Act::HoldPosition, Deed::HoldPosition, c"hold_position"),
        does(Act::DetourEnemy, Deed::Detour, c"detour_enemy"),
        plans(Act::SearchEnemy, Plan::Search, c"search enemy planner"),
        does(Act::KillEnemyIfNotVisible, Deed::KillEnemy, c"kill_if_not_visible"),
        does(Act::KillEnemyIfCriticallyWounded, Deed::KillEnemy, c"kill_if_critically_wounded"),
        does(Act::PostCombatWait, Deed::WaitAfterFight, c"post_combat_wait"),
        does(Act::HideFromGrenade, Deed::HideFromGrenade, c"hide from grenade"),
        does(Act::SuddenAttack, Deed::SuddenAttack, c"sudden attack"),
        does(
            Act::KillEnemyIfPlayerOnThePath,
            Deed::KillPlayerInTheWay,
            c"kill enemy, if player is on my path",
        ),
        plans(Act::KillWoundedEnemy, Plan::KillWounded, c"kill wounded enemy"),
        does(Act::CriticallyWounded, Deed::CriticalHit, c"critical hit"),
        does(Act::ThrowGrenade, Deed::ThrowGrenade, c"throw_grenade"),
        plans(Act::GetDistance, Plan::GetDistance, c"get distance"),
        plans(Act::LowCover, Plan::LowCover, c"use low cover"),
        does(Act::InSmartCover, Deed::FightFromSmartCover, c"smart_cover"),
    ],
);

static DANGERS: Makeup = makeup(
    &[
        says(Property::Danger, Question::HasDanger, 0, c"danger"),
        says(Property::DangerUnknown, Question::IsDangerUnknown, 0, c"danger unknown"),
        says(Property::DangerInDirection, Question::IsDangerInDirection, 0, c"danger in direction"),
        says(Property::DangerGrenade, Question::IsDangerGrenade, 0, c"danger with grenade"),
        says(Property::DangerBySound, Question::Always, 0, c"danger by sound"),
    ],
    &[
        plans(Act::DangerUnknownPlanner, Plan::DangerUnknown, c"danger unknown planner"),
        plans(Act::DangerInDirectionPlanner, Plan::DangerInDirection, c"danger in direction planner"),
        plans(Act::DangerGrenadePlanner, Plan::DangerGrenade, c"danger grenade planner"),
        plans(Act::DangerBySoundPlanner, Plan::DangerBySound, c"danger by sound planner"),
    ],
);

static DANGER_UNKNOWN: Makeup = makeup(
    &[
        says(Property::Danger, Question::HasDanger, 0, c"danger"),
        says(Property::CoverActual, Question::IsCoverGood, 0, c"danger unknown : cover actual"),
        noted(Property::CoverReached, c"danger unknown : cover reached"),
        noted(Property::LookedAround, c"danger unknown : looked around"),
    ],
    &[
        does(Act::DangerUnknownTakeCover, Deed::UnknownTakeCover, c"take cover"),
        does(Act::DangerUnknownLookAround, Deed::UnknownLookAround, c"look around"),
        does(Act::DangerUnknownSearchEnemy, Deed::UnknownSearch, c"search"),
    ],
);

static DANGER_IN_DIRECTION: Makeup = makeup(
    &[
        says(Property::Danger, Question::HasDanger, 0, c"danger"),
        noted(Property::InCover, c"in cover"),
        noted(Property::LookedOut, c"looked out"),
        noted(Property::PositionHolded, c"position is held"),
        noted(Property::EnemyDetoured, c"danger is detoured"),
    ],
    &[
        does(Act::DangerInDirectionTakeCover, Deed::DirectionTakeCover, c"take cover"),
        does(Act::DangerInDirectionLookOut, Deed::DirectionLookOut, c"look out"),
        does(Act::DangerInDirectionHoldPosition, Deed::DirectionHold, c"hold position"),
        does(Act::DangerInDirectionDetourEnemy, Deed::DirectionDetour, c"detour"),
        does(Act::DangerInDirectionSearchEnemy, Deed::DirectionSearch, c"search"),
    ],
);

static DANGER_GRENADE: Makeup = makeup(
    &[
        says(Property::Danger, Question::HasDanger, 0, c"danger"),
        says(Property::CoverActual, Question::IsCoverGood, 0, c"danger grenade : cover actual"),
        noted(Property::CoverReached, c"danger grenade : cover reached"),
        says(Property::GrenadeExploded, Question::HasGrenadeExploded, 0, c"grenade exploded"),
        noted(Property::LookedAround, c"danger grenade : looked around"),
    ],
    &[
        does(Act::DangerGrenadeTakeCover, Deed::GrenadeTakeCover, c"take cover"),
        does(Act::DangerGrenadeWaitForExplosion, Deed::GrenadeWait, c"wait for explosion"),
        does(
            Act::DangerGrenadeTakeCoverAfterExplosion,
            Deed::GrenadeTakeCoverAfter,
            c"take cover after explosion",
        ),
        does(Act::DangerGrenadeLookAround, Deed::GrenadeLookAround, c"look around"),
        does(Act::DangerGrenadeSearch, Deed::StandStill, c"search"),
    ],
);

static DANGER_BY_SOUND: Makeup = makeup(
    &[
        says(Property::Danger, Question::HasDanger, 0, c"danger"),
        says(Property::DangerUnknown, Question::Always, 0, c"fake"),
    ],
    &[does(Act::DangerUnknownTakeCover, Deed::StandStill, c"fake")],
);

static ANOMALY: Makeup = makeup(
    &[
        says(Property::InsideAnomaly, Question::MindsBeingInAnomaly, 0, c"inside anomaly"),
        says(Property::Anomaly, Question::MindsAnomaly, 0, c"undetected anomaly"),
    ],
    &[
        does(Act::GetOutOfAnomaly, Deed::LeaveAnomaly, c"get_out_of_anomaly"),
        does(Act::DetectAnomaly, Deed::DetectAnomaly, c"detect_anomaly"),
    ],
);

static GET_DISTANCE: Makeup = makeup(
    &[
        noted(Property::InCover, c"in cover"),
        says(Property::TooFarToKillEnemy, Question::IsTooFarToKill, 0, c"too far to kill"),
    ],
    &[
        does(Act::RunToCover, Deed::RunToCover, c"run to cover"),
        does(Act::WaitInCover, Deed::WaitInCover, c"wait in cover"),
    ],
);

static KILL_WOUNDED: Makeup = makeup(
    &[
        says(Property::Enemy, Question::HasEnemies, 0, c"is_there_enemies_delayed"),
        says(Property::WoundedEnemyReached, Question::HasReachedEnemy, 0, c"is enemy reached"),
        noted(Property::WoundedEnemyPrepared, c"is enemy prepared"),
        noted(Property::WoundedEnemyAimed, c"is enemy aimed"),
        noted(Property::PausedAfterKill, c"is paused after enemy kill"),
    ],
    &[
        does(Act::ReachWoundedEnemy, Deed::ReachWounded, c"reach wounded enemy"),
        does_for(Act::AimWoundedEnemy, Deed::AimWounded, 1000, c"aim at wounded enemy"),
        does(Act::PrepareWoundedEnemy, Deed::PrepareWounded, c"prepare wounded enemy"),
        does(Act::KillWoundedEnemy, Deed::KillWounded, c"kill wounded enemy"),
        does_for(Act::PauseAfterKill, Deed::PauseAfterKill, 1000, c"pause after kill"),
    ],
);

static LOW_COVER: Makeup = makeup(
    &[
        says(Property::LowCover, Question::Always, 1, c"using low cover"),
        says(Property::ReadyToKill, Question::IsReadyToKill, 0, c"ready to kill"),
        says(Property::SeeEnemy, Question::SeesEnemy, 0, c"see enemy"),
    ],
    &[
        does(Act::GetReadyToKill, Deed::LowCoverReady, c"get_ready_to_kill"),
        does(Act::KillEnemy, Deed::LowCoverKill, c"kill_enemy"),
        does(Act::HoldPosition, Deed::LowCoverHold, c"hold_position"),
    ],
);

static SEARCH: Makeup = makeup(
    &[
        says(Property::PureEnemy, Question::Always, 1, c"is_there_enemies_delayed"),
        noted(Property::EnemyLocationReached, c"enemy location reached"),
        noted(Property::AmbushLocationReached, c"ambush location reached"),
    ],
    &[
        does(Act::ReachEnemyLocation, Deed::ReachEnemyPlace, c"reach enemy location"),
        does(Act::ReachAmbushLocation, Deed::ReachAmbush, c"reach ambush location"),
        does_for(Act::HoldAmbushLocation, Deed::HoldAmbush, AMBUSH, c"hold ambush location"),
    ],
);

/// Null if there is no such planner of stalkers.
const ALL: [(Plan, &Makeup); 14] = [
    (Plan::Stalker, &STALKER),
    (Plan::Death, &DEATH),
    (Plan::Alife, &ALIFE),
    (Plan::Combat, &COMBAT),
    (Plan::Danger, &DANGERS),
    (Plan::DangerUnknown, &DANGER_UNKNOWN),
    (Plan::DangerInDirection, &DANGER_IN_DIRECTION),
    (Plan::DangerGrenade, &DANGER_GRENADE),
    (Plan::DangerBySound, &DANGER_BY_SOUND),
    (Plan::Anomaly, &ANOMALY),
    (Plan::GetDistance, &GET_DISTANCE),
    (Plan::KillWounded, &KILL_WOUNDED),
    (Plan::LowCover, &LOW_COVER),
    (Plan::Search, &SEARCH),
];

pub fn of(plan: Plan) -> Option<&'static Makeup> {
    ALL.iter().find(|(of, _)| *of == plan).map(|(_, makeup)| *makeup)
}

/// The plan of a stalker with this number
pub fn plan(number: u32) -> Option<Plan> {
    ALL.iter().map(|(plan, _)| *plan).find(|plan| *plan as u32 == number)
}

/// When a planner does something by itself
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlanMoment {
    /// It gets its evaluators and actions.
    Made,
    Begins,
    /// Before and after it chooses an action and has it done
    Goes,
    Went,
    Ends,
}

/// What a planner does by itself. [`Ask::SetFightProperty`] is for what the planner above it has noted. `is_loaded`: it
/// begins in the middle of what was saved.
pub fn act(plan: Plan, moment: PlanMoment, is_loaded: bool, game: Game<Ask>) {
    use PlanMoment::*;
    match (plan, moment) {
        (Plan::Death, Made) => game.set(Property::Dead, false),

        (Plan::Anomaly, Made) => {
            game.set(Property::Anomaly, false);
            game.set_fight(Property::Anomaly, false);
        }
        (Plan::Anomaly, Went) => game.set_fight(Property::Anomaly, game.has(Property::Anomaly)),

        (Plan::Combat, Made) => {
            game.set(Property::UseCrouchToLookOut, true);
            game.set(Property::StartedToThrowGrenade, false);
            begin_fight(game);
        }
        (Plan::Combat, Begins) => alarm(is_loaded, game),
        (Plan::Combat, Went) => react(game),
        (Plan::Combat, Ends) => {
            if !game.is(Ask::IsAlive) {
                return;
            }
            game.act(Ask::SetDangerTime, game.number(Ask::Now).wrapping_add(3000));
            game.do_it(Ask::LeaveFight);
            game.act(Ask::SetTriggerHeld, 0);
            game.do_it(Ask::KeepWeapon);
        }

        (Plan::Danger, Begins) => {
            game.act(Ask::StopSounds, sounds::NO_HUMMING);
            game.do_it(Ask::LeaveGroupCover);
        }
        (Plan::Danger, Went) => react(game),
        (Plan::Danger, Ends) => {
            if game.is(Ask::IsAlive) && game.is(Ask::HasEnemy) {
                game.act(Ask::SetDangerTime, game.number(Ask::Now));
            }
        }
        (Plan::DangerUnknown, Begins) => {
            game.do_it(Ask::LeaveGroupCover);
            game.set_all(&[Property::CoverReached, Property::LookedAround], false);
        }
        (Plan::DangerInDirection, Begins) => {
            game.do_it(Ask::LeaveGroupCover);
            game.set_all(&FIGHT, false);
        }
        (Plan::DangerGrenade, Begins) => {
            game.set_all(&[Property::CoverReached, Property::LookedAround], false);
        }

        (Plan::GetDistance, Made) => {
            game.set(Property::InCover, false);
            game.do_it(Ask::ForgetCover);
        }

        (Plan::KillWounded, Made) => game.set(Property::WoundedEnemyPrepared, false),
        (Plan::KillWounded, Begins) => {
            const NOT_YET: [Property; 3] =
                [Property::WoundedEnemyPrepared, Property::WoundedEnemyAimed, Property::PausedAfterKill];
            game.set_all(&NOT_YET, false);
            game.set_fight(Property::KilledWounded, true);
        }
        (Plan::KillWounded, Ends) => {
            if game.is(Ask::HasEnemy) {
                game.set_fight(Property::KilledWounded, false);
                game.mental(DANGER);
            }
        }

        (Plan::LowCover, Begins) => {
            game.walk(STAY);
            game.do_it(Ask::StayNear);
            game.do_it(Ask::NoDirection);
            game.act(Ask::SetPathType, paths::LEVEL);
            game.do_it(Ask::SmoothPath);
            game.mental(DANGER);
            game.set(Property::InCover, true);
        }
        (Plan::LowCover, Goes) => {
            if game.is(Ask::IsRemembered) {
                game.is(Ask::BestCover);
            }
        }

        (Plan::Search, Begins) => {
            game.do_it(Ask::LeaveGroupCover);
            game.set_all(&[Property::EnemyLocationReached, Property::AmbushLocationReached], false);
        }
        _ => {}
    }
}

fn begin_fight(game: Game<Ask>) {
    game.set_all(&FIGHT, false);
    game.set(Property::UseSuddenness, true);
    game.set(Property::KilledWounded, false);
    game.set_fight(Property::CriticallyWounded, false);
}

/// `CStalkerCombatPlanner::initialize`
fn alarm(is_loaded: bool, game: Game<Ask>) {
    if !is_loaded {
        begin_fight(game);
    }
    game.set(Property::StartedToThrowGrenade, false);
    game.do_it(Ask::LeaveGroupCover);
    // His path was made for somebody who is calm, and the new one may not be ready yet.
    game.do_it(Ask::ClearPath);
    game.act(Ask::SetTriggerHeld, 1);
    if !is_loaded && game.is(Ask::HasEnemy) {
        game.set(Property::UseSuddenness, !game.is(Ask::DoesEnemySeeMe));
    }
    if game.is(Ask::IsSquadFighting) {
        game.set(Property::UseSuddenness, false);
    }
    game.say(Occasion::Alarm, [0, 0]);
    game.do_it(Ask::JoinFight);
}

fn react(game: Game<Ask>) {
    game.do_it(Ask::ReactToGrenades);
    game.do_it(Ask::ReactToDeaths);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::plans;
    use std::cell::RefCell;

    #[test]
    fn whatever_an_action_needs_has_an_answer() {
        for number in 0..=Plan::Search as u32 {
            let makeup = of(plan(number).unwrap()).unwrap();
            for one in makeup.does() {
                let operator = plans::operator(number, one.act as u32).expect("an action without rules");
                for (property, _) in operator.needs {
                    assert!(makeup.says().iter().any(|s| s.property as u32 == *property), "{number} {:?} {property}", one.act);
                }
                assert!((one.deed == NONE) != (one.plan == NONE));
                assert!(one.plan == NONE || plan(one.plan).is_some());
            }
        }
        assert!(of(Plan::SmartCover).is_none());
    }

    #[test]
    fn who_was_loaded_goes_on_where_he_was() {
        let sets = |is_loaded| {
            let log = RefCell::new(vec![]);
            let game = |what: Ask, a: u32, _: u32| {
                if what == Ask::SetProperty {
                    log.borrow_mut().push(a);
                }
                0
            };
            act(Plan::Combat, PlanMoment::Begins, is_loaded, Game(&game));
            log.into_inner()
        };
        assert_eq!(sets(true), [Property::StartedToThrowGrenade as u32]);
        assert!(sets(false).contains(&(Property::InCover as u32)));
    }
}

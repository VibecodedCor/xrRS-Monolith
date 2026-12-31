//! Which state comes next.

use super::state::*;
use super::{chimera, order, whole, Ask, Mind, Mutant, Rule, Setting, NOWHERE};

/// It has eaten long ago, or never.
pub(super) fn is_hungry(mind: &Mind) -> bool {
    mind.time == 0 || mind.time.wrapping_add(20000) < mind.now
}

pub(super) fn starts(id: u32, game: Mutant) -> bool {
    game.of(Ask::Starts, id)
}

pub(super) fn ends(id: u32, game: Mutant) -> bool {
    game.of(Ask::Ends, id)
}

/// A state that goes on until it ends
pub(super) fn goes_on(id: u32, mind: &Mind, game: Mutant) -> bool {
    if mind.before == id { !ends(id, game) } else { starts(id, game) }
}

/// A state that is only for the beginning
fn goes_first(id: u32, mind: &Mind, game: Mutant) -> bool {
    match mind.before {
        NONE => starts(id, game),
        before => before == id && !ends(id, game),
    }
}

/// The state a script wants, if there is one and it may start
pub(super) fn wanted(game: Mutant) -> Option<u32> {
    let id = game.number(Ask::Proposed);
    (id != NONE && game.of(Ask::HasState, id) && starts(id, game)).then_some(id)
}

fn runs_away(mind: &mut Mind, game: Mutant) -> bool {
    if mind.before == RUN_AWAY {
        if !ends(RUN_AWAY, game) {
            return true;
        }
        // Not again so soon
        mind.time = mind.now.wrapping_add(10000);
        return false;
    }
    !game.is(Ask::EnemyIsActor) && game.is(Ask::IsDespondent) && mind.time < mind.now
}

fn runs_and_strikes(mind: &Mind, game: Mutant) -> bool {
    game.is(Ask::MayRunAttack)
        && match mind.before {
            RUN => starts(RUN_ATTACK, game),
            before => before == RUN_ATTACK && !ends(RUN_ATTACK, game),
        }
}

fn attack(mind: &mut Mind, game: Mutant) -> u32 {
    let on_move = game.is(Ask::AttacksOnMove);
    if let Some(id) = wanted(game) {
        id
    } else if goes_on(ATTACK_HOME, mind, game) {
        ATTACK_HOME
    } else if goes_first(STEAL, mind, game) {
        STEAL
    } else if goes_first(CAMP, mind, game) {
        CAMP
    } else if game.number(Ask::EnemySeenAt).wrapping_add(12000) < mind.now {
        FIND_ENEMY
    } else if runs_away(mind, game) {
        RUN_AWAY
    } else if on_move {
        ON_RUN
    } else if runs_and_strikes(mind, game) {
        RUN_ATTACK
    } else if goes_on(MELEE, mind, game) {
        MELEE
    } else {
        RUN
    }
}

/// Where it has to be comes before how it rests.
fn has_to_be_elsewhere(mind: &Mind, game: Mutant) -> Option<u32> {
    [TERRAIN, TO_RESTRICTOR, REST_HOME].into_iter().find(|&id| goes_on(id, mind, game))
}

fn rest(mind: &mut Mind, game: Mutant) -> u32 {
    if let Some(id) = has_to_be_elsewhere(mind, game) {
        return id;
    }
    match game.number(Ask::Order) {
        order::REST => return SQUAD_REST,
        order::FOLLOW => return SQUAD_FOLLOW,
        _ => {}
    }
    if mind.time.wrapping_add(60000) > mind.now {
        REST_IDLE
    } else if mind.time.wrapping_add(90000) > mind.now {
        REST_WALK
    } else {
        mind.time = mind.now;
        REST_IDLE
    }
}

/// Eats if it is near enough, or else goes there.
fn eat_or_walk(game: Mutant) -> u32 {
    if starts(EAT_EAT, game) { EAT_EAT } else { EAT_WALK }
}

/// It has eaten, and walks away. A mutant that has eaten at time 0 is hungry still.
fn after_eating(mind: &mut Mind) -> u32 {
    mind.time = mind.now;
    if is_hungry(mind) { EAT_WALK } else { EAT_WALK_AWAY }
}

fn eat(mind: &mut Mind, game: Mutant) -> u32 {
    match mind.before {
        NONE => EAT_RUN,
        EAT_RUN => EAT_CHECK,
        EAT_CHECK if game.is(Ask::MayDrag) => EAT_DRAG,
        EAT_CHECK | EAT_DRAG | EAT_WALK => eat_or_walk(game),
        EAT_EAT => after_eating(mind),
        EAT_WALK_AWAY | EAT_REST => EAT_REST,
        _ => KEEP,
    }
}

/// Has a dog play an animation of its own, which is what the custom state is for.
fn animate(game: Mutant) -> u32 {
    game.act(Ask::DoCheckState, 0);
    CUSTOM
}

fn animate_with(number: u32, game: Mutant) -> u32 {
    game.act(Ask::DoAnimation, number);
    animate(game)
}

fn group_eat(mind: &mut Mind, game: Mutant) -> u32 {
    if game.is(Ask::ChecksState) {
        mind.time = mind.now.wrapping_add(20000);
        return animate(game);
    }
    if game.number(Ask::SavedState) == EAT_EAT {
        game.act(Ask::DoSaveState, NONE);
        game.act(Ask::DoRelease, 0);
        return EAT_EAT;
    }
    match mind.before {
        NONE => EAT_WALK,
        EAT_WALK => {
            if !ends(EAT_WALK, game) {
                EAT_WALK
            } else if game.is(Ask::MayDrag) && game.is(Ask::MayDragEaten) {
                EAT_DRAG
            } else {
                eat_or_walk(game)
            }
        }
        EAT_DRAG => {
            if !ends(EAT_DRAG, game) {
                EAT_DRAG
            } else if !starts(EAT_EAT, game) {
                EAT_WALK
            } else {
                game.act(Ask::DoAnimation, 15);
                game.act(Ask::DoSaveState, EAT_EAT);
                animate(game)
            }
        }
        EAT_EAT => after_eating(mind),
        _ => EAT_REST,
    }
}

/// In one to `most` steps
pub(super) fn later_by_steps(step: Setting, now: u32, most: u32, game: Mutant) -> u32 {
    let time = game.setting(step);
    now.wrapping_add(time).wrapping_add(game.number_of(Ask::Roll, most).wrapping_mul(time))
}

/// A dog lives (until `time`), then sleeps (until `later`), with a number for each animation in
/// between.
fn group_rest(mind: &mut Mind, game: Mutant) -> u32 {
    if let Some(id) = has_to_be_elsewhere(mind, game) {
        return id;
    }
    if game.number(Ask::SavedState) == REST_SLEEP {
        match game.number(Ask::Animation) {
            8 => game.act(Ask::DoAnimation, 13),
            14 => game.act(Ask::DoAnimation, 12),
            12 => {
                game.act(Ask::DoAnimation, 7);
                game.act(Ask::DoSaveState, NONE);
            }
            _ => {}
        }
        if game.is(Ask::ChecksState) {
            return animate(game);
        }
    }
    if mind.now < mind.later && game.number(Ask::SavedState) == REST_SLEEP && game.number(Ask::Animation) == 13 {
        return REST_SLEEP;
    }
    if mind.before == REST_SLEEP {
        if mind.now <= mind.later {
            return KEEP;
        }
        mind.time = later_by_steps(Setting::MinLife, mind.now, 10, game);
        return animate_with(14, game);
    }
    if mind.now > mind.time && game.is_in(Ask::AtMinHome, game.place(Ask::Place)) {
        game.act(Ask::DoAnimation, 8);
        game.act(Ask::DoSaveState, REST_SLEEP);
        mind.later = later_by_steps(Setting::MinSleep, mind.now, 5, game);
        return animate(game);
    }
    if game.number(Ask::SavedState) != REST_SLEEP && mind.before == CUSTOM {
        let number = game.number(Ask::Animation);
        if (8..12).contains(&number) {
            return animate_with(number + 1, game);
        }
    }
    if game.is(Ask::ChecksState) { animate(game) } else { REST_IDLE }
}

fn group_idle(mind: &Mind, game: Mutant) -> u32 {
    if game.number(Ask::SavedState) == REST_LOOK {
        game.act(Ask::DoSaveState, NONE);
        return REST_WALK;
    }
    match mind.before {
        NONE if mind.node != NOWHERE => REST_TO_COVER,
        REST_WALK => REST_TO_COVER,
        NONE | REST_TO_COVER => {
            game.act(Ask::DoSaveState, REST_LOOK);
            if game.is(Ask::HasJustEaten) {
                game.act(Ask::DoAnimation, 8);
                game.act(Ask::DoHasJustEaten, 0);
            } else {
                game.act(Ask::DoAnimation, game.number(Ask::RandomAnimation));
            }
            CUSTOM
        }
        _ => REST_WALK,
    }
}

/// Is it near whom it follows? How near that has to be changes.
fn is_close(whom: Ask, to: Ask, game: Mutant) -> bool {
    let distance = game.place(whom).distance_to(game.place(to));
    distance < game.between(2.0, 5.0 * 2.0)
}

/// The next state of `rule`, or [`KEEP`], [`AGAIN`].
pub(super) fn next(rule: Rule, mind: &mut Mind, game: Mutant) -> u32 {
    let before = mind.before;
    match rule {
        Rule::Attack => attack(mind, game),
        Rule::Rest => rest(mind, game),
        Rule::RestAlone => has_to_be_elsewhere(mind, game).unwrap_or(REST_WALK),
        Rule::Eat => eat(mind, game),
        Rule::GroupEat => group_eat(mind, game),
        Rule::GroupRest => group_rest(mind, game),
        Rule::GroupRestIdle => group_idle(mind, game),
        Rule::Camp => match before {
            NONE => CAMP_HIDE,
            CAMP_HIDE | CAMP_STEAL_OUT => CAMP_CAMP,
            CAMP_CAMP if starts(CAMP_STEAL_OUT, game) => CAMP_STEAL_OUT,
            CAMP_CAMP => CAMP_HIDE,
            _ => KEEP,
        },
        Rule::HomeDanger => match before {
            NONE => DANGER_HIDE,
            DANGER_HIDE => DANGER_LOOK,
            _ => DANGER_CAMP,
        },
        Rule::FindEnemy => match before {
            NONE => FIND_RUN,
            FIND_RUN => FIND_LOOK,
            FIND_LOOK => FIND_ANGRY,
            FIND_ANGRY | FIND_WALK => FIND_WALK,
            _ => KEEP,
        },
        Rule::RestIdle => match before {
            NONE if mind.node != NOWHERE => REST_TO_COVER,
            NONE | REST_TO_COVER => REST_LOOK,
            _ => REST_IDLE,
        },
        Rule::SquadRest if game.of(Ask::Roll, 2) => SQUAD_REST_IDLE,
        Rule::SquadRest => SQUAD_REST_WALK,
        Rule::SquadFollow if is_close(Ask::OrderPlace, Ask::Place, game) => SQUAD_FOLLOW_IDLE,
        Rule::SquadFollow => SQUAD_FOLLOW_WALK,
        Rule::Controlled => CONTROLLED_FOLLOW,
        Rule::ControlledFollow if is_close(Ask::Place, Ask::FollowedPlace, game) => FOLLOW_WAIT,
        Rule::ControlledFollow => FOLLOW_WALK,
        Rule::Terrain => match before {
            NONE if starts(TERRAIN_GAME_PATH, game) => TERRAIN_GAME_PATH,
            NONE | TERRAIN_GAME_PATH => TERRAIN_LEVEL_PATH,
            _ => TERRAIN_WAIT,
        },
        Rule::TerrainForced => {
            if !game.is(Ask::HasTerrain) || game.is(Ask::HasArrived) {
                TERRAIN_WAIT
            } else if game.is(Ask::IsSameTask) {
                KEEP
            } else {
                game.act(Ask::DoTakeTask, 0);
                AGAIN
            }
        }
        Rule::Panic if starts(PANIC_HOME, game) => PANIC_HOME,
        Rule::Panic if before == PANIC_RUN => PANIC_LOOK,
        Rule::Panic => PANIC_RUN,
        Rule::PanicForced => {
            let sees_danger = || {
                game.number(Ask::EnemySeenAt) == mind.now || game.number(Ask::HitAt).wrapping_add(5000) > mind.now
            };
            if mind.chosen == PANIC_LOOK && sees_danger() { PANIC_RUN } else { KEEP }
        }
        Rule::HearDanger if starts(HEAR_HOME, game) => HEAR_HOME,
        Rule::HearDanger => match before {
            NONE => HEAR_HIDE,
            HEAR_HIDE => HEAR_LOOK,
            _ => HEAR_SCARED,
        },
        Rule::HearInteresting if before == NONE && starts(HEAR_GO, game) => HEAR_GO,
        Rule::HearInteresting => HEAR_LOOK_AROUND,
        Rule::Help => match before {
            NONE => HELP_GO,
            HELP_GO => HELP_LOOK_AROUND,
            _ => KEEP,
        },
        Rule::Hitted if starts(HITTED_HOME, game) => HITTED_HOME,
        Rule::Hitted if before == HITTED_HIDE => HITTED_MOVE_OUT,
        Rule::Hitted => HITTED_HIDE,
        Rule::GroupHearDanger => {
            mind.flag = 0;
            if starts(HEAR_HOME, game) {
                return HEAR_HOME;
            }
            if game.has_order(order::REST) {
                return if game.is(Ask::IsLeader) { HEAR_HIDE } else { SQUAD };
            }
            game.act(Ask::DoLead, 0);
            // And the squad gets new commands once it hides.
            mind.flag = 1;
            HEAR_HIDE
        }
        Rule::Threaten => chimera::threatens(mind, game),
        _ => whole::next(rule, mind, game).unwrap_or(KEEP),
    }
}

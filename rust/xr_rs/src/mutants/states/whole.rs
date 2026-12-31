//! What each kind of mutant does as a whole: attack, flee, listen, eat or rest.

use super::next::{ends, goes_on, starts, wanted};
use super::state::*;
use super::{Ask, Mind, Mutant, Rule};
use crate::math::Vec3;

/// `EDangerType`: what a mutant thinks of its enemy
mod danger {
    pub const WEAK: u32 = 0;
    pub const STRONG: u32 = 2;
}

/// May it do that, or go on with it? If it is what the mutant did before, whatever it does now has to
/// go on: a script may have it do something else.
fn may_go_on(id: u32, mind: &Mind, game: Mutant) -> bool {
    if mind.before == id { !ends(mind.chosen, game) } else { starts(id, game) }
}

fn fights_or_flees(game: Mutant) -> u32 {
    match game.number(Ask::Danger) {
        danger::STRONG => PANIC,
        danger::WEAK => ATTACK,
        _ => NONE,
    }
}

fn meets_enemy(rule: Rule, mind: &Mind, game: Mutant) -> u32 {
    if rule == Rule::WholeBloodsucker && goes_on(VAMPIRE, mind, game) {
        return VAMPIRE;
    }
    if let Some(id) = wanted(game) {
        return id;
    }
    match rule {
        // They fear nothing.
        Rule::WholeZombie | Rule::WholeController => ATTACK,
        Rule::WholeFlesh => {
            if game.number(Ask::Danger) == danger::STRONG && !game.is(Ask::IsHit) { PANIC } else { ATTACK }
        }
        _ => fights_or_flees(game),
    }
}

/// What it does about a sound, if it hears one
fn hears(rule: Rule, game: Mutant) -> Option<u32> {
    let both = [(Ask::Hears, HEAR), (Ask::HearsDanger, HEAR_DANGER)];
    let [interesting, danger] = both;
    let sounds = match rule {
        Rule::WholeChimera | Rule::WholeCat => [danger, interesting],
        Rule::WholeTushkano | Rule::WholeFracture => both.map(|(sound, _)| (sound, HEAR_DANGER)),
        Rule::WholeZombie => both.map(|(sound, _)| (sound, HEAR)),
        _ => both,
    };
    sounds.into_iter().find(|&(sound, _)| game.is(sound)).map(|(_, id)| id)
}

/// A dog attacks who comes too near to it or to its home.
fn defends_home(game: Mutant) -> bool {
    if !game.is(Ask::HasEnemy) {
        return false;
    }
    let enemy: Vec3 = game.place(Ask::EnemyPlace);
    let mut defends = false;
    if game.is(Ask::HasSquad) {
        if game.is_in(Ask::AtMinHome, enemy) {
            game.act(Ask::DoHomeInDanger, 0);
        }
        if game.place(Ask::Place).distance_to(enemy) < 6.0 {
            game.act(Ask::DoHomeInDanger, 0);
        }
        defends = game.is(Ask::IsHomeInDanger);
    }
    game.is_in(Ask::AtMidHome, enemy) || defends
}

fn dog(mind: &Mind, game: Mutant) -> u32 {
    let defends = defends_home(game);
    if game.is(Ask::IsControlled) {
        return CONTROLLED;
    }
    if let Some(id) = wanted(game) {
        return id;
    }
    if defends {
        return match fights_or_flees(game) {
            // Three of them fear nobody.
            PANIC if game.number(Ask::SquadSize) > 2 => ATTACK,
            id => id,
        };
    }
    if game.is(Ask::IsHit) {
        let is_new = mind.chosen != HITTED && mind.now < game.number(Ask::HitAt).wrapping_add(1000);
        if is_new && game.is(Ask::HasSquad) {
            game.act(Ask::DoHomeInDanger, 0);
        }
        return HITTED;
    }
    if may_go_on(HELP, mind, game) {
        return HELP;
    }
    if let Some(id) = hears(Rule::WholeDog, game) {
        return id;
    }
    if game.is(Ask::IsAnimated) {
        return STOP;
    }
    if (game.is(Ask::HasCorpse) || game.is(Ask::HasEaten)) && may_go_on(EAT, mind, game) {
        if !game.is(Ask::HasEaten) {
            game.act(Ask::DoTakeCorpse, 0);
        }
        return EAT;
    }
    REST
}

/// The next state of a mutant, if the rule is that of one
pub(super) fn next(rule: Rule, mind: &Mind, game: Mutant) -> Option<u32> {
    let (obeys, minds_hits, helps) = match rule {
        Rule::WholeDog => return Some(dog(mind, game)),
        Rule::WholePoltergeist => {
            let hides = game.is(Ask::HasEnemy) && game.is(Ask::DetectsEnemy);
            return Some(if hides { HIDDEN } else { REST });
        }
        Rule::WholeZombie if game.is(Ask::IsBusy) => return Some(STOP),
        Rule::WholeZombie => (true, false, true),
        Rule::WholeBloodsucker if game.is(Ask::JumpsAway) => return Some(CUSTOM),
        Rule::WholeBloodsucker if game.is(Ask::IsMoved) => return Some(STOP),
        Rule::WholeGigant | Rule::WholeFlesh | Rule::WholeTushkano => (true, true, true),
        Rule::WholeCat => (false, true, true),
        Rule::WholeChimera => (false, false, false),
        Rule::WholePseudodog
        | Rule::WholeBurer
        | Rule::WholeFracture
        | Rule::WholeController
        | Rule::WholeBloodsucker => (false, true, false),
        _ => return None,
    };

    let is_lately = |what, limit: u32| game.number(what).wrapping_add(limit) > mind.now;
    let is_burer = rule == Rule::WholeBurer;
    Some(if obeys && game.is(Ask::IsControlled) {
        CONTROLLED
    } else if game.is(Ask::HasEnemy) {
        meets_enemy(rule, mind, game)
    } else if minds_hits && game.is(Ask::IsHit) && (!is_burer || is_lately(Ask::HitAt, 10000)) {
        HITTED
    } else if helps && may_go_on(HELP, mind, game) {
        HELP
    } else if let Some(id) = hears(rule, game) {
        id
    } else if is_burer && is_lately(Ask::ScannedAt, 4000) {
        SCANNING
    } else if game.is(Ask::HasCorpse) && may_go_on(EAT, mind, game) {
        EAT
    } else {
        REST
    })
}

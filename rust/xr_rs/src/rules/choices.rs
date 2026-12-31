//! Which cover a stalker stays in and when he chooses again, from `ai/stalker/ai_stalker_cover.cpp` and
//! `cover_evaluators.cpp`.

use super::{questions, Game};
use crate::math::scalar::is_valid;

questions! {
    /// What these rules ask of the game. Numbers with a fraction are given and answered as their bits.
    pub enum Ask {
        // ---- the cover that a stalker holds ----
        /// Is the cover still thought to be good?
        IsGood,
        /// (whether)
        SetGood,
        HasCover,
        IsSmart,
        /// Has the smart cover a loophole for the enemy?
        HasLoophole,
        /// The next search starts from nothing.
        ForgetSearch,
        /// (a number) How far the enemy is from the cover, squared.
        EnemyDistance,
        /// (a number) How bad the cover is now.
        Rate,
        /// (a number) How bad it was when it was chosen.
        HeldRating,
        /// (a number)
        HoldRating,
        /// Has a better one nearby been searched for already?
        HasAdvanced,
        SetAdvanced,
        /// Takes the best one nearby.
        Advance,
        TellSquad,
        /// Searches for the best cover. Is it another one?
        Search,
        /// Does the script, if there is one, let him change it?
        MayChange,
        /// Takes what was found, and everybody who wants to know hears of it.
        Change,

        // ---- how far from an enemy to be ----
        /// (limit) Is there a script for it? See [`Limit`].
        HasScript,
        /// (limit, value; a number) What does it say?
        AskScript,
        /// (limit, value) It says nonsense.
        Complain,
    }
}

/// Looks whether the cover that he holds is still good, and once for each cover, whether there is a better one near.
fn check_cover(least_distance: f32, game: Game<Ask>) {
    if !game.is(Ask::IsGood) {
        return;
    }
    let give_up = || game.act(Ask::SetGood, 0);
    if !game.is(Ask::HasCover) {
        return give_up();
    }
    if game.is(Ask::IsSmart) && !game.is(Ask::HasLoophole) {
        game.act(Ask::ForgetSearch, 0);
        return give_up();
    }
    if game.float(Ask::EnemyDistance) < least_distance * least_distance {
        return give_up();
    }
    let rating = game.float(Ask::Rate);
    if rating >= game.float(Ask::HeldRating) + 1.0 {
        return give_up();
    }
    if game.is(Ask::HasAdvanced) {
        return;
    }
    game.act(Ask::SetAdvanced, 0);
    game.act(Ask::Advance, 0);
}

/// Keeps the cover from an enemy, or finds another.
pub fn hold_cover(least_distance: f32, game: Game<Ask>) {
    check_cover(least_distance, game);
    if game.is(Ask::IsGood) {
        game.act(Ask::TellSquad, 0);
        return;
    }
    game.act(Ask::SetGood, 1);
    if game.is(Ask::Search) && (!game.is(Ask::HasCover) || game.is(Ask::MayChange)) {
        game.act(Ask::Change, 0);
    }
    let rating = if game.is(Ask::HasCover) { game.float(Ask::Rate) } else { f32::MAX };
    game.act(Ask::HoldRating, rating.to_bits());
    game.act(Ask::TellSquad, 0);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    pub least: f32,
    pub most: f32,
}

/// Which of the two a script is asked for
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum Limit {
    Least,
    Most,
}

/// How far from an enemy a cover should be, for the kind of weapon that he shoots with, -1 without one. Scripts have the
/// last word.
pub fn cover_distances(weapon: u32, game: Game<Ask>) -> Span {
    use crate::game_settings::*;
    let mut span = Span { least: 3.0, most: 170.0 };
    match weapon {
        u32::MAX => {}
        5 => span.most = g_ai_cover_pistol_max_dist.get(),
        9 => span.most = g_ai_cover_shotgun_max_dist.get(),
        11 | 12 => {
            let least = g_ai_cover_sniper_min_dist.get();
            if least > 0.0 {
                span.least = least
            }
        }
        _ => span.most = g_ai_cover_default_max_dist.get(),
    }
    for (limit, value) in [(Limit::Least, &mut span.least), (Limit::Most, &mut span.most)] {
        if !game.of(Ask::HasScript, limit as u32) {
            continue;
        }
        let said = game.float_of(Ask::AskScript, limit as u32, value.to_bits());
        if is_valid(said) && said >= 0.0 {
            *value = said;
        } else {
            game.act_on(Ask::Complain, limit as u32, said.to_bits());
        }
    }
    if span.least > span.most {
        std::mem::swap(&mut span.least, &mut span.most);
    }
    span
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_set_the_distances() {
        let run = |kind: u32, said: f32| {
            cover_distances(kind, Game(&|what, a, _| match what {
                Ask::HasScript => (a == 0) as u32,
                Ask::AskScript => said.to_bits(),
                _ => 0,
            }))
        };
        assert_eq!(run(5, 1.0), Span { least: 1.0, most: 10.0 });
        assert_eq!(run(9, 8.0), Span { least: 5.0, most: 8.0 });
        assert_eq!(run(11, f32::NAN), Span { least: 20.0, most: 170.0 });
        assert_eq!(run(6, -1.0), Span { least: 3.0, most: 20.0 });
    }
}

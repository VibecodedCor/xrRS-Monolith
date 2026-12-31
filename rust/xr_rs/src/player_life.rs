//! What an update does to the player's condition: hunger, medicines, effort and alcohol, what they see when drunk or mad, which
//! scripts are told, how the end begins, and what monsters and the ground do to them. Port of `CActorCondition::UpdateCondition`,
//! `AffectDamage_InjuriousMaterialAndMonstersInfluence`, `UpdateTutorialThresholds` and `CActorDeathEffector` of
//! `src/xrGame/ActorCondition.cpp`. The sums are in [`crate::actor_condition`].
//!
//! Scripts run in some of the steps and may change everything, so nothing is borrowed while the game is asked.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::actor_condition::{
    influence, influence_rounds, live, next_event, pass_boosters, satiety, sober_up, who, Costs, Influence, Moment,
};
use crate::condition::Condition;
use crate::hit::kind;
use crate::items::bag::Bag;
use crate::rules::{questions, Game};

questions! {
    /// `XrRsLifeStep` in `src/xrGame/xr_rs_condition.h`, which has them in the same order
    pub enum Ask {
        /// Alive, and of this machine or the one that the game shows
        Lives,
        IsAlive,
        Rides,
        /// They run, or are fast for the state they are in
        IsFast,
        /// By how much faster than ours time goes in the game
        TimeFactor,
        /// The windows show the medicines at work
        ShowBoosters,
        IsDrunk,
        /// 1: they begin to see double, 0: they stop
        BeDrunk,
        /// The level has a name, and with it an effect of its own
        HasLevel,
        IsMad,
        BeMad,
        /// What it is for everybody: wounds, radiation and what heals
        LiveOn,
        /// Condition of the weapon in the hands
        Weapon,
        /// Which callback of the scripts, from 1
        Tell,
        /// If the config has an effect for the end
        BeginEnd,
        /// What the ground does to them in a second
        Ground,
        /// Whether there is something in reach with that number: 0 no, 1 no living monster, 2 a monster, which the next three are about
        Reach,
        Psy,
        Radiation,
        Fire,
        /// A hit of that kind and that power
        Suffer,
    }
}

/// `XrRsLifeNow`
#[repr(C)]
pub struct Now {
    pub costs: Costs,
    /// `EMoveCommand`
    pub moves: u32,
    /// As [`who`] has them
    pub flags: u32,
    /// Seconds
    pub time: f32,
    /// The cheat, and the one that still lets them get hungry
    pub god: bool,
    pub hungry_god: bool,
}

/// Below this the end begins.
const END: f32 = 0.05;

/// # Safety
/// `c` is the player's, and nobody has a reference to it.
pub(crate) unsafe fn update(game: Game<Ask>, c: *mut Condition, bag: &Bag, now: &Now) {
    let boosters = |c: *mut Condition| {
        // The factor is only asked for if there are any.
        if (*c).player.as_ref().is_some_and(|p| p.has_boosters()) {
            let factor = game.float(Ask::TimeFactor);
            pass_boosters(&mut *c, now.flags, factor);
        }
        game.act(Ask::ShowBoosters, 0);
    };
    if now.hungry_god {
        satiety(&mut who(&mut *c, now.flags), true);
        boosters(c);
        sober_up(&mut who(&mut *c, now.flags));
        if game.is(Ask::IsDrunk) {
            game.act(Ask::BeDrunk, 0);
        }
        return;
    }
    if now.god {
        return boosters(c);
    }
    if !game.is(Ask::Lives) {
        return;
    }

    let rides = game.is(Ask::Rides);
    let moves = !rides && now.moves & crate::actor_movement::ANY_MOVE != 0;
    let boost = who(&mut *c, 0).carries_more();
    let moment = Moment {
        rides,
        moves,
        accel: moves && game.is(Ask::IsFast),
        sprint: moves && now.moves & crate::actor_movement::SPRINT != 0,
        weight: bag.weight(),
        max_weight: bag.most_weight(boost),
    };
    live(&mut who(&mut *c, now.flags), &now.costs.with(bag.losses()), &moment);

    let drunk = who(&mut *c, 0).alcohol() > 0.0001;
    if drunk != game.is(Ask::IsDrunk) {
        game.act(Ask::BeDrunk, drunk.into());
    }
    if game.is(Ask::HasLevel) {
        let mad = !(((*c).body.psy_health - 1.0).abs() < 0.05);
        if mad != game.is(Ask::IsMad) {
            game.act(Ask::BeMad, mad.into());
        }
    }

    satiety(&mut who(&mut *c, now.flags), false);
    boosters(c);
    game.act(Ask::LiveOn, 0);
    tell(game, c);
    end(game, c);
    suffer(game, c, now.time);
}

/// The scripts are told once of each thing that went wrong. See [`next_event`].
unsafe fn tell(game: Game<Ask>, c: *mut Condition) {
    let weapon = if who(&mut *c, 0).knows_of_weapon() { f32::INFINITY } else { game.float(Ask::Weapon) };
    let bleeding = (*c).bleeding();
    let Some(thresholds) = (*c).player.as_ref().map(|p| p.thresholds) else { return };
    let event = next_event(&mut who(&mut *c, 0), &thresholds, bleeding, weapon);
    if let Some(which) = event {
        game.act(Ask::Tell, which);
    }
}

/// `CActorDeathEffector`: they stay as they are until the effect of the end is over.
unsafe fn end(game: Game<Ask>, c: *mut Condition) {
    let begun = |c: *mut Condition| (*c).player.as_ref().is_some_and(|p| p.end.is_some());
    if (*c).health < END && !begun(c) && game.is(Ask::BeginEnd) {
        let health = (*c).health;
        if let Some(p) = &mut (*c).player {
            p.end = Some(Some(health));
        }
    }
    if let Some(health) = (*c).player.as_ref().and_then(|p| p.end).flatten() {
        (*c).health = health;
    }
}

/// Monsters within reach and the ground under them hurt.
unsafe fn suffer(game: Game<Ask>, c: *mut Condition, now: f32) {
    let rounds = influence_rounds(&mut who(&mut *c, 0), now);
    if rounds == 0 {
        return;
    }
    let mut monsters = Vec::new();
    if game.is(Ask::IsAlive) {
        for i in 0.. {
            match game.number_of(Ask::Reach, i) {
                0 => break,
                1 => {}
                _ => {
                    let psy = game.float(Ask::Psy);
                    let radiation = game.float(Ask::Radiation);
                    monsters.push(Influence { radiation, psy, fire: game.float(Ask::Fire) });
                }
            }
        }
    }
    let all = influence(game.float(Ask::Ground), &monsters);
    for _ in 0..rounds {
        for (hit, power) in [(kind::RADIATION, all.radiation), (kind::TELEPATIC, all.psy), (kind::BURN, all.fire)] {
            if power != 0.0 {
                game.act_on(Ask::Suffer, hit, power.to_bits());
            }
        }
    }
}

// ---- C interface: `src/xrGame/xr_rs_condition.h` ----

/// `CActorCondition::UpdateCondition`
///
/// The effect of the end is over.
///
/// # Safety
/// `c` is the condition of the player.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_player_ends(c: *mut Condition) {
    if let Some(p) = &mut (*c).player {
        p.end = Some(None);
    }
    (*c).health = -1.0;
}

//! How a burer attacks: with a gravitational wave, or with things that it lifts and throws. It
//! holds a shield, and runs away from who is too near.

use super::own::{distance, turn_to_enemy};
use super::state::*;
use super::{action, animation, sound, Ask, Mind, Mutant, Orders, Own, Rule, NOWHERE};
use crate::math::scalar::{clamp, deg2rad, is_zero};
use crate::math::{Vec3, EPS_S};

/// How far a wave is: [`Mind::flag`]
mod wave {
    pub const BEGINS: u32 = 0;
    pub const GROWS: u32 = 1;
    pub const GOES: u32 = 2;
    pub const WAITS: u32 = 3;
    pub const DONE: u32 = 4;
}

/// How far it is with lifting things: [`Mind::flag`]
mod tele {
    pub const BEGINS: u32 = 0;
    pub const HOLDS: u32 = 1;
    pub const THROWS: u32 = 2;
    pub const WAITS: u32 = 3;
    pub const DONE: u32 = 4;
}

/// The thing chosen, instead of a number
const SELECTED: u32 = u32::MAX;

// ---- the wave ----------------------------------------------------------------------------

fn sees_and_faces_enemy(game: Mutant) -> bool {
    game.is(Ask::SeesEnemy) && game.faces_enemy(deg2rad(45.0))
}

/// `later`: not before that
pub(super) fn may_make_wave(mind: &Mind, game: Mutant) -> bool {
    if game.is(Ask::IsWaveForced) {
        return true;
    }
    let distance = distance(Ask::Place, Ask::EnemyPlace, game);
    mind.now >= mind.later
        && !(distance < game.own_of(Own::WaveNearest))
        && !(distance > game.own_of(Own::WaveFarthest))
        && sees_and_faces_enemy(game)
}

/// A script asks for it, however long ago the last one was.
fn may_make_wave_asked_for(game: Mutant) -> bool {
    if !game.is(Ask::IsWaveAsked) {
        return false;
    }
    let distance = distance(Ask::Place, Ask::EnemyPlace, game);
    distance >= game.own_of(Own::WaveNearest)
        && distance <= game.own_of(Own::WaveFarthest)
        && sees_and_faces_enemy(game)
}

fn make_wave(mind: &mut Mind, orders: &mut Orders, game: Mutant) {
    match mind.flag {
        wave::BEGINS => {
            mind.until = mind.now.wrapping_add(game.animation_time(animation::GRAVI_FIRE));
            mind.flag = wave::GROWS;
            mind.time = mind.now;
            game.act(Ask::DoPrepareWave, 0);
        }
        // The farther the enemy, the longer it takes.
        wave::GROWS => {
            let distance = distance(Ask::Place, Ask::EnemyPlace, game);
            let nearest = game.own_of(Own::WaveNearest);
            let share = clamp((distance - nearest).abs() / nearest, 0.0, 1.0);
            let takes = super::to_whole(share * game.own(Own::WaveHold) as f32);
            if mind.time.wrapping_add(takes) < mind.now {
                mind.flag = wave::GOES;
            }
        }
        wave::GOES => {
            game.act(Ask::DoWave, 0);
            mind.flag = wave::WAITS;
        }
        wave::WAITS if mind.now > mind.until => mind.flag = wave::DONE,
        _ => {}
    }
    if mind.now < mind.until {
        orders.play(animation::GRAVI_FIRE, animation::ANY);
    }
    orders.act(action::STAND);
}

pub(super) fn wave_is_over(mind: &Mind) -> bool {
    mind.flag == wave::DONE
}

// ---- the shield --------------------------------------------------------------------------

/// `time`: when it held it last
pub(super) fn may_shield(mind: &Mind, game: Mutant) -> bool {
    let (lasts, pause) = (game.own(Own::ShieldTime), game.own(Own::ShieldCooldown));
    mind.now >= mind.time.wrapping_add(lasts).wrapping_add(pause) && game.is(Ask::EnemySees)
}

fn hold_shield(mind: &mut Mind, orders: &mut Orders, game: Mutant) {
    if mind.flag == 0 {
        mind.flag = 1;
        game.act(Ask::DoShield, 0);
    }
    if game.own(Own::ShieldSparks) != 0 && mind.now > mind.until {
        game.act(Ask::DoShieldSparks, 0);
        mind.until = mind.now.wrapping_add(game.own(Own::ShieldSparkPeriod));
    }
    orders.act(action::STAND);
    orders.play(animation::SHIELD, animation::ANY);
}

pub(super) fn drops_shield(mind: &Mind, game: Mutant) -> bool {
    mind.now > mind.time.wrapping_add(game.own(Own::ShieldTime))
        || !game.is(Ask::HasEnemy)
        || (game.is(Ask::EnemyIsActor) && game.is(Ask::WeaponReloads))
}

// ---- running away ------------------------------------------------------------------------

/// To the enemy if that is far away, away from it if it is near, and elsewhere in between.
fn choose_way(mind: &mut Mind, game: Mutant) {
    const STEP: f32 = 10.0;
    let (own, enemy) = (game.place(Ask::Place), game.place(Ask::EnemyPlace));
    let distance = own.distance_to(enemy);
    if distance > 30.0 {
        mind.place = own.mad(enemy.sub(own).normalize(), STEP);
        mind.dir = Vec3::ZERO;
        return;
    }
    mind.place = if distance < 20.0 && distance > 4.0 {
        own.mad(own.sub(enemy).normalize(), STEP)
    } else {
        let x = own.x + game.between(-STEP, STEP);
        let z = own.z + game.between(-STEP, STEP);
        Vec3 { x, z, ..own }
    };
    // It keeps an eye on its enemy.
    mind.dir = enemy.sub(mind.place).normalize();
}

fn run(mind: &Mind, orders: &mut Orders) {
    if is_zero(mind.dir.square_magnitude(), EPS_S) {
        orders.turn_nowhere();
    } else {
        orders.turn_to(mind.dir);
    }
    orders.turn_before_rebuilding();
    orders.act(action::RUN);
    orders.go_to(mind.place, NOWHERE);
    orders.go_usually();
    orders.use_no_covers();
    orders.say(sound::AGGRESSIVE);
}

pub(super) fn has_run(mind: &Mind, game: Mutant) -> bool {
    mind.is_over(game.own(Own::RunTime)) || (game.is(Ask::MovesOnPath) && game.is_path_end(2.0))
}

// ---- telekinesis -------------------------------------------------------------------------

fn is_enemy_within_throw(distance: f32, game: Mutant) -> bool {
    !(distance < game.own_of(Own::ThingNearest)) && !(distance > game.own_of(Own::ThingFarthest))
}

fn take_things_near(to: Vec3, game: Mutant) {
    let radius = game.own_of(Own::ThingRadius);
    let (least, most) = (game.own_of(Own::ThingLeastMass), game.own_of(Own::ThingMostMass));
    game.tell(to);
    for i in 0..game.number_of(Ask::DoLookForThings, radius.to_bits()) {
        if !game.of(Ask::MayRaise, i) {
            continue;
        }
        let mass = game.float_of(Ask::ThingMass, i, 0);
        if !(mass < least) && !(mass > most) {
            game.act(Ask::DoTakeThing, i);
        }
    }
}

/// Is there something to lift: near the enemy, near itself, or between them?
pub(super) fn may_raise_things(game: Mutant) -> bool {
    if game.number(Ask::HeldThings) > 0 {
        return false;
    }
    let (own, enemy) = (game.place(Ask::Place), game.place(Ask::EnemyPlace));
    let distance = own.distance_to(enemy);
    if !is_enemy_within_throw(distance, game) {
        return false;
    }
    game.act(Ask::DoForgetThings, 0);
    take_things_near(enemy, game);
    take_things_near(own, game);
    take_things_near(own.mad(enemy.sub(own).normalize(), distance / 2.0), game);
    game.is(Ask::DoDropTwins)
}

/// Whenever it raises a thing, the last one takes its place, and is not looked at again: a slip of
/// the original.
fn raise_things(game: Mutant) {
    let mut left = game.number(Ask::DoSortThings);
    let most = game.own(Own::MostThings);
    let mut height = game.own_of(Own::ThingHeight);
    if game.is(Ask::IsIndoor) {
        height *= 0.7;
    }
    let mut i = 0;
    while i < left {
        game.act_on(Ask::DoRaise, i, height.to_bits());
        if game.number(Ask::HeldThings) >= most {
            break;
        }
        left -= 1;
        i += 1;
    }
}

/// Grenades it raises whenever there are some.
fn raise_grenades(game: Mutant) {
    let radius = game.own_of(Own::ThingRadius);
    let most = game.own(Own::MostThings).wrapping_add(1);
    game.tell(game.place(Ask::Place));
    for i in 0..game.number_of(Ask::DoLookForThings, radius.to_bits()) {
        if game.of(Ask::IsFreeGrenade, i) {
            game.act(Ask::DoRaiseGrenade, i);
            if game.number(Ask::HeldThings) >= most {
                break;
            }
        }
    }
}

/// At the enemy's head
fn throw(which: u32, game: Mutant) {
    let head = game.place(Ask::EnemyHead);
    let distance = game.place_of(Ask::ThingPlace, which).distance_to(head);
    let time = distance / game.own_of(Own::ThingSpeed);
    game.tell(head);
    game.act_on(Ask::DoThrow, which, time.to_bits());
}

fn throw_all(game: Mutant) {
    if !game.is(Ask::IsHolding) || !game.is(Ask::HasEnemy) {
        return;
    }
    let mut i = 0;
    loop {
        let held = game.number(Ask::HeldThings);
        if i >= held {
            break;
        }
        if game.of(Ask::IsThing, i) {
            throw(i, game);
            // What flies is no longer held, and the next one has its number.
            if game.number(Ask::HeldThings) < held {
                continue;
            }
        }
        i += 1;
    }
    game.act(Ask::DoShout, 0);
}

/// Chooses what to throw, once it has held it long enough.
fn choose_thing(mind: &mut Mind, game: Mutant) {
    if mind.time.wrapping_add(game.own(Own::ThingHold)) > mind.now || !game.is(Ask::SeesEnemy) {
        return;
    }
    let held = game.number(Ask::HeldThings);
    let is_ready = |&i: &u32| {
        game.of(Ask::IsKept, i) && game.number_of(Ask::KeptSince, i).wrapping_add(1500) < mind.now
    };
    if let Some(i) = (0..held).find(is_ready) {
        game.act(Ask::DoSelectThing, i);
        mind.flag = tele::THROWS;
    } else if held == 0 || mind.time.wrapping_add(6000) < mind.now {
        mind.flag = tele::DONE;
    }
}

/// `time`: when it began, `until`: when the animation ends, `later`: when it stops anyway, `level`:
/// its health when it began.
fn lift(mind: &mut Mind, orders: &mut Orders, game: Mutant) {
    // The original means every second, but does not remember when it did that last.
    if mind.now >= 1000 {
        raise_grenades(game);
    }
    let animation_ends = |animation| mind.now.wrapping_add(game.animation_time(animation));
    match mind.flag {
        tele::BEGINS => {
            orders.play(animation::TELEKINESIS, 0);
            if mind.time == 0 {
                mind.until = animation_ends(animation::TELEKINESIS);
                mind.time = mind.now;
            } else if mind.now > mind.until {
                mind.flag = tele::HOLDS;
            }
        }
        tele::HOLDS => {
            orders.play(animation::TELEKINESIS, 1);
            choose_thing(mind, game);
        }
        tele::THROWS => {
            orders.play(animation::TELE_FIRE, 0);
            if game.is(Ask::IsSelected) {
                throw(SELECTED, game);
                game.act(Ask::DoShout, 0);
            }
            mind.until = animation_ends(animation::TELE_FIRE);
            mind.flag = tele::WAITS;
        }
        tele::WAITS => {
            orders.play(animation::TELE_FIRE, 0);
            if mind.now > mind.until {
                mind.flag = if game.is(Ask::HeldThings) { tele::HOLDS } else { tele::DONE };
            }
        }
        _ => {}
    }
}

/// What it was about to throw is gone.
pub(super) fn lose_thing(mind: &mut Mind) {
    if mind.flag == tele::THROWS {
        mind.flag = tele::HOLDS;
    }
}

pub(super) fn stops_lifting(mind: &Mind, game: Mutant) -> bool {
    !is_enemy_within_throw(distance(Ask::EnemyPlace, Ask::Place, game), game)
        || game.float(Ask::Health) < mind.level
        || mind.now > mind.later
        || mind.flag == tele::DONE
}

// ---- which of these ----------------------------------------------------------------------

/// `level`: its health when it lost some last, `later`: it has done nothing about that yet, `flag`:
/// it waits for the end of what it does, `time`: it does not run away before that.
pub(super) fn leads(mind: &mut Mind, orders: &mut Orders, game: Mutant) -> u32 {
    let goes_on = || !game.of(Ask::Ends, mind.chosen);
    let health = game.float(Ask::Health);
    if health <= mind.level - 0.01 {
        mind.level = health;
        mind.later = 1;
    }
    if mind.flag != 0 {
        if goes_on() {
            return mind.chosen;
        }
        mind.flag = 0;
    }

    let [may_hide, may_wave, may_shield, may_lift] =
        [BURER_HIDE, BURER_WAVE, BURER_SHIELD, BURER_TELE].map(|id| game.of(Ask::Starts, id));
    let is_asked = may_make_wave_asked_for(game);
    let fights = if may_wave {
        Some(BURER_WAVE)
    } else if mind.later != 0 && may_shield {
        mind.later = 0;
        Some(BURER_SHIELD)
    } else if is_asked {
        game.act(Ask::DoForgetWave, 0);
        Some(BURER_WAVE)
    } else if may_hide {
        Some(BURER_HIDE)
    } else {
        (may_lift && mind.chosen != BURER_RUN).then_some(BURER_TELE)
    };
    if let Some(id) = fights {
        mind.flag = 1;
        return id;
    }

    let enemy = game.place(Ask::EnemyPlace);
    let to_enemy = enemy.sub(game.place(Ask::Place));
    let distance = to_enemy.magnitude();
    let is_too_near = distance < game.own_of(Own::RunawayDistance);
    let is_near = distance < game.own_of(Own::NormalDistance);
    if mind.chosen == TO_RESTRICTOR && goes_on() {
        return TO_RESTRICTOR;
    }
    if game.of(Ask::Starts, TO_RESTRICTOR) {
        return TO_RESTRICTOR;
    }
    if mind.chosen == BURER_RUN {
        if goes_on() {
            return BURER_RUN;
        }
        if is_too_near {
            mind.time = mind.now.wrapping_add(5000);
        }
    }
    if mind.later != 0 || (is_too_near && mind.now > mind.time) {
        mind.later = 0;
        return BURER_RUN;
    }
    if !is_near {
        return RUN;
    }

    if !(to_enemy.angle_to(game.place(Ask::Looks)) < deg2rad(20.0)) {
        turn_to_enemy(enemy, orders, game);
    }
    orders.act(action::STAND);
    orders.leave_alone();
    BURER_FACE
}

pub(super) fn enters(rule: Rule, mind: &mut Mind, game: Mutant) {
    match rule {
        Rule::BurerAttack => {
            mind.level = game.float(Ask::Health);
            (mind.flag, mind.later, mind.time) = (0, 0, 0);
        }
        Rule::BurerWave => {
            (mind.flag, mind.time, mind.until) = (wave::BEGINS, 0, 0);
            mind.later = mind.now.wrapping_add(game.own(Own::WaveCooldown));
        }
        Rule::BurerShield => (mind.flag, mind.time, mind.until) = (0, mind.now, 0),
        Rule::BurerRun => choose_way(mind, game),
        Rule::BurerTele => {
            raise_things(game);
            (mind.flag, mind.time, mind.until) = (tele::BEGINS, 0, 0);
            mind.level = game.float(Ask::Health);
            mind.later = mind.now.wrapping_add(game.own(Own::ThingTime));
        }
        Rule::BurerThrowAll => throw_all(game),
        _ => {}
    }
}

pub(super) fn acts(rule: Rule, mind: &mut Mind, orders: &mut Orders, game: Mutant) {
    match rule {
        Rule::BurerWave => make_wave(mind, orders, game),
        Rule::BurerShield => hold_shield(mind, orders, game),
        Rule::BurerRun => run(mind, orders),
        Rule::BurerTele => lift(mind, orders, game),
        _ => {}
    }
}

/// `CStateBurerAttackMelee`: whether an enemy at this distance is close enough for a blow
#[allow(clippy::neg_cmp_op_on_partial_ord)] // no number counts as close, as in the C++
pub(super) fn strikes(distance: f32) -> bool {
    !(distance > 5.0)
}

/// `CStateBurerAttackMelee`: whether the enemy has got away. Between the two distances the burer goes on.
#[allow(clippy::neg_cmp_op_on_partial_ord)] // no number counts as far, as in the C++
pub(super) fn stops_striking(distance: f32) -> bool {
    !(distance < 9.0)
}

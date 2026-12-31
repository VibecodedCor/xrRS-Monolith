//! What only one kind of mutant does when it attacks: zombies, psy dogs, controllers, poltergeists
//! and bloodsuckers. Those with more to them have a module of their own.

use super::next::goes_on;
use super::state::*;
use super::{action, animation, burer, chimera, order, sound, Ask, Haste, Mind, Mutant, Orders, Own, Plan, Rule, Setting, NOWHERE};
use crate::math::scalar::deg2rad;
use crate::math::{Vec3, PI_DIV_2};

/// How far a bloodsucker is with its drink: [`Mind::flag`]
mod drink {
    pub const GRASPS: u32 = 0;
    pub const SUCKS: u32 = 1;
    pub const BITES: u32 = 2;
    pub const WAITS: u32 = 3;
    pub const DONE: u32 = 4;
}

pub(super) fn distance(from: Ask, to: Ask, game: Mutant) -> f32 {
    game.place(from).distance_to(game.place(to))
}

/// Turns on the spot, to an enemy.
pub(super) fn turn_to_enemy(enemy: Vec3, orders: &mut Orders, game: Mutant) {
    game.tell(enemy);
    let from_right = game.is(Ask::IsFromRight);
    orders.play(if from_right { animation::TURN_RIGHT } else { animation::TURN_LEFT }, 0);
    orders.look_at(enemy, 0);
}

// ---- hiding ------------------------------------------------------------------------------

/// A cover from there, unless the mutant is in it already
fn cover_from(whom: Ask, game: Mutant) -> Option<(u32, Vec3)> {
    let node = game.cover(game.place(whom), 10.0, 30.0);
    if node == NOWHERE {
        return None;
    }
    let to = game.place(Ask::FoundPlace);
    (game.place(Ask::Place).distance_to(to) > 2.0).then_some((node, to))
}

fn hide(mind: &Mind, orders: &mut Orders, game: Mutant) {
    orders.act(action::RUN);
    orders.go_to(mind.place, mind.node);
    orders.rebuild(0);
    orders.end_path(0.0);
    orders.use_no_covers();
    orders.hurry(Haste::Aggressive, false);
    orders.say_after(sound::AGGRESSIVE, game.setting(Setting::AttackDelay));
}

/// A controller that hides looks to where it was hit from, or to its enemy.
fn look_from_cover(orders: &mut Orders, game: Mutant) {
    let hit_at = game.number(Ask::HitAt);
    if hit_at > game.number(Ask::EnemySeenAt) {
        let own = game.place(Ask::Place);
        let mut at = own.mad(game.place(Ask::HitDirection), 5.0);
        at.y += 1.5;
        orders.turn_head(at);
    } else {
        orders.turn_head(game.place(Ask::EnemyKnownPlace));
    }
}

// ---- running -----------------------------------------------------------------------------

/// A zombie only runs if it was hit.
fn zombie_runs(orders: &mut Orders, game: Mutant) {
    let distance = distance(Ask::EnemyPlace, Ask::Place, game);
    let to = game.place(Ask::EnemyKnownPlace);
    orders.go_to(to, game.number(Ask::EnemyKnownNode));
    orders.rebuild(100u32.wrapping_add(super::to_whole(50.0 * distance)));
    orders.end_path(2.5);
    orders.use_no_covers();
    if game.has_order(order::ATTACK) {
        orders.turn_to(game.place(Ask::OrderDirection));
    } else {
        orders.turn_nowhere();
    }
    let runs = game.is(Ask::IsHit);
    orders.act(if runs { action::RUN } else { action::WALK });
    orders.take_min_time(runs);
    orders.say_after(sound::AGGRESSIVE, game.setting(Setting::AttackDelay));
    orders.hurry(Haste::Aggressive, false);
}

/// A poltergeist flies around its enemy: in a circle as wide as there is room for.
fn fly_around(mind: &mut Mind, orders: &mut Orders, game: Mutant) {
    const PLACES: u32 = 12;
    let (enemy, own) = (game.place(Ask::EnemyPlace), game.place(Ask::Place));
    let to_enemy = enemy.sub(own);
    let radius = game.own_of(Own::FlyDistance) * mind.level;
    let enemy_looks = game.place(Ask::EnemyLooks).normalize();
    let to_front = enemy.add(enemy_looks.mul(radius)).sub(own);
    if mind.now > mind.time {
        let to_left = to_enemy.x * to_front.z - to_enemy.z * to_front.x > 0.0;
        // Half the time it takes the other side.
        mind.flag = (to_left != (game.rand(2) == 0)).into();
        mind.time = mind.now.wrapping_add(super::to_whole(1000.0 * game.own_of(Own::FlyTurnTime)));
    }

    let from_enemy = to_enemy.normalize().mul(-radius);
    let step = deg2rad(360.0) / PLACES as f32;
    let side = if mind.flag != 0 { -1.0 } else { 1.0 };
    let mut around = (1..=PLACES).map(|i| enemy.add(from_enemy.rotate_xz(step * i as f32 * side)));
    let (to, node) = match around.find(|&to| game.is_in(Ask::IsOnLevel, to)) {
        Some(to) => {
            mind.level += 0.1;
            if mind.level > 1.0 {
                mind.level = 1.0;
            }
            (to, game.number(Ask::NodeAt))
        }
        None => {
            mind.level -= 0.1;
            if mind.level < 0.1 {
                mind.level = 0.1;
            }
            (own, game.number(Ask::Node))
        }
    };

    orders.go_to(to, node);
    orders.rebuild(200);
    orders.end_path(3.0);
    orders.use_no_covers();
    orders.act(action::RUN);
    orders.hurry(Haste::Aggressive, false);
    orders.say_after(sound::AGGRESSIVE, game.setting(Setting::AttackDelay));
}

/// What a controller does next. If it cannot get to its enemy, it stands and turns to it.
fn controller(mind: &Mind, orders: &mut Orders, game: Mutant) -> u32 {
    if goes_on(ATTACK_HOME, mind, game) {
        return ATTACK_HOME;
    }
    let strikes = if mind.chosen == MELEE { !game.of(Ask::Ends, MELEE) } else { game.of(Ask::Starts, MELEE) };
    if strikes {
        return MELEE;
    }
    if game.is(Ask::EnemyInReach) {
        return RUN;
    }

    let flat = |v: Vec3| Vec3 { y: 0.0, ..v };
    let looks = flat(game.place(Ask::Looks));
    let enemy = game.place(Ask::EnemyPlace);
    let to_enemy = flat(enemy.sub(game.place(Ask::Place)));
    if looks.angle_to(to_enemy).abs() > deg2rad(30.0) {
        turn_to_enemy(enemy, orders, game);
    }
    orders.act(action::STAND);
    STOP
}

// ---- a bloodsucker drinks ----------------------------------------------------------------

fn may_drink(game: Mutant) -> bool {
    if game.is(Ask::IsVetoed) {
        return false;
    }
    // If a script forces it, it needs no reason, but still has to be able to.
    let is_forced = game.is(Ask::IsForced);
    if !is_forced && !game.is(Ask::IsWarmedUp) {
        return false;
    }
    game.tell(game.place(Ask::EnemyPlace));
    let node = game.ask(Ask::NodeTowards, game.number(Ask::Node), 1);
    game.of(Ask::IsNode, node)
        && game.is(Ask::CanStrike)
        && game.faces_enemy(PI_DIV_2)
        && (is_forced || game.is(Ask::WantsBlood))
        && game.is(Ask::MayGrab)
}

fn drink(mind: &mut Mind, orders: &mut Orders, game: Mutant) {
    // The actor turns to it first. `later`: the screen is dark.
    if !game.is(Ask::ActorTurns) && mind.later == 0 {
        game.act(Ask::DoDarkenScreen, 0);
        mind.later = 1;
    }

    match mind.flag {
        drink::GRASPS => {
            game.act(Ask::DoGrasp, 0);
            mind.time = mind.now;
            mind.flag = drink::SUCKS;
        }
        drink::SUCKS if !game.is(Ask::CanStrike) => {
            game.act(Ask::DoLetGo, 0);
            mind.flag = drink::DONE;
        }
        drink::SUCKS => {
            game.act(Ask::DoSuck, 0);
            if mind.time.wrapping_add(4000) < mind.now {
                mind.flag = drink::BITES;
            }
        }
        drink::BITES => {
            game.act(Ask::DoBite, 0);
            mind.flag = drink::WAITS;
        }
        drink::WAITS if !game.is(Ask::IsBusy) => mind.flag = drink::DONE,
        _ => {}
    }

    let enemy = game.place(Ask::EnemyPlace);
    orders.look_at(enemy, 0);
    let to_enemy = enemy.sub(game.place(Ask::Place));
    let near_enough = game.own_of(Own::VampireDistance);
    if game.place(Ask::Looks).angle_to(to_enemy) < deg2rad(20.0) && to_enemy.magnitude() > near_enough {
        orders.act(action::RUN);
        orders.hurry(Haste::Aggressive, false);
        let node = game.number(Ask::EnemyNode);
        orders.go_to(game.node_place(node), node);
        orders.rebuild(100);
        orders.use_no_covers();
        orders.end_path(near_enough);
    } else {
        orders.act(action::STAND);
    }
}

// ---- which rule is that? -----------------------------------------------------------------

pub(super) fn starts(rule: Rule, mind: &Mind, game: Mutant) -> bool {
    match rule {
        Rule::Vampire => may_drink(game),
        Rule::BurerWave => burer::may_make_wave(mind, game),
        Rule::BurerShield => burer::may_shield(mind, game),
        Rule::BurerTele => burer::may_raise_things(game),
        _ => chimera::starts(rule, mind, game).unwrap_or(true),
    }
}

pub(super) fn ends(rule: Rule, mind: &Mind, game: Mutant) -> bool {
    match rule {
        Rule::PsyDogHide | Rule::ControlHide => {
            game.number(Ask::Node) == mind.node && !game.is(Ask::MovesOnPath)
        }
        Rule::Vampire => mind.flag == drink::DONE,
        Rule::BurerWave => burer::wave_is_over(mind),
        Rule::BurerShield => burer::drops_shield(mind, game),
        Rule::BurerRun => burer::has_run(mind, game),
        Rule::BurerTele => burer::stops_lifting(mind, game),
        _ => chimera::ends(rule, mind, game).unwrap_or(false),
    }
}

pub(super) fn enters(rule: Rule, mind: &mut Mind, game: Mutant) {
    let anywhere = || (0, game.node_place(0));
    match rule {
        Rule::PsyDogHide => {
            let cover = cover_from(Ask::EnemyKnownPlace, game).or_else(|| cover_from(Ask::Place, game));
            (mind.node, mind.place) = cover.unwrap_or_else(anywhere);
        }
        Rule::ControlHide => {
            mind.node = game.cover(game.place(Ask::EnemyKnownPlace), 10.0, 30.0);
            if mind.node != NOWHERE {
                mind.place = game.place(Ask::FoundPlace);
            } else {
                (mind.node, mind.place) = anywhere();
            }
            // The flag: it is calm until it is near enough.
            let is_far = mind.place.distance_to(game.place(Ask::Place)) > 20.0;
            mind.flag = is_far.into();
            if is_far && game.number_of(Ask::Roll, 100) < 50 {
                game.act(Ask::DoFeelDanger, 0);
            }
        }
        Rule::PoltergeistAttack => (mind.time, mind.level) = (0, 1.0),
        Rule::Vampire => (mind.flag, mind.time, mind.later) = (drink::GRASPS, 0, 0),
        _ => burer::enters(rule, mind, game),
    }
}

pub(super) fn acts(rule: Rule, mind: &mut Mind, orders: &mut Orders, game: Mutant) {
    match rule {
        Rule::ZombieRun => zombie_runs(orders, game),
        Rule::PsyDogHide => hide(mind, orders, game),
        Rule::ControlHide => {
            if mind.flag != 0 && mind.place.distance_to(game.place(Ask::Place)) < 5.0 {
                mind.flag = 0;
                game.act(Ask::DoFeelDanger, 1);
            }
            hide(mind, orders, game);
            look_from_cover(orders, game);
        }
        Rule::ThreatenRoar => chimera::roars(orders, game),
        Rule::Vampire => drink(mind, orders, game),
        _ => burer::acts(rule, mind, orders, game),
    }
}

pub(super) fn plans(rule: Rule, game: Mutant) -> Plan {
    match rule {
        Rule::ThreatenWalk => chimera::comes_nearer(action::WALK, |_| 1500, game),
        Rule::ThreatenSteal => chimera::comes_nearer(action::STEAL, |game| game.number(Ask::RebuildTime), game),
        _ => Plan::NONE,
    }
}

/// Which state below works now, and what the state itself does meanwhile. With [`STOP`] it does that
/// alone.
pub(super) fn leads(rule: Rule, mind: &mut Mind, orders: &mut Orders, game: Mutant) -> u32 {
    match rule {
        Rule::BurerAttack => burer::leads(mind, orders, game),
        Rule::ControllerAttack => controller(mind, orders, game),
        _ if goes_on(ATTACK_HOME, mind, game) => ATTACK_HOME,
        _ => {
            fly_around(mind, orders, game);
            STOP
        }
    }
}

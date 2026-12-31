//! The states that another one tells what to do, by a [`Plan`].

use super::{Ask, Mind, Mutant, Orders, Plan, Rule};
use crate::math::angle;
use crate::math::scalar::{is_zero, max};
use crate::math::{Vec3, EPS_S, PI, PI_DIV_2, PI_DIV_3};

/// The place `distance` from the enemy in this direction, or the enemy's if that is off the level
fn beside_enemy(enemy: Vec3, dir: Vec3, distance: f32, game: Mutant) -> Vec3 {
    let place = enemy.add(dir.mul(distance));
    game.tell(place);
    if game.is(Ask::IsOnLevel) { place } else { enemy }
}

/// On the mutant's side of the enemy
fn near_enemy(distance: f32, game: Mutant) -> Vec3 {
    let enemy = game.place(Ask::EnemyPlace);
    let dir = game.place(Ask::Place).sub(enemy).normalize_safe();
    beside_enemy(enemy, dir, distance, game)
}

/// The members of a squad stand on an arc between the enemy and their home, each at its own place.
fn on_arc(distance: f32, game: Mutant) -> Vec3 {
    let enemy = game.place(Ask::EnemyPlace);
    if !game.is(Ask::IsSquadActive) {
        return enemy;
    }
    let number = game.number(Ask::NumberInSquad);
    if number == u8::MAX.into() {
        return enemy;
    }
    let others = (game.number(Ask::SquadSize) as i32).wrapping_sub(1) as f32;
    let part = (PI - PI_DIV_2) / others * (number as i32).wrapping_sub(1) as f32;
    let jitter = f32::from_bits(game.number_of(Ask::RollTo, (PI_DIV_3 / others).to_bits()));

    let (heading, pitch) = game.place(Ask::HomePlace).sub(enemy).normalize_safe().hp();
    let heading = angle::normalize(heading - (PI - PI_DIV_3) / 2.0 + part + jitter);
    beside_enemy(enemy, Vec3::from_hp(heading, pitch), distance, game)
}

fn act_as_told(plan: &Plan, orders: &mut Orders) {
    orders.act_so(plan.action, plan.spec);
    if plan.accelerated != 0 {
        orders.accelerate(plan.accel);
        orders.brake(plan.braking != 0);
    }
}

fn say_as_told(plan: &Plan, orders: &mut Orders) {
    match (plan.sound, plan.sound_delay) {
        (u32::MAX, _) => {}
        (sound, u32::MAX) => orders.say_once(sound),
        (sound, _) => orders.say(sound),
    }
}

fn go_as_told(plan: &Plan, path_end: f32, orders: &mut Orders) {
    orders.go_to(plan.to, plan.node);
    orders.rebuild(plan.rebuild);
    orders.end_path(path_end);
    orders.use_usual_covers();
}

pub(super) fn acts(rule: Rule, plan: &mut Plan, mind: &Mind, game: Mutant) -> Orders {
    let mut orders = Orders::default();
    let o = &mut orders;
    match rule {
        Rule::Told | Rule::ToldLook | Rule::LookPoint | Rule::LookOpen => {
            o.act_so(plan.action, plan.spec);
            match rule {
                Rule::ToldLook => o.look_at(plan.to, 0),
                Rule::LookPoint => o.look_at(plan.to, plan.look_delay),
                Rule::LookOpen => o.look_at(mind.place, 0),
                _ => {}
            }
            match (plan.sound, plan.sound_delay) {
                (u32::MAX, _) => {}
                (sound, u32::MAX) => o.say_after(sound, 0),
                (sound, delay) => o.say_after(sound, delay),
            }
        }
        Rule::Hide => {
            act_as_told(plan, o);
            o.go_away(plan.to);
            o.go_usually();
            say_as_told(plan, o);
        }
        Rule::Move => {
            act_as_told(plan, o);
            o.go_to(plan.to, plan.node);
            o.go_usually();
            o.end_path(plan.near_enough);
            say_as_told(plan, o);
        }
        Rule::MoveEx => {
            act_as_told(plan, o);
            go_as_told(plan, plan.near_enough, o);
            if plan.dir.magnitude() > 0.0001 {
                o.turn_to(plan.dir);
            } else {
                o.turn_nowhere();
            }
            say_as_told(plan, o);
        }
        Rule::Radius | Rule::RadiusSpread => {
            let path_end = if rule == Rule::Radius {
                plan.to = near_enemy(plan.near_enough, game);
                1.0
            } else {
                plan.to = on_arc(plan.near_enough, game);
                2.0
            };
            act_as_told(plan, o);
            go_as_told(plan, path_end, o);
            say_as_told(plan, o);
        }
        _ => {}
    }
    orders
}

pub(super) fn ends(rule: Rule, plan: &Plan, mind: &Mind, game: Mutant) -> bool {
    if plan.time_out != 0 && mind.is_over(plan.time_out) {
        return true;
    }
    // One that is to go exactly there is there in the same cell of the level.
    let is_exact = is_zero(plan.near_enough, EPS_S);
    match rule {
        Rule::LookPoint | Rule::LookOpen => plan.time_out == 0 && !game.is(Ask::Turns),
        Rule::Move => {
            let is_there = !is_exact || plan.to.distance_to_xz(game.place(Ask::Place)) < game.float(Ask::CellSize);
            game.is_path_end(plan.near_enough) && is_there
        }
        Rule::MoveEx => {
            let distance = plan.to.distance_to_xz(game.place(Ask::Place));
            let cell = game.float(Ask::CellSize);
            if mind.now < mind.since.wrapping_add(200) && distance > max(plan.near_enough, cell) {
                return false;
            }
            game.is_path_end(plan.near_enough) && (!is_exact || distance < cell)
        }
        Rule::Radius => plan.to.distance_to_xz(game.place(Ask::Place)) <= 1.0,
        Rule::RadiusSpread => {
            let place = game.place(Ask::Place);
            place.distance_to_xz(game.place(Ask::EnemyPlace)) < plan.near_enough - 2.0
                || plan.to.distance_to_xz(place) <= 2.0
        }
        _ => false,
    }
}

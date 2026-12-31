//! What a mutant does in a state, when it enters it and then all the time.

use super::next::later_by_steps;
use super::{action, manner, order, own, sound, Around, Ask, Haste, HomeNode, Mind, Mutant, Orders, Rule, Setting, NOWHERE};
use crate::math::scalar::deg2rad;
use crate::math::{Vec3, PI, PI_DIV_3};
use crate::mutants::fight::whole;

/// A place at home to run to, and away from the last one: a cover if there is one, or else any
/// place, or else one around the mutant.
fn choose_place_at_home(mind: &mut Mind, game: Mutant) {
    let own = game.number(Ask::Node);
    if mind.node != NOWHERE {
        game.act(Ask::DoUnlockCover, mind.node);
    }
    // If there is none, it asks no more.
    let try_some = |which| {
        let mut nodes = (0..5).map(|_| game.home_node(which));
        nodes.find(|&node| node == NOWHERE || node != own).unwrap_or(NOWHERE)
    };
    mind.node = try_some(HomeNode::InCover);
    if mind.node == NOWHERE {
        mind.node = try_some(HomeNode::Anywhere);
    }
    mind.time = mind.now;

    if mind.node == NOWHERE {
        mind.node = game.node_around(own, Around::This);
    }
    if mind.node != NOWHERE {
        mind.place = game.node_place(mind.node);
        game.act(Ask::DoLockCover, mind.node);
    }
}

/// A cover near where it was hit
fn choose_way_out(mind: &mut Mind, game: Mutant) {
    mind.node = game.number(Ask::CoverNearHit);
    if mind.node != NOWHERE {
        mind.place = game.place(Ask::FoundPlace);
    }
}

fn lock(node: u32, game: Mutant) {
    if node != NOWHERE {
        game.act(Ask::DoLockCover, node);
    }
}

pub(super) fn enters(rule: Rule, mind: &mut Mind, game: Mutant) {
    match rule {
        Rule::HomeAttack => {
            mind.node = NOWHERE;
            mind.place = game.place(Ask::Place);
            choose_place_at_home(mind, game);
        }
        Rule::HomeDanger => {
            mind.node = game.home_node(HomeNode::InCover);
            mind.flag = (mind.node == NOWHERE).into();
            if mind.node == NOWHERE {
                mind.node = game.home_node(HomeNode::Anywhere);
            }
            game.act(Ask::DoLockCover, mind.node);
        }
        Rule::HomeRest => mind.node = game.home_node(HomeNode::Mid),
        // A little farther than where the enemy was
        Rule::FindRun => {
            mind.place = game.place(Ask::EnemyKnownPlace);
            mind.node = game.number(Ask::EnemyKnownNode);
            let dir = mind.place.sub(game.place(Ask::Place)).normalize();
            let farther = mind.place.mad(dir, 10.0);
            game.tell(farther);
            if !game.is(Ask::IsOnLevel) {
                return;
            }
            let node = game.number(Ask::NodeAt);
            if game.of(Ask::IsNode, node) {
                mind.place = farther;
                mind.node = node;
            }
        }
        Rule::RestIdle => {
            let place = game.place(Ask::Place);
            mind.node = game.cover(place, 5.0, 10.0);
            if mind.node == NOWHERE {
                mind.node = game.cover(place, 10.0, 30.0);
            }
            lock(mind.node, game);
        }
        Rule::Rest => mind.time = if game.of(Ask::Roll, 2) { 0 } else { mind.now },
        Rule::HittedMoveOut => choose_way_out(mind, game),
        Rule::Drag => {
            mind.node = game.cover(game.place(Ask::Place), 10.0, 30.0);
            mind.place = game.place(if mind.node != NOWHERE { Ask::FoundPlace } else { Ask::CorpsePlace });
        }
        Rule::LookOpen => {
            let dir = Vec3::from_hp(game.float(Ask::OpenAngle) + PI, 0.0).normalize();
            mind.place = game.place(Ask::Place).mad(dir, 1.0);
        }
        Rule::GroupRestIdle => {
            let has_eaten = game.is(Ask::HasJustEaten);
            mind.node = game.home_node(if has_eaten { HomeNode::Min } else { HomeNode::Mid });
            if mind.node == NOWHERE {
                mind.node = cover_at_home(!has_eaten, game);
            }
            lock(mind.node, game);
        }
        Rule::GroupRest => {
            mind.later = 0;
            mind.time = later_by_steps(Setting::MinLife, mind.now, 10, game);
        }
        Rule::GroupDrag => {
            mind.node = game.home_node(HomeNode::Min);
            let place = game.place(Ask::Place);
            mind.place = if mind.node != NOWHERE { game.node_place(mind.node) } else { place };
            if mind.node == NOWHERE || place.distance_to(mind.place) < 2.0 || !game.is_in(Ask::AtMinHome, mind.place) {
                let node = cover_at_home(false, game);
                if node != NOWHERE {
                    mind.node = node;
                    mind.place = game.node_place(node);
                }
            }
            if mind.node == NOWHERE {
                mind.place = game.place(Ask::EatenPlace);
            }
        }
        _ => own::enters(rule, mind, game),
    }
}

/// In the middle part of its home, or the smallest one
fn cover_at_home(middle: bool, game: Mutant) -> u32 {
    let home = game.place(Ask::HomePlace);
    let radius = game.float_of(Ask::HomeRadius, middle.into(), 0);
    game.cover(home, 1.0, radius)
}

/// The flag: a bite now
fn eat(mind: &mut Mind, game: Mutant, orders: &mut Orders) {
    orders.act(action::EAT);
    orders.say(sound::EAT);
    let pause = whole(1000.0 / game.setting_of(Setting::EatPerSecond));
    mind.flag = (mind.time.wrapping_add(pause) < mind.now).into();
    if mind.flag != 0 {
        mind.time = mind.now;
    }
}

fn drag(corpse: Ask, mind: &Mind, game: Mutant, orders: &mut Orders) {
    orders.act_so(action::DRAG, manner::BACKWARD);
    if mind.node != NOWHERE {
        orders.go_to(mind.place, mind.node);
    } else {
        orders.go_away(game.place(corpse));
    }
    orders.go_usually();
    orders.accelerate(Haste::Calm as u32);
}

/// Runs, afraid
fn flee(orders: &mut Orders) {
    orders.act(action::RUN);
    orders.say(sound::PANIC);
    orders.hurry(Haste::Aggressive, false);
    orders.go_usually();
}

pub(super) fn acts(rule: Rule, mind: &mut Mind, game: Mutant) -> Orders {
    let mut orders = Orders::default();
    let o = &mut orders;
    match rule {
        Rule::Melee => {
            o.act(action::ATTACK);
            if game.faces_enemy(PI_DIV_3) {
                o.look_at(game.place(Ask::EnemyPlace), 800);
            } else {
                o.look_past(game.place(Ask::EnemyPlace), 0, deg2rad(15.0));
            }
            o.say(sound::AGGRESSIVE);
        }
        Rule::Run => {
            o.hurry(Haste::Aggressive, false);
            let node = game.number(Ask::EnemyNode);
            o.go_to(game.node_place(node), node);
            o.act(if node == game.number(Ask::Node) { action::STAND } else { action::RUN });
            o.rebuild(game.number(Ask::RebuildTime));
            o.use_covers(0.1, 30.0, 1.0, 30.0);
            o.take_min_time(false);
            o.say(sound::AGGRESSIVE);
            o.extrapolate();
            if game.has_order(order::ATTACK) {
                o.turn_to(game.place(Ask::OrderDirection));
            } else {
                o.turn_nowhere();
            }
        }
        Rule::RunAttack => {
            o.act_so(action::RUN, manner::ATTACKING);
            o.say(sound::AGGRESSIVE);
        }
        Rule::Steal => {
            o.act(action::STEAL);
            o.hurry(Haste::Calm, false);
            let place = game.place(Ask::EnemyKnownPlace);
            o.go_to(place, game.number(Ask::EnemyKnownNode));
            o.go_usually();
            o.say(sound::STEAL);
        }
        Rule::StealOut => {
            let node = game.number(Ask::NodeEnemySeenFrom);
            if node != NOWHERE {
                o.go_to_node(node);
                o.rebuild(0);
                o.end_path(0.0);
                o.use_no_covers();
                o.act(action::STEAL);
                o.coast();
                o.say(sound::STEAL);
            }
        }
        Rule::HomeAttack => {
            let is_time = if mind.node == NOWHERE {
                mind.now > mind.time.wrapping_add(500)
            } else {
                game.place(Ask::Place).distance_to_xz(mind.place) < 2.0
            };
            if is_time {
                choose_place_at_home(mind, game);
            }

            if mind.node == NOWHERE {
                o.act(action::STAND);
                let place = game.place(Ask::EnemyPlace);
                o.go_to(place, game.number(Ask::EnemyNode));
            } else {
                o.act(action::RUN);
                o.go_to(mind.place, mind.node);
            }
            o.rebuild(250);
            o.end_path(1.0);
            o.use_usual_covers();
            o.turn_nowhere();
            o.hurry(Haste::Aggressive, false);
            if game.setting(Setting::AttackDelay) == u32::MAX {
                o.say_once(sound::AGGRESSIVE);
            } else {
                o.say(sound::AGGRESSIVE);
            }
        }
        Rule::HomeRest => {
            o.go_to(game.node_place(mind.node), mind.node);
            o.rebuild(0);
            o.end_path(0.0);
            o.use_no_covers();
            if game.is(Ask::IsHomeAggressive) {
                o.hurry(Haste::Aggressive, true);
                o.act(action::RUN);
                o.say(sound::AGGRESSIVE);
            } else {
                o.hurry(Haste::Calm, true);
                o.act(action::WALK);
                o.say(sound::IDLE);
            }
        }
        Rule::Restrictor => {
            o.act(action::RUN);
            o.hurry(Haste::Aggressive, true);
            o.say(sound::IDLE);
        }
        Rule::FindRun => {
            o.act(action::RUN);
            o.hurry(Haste::Aggressive, false);
            o.go_to(mind.place, mind.node);
            o.rebuild(0);
            o.use_usual_covers();
            o.take_min_time(false);
            o.say(sound::AGGRESSIVE);
        }
        Rule::FindAngry => {
            o.act_so(action::STAND, manner::THREATENING);
            o.say(sound::AGGRESSIVE);
        }
        Rule::FindWalk => {
            o.act(action::STAND);
            o.say(sound::AGGRESSIVE);
        }
        Rule::HittedHide => {
            flee(o);
            o.go_away(game.place(Ask::HitPlace));
        }
        Rule::PanicRun => {
            flee(o);
            o.go_away(game.place(Ask::EnemyKnownPlace));
        }
        // Home, away from the enemy
        Rule::GroupPanicRun => {
            flee(o);
            let home = game.place(Ask::HomePlace);
            game.tell(home.sub(game.place(Ask::EnemyKnownPlace)).normalize_safe());
            o.go_to_node(game.number(Ask::HomeNodeTowards));
        }
        Rule::HittedMoveOut => {
            if game.number(Ask::PathBuiltAt) > mind.since && game.is_path_end(1.5) {
                choose_way_out(mind, game);
            }
            let hit = game.place(Ask::HitPlace);
            if mind.node != NOWHERE {
                o.go_to(mind.place, mind.node);
            } else {
                o.go_to(hit, NOWHERE);
            }
            let is_far = hit.distance_to(game.place(Ask::Place)) > 10.0;
            o.act(if is_far { action::WALK } else { action::STEAL });
            o.coast();
            o.say(sound::IDLE);
        }
        // Runs past the corpse. The flag: it kicks it
        Rule::RestFun => {
            let corpse = game.place(Ask::CorpseKnownPlace);
            let way = corpse.sub(game.place(Ask::Place));
            let distance = way.magnitude();
            o.act(action::RUN);
            o.go_to(corpse.mad(way.normalize(), 2.0), NOWHERE);
            o.rebuild(whole(50.0 * distance).wrapping_add(100));
            o.use_no_covers();
            o.end_path(0.5);
            o.hurry(Haste::Calm, false);
            o.say(sound::IDLE);
            let is_near = distance < game.setting_of(Setting::CorpseDistance) + 0.5;
            mind.flag = (is_near && mind.time.wrapping_add(100) < mind.now).into();
        }
        Rule::RestSleep => {
            o.act(action::SLEEP);
            o.say(sound::IDLE);
        }
        Rule::RestWalk | Rule::TerrainWalk => {
            // Or, for a task, to where that is
            if rule == Rule::RestWalk {
                o.go_anywhere();
            }
            o.act(action::WALK);
            o.say(sound::IDLE);
        }
        Rule::Eating | Rule::GroupEating => eat(mind, game, o),
        Rule::Drag => drag(Ask::CorpsePlace, mind, game, o),
        Rule::GroupDrag => drag(Ask::EatenPlace, mind, game, o),
        _ => own::acts(rule, mind, o, game),
    }
    orders
}

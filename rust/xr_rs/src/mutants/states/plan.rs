//! What a state tells the one below it.

use super::state::*;
use super::{action, manner, own, sound, Around, Ask, Haste, HomeNode, Mind, Mutant, Rule, Setting, NOWHERE};
use crate::math::Vec3;

/// What the state below takes.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    None,
    Action,
    ActionLook,
    MoveToPoint,
    MoveToPointEx,
    Hide,
    LookToPoint,
}

/// What one state tells another.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    /// [`Kind`]
    pub(super) kind: u32,
    pub(super) action: u32,
    pub(super) spec: u32,
    pub(super) time_out: u32,
    pub(super) sound: u32,
    pub(super) sound_delay: u32,
    pub(super) to: Vec3,
    pub(super) node: u32,
    pub(super) dir: Vec3,
    pub(super) accelerated: u32,
    pub(super) braking: u32,
    pub(super) accel: u32,
    pub(super) near_enough: f32,
    pub(super) rebuild: u32,
    pub(super) look_delay: u32,
}

impl Plan {
    pub(super) const NONE: Plan = Plan {
        kind: Kind::None as u32,
        action: 0,
        spec: 0,
        time_out: 0,
        sound: 0,
        sound_delay: 0,
        to: Vec3::ZERO,
        node: NOWHERE,
        dir: Vec3::ZERO,
        accelerated: 0,
        braking: 0,
        accel: 0,
        near_enough: 0.0,
        rebuild: 0,
        look_delay: 0,
    };

    pub(super) fn is_nothing(&self) -> bool {
        self.kind == Kind::None as u32
    }

    fn new(kind: Kind, action: u32, sound: u32, sound_delay: u32) -> Plan {
        let plan = Plan { kind: kind as u32, action, sound, sound_delay, ..Plan::NONE };
        match kind {
            Kind::Action | Kind::ActionLook => Plan { node: 0, ..plan },
            _ => plan,
        }
    }

    /// Stand there and do something, for some time or, with 0, for as long as it takes.
    pub(super) fn stand(action: u32, time_out: u32, sound: u32, sound_delay: u32) -> Plan {
        Plan { time_out, ..Plan::new(Kind::Action, action, sound, sound_delay) }
    }

    /// Go to a place and end up near enough to it.
    pub(super) fn go(action: u32, to: Vec3, node: u32, near_enough: f32) -> Plan {
        Plan { to, node, near_enough, accelerated: 1, ..Plan::new(Kind::MoveToPoint, action, sound::IDLE, 0) }
    }

    /// The same for a state that can do more: it can turn at the end.
    pub(super) fn go_ex(action: u32, to: Vec3, node: u32, near_enough: f32) -> Plan {
        Plan { kind: Kind::MoveToPointEx as u32, ..Plan::go(action, to, node, near_enough) }
    }

    pub(super) fn hurry(self, haste: Haste, braking: bool) -> Plan {
        Plan { accelerated: 1, accel: haste as u32, braking: braking.into(), ..self }
    }

    pub(super) fn say(self, sound: u32, sound_delay: u32) -> Plan {
        Plan { sound, sound_delay, ..self }
    }

    fn hide(action: u32, from: Vec3, sound: u32, sound_delay: u32) -> Plan {
        Plan { to: from, ..Plan::new(Kind::Hide, action, sound, sound_delay) }
    }

    pub(super) fn look_to(at: Vec3, sound: u32, sound_delay: u32) -> Plan {
        Plan { to: at, ..Plan::new(Kind::LookToPoint, action::STAND, sound, sound_delay) }
    }
}

/// To a node of the level
fn go_to_node(action: u32, node: u32, near_enough: f32, sound: u32, delay: Setting, game: Mutant) -> Plan {
    let to = game.node_place(node);
    Plan::go_ex(action, to, node, near_enough).say(sound, game.setting(delay))
}

/// Towards where there is the least cover
fn open_place(game: Mutant) -> Vec3 {
    let dir = game.place(Ask::OpenDirection);
    game.place(Ask::Place).mad(dir, 10.0)
}

fn look_out(time_out: u32, sound: u32, game: Mutant) -> Plan {
    let delay = game.setting(Setting::IdleDelay);
    Plan { time_out, ..Plan::look_to(open_place(game), sound, delay) }
}

fn look_around_open(game: Mutant) -> Plan {
    let plan = Plan::new(Kind::ActionLook, action::LOOK_AROUND, sound::IDLE, game.setting(Setting::IdleDelay));
    Plan { to: open_place(game), ..plan }
}

/// The place, or the nearest one it may go to.
fn nearest_to(to: Vec3, game: Mutant) -> (Vec3, u32) {
    game.tell(to);
    if game.is(Ask::MayGo) {
        return (to, NOWHERE);
    }
    let node = game.number(Ask::MayGoNearest);
    (game.place(Ask::FoundPlace), node)
}

fn random_place(center: Vec3, radius: f32, game: Mutant) -> Vec3 {
    let x = center.x + game.between(-radius, radius);
    let z = center.z + game.between(-radius, radius);
    Vec3::new(x, center.y, z)
}

fn around_leader(action: u32, near_enough: f32, game: Mutant) -> Plan {
    let node = game.node_around(game.number(Ask::LeaderNode), Around::Leader);
    let (to, node) = if node != NOWHERE {
        (game.node_place(node), node)
    } else {
        nearest_to(random_place(game.place(Ask::LeaderPlace), 20.0, game), game)
    };
    Plan::go(action, to, node, near_enough).say(sound::IDLE, game.setting(Setting::IdleDelay))
}

/// Away from an enemy, for a while
pub(super) fn run_away_from(enemy: Ask, game: Mutant) -> Plan {
    let enemy = game.place(enemy);
    let plan = Plan::hide(action::RUN, enemy, sound::AGGRESSIVE, game.setting(Setting::AttackDelay));
    Plan { time_out: 5000, ..plan.hurry(Haste::Aggressive, false) }
}

fn idle(action: u32, time_out: u32, game: Mutant) -> Plan {
    Plan::stand(action, time_out, sound::IDLE, game.setting(Setting::IdleDelay))
}

/// What `rule` tells the state that was chosen.
pub(super) fn plans(rule: Rule, mind: &mut Mind, game: Mutant) -> Plan {
    match (rule, mind.chosen) {
        (Rule::Attack, RUN_AWAY) => run_away_from(Ask::EnemyKnownPlace, game),

        (Rule::Camp, CAMP_HIDE) => {
            go_to_node(action::RUN, mind.node, 1.0, sound::IDLE, Setting::IdleDelay, game).hurry(Haste::Aggressive, false)
        }
        (Rule::Camp, CAMP_CAMP) => look_out(10000, sound::IDLE, game),

        (Rule::HomeDanger, DANGER_HIDE) => {
            go_to_node(action::RUN, mind.node, 1.0, sound::AGGRESSIVE, Setting::AttackDelay, game).hurry(Haste::Aggressive, false)
        }
        (Rule::HomeDanger, DANGER_LOOK) => look_out(2000, sound::AGGRESSIVE, game),
        (Rule::HomeDanger, DANGER_CAMP) => idle(action::LOOK_AROUND, 7000, game).say_instead(sound::AGGRESSIVE),

        (Rule::RestIdle, REST_TO_COVER) => {
            go_to_node(action::WALK, mind.node, 0.0, sound::IDLE, Setting::IdleDelay, game).hurry(Haste::Calm, true)
        }
        (Rule::RestIdle, REST_LOOK) => look_out(2000, sound::IDLE, game),
        (Rule::RestIdle, REST_IDLE) => idle(action::REST, 0, game),

        (Rule::SquadRest, SQUAD_REST_IDLE) => rest_for(5000, 10000, game),
        (Rule::SquadRest, SQUAD_REST_WALK) => around_leader(action::WALK, 2.0, game),

        (Rule::SquadFollow, SQUAD_FOLLOW_IDLE) => rest_for(2000, 3000, game),
        (Rule::ControlledFollow, FOLLOW_WAIT) => rest_for(4000, 6000, game),
        (Rule::SquadFollow, SQUAD_FOLLOW_WALK) | (Rule::ControlledFollow, FOLLOW_WALK) => {
            let delay = game.setting(Setting::IdleDelay);
            let to = if rule == Rule::ControlledFollow {
                random_place(game.place(Ask::FollowedPlace), 10.0, game)
            } else {
                game.place(Ask::OrderPlace)
            };
            let (to, node) = nearest_to(to, game);
            Plan { rebuild: u32::MAX, ..Plan::go_ex(action::WALK, to, node, 2.0).say(sound::IDLE, delay) }
        }

        (Rule::Terrain, TERRAIN_LEVEL_PATH) => {
            let node = game.number(Ask::TaskNode);
            go_to_node(action::WALK, node, 0.0, sound::IDLE, Setting::IdleDelay, game).hurry(Haste::Calm, false)
        }
        (Rule::Terrain, TERRAIN_WAIT) => idle(action::REST, 0, game),

        (Rule::Panic, PANIC_LOOK) => scared(3000, sound::PANIC, game),

        (Rule::HearDanger, HEAR_HIDE) => {
            let place = game.place(Ask::Place);
            let dir = place.sub(game.place(Ask::NoisePlace)).normalize_safe();
            let delay = game.setting(Setting::AttackDelay);
            Plan::hide(action::RUN, place.mad(dir, 1.0), sound::SILENCE, delay).hurry(Haste::Aggressive, false)
        }
        (Rule::HearDanger, HEAR_LOOK) => scared(2000, sound::SILENCE, game),
        (Rule::HearDanger, HEAR_SCARED) => scared(0, sound::SILENCE, game),

        (Rule::HearInteresting, HEAR_GO) => {
            let mut to = game.place(Ask::NoisePlace);
            if game.is(Ask::HasHome) && !game.is_at_home(to) {
                to = game.node_place(game.home_node(HomeNode::Anywhere));
            }
            Plan::go(action::WALK, to, NOWHERE, 2.0).say(sound::IDLE, game.setting(Setting::IdleDelay))
        }
        (Rule::HearInteresting, HEAR_LOOK_AROUND) => look_around_open(game),

        (Rule::Help, HELP_GO) => {
            let node = game.number(Ask::HelpNode);
            go_to_node(action::RUN, node, 0.0, sound::IDLE, Setting::IdleDelay, game).hurry(Haste::Aggressive, true)
        }
        (Rule::Help, HELP_LOOK_AROUND) => idle(action::LOOK_AROUND, 3000, game),

        (Rule::Eat | Rule::GroupEat, chosen) => eat(chosen, rule == Rule::GroupEat, game),

        (Rule::GroupCustom, _) => {
            let sound = match game.number(Ask::Animation) {
                5 => sound::STEAL,
                6 => sound::THREATEN,
                _ => sound::IDLE,
            };
            Plan::stand(action::STAND, 0, sound, game.setting(Setting::EatDelay))
        }

        (Rule::GroupHearDanger, SQUAD) => around_leader(action::RUN, 3.0, game),
        (Rule::GroupHearDanger, HEAR_HIDE) => {
            let home = game.place(Ask::HomePlace);
            game.tell(home.sub(game.place(Ask::NoisePlace)).normalize_safe());
            mind.node = game.number(Ask::HomeNodeTowards);
            let to = if mind.node == NOWHERE { game.place(Ask::Place) } else { game.node_place(mind.node) };
            let delay = game.setting(Setting::AttackDelay);
            Plan::go_ex(action::RUN, to, 0, 3.0).hurry(Haste::Aggressive, true).say(sound::SILENCE, delay)
        }

        (Rule::GroupRestIdle, chosen) => group_idle(chosen, mind, game),
        _ => own::plans(rule, game),
    }
}

impl Plan {
    fn say_instead(self, sound: u32) -> Plan {
        Plan { sound, ..self }
    }
}

fn rest_for(shortest: u32, longest: u32, game: Mutant) -> Plan {
    let plan = idle(action::REST, 0, game);
    Plan { time_out: game.ask(Ask::RollBetween, shortest, longest), ..plan }
}

fn scared(time_out: u32, sound: u32, game: Mutant) -> Plan {
    let plan = Plan::stand(action::STAND, time_out, sound, game.setting(Setting::AttackDelay));
    Plan { spec: manner::SCARED, ..plan }
}

fn eat(chosen: u32, group: bool, game: Mutant) -> Plan {
    match chosen {
        EAT_RUN | EAT_WALK => {
            let to = game.place(if group { Ask::EatenBone } else { Ask::CorpseBone });
            let near_enough = game.setting_of(Setting::CorpseDistance);
            let action = if chosen == EAT_RUN { action::RUN } else { action::WALK };
            Plan::go(action, to, NOWHERE, near_enough).hurry(Haste::Calm, true).say(sound::IDLE, game.setting(Setting::IdleDelay))
        }
        EAT_CHECK => {
            let time = if group { 500 } else { 1500 };
            Plan::stand(action::STAND, time, sound::EAT, game.setting(Setting::EatDelay))
        }
        EAT_WALK_AWAY => {
            let delay = game.setting(Setting::IdleDelay);
            let from = game.place(if group { Ask::EatenPlace } else { Ask::CorpseKnownPlace });
            Plan::hide(action::WALK, from, sound::IDLE, delay).hurry(Haste::Calm, true)
        }
        EAT_REST if group => idle(action::STAND, 500, game),
        EAT_REST => idle(action::REST, 8500, game),
        _ => Plan::NONE,
    }
}

/// Does it smell on its way? A while, or not at all if it is far to go.
fn smells(to: Vec3, game: Mutant) -> bool {
    if game.place(Ask::Place).distance_to(to) > 8.0 {
        game.act(Ask::DoSmellSince, u32::MAX);
        return false;
    }
    let since = game.number(Ask::SmellsSince);
    if since == u32::MAX || since > game.number(Ask::SmellsFor).wrapping_add(4) {
        let walks = game.of(Ask::Roll, 2);
        game.act(Ask::DoSmellSince, if walks { 1 } else { u32::MAX });
        game.act(Ask::DoSmellFor, game.number_of(Ask::Roll, 3));
        return !walks;
    }
    game.act(Ask::DoSmellSince, since + 1);
    true
}

fn group_idle(chosen: u32, mind: &Mind, game: Mutant) -> Plan {
    match chosen {
        REST_WALK | REST_TO_COVER => {
            let mut node = if chosen == REST_TO_COVER { mind.node } else { game.home_node(HomeNode::Mid) };
            if node == NOWHERE {
                node = game.number(Ask::Node);
            }
            let to = game.node_place(node);
            let action = if smells(to, game) { action::WALK_SMELLING } else { action::WALK };
            Plan::go_ex(action, to, node, 0.0).hurry(Haste::Calm, true).say(sound::IDLE, game.setting(Setting::IdleDelay))
        }
        REST_LOOK => look_out(1000, sound::IDLE, game),
        CUSTOM => {
            let sound = if game.number(Ask::Animation) == 6 { sound::THREATEN } else { sound::IDLE };
            idle(action::STAND, 0, game).say_instead(sound)
        }
        _ => Plan::NONE,
    }
}

//! What dogs do in a pack: how they come at an enemy, and when.

use super::next::{goes_on, wanted};
use super::plan::run_away_from;
use super::state::*;
use super::{action, order, sound, Ask, Haste, Mind, Mutant, Orders, Plan, Setting};
use crate::math::{angle, Vec3, PI, PI_DIV_2, PI_DIV_3};

// ---- running to an enemy ----------------------------------------------------------------

/// `SGroupRun`
#[derive(Clone, Copy, Debug, Default)]
pub struct GroupRun {
    next_encircle: u32,
    encircle_time: u32,
    encircle_dir: Vec3,
    intercept_since: u32,
    intercept_time: u32,
    intercept: Vec3,
    remembered_at: u32,
    remembered: Vec3,
    /// Of the enemy
    velocity: Vec3,
}

/// The unit vector, or straight ahead if there is none
fn dir_or_ahead(v: Vec3) -> Vec3 {
    let v = v.normalize_safe();
    if v.magnitude() == 0.0 { Vec3::new(0.0, 0.0, 1.0) } else { v }
}

/// A little, to some side
fn aside(game: Mutant) -> Vec3 {
    let heading = f32::from_bits(game.number_of(Ask::RollTo, (PI * 2.0).to_bits()));
    dir_or_ahead(Vec3::from_hp(heading, 0.0))
}

impl GroupRun {
    pub(super) fn begin(&mut self, now: u32, game: Mutant) {
        self.intercept_since = now;
        self.intercept = aside(game);
        self.intercept_time = 3000 + game.rand(4000);
        self.remembered_at = now;
        self.remembered = game.place(Ask::EnemyPlace);
        self.velocity = Vec3::ZERO;

        if now > self.next_encircle {
            self.encircle_time = 2000 + game.rand(4000);
            self.next_encircle = now.wrapping_add(8000).wrapping_add(game.rand(8000));
        } else {
            self.encircle_time = 0;
        }

        let dir = if game.has_order(order::ATTACK) { game.place(Ask::OrderDirection) } else { self.intercept };
        self.encircle_dir = dir_or_ahead(dir);
    }

    pub(super) fn act(&mut self, mind: &Mind, game: Mutant) -> Orders {
        let now = mind.now;
        if now > self.intercept_since.wrapping_add(self.intercept_time) {
            self.intercept_since = now;
            self.intercept_time = 2000 + game.rand(4000);
            self.intercept = aside(game);
        }

        let enemy = game.place(Ask::EnemyPlace);
        if now > self.remembered_at.wrapping_add(250) {
            let passed = now.wrapping_sub(self.remembered_at) as f32;
            self.velocity = enemy.sub(self.remembered).mul(1000.0 / passed).clamp_abs(Vec3::splat(10.0));
            self.remembered_at = now;
            self.remembered = enemy;
        }

        let speed = game.float(Ask::RunSpeed);
        let place = game.place(Ask::Place);
        let distance = enemy.sub(place).magnitude();
        let (mut target, mut node) = self.way_to(enemy, place, speed, game);
        if !game.of(Ask::IsNode, node) {
            target = enemy;
            node = game.number(Ask::EnemyNode);
        }

        let mut orders = Orders::default();
        orders.act(action::RUN);
        orders.hurry(Haste::Aggressive, false);
        orders.go_to(target, node);
        orders.rebuild(game.number(Ask::RebuildTime));
        orders.use_no_covers();
        orders.say(sound::AGGRESSIVE);
        orders.extrapolate();
        if !game.is_at_home(enemy) || now < mind.since.wrapping_add(self.encircle_time) {
            orders.turn_to(self.encircle_dir);
            orders.take_min_time(false);
        } else {
            orders.turn_nowhere();
            orders.take_min_time(distance >= 5.0);
        }
        orders
    }

    /// To where the enemy will be, and a little aside. Gives the node as far as it can go straight.
    fn way_to(&self, enemy: Vec3, place: Vec3, speed: f32, game: Mutant) -> (Vec3, u32) {
        const TOO_SMALL: f32 = 0.001;
        let to_enemy = enemy.sub(place);
        let distance = to_enemy.magnitude();
        let time = if speed > TOO_SMALL {
            let time = distance / speed;
            if time > 5000.0 { 5000.0 } else { time }
        } else {
            0.0
        };

        let to_prediction = enemy.add(self.velocity.mul(time)).sub(place);
        let is_left = to_prediction.cross(to_enemy).z > 0.0;
        let angle = if distance > TOO_SMALL { 0.5 * time * self.velocity.magnitude() / distance } else { 0.0 };
        let (heading, pitch) = to_enemy.hp();
        let side = if is_left { 1.0 } else { -1.0 };
        let heading = angle::normalize(heading + side * angle);
        let dir = Vec3::from_hp(heading, pitch).normalize_safe();
        let target = place.add(dir.mul(distance)).add(self.intercept.mul(distance).mul(0.5));

        game.tell(target);
        (target, game.ask(Ask::NodeTowards, game.number(Ask::Node), 1))
    }
}

// ---- attacking --------------------------------------------------------------------------

/// `SGroupAttack`
#[derive(Clone, Copy, Debug, Default)]
pub struct GroupAttack {
    /// The enemy, to be sure
    behind_since: u32,
    /// When the dog ran away because of that
    behinder_since: u32,
    more_distance: f32,
    drive_out_since: u32,
    drives_out: u32,
}

/// Does it attack, or only drive the enemy out?
fn is_aggressive(enemy: Vec3, game: Mutant) -> bool {
    let is_actor = game.is(Ask::EnemyIsActor);
    let at_home = game.is_at_home(enemy);
    let at_mid_home = game.is_in(Ask::AtMidHome, enemy);
    let aggressive = game.is(Ask::IsHomeAggressive)
        || (at_home
            && (!is_actor
                || (at_mid_home && game.is(Ask::HearsDanger))
                || game.place(Ask::Place).distance_to(enemy) <= 6.0));
    if !game.is(Ask::HasSquad) {
        return aggressive;
    }
    if aggressive {
        game.act(Ask::DoHomeInDanger, 0);
    }
    game.is(Ask::IsHomeInDanger) || aggressive
}

/// Growls, with the animation for that.
fn growl(game: Mutant) -> u32 {
    game.act(Ask::DoAnimation, 6);
    game.act(Ask::DoCheckState, 0);
    CONTROL_FIRE
}

fn end_animation(game: Mutant) {
    if game.is(Ask::IsAnimated) {
        game.act(Ask::DoEndAnimation, 0);
    }
}

impl GroupAttack {
    pub(super) fn begin(game: Mutant) -> GroupAttack {
        GroupAttack { more_distance: game.between(0.0, 3.0), ..GroupAttack::default() }
    }

    pub(super) fn next(&mut self, mind: &Mind, game: Mutant) -> u32 {
        let id = self.choose(mind, game);
        let stays = if id == KEEP { mind.chosen } else { id };
        if id != STOP && stays != MELEE {
            self.behind_since = 0;
        }
        id
    }

    fn choose(&mut self, mind: &Mind, game: Mutant) -> u32 {
        let on_move = game.is(Ask::AttacksOnMove);
        let enemy = game.place(Ask::EnemyPlace);
        let aggressive = is_aggressive(enemy, game);

        if let Some(id) = wanted(game) {
            return id;
        }
        if goes_on(ATTACK_HOME, mind, game) {
            return if mind.before != ATTACK_HOME {
                ATTACK_HOME
            } else if game.of(Ask::Ends, mind.chosen) {
                FIND_ENEMY
            } else {
                KEEP
            };
        }
        if goes_on(MELEE, mind, game) && !on_move {
            return if self.minds_who_is_behind(mind.now, game) { RUN_AWAY } else { MELEE };
        }
        if !aggressive {
            return self.come_closer(enemy, mind, game);
        }
        end_animation(game);
        if on_move { ON_RUN } else { RUN }
    }

    /// It runs away from an enemy who has been behind it for two seconds, for three.
    fn minds_who_is_behind(&mut self, now: u32, game: Mutant) -> bool {
        if self.behinder_since == 0 {
            if self.behind_since == 0 {
                if !game.faces_enemy(2.0 * PI_DIV_3) {
                    self.behind_since = now;
                }
            } else {
                if game.faces_enemy(PI_DIV_2) {
                    self.behind_since = 0;
                }
                if self.behind_since.wrapping_add(2000) > now {
                    return false;
                }
                self.behinder_since = now;
                self.behind_since = 0;
            }
        }
        if self.behinder_since != 0 {
            if self.behinder_since.wrapping_add(3000) > now {
                return true;
            }
            self.behinder_since = 0;
        }
        false
    }

    /// First it runs, then it walks, then it comes growling, and then it stands and growls.
    fn come_closer(&mut self, enemy: Vec3, mind: &Mind, game: Mutant) -> u32 {
        let has_ended = || game.of(Ask::Ends, mind.chosen);
        let more = self.more_distance;
        let is_farther = |limit: f32| game.place(Ask::Place).distance_to(enemy) > limit + more;
        match mind.before {
            STEAL => if has_ended() { HIDDEN } else { KEEP },
            HIDDEN => {
                if has_ended() {
                    CUSTOM
                } else if is_farther(17.0) {
                    STEAL
                } else {
                    KEEP
                }
            }
            CUSTOM => {
                if !has_ended() {
                    if !is_farther(11.0) {
                        return KEEP;
                    }
                    self.drives_out = 0;
                    return HIDDEN;
                }
                if game.is(Ask::IsAnimated) {
                    return STOP;
                }
                self.drive_out_since = mind.now;
                growl(game)
            }
            CONTROL_FIRE => {
                let is_far = is_farther(7.0);
                let is_long = mind.now.wrapping_sub(self.drive_out_since) > game.setting(Setting::DriveOut);
                if is_far || is_long {
                    end_animation(game);
                    if is_long {
                        self.drives_out = 1;
                    }
                    CUSTOM
                } else if game.is(Ask::IsAnimated) {
                    STOP
                } else {
                    growl(game)
                }
            }
            _ => STEAL,
        }
    }

    pub(super) fn plan(&self, chosen: u32, game: Mutant) -> Plan {
        let come = |action, near_enough, sound| {
            let enemy = game.place(Ask::EnemyPlace);
            let plan = Plan::go_ex(action, enemy, 0, near_enough).hurry(Haste::Aggressive, false);
            let plan = plan.say(sound, game.setting(Setting::IdleDelay));
            Plan { rebuild: game.number(Ask::RebuildTime), ..plan }
        };
        match chosen {
            STEAL => come(action::RUN, 15.0 + self.more_distance, sound::IDLE),
            HIDDEN => come(action::WALK, 10.0 + self.more_distance, sound::IDLE),
            CUSTOM if self.drives_out != 0 => come(action::WALK_GROWLING, 1.0, sound::THREATEN),
            CUSTOM => come(action::WALK_GROWLING, 6.0 + self.more_distance, sound::THREATEN),
            RUN_AWAY => run_away_from(Ask::EnemyPlace, game),
            _ => Plan::NONE,
        }
    }
}

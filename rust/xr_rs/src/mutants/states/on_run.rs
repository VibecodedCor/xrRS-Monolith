//! Attacks on the run: a mutant runs past its enemy, strikes, runs on, and turns to do it again.

use super::{action, sound, Ask, Haste, Mutant, Orders, Setting, NOWHERE};
use crate::math::scalar::{deg2rad, max};
use crate::math::{crt, Vec3};
use crate::mutants::fight::whole;

/// `SAttackOnRun::EPhase`
mod phase {
    /// To the enemy
    pub const CLOSE: u32 = 0;
    /// Away from it, to be able to run again
    pub const PREPARE: u32 = 2;
}

/// `SAttackOnRun::ESide`
mod side {
    pub const LEFT: u32 = 0;
    pub const RIGHT: u32 = 1;
}

/// `EMotionAnim`: the strikes to each side
const STRIKES: [u32; 2] = [70, 71];
const ANIM_NONE: u32 = u32::MAX;

/// `EControlType`
const ANTI_AIM: u32 = 18;
const ROTATION_JUMP: u32 = 7;

/// `SAttackOnRun`
#[derive(Clone, Copy, Debug, Default)]
pub struct AttackOnRun {
    phase: u32,
    phase_since: u32,
    prepare_start: Vec3,
    prepare_side: u32,
    attack_side: u32,
    attack_side_since: u32,
    /// Jump and turn
    may_rotate: u32,
    attacks: u32,
    attack_ends: u32,
    min_time: u32,
    min_time_since: u32,
    min_time_period: u32,
    target: Vec3,
    target_node: u32,
    /// Of each side
    animation: [u32; 2],
    hit_time: [f32; 2],
    predicted_at: u32,
    enemy_was: Vec3,
    enemy_velocity: Vec3,
    enemy_will_be: Vec3,
    jumps: u32,
    keeps_target: u32,
    keeps_target_since: u32,
}

/// `v` turned around the Y axis, flat
fn turned(v: Vec3, cos: f32, sin: f32) -> Vec3 {
    Vec3::new(v.x * cos - v.z * sin, 0.0, v.x * sin + v.z * cos)
}

impl AttackOnRun {
    pub(super) fn begin(&mut self, now: u32, game: Mutant) {
        self.target_node = NOWHERE;
        self.attacks = 0;
        // The strike of an attack before this one, which would never end otherwise
        if STRIKES.contains(&game.number(Ask::Override)) {
            game.act(Ask::DoClearOverride, 0);
        }
        self.attack_side = if game.rand(2) != 0 { side::RIGHT } else { side::LEFT };
        self.min_time_since = 0;
        self.min_time_period = 0;
        self.may_rotate = (game.rand(2) == 0).into();
        self.enemy_velocity = Vec3::ZERO;
        self.predicted_at = 0;
        self.set_phase(phase::CLOSE, now, game);
        self.attack_ends = 0;
        self.jumps = game.number(Ask::IsJumping);
        self.keeps_target = 0;
        self.choose_strikes(game);
    }

    fn set_phase(&mut self, phase: u32, now: u32, game: Mutant) {
        self.phase = phase;
        self.phase_since = now;
        if phase == phase::CLOSE {
            // Choose the side again.
            self.attack_side_since = 0;
        } else {
            self.prepare_start = game.place(Ask::Place);
            self.may_rotate = (game.rand(2) == 0).into();
            let to_enemy = game.place(Ask::EnemyPlace).sub(self.prepare_start);
            let looks = game.place(Ask::Looks);
            let is_left = to_enemy.x * looks.z - to_enemy.z * looks.x > 0.0;
            self.prepare_side = if is_left { side::LEFT } else { side::RIGHT };
        }
    }

    fn choose_strikes(&mut self, game: Mutant) {
        for (i, strike) in STRIKES.into_iter().enumerate() {
            // There always are some.
            let variants = game.number_of(Ask::Variants, strike);
            self.animation[i] = if variants != 0 { game.rand(variants) } else { 0 };
            self.hit_time[i] = game.float_of(Ask::HitTime, strike, self.animation[i]);
        }
    }

    /// Where will the enemy be when the mutant gets there?
    fn predict(&mut self, now: u32, game: Mutant) {
        let factor = game.setting_of(Setting::Prediction);
        let enemy = game.place(Ask::EnemyPlace);
        let place = game.place(Ask::Place);
        let distance = enemy.sub(place).magnitude();
        if distance > game.setting_of(Setting::FarRadius) * 2.0 {
            self.enemy_will_be = enemy;
            return;
        }

        let speed = game.float(Ask::Speed);
        let time = if speed > 0.0001 { distance / speed } else { 0.0 };
        let passed = now.wrapping_sub(self.predicted_at) as f32 / 1000.0;
        if passed > 1.0 {
            if self.predicted_at != 0 {
                self.enemy_velocity = if passed < 2.0 { enemy.sub(self.enemy_was) / passed } else { Vec3::ZERO };
            }
            self.predicted_at = now;
            self.enemy_was = enemy;
        }

        self.enemy_will_be = enemy.add(self.enemy_velocity.mul(time).mul(factor));
        if self.enemy_will_be.sub(place).magnitude() < 0.01 {
            self.enemy_will_be = enemy;
            if self.enemy_will_be.sub(place).magnitude() < 0.01 {
                self.enemy_will_be.x += 1.0;
            }
        }
    }

    fn go_to_enemy_node(&mut self, game: Mutant) {
        self.target_node = game.number(Ask::EnemyNode);
        self.target = game.node_place(self.target_node);
    }

    fn finds_node(&mut self, at: Vec3, game: Mutant) -> bool {
        game.tell(at);
        let node = game.number(Ask::NodeUnder);
        if node != NOWHERE {
            self.target_node = node;
        }
        node != NOWHERE
    }

    /// Anywhere around the enemy
    fn go_somewhere_around(&mut self, far_radius: f32, game: Mutant) {
        let enemy = game.place(Ask::EnemyPlace);
        let step = deg2rad(360.0) / 8.0;
        for i in 0..8 {
            let at = enemy.add(Vec3::new(far_radius, 0.0, 0.0).rotate_xz(step * i as f32));
            if self.finds_node(at, game) {
                self.target = at;
                return;
            }
        }
        self.go_to_enemy_node(game);
    }

    fn change_phase(&mut self, now: u32, place: Vec3, to_enemy: Vec3, to_prediction: f32, game: Mutant) {
        let far_radius = game.setting_of(Setting::FarRadius);
        let is_long = |phase_since: u32| now > phase_since.wrapping_add(3000);
        if self.phase == phase::PREPARE {
            if now as f32 > self.phase_since as f32 + game.setting_of(Setting::PrepareTime) * 1000.0
                || (to_prediction < 3.0 && is_long(self.phase_since))
                || self.prepare_start.distance_to(place) > far_radius * 2.0
                || to_enemy.magnitude() > far_radius + 3.0
            {
                self.set_phase(phase::CLOSE, now, game);
            }
        } else if self.phase == phase::CLOSE {
            // It has run past the enemy, who is behind it now.
            if game.place(Ask::Looks).angle_to(to_enemy) > deg2rad(140.0)
                && to_prediction < 4.0
                && is_long(self.phase_since)
            {
                self.set_phase(phase::PREPARE, now, game);
            }
            if now.wrapping_sub(self.phase_since) > whole(1000.0 * game.setting_of(Setting::MaxCloseTime)) {
                self.set_phase(phase::PREPARE, now, game);
            }
        }
    }

    /// The way to run past the enemy, or around it
    fn way_past(&self, to_prediction: Vec3, distance: f32, game: Mutant) -> Vec3 {
        let far_radius = game.setting_of(Setting::FarRadius);
        if self.phase == phase::PREPARE {
            let sign = if self.prepare_side == side::LEFT { -1.0 } else { 1.0 };
            let angle = max(deg2rad(30.0), 5.0 / far_radius) * sign;
            let from_enemy = turned(to_prediction.neg(), crt::cosf(angle), crt::sinf(angle));
            return to_prediction.add(from_enemy.normalize().mul(far_radius));
        }

        let attack_radius = game.setting_of(Setting::AttackRadius);
        if distance > attack_radius {
            // A tangent
            let cos = (distance * distance - attack_radius * attack_radius).sqrt() / distance;
            let sign = if self.attack_side == side::RIGHT { -1.0 } else { 1.0 };
            let sin = attack_radius / distance * sign;
            let to_side = turned(to_prediction, cos, sin);
            return to_side.normalize().mul(to_side.magnitude() + 3.0);
        }

        let mut dir = to_prediction.cross(Vec3::new(0.0, 1.0, 0.0)).normalize();
        if game.place(Ask::Looks).normalize().dot(dir) < 0.0 {
            dir = dir.neg();
        }
        dir.normalize().mul((far_radius * far_radius - distance * distance).sqrt())
    }

    fn choose_target(&mut self, now: u32, game: Mutant) {
        let far_radius = game.setting_of(Setting::FarRadius);
        let place = game.place(Ask::Place);
        let to_enemy = game.place(Ask::EnemyPlace).sub(place);
        if to_enemy.magnitude() > far_radius * 2.0 {
            self.go_to_enemy_node(game);
            self.enemy_will_be = self.target;
            return;
        }

        let to_prediction = self.enemy_will_be.sub(place);
        let distance = to_prediction.magnitude();
        self.change_phase(now, place, to_enemy, distance, game);

        let way = if self.keeps_target != 0 {
            let way = self.target.sub(place);
            if way.magnitude() < 1.0 || now > self.keeps_target_since.wrapping_add(1000) {
                self.keeps_target = 0;
                self.set_phase(phase::PREPARE, now, game);
            }
            way
        } else {
            self.way_past(to_prediction, distance, game)
        };
        self.target = place.add(way);

        game.tell(self.target);
        let node = game.ask(Ask::NodeTowards, game.number(Ask::EnemyNode), 0);
        let is_enemy_near_way = game.of(Ask::IsNode, node);
        if self.phase == phase::CLOSE {
            if is_enemy_near_way && self.finds_node(self.target, game) {
                return;
            }
            self.go_to_enemy_node(game);
            self.enemy_will_be = self.target;
            if game.number(Ask::Node) == self.target_node {
                self.set_phase(phase::PREPARE, now, game);
            }
        } else if !self.finds_node(self.target, game) {
            self.go_somewhere_around(far_radius, game);
        }
    }

    /// Every now and then: the side the enemy is on, or the other one if it was that already
    fn choose_side(&mut self, now: u32, game: Mutant) {
        let looks = game.place(Ask::Looks);
        let place = game.place(Ask::Place);
        let to_enemy = game.place(if self.attacks != 0 { Ask::VictimPlace } else { Ask::EnemyPlace }).sub(place);
        let is_right = looks.x * to_enemy.z - looks.z * to_enemy.x > 0.0;
        let (side, other) = if is_right { (side::RIGHT, side::LEFT) } else { (side::LEFT, side::RIGHT) };
        let period = whole(game.setting_of(Setting::SidePeriod) * 1000.0);
        if now > self.attack_side_since.wrapping_add(period) {
            self.attack_side = if self.attack_side != side { side } else { other };
            self.attack_side_since = now;
        }
    }

    /// Is it at the distance from which a strike hits?
    fn reaches(&mut self, now: u32, is_enemy: bool, game: Mutant) -> bool {
        let place = game.place(Ask::Place);
        let whom = if is_enemy { self.enemy_will_be } else { game.place(Ask::RememberedPlace) };
        let to_enemy = Vec3 { y: 0.0, ..whom.sub(place) };
        let distance = to_enemy.magnitude();
        let run_up = self.hit_time[self.attack_side as usize] * game.float(Ask::Speed);
        let farthest = (run_up + game.float(Ask::ReachMax)) * 0.9;
        let nearest = (run_up + game.float(Ask::ReachMin) * 0.5) * 0.9;

        let looks = Vec3 { y: 0.0, ..game.place(Ask::Looks) };
        let is_ahead = to_enemy.angle_to(looks) < deg2rad(30.0);
        if distance < nearest && self.phase == phase::CLOSE && now > self.phase_since.wrapping_add(3000) && is_enemy {
            self.set_phase(phase::PREPARE, now, game);
        }
        is_ahead && distance < farthest && distance > nearest
    }

    fn strike(&mut self, now: u32, game: Mutant) {
        if self.attacks != 0 {
            if now > self.attack_ends {
                self.choose_strikes(game);
                self.attacks = 0;
                if STRIKES.contains(&game.number(Ask::Override)) {
                    game.act(Ask::DoClearOverride, 0);
                }
            }
        } else if self.jumps == 0 && game.number(Ask::Override) == ANIM_NONE && self.phase == phase::CLOSE {
            let mut first = 1;
            loop {
                let is_enemy = match game.number_of(Ask::NextRemembered, first) {
                    0 => break,
                    whom => whom == 2,
                };
                first = 0;
                if self.reaches(now, is_enemy, game) {
                    self.begin_strike(now, game);
                    break;
                }
            }
        }

        let jumps = game.number(Ask::IsJumping);
        if self.jumps != 0 && jumps == 0 {
            self.set_phase(phase::PREPARE, now, game);
        }
        self.jumps = jumps;
    }

    fn begin_strike(&mut self, now: u32, game: Mutant) {
        game.act(Ask::DoAttackRemembered, 0);
        game.act(Ask::DoOnRunHit, 0);
        self.attacks = 1;
        self.keeps_target = 1;
        self.keeps_target_since = now;
        self.choose_side(now, game);

        let strike = STRIKES[self.attack_side as usize];
        let variant = self.animation[self.attack_side as usize];
        self.attack_ends = now.wrapping_add(whole(1000.0 * game.float_of(Ask::AnimationLength, strike, variant)));
        game.act_on(Ask::DoOverride, strike, variant);
    }

    pub(super) fn act(&mut self, now: u32, game: Mutant) -> Orders {
        self.predict(now, game);
        self.choose_target(now, game);
        if now > self.min_time_since.wrapping_add(self.min_time_period) {
            self.min_time_since = now;
            self.min_time_period = 3000 + game.rand(3000);
            self.min_time = (game.rand(2) == 0).into();
        }
        self.strike(now, game);
        self.choose_side(now, game);

        let mut orders = Orders::default();
        orders.act(action::RUN);
        orders.hurry(Haste::Aggressive, false);
        orders.go_to(self.target, self.target_node);
        orders.rebuild(if self.attacks != 0 { 20 } else { 150 });
        orders.use_covers(0.1, 30.0, 1.0, 30.0);
        orders.take_min_time(self.phase == phase::CLOSE);
        orders.say(sound::AGGRESSIVE);
        orders.extrapolate();
        orders.turn_nowhere();
        orders
    }

    /// May something else control the mutant meanwhile?
    pub(super) fn allows(&self, control: u32, game: Mutant) -> bool {
        match control {
            ANTI_AIM => self.phase == phase::CLOSE && self.attacks == 0,
            ROTATION_JUMP => {
                let distance = game.place(Ask::EnemyPlace).distance_to(game.place(Ask::Place));
                self.phase == phase::CLOSE && self.may_rotate != 0 && distance < 10.0
            }
            _ => true,
        }
    }
}

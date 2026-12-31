//! How a chimera attacks: it runs around its enemy, crouches and jumps at it, a few times, and then
//! jumps to somewhere else to begin again. Before that it may threaten.

use super::next::starts as may_start;
use super::own::distance;
use super::{action, animation, manner, sound, Ask, Haste, Mind, Mutant, Orders, Own, Plan, Rule, Setting, NOWHERE};
use crate::math::scalar::{clamp, deg2rad, min};
use crate::math::{angle, crt, Vec3};

// ---- threatening -------------------------------------------------------------------------

use super::state::{CHIMERA_STEALS as STEALS, CHIMERA_THREATENS as THREATENS, CHIMERA_WALKS as WALKS};

pub(super) fn starts(rule: Rule, mind: &Mind, game: Mutant) -> Option<bool> {
    Some(match rule {
        Rule::Threaten => {
            !game.is(Ask::IsWorstEnemy)
                && !(distance(Ask::Place, Ask::EnemyKnownPlace, game) < 3.0)
                && !game.is(Ask::IsHit)
                && !game.is(Ask::HearsDanger)
                // The time is when it did that last.
                && mind.time.wrapping_add(10000) <= mind.now
        }
        Rule::ThreatenWalk => distance(Ask::EnemyKnownPlace, Ask::Place, game) < 8.0,
        Rule::ThreatenSteal => distance(Ask::EnemyKnownPlace, Ask::Place, game) > 8.0,
        _ => return None,
    })
}

pub(super) fn ends(rule: Rule, mind: &Mind, game: Mutant) -> Option<bool> {
    Some(match rule {
        Rule::Threaten => {
            distance(Ask::Place, Ask::EnemyKnownPlace, game) < 3.0
                || game.is(Ask::IsHit)
                || game.is(Ask::IsWorstEnemy)
        }
        Rule::ThreatenWalk => distance(Ask::EnemyKnownPlace, Ask::Place, game) < 5.0,
        Rule::ThreatenSteal => distance(Ask::EnemyKnownPlace, Ask::Place, game) < 8.0,
        Rule::ThreatenRoar => mind.is_over(4000),
        _ => return None,
    })
}

/// It threatens, and comes nearer in between.
pub(super) fn threatens(mind: &Mind, game: Mutant) -> u32 {
    let nearer = [STEALS, WALKS].into_iter().find(|&id| mind.before == THREATENS && may_start(id, game));
    nearer.unwrap_or(THREATENS)
}

pub(super) fn roars(orders: &mut Orders, game: Mutant) {
    orders.act_so(action::STAND, manner::THREATENING);
    orders.say(sound::THREATEN);
    orders.look_at(game.place(Ask::EnemyPlace), 1200);
}

pub(super) fn comes_nearer(action: u32, rebuild: fn(Mutant) -> u32, game: Mutant) -> Plan {
    let to = game.place(Ask::EnemyKnownPlace);
    let node = game.number(Ask::EnemyKnownNode);
    let plan = Plan::go_ex(action, to, node, 2.0).hurry(Haste::Calm, false);
    let plan = plan.say(sound::IDLE, game.setting(Setting::IdleDelay));
    Plan { rebuild: rebuild(game), ..plan }
}

// ---- jumping -----------------------------------------------------------------------------

/// `SChimeraAttack::EPhase`
mod phase {
    pub const RUNS: u32 = 0;
    pub const AIMS: u32 = 1;
    pub const CROUCHES: u32 = 2;
}

/// `SChimeraAttack::ESide`
mod side {
    pub const NONE: u32 = 0;
    pub const LEFT: u32 = 1;
    pub const RIGHT: u32 = 2;
}

/// Where else it jumps to: so many places on each side of its enemy
const JUMPS_ASIDE: u32 = 5;

/// The angle between two of these places
fn jump_step() -> f32 {
    deg2rad(360.0) / (2 * JUMPS_ASIDE) as f32
}

/// `SChimeraAttack`
#[derive(Clone, Copy, Debug, Default)]
pub struct ChimeraAttack {
    phase: u32,
    phase_until: u32,
    /// On which it runs around its enemy
    side: u32,
    side_until: u32,
    /// Jumps at the enemy
    strikes_done: u32,
    /// Jumps to somewhere else after that
    prepared: u32,
    jumped_at: u32,
    lurks_until: u32,
    target: Vec3,
    node: u32,
    jumps_to: Vec3,
    /// The next jump
    strikes: u32,
    run_distance: f32,
}

/// Where the two are
#[derive(Clone, Copy)]
struct Scene {
    now: u32,
    own: Vec3,
    enemy: Vec3,
    enemy_looks: Vec3,
}

impl Scene {
    /// A little farther than the enemy
    fn past_enemy(&self) -> Vec3 {
        self.enemy.add(self.enemy.sub(self.own).normalize().mul(1.0))
    }

    fn behind_enemy(&self, distance: f32) -> Vec3 {
        self.enemy.sub(self.enemy_looks.mul(distance))
    }

    fn around_enemy(&self, from_enemy: Vec3, angle: f32) -> Vec3 {
        self.enemy.add(from_enemy.rotate_xz(angle))
    }
}

fn may_jump(to: Vec3, game: Mutant) -> bool {
    game.is_in(Ask::MayJump, to) && game.is(Ask::IsOnLevel) && !game.is(Ask::JumpHits)
}

impl ChimeraAttack {
    /// `SChimeraAttack::EPhase`, which scripts may ask for
    pub(super) fn phase(&self) -> u32 {
        self.phase
    }

    pub(super) fn begin(&mut self, now: u32, game: Mutant) {
        // From farther away than this it only runs. The radius may be more than it can jump.
        let (radius, jump) = (game.own_of(Own::AttackRadius), game.float(Ask::JumpDistance));
        let aside = min(radius * crt::sinf(jump_step()), jump * 0.99);
        *self = ChimeraAttack {
            phase: phase::RUNS,
            phase_until: 0,
            side: side::NONE,
            strikes_done: 0,
            prepared: 0,
            jumped_at: now,
            lurks_until: 0,
            node: NOWHERE,
            strikes: 0,
            run_distance: radius * crt::cosf(jump_step()) + (jump * jump - aside * aside).sqrt(),
            ..*self
        };
    }

    fn go_to_enemy(&mut self, game: Mutant) {
        self.node = game.number(Ask::EnemyNode);
        self.target = game.node_place(self.node);
    }

    fn find_node(&mut self, game: Mutant) {
        game.tell(self.target);
        self.node = game.number(Ask::NodeAt);
    }

    fn turn_quickly(&self, orders: &mut Orders, game: Mutant) {
        game.tell(self.target);
        let from_right = game.is(Ask::IsFromRight);
        orders.play(if from_right { animation::TURN_FAST_RIGHT } else { animation::TURN_FAST_LEFT }, 0);
    }

    // ---- where to?

    fn choose_strike(&mut self, scene: Scene, game: Mutant) -> bool {
        let to = [scene.past_enemy(), scene.enemy].into_iter().find(|&to| may_jump(to, game));
        if let Some(to) = to {
            self.target = to;
            self.strikes = 1;
        }
        to.is_some()
    }

    /// At the enemy, or else behind it, or else around it, or else at the enemy
    fn choose_jump(&mut self, strikes: bool, scene: Scene, game: Mutant) -> bool {
        if strikes && self.choose_strike(scene, game) {
            return true;
        }

        self.strikes = 0;
        let roll = game.number(Ask::Rand);
        let widest = super::to_whole(game.own_of(Own::AttackRadius) - 3.0);
        let behind = scene.behind_enemy(3.0 + (roll % widest) as f32);
        if may_jump(behind, game) {
            self.target = behind;
            return true;
        }
        for i in 1..=JUMPS_ASIDE {
            let side = if game.rand(2) != 0 { -1.0 } else { 1.0 };
            let to = scene.around_enemy(behind.sub(scene.enemy), jump_step() * i as f32 * side);
            if scene.own.sub(to).magnitude() >= 7.0 && may_jump(to, game) {
                self.target = to;
                return true;
            }
        }
        self.choose_strike(scene, game)
    }

    /// Behind the enemy, if that is near, or else around it
    fn choose_way(&mut self, scene: Scene, game: Mutant) -> bool {
        const PLACES: u32 = 8;
        let radius = game.own_of(Own::AttackRadius);
        let behind = scene.behind_enemy(radius);
        let (to_behind, to_enemy) = (behind.sub(scene.own), scene.enemy.sub(scene.own));
        if to_behind.magnitude() < 5.0 {
            self.target = behind;
            return true;
        }

        if self.side == side::NONE || scene.now > self.side_until {
            let to_left = to_enemy.x * to_behind.z - to_enemy.z * to_behind.x > 0.0;
            // Half the time it takes the other side.
            let to_left = to_left != (game.rand(2) == 0);
            self.side = if to_left { side::LEFT } else { side::RIGHT };
            self.side_until = scene.now.wrapping_add(4000);
        }
        let from_enemy = to_enemy.normalize().mul(-radius);
        let step = deg2rad(360.0) / PLACES as f32;
        let side = if self.side == side::LEFT { -1.0 } else { 1.0 };
        let mut around = (1..=PLACES).map(|i| scene.around_enemy(from_enemy, step * i as f32 * side));
        let to = around.find(|&to| game.is_in(Ask::IsOnLevel, to));
        if let Some(to) = to {
            self.target = to;
        }
        to.is_some()
    }

    // ---- what does it do?

    /// It turns to where it jumps, and may wait there while it is not seen.
    fn aim(&mut self, scene: Scene, orders: &mut Orders, game: Mutant) {
        self.target = self.jumps_to;
        if self.strikes != 0 {
            self.target = scene.past_enemy();
            if game.is_in(Ask::IsOnLevel, self.target) {
                self.node = game.number(Ask::NodeAt);
            } else {
                self.go_to_enemy(game);
            }
        }

        let target_heading = self.target.sub(scene.own).normalize().h();
        let heading = game.place(Ask::Looks).normalize().h();
        let is_aimed = (target_heading - heading).abs() < deg2rad(20.0);
        let lurks = scene.now < self.lurks_until && !game.is(Ask::EnemySees);
        if !lurks {
            self.lurks_until = 0;
        }
        orders.stop_playing();
        if !is_aimed || lurks {
            if is_aimed {
                orders.play(animation::PREPARE_ATTACK, 0);
            } else {
                self.turn_quickly(orders, game);
            }
            orders.look_at(self.target, 0);
            return;
        }

        game.act(Ask::DoLetMove, 0);
        let mut may = may_jump(self.target, game);
        if !may && self.strikes != 0 {
            // To where it wanted to at first
            self.target = self.jumps_to;
            self.find_node(game);
            may = may_jump(self.target, game);
        }
        self.phase = if may {
            self.phase_until = scene.now.wrapping_add(game.animation_time(animation::UPPER_ATTACK));
            phase::CROUCHES
        } else {
            phase::RUNS
        };
        self.side = side::NONE;
        self.lurks_until = 0;
    }

    fn jump(&self, scene: Scene, game: Mutant) -> bool {
        let target_heading = angle::normalize(-self.target.sub(scene.own).h());
        if angle::difference(game.float(Ask::Heading), target_heading) > 1.0 {
            return false;
        }
        game.tell(self.target);
        game.of(Ask::DoJump, self.strikes)
    }

    fn crouch(&mut self, prepares: bool, most_prepared: u32, scene: Scene, orders: &mut Orders, game: Mutant) {
        orders.stop_playing();
        if scene.now <= self.phase_until {
            orders.play(animation::UPPER_ATTACK, 0);
            return;
        }
        if self.jump(scene, game) {
            self.jumped_at = scene.now;
            if self.strikes != 0 {
                self.strikes_done = self.strikes_done.wrapping_add(1);
            } else if prepares {
                self.prepared = self.prepared.wrapping_add(1);
                if self.prepared == most_prepared {
                    (self.strikes_done, self.prepared) = (0, 0);
                }
            }
        }
        self.go_to_enemy(game);
        self.phase = phase::RUNS;
    }

    pub(super) fn act(&mut self, now: u32, game: Mutant) -> Orders {
        let (enemy, own) = (game.place(Ask::EnemyPlace), game.place(Ask::Place));
        let enemy_looks = game.place(Ask::EnemyLooks).normalize();
        let scene = Scene { now, own, enemy, enemy_looks };
        let to_enemy = enemy.sub(own);
        let distance = to_enemy.magnitude();
        let cosine = clamp(to_enemy.normalize().dot(enemy_looks), -1.0, 1.0);
        let is_behind = crt::acosf(cosine) < deg2rad(30.0) && distance >= 6.0;

        let (most_strikes, most_prepared) = (game.own(Own::MostStrikes), game.own(Own::MostPrepared));
        let prepares = self.strikes_done == most_strikes;
        let pause = game.own(if prepares { Own::PreparePause } else { Own::StrikePause });
        let may_jump_again = now > self.jumped_at.wrapping_add(pause);

        let mut orders = Orders::default();
        match self.phase {
            phase::AIMS => self.aim(scene, &mut orders, game),
            phase::CROUCHES => self.crouch(prepares, most_prepared, scene, &mut orders, game),
            _ if game.is(Ask::IsJumping) => {}
            _ if distance >= self.run_distance => self.go_to_enemy(game),
            _ => {
                let jumps = may_jump_again && self.choose_jump(!prepares, scene, game);
                if jumps || self.choose_way(scene, game) {
                    self.find_node(game);
                } else {
                    self.go_to_enemy(game);
                }
                if jumps {
                    self.jumps_to = self.target;
                    self.phase = phase::AIMS;
                    if is_behind {
                        self.lurks_until = now.wrapping_add(game.own(Own::LurkTime));
                    }
                    game.act(Ask::DoStandStill, 0);
                    self.turn_quickly(&mut orders, game);
                }
            }
        }

        orders.act(action::RUN);
        orders.turn_nowhere();
        orders.take_min_time(false);
        orders.hurry(Haste::Aggressive, false);
        orders.rebuild(250);
        orders.extrapolate();
        orders.go_to(self.target, self.node);
        orders
    }
}

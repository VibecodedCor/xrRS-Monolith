//! What a rat thinks (`rat_state_*.cpp`), its morale, its home, its group and its squad

use super::small::{BULLET_HIT, SHOOTING};
use super::world::in_a_while;
use super::{direction, Attack, Mind, Rat, NONE};
use crate::ground::point_of;
use crate::math::angle::{difference, normalize};
use crate::math::random::Shared;
use crate::math::scalar::{clamp, is_zero};
use crate::math::{crt, Vec3, EPS_L, EPS_S, PI, PI_DIV_6, PI_MUL_2};
use crate::mutants::beast::living::{squad_of, WORLD};
use crate::mutants::beast::{game, object, Who};
use crate::navigation::here;
use core::ptr::null;

/// `ERatStates`. Nothing led to the others: dead, passive, pursuit, and eating, since rats that live never found food useful.
pub mod state {
    pub const FREE_ACTIVE: u32 = 1;
    pub const ATTACK_RANGE: u32 = 3;
    pub const ATTACK_MELEE: u32 = 4;
    pub const UNDER_FIRE: u32 = 5;
    pub const RETREAT: u32 = 6;
    pub const FREE_RECOIL: u32 = 8;
    pub const RETURN_HOME: u32 = 9;
    pub const NO_WAY: u32 = 11;
}

/// How long nobody attacks after there was no way, in ms
const NEXT_ATTACK: u32 = 2000;

/// Takes over a squad that has nobody, and tells its members their places when it has become larger or smaller.
pub(super) unsafe fn lead(rat: &Rat, squad_count: &mut u32, around: Who) {
    let Some(squad) = squad_of(rat.me()) else { return };
    if squad.leader() != rat.me() && !game().life_of(squad.leader()).is_some_and(|life| life.is_alive()) {
        squad.set_leader(rat.me());
    }
    let size = squad.count(&WORLD);
    if size != 0 && squad.leader() == rat.me() && *squad_count != size {
        squad.rank(around, false, &WORLD);
        *squad_count = squad.count(&WORLD);
    }
}

/// `to - from` over their distance
fn towards(from: Vec3, to: Vec3, distance: f32) -> Vec3 {
    Vec3::new((to.x - from.x) / distance, (to.y - from.y) / distance, (to.z - from.z) / distance)
}

impl Mind<'_> {
    // ---- its group ----

    /// Becomes an active one, and thinks more often then
    pub unsafe fn join(&mut self) {
        if !self.o.is_active {
            self.o.is_active = true;
            self.counts(1);
            self.rat.paces(self.k.active_min, self.k.active_max);
        }
    }

    pub unsafe fn leave(&mut self) {
        if self.o.is_active {
            self.o.is_active = false;
            self.counts(u32::MAX);
            self.rat.paces(self.s.passive_min, self.s.passive_max);
        }
    }

    /// Among the active ones of its group
    unsafe fn counts(&self, more: u32) {
        let active = &self.rat.group().active;
        active.set(active.get().wrapping_add(more));
    }

    // ---- its morale ----

    fn calm_down(&mut self) {
        let k = self.k;
        self.b.morale = clamp(self.b.morale, k.morale_least, k.morale_most);
        if self.b.now.wrapping_sub(self.o.morale_at) <= k.morale_interval {
            return;
        }
        self.o.morale_at = self.b.now;
        if self.o.is_dead {
            return;
        }
        if self.b.morale < k.morale_normal {
            self.b.morale += k.morale_restore;
            if self.b.morale > k.morale_normal {
                self.b.morale = k.morale_normal;
            }
        } else if self.b.morale > k.morale_normal {
            self.b.morale -= k.morale_restore;
            if self.b.morale < k.morale_normal {
                self.b.morale = k.morale_normal;
            }
        }
        self.b.morale = clamp(self.b.morale, k.morale_least, k.morale_most);
    }

    // ---- its home ----

    /// The next home is where a branch of the map leads to that it likes. Back to where it came from only if there is no
    /// other way.
    unsafe fn choose_next_home(&mut self, random: &Shared) {
        let from = self.o.there;
        let graph = here::map().expect("rats need a map").graph();
        let branches = graph.edges(graph.vertex(from));
        // As often as it likes it
        let liked = || {
            branches.iter().flat_map(|branch| {
                let to = u32::from(branch.vertex_id);
                core::iter::repeat_n(to, self.rat.likes(graph.vertex(to).terrain))
            })
        };
        let good = liked().filter(|&to| to != self.o.here).count();
        let chosen = if good != 0 { random.rand_i_range(0, good as i32) } else { 0 };
        let next = liked().filter(|&to| good == 0 || to != self.o.here).nth(chosen as usize);
        if let Some(to) = next {
            self.o.here = self.o.there;
            self.o.there = to;
            self.o.moves_home_at = in_a_while();
        }
    }

    unsafe fn go_home(&mut self, random: &Shared) {
        if !self.b.is_alive {
            return;
        }
        if self.rat.leader().id() != self.rat.object.id() {
            let leader = self.rat.leading_rat();
            let home = leader.map_or(self.o.home, |leader| leader.own.get().home);
            if self.o.home.distance_to(home) > EPS_L {
                self.join();
            }
            self.o.home = home;
        }
        if self.b.now < self.o.moves_home_at || point_of(self.rat.cell()).map(u32::from) != Some(self.o.there) {
            return;
        }
        self.choose_next_home(random);
        self.o.home = here::map().expect("rats need a map").graph().vertex(self.o.there).level_point;
    }

    // ---- what it thinks ----

    pub unsafe fn think(&mut self, random: &Shared) {
        self.calm_down();
        self.go_home(random);

        let state = self.rat.states.borrow().last().copied().unwrap_or(state::FREE_ACTIVE);
        let last = self.o.last_state;
        if state != last {
            self.end(last);
            self.o.last_state = state;
            self.begin(state, random);
        }
        self.go_on(state, random);
    }

    fn push(&self, state: u32) {
        self.rat.states.borrow_mut().push(state);
    }
    fn pop(&self) {
        self.rat.states.borrow_mut().pop();
    }
    fn change(&self, state: u32) {
        self.pop();
        self.push(state);
    }

    // ---- questions ----

    fn is_due(&self) -> bool {
        self.b.now.wrapping_sub(self.o.queried) > 2000 || self.o.queried == 0
    }
    fn on_path(&self) -> bool {
        self.o.on_path
    }
    fn has_enemy(&self) -> bool {
        self.b.has_enemy
    }
    fn is_near_home(&self) -> bool {
        self.b.at.distance_to(self.o.home) < self.k.home_radius
    }
    fn is_enemy_too_far(&self) -> bool {
        self.o.home.distance_to(self.b.enemy) > self.k.pursuit
    }
    fn is_out_of_reach(&self) -> bool {
        self.b.enemy.distance_to(self.b.at) > self.k.attack_distance
    }
    fn is_turned_away(&self) -> bool {
        let dir = direction(self.b.enemy.sub(self.b.at));
        let flat = Vec3::new(dir.x, 0.0, dir.z).normalize_safe();
        let z = clamp(flat.z, -0.9999999, 0.9999999);
        let x = clamp(flat.x, -0.9999999, 0.9999999);
        let yaw = if x >= 0.0 { crt::acosf(z) } else { PI_MUL_2 - crt::acosf(z) };
        difference(self.b.yaw, yaw) > self.k.attack_angle
    }
    /// It stops for that
    fn could_bite_if_turned(&mut self) -> bool {
        if self.is_out_of_reach() || !self.is_turned_away() {
            return false;
        }
        self.o.speed = 0.0;
        true
    }
    fn can_bite(&self) -> bool {
        !self.is_out_of_reach() && !self.is_turned_away()
    }
    fn is_brave(&self) -> bool {
        self.b.morale >= self.k.morale_normal - EPS_L
    }
    fn is_heard_now(&self) -> bool {
        self.o.heard_at >= self.b.thought_at
    }
    fn has_source(&self) -> bool {
        !self.o.source.is_null()
    }
    fn is_frightful(&self) -> bool {
        self.o.heard & BULLET_HIT == BULLET_HIT || self.o.heard & SHOOTING == SHOOTING
    }
    fn is_startled(&self) -> bool {
        self.is_heard_now()
            && (!self.has_source() || self.b.is_source_foreign)
            && !self.has_enemy()
    }
    fn has_calmed_down(&self) -> bool {
        self.b.thought_at > self.o.recoiled.wrapping_add(2000)
    }
    unsafe fn unseen_for(&self) -> u32 {
        self.b.now.wrapping_sub(self.rat.knew_enemy_at())
    }
    unsafe fn has_escaped(&self) -> bool {
        let escaped = !self.has_enemy()
            || !self.b.enemy_lives
            || (self.unseen_for() > self.s.retreat_time
                && (!self.is_heard_now() || !self.has_source() || !self.b.is_source_foreign || !self.is_frightful()));
        if escaped {
            self.rat.forgets_enemy();
        }
        escaped
    }

    // ---- where to ----

    fn wants_new_goal(&mut self, random: &Shared) -> bool {
        // Not the other way round: a time that is no number wants none
        if self.o.goal_time <= 0.0 {
            self.o.goal_time += self.o.goal_delta + self.o.goal_delta * random.rand_f_range(-0.5, 0.5);
            self.o.goal.x = self.o.start.x + self.o.variation.x * random.rand_f_range(-0.5, 0.5);
            self.o.goal.y = self.o.start.y + self.o.variation.y * random.rand_f_range(-0.5, 0.5);
            self.o.goal.z = self.o.start.z + self.o.variation.z * random.rand_f_range(-0.5, 0.5);
            return true;
        }
        false
    }
    fn choose_speed(&mut self, random: &Shared) {
        self.o.speed = if random.rand_i_range(0, 2) == 0 { self.k.fast } else { self.k.slow };
    }
    fn pass_time(&mut self) {
        self.o.goal_time -= if self.b.dt > 0.1 { 0.1 } else { self.b.dt };
    }
    fn go(&mut self, adjusts: bool, is_straight: bool) {
        self.o.adjusts = adjusts;
        self.o.is_straight = is_straight;
    }
    fn go_ahead_from_here(&mut self) {
        let dir = Vec3::from_hp(-self.b.yaw, -self.b.pitch).normalize_safe().mul(self.s.under_fire);
        self.o.start = self.b.at.add(dir);
    }
    fn run_attack(&mut self) {
        self.pass_time();
        self.o.speed = self.k.attack;
        self.go(true, true);
    }
    fn go_to_start(&mut self) {
        if self.is_due() {
            self.o.goal = self.o.start;
        }
    }
    fn go_around_home(&mut self) {
        self.o.start = self.o.home;
        self.o.goal_delta = self.s.goal_delta;
        self.o.variation = self.s.goal_variation;
        self.o.turn_speed = self.s.turn_calm;
    }

    // ---- states ----

    unsafe fn free_active(&mut self, random: &Shared) {
        if self.on_path() {
            return self.push(state::NO_WAY);
        }
        if self.has_enemy() && (!self.is_enemy_too_far() || !self.is_near_home()) {
            return self.push(state::ATTACK_MELEE);
        }
        if !self.is_brave() {
            return self.push(state::UNDER_FIRE);
        }
        if self.is_startled() {
            return self.push(state::FREE_RECOIL);
        }
        self.go_around_home();
        if self.wants_new_goal(random) {
            if self.b.at.distance_to(self.o.start) > self.s.stable || random.rand_f_range(0.0, 1.0) > self.s.restless {
                if self.b.at.distance_to(self.o.home) > self.k.home_radius {
                    self.o.speed = self.k.fast;
                } else {
                    self.choose_speed(random);
                }
            } else if self.rat.has_room(self.rat.object.radius().unwrap_or(crate::math::EPS)) {
                self.leave();
            }
        }
        if is_zero(self.o.speed, EPS_S) && difference(self.b.to_yaw, self.b.yaw) < PI_DIV_6 {
            self.choose_speed(random);
        }
        self.pass_time();
        self.go(false, false);
        self.rat.says_something();
    }

    unsafe fn attack_range(&mut self) {
        if !self.has_enemy() {
            return self.pop();
        }
        if (!self.o.rebuilds && !self.rat.has_room(0.2)) || self.is_out_of_reach() || self.is_turned_away() {
            return self.push(state::NO_WAY);
        }
        if !self.o.rebuilds {
            self.o.rebuilt_at = self.b.now;
            self.o.rebuilds = true;
        }
        if self.b.now.wrapping_sub(self.o.rebuilt_at) > 5000 {
            self.o.rebuilds = false;
        }
        self.o.speed = 0.0;
        self.o.bites = true;
        self.o.attack = Attack::Begins;
        self.go(false, false);
    }

    /// Everybody of the squad goes to another side of the enemy
    unsafe fn surround_enemy(&mut self) {
        if !self.is_due() {
            return;
        }
        let mut enemy = self.b.enemy;
        let squad = squad_of(self.rat.me());
        if let Some((squad, size)) = squad.map(|squad| (squad, squad.count(&WORLD))).filter(|&(_, size)| size != 0) {
            let step = normalize((PI * 2.0) / size as u8 as f32);
            let leader = object(squad.leader()).position();
            let (heading, pitch) = towards(enemy, leader, leader.distance_to(enemy)).hp();
            let heading = normalize(heading + step * f32::from((*self.rat.links().being).squad_index));
            enemy = enemy.add(Vec3::from_hp(heading, pitch).mul(0.5));
        }
        self.o.goal = enemy;
    }

    fn turn_to_enemy(&mut self) {
        let (at, enemy) = (self.b.at, self.b.enemy);
        (self.b.to_yaw, self.b.to_pitch) = towards(at, enemy, at.distance_to(enemy)).hp();
        self.o.goal = enemy;
    }

    unsafe fn attack_melee(&mut self) {
        if self.choice() != state::ATTACK_MELEE {
            // The answer may be another one now
            return self.change_to_choice();
        }
        if !self.has_enemy() {
            return self.pop();
        }
        if self.is_enemy_too_far() {
            return self.change(state::RETURN_HOME);
        }
        if self.can_bite() {
            return self.change(state::ATTACK_RANGE);
        }
        if self.could_bite_if_turned() {
            self.turn_to_enemy();
            return self.run_attack();
        }
        let enemy = self.rat.enemy().map_or(null(), |enemy| enemy.address().cast_const());
        lead(self.rat, &mut self.o.squad_count, enemy);
        self.surround_enemy();
        self.run_attack();
    }

    /// Is the group strong enough to attack, or has it to flee?
    unsafe fn choice(&self) -> u32 {
        self.rat.chooses(self.k.luck, self.s.choice_time)
    }

    unsafe fn change_to_choice(&self) {
        let choice = self.choice();
        self.change(choice);
    }

    fn under_fire(&mut self) {
        if self.has_enemy() {
            return self.change(state::ATTACK_MELEE);
        }
        if self.is_heard_now() {
            if self.has_source() && self.b.is_source_foreign && !self.is_frightful() {
                return self.push(state::ATTACK_MELEE);
            }
            self.o.queried = self.b.now;
        }
        if self.is_brave() {
            return self.pop();
        }
        self.run_attack();
    }

    unsafe fn retreat(&mut self) {
        if self.on_path() {
            return self.push(state::NO_WAY);
        }
        if self.has_escaped() {
            return self.pop();
        }
        if self.choice() != state::RETREAT {
            return self.change_to_choice();
        }
        if self.could_bite_if_turned() {
            return self.run_attack();
        }
        if self.can_bite() {
            return self.change(state::ATTACK_RANGE);
        }
        let away = self.b.at.sub(self.b.enemy).normalize_safe().mul(self.s.retreat);
        self.o.start = self.b.at.add(away);
        self.go_to_start();
        self.run_attack();
    }

    unsafe fn free_recoil(&mut self) {
        if self.on_path() {
            return self.change(state::NO_WAY);
        }
        if self.has_enemy() || self.has_calmed_down() {
            return self.pop();
        }
        self.o.speed = self.k.fast;
        self.go(true, true);
        self.rat.says_something();
    }

    fn return_home(&mut self) {
        if self.on_path() {
            return self.push(state::NO_WAY);
        }
        if self.has_enemy() {
            if !self.is_enemy_too_far() {
                self.o.goal_time = 0.0;
                return self.push(state::ATTACK_MELEE);
            }
            if self.could_bite_if_turned() {
                return;
            }
            if self.can_bite() {
                return self.change(state::ATTACK_RANGE);
            }
        }
        if !self.has_enemy() || self.is_near_home() || !self.b.enemy_lives {
            return self.pop();
        }
        if self.is_due() {
            self.o.goal = self.o.home;
        }
        self.go_around_home();
        self.pass_time();
        self.o.speed = self.k.attack;
        self.go(true, false);
    }

    unsafe fn next_on_path(&mut self) -> Vec3 {
        let Some(path) = self.rat.path.get().as_ref() else {
            self.o.on_path = false;
            self.o.path_at = NONE;
            return self.b.at;
        };
        if self.o.path_at == NONE {
            self.o.on_path = false;
            return self.b.at;
        }
        let points = path.points();
        let place = |i: u32| here::level(|level, _| level.position(points[i as usize].cell)).unwrap_or(self.b.at);
        let to = place(self.o.path_at);
        if self.b.at.distance_to(to) >= 1.5 {
            return to;
        }
        if let Some(squad) = squad_of(self.rat.me()) {
            squad.set_leader(self.rat.me());
        }
        self.o.path_at = self.o.path_at.wrapping_add(1);
        if self.o.path_at as usize == points.len() {
            self.o.path_at = 0;
        }
        place(self.o.path_at)
    }

    unsafe fn no_way(&mut self) {
        if self.on_path() {
            self.o.goal = self.next_on_path();
            self.pass_time();
            self.o.speed = self.k.fast;
            return self.go(false, false);
        }
        if NEXT_ATTACK.wrapping_add(self.o.no_way_at) < self.b.now {
            return self.push(state::ATTACK_MELEE);
        }
        self.go_ahead_from_here();
        self.go_to_start();
        self.run_attack();
    }

    // ---- what is done when a state begins, while it goes on, and when it ends ----

    fn begin(&mut self, state: u32, random: &Shared) {
        match state {
            state::FREE_ACTIVE => {
                if !self.on_path() && self.wants_new_goal(random) {
                    self.choose_speed(random);
                }
            }
            state::UNDER_FIRE => {
                if !self.has_enemy() && self.is_heard_now() {
                    self.go_ahead_from_here();
                }
                self.o.goal = self.o.start;
            }
            state::FREE_RECOIL => {
                if !self.on_path() {
                    self.o.recoiled = self.b.now;
                    self.go_ahead_from_here();
                }
            }
            state::NO_WAY => self.o.no_way_at = self.b.now,
            _ => {}
        }
    }

    unsafe fn go_on(&mut self, state: u32, random: &Shared) {
        if !self.b.is_alive {
            self.o.speed = 0.0;
            return;
        }
        match state {
            state::FREE_ACTIVE => self.free_active(random),
            state::ATTACK_RANGE => self.attack_range(),
            state::ATTACK_MELEE => self.attack_melee(),
            state::UNDER_FIRE => self.under_fire(),
            state::RETREAT => self.retreat(),
            state::FREE_RECOIL => self.free_recoil(),
            state::RETURN_HOME => self.return_home(),
            state::NO_WAY => self.no_way(),
            _ => {}
        }
    }

    fn end(&mut self, state: u32) {
        if state == state::ATTACK_RANGE {
            self.o.bites = false;
            self.o.attack = Attack::Ends;
        }
    }
}

//! Walking characters, ported from `src/xrPhysics/PHSimpleCharacter.cpp`: the player, people and
//! animals, as long as they are alive.
//!
//! [`super::figure`] has the body and carries out what is decided here. In one step of the physics:
//!
//! 1. The colliders find contacts. [`Character::meet`] and [`Character::touch`] take each of them in
//!    and change what ODE does with it. [`damage_by_level`], [`damage_by_body`]: how hard it was.
//! 2. `PhTune`: [`Character::start`], [`Character::decide`] whether the character is in control of
//!    itself, climbs a step or jumps, and [`Character::push`] for what it is pushed with.
//! 3. ODE moves the body.
//! 4. `PhDataUpdate`: [`Character::limit_speed`], and [`Character::settle`] for the next step.
//!
//! Every formula keeps the order of operations of the C++, and every comparison its direction.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::maths::accurate_normalize;
use super::movement::Walk;
use crate::math::scalar::{self, is_zero};
use crate::math::{Vec3, EPS_L, EPS_S, SQRT1_2};

/// `dVector3`: ODE's vectors have a fourth number, which nobody uses.
type Ode3 = [f32; 4];

fn vec(v: &Ode3) -> Vec3 {
    Vec3::new(v[0], v[1], v[2])
}

/// Leaves the fourth number.
fn set(to: &mut Ode3, v: Vec3) {
    to[..3].copy_from_slice(&[v.x, v.y, v.z]);
}

/// `dXZDot`: seen from above
fn flat_dot(a: Vec3, b: Vec3) -> f32 {
    a.x * b.x + a.z * b.z
}

/// `XrRsPhCharacter`: what a character remembers. The names in brackets are those of the C++.
#[repr(C)]
#[derive(Clone, Debug)]
pub struct Character {
    /// `m_control_force`: what its feet push it with
    pub control_force: Ode3,
    /// The contact that is most like a wall in its way, and the one most like ground, with the normals
    /// towards the character
    pub wall_normal: Ode3,
    pub ground_normal: Ode3,
    /// Where it began to climb a step (`m_clamb_depart_position`)
    pub climb_start: Ode3,
    /// Where it lost touch with the ground (`m_depart_position`)
    pub left_ground: Ode3,
    pub wall_at: Ode3,
    pub ground_at: Ode3,
    /// `m_jump_depart_position`
    pub jump_start: Ode3,
    /// Where it got stuck in the level (`m_death_position`)
    pub stuck_at: Ode3,
    /// Where it wants to go (`m_acceleration`)
    pub accel: Vec3,
    /// The speed to jump with
    pub jump: Vec3,
    /// `m_ext_imulse`
    pub outside_push: Vec3,
    pub radius: f32,
    /// `jump_up_velocity`
    pub jump_up: f32,
    pub damage_factor: f32,
    pub max_speed: f32,
    pub air_control: f32,
    pub friction: f32,
    pub contact_count: u32,

    /// `is_contact`, `was_contact`: touches anything, now and in the last step
    pub contact: bool,
    pub had_contact: bool,
    /// `b_depart`, `b_meet`: has just lost touch, or found it
    pub leaves: bool,
    pub lands: bool,
    /// `b_side_contact`: something is in the way that cannot be climbed
    pub side: bool,
    pub had_side: bool,
    pub any_contact: bool,
    /// `b_air_contact_state`
    pub in_air: bool,
    /// Whether there is any `ground_normal` and `wall_normal` in this step
    pub has_ground: bool,
    pub has_wall: bool,
    /// Touches an object that can move
    pub on_object: bool,
    pub was_on_object: bool,
    pub on_ground: bool,
    pub lost_ground: bool,
    /// `b_collision_restrictor_touch`
    pub restricted: bool,
    /// `is_control`: wants to go somewhere
    pub control: bool,
    /// `b_meet_control`: has got control back, until somebody asks
    pub got_control: bool,
    /// `b_lose_control`: flies or falls
    pub lost_control: bool,
    pub had_control: bool,
    /// `b_stop_control`: wants to stop now
    pub stops: bool,
    /// `b_depart_control`: has lost control in this step
    pub loses_control: bool,
    /// `b_jump`: is going to jump
    pub jumps: bool,
    pub jumping: bool,
    /// `b_clamb_jump`: climbs a step
    pub climbs: bool,
    /// `b_external_impulse`
    pub pushed: bool,
    /// `b_death_pos`: is stuck in the level
    pub stuck: bool,
    /// `b_foot_mtl_check`
    pub check_ground: bool,
    pub non_interactive: bool,
}

/// What is around a character now. Each function uses only some of it.
#[derive(Clone, Debug)]
pub struct Moment {
    pub pos: Vec3,
    pub speed: Vec3,
    pub mass: f32,
    /// Seconds
    pub step: f32,
    /// Where a ladder close by wants it to go, for `near_ladder`
    pub to_ladder: Vec3,
    /// Along the ladder it is on, if `ladder_leads`
    pub along_ladder: Vec3,
    /// What is in front of it
    pub ahead: Walk,
    pub on_ladder: bool,
    /// Has something to do with a ladder (`Active`), and is at one of its ends
    pub has_ladder: bool,
    pub near_ladder: bool,
    pub below_ladder: bool,
    pub ladder_leads: bool,
    /// The middle of its foot is in or behind the level
    pub in_level: bool,
    pub is_player: bool,
    /// `fun_allowed`
    pub fun: bool,
    /// Stands on ground that cannot be climbed (only the player)
    pub slides: bool,
}

/// What [`Character::decide`] asks for
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decision {
    /// Stand still at once
    pub stand: bool,
    /// Fly with `jump`
    pub jump: bool,
}

/// Forces to give to ODE, in this order
#[derive(Clone, Copy, Debug)]
pub struct Forces {
    pub count: usize,
    pub list: [Vec3; 4],
}

impl Forces {
    fn add(&mut self, x: f32, y: f32, z: f32) {
        self.list[self.count] = Vec3::new(x, y, z);
        self.count += 1;
    }
}

/// How to change a speed that is too high.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpeedLimit {
    Fine,
    Stop,
    /// To `speed`
    Set,
    /// `CutVelocity` with `limit`
    Cut,
}

#[derive(Clone, Copy, Debug)]
pub struct Limited {
    pub what: SpeedLimit,
    pub speed: Vec3,
    pub limit: f32,
    /// Take the step again, from the last place with the new speed
    pub again: bool,
    /// `m_mean_y`
    pub mean_y: f32,
}

/// What [`Character::limit_speed`] needs to know.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub speed: Vec3,
    pub mean_y: f32,
    /// `phTimefactor`
    pub time_factor: f32,
    /// `default_l_limit`: for any body
    pub most: f32,
    pub step: f32,
}

/// What a character is touched with
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Other,
    /// `m_wheel`: the sphere it stands on
    Foot,
    /// `m_shell_transform`
    Body,
}

/// The numbers of a contact of ODE that a character looks at or changes
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    /// From the second shape to the first
    pub normal: Vec3,
    pub pos: Vec3,
    pub depth: f32,
    /// Friction
    pub mu: f32,
    pub cfm: f32,
    pub erp: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Meeting {
    /// Softness of the world
    pub cfm: f32,
    pub erp: f32,
    /// Height of the character's body
    pub height: f32,
    pub part: Part,
    /// The character is the first shape.
    pub first: bool,
    pub collides: bool,
    pub passable: bool,
    /// Between two bodies that can move
    pub object: bool,
    pub on_ladder: bool,
    /// Its head is touched (`m_hat_transform`).
    pub head: bool,
}

/// What to do with a contact.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Met {
    /// Something to walk through
    Passes,
    /// Nothing
    Ignored,
    Collides,
}

/// `LOSE_CONTROL_DISTANCE`: flying this far, a character loses control. `CLAMB_DISTANCE`: getting this
/// far up or down, it has climbed the step.
const FLIES: f32 = 0.5;
const CLIMBED: f32 = 0.5;
/// What pulls a character of one kilogram along (`pull_force`).
const PULL: f32 = 25.0;
/// `def_spring_rate`, `def_dumping_rate`
const SPRING: f32 = 0.5;
const DAMPING: f32 = 20.1;

/// `MulSprDmp`: other spring and damping
fn soften(c: &mut Contact, spring: f32, damping: f32) {
    let factor = 1.0 / (spring * c.erp + damping * (1.0 - c.erp));
    c.cfm *= factor;
    c.erp *= factor * spring;
}

impl Character {
    // ---- contacts ------------------------------------------------------------------------

    /// The start of `InitContact`
    pub fn meet(&mut self, c: &mut Contact, m: &Meeting) -> Met {
        if self.control && m.on_ladder {
            c.mu = 0.0;
            c.cfm = m.cfm * 2.0;
            c.erp = m.erp;
            self.any_contact = true;
            self.contact = true;
        }
        if m.passable && !m.collides {
            return Met::Passes;
        }
        if m.collides {
            self.any_contact = true;
            self.contact = true;
        }
        self.on_object |= m.object;
        if !(self.keeps(c, m) && m.collides) {
            return Met::Ignored;
        }
        if m.head {
            self.side = true;
            soften(c, SPRING, DAMPING);
            c.mu = 0.0;
        }
        Met::Collides
    }

    /// `FootProcess`: whether its foot takes the contact. Turns one with a step that it climbs into
    /// ground.
    fn keeps(&self, c: &mut Contact, m: &Meeting) -> bool {
        let sign = if m.first { 1.0 } else { -1.0 };
        if m.on_ladder || !self.control || !self.climbs || self.had_side || self.side || self.jumping || self.jumps {
            return !(m.part == Part::Foot && sign * c.normal.y < 0.0);
        }
        if flat_dot(self.accel, c.normal) * sign > 0.0 {
            return true;
        }
        let up = c.pos.y - m.height;
        let below = match m.part {
            Part::Foot => sign * c.normal.y <= 0.0,
            Part::Body => up < 0.0,
            Part::Other => false,
        };
        if below {
            c.normal = Vec3::new(0.0, sign, 0.0);
            c.depth = up + self.radius;
        }
        true
    }

    /// The end of `InitContact`, for contacts that collide
    pub fn touch(&mut self, c: &mut Contact, m: &Meeting) {
        let spring = if m.object { SPRING * 10.0 } else { SPRING };
        let friction = if !m.object && !self.side { c.mu } else { 1.0 };
        if self.friction < friction {
            self.friction = friction;
        }
        self.contact_count = self.contact_count.wrapping_add(1);

        // The normal points to the first shape. The C++ turns the older normals around instead of the
        // new one.
        let old_ground = self.ground_normal[1];
        let old_wall = flat_dot(vec(&self.wall_normal), self.accel);
        let along = flat_dot(c.normal, self.accel);
        let (normal, more_ground, more_wall) = if m.first {
            (c.normal, c.normal.y > old_ground, along < old_wall)
        } else {
            (c.normal.neg(), c.normal.y < -old_ground, along > -old_wall)
        };
        if more_ground || !self.has_ground {
            set(&mut self.ground_normal, normal);
            set(&mut self.ground_at, c.pos);
            self.has_ground = true;
        }
        if more_wall || !self.has_wall {
            set(&mut self.wall_normal, normal);
            set(&mut self.wall_at, c.pos);
            self.has_wall = true;
        }

        soften(c, spring, DAMPING + c.normal.y * (1.0 - DAMPING));
        if self.control {
            c.mu = 0.0;
        } else {
            c.mu *= (1.0 + if self.climbs { 3.0 } else { 0.0 }) * self.friction;
        }
    }

    // ---- PhTune --------------------------------------------------------------------------

    /// The start of `PhTune`: where it was before it got stuck in the level
    pub fn start(&mut self, m: &Moment) {
        self.in_air = !self.contact;
        if m.in_level && !self.stuck {
            self.stuck = true;
            set(&mut self.stuck_at, m.pos.sub(m.speed.mul(m.step)));
        }
        self.stuck &= m.in_level;
    }

    /// Stands on ground that is not too steep.
    fn good_ground(&self) -> bool {
        self.has_ground && self.ground_normal[1] > SQRT1_2
    }

    /// `PhTune` up to the jump
    pub fn decide(&mut self, m: &Moment) -> Decision {
        let mut answer = Decision::default();
        self.control = self.accel.magnitude() > 0.1;
        self.leaves = self.had_contact && !self.contact;
        self.stops = self.had_control && !self.control;
        self.lands = !self.had_contact && self.contact;
        if self.lost_control && (self.contact || m.on_ladder) {
            self.got_control = true;
        }
        self.on_ground = self.has_ground || self.lands;

        if m.on_ladder {
            self.side = false;
            self.friction = 1.0;
            if self.stops {
                answer.stand = true;
            }
        }
        if self.leaves {
            set(&mut self.left_ground, m.pos);
        }
        if self.lost_control
            && (self.on_ground && self.ground_normal[1] > SQRT1_2 / 2.0
                || is_zero(m.speed.square_magnitude(), EPS_S)
                || m.on_ladder)
        {
            self.lost_control = false;
        }
        if self.jumping && self.good_ground() || m.on_ladder && self.has_wall {
            self.jumping = false;
        }
        if !self.on_ground && !m.on_ladder {
            let way = m.pos.sub(vec(&self.left_ground));
            // The C++ compares with a double here.
            if way.square_magnitude() > FLIES * FLIES && f64::from(way.y.abs()) > 0.1 {
                self.lost_control = true;
                self.loses_control = true;
            }
        }

        self.look_ahead(m);

        if self.jumps {
            self.lost_control = true;
            self.loses_control = true;
            set(&mut self.jump_start, m.pos);
            self.jumps = false;
            self.jumping = true;
            answer.jump = true;
        }
        answer
    }

    /// `ValidateWalkOn`: whether to climb a step
    fn look_ahead(&mut self, m: &Moment) {
        if m.slides {
            self.climbs = false;
            return;
        }
        self.side |= m.ahead == Walk::Side;
        self.climbs = m.ahead == Walk::Yes;
        if self.on_object || self.was_on_object {
            self.climb_object(m);
        } else {
            self.climbs &= !m.below_ladder;
        }
    }

    /// `ValidateWalkOnObject`: from the contacts, because the level does not know about objects.
    fn climb_object(&mut self, m: &Moment) {
        if self.climbs && (m.pos.y - self.climb_start[1]).abs() > CLIMBED {
            self.climbs = false;
        }
        // From the ground to the wall
        let step = vec(&self.wall_at).sub(vec(&self.ground_at));
        let both = self.has_wall && self.contact_count > 1;
        if !m.has_ladder
            && both
            && self.wall_normal[1] < SQRT1_2
            && !self.side
            && flat_dot(step, vec(&self.control_force)) > 0.05
            && step.y > 0.01
        {
            self.climbs = true;
        }
        if both && self.climbs && (step.x + step.z).abs() > 0.05 && step.y > 0.01 {
            set(&mut self.climb_start, m.pos);
        }
    }

    /// `ApplyAcceleration`
    fn walk(&self, m: &Moment) -> Vec3 {
        if self.lost_control {
            return self.accel.mul(m.mass * self.air_control);
        }
        if m.has_ladder && m.on_ladder && m.ladder_leads {
            return m.along_ladder.mul(self.friction * m.mass * PULL * 2.0);
        }
        let to = if m.has_ladder && m.near_ladder { m.to_ladder } else { Vec3::new(self.accel.x, 0.0, self.accel.z) };
        self.feet(to, m.mass, m.on_ladder)
    }

    /// `WalkingForceCpp`, the end of `ApplyAcceleration`: along the wall, the ground or straight on
    fn feet(&self, to: Vec3, mass: f32, on_ladder: bool) -> Vec3 {
        let side = Vec3::new(0.0, 1.0, 0.0).cross(to);
        let (dir, pull) = if self.climbs && self.has_wall {
            (side.cross(vec(&self.wall_normal)), mass * PULL)
        } else if self.good_ground() {
            (side.cross(vec(&self.ground_normal)), mass * PULL)
        } else {
            (to, mass * PULL * 1.5)
        };
        // The C++ adds it to nothing, which makes 0 of -0.
        let mut force = Vec3::ZERO.mad(accurate_normalize(dir), pull);
        if !on_ladder && self.climbs {
            force = force.mul(4.0);
            // Up, and never away from where it wants to go
            force.y = force.y.abs();
            if !(force.x * to.x >= 0.0) {
                force.x = -force.x;
            }
            if !(force.z * to.z >= 0.0) {
                force.z = -force.z;
            }
        }
        force.mul(self.friction)
    }

    /// `PhTune` from the jump on
    pub fn push(&mut self, m: &Moment) -> Forces {
        let mut forces = Forces { count: 0, list: [Vec3::ZERO; 4] };
        self.lost_ground = !(self.good_ground() || m.on_ladder) || self.lost_control;
        let force = self.walk(m);
        set(&mut self.control_force, force);

        if self.control {
            forces.add(force.x, force.y, force.z);
            if !self.lost_control || self.climbs {
                // Against sliding to the side, and down if it hangs in the air
                let side = accurate_normalize(force.cross(Vec3::new(0.0, 1.0, 0.0)));
                let slide = side.dot(m.speed);
                let hold = 500.0 + 200.0 * if self.climbs { 1.0 } else { 0.0 };
                let hangs = !self.lost_control && !(self.contact || self.any_contact);
                forces.add(
                    -side.x * slide * hold * self.friction,
                    -m.mass * 50.0 * if hangs { 1.0 } else { 0.0 },
                    -side.z * slide * hold * self.friction,
                );
            }
        }
        if self.jumping {
            self.steer(m, &mut forces);
        }
        forces
    }

    /// Steering in the air: some speed at the start of the jump, and braking.
    fn steer(&self, m: &Moment, forces: &mut Forces) {
        let factor = if self.lost_control && m.is_player { 10.0 * self.air_control } else { 1.0 };
        let to = self.accel;
        let forward = flat_dot(to, m.speed);
        let way = m.pos.sub(vec(&self.jump_start));
        let size = flat_dot(to, to).sqrt();
        if !(size > 0.0) {
            return;
        }
        if way.x * to.x / size + way.z * to.z / size < 0.3 {
            let force = to.mul(1000.0 / size * factor);
            forces.add(force.x, 0.0, force.z);
        }
        if forward < 0.0 {
            let speed = flat_dot(m.speed, m.speed);
            if m.fun || speed > 0.0 {
                let force = m.speed.mul(3000.0 * factor / speed / size * forward);
                forces.add(force.x, 0.0, force.z);
            }
        }
    }

    // ---- PhDataUpdate --------------------------------------------------------------------

    /// `SafeAndLimitVelocity`, for a speed that is a number
    pub fn limit_speed(&self, l: &Limits) -> Limited {
        let speed = l.speed;
        let size = speed.magnitude();
        let walks = self.control && !self.lost_control;
        let mut limit = if walks { self.max_speed / l.time_factor } else { l.most };
        if self.pushed {
            let sqr = self.accel.square_magnitude();
            let mut more = self.outside_push.dot(speed) * 10.0 / l.step;
            if sqr > EPS_L {
                let to = self.accel.mul(1.0 / sqr.sqrt());
                let part = speed.mul(1.0 / size).dot(to);
                if part * more > limit && !is_zero(part, EPS_S) {
                    more = limit / part;
                }
            }
            if more > limit {
                limit = more;
            }
        }
        let (what, new) = if !(size > limit) {
            (SpeedLimit::Fine, speed)
        } else if is_zero(limit, EPS_S) {
            (SpeedLimit::Stop, Vec3::ZERO)
        } else if self.lost_ground && speed.y < 0.0 && speed.y > -l.most {
            // Falls as fast as before
            let f = size / limit;
            (SpeedLimit::Set, Vec3::new(speed.x / f, speed.y, speed.z / f))
        } else {
            (SpeedLimit::Cut, speed)
        };
        Limited {
            what,
            speed: new,
            limit,
            again: walks && matches!(what, SpeedLimit::Set | SpeedLimit::Cut),
            mean_y: l.mean_y * 0.9999 + speed.y * 0.0001,
        }
    }

    /// The end of `PhDataUpdate`: forgets the contacts. Returns the resistance of the air for the next
    /// step if there is any. `resistance` is force for speed.
    pub fn settle(&mut self, speed: Vec3, mass: f32, step: f32, resistance: f32) -> Option<Vec3> {
        self.had_contact = self.contact;
        self.had_control = self.control;
        self.had_side = self.side;
        self.was_on_object = self.on_object;
        for flag in [
            &mut self.contact,
            &mut self.side,
            &mut self.any_contact,
            &mut self.has_ground,
            &mut self.has_wall,
            &mut self.on_object,
            &mut self.stuck,
            &mut self.restricted,
            &mut self.loses_control,
        ] {
            *flag = false;
        }
        self.check_ground = true;
        self.contact_count = 0;
        self.friction = 0.0;

        let mut air = speed.magnitude() * resistance;
        if air > mass / step {
            air = mass / step; // no more than stops it
        }
        (!is_zero(air, EPS_S)).then(|| speed.neg().mul(air))
    }
}

/// The numbers of a material that matter for damage
#[derive(Clone, Copy, Debug)]
pub struct Material {
    pub friction: f32,
    /// `fBounceDamageFactor`
    pub damage: f32,
    pub passable: bool,
}

/// `UpdateStaticDamage`: how hard a character hits the level
pub fn damage_by_level(speed: Vec3, normal: Vec3, material: &Material) -> f32 {
    let into = speed.dot(normal).abs();
    let sqr = speed.square_magnitude();
    let along = (sqr - into * into).sqrt();
    if material.passable {
        sqr.sqrt() * material.damage
    } else {
        scalar::max(along * material.friction, into) * material.damage
    }
}

/// A character and another body that touch
#[derive(Clone, Copy, Debug)]
pub struct Crash {
    pub speed: Vec3,
    pub mass: f32,
    pub other_speed: Vec3,
    pub other_mass: f32,
    pub normal: Vec3,
    /// How much the energy of the character and of the other body count
    pub factor: f32,
    pub other_factor: f32,
    /// `fBounceDamageFactor` of the other body
    pub damage: f32,
    /// The character is the first shape.
    pub first: bool,
}

/// `UpdateDynamicDamage`: how hard. None if they move apart.
pub fn damage_by_body(c: &Crash) -> Option<f32> {
    let (into, other_into) = (c.speed.dot(c.normal), c.other_speed.dot(c.normal));
    if if c.first { into > other_into } else { other_into > into } {
        return None;
    }
    let both = c.speed.mul(c.mass).add(c.other_speed.mul(c.other_mass)).dot(c.normal);
    let own = into * into * c.mass / 2.0;
    let other = other_into * other_into * c.other_mass / 2.0;
    let left = both * both / (c.mass + c.other_mass) / 2.0;
    let energy = own * c.factor + other * c.other_factor - left;
    Some(if energy > 0.0 { (energy / c.mass * 2.0).sqrt() * c.damage } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(size_of::<Character>(), 236);
    }

    #[test]
    fn hitting_the_ground_hurts_with_the_speed_into_it() {
        let ground = Material { friction: 0.5, damage: 2.0, passable: false };
        let up = Vec3::new(0.0, 1.0, 0.0);
        assert_eq!(damage_by_level(Vec3::new(0.0, -3.0, 0.0), up, &ground), 6.0);
        assert_eq!(damage_by_level(Vec3::new(3.0, 0.0, 0.0), up, &ground), 3.0);
        let water = Material { passable: true, ..ground };
        assert_eq!(damage_by_level(Vec3::new(3.0, 0.0, 0.0), up, &water), 6.0);
    }

    #[test]
    fn walking_on_level_ground() {
        let mut c: Character = unsafe { core::mem::zeroed() };
        c.ground_normal = [0.0, 1.0, 0.0, 0.0];
        c.friction = 0.5;
        c.has_ground = true;
        assert_eq!(c.feet(Vec3::new(2.0, 0.0, 0.0), 80.0, false), Vec3::new(1000.0, 0.0, 0.0));
    }
}

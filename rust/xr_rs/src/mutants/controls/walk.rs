//! How a mutant turns and walks: `CControlDirection` and `CControlMovement` move the body, `CControlDirectionBase` and
//! `CControlMovementBase` say how when nobody else wants to.

use super::host::Ask;
use super::path::Way;
use super::{part, Controls, Game, AT_ONCE};
use crate::math::scalar::is_zero;
use crate::math::{angle, Matrix, Vec3, EPS_L, EPS_S, PI};
use crate::mutants::control::VelocityParam;
use crate::mutants::settings::read_velocity;
use crate::navigation::steering::{self, Axis};
use crate::weather_config::Section;
use core::cell::{Cell, RefCell};
use core::ffi::CStr;

/// `SControlDirectionData`: the orders
#[repr(C)]
pub(in crate::mutants) struct Direction {
    pub heading: Cell<f32>,
    pub speed: Cell<f32>,
    pitch: Cell<f32>,
    pitch_speed: Cell<f32>,
    /// Does it turn slower when it runs slower?
    pub goes_with_speed: Cell<bool>,
}

/// `SControlMovementData`
#[repr(C)]
pub(super) struct Movement {
    pub velocity: Cell<f32>,
    pub acceleration: Cell<f32>,
}

/// `SControlWalk`
#[repr(C)]
pub(super) struct Walk {
    /// Where it looks now, and how fast it turns
    pub heading: Cell<f32>,
    speed: Cell<f32>,
    pitch: Cell<f32>,
    pitch_speed: Cell<f32>,
    /// How fast it goes now
    pub velocity: Cell<f32>,

    /// What it wants when nobody else wants something
    own_heading: Cell<f32>,
    own_speed: Cell<f32>,
    own: Movement,
    /// How much faster than usual it turns then: for scripts
    pub(super) turn_factor: Cell<f32>,
    /// When it turned to somebody last
    faced: Cell<u32>,
}

impl Walk {
    pub fn stop(&self) {
        self.own.velocity.set(0.0);
        self.own.acceleration.set(AT_ONCE);
    }
}

impl Direction {
    pub fn new() -> Self {
        let no = || Cell::new(0.0);
        Direction { heading: no(), speed: no(), pitch: no(), pitch_speed: no(), goes_with_speed: Cell::new(false) }
    }
}

impl Movement {
    pub fn new() -> Self {
        Movement { velocity: Cell::new(0.0), acceleration: Cell::new(0.0) }
    }

    pub fn set(&self, velocity: f32, acceleration: f32) {
        self.velocity.set(velocity);
        self.acceleration.set(acceleration);
    }
}

impl Walk {
    pub fn new() -> Self {
        let no = || Cell::new(0.0);
        Walk {
            heading: no(),
            speed: no(),
            pitch: no(),
            pitch_speed: no(),
            velocity: no(),
            own_heading: no(),
            own_speed: no(),
            own: Movement::new(),
            turn_factor: Cell::new(1.0),
            faced: Cell::new(0),
        }
    }
}

/// `MonsterSpace::SBoneRotation` of `CMovementManager`: how the body is turned, for the rest of the engine
#[repr(C)]
pub(in crate::mutants) struct Turned {
    /// Yaw, pitch, roll
    pub now: [Cell<f32>; 3],
    pub wanted: [Cell<f32>; 3],
    pub speed: Cell<f32>,
}

impl Turned {
    pub fn new() -> Self {
        Turned { now: Default::default(), wanted: Default::default(), speed: Cell::new(0.0) }
    }

    pub fn turn_as(&self, other: &Turned) {
        self.now.iter().zip(&other.now).chain(self.wanted.iter().zip(&other.wanted)).for_each(|(to, from)| to.set(from.get()));
        self.speed.set(other.speed.get());
    }

    pub fn yaw(&self) -> f32 {
        self.now[0].get()
    }

    /// Straight ahead otherwise
    pub fn look(&self, yaw: f32) {
        self.now[0].set(yaw);
        self.now[1].set(0.0);
        self.now[2].set(0.0);
    }
}

/// `CControlMovementBase::m_velocities`: how fast a mutant goes with each of `EMovementParameters`
#[derive(Default)]
pub(super) struct Velocities(RefCell<Vec<(u32, VelocityParam)>>);

/// `MonsterMovement::EMovementParameters`: the ones that all kinds have, with their names in the config
const USUAL: [(&CStr, u32); 10] = [
    (c"Velocity_Stand", 1 << 4),
    (c"Velocity_WalkFwdNormal", 1 << 3),
    (c"Velocity_WalkSmelling", 1 << 11),
    (c"Velocity_WalkGrowl", 1 << 12),
    (c"Velocity_RunFwdNormal", 1 << 2),
    (c"Velocity_WalkFwdDamaged", 1 << 5),
    (c"Velocity_RunFwdDamaged", 1 << 6),
    (c"Velocity_Steal", 1 << 7),
    (c"Velocity_Drag", 1 << 8),
    (c"Velocity_RunAttack", 1 << 10),
];
/// `eVelocityParameterIdle`
const IDLE: u32 = 1 << 1;

impl Velocities {
    /// The first one with an id stays.
    pub fn add(&self, id: u32, velocity: VelocityParam) {
        let mut all = self.0.borrow_mut();
        if !all.iter().any(|known| known.0 == id) {
            all.push((id, velocity));
        }
    }

    /// A line that is not there means that it stands.
    pub fn read(&self, from: &Section, line: &CStr, id: u32) {
        self.add(id, read_velocity(from, line, false).unwrap_or(VelocityParam::NONE));
    }

    pub fn read_usual(&self, from: &Section) {
        USUAL.iter().for_each(|&(line, id)| self.read(from, line, id));
        self.add(IDLE, VelocityParam::NONE);
    }

    pub fn get(&self, id: u32) -> VelocityParam {
        self.0.borrow().iter().find(|known| known.0 == id).map_or(VelocityParam::NONE, |known| known.1)
    }

    pub fn at(&self, place: usize) -> Option<(u32, VelocityParam)> {
        self.0.borrow().get(place).copied()
    }
}

impl Controls {
    /// How fast it goes when it runs
    pub(in crate::mutants) fn run_speed(&self) -> f32 {
        self.velocities.get(super::velocity::RUN).linear
    }

    /// `set_heading`
    pub fn turn_to(&self, heading: f32) {
        self.walk.own_heading.set(heading);
    }

    /// `face_target`: a little further to the side that it comes from (`aside`), but not again before `delay` is over
    pub fn face(&self, from: Vec3, place: Vec3, now: u32, delay: u32, aside: f32) {
        let walk = &self.walk;
        if walk.faced.get().wrapping_add(delay) > now {
            return;
        }
        walk.own_heading.set(steering::heading_to(from, place, walk.heading.get(), aside));
        walk.faced.set(now);
    }
}

impl Game<'_> {
    // ---- what moves the body

    /// `CControlMovement::reinit`
    pub(super) fn begin_movement(self) {
        self.own.walk.velocity.set(0.0);
        self.own.movement.set(0.0, AT_ONCE);
    }

    /// `CControlDirection::reinit`
    pub(super) fn begin_direction(self) {
        let Controls { walk, direction, .. } = self.own;
        walk.speed.set(0.0);
        walk.pitch_speed.set(0.0);
        if let Some(turned) = self.turned() {
            walk.heading.set(turned.now[0].get());
            walk.pitch.set(turned.now[1].get());
            direction.heading.set(turned.wanted[0].get());
            direction.pitch.set(turned.wanted[1].get());
        }
        direction.goes_with_speed.set(true);
    }

    /// `CControlMovement::update_frame`
    pub(super) fn move_body(self) {
        let Controls { walk, movement, .. } = self.own;
        let velocity = steering::approach(walk.velocity.get(), movement.velocity.get(), movement.acceleration.get(), self.host.passed);
        walk.velocity.set(velocity);
        self.host.act(Ask::GoWithSpeed, velocity.to_bits());
        self.own.journey().want_speed(velocity);
    }

    /// `CControlDirection::update_frame`
    pub(super) fn turn_body(self) {
        let Controls { walk, direction, movement, .. } = self.own;
        if let Some(pitch) = self.pitch_of_way() {
            direction.pitch.set(pitch);
        }
        let axis = |angle: &Cell<f32>, speed: &Cell<f32>, target: &Cell<f32>, target_speed: &Cell<f32>| Axis {
            angle: angle.get(),
            speed: speed.get(),
            acceleration: AT_ONCE,
            target_angle: target.get(),
            target_speed: target_speed.get(),
        };
        let mut body = steering::Body {
            heading: axis(&walk.heading, &walk.speed, &direction.heading, &direction.speed),
            pitch: axis(&walk.pitch, &walk.pitch_speed, &direction.pitch, &direction.pitch_speed),
        };
        let velocities = direction.goes_with_speed.get().then(|| (walk.velocity.get(), movement.velocity.get()));
        steering::turn(&mut body, velocities, self.host.passed);
        let steering::Body { heading, pitch } = body;
        walk.heading.set(heading.angle);
        walk.speed.set(heading.speed);
        direction.heading.set(heading.target_angle);
        walk.pitch.set(pitch.angle);
        walk.pitch_speed.set(pitch.speed);
        direction.pitch.set(pitch.target_angle);
        direction.pitch_speed.set(pitch.target_speed);

        if let Some(turned) = self.turned() {
            turned.speed.set(heading.speed);
            for angles in [&turned.now, &turned.wanted] {
                angles[0].set(heading.angle);
                angles[1].set(pitch.angle);
            }
        }
        if !self.host.is(Ask::IsMovedByMotion, 0) {
            self.host.turn(&Matrix::from_hpb(-heading.angle, -pitch.angle, 0.0));
        }
    }

    /// `pitch_correction`: most kinds lean along their way, or along the ground.
    fn pitch_of_way(self) -> Option<f32> {
        if !self.host.mutant().leans() {
            return None;
        }
        let way = self.way();
        let along = if way.is_on_path { steering::pitch_of_path(way.points, way.at) } else { None };
        Some(along.unwrap_or_else(|| self.host.float(Ask::PitchOfGround, 0)))
    }

    pub(in crate::mutants) fn turned(&self) -> Option<&Turned> {
        // SAFETY: C++ has set it, and it lives as long as the mutant (`install_path_manager`).
        unsafe { self.own.turned.get().as_ref() }
    }

    // ---- what it does when nobody else wants to

    /// `CControlMovementBase::reinit`
    pub(super) fn begin_walk(self) {
        self.stop();
        self.capture(part::MOVEMENT_BASE, part::MOVEMENT);
    }

    /// `CControlDirectionBase::reinit`
    pub(super) fn begin_facing(self) {
        let walk = &self.own.walk;
        walk.faced.set(0);
        walk.own_speed.set(0.0);
        if let Some(turned) = self.turned() {
            walk.own_heading.set(turned.wanted[0].get());
        }
        self.capture(part::DIRECTION_BASE, part::DIRECTION);
    }

    /// `CControlMovementBase::update_frame`
    pub(super) fn walk(self) {
        let own = &self.own.walk.own;
        self.run(part::MOVEMENT_BASE, own.velocity.get(), own.acceleration.get());
    }

    /// `CControlDirectionBase::update_frame`
    pub(super) fn look_ahead(self) {
        let walk = &self.own.walk;
        if let Some(direction) = self.direction(part::DIRECTION_BASE) {
            direction.heading.set(walk.own_heading.get());
            direction.speed.set(walk.own_speed.get() * walk.turn_factor.get());
        }
    }

    /// `set_velocity`
    pub(super) fn want_velocity(self, velocity: f32) {
        self.own.walk.own.set(velocity, self.own.motion.acceleration(self.velocity() > velocity));
    }

    /// `stop`
    pub(super) fn stop(self) {
        self.own.walk.own.set(0.0, AT_ONCE);
    }

    /// `stop_accel`
    pub(super) fn slow_down(self) {
        let slowly = self.velocity() > 0.0;
        self.own.walk.own.set(0.0, if slowly { self.own.motion.acceleration(true) } else { AT_ONCE });
    }

    /// `set_heading_speed`
    pub(super) fn want_turn_speed(self, speed: f32) {
        self.own.walk.own_speed.set(speed);
    }

    /// `use_path_direction`
    pub(super) fn face_way(self, way: &Way, is_backwards: bool) {
        let yaw = way.direction().h();
        if !is_zero(yaw, EPS_S) {
            self.own.walk.own_heading.set(angle::normalize(if is_backwards { -yaw + PI } else { -yaw }));
        }
    }

    /// `get_velocity_from_path`, for one on its way. It turns as fast as that wants, too.
    pub(super) fn velocity_of_way(self) -> f32 {
        let way = self.way();
        let (velocity, turning) = steering::path_velocity(way.points, way.at, way.velocities);
        self.want_turn_speed(turning);
        velocity
    }

    /// Where its way leads, if it is on one
    pub(in crate::mutants) fn direction_of_way(self) -> Option<Vec3> {
        let way = self.way();
        way.is_on_path.then(|| way.direction())
    }

    /// How fast it goes with one of `EMovementParameters`
    pub(super) fn velocity_with(self, id: u32) -> f32 {
        self.own.velocities.get(id).linear
    }
}

impl Way<'_> {
    /// `CDetailPathManager::direction`
    fn direction(&self) -> Vec3 {
        let ahead = self.points.get(self.at as usize..).unwrap_or_default();
        let direction = if let [from, to, ..] = ahead { to.position.sub(from.position) } else { Vec3::ZERO };
        if direction.square_magnitude() < EPS_L { Vec3::new(0.0, 0.0, 1.0) } else { direction.normalize() }
    }
}

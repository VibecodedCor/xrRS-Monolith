//! Grenades and bolts: keys, animations, the force, the flight, the timers, and how NPCs aim.
//! `CMissile`, `CGrenade` and `CBolt`, the throws of `CAI_Stalker`, and `trajectories.cpp`.

use crate::area::{self, target, RayDefs};
use crate::cdb::OPT_CULL;
use crate::object::Object;
use crate::math::{crt, scalar, Matrix, Random, Vec3, EPS, PI, PI_MUL_2};
use crate::physics::{throw_min_vel_time, transference_to_throw_vel};

/// `CHUDState::EHudStates` and `CMissile::EMissileStates`
pub mod state {
    pub const IDLE: u32 = 0;
    pub const SHOWING: u32 = 1;
    pub const HIDING: u32 = 2;
    pub const HIDDEN: u32 = 3;
    pub const THROW_START: u32 = 5;
    pub const READY: u32 = 6;
    pub const THROW: u32 = 7;
    pub const THROW_END: u32 = 8;
}
use state::*;

/// Stays in the state it is in, or it is not for a missile to say.
pub const NONE: u32 = u32::MAX;

// ---- keys and animations -------------------------------------------------------------------

/// `CMissile::Action`: the key for a throw with the usual force, or the one that is held down for a
/// harder throw.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Key {
    pub state: u32,
    /// The one to hold down.
    pub holds: u32,
    /// Pressed, not let go.
    pub down: u32,
    /// `m_throw`: does not wait any more. Also an answer.
    pub throws: u32,
    /// Answer: `m_constpower`
    pub usual_force: u32,
    /// Answer: the next state, or [`NONE`].
    pub next: u32,
}

impl Key {
    pub fn decide(&mut self) {
        self.usual_force = (self.holds == 0) as u32;
        self.next = NONE;
        if self.holds == 0 {
            if self.down != 0 && self.state == IDLE {
                self.throws = 1;
                self.next = THROW_START;
            }
        } else if self.down != 0 {
            self.throws = (self.state == READY) as u32;
            if self.state == IDLE {
                self.next = THROW_START;
            }
        } else if matches!(self.state, READY | THROW_START | IDLE) {
            self.throws = 1;
            if self.state == READY {
                self.next = THROW;
            }
        }
    }
}

/// `OnAnimationEnd`: the state that comes next.
pub fn after_animation(state: u32, throws: bool, grenade: bool) -> u32 {
    match state {
        HIDING => HIDDEN,
        SHOWING => IDLE,
        THROW_START if throws => THROW,
        THROW_START => READY,
        THROW => THROW_END,
        THROW_END if grenade => HIDDEN,
        THROW_END => SHOWING,
        _ => NONE,
    }
}

/// The pin is out: a grenade that is put away or dropped now flies all the same.
pub fn is_primed(state: u32) -> bool {
    matches!(state, THROW_START | READY | THROW)
}

/// `CMissile::UpdateCL`: held for so long that the hands start to play with it.
pub fn is_bored(state: u32, now: u32, since: u32) -> bool {
    state == IDLE && now.wrapping_sub(since) > 20000
}

// ---- the force -----------------------------------------------------------------------------

/// The longer the key is held, the harder the throw.
pub fn grow(force: f32, speed: f32, milliseconds: u32, min: f32, max: f32) -> f32 {
    scalar::clamp(force + (speed * milliseconds as f32) * 0.001, min, max)
}

/// `render_item_ui`: how much of the bar is full.
pub fn bar(force: f32, min: f32, max: f32) -> f32 {
    (force - min) / (max - min)
}

// ---- the flight ----------------------------------------------------------------------------

/// `CMissile::activate_physic_shell`: the speeds at the start.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Launch {
    pub direction: Vec3,
    pub force: f32,
    /// How fast the one who throws moves, or 0.
    pub carried: Vec3,
    pub spins: u32,
    /// Answer
    pub velocity: Vec3,
    /// Answer
    pub spin: Vec3,
}

impl Launch {
    pub fn decide(&mut self, random: &mut Random) {
        self.velocity = self.direction.normalize_safe().mul(self.force).add(self.carried);
        self.spin = Vec3::ZERO;
        if self.spins != 0 {
            let fi = random.rand_f_range(0.0, PI_MUL_2);
            let teta = random.rand_f_range(0.0, PI);
            let r = random.rand_f_range(PI_MUL_2, 3.0 * PI);
            let rxy = r * crt::sinf(teta);
            self.spin = Vec3::new(rxy * crt::cosf(fi), rxy * crt::sinf(fi), r * crt::cosf(teta));
        }
    }
}

/// `setup_throw_params`: a missile that flies from `from` in the direction `dir`.
pub fn start(from: Vec3, dir: Vec3) -> Matrix {
    let (up, right) = dir.orthonormal_basis();
    Matrix::from_axes(right, up, dir, from)
}

/// `UpdateXForm`: how it lies in the hands, seen from the one who holds it.
pub fn held(left: Vec3, right: Vec3, up: Vec3) -> Matrix {
    let d = left.sub(right).normalize_safe();
    let r = up.cross(d).normalize_safe();
    let n = d.cross(r).normalize_safe();
    Matrix::from_axes(r, n, d, right)
}

/// `RayTransform`: from where and in which direction the player would throw.
pub fn aim(view: &Matrix, point: Vec3, dir: Vec3) -> Matrix {
    let (h, p) = dir.hp();
    view.mul_43(&Matrix::translate(point)).mul_43(&Matrix::from_hpb(h, p, 0.0))
}

// ---- timers --------------------------------------------------------------------------------

/// `set_destroy_time`
pub fn ends_at(now: u32, delay: u32) -> u32 {
    delay.wrapping_add(now)
}

/// `CBolt::Throw`: in slow motion a bolt lies there for longer.
pub fn bolt_delay(delay: u32, time_factor: f32) -> u32 {
    let delay = delay as f32 / time_factor;
    if delay.abs() < 9.0e18 {
        delay as i64 as u32
    } else {
        0 // what the conversion gives in C++
    }
}

/// `time_from_begin_throw`
pub fn flies_for(now: u32, delay: u32, end: u32) -> i32 {
    now.wrapping_add(delay).wrapping_sub(end) as i32
}

// ---- grenades ------------------------------------------------------------------------------

/// `net_Spawn`: the size of the explosion, by the size of the grenade.
pub fn explosion_size(size: Vec3) -> f32 {
    scalar::max(scalar::max(size.x, size.y), size.z) * 3.0
}

// ---- how NPCs aim --------------------------------------------------------------------------

/// `CAI_Stalker::update_throw_params`: the slowest throw that reaches the target.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Plan {
    pub from: Vec3,
    pub to: Vec3,
    pub gravity: f32,
    /// `ESingleGameDifficulty`: on harder levels NPCs throw farther.
    pub difficulty: u32,
    /// Answer
    pub too_far: u32,
    /// Answer
    pub velocity: Vec3,
    /// Answer
    pub time: f32,
}

impl Plan {
    const DISTANCES: [f32; 4] = [30.0, 40.0, 50.0, 60.0];

    pub fn decide(&mut self) {
        self.velocity = self.to.sub(self.from);
        self.time = 0.0;
        self.too_far = (self.velocity.magnitude() > Self::DISTANCES[self.difficulty.min(3) as usize]) as u32;
        if self.too_far == 0 {
            let mut velocity = [self.velocity.x, self.velocity.y, self.velocity.z];
            self.time = throw_min_vel_time(&velocity, self.gravity);
            transference_to_throw_vel(&mut velocity, self.time, self.gravity);
            self.velocity = Vec3::new(velocity[0], velocity[1], velocity[2]);
        }
    }
}

/// `throw_target_impl`: what was planned still holds for a target that has hardly moved.
pub fn still_holds(planned: bool, target: Vec3, before: Vec3) -> bool {
    planned && target.distance_to_sqr(before) < 0.1 * 0.1
}

// ---- trajectories --------------------------------------------------------------------------

/// Something that was thrown and falls.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Arc {
    pub start: Vec3,
    pub velocity: Vec3,
    pub gravity: Vec3,
}

impl Arc {
    pub fn at(&self, time: f32) -> Vec3 {
        self.start.mad(self.velocity, time).mad(self.gravity, time * time * 0.5)
    }

    /// `trajectory_pick_error`: how far the arc is from the straight line between two moments.
    fn error(&self, low: f32, high: f32) -> f32 {
        let from = self.at(low);
        let to = self.at(high);
        let middle = self.at((high + low) * 0.5).sub(from);
        let distance = middle.magnitude();
        let cosine = middle.mul(1.0 / distance).dot(to.sub(from).normalize());
        distance * (1.0 - cosine * cosine).sqrt()
    }

    /// `trajectory_select_pick_time`: until when it is straight enough.
    pub fn straight_until(&self, start: f32, end: f32, epsilon: f32) -> f32 {
        let (mut low, mut high, mut check) = (start, end, end);
        let precision = 0.1 / self.velocity.magnitude();
        while !scalar::similar(low, high, precision) {
            if self.error(start, check) < epsilon {
                low = check;
            } else {
                high = check;
            }
            let next = (low + high) * 0.5;
            if next == check || next.is_nan() {
                break; // It cannot get more precise, as with something endlessly fast. C++ froze the game here.
            }
            check = next;
        }
        low
    }
}

/// A straight line, or a long box, to look for obstacles in: what `trajectory_check_collision` asked for.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Segment {
    pub start: Vec3,
    /// z axis of the box
    pub dir: Vec3,
    /// z size of the box
    pub distance: f32,
    pub center: Vec3,
    pub y_axis: Vec3,
    /// If it is zero this is a line, and nothing but its start, direction and length counts.
    pub size: Vec3,
}

const EPSILON: f32 = 0.0001;

impl Segment {
    /// `None` if it is too short to look at.
    fn new(start: Vec3, end: Vec3, size: Vec3) -> Option<Segment> {
        let way = end.sub(start);
        let distance = way.magnitude();
        if distance < 0.01 {
            return None;
        }
        let dir = way.mul(1.0 / distance);
        let line = Segment { start, dir, distance, ..Default::default() };
        if size.magnitude() <= EPSILON {
            return Some(line);
        }
        let y_axis = if dir.x.abs() > EPSILON || dir.z.abs() > EPSILON {
            dir.cross(dir.cross(Vec3::new(0.0, -1.0, 0.0)))
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        Some(Segment { center: start.add(end).mul(0.5), y_axis, size: Vec3::new(size.x, size.y, distance), ..line })
    }
}

/// Something that flies along an arc
#[repr(C)]
pub struct Flight {
    pub arc: Arc,
    /// Where it should get, and after what time
    pub end: Vec3,
    pub time: f32,
    /// Zero for something small
    pub size: Vec3,
}

impl Flight {
    /// `trajectory_intersects_geometry`: whether something is in the way. `look` says how far the way along a segment is free; a
    /// box is free for all of it or for nothing.
    pub fn is_blocked(&self, mut look: impl FnMut(&Segment) -> f32) -> bool {
        // The start is taken for the velocity too. That has always been so, and it decides where the pieces end.
        let pieces = Arc { velocity: self.arc.start, ..self.arc };
        let is_line = self.size.magnitude() <= EPSILON;
        let mut low = 0.0;
        let mut hit: Option<Vec3> = None;
        loop {
            let high = pieces.straight_until(low, self.time, 0.1);
            let is_last = scalar::similar(high, self.time, EPS);
            let is_free = Segment::new(self.arc.at(low), self.arc.at(high), self.size).is_some_and(|segment| {
                let free = look(&segment);
                if is_line && free < segment.distance {
                    hit = Some(segment.start.mad(segment.dir, free));
                }
                free == segment.distance
            });
            if !is_free {
                // What it hits last may be the target.
                return !(is_last && hit.is_some_and(|hit| hit.similar(self.end, 0.2)));
            }
            if is_last {
                return false;
            }
            low = high;
        }
    }

    /// The same on the level, for what somebody throws or where he jumps: neither he nor `ignored` is in the way. What is large is only
    /// stopped by the level.
    ///
    /// # Safety
    /// Both are there, and this is the game's own thread.
    pub unsafe fn is_blocked_for(&self, him: Object, ignored: Option<Object>) -> bool {
        let hidden = [Some(him), ignored].map(|object| object.map(|object| (object, object.is_enabled())));
        for (object, _) in hidden.into_iter().flatten() {
            object.enable(false);
        }
        let is_blocked = self.is_blocked(|segment| {
            // Not a number counts as a size.
            if segment.size.z != 0.0 {
                let is_stopped = area::touches_box(segment.center, segment.dir, segment.y_axis, segment.size);
                return if is_stopped { 0.0 } else { segment.distance };
            }
            let mut free = segment.distance;
            let ray = RayDefs { start: segment.start, dir: segment.dir, range: free, flags: OPT_CULL, target: target::OBJECT | target::STATIC };
            area::query(&ray, him.address(), &mut |_, _| true, &mut |hit| {
                free = hit.range;
                false
            });
            free
        });
        for (object, was_enabled) in hidden.into_iter().rev().flatten() {
            object.enable(was_enabled);
        }
        is_blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_throw() {
        let mut key = Key { state: IDLE, holds: 1, down: 1, throws: 1, ..Default::default() };
        key.decide();
        assert_eq!((key.next, key.throws, key.usual_force), (THROW_START, 0, 0));
        assert_eq!(after_animation(THROW_START, false, true), READY);
        assert_eq!(grow(5.0, 10.0, 500, 1.0, 100.0), 10.0);
        assert_eq!(grow(99.0, 10.0, 500, 1.0, 100.0), 100.0);
        let mut key = Key { state: READY, holds: 1, down: 0, ..key };
        key.decide();
        assert_eq!((key.next, key.throws), (THROW, 1));
        assert_eq!(after_animation(THROW, false, true), THROW_END);
        assert_eq!(after_animation(THROW_END, false, true), HIDDEN);
        assert_eq!(after_animation(THROW_END, false, false), SHOWING);
    }

    #[test]
    fn a_planned_throw_reaches_its_target() {
        let mut plan = Plan { to: Vec3::new(20.0, 3.0, 5.0), gravity: 9.81, ..Default::default() };
        plan.decide();
        assert_eq!(plan.too_far, 0);
        let arc = Arc { start: plan.from, velocity: plan.velocity, gravity: Vec3::new(0.0, -9.81, 0.0) };
        assert!(arc.at(plan.time).similar(plan.to, 0.001));
        plan.to.x = 31.0;
        plan.decide();
        assert_eq!(plan.too_far, 1);
        plan.difficulty = 1;
        plan.decide();
        assert_eq!(plan.too_far, 0);
    }

    #[test]
    fn an_arc_is_straight_for_a_while() {
        let arc = Arc { start: Vec3::ZERO, velocity: Vec3::new(10.0, 5.0, 0.0), gravity: Vec3::new(0.0, -9.81, 0.0) };
        let time = arc.straight_until(0.0, 2.0, 0.1);
        assert!(time > 0.1 && time < 1.0);
        assert!(arc.error(0.0, time) < 0.1);
    }

    #[test]
    fn a_way_is_free_or_blocked() {
        let arc = Arc { start: Vec3::new(1.0, 2.0, 1.0), velocity: Vec3::new(10.0, 5.0, 0.0), gravity: Vec3::new(0.0, -9.81, 0.0) };
        let mut flight = Flight { arc, end: arc.at(1.0), time: 1.0, size: Vec3::ZERO };
        let mut pieces = 0;
        assert!(!flight.is_blocked(|segment| {
            pieces += 1;
            segment.distance
        }));
        assert!(pieces > 1);
        assert!(flight.is_blocked(|segment| segment.distance * 0.5));
        // It is at the target already.
        let near = |segment: &Segment| if segment.start.add(segment.dir.mul(segment.distance)).similar(arc.at(1.0), 0.01) { segment.distance - 0.1 } else { segment.distance };
        assert!(!flight.is_blocked(near));
        // A box must not touch it.
        flight.size = Vec3::new(1.0, 1.0, 1.0);
        assert!(flight.is_blocked(near));
        assert!(!flight.is_blocked(|segment| segment.size.z));
        flight.time = 0.0001;
        assert!(flight.is_blocked(|segment| segment.distance)); // too short
    }

    #[test]
    fn timers() {
        assert_eq!(bolt_delay(10000, 0.5), 20000);
        assert_eq!(bolt_delay(10000, 0.0), 0);
        assert_eq!(flies_for(1000, 4000, ends_at(500, 4000)), 500);
        assert!(is_bored(IDLE, 20001, 0) && !is_bored(IDLE, 20000, 0) && !is_bored(READY, 90000, 0));
    }
}

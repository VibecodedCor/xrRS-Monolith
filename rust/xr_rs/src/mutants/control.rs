//! The rules by which mutants move: which animation goes with an action and how fast it plays, when
//! to brake, where to turn, when a jump may start, how it flies and whom it hits.
//!
//! Port of `src/xrGame/ai/monsters/control_rules.cpp`, which was taken out of `control_animation*.cpp`,
//! `control_direction.cpp`, `control_jump.cpp`, `control_rotation_jump.cpp`, `control_run_attack.cpp`,
//! `control_melee_jump.cpp` and `anim_triple.cpp`, bit for bit.

// The comparisons are written the way C++ has them: that decides what NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::math::angle::{difference, normalize, normalize_signed};
use crate::math::scalar::{clamp, is_zero, min, similar};
use crate::math::{Vec3, EPS, EPS_L, EPS_S, PI, PI_DIV_2};
use crate::navigation::detail_path::Point;

// ---- which animation ---------------------------------------------------------------------

/// `MonsterMovement::EMovementParameters`: how to pass a point of a path.
mod velocity {
    pub const RUN: u32 = 1 << 2;
    pub const WALK: u32 = 1 << 3;
    pub const STAND: u32 = 1 << 4;
    pub const WALK_DAMAGED: u32 = 1 << 5;
    pub const RUN_DAMAGED: u32 = 1 << 6;
    pub const STEAL: u32 = 1 << 7;
    pub const DRAG: u32 = 1 << 8;
    pub const INVISIBLE: u32 = 1 << 9;
    pub const WALK_SMELLING: u32 = 1 << 11;
    pub const WALK_GROWL: u32 = 1 << 12;
}

/// `EAction`
mod action {
    pub const STAND_IDLE: u32 = 0;
    pub const WALK_FWD: u32 = 3;
    pub const RUN: u32 = 5;
    pub const DRAG: u32 = 10;
    pub const STEAL: u32 = 12;
    pub const HOME_WALK_GROWL: u32 = 14;
    pub const HOME_WALK_SMELLING: u32 = 15;
    pub const NONE: u32 = u32::MAX;
}

/// `VelocityIndex2Action`. None of them if it depends on the kind of mutant.
pub fn action_for(velocity_index: u32) -> u32 {
    match velocity_index {
        velocity::STAND => action::STAND_IDLE,
        velocity::WALK | velocity::WALK_DAMAGED => action::WALK_FWD,
        velocity::RUN | velocity::RUN_DAMAGED | velocity::INVISIBLE => action::RUN,
        velocity::STEAL => action::STEAL,
        velocity::DRAG => action::DRAG,
        velocity::WALK_SMELLING => action::HOME_WALK_SMELLING,
        velocity::WALK_GROWL => action::HOME_WALK_GROWL,
        _ => action::NONE,
    }
}

const NO_POINT: u32 = u32::MAX;

/// Whoever stands on a path and has somewhere to go first turns, and then moves as the next point says.
pub fn velocity_here(here: u32, next: u32, turning: bool) -> u32 {
    if here == velocity::STAND && next != NO_POINT && !turning {
        next
    } else {
        here
    }
}

/// May a mutant play the animation of turning?
#[derive(Clone, Copy, Debug)]
pub struct TurnStart {
    pub heading: f32,
    pub target: f32,
    /// Of the animation it plays now
    pub speed: f32,
    /// `EPState`
    pub pose: u32,
    pub on_path: bool,
}

/// `PS_STAND`
const STANDS: u32 = 0;
/// `MOVE_TURN_ANGLE`
const TURN_WHILE_MOVING: f32 = 30.0 * PI / 180.0;

/// Where it turns
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}

/// `SetTurnAnimation`
pub fn turns(t: &TurnStart) -> Option<Side> {
    let away = difference(t.target, t.heading);
    let stands = is_zero(t.speed, EPS_S) && t.pose == STANDS && !is_zero(away, EPS_S);
    if stands || (t.on_path && away > TURN_WHILE_MOVING) {
        Some(if on_the_right(t.target, t.heading) { Side::Right } else { Side::Left })
    } else {
        None
    }
}

// ---- its speed ---------------------------------------------------------------------------

/// `SVelocityParam`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VelocityParam {
    pub linear: f32,
    pub angular_path: f32,
    pub angular_real: f32,
    pub min_factor: f32,
    pub max_factor: f32,
}

impl VelocityParam {
    /// Of an animation that is not there
    pub const NONE: VelocityParam = VelocityParam { linear: 0.0, angular_path: 0.0, angular_real: 0.0, min_factor: 1.0, max_factor: 1.0 };
}

/// What a chain of animations has for a speed
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chained {
    NotInChain,
    NoneFits,
    /// And how fast it goes on the ground
    Found(u32, f32),
}

/// `accel_chain_get`: the animation for a speed, out of a chain from slow to fast that has to contain
/// `target`. The first that fits, but not before `target` has come up.
///
/// `velocity_of` tells the usual speed of an animation.
pub fn chained(chain: &[u32], velocity_of: impl Fn(u32) -> VelocityParam, target: u32, speed: f32) -> Chained {
    let mut best = None;
    let mut found = false;
    for (i, &anim) in chain.iter().enumerate() {
        let v = velocity_of(anim);
        let (from, to) = (v.linear * v.min_factor, v.linear * v.max_factor);
        let fits = from <= speed + EPS_L && speed <= to + EPS_L;
        if fits || (speed < from && i == 0) || (speed + EPS_L >= to && i + 1 == chain.len()) {
            best = Some((anim, v.linear));
        }
        found |= anim == target;
        if found && best.is_some() {
            break;
        }
    }
    match best {
        Some((anim, speed)) if found => Chained::Found(anim, speed),
        _ if found => Chained::NoneFits,
        _ => Chained::NotInChain,
    }
}

/// How fast to play an animation whose steps are made for `animation_speed`.
pub fn play_speed(usual: f32, speed: f32, animation_speed: f32) -> f32 {
    let play = usual * speed / animation_speed;
    if play < 0.5 { play + 0.5 } else { play }
}

/// `VELOCITY_BOUNCE_THRESHOLD`
const BOUNCE: f32 = 1.5;

/// `CheckVelocityBounce`: how many times faster it is than before, negative for slower. 0 if it is about the
/// same.
pub fn velocity_bounce(before: &mut f32, velocity: Vec3) -> f32 {
    let at_least = |speed| if is_zero(speed, EPS_S) { 0.01 } else { speed };
    let (old, now) = (at_least(*before), at_least(velocity.magnitude()));
    *before = now;
    let slower = old > now;
    let ratio = if slower { old / now } else { now / old };
    match ratio > BOUNCE {
        true if slower => -ratio,
        true => ratio,
        false => 0.0,
    }
}

// ---- braking -----------------------------------------------------------------------------

pub fn braking_distance(before: f32, nominal: f32, current: f32, acceleration: f32) -> f32 {
    nominal * current / (2.0 * acceleration) + before
}

/// Is the next point to stand at closer than that? Measured from point `at` of the path.
pub fn stops_within(path: &[Point], at: u32, distance: f32) -> bool {
    let mut way = 0.0;
    for pair in path.get(at as usize..).unwrap_or(&[]).windows(2) {
        way += pair[1].position.distance_to(pair[0].position);
        if pair[1].velocity == velocity::STAND {
            return way < distance;
        }
    }
    false
}

// ---- moments of an animation -------------------------------------------------------------

/// How much of an animation is over
pub fn animation_share(now: u32, started: u32, length: f32, speed: f32) -> f32 {
    now.wrapping_sub(started) as f32 / ((length / speed) * 1000.0)
}

/// `SAnimationEvent`: at a moment of an animation
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub share: f32,
    pub id: u32,
    pub is_over: bool,
}

/// The next event that is due
pub fn next_event(events: &[Event], from: usize, share: f32) -> Option<usize> {
    events.get(from..)?.iter().position(|e| !e.is_over && e.share < share).map(|i| from + i)
}

pub fn has_event(events: &[Event], share: f32) -> bool {
    events.iter().any(|e| similar(e.share, share, EPS))
}

/// Where in its cycle an animation is that repeats
pub fn place_in_cycle(time: f32, length: f32) -> f32 {
    time % length / length
}

/// `SAnimStages`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stages {
    pub now: u32,
    pub before: u32,
}

/// What comes instead of a stage to play
pub(super) const KEEPS_PLAYING: u32 = u32::MAX;
pub(super) const ENDS: u32 = u32::MAX - 1;

/// `EStateAnimJump`
const PREPARE: u32 = 0;
const GLIDE: u32 = 2;
const NO_JUMP: u32 = 4;
/// `EStateAnimTriple`
const EXECUTE: u32 = 1;
const NO_TRIPLE: u32 = 3;

impl Stages {
    /// `CControlJump::select_next_anim_state`: preparing at a place or while moving, gliding, landing.
    pub fn next_of_jump(&mut self, glides_once: bool) -> u32 {
        if self.now == NO_JUMP {
            return ENDS;
        }
        if self.now == GLIDE && self.before == GLIDE && glides_once {
            return KEEPS_PLAYING;
        }
        self.before = self.now;
        self.now = match self.now {
            PREPARE | GLIDE => GLIDE,
            stage => stage + 1,
        };
        self.before
    }

    /// `CAnimationTriple::select_next_state`: what to play next of a beginning, a middle that repeats and an
    /// end.
    pub fn next_of_triple(&self, executes_once: bool) -> u32 {
        if self.now == NO_TRIPLE {
            ENDS
        } else if executes_once && self.repeats() {
            KEEPS_PLAYING
        } else {
            self.now
        }
    }
    pub fn repeats(&self) -> bool {
        self.now == EXECUTE && self.before == EXECUTE
    }
    pub fn triple_played(&mut self) {
        self.before = self.now;
        if self.now != EXECUTE {
            self.now = self.now.wrapping_add(1);
        }
    }
}

// ---- hits --------------------------------------------------------------------------------

/// `SStrike`: where somebody has to be to be hit, seen from the attacker.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Strike {
    pub from_yaw: f32,
    pub to_yaw: f32,
    pub from_pitch: f32,
    pub to_pitch: f32,
    pub dist: f32,
}

/// `parse_anim_params`, the end of it
pub fn tidy_attack(impulse_dir: &mut Vec3, s: &mut Strike) {
    const LIMIT: f32 = PI_DIV_2 - EPS_L;
    *impulse_dir = impulse_dir.normalize();
    for angle in [&mut s.from_yaw, &mut s.to_yaw, &mut s.from_pitch, &mut s.to_pitch] {
        *angle = clamp(*angle, -LIMIT, LIMIT);
    }
}

/// `is_angle_between`
fn is_between(angle: f32, from: f32, to: f32) -> bool {
    let width = difference(from, to);
    difference(angle, from) < width && difference(angle, to) < width
}

/// `CControlAnimationBase::check_hit`, and `CControlJump::hit_test` where its ray found nobody
pub fn strikes(from: Vec3, dir: Vec3, to: Vec3, s: &Strike) -> bool {
    let way = to.sub(from);
    if way.magnitude() > s.dist {
        return false;
    }
    let (my_h, my_p) = dir.hp();
    let (h, p) = way.hp();
    is_between(h, normalize(my_h + s.from_yaw), normalize(my_h + s.to_yaw))
        && is_between(p, normalize(my_p + s.from_pitch), normalize(my_p + s.to_pitch))
}

// ---- turning -----------------------------------------------------------------------------

/// `is_face_target`
pub fn faces(from: Vec3, dir: Vec3, to: Vec3, angle: f32) -> bool {
    !(difference(to.sub(from).h(), dir.h()) > angle)
}

/// `from_right`
pub fn on_the_right(yaw: f32, heading: f32) -> bool {
    normalize_signed(yaw - heading) > 0.0
}

pub fn place_on_the_right(from: Vec3, to: Vec3, heading: f32) -> bool {
    on_the_right(-to.sub(from).h(), heading)
}

/// `angle_to_target`. The engine's headings turn the other way than those of vectors.
pub fn heading_of(from: Vec3, to: Vec3) -> f32 {
    normalize(-to.sub(from).h())
}

pub fn heading_aside(dir: Vec3, right: bool, angle: f32) -> f32 {
    normalize(-dir.h() + if right { angle } else { -angle })
}

/// To be there just in time
pub fn turning_speed(heading: f32, target: f32, time: f32) -> f32 {
    difference(heading, target) / time
}

/// `SWay`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Way {
    pub dir: Vec3,
    pub heading: f32,
}

pub fn way_to(from: Vec3, to: Vec3) -> Way {
    let dir = to.sub(from).normalize();
    Way { dir, heading: normalize(-dir.h()) }
}

// ---- jumps -------------------------------------------------------------------------------

/// Is it too early for another jump? A mutant that jumps aggressively waits only a third of the time.
pub fn jump_waits(now: u32, next_allowed: u32, delay: u32, aggressive: bool) -> bool {
    let earlier = if aggressive { delay.wrapping_mul(2) / 3 } else { 0 };
    next_allowed != 0 && next_allowed.wrapping_sub(earlier) > now
}

/// `SJumpLimits`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JumpLimits {
    pub min_distance: f32,
    pub max_distance: f32,
    pub max_angle: f32,
    pub max_height: f32,
}

/// The middle of `can_jump`. Aggressively it also jumps over a metre.
pub fn jump_reaches(l: &JumpLimits, from: Vec3, to: Vec3, heading: f32, aggressive: bool) -> bool {
    let distance = from.distance_to(to);
    let at_least = if aggressive { min(1.0, l.min_distance) } else { l.min_distance };
    !(distance < at_least || distance > l.max_distance)
        && !(difference(heading, heading_of(from, to)) > l.max_angle)
        && !((to.y - from.y).abs() > l.max_height)
}

/// `calculate_jump_time`: jumps can be faster than a fall would allow.
pub fn jump_time(physical: f32, forced: f32, factor: f32) -> f32 {
    physical / if forced > 0.0 { forced } else { factor }
}

pub fn jump_may_land(now: u32, started: u32, time: f32) -> bool {
    started != 0 && !(started as f32 + time * 1000.0 > now as f32)
}

/// `relative_time`: how much of a jump is over.
pub fn jump_share(now: u32, started: u32, time: f32) -> f32 {
    let share = now.wrapping_sub(started) as f32 / 1000.0 / time;
    if share > 1.0 { 1.0 } else { share }
}

/// `SJumpFlight`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JumpFlight {
    pub(super) velocity: Vec3,
    pub(super) start: Vec3,
    pub(super) target: Vec3,
    pub(super) long_enough: u32,
}

/// `TransferenceToThrowVel`: how fast something has to start to be there after such a time.
pub(super) fn velocity_to(from: Vec3, to: Vec3, time: f32, gravity: f32) -> Vec3 {
    let mut velocity = to.sub(from).mul(1.0 / time);
    velocity.y += time * gravity / 2.0;
    velocity
}

/// `jump_intersect_geometry`, the beginning: from chest to chest, and only to a metre before the target.
pub fn jump_flight(from: Vec3, to: Vec3, time: f32, gravity: f32) -> JumpFlight {
    let way = to.sub(from);
    let chest = Vec3::new(0.0, 1.2, 0.0);
    JumpFlight {
        velocity: velocity_to(from, to, time, gravity),
        start: from.add(chest),
        target: to.add(chest).sub(way.normalize()),
        long_enough: !(way.magnitude() < 1.0) as u32,
    }
}

// ---- running up --------------------------------------------------------------------------

/// The place somebody gets to who moves on in a direction
pub fn ahead(from: Vec3, dir: Vec3, time: f32, speed: f32) -> Vec3 {
    from.mad(dir, time * speed)
}

/// The same towards a place, and maybe past it
pub fn ahead_to(from: Vec3, to: Vec3, time: f32, speed: f32) -> Vec3 {
    ahead(from, to.sub(from).normalize_safe(), time, speed)
}

/// `SRunUp`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RunUp {
    pub acceleration: f32,
    pub distance: f32,
}

/// `build_line_first`, `build_line_second`: from one speed to another in the time an animation takes.
pub fn run_up(start: f32, target: f32, time: f32) -> RunUp {
    let acceleration = (target - start) / time;
    RunUp { acceleration, distance: (target * target - start * start) / (2.0 * acceleration) }
}

pub fn in_reach(from: Vec3, to: Vec3, min: f32, max: f32) -> bool {
    let distance = from.distance_to(to);
    !(distance > max || distance < min)
}

// ---- C interface: src/xrGame/ai/monsters/control_rules.cpp -------------------------------

/// A list of C++, which may be empty.
///
/// # Safety
/// `data` must point to `count` elements that live as long as `'a`.
pub(super) unsafe fn list<'a, T>(data: *const T, count: u32) -> &'a [T] {
    if count == 0 { &[] } else { core::slice::from_raw_parts(data, count as usize) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_control_rules_h() {
        assert_eq!([size_of::<VelocityParam>(), size_of::<Strike>(), size_of::<JumpFlight>(), size_of::<Way>()], [20, 20, 40, 16]);
    }

    #[test]
    fn a_jump_prepares_glides_and_lands() {
        let mut s = Stages { now: PREPARE, before: NO_JUMP };
        assert_eq!([s.next_of_jump(true), s.next_of_jump(true), s.next_of_jump(true)], [PREPARE, GLIDE, KEEPS_PLAYING]);
        s.now = 3;
        assert_eq!([s.next_of_jump(true), s.next_of_jump(true)], [3, ENDS]);
    }

    #[test]
    fn a_chain_goes_by_speed() {
        let of = |anim: u32| VelocityParam { linear: [1.0, 3.0, 8.0][anim as usize], angular_path: 0.0, angular_real: 0.0, min_factor: 0.5, max_factor: 1.5 };
        let pick = |target, speed| chained(&[0, 1, 2], of, target, speed);
        assert_eq!(pick(0, 0.1), Chained::Found(0, 1.0));
        assert_eq!(pick(2, 2.0), Chained::Found(1, 3.0));
        assert_eq!(pick(2, 20.0), Chained::Found(2, 8.0));
        assert_eq!(pick(5, 2.0), Chained::NotInChain);
    }
}

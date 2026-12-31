//! The numbers behind what mutants do with their bodies and powers: bones that turn, the pace that goes
//! with an action, where lifted objects fly.
//!
//! Port of the first half of `src/xrGame/ai/monsters/mutant_rules.cpp`, which was taken out of
//! `ai_monster_bones.cpp`, `base_monster.cpp` and the folders of the mutants, bit for bit.

// The comparisons are written the way C++ has them: that decides what NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::math::angle::difference;
use crate::math::scalar::{deg2rad, similar};
use crate::math::{crt, Matrix, Vec3, EPS_L, PI_DIV_6};
use core::ffi::c_void;

// ---- bones -------------------------------------------------------------------------------

/// `bonesAxis`: how a bone turns around an axis.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    now: f32,
    target: f32,
    speed: f32,
    /// How far it had to turn when it started
    distance: f32,
}

/// `bonesBone`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Bone {
    /// Only tells the bones apart
    bone: *const c_void,
    turn: Turn,
    axis: u8,
}

impl Bone {
    pub fn new(bone: *const c_void, axis: u32) -> Self {
        Bone { bone, turn: Turn { now: 0.0, target: 0.0, speed: 1.0, distance: 0.0 }, axis: axis as u8 }
    }

    pub fn whose(&self) -> *const c_void {
        self.bone
    }

    pub fn axis(&self) -> u32 {
        self.axis.into()
    }

    pub fn angle(&self) -> f32 {
        self.turn.now
    }
}

// SAFETY: the address of a bone only tells it apart.
unsafe impl Send for Bone {}

/// `SBoneTimes`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BoneTimes {
    hold: u32,
    held_since: u32,
    updated: u32,
    delta: u32,
    active: u32,
    returns: u32,
}

mod axis {
    pub const X: u32 = 1 << 0;
    pub const Y: u32 = 1 << 1;
    pub const Z: u32 = 1 << 2;
}

pub use axis::{X as AXIS_X, Y as AXIS_Y};

impl Turn {
    fn is_over(&self) -> bool {
        similar(self.now, self.target, EPS_L)
    }

    /// `bonesBone::Turn`: slow at both ends, fast in the middle.
    fn advance(&mut self, ms: u32) {
        const SLOWEST: f32 = 8.0 * PI_DIV_6 / 3.0;
        const WHOLE: f32 = SLOWEST * 2.0;
        let left = (self.target - self.now).abs();
        let speed = self.speed * crt::cosf(SLOWEST - WHOLE * left / self.distance);
        let step = speed * ms as f32 / 1000.0;
        if left < step {
            self.now = self.target;
        } else {
            self.now += if self.target > self.now { step } else { -step };
        }
    }

    fn aim(&mut self, target: f32) {
        self.target = target;
        self.distance = (target - self.now).abs();
    }
}

impl BoneTimes {
    pub const NONE: BoneTimes = BoneTimes { hold: 0, held_since: 0, updated: 0, delta: 1, active: 0, returns: 0 };

    /// `bonesManipulation::Update`, which each bone calls in turn. Is the bone to be turned?
    ///
    /// The bones go to where they were told to, stay there and return.
    pub fn update(&mut self, bones: &mut [Bone], bone: *const c_void, now: u32) -> bool {
        // The second bone of a frame turns for as long as the first.
        if now != self.updated {
            self.delta = now.wrapping_sub(self.updated);
        }
        self.updated = now;

        let mut arrived = true;
        for b in bones.iter_mut().filter(|b| !b.turn.is_over()) {
            if b.bone == bone {
                b.turn.advance(self.delta);
            }
            arrived = false;
        }
        if !arrived {
            return true;
        }
        if self.returns != 0 {
            *self = BoneTimes::NONE;
            return false;
        }
        if self.active == 0 {
            return false;
        }

        if self.held_since == 0 && self.hold > 0 {
            self.held_since = now;
        }
        if self.held_since != 0 && self.held_since.wrapping_add(self.hold) < now {
            self.held_since = 0;
            self.returns = 1;
            self.active = 0;
            for b in bones {
                b.turn.aim(0.0);
            }
        }
        true
    }

    /// `bonesManipulation::SetMotion`. False if it does not have the bone.
    pub fn aim(&mut self, bones: &mut [Bone], bone: *const c_void, axis: u32, target: f32, speed: f32, hold: u32) -> bool {
        let Some(b) = bones.iter_mut().find(|b| b.bone == bone && b.axis as u32 == axis) else {
            return false;
        };
        b.turn.target = target;
        b.turn.speed = speed;
        b.turn.distance = difference(target, b.turn.now);
        self.hold = self.hold.max(hold);
        self.active = 1;
        self.returns = 0;
        self.held_since = 0;
        true
    }
}

/// `bonesBone::Apply`
pub fn turn_bone(bone: &Matrix, axes: u32, angle: f32) -> Matrix {
    let around = |axis: u32| if axes & axis != 0 { angle } else { 0.0 };
    bone.mul_43(&Matrix::from_hpb(-around(axis::Y), -around(axis::X), -around(axis::Z)))
}

// ---- ways and paces ----------------------------------------------------------------------

/// `EMovementParameters`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pace {
    pub(super) allowed: u32,
    pub(super) wanted: u32,
    pub(super) moves: bool,
}

/// `EAction`
pub(super) mod action {
    pub const STAND_IDLE: u32 = 0;
    pub const SIT_IDLE: u32 = 1;
    pub const LIE_IDLE: u32 = 2;
    pub const WALK_FWD: u32 = 3;
    pub const RUN: u32 = 5;
    pub const EAT: u32 = 7;
    pub const SLEEP: u32 = 8;
    pub const REST: u32 = 9;
    pub const DRAG: u32 = 10;
    pub const ATTACK: u32 = 11;
    pub const STEAL: u32 = 12;
    pub const LOOK_AROUND: u32 = 13;
    pub const WALK_GROWL: u32 = 14;
    pub const WALK_SMELLING: u32 = 15;
}

/// `MonsterMovement::EMovementParameters`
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
    /// Of a chimera
    pub const JUMP_PREPARE: u32 = 1 << 13;
    pub const JUMP_GROUND: u32 = 1 << 14;
}

/// `TranslateActionToPathParams`: how fast a mutant may go, and how fast it wants to.
///
/// Controllers and pseudogiants only walk, and do not care whether they are invisible then.
pub fn pace(what: u32, damaged: bool, attacks_on_move: bool, invisible: bool, as_wanted: bool, only_walks: bool) -> Pace {
    let walk = if damaged { velocity::WALK_DAMAGED } else { velocity::WALK };
    let run = if damaged { velocity::RUN_DAMAGED } else { velocity::RUN };
    let walks_anyway = only_walks && matches!(what, action::RUN | action::WALK_FWD);

    // What it wants, and what it may do besides standing and that
    let (wanted, besides) = match what {
        _ if walks_anyway => (walk, 0),
        _ if invisible => (velocity::INVISIBLE, 0),
        action::WALK_FWD => (walk, 0),
        action::RUN => (run, walk),
        action::ATTACK if attacks_on_move => (run, walk),
        action::DRAG => (velocity::DRAG, 0),
        action::STEAL => (velocity::STEAL, 0),
        action::WALK_GROWL => (velocity::WALK_GROWL, 0),
        action::WALK_SMELLING => (velocity::WALK_SMELLING, 0),
        _ => (0, 0),
    };
    let stays = match what {
        action::STAND_IDLE | action::SIT_IDLE | action::LIE_IDLE => true,
        action::EAT | action::SLEEP | action::REST | action::LOOK_AROUND => true,
        action::ATTACK => !attacks_on_move,
        _ => false,
    };
    let allowed = if as_wanted || wanted == 0 { wanted } else { velocity::STAND | wanted | besides };
    Pace { allowed, wanted, moves: !stays }
}

/// `CChimera::CustomVelocityIndex2Action`
pub fn action_of_jump(velocity_index: u32) -> u32 {
    match velocity_index {
        velocity::JUMP_GROUND | velocity::JUMP_PREPARE => action::RUN,
        _ => action::STAND_IDLE,
    }
}

// ---- powers ------------------------------------------------------------------------------

/// `SRay`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub dir: Vec3,
    pub range: f32,
    pub is_long_enough: u32,
}

/// `CPolterTele::trace_object`: from an object to the actor.
pub fn ray_to(from: Vec3, to: Vec3) -> Ray {
    let way = to.sub(from);
    let range = way.magnitude();
    let is_long_enough = !(range < 0.0001);
    Ray { dir: if is_long_enough { way.normalize() } else { way }, range, is_long_enough: is_long_enough.into() }
}

/// To a place so much above `to`.
pub fn direction_to(from: Vec3, to: Vec3, higher: f32) -> Vec3 {
    Vec3::new(to.x, to.y + higher, to.z).sub(from).normalize()
}

pub fn between(from: Vec3, to: Vec3) -> Vec3 {
    from.mad(to.sub(from).normalize(), to.distance_to(from) / 2.0)
}

pub fn flight_time(from: Vec3, to: Vec3, speed: f32) -> f32 {
    from.distance_to(to) / speed
}

/// `SCollisionHitCallback::call`
pub fn lifted_thing_hurts(speed: f32, least: f32) -> bool {
    speed > least * 0.5
}

/// `CBurer::face_enemy`
pub fn aims_well(from: Vec3, dir: Vec3, to: Vec3) -> bool {
    to.sub(from).angle_to(dir) < deg2rad(20.0)
}

/// `squad_notify`: what a mutant tells its squad about what it is up to. `EMemberGoalType`, and above it
/// whether that is about its enemy or the leader.
pub fn goal_of(state: u32) -> u32 {
    const ATTACK_ENEMY: u32 = 0;
    const WALK_GRAPH: u32 = 4;
    const REST: u32 = 5;
    const NONE: u32 = 6;
    const OF_ENEMY: u32 = 1 << 8;
    const OF_LEADER: u32 = 2 << 8;
    match () {
        _ if state::is(state, state::ATTACK) => ATTACK_ENEMY | OF_ENEMY,
        _ if state::is(state, state::REST) => match state {
            state::REST_IDLE | state::REST_LOOK => REST | OF_LEADER,
            state::REST_WALK | state::REST_HOME | state::REST_TO_COVER => WALK_GRAPH | OF_LEADER,
            _ => NONE,
        },
        _ if state::is(state, state::SQUAD) => REST | OF_LEADER,
        _ => NONE,
    }
}

/// `EMonsterState`
pub(super) mod state {
    pub const REST: u32 = 1 << 16;
    pub const EAT: u32 = 1 << 17;
    pub const PANIC: u32 = 1 << 19;
    pub const REST_WALK: u32 = REST | 1;
    pub const REST_IDLE: u32 = REST | 2;
    pub const REST_HOME: u32 = REST | 5;
    pub const REST_TO_COVER: u32 = REST | 6;
    pub const REST_LOOK: u32 = REST | 7;
    pub const ATTACK: u32 = 1 << 18;
    pub const ATTACK_RUN: u32 = ATTACK | 1;
    pub const ATTACK_MELEE: u32 = ATTACK | 2;
    pub const SQUAD: u32 = 1 << 26;
    const UNKNOWN: u32 = u32::MAX;

    /// `is_state`
    pub fn is(state: u32, kind: u32) -> bool {
        state & kind == kind && state != UNKNOWN
    }
}

// ---- for C++ -----------------------------------------------------------------------------


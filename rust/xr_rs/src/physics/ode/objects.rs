// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! ODE's worlds, bodies and joints (`objects.h`, `joint.h`). The C++ of `src/xrPhysics` reads and writes them too:
//! `objects.h` and `joint.h` compare every place with the C++ at compile time.

use super::super::breaking::{Mass, Matrix3};
use super::rotation::Quaternion;
use std::cell::UnsafeCell;
use std::ffi::c_void;

/// `dObject`: what bodies and joints begin with
#[repr(C)]
pub struct Object {
    pub world: *mut c_void,
    pub next: *mut Object,
    /// The place of the pointer that leads here
    pub tome: *mut *mut Object,
    pub userdata: *mut c_void,
    /// The steppers number bodies and joints with this.
    pub tag: i32,
}

/// `dxBody`
#[repr(C)]
pub struct Body {
    pub object: Object,
    pub first_joint: *mut JointNode,
    pub flags: i32,
    pub geom: *mut c_void,
    pub mass: Mass,
    pub inverse_inertia: Matrix3,
    pub inverse_mass: f32,
    pub pos: [f32; 4],
    pub q: Quaternion,
    pub r: Matrix3,
    pub speed: [f32; 4],
    pub turn: [f32; 4],
    pub force: [f32; 4],
    pub torque: [f32; 4],
    pub finite_rotation_axis: [f32; 4],
}

/// `dxWorld`. All the rest in it was static: see [`World`]. The game's worlds are its islands (`CPHIsland`).
#[repr(C)]
pub struct WorldLists {
    pub first_body: *mut Body,
    pub first_joint: *mut Joint,
    pub body_count: i32,
    pub joint_count: i32,
}

/// `dxBodyFlagFiniteRotation`, `dxBodyFlagFiniteRotationAxis`, `dxBodyDisabled`, `dxBodyNoGravity`
pub const FINITE_ROTATION: i32 = 1;
pub const FINITE_ROTATION_AXIS: i32 = 2;
pub const DISABLED: i32 = 4;
pub const NO_GRAVITY: i32 = 8;

/// `dxJointNode`. `body` is the other body of the joint, not the one whose list this is in.
#[repr(C)]
pub struct JointNode {
    pub joint: *mut Joint,
    pub body: *mut Body,
    pub next: *mut JointNode,
}

/// `dxJoint`: what every kind of joint begins with
#[repr(C)]
pub struct Joint {
    pub object: Object,
    pub kind: *const Kind,
    pub flags: i32,
    pub node: [JointNode; 2],
    pub feedback: *mut Feedback,
    pub lambda: [f32; 6],
}

/// `dxJoint::Vtable`: what is known of a kind of joint. The C++ reads the first two numbers.
#[repr(C)]
pub struct Kind {
    pub size: i32,
    /// `dJointType...`
    pub number: i32,
    pub known: Known,
}

/// The kinds that the game makes
#[derive(Clone, Copy)]
pub enum Known {
    Contact,
    /// A contact whose force has an upper limit
    SpecialContact,
    Ball,
    Hinge,
    Slider,
    Wheel,
    Fixed,
    AngularMotor,
}

/// `dxJoint::Info1`: how many rows a joint has, and how many of them have no limits
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Sizes {
    pub rows: i32,
    pub free: i32,
}

/// `dxJoint::Info2`: where a joint writes its rows
#[repr(C)]
pub struct Rows {
    pub steps_per_second: f32,
    pub erp: f32,
    pub linear1: *mut f32,
    pub angular1: *mut f32,
    pub linear2: *mut f32,
    pub angular2: *mut f32,
    pub skip: i32,
    pub c: *mut f32,
    pub cfm: *mut f32,
    pub low: *mut f32,
    pub high: *mut f32,
    pub limited_by: *mut i32,
}

/// `dJointFeedback`: the force and the torque of a joint on its first and its second body
#[repr(C)]
#[derive(Default)]
pub struct Feedback {
    pub force1: [f32; 4],
    pub torque1: [f32; 4],
    pub force2: [f32; 4],
    pub torque2: [f32; 4],
}

/// The numbers of `dxWorld`, which are the same for all worlds
#[derive(Clone, Copy)]
pub struct World {
    pub gravity: [f32; 3],
    pub erp: f32,
    pub cfm: f32,
    /// `dxQuickStepParameters`
    pub iterations: i32,
    pub over_relaxation: f32,
    /// `dxContactParameters`: how fast contacts may push things apart, and how deep they may stay
    pub contact_speed: f32,
    pub contact_depth: f32,
}

/// Like the C++, this trusts the game not to change them during a step.
struct Shared(UnsafeCell<World>);
// SAFETY: see above
unsafe impl Sync for Shared {}

static WORLD: Shared = Shared(UnsafeCell::new(World {
    gravity: [0.0, -1.0, 0.0],
    erp: 0.545_454_56,
    cfm: 1.136_363_6e-6,
    iterations: 20,
    over_relaxation: 1.1,
    contact_speed: f32::INFINITY,
    contact_depth: 0.001,
}));

/// The numbers as they are now
pub fn world() -> World {
    // SAFETY: see Shared
    unsafe { *WORLD.0.get() }
}

/// Changes one of them.
pub fn set_world(change: impl FnOnce(&mut World)) {
    // SAFETY: see Shared
    change(unsafe { &mut *WORLD.0.get() });
}

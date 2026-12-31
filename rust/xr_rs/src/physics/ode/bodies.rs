// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `ode.cpp`, and `dxProcessIslands` of `util.cpp`: poses, masses and forces of bodies, and the lists that join
//! worlds, bodies and joints.
//!
//! Creating and deleting is in [`super::making`]. Not here: what the game never asks, and the bodies that fall asleep
//! by themselves, which GSC had taken out.

use super::super::breaking::{transform, Mass, Matrix3};
use super::joints::REVERSE;
use super::matrix::invert;
use super::objects::{Body, Joint, JointNode, Object, World, WorldLists, DISABLED, NO_GRAVITY};
use super::odemath::normalize4;
use super::rotation::{matrix_from_quaternion, quaternion_from_matrix, Quaternion};
use super::scratch::Scratch;
use super::spaces::body_moved;
use super::step::{array, vector};
use crate::math::Vec3;
use std::ptr::{addr_of, addr_of_mut, null_mut};

impl Body {
    /// To the directions of the world
    fn outward(&self, v: Vec3) -> Vec3 {
        transform(&self.r, v)
    }

    /// `dBodySetQuaternion`
    pub fn set_turn(&mut self, q: Quaternion) {
        self.q = normalize4(q);
        for (i, row) in matrix_from_quaternion(&self.q).iter().enumerate() {
            self.r[i * 4..i * 4 + 3].copy_from_slice(row);
        }
    }

    /// `dBodySetMass`. If the inertia makes no sense, the inverse is that of an inertia of 1.
    pub(in crate::physics) fn set_mass(&mut self, mass: &Mass) {
        self.mass = *mass;
        let ok = invert(&self.mass.inertia[..11], &mut self.inverse_inertia[..11], 3);
        if !ok {
            self.inverse_inertia = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        }
        self.inverse_mass = 1.0 / self.mass.mass;
    }

    /// `dBodyAdd...Force...`: `lever` is from the center of the body, in the directions of the world.
    fn push(&mut self, force: Vec3, lever: Option<Vec3>) {
        add(&mut self.force, force);
        if let Some(lever) = lever {
            add(&mut self.torque, lever.cross(force));
        }
    }

    /// The speed of a point. `lever` as above
    pub(in crate::physics) fn speed_at(&self, lever: Vec3) -> Vec3 {
        vector(&self.speed) + vector(&self.turn).cross(lever)
    }

}

fn add(to: &mut [f32; 4], v: Vec3) {
    for (to, v) in to.iter_mut().zip(array(v)) {
        *to += v;
    }
}

// ---- lists ---------------------------------------------------------------------------------
// ODE's lists run through the objects themselves. `tome` ("to me") is the place of the pointer that leads to an object.

/// `addObjectToList`
unsafe fn link(object: *mut Object, first: *mut *mut Object) {
    (*object).next = *first;
    (*object).tome = first;
    if !(*first).is_null() {
        (**first).tome = addr_of_mut!((*object).next);
    }
    *first = object;
}

/// `removeObjectFromList`
unsafe fn unlink(object: *mut Object) {
    let (next, tome) = ((*object).next, (*object).tome);
    if !next.is_null() {
        (*next).tome = tome;
    }
    *tome = next;
    (*object).next = null_mut();
    (*object).tome = null_mut();
}

/// `dWorldAddBody`, `dWorldAddJoint`
///
/// # Safety
/// The pointers must be valid and the lists whole.
pub unsafe fn world_add(world: *mut WorldLists, object: *mut Object, is_joint: bool) {
    (*object).world = world.cast();
    if is_joint {
        link(object, addr_of_mut!((*world).first_joint).cast());
        (*world).joint_count += 1;
    } else {
        link(object, addr_of_mut!((*world).first_body).cast());
        (*world).body_count += 1;
    }
}

/// `dWorldRemoveBody`, `dWorldRemoveJoint`
///
/// # Safety
/// See [`world_add`].
pub unsafe fn world_remove(world: *mut WorldLists, object: *mut Object, is_joint: bool) {
    unlink(object);
    if is_joint {
        (*world).joint_count -= 1;
    } else {
        (*world).body_count -= 1;
    }
    (*object).world = null_mut();
}

/// `removeJointReferencesFromAttachedBodies`: off its bodies, and out of their lists
pub(super) unsafe fn detach(joint: *mut Joint) {
    for i in 0..2 {
        let body = (*joint).node[i].body;
        if body.is_null() {
            continue;
        }
        let mut at: *mut *mut JointNode = addr_of_mut!((*body).first_joint);
        while !(*at).is_null() {
            if (**at).joint == joint {
                *at = (**at).next;
                break;
            }
            at = addr_of_mut!((**at).next);
        }
    }
    for i in 0..2 {
        (*joint).node[i].body = null_mut();
        (*joint).node[i].next = null_mut();
    }
}

/// `dJointAttach`. If there is only one body it comes first, and a flag says that it was given as the second one.
///
/// # Safety
/// The pointers must be valid, or null for a body, and the lists whole.
pub unsafe fn attach(joint: *mut Joint, mut body1: *mut Body, mut body2: *mut Body) {
    if !(*joint).node[0].body.is_null() || !(*joint).node[1].body.is_null() {
        detach(joint);
    }
    if body1.is_null() {
        (body1, body2) = (body2, null_mut());
        (*joint).flags |= REVERSE;
    } else {
        (*joint).flags &= !REVERSE;
    }
    // A body's list has the node that leads to the other body.
    for (body, own, other) in [(body1, 0, 1), (body2, 1, 0)] {
        (*joint).node[own].body = body;
        let node: *mut JointNode = addr_of_mut!((*joint).node[other]);
        if body.is_null() {
            (*node).next = null_mut();
        } else {
            (*node).next = (*body).first_joint;
            (*body).first_joint = node;
        }
    }
}

/// The part of `dBodyDestroy` for joints: all of the body's come off.
pub(super) unsafe fn detach_all(body: *mut Body) {
    let mut node = (*body).first_joint;
    while !node.is_null() {
        let joint = (*node).joint;
        // Not looked for in this body's own list, which goes away.
        let own = usize::from(node == addr_of_mut!((*joint).node[0]));
        (*joint).node[own].body = null_mut();
        let next = (*node).next;
        (*node).next = null_mut();
        detach(joint);
        node = next;
    }
}

/// The nodes of a body's joints
unsafe fn nodes(b: *const Body) -> impl Iterator<Item = *mut JointNode> {
    let some = |node: *mut JointNode| (!node.is_null()).then_some(node);
    // SAFETY: the list is whole.
    std::iter::successors(some((*b).first_joint), move |&node| some(unsafe { (*node).next }))
}

/// One of ODE's lists as a list of pointers
fn list<T>(first: *mut T, next: impl Fn(*mut T) -> *mut T) -> Scratch<*mut T> {
    let each = || std::iter::successors((!first.is_null()).then_some(first), |&at| Some(next(at)).filter(|at| !at.is_null()));
    let mut list = Scratch::with_room(each().count());
    list.extend(each());
    list
}

/// `dxProcessIslands`: wakes all bodies and gives them and all joints to a stepper.
///
/// # Safety
/// The world must be valid and its lists whole. Its joints must be attached to bodies of this world.
pub(super) unsafe fn step_all(world: *mut WorldLists, h: f32, stepper: unsafe fn(&World, &[*mut Body], &[*mut Joint], f32)) {
    if (*world).body_count <= 0 {
        return;
    }
    let joints = list((*world).first_joint, |joint| (*joint).object.next.cast());
    let bodies = list((*world).first_body, |body| (*body).object.next.cast());
    for &body in &bodies {
        (*body).flags &= !DISABLED;
    }
    stepper(&super::objects::world(), &bodies, &joints, h);
}

/// Where a force acts
#[derive(Clone, Copy)]
pub(in crate::physics) enum At {
    Center,
    /// A point in the world
    Point(Vec3),
    /// A point of the body, in its own directions
    Own(Vec3),
}

impl Body {
    /// All `dBodyAdd...Force...`. `own`: the force is in the body's own directions.
    pub(in crate::physics) fn add_force(&mut self, own: bool, force: Vec3, at: At) {
        let force = if own { self.outward(force) } else { force };
        let lever = match at {
            At::Center => None,
            At::Point(point) => Some(point - vector(&self.pos)),
            At::Own(point) => Some(self.outward(point)),
        };
        self.push(force, lever);
    }

    /// `dBodyAddTorque`, `dBodyAddRelTorque`
    pub(in crate::physics) fn add_torque(&mut self, own: bool, torque: Vec3) {
        let torque = if own { self.outward(torque) } else { torque };
        add(&mut self.torque, torque);
    }
}

fn put(to: &mut [f32; 4], x: f32, y: f32, z: f32) {
    to[..3].copy_from_slice(&[x, y, z]);
}

// ---- C interface: src/3rd party/ode/include/ode/objects.h ------------------------------------

/// # Safety
/// All functions here need valid pointers, and lists that are whole.
pub(crate) unsafe fn dBodySetRotation(b: *mut Body, r: *const Matrix3) {
    (*b).set_turn(quaternion_from_matrix(&*r));
    body_moved(b);
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodySetPosition(b: *mut Body, x: f32, y: f32, z: f32) {
    put(&mut (*b).pos, x, y, z);
    body_moved(b);
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodySetQuaternion(b: *mut Body, q: *const Quaternion) {
    (*b).set_turn(*q);
    body_moved(b);
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodySetLinearVel(b: *mut Body, x: f32, y: f32, z: f32) {
    put(&mut (*b).speed, x, y, z);
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodySetAngularVel(b: *mut Body, x: f32, y: f32, z: f32) {
    put(&mut (*b).turn, x, y, z);
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodySetForce(b: *mut Body, x: f32, y: f32, z: f32) {
    put(&mut (*b).force, x, y, z);
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodySetTorque(b: *mut Body, x: f32, y: f32, z: f32) {
    put(&mut (*b).torque, x, y, z);
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyGetPosition(b: *const Body) -> *const f32 {
    addr_of!((*b).pos).cast()
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodySetMass(b: *mut Body, mass: *const Mass) {
    (*b).set_mass(&*mass);
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyGetMass(b: *const Body, mass: *mut Mass) {
    *mass = (*b).mass;
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyAddForce(b: *mut Body, x: f32, y: f32, z: f32) {
    (*b).add_force(false, Vec3::new(x, y, z), At::Center);
}

/// Speed that a point in the world would have on the body
///
/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyGetPointVel(b: *const Body, x: f32, y: f32, z: f32, out: *mut [f32; 3]) {
    let (b, p) = (&*b, Vec3::new(x, y, z));
    *out = array(b.speed_at(p - vector(&b.pos)));
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyGetNumJoints(b: *const Body) -> i32 {
    nodes(b).count() as i32
}

/// Null if there are not as many
///
/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyGetJoint(b: *const Body, index: i32) -> *mut Joint {
    usize::try_from(index).ok().and_then(|index| nodes(b).nth(index)).map_or(null_mut(), |node| (*node).joint)
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyEnable(b: *mut Body) {
    (*b).flags &= !DISABLED;
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyDisable(b: *mut Body) {
    (*b).flags |= DISABLED;
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyIsEnabled(b: *const Body) -> i32 {
    i32::from((*b).flags & DISABLED == 0)
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodySetGravityMode(b: *mut Body, mode: i32) {
    if mode != 0 {
        (*b).flags &= !NO_GRAVITY;
    } else {
        (*b).flags |= NO_GRAVITY;
    }
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dBodyGetGravityMode(b: *const Body) -> i32 {
    i32::from((*b).flags & NO_GRAVITY == 0)
}

/// # Safety
/// See [`dBodySetRotation`].
pub(crate) unsafe fn dJointAttach(joint: *mut Joint, body1: *mut Body, body2: *mut Body) {
    attach(joint, body1, body2);
}

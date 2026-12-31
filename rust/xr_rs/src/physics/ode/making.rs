// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! The rest of `ode.cpp`: how worlds, bodies and joints come and go, the numbers of the world, and its two steps. The
//! memory of joints in groups (`obstack.cpp`).
//!
//! The C++ of the game keeps pointers to all of these, so nothing ever moves.

use super::super::breaking::Mass;
use super::bodies::{detach, detach_all, step_all, world_add, world_remove};
use super::objects::{set_world, Body, Joint, Kind, WorldLists};
use super::quickstep::quick_step;
use super::spaces::let_go;
use super::step::step;
use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::mem::MaybeUninit;

/// `dJOINT_INGROUP`
const IN_GROUP: i32 = 1;

// ---- memory of joints ----------------------------------------------------------------------

/// 16 like the C++, for all kinds of joints
fn layout_of(joint_size: usize) -> Layout {
    Layout::from_size_align(joint_size, 16).unwrap()
}

/// `dOBSTACK_ARENA_SIZE`: room for about 60 contacts
const BLOCK: usize = 16384;

#[repr(C, align(16))]
struct Block([MaybeUninit<u8>; BLOCK]);

/// `dxJointGroup`: joints that go all at once. The game makes its contacts like this, anew in each step, so the memory
/// stays when the group is emptied.
#[derive(Default)]
pub struct Group {
    blocks: Vec<Box<Block>>,
    /// Which block has room, and where its room begins
    block: usize,
    used: usize,
    joints: Vec<*mut Joint>,
}

impl Group {
    fn room(&mut self, size: usize) -> *mut u8 {
        let size = size.next_multiple_of(16);
        assert!(size <= BLOCK);
        if self.used + size > BLOCK {
            self.block += 1;
            self.used = 0;
        }
        if self.block == self.blocks.len() {
            self.blocks.push(Box::new(Block([MaybeUninit::uninit(); BLOCK])));
        }
        let at = self.used;
        self.used += size;
        // SAFETY: at + size is within the block.
        unsafe { self.blocks[self.block].0.as_mut_ptr().add(at).cast() }
    }

    /// `dJointGroupEmpty`: takes the joints off their bodies, but not out of the list of their world, which the game
    /// has forgotten by then.
    ///
    /// # Safety
    /// Joints with a world must be valid, and so must their bodies.
    unsafe fn empty(&mut self) {
        // From the last one to the first: that one is near the start of the bodies' lists.
        while let Some(joint) = self.joints.pop() {
            if !(*joint).object.world.is_null() {
                detach(joint);
            }
        }
        self.block = 0;
        self.used = 0;
    }
}

// ---- joints --------------------------------------------------------------------------------

/// `createJoint`: a joint with a head, and only zeros in what its kind has of its own. `T` must be the kind of `kind`.
///
/// # Safety
/// `world` and `group` must be valid or null.
pub(super) unsafe fn create<T>(world: *mut WorldLists, group: *mut Group, kind: &'static Kind) -> *mut T {
    debug_assert!(kind.size as usize == size_of::<T>());
    let joint: *mut T = match group.as_mut() {
        Some(group) => {
            let joint = group.room(size_of::<T>());
            group.joints.push(joint.cast());
            joint.cast()
        }
        None => {
            let layout = layout_of(size_of::<T>());
            let joint = alloc(layout);
            if joint.is_null() {
                handle_alloc_error(layout);
            }
            joint.cast()
        }
    };
    joint.write_bytes(0, 1);
    let head: *mut Joint = joint.cast();
    (*head).kind = kind;
    (*head).flags = if group.is_null() { 0 } else { IN_GROUP };
    (*head).node[0].joint = head;
    (*head).node[1].joint = head;
    if !world.is_null() {
        world_add(world, head.cast(), true);
    }
    joint
}

unsafe fn free(joint: *mut Joint) {
    dealloc(joint.cast(), layout_of((*(*joint).kind).size as usize));
}

// ---- C interface: src/3rd party/ode/include/ode/objects.h ------------------------------------

/// Does nothing to a joint in a group.
///
/// # Safety
/// All functions here need valid pointers, or null for a world or a group that a new thing is put into, and lists that
/// are whole.
pub(crate) unsafe fn dJointDestroy(joint: *mut Joint) {
    if (*joint).flags & IN_GROUP != 0 {
        return;
    }
    detach(joint);
    let world: *mut WorldLists = (*joint).object.world.cast();
    if !world.is_null() {
        world_remove(world, joint.cast(), true);
    }
    free(joint);
}

/// # Safety
/// See [`dJointDestroy`].
pub(crate) unsafe fn dJointGroupCreate(_max_size: i32) -> *mut Group {
    Box::into_raw(Box::default())
}

/// # Safety
/// See [`dJointDestroy`].
pub(crate) unsafe fn dJointGroupDestroy(group: *mut Group) {
    Box::from_raw(group).empty();
}

/// # Safety
/// See [`dJointDestroy`].
pub(crate) unsafe fn dJointGroupEmpty(group: *mut Group) {
    (*group).empty();
}

/// # Safety
/// See [`dJointDestroy`].
pub(crate) unsafe fn dBodyCreate(world: *mut WorldLists) -> *mut Body {
    const ONE: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    // SAFETY: a body with only zeros is a valid one.
    let mut body: Box<Body> = Box::new(std::mem::zeroed());
    body.mass = Mass { mass: 1.0, center: [0.0; 4], inertia: ONE };
    body.inverse_inertia = ONE;
    body.inverse_mass = 1.0;
    body.q = [1.0, 0.0, 0.0, 0.0];
    body.r = ONE;
    let body = Box::into_raw(body);
    if !world.is_null() {
        world_add(world, body.cast(), false);
    }
    body
}

/// Its shapes and joints stay, without a body.
///
/// # Safety
/// See [`dJointDestroy`].
pub(crate) unsafe fn dBodyDestroy(body: *mut Body) {
    let_go(body);
    detach_all(body);
    let world: *mut WorldLists = (*body).object.world.cast();
    if !world.is_null() {
        world_remove(world, body.cast(), false);
    }
    drop(Box::from_raw(body));
}

/// One step with exact forces
///
/// # Safety
/// See [`dJointDestroy`]. The joints of the world must be attached to its bodies.
pub(crate) unsafe fn dWorldStep(world: *mut WorldLists, h: f32) {
    step_all(world, h, step);
}

/// One step with approached forces
///
/// # Safety
/// See [`dWorldStep`].
pub(crate) unsafe fn dWorldQuickStep(world: *mut WorldLists, h: f32) {
    step_all(world, h, quick_step);
}

// The numbers are the same for all worlds, so nothing asks which one it is.

pub(crate) fn dWorldSetGravity(_: *mut WorldLists, x: f32, y: f32, z: f32) {
    set_world(|w| w.gravity = [x, y, z]);
}

pub(crate) fn dWorldSetERP(_: *mut WorldLists, erp: f32) {
    set_world(|w| w.erp = erp);
}

pub(crate) fn dWorldSetCFM(_: *mut WorldLists, cfm: f32) {
    set_world(|w| w.cfm = cfm);
}

pub(crate) fn dWorldSetQuickStepNumIterations(_: *mut WorldLists, count: i32) {
    set_world(|w| w.iterations = count);
}

#[cfg(test)]
mod tests {
    use super::super::joints::dJointCreateHinge;
    use super::*;

    #[test]
    fn a_group_uses_its_memory_again() {
        // SAFETY: only ODE's own functions, with what they made
        unsafe {
            let group = dJointGroupCreate(0);
            let make = || (0..200).map(|_| dJointCreateHinge(core::ptr::null_mut(), group) as usize).collect::<Vec<_>>();
            let first = make();
            let mut sorted = first.clone();
            sorted.sort_unstable();
            assert!(sorted.windows(2).all(|two| two[1] - two[0] >= 260));
            assert!(first.iter().all(|at| at % 16 == 0));
            let blocks = (*group).blocks.len();
            assert_eq!(blocks, 200usize.div_ceil(BLOCK / 272));
            dJointGroupEmpty(group);
            assert_eq!(make(), first);
            assert_eq!((*group).blocks.len(), blocks);
            dJointGroupDestroy(group);
        }
    }
}

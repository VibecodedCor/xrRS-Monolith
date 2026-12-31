//! `CPHIsland` of `PHIsland.h`: the bodies and joints of an object, as a world of ODE. Objects that touch are merged into
//! one island for a step and taken apart after it.
//!
//! ODE's lists run through the bodies and joints themselves. A merge only hangs one list before another, so an island
//! remembers where its own lists begin and end, to cut them out again.

use super::ode::bodies::{world_add, world_remove};
use super::ode::making::{dWorldQuickStep, dWorldStep};
use super::ode::objects::{Body, Joint, Object, WorldLists, DISABLED};
use super::ode::spaces::body_moved;
use crate::math::scalar::is_valid;
use std::ptr::{addr_of_mut, null_mut};

/// `CPHIsland`
#[repr(C)]
pub struct Island {
    /// What the island steps: its own, and after a merge also those of others
    lists: WorldLists,
    /// The low half is what stays, the high half what holds until the island is taken apart: see `ACTIVE`.
    flags: u8,
    /// Its own only
    first_body: *mut Body,
    first_joint: *mut Joint,
    joints_tail: *mut *mut Joint,
    bodies_tail: *mut *mut Body,
    /// The island it was merged into, or itself
    merged_into: *mut Island,
    own_joints: i32,
    own_bodies: i32,
}

const ACTIVE: u8 = 1;
const PREFER_EXACT: u8 = 2;
const FORCE_EXACT: u8 = 4;
const HOLDS_NOW: u32 = 4;
const STAYS: u8 = 0xf;

/// The place of the pointer to the object after this one
unsafe fn after<T>(object: *mut T) -> *mut *mut T {
    addr_of_mut!((*object.cast::<Object>()).next).cast()
}

impl Island {
    fn now(&self, flag: u8) -> bool {
        self.flags & flag << HOLDS_NOW != 0
    }

    /// `CPHIslandFlags::unmerge`
    fn reset_flags(&mut self) {
        self.flags = (self.flags & STAYS) << HOLDS_NOW | self.flags & STAYS;
    }
}

/// `DActiveIsland`: the one that this is part of now
pub(super) unsafe fn active(island: *mut Island) -> *mut Island {
    while !(*(*island).merged_into).now(ACTIVE) {
        (*island).merged_into = (*(*island).merged_into).merged_into;
    }
    (*island).merged_into
}

pub(super) unsafe fn init(island: *mut Island) {
    (*island).flags = ACTIVE;
    (*island).reset_flags();
    (*island).lists = WorldLists { first_body: null_mut(), first_joint: null_mut(), body_count: 0, joint_count: 0 };
    (*island).own_joints = 0;
    (*island).own_bodies = 0;
    (*island).first_body = null_mut();
    (*island).first_joint = null_mut();
    (*island).joints_tail = addr_of_mut!((*island).lists.first_joint);
    (*island).bodies_tail = addr_of_mut!((*island).lists.first_body);
    (*island).merged_into = island;
}

pub(super) unsafe fn merge(island: *mut Island, other: *mut Island) {
    let first = active(island);
    let second = active(other);
    if first == second {
        return;
    }
    *(*second).joints_tail = (*first).lists.first_joint;
    (*first).lists.first_joint = (*second).lists.first_joint;
    if (*first).lists.joint_count == 0 && (*second).lists.joint_count != 0 {
        (*first).joints_tail = (*second).joints_tail;
    }
    *(*second).bodies_tail = (*first).lists.first_body;
    (*first).lists.first_body = (*second).lists.first_body;
    (*first).lists.joint_count += (*second).lists.joint_count;
    (*first).lists.body_count += (*second).lists.body_count;
    (*second).merged_into = first;
    // To this island, even if another one is the active one
    (*island).flags |= (*second).flags & STAYS;
    (*second).flags &= !(ACTIVE << HOLDS_NOW);
}

pub(super) unsafe fn unmerge(island: *mut Island) {
    (*island).lists.first_joint = (*island).first_joint;
    (*island).lists.first_body = (*island).first_body;
    let first: *mut *mut Joint = addr_of_mut!((*island).lists.first_joint);
    if (*island).own_joints == 0 {
        (*island).joints_tail = first;
    } else {
        // A joint of a contact may have been put before it.
        (*(*first).cast::<Object>()).tome = first.cast();
    }
    *(*island).joints_tail = null_mut();
    *(*island).bodies_tail = null_mut();
    (*island).reset_flags();
    (*island).merged_into = island;
    (*island).lists.joint_count = (*island).own_joints;
    (*island).lists.body_count = (*island).own_bodies;
}

pub(super) unsafe fn add_body(island: *mut Island, body: *mut Body) {
    world_add(addr_of_mut!((*island).lists), body.cast(), false);
    (*island).first_body = body;
    if (*island).own_bodies == 0 {
        (*island).bodies_tail = after(body);
    }
    (*island).own_bodies += 1;
}

pub(super) unsafe fn remove_body(island: *mut Island, body: *mut Body) {
    if (*island).first_body == body {
        (*island).first_body = *after(body);
    }
    if (*island).bodies_tail == after(body) {
        (*island).bodies_tail = (*body).object.tome.cast();
    }
    world_remove(addr_of_mut!((*island).lists), body.cast(), false);
    (*island).own_bodies -= 1;
}

pub(super) unsafe fn add_joint(island: *mut Island, joint: *mut Joint) {
    world_add(addr_of_mut!((*island).lists), joint.cast(), true);
    (*island).first_joint = joint;
    if (*island).own_joints == 0 {
        (*island).joints_tail = after(joint);
    }
    (*island).own_joints += 1;
}

pub(super) unsafe fn remove_joint(island: *mut Island, joint: *mut Joint) {
    if (*island).first_joint == joint {
        (*island).first_joint = *after(joint);
    }
    if (*island).joints_tail == after(joint) {
        (*island).joints_tail = (*joint).object.tome.cast();
    }
    world_remove(addr_of_mut!((*island).lists), joint.cast(), true);
    (*island).own_joints -= 1;
}

/// `ConnectJoint`: a joint of a contact, for one step
pub(super) unsafe fn connect_joint(island: *mut Island, joint: *mut Joint) {
    if (*island).lists.joint_count == 0 {
        (*island).joints_tail = after(joint);
    }
    world_add(addr_of_mut!((*island).lists), joint.cast(), true);
}

/// The bodies it steps
unsafe fn bodies(island: *const Island) -> impl Iterator<Item = *mut Body> {
    let first = (*island).lists.first_body;
    std::iter::successors((!first.is_null()).then_some(first), |&body| {
        let next: *mut Body = unsafe { (*body).object.next.cast() };
        (!next.is_null()).then_some(next)
    })
}

/// Puts numbers that make no sense to zero.
unsafe fn repair(island: *mut Island) {
    let bad = |v: &[f32]| !v.iter().all(|&v| is_valid(v));
    for body in bodies(island) {
        let b = &mut *body;
        for v in [&mut b.turn, &mut b.speed] {
            if bad(&v[..3]) {
                v[..3].fill(0.0);
            }
        }
        let (bad_pos, bad_turn) = (bad(&b.pos[..3]), bad(&b.q));
        if bad_pos {
            b.pos[..3].fill(0.0);
        }
        if bad_turn {
            b.set_turn([1.0, 0.0, 0.0, 0.0]);
        }
        if bad_pos || bad_turn {
            body_moved(body);
        }
    }
}

/// Which stepper of ODE an island gets
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stepper {
    /// None: it is part of another one.
    Rests,
    Exact,
    Quick,
}

/// Islands with fewer joints get the exact stepper, if they would like it or if they must have it. More would take it too
/// long, for its work grows with their square.
const EXACT_JOINTS: i32 = 30;
const FORCED_EXACT_JOINTS: i32 = 96;

impl Island {
    fn stepper(&self) -> Stepper {
        let joints = self.lists.joint_count;
        if !self.now(ACTIVE) {
            Stepper::Rests
        } else if (self.now(FORCE_EXACT) && joints < FORCED_EXACT_JOINTS) || (self.now(PREFER_EXACT) && joints < EXACT_JOINTS) {
            Stepper::Exact
        } else {
            Stepper::Quick
        }
    }

    /// Has it got bodies of others?
    pub(super) fn is_crowded(&self) -> bool {
        self.lists.body_count > self.own_bodies
    }

    /// How many more joints it may have
    pub(super) fn room(&self) -> i32 {
        const MOST: i32 = 1500;
        MOST - self.lists.joint_count
    }

    /// How many joints both together leave room for, if they may become one
    pub(super) fn room_with(&self, other: &Island) -> Option<i32> {
        const MOST_BODIES: i32 = 500;
        let room = self.room() - other.lists.joint_count;
        (room > 0 && self.lists.body_count + other.lists.body_count < MOST_BODIES).then_some(room)
    }
}

/// `CPHIsland::Step`
pub(super) unsafe fn step_island(island: *mut Island, step: f32) {
    let lists = addr_of_mut!((*island).lists);
    match (*island).stepper() {
        Stepper::Rests => {}
        Stepper::Exact => dWorldStep(lists, step),
        Stepper::Quick => dWorldQuickStep(lists, step),
    }
}

/// `CPHIsland::Enable`: wakes its bodies.
pub(super) unsafe fn wake_bodies(island: *mut Island) {
    if (*island).now(ACTIVE) {
        bodies(island).for_each(|body| (*body).flags &= !DISABLED);
    }
}

// ---- C interface: src/xrPhysics/PHIsland.h ----------------------------------------------------

/// # Safety
/// All functions here need valid pointers, and lists that are whole.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_init(island: *mut Island) {
    init(island);
}

/// # Safety
/// See [`xr_rs_ph_island_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_active(island: *mut Island) -> *mut Island {
    active(island)
}

/// # Safety
/// See [`xr_rs_ph_island_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_merge(island: *mut Island, other: *mut Island) {
    merge(island, other);
}

/// # Safety
/// See [`xr_rs_ph_island_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_unmerge(island: *mut Island) {
    unmerge(island);
}

/// # Safety
/// See [`xr_rs_ph_island_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_body(island: *mut Island, body: *mut Body, adds: bool) {
    if adds {
        add_body(island, body);
    } else {
        remove_body(island, body);
    }
}

/// # Safety
/// See [`xr_rs_ph_island_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_joint(island: *mut Island, joint: *mut Joint, adds: bool) {
    if adds {
        add_joint(island, joint);
    } else {
        remove_joint(island, joint);
    }
}

/// # Safety
/// See [`xr_rs_ph_island_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_connect(island: *mut Island, joint: *mut Joint) {
    connect_joint(island, joint);
}

/// That it would like the exact stepper, or must have it
///
/// # Safety
/// See [`xr_rs_ph_island_init`].
pub(crate) unsafe fn xr_rs_ph_island_exact(island: *mut Island, must: bool) {
    (*island).flags |= if must { FORCE_EXACT } else { PREFER_EXACT };
}

/// # Safety
/// See [`xr_rs_ph_island_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_step(island: *mut Island, step: f32) {
    step_island(island, step);
}

/// `CPHIsland::Repair`
///
/// # Safety
/// See [`xr_rs_ph_island_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_island_repair(island: *mut Island) {
    if (*island).now(ACTIVE) {
        repair(island);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn island(flags: u8, bodies: i32, joints: i32) -> Island {
        let mut island: Island = unsafe { std::mem::zeroed() };
        unsafe { init(&mut island) };
        island.flags |= flags;
        island.reset_flags();
        island.lists.body_count = bodies;
        island.lists.joint_count = joints;
        island
    }

    #[test]
    fn few_joints_are_stepped_exactly() {
        let stepper = |flags, joints| island(flags, 1, joints).stepper();
        assert_eq!(stepper(0, 1), Stepper::Quick);
        assert_eq!([stepper(PREFER_EXACT, 29), stepper(PREFER_EXACT, 30)], [Stepper::Exact, Stepper::Quick]);
        assert_eq!([stepper(FORCE_EXACT, 95), stepper(FORCE_EXACT, 96)], [Stepper::Exact, Stepper::Quick]);
    }

    #[test]
    fn islands_have_room() {
        let with = |bodies, joints| island(0, 200, 1000).room_with(&island(0, bodies, joints));
        assert_eq!(island(0, 1, 1000).room(), 500);
        assert_eq!([with(299, 499), with(299, 500), with(300, 499)], [Some(1), None, None]);
    }
}

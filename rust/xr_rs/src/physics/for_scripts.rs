//! Bodies of the physics as scripts hold them, whom [`crate::scripts::solid_bodies`] offers: each has one [`Held`] for all scripts, which
//! stays when an object gets a new body. Was in `src/xrPhysics/iphysics_scripted.h` and `src/xrGame/physics_*_scripted.*`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // As in `hands`

use super::hands::{self, jt, object, pt, sh, Joint, Part, Shell};
use super::joints::{self, *};
use super::objects::class;
use super::parts::{self, *};
use super::shells::*;
use super::{islands, numbers, the_world};
use crate::graphics::hands as models;
use crate::math::{Matrix, Vec3};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// What scripts have of a shell, a part, a joint or the world
#[repr(transparent)]
pub struct Held(*mut c_void);

/// Where something has what scripts have of it. That goes with it, unless somebody has taken it away.
#[repr(transparent)]
pub(super) struct Scripted(*mut Held);

impl Scripted {
    pub(super) const NONE: Scripted = Scripted(null_mut());

    pub(super) fn held(&mut self, of: *mut c_void) -> *mut Held {
        if self.0.is_null() {
            self.0 = Box::into_raw(Box::new(Held(of)));
        }
        self.0
    }
}

impl Drop for Scripted {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: nobody else has it.
            drop(unsafe { Box::from_raw(self.0) });
        }
    }
}

/// How a part or a joint is found
#[derive(Clone, Copy)]
pub(crate) enum By<'a> {
    BoneName(&'a CStr),
    Bone(u16),
    Order(u16),
}

/// What a joint has two of: about the world, or about one of its parts
#[derive(Clone, Copy)]
#[repr(i32)]
pub(crate) enum About {
    First = joints::FIRST,
    Second = joints::SECOND,
    World = joints::WHOLE,
}

/// Null for a shell that is not there
pub(crate) unsafe fn shell(s: Shell) -> *mut Held {
    if s.is_null() { null_mut() } else { sh(s).own().scripted.held(s) }
}

unsafe fn part(p: Part) -> *mut Held {
    if p.is_null() { null_mut() } else { pt(p).own().scripted.held(p) }
}

unsafe fn joint(j: Joint) -> *mut Held {
    if j.is_null() { null_mut() } else { jt(j).own().scripted.held(j) }
}

/// An object gets another body, and scripts are to have that one from now on: what they have of the old one, or null
pub(crate) unsafe fn let_go(old: Shell) -> *mut Held {
    core::mem::replace(&mut sh(old).own().scripted, Scripted::NONE).keep()
}

/// `new`: null if it did not get one
pub(crate) unsafe fn follow(it: *mut Held, new: Shell) {
    let it = Scripted(it);
    if !it.0.is_null() && !new.is_null() {
        (*it.0).0 = new;
        sh(new).own().scripted = it;
    }
}

impl Scripted {
    fn keep(self) -> *mut Held {
        core::mem::ManuallyDrop::new(self).0
    }
}

// ---- the world ----

/// Null without one
pub(crate) unsafe fn world() -> *mut Held {
    the_world::held()
}

pub(crate) fn gravity() -> f32 {
    unsafe { hands::gravity() }
}

pub(crate) unsafe fn set_gravity(gravity: f32) {
    super::world::xr_rs_ph_world_set_gravity(super::world::world(), gravity)
}

/// 0 without a world
pub(crate) unsafe fn steps_so_far() -> u64 {
    the_world::steps()
}

/// Seconds
pub(crate) fn step() -> f32 {
    numbers::springs().step
}

// ---- a shell ----

impl Held {
    /// The `CPhysicsShell` that a script holds
    pub(crate) fn shell(&self) -> Shell {
        self.0
    }

    fn sh(&self) -> &mut super::shells::Shell {
        // SAFETY of all here: scripts hold only what is there.
        unsafe { sh(self.0) }
    }

    fn pt(&self) -> &mut parts::Part {
        unsafe { pt(self.0) }
    }

    fn jt(&self) -> &mut GameJoint {
        unsafe { jt(self.0) }
    }

    unsafe fn bone(&self, name: &CStr) -> u16 {
        models::find(self.sh().own().model.cast(), name.as_ptr())
    }

    pub(crate) unsafe fn part(&self, by: By) -> *mut Held {
        part(match by {
            By::BoneName(name) => hands::part_of_bone(self.0, self.bone(name)),
            By::Bone(bone) => hands::part_of_bone(self.0, bone),
            By::Order(i) => hands::part(self.0, i),
        })
    }

    pub(crate) unsafe fn joint(&self, by: By) -> *mut Held {
        joint(match by {
            By::BoneName(name) => hands::joint_of_bone(self.0, self.bone(name)),
            By::Bone(bone) => hands::joint_of_bone(self.0, bone),
            By::Order(i) => (*self.sh().joints[i as usize]).face,
        })
    }

    pub(crate) fn part_count(&self) -> u16 {
        self.sh().parts.len() as u16
    }

    pub(crate) fn joint_count(&self) -> u16 {
        self.sh().joints.len() as u16
    }

    pub(crate) unsafe fn be_exact(&self) {
        islands::xr_rs_ph_island_exact(&raw mut (*object(self.0)).island, true)
    }

    pub(crate) unsafe fn block_breaking(&self, block: bool) {
        xr_rs_ph_shell_block_breaking(self.sh(), block)
    }

    pub(crate) unsafe fn is_breaking_blocked(&self) -> bool {
        xr_rs_ph_shell_breaking(self.sh()) & 2 != 0
    }

    /// Whether nothing moves it, and it goes through all that does not move, and through other frozen ones
    pub(crate) unsafe fn freeze(&self, freeze: bool) {
        const FROZEN: u32 = 1 << 12;
        for i in 0..self.part_count() {
            hands::fix(hands::part(self.0, i), freeze);
        }
        (*object(self.0)).set_class(class::NOT_LEVEL | FROZEN | FROZEN << 1, freeze);
    }

    pub(crate) unsafe fn set_scale(&self, scale: &Vec3) {
        hands::stretch(self.0, scale);
        hands::wake(self.0, true);
    }

    pub(crate) fn scale(&self) -> Vec3 {
        self.sh().scale
    }

    pub(crate) unsafe fn limit_speed(&self, speed: f32, turn: f32) {
        xr_rs_ph_shell_set(self.sh(), Setting::Limits, speed, turn)
    }
}

// ---- a part ----

impl Held {
    pub(crate) unsafe fn force_part(&self, force: &Vec3) {
        xr_rs_ph_part_push(self.pt(), push::FORCE, force)
    }

    pub(crate) unsafe fn turn_part(&self, torque: &Vec3) {
        xr_rs_ph_part_push(self.pt(), push::TORQUE, torque)
    }

    pub(crate) fn part_breaks(&self) -> bool {
        !self.pt().fractures.is_null()
    }

    pub(crate) fn part_mass(&self) -> f32 {
        self.pt().mass.mass
    }

    pub(crate) unsafe fn part_volume(&self) -> f32 {
        (*self.pt().shapes).volume
    }

    pub(crate) unsafe fn part_density(&self) -> f32 {
        self.part_mass() / self.part_volume()
    }

    pub(crate) unsafe fn part_speed(&self, turns: bool, to: *mut Vec3) {
        xr_rs_ph_part_speed(self.pt(), turns, to)
    }

    pub(crate) unsafe fn fix_part(&self, fix: bool) {
        hands::fix(self.0, fix)
    }

    pub(crate) fn is_part_fixed(&self) -> bool {
        self.pt().is(parts::flag::FIXED)
    }

    pub(crate) unsafe fn part_place(&self) -> Matrix {
        let mut place = Matrix::default();
        xr_rs_ph_part_pose(self.pt(), &mut place);
        place
    }
}

// ---- a joint ----

impl Held {
    pub(crate) fn bone_of_joint(&self) -> u16 {
        self.jt().bone
    }

    pub(crate) unsafe fn part_of_joint(&self, second: bool) -> *mut Held {
        part(if second { hands::second_part(self.0) } else { hands::first_part(self.0) })
    }

    pub(crate) fn axis_count(&self) -> u16 {
        self.jt().axis_count as u16
    }

    pub(crate) unsafe fn set_anchor(&self, about: About, x: f32, y: f32, z: f32) {
        xr_rs_ph_joint_hold(self.jt(), about as i32, x, y, z)
    }

    pub(crate) unsafe fn set_axis(&self, about: About, x: f32, y: f32, z: f32, axis: i32) {
        xr_rs_ph_joint_aim(self.jt(), about as i32, x, y, z, axis)
    }

    /// Without an axis for all of the joint
    pub(crate) unsafe fn set_springs(&self, spring: f32, damping: f32, axis: Option<i32>) {
        let world = numbers::springs();
        match axis {
            Some(axis) => xr_rs_ph_joint_axis_springs(self.jt(), spring, damping, axis, &world),
            None => xr_rs_ph_joint_springs(self.jt(), spring, damping, &world),
        }
    }

    pub(crate) unsafe fn set_limits(&self, low: f32, high: f32, axis: i32) {
        xr_rs_ph_joint_limits(self.jt(), low, high, axis)
    }

    pub(crate) unsafe fn limits(&self, axis: i32, low: &mut f32, high: &mut f32) {
        xr_rs_ph_joint_get_limits(self.jt(), axis, low, high)
    }

    pub(crate) unsafe fn drive(&self, force: f32, speed: f32, axis: i32) {
        hands::drive(self.0, axis, force, speed)
    }

    pub(crate) unsafe fn motor(&self, axis: i32, force: &mut f32, speed: &mut f32) {
        xr_rs_ph_joint_get_motor(self.jt(), axis, force, speed)
    }

    pub(crate) unsafe fn angle(&self, axis: i32) -> f32 {
        xr_rs_ph_joint_angle(self.jt(), axis)
    }

    pub(crate) unsafe fn axis(&self, axis: i32, to: *mut Vec3) {
        hands::axis(self.0, axis, to)
    }

    pub(crate) unsafe fn anchor(&self, to: *mut Vec3) {
        assert!(self.jt().kind != joints::SLIDER, "position of slider joint is undefinite");
        hands::anchor(self.0, to)
    }

    pub(crate) fn joint_breaks(&self) -> bool {
        self.jt().strength.is_some()
    }
}

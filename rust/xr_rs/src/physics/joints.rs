//! `CPHJoint` of `PHJoint.cpp`: a joint between two parts of an object, what it is set to, and ODE's joints that do it.
//! A sliding joint and one that is controlled around all three axes need a second joint of ODE, a motor.
//!
//! The C++ makes and deletes the `CPHJoint`, for the game holds pointers to it, and has a [`GameJoint`] in it.
//!
//! ODE ignores a lower limit above the upper one it has now, so keep the order of what is set, also where it looks
//! like a mistake.

#![allow(clippy::too_many_arguments)]

use super::fractures::JointStrength;
use super::geometry::GameShape;
use super::islands::{add_joint, remove_joint};
use super::ode::bodies::attach;
use super::ode::joints::*;
use super::ode::making::dJointDestroy;
use super::ode::objects::{Body, Joint};
use super::parts::{flag, Part};
use super::shells::Shell;
use crate::math::{Matrix, Vec3, PI};
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null_mut};

/// `CPHJoint::SPHAxis`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Axis {
    high: f32,
    low: f32,
    erp: f32,
    cfm: f32,
    /// What `direction` belongs to: see [`Frame`]
    frame: i32,
    force: f32,
    speed: f32,
    direction: Vec3,
}

/// `eVs`
pub(super) const FIRST: i32 = 0;
pub(super) const SECOND: i32 = 1;
pub(super) const WHOLE: i32 = 2;

/// `CPhysicsJoint::enumType`
pub(super) const BALL: i32 = 0;
pub(super) const HINGE: i32 = 1;
pub(super) const WHEEL: i32 = 2;
pub(super) const CONTROL: i32 = 3;
pub(super) const SLIDER: i32 = 4;

/// `XrRsPhJoint`: what a `CPHJoint` has
#[repr(C)]
pub struct GameJoint {
    /// `CPHJoint`
    pub(super) face: *mut c_void,
    pub(super) kind: i32,
    /// As scripts see it. A controlled joint has five, of which it uses three.
    pub(super) axis_count: i32,
    /// ODE's, as long as it is active
    joint: *mut Joint,
    /// The second one, or null
    motor: *mut Joint,
    erp: f32,
    cfm: f32,
    anchor: Vec3,
    /// What the anchor belongs to
    anchor_frame: i32,
    axes: [Axis; 5],
    pub(super) parts: [*mut Part; 2],
    /// `pFirstGeom`: the shape of the first part that the second one hangs on, if the first one can break. Else null
    pub(super) first_shape: *mut GameShape,
    pub(super) shell: *mut Shell,
    /// If it can break
    pub(super) strength: Option<Box<JointStrength>>,
    pub(super) bone: u16,
    /// `bActive`, which the game reads
    shows_active: *mut bool,
    /// Who wants to know when it is gone: this pointer to it becomes null. Or null
    pub(super) back: *mut *mut c_void,
}

const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GameJoint>() == 320 && offset_of!(GameJoint, axes) == 56 && offset_of!(GameJoint, bone) == 296);
};

/// `world_spring`, `world_damping`, `fixed_step`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Springs {
    pub(super) spring: f32,
    pub(super) damping: f32,
    pub(super) step: f32,
}

/// `hinge2_spring`, `hinge2_damping`
const WHEEL_SPRING: f32 = 20000.0;
const WHEEL_DAMPING: f32 = 1000.0;

/// ODE's parameters. Those of the second and third axis have 0x100 and 0x200 added.
const LOW: i32 = 0;
const HIGH: i32 = 1;
const SPEED: i32 = 2;
const FORCE: i32 = 3;
const LEAVING: i32 = 4;
const CFM: i32 = 6;
const STOP_ERP: i32 = 7;
const STOP_CFM: i32 = 8;
const SPRING_ERP: i32 = 9;
const SPRING_CFM: i32 = 10;
const NEXT: i32 = 0x100;

impl Springs {
    /// `ERP` and `CFM`
    fn numbers(&self, spring: f32, damping: f32) -> (f32, f32) {
        let s = self.step;
        ((s * spring) / ((s * spring) + damping), 1.0 / ((s * spring) + damping))
    }

    /// `SPRING` and `DAMPING`: the way back
    fn factors(&self, erp: f32, cfm: f32) -> (f32, f32) {
        (erp / cfm / self.step, (1.0 - erp) / cfm)
    }
}

/// `LimitAxisNum`: -1 stands for all axes.
fn axis_number(kind: i32, axis: i32) -> i32 {
    if axis < -1 {
        return -1;
    }
    match kind {
        BALL => -1,
        HINGE => 0,
        SLIDER | WHEEL => axis.min(1),
        CONTROL => axis.min(2),
        _ => axis,
    }
}

/// How many axes there are to set
fn count(kind: i32) -> usize {
    match kind {
        HINGE => 1,
        WHEEL | SLIDER => 2,
        CONTROL => 3,
        _ => 0,
    }
}

impl GameJoint {
    pub(super) fn is_active(&self) -> bool {
        !self.joint.is_null()
    }

    /// `axis`, or all if it is -1
    fn each(&mut self, axis: i32, change: impl Fn(&mut Axis)) {
        if axis == -1 {
            self.axes[..count(self.kind)].iter_mut().for_each(change);
        } else {
            change(&mut self.axes[axis as usize]);
        }
    }

    /// Sets a parameter of ODE's joint for one axis.
    unsafe fn set(&self, axis: usize, parameter: i32, value: f32) {
        let (own, motor) = (self.joint, self.motor);
        match self.kind {
            HINGE => (*own.cast::<Hinge>()).set_parameter(parameter, value),
            WHEEL => (*own.cast::<Wheel>()).set_parameter(parameter + axis as i32 * NEXT, value),
            SLIDER if axis == 0 => (*own.cast::<Slider>()).set_parameter(parameter, value),
            SLIDER => (*motor.cast::<AngularMotor>()).set_parameter(parameter, value),
            CONTROL => (*motor.cast::<AngularMotor>()).set_parameter(parameter + axis as i32 * NEXT, value),
            _ => {}
        }
    }

    /// `SetForceActive`, `SetVelocityActive`: one parameter of an axis or of all
    unsafe fn hand_on(&self, axis: i32, parameter: i32, of: impl Fn(&Axis) -> f32) {
        if axis == -1 {
            (0..count(self.kind)).for_each(|i| self.set(i, parameter, of(&self.axes[i])));
        }
        let axis = if self.kind == HINGE { 0 } else { axis.max(0) as usize };
        if axis < count(self.kind) {
            self.set(axis, parameter, of(&self.axes[axis]));
        }
    }

    unsafe fn hand_on_limits_of(&self, axis: usize) {
        let (low, high) = (self.axes[axis].low, self.axes[axis].high);
        self.set(axis, LOW, low);
        self.set(axis, HIGH, high);
    }

    /// `SetLimitsActive`. `axis` as the caller gave it, so it can be too high. Never
    /// for all axes: `SetLimits` ignores that.
    unsafe fn hand_on_limits(&self, axis: i32) {
        match (self.kind, axis) {
            (HINGE, _) | (WHEEL, 0..=1) => self.hand_on_limits_of(0),
            (SLIDER, 0..=1) | (CONTROL, 0..=2) => self.hand_on_limits_of(axis as usize),
            _ => {}
        }
    }

    /// How soft the limits of an axis are
    unsafe fn hand_on_springs_of(&self, axis: usize) {
        let (erp, cfm) = (self.axes[axis].erp, self.axes[axis].cfm);
        self.set(axis, STOP_ERP, erp);
        self.set(axis, STOP_CFM, cfm);
    }

    /// `SetLimitsSDfactorsActive`, `SetAxisSDfactorsActive`
    unsafe fn hand_on_springs(&self, axis: i32) {
        match (self.kind, axis) {
            (BALL, _) => {}
            (HINGE | WHEEL, _) => self.hand_on_springs_of(0),
            (_, -1) => (0..count(self.kind)).for_each(|i| self.hand_on_springs_of(i)),
            (SLIDER, 0) => {
                self.hand_on_springs_of(0);
                self.hand_on_springs_of(1);
            }
            _ => self.hand_on_springs_of(axis as usize),
        }
    }

    /// `SetJointSDfactorsActive`: how soft the joint itself is
    unsafe fn hand_on_softness(&self) {
        match self.kind {
            WHEEL => {
                self.set(0, SPRING_ERP, self.erp);
                self.set(0, SPRING_CFM, self.cfm);
            }
            CONTROL => (0..3).for_each(|i| self.set(i, CFM, self.cfm)),
            _ => self.set(0, CFM, self.cfm),
        }
    }

    /// `SetJointFudgefactorActive`
    unsafe fn set_leaving(&self, value: f32) {
        let axes = if self.kind == WHEEL { 1 } else { count(self.kind) };
        (0..axes).for_each(|i| self.set(i, LEAVING, value));
    }
}

// ---- setting up ------------------------------------------------------------------------------

/// Where a new joint goes
struct Place {
    /// Of the two parts and of the whole object
    frames: [Matrix; 3],
    /// Null for a part that is fixed to the world
    bodies: [*mut Body; 2],
}

/// Which way an axis points in the world, and its limits
struct Aimed {
    axis: Vec3,
    low: f32,
    high: f32,
}

/// `CalcAxis`: moves the range of an angle so that it holds 0, and stays between minus and plus half
/// a turn.
fn joint_limits(mut low: f32, mut high: f32) -> (f32, f32) {
    if low < -PI {
        high -= low + PI;
        low = -PI;
    }
    if low > 0.0 {
        high -= low;
        low = 0.0;
    }
    if high > PI {
        low -= high - PI;
        high = PI;
    }
    if high < 0.0 {
        low -= high;
        high = 0.0;
    }
    (low, high)
}

/// `dAMotorEuler`
const EULER: i32 = 1;

impl GameJoint {
    /// `CalcAxis`
    unsafe fn aim(&self, axis: usize, frames: &[Matrix; 3]) -> Aimed {
        let a = &self.axes[axis];
        let (low, high) = joint_limits(a.low, a.high);
        Aimed { axis: frames[a.frame as usize].transform_dir(a.direction), low, high }
    }

    unsafe fn set_range(&self, axis: usize, low: f32, high: f32) {
        self.set(axis, LOW, low);
        self.set(axis, HIGH, high);
    }

    unsafe fn set_motor(&self, axis: usize) {
        let (force, speed) = (self.axes[axis].force, self.axes[axis].speed);
        self.set(axis, FORCE, force);
        self.set(axis, SPEED, speed);
    }

    /// The motor, unless its force is below 0
    unsafe fn set_motor_if_any(&self, axis: usize) {
        #[allow(clippy::neg_cmp_op_on_partial_ord)] // for NaN
        if !(self.axes[axis].force < 0.0) {
            self.set_motor(axis);
        }
    }

    /// `CreateBall`, `CreateHinge`, `CreateHinge2`, `CreateFullControl`, `CreateSlider`, once ODE's joints are made
    unsafe fn set_up(&mut self, place: &Place) {
        let [one, two] = place.bodies;
        let at = place.frames[self.anchor_frame as usize].transform_tiny(self.anchor);
        attach(self.joint, one, two);
        // Without a first body ODE turns the joint round.
        let forward = |axis: Vec3| if one.is_null() { -axis } else { axis };
        match self.kind {
            BALL => dJointSetBallAnchor(self.joint.cast(), at.x, at.y, at.z),
            HINGE => {
                // An axis given in the first part's frame is turned the wrong way here.
                let [first, second, all] = place.frames;
                let to = self.aim(0, &[first.invert(), second, all]);
                let axis = forward(to.axis);
                dJointSetHingeAnchor(self.joint.cast(), at.x, at.y, at.z);
                dJointSetHingeAxis(self.joint.cast(), axis.x, axis.y, axis.z);
                self.set_range(0, to.low, to.high);
                if self.axes[0].force > 0.0 {
                    self.set_motor(0);
                }
                self.hand_on_springs_of(0);
                self.set(0, CFM, self.cfm);
            }
            WHEEL => {
                dJointSetHinge2Anchor(self.joint.cast(), at.x, at.y, at.z);
                for i in 0..2 {
                    let to = self.aim(i, &place.frames);
                    let axis = if i == 0 { forward(to.axis) } else { to.axis };
                    let set_axis = if i == 0 { dJointSetHinge2Axis1 } else { dJointSetHinge2Axis2 };
                    set_axis(self.joint.cast(), axis.x, axis.y, axis.z);
                    self.set_range(i, to.low, to.high);
                    self.set_motor_if_any(i);
                }
                self.hand_on_softness();
                self.hand_on_springs_of(0);
            }
            CONTROL => {
                dJointSetBallAnchor(self.joint.cast(), at.x, at.y, at.z);
                dJointSetAMotorMode(self.motor.cast(), EULER);
                attach(self.motor, one, two);
                for i in 0..3 {
                    let to = self.aim(i, &place.frames);
                    // ODE finds the second axis itself.
                    if i != 1 {
                        let axis = forward(to.axis);
                        dJointSetAMotorAxis(self.motor.cast(), i as i32, if i == 0 { 1 } else { 2 }, axis.x, axis.y, axis.z);
                    }
                    self.set_range(i, to.low, to.high);
                    self.set_motor_if_any(i);
                }
                self.hand_on_springs(-1);
                self.hand_on_softness();
            }
            _ => {
                if !one.is_null() || !two.is_null() {
                    let frame = if one.is_null() { SECOND } else { FIRST };
                    self.axes[0].frame = frame;
                    self.axes[1].frame = frame;
                }
                dJointSetAMotorMode(self.motor.cast(), EULER);
                attach(self.motor, one, two);
                let Vec3 { x, y, z } = self.aim(0, &place.frames).axis;
                dJointSetSliderAxis(self.joint.cast(), -x, -y, -z);
                // How far it slides is no angle.
                self.hand_on_limits_of(0);
                self.set_motor_if_any(0);
                self.hand_on_springs_of(0);

                let to = self.aim(1, &place.frames);
                let axis = forward(to.axis);
                dJointSetAMotorAxis(self.motor.cast(), 0, if one.is_null() { 2 } else { 1 }, axis.x, axis.y, axis.z);
                self.set_range(1, to.low, to.high);
                self.set_motor_if_any(1);
                self.hand_on_springs_of(1);
                self.set(1, CFM, self.cfm);
                self.set(0, CFM, self.cfm);
            }
        }
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_joint.h --------------------------------------------------
// What an active joint is set to, ODE's joints get at once.

/// A new joint of two parts. `erp`, `cfm`: `world_erp`, `world_cfm`
///
/// # Safety
/// All functions here need valid pointers.
pub(crate) unsafe fn xr_rs_ph_joint_init(
    j: *mut GameJoint,
    face: *mut c_void,
    shows_active: *mut bool,
    kind: i32,
    parts: &[*mut Part; 2],
    erp: f32,
    cfm: f32,
) {
    let along = |x, y, z| Axis {
        high: f32::INFINITY,
        low: f32::NEG_INFINITY,
        erp,
        cfm,
        frame: FIRST,
        force: 0.0,
        speed: 0.0,
        direction: Vec3::new(x, y, z),
    };
    let mut axes = [along(0.0, 0.0, 1.0); 5];
    if kind == WHEEL || kind == CONTROL {
        axes[1] = along(1.0, 0.0, 0.0);
    }
    if kind == CONTROL {
        // The cross product of the first axis and itself: zeros
        axes[2] = along(0.0, 0.0, 0.0);
    }
    let axis_count = if kind == CONTROL { 5 } else { count(kind) as i32 };
    j.write(GameJoint {
        face,
        kind,
        axis_count,
        joint: null_mut(),
        motor: null_mut(),
        erp,
        cfm,
        anchor: Vec3::ZERO,
        anchor_frame: FIRST,
        axes,
        parts: *parts,
        first_shape: null_mut(),
        shell: null_mut(),
        strength: None,
        bone: u16::MAX,
        shows_active,
        back: null_mut(),
    });
    *shows_active = false;
}

/// # Safety
/// See [`xr_rs_ph_joint_init`].
pub(crate) unsafe fn xr_rs_ph_joint_drop(j: *mut GameJoint) {
    if let Some(back) = (*j).back.as_mut() {
        *back = null_mut();
    }
    j.drop_in_place();
}

/// The body that ODE's joint gets: none for a part that is fixed to the world
unsafe fn body_of(part: *const Part) -> *mut Body {
    if (*part).is(flag::FIXED) {
        null_mut()
    } else {
        (*part).body
    }
}

impl GameJoint {
    fn own_joints(&self) -> impl Iterator<Item = *mut Joint> {
        [self.joint, self.motor].into_iter().filter(|joint| !joint.is_null())
    }

    /// `Create`: makes ODE's joints. They lead to this one.
    pub(super) unsafe fn make(&mut self) {
        if self.is_active() {
            return;
        }
        let [one, two] = self.parts;
        let whole = self.shell.as_ref().map_or(Matrix::IDENTITY, |shell| *shell.pose);
        let place = Place { frames: [(*one).pose_now(), (*two).pose_now(), whole], bodies: [body_of(one), body_of(two)] };
        let (world, group) = (null_mut(), null_mut());
        self.joint = match self.kind {
            HINGE => dJointCreateHinge(world, group).cast(),
            WHEEL => dJointCreateHinge2(world, group).cast(),
            SLIDER => dJointCreateSlider(world, group).cast(),
            _ => dJointCreateBall(world, group).cast(),
        };
        if self.kind == CONTROL || self.kind == SLIDER {
            self.motor = dJointCreateAMotor(world, group).cast();
        }
        self.set_up(&place);
        let own: *mut GameJoint = self;
        for joint in self.own_joints() {
            if let Some(strength) = &mut (*own).strength {
                dJointSetFeedback(joint, addr_of_mut!(strength.feedback));
            }
            dJointSetData(joint, own.cast());
        }
        *self.shows_active = true;
    }

    /// `RunSimulation`: into the island of its object
    pub(super) unsafe fn run(&self) {
        self.own_joints().for_each(|joint| add_joint((*self.shell).island(), joint));
    }

    /// `Deactivate`
    pub(super) unsafe fn end(&mut self) {
        for joint in self.own_joints() {
            if !(*joint).object.world.is_null() {
                remove_joint((*self.shell).island(), joint);
            }
        }
        self.own_joints().for_each(|joint| dJointDestroy(joint));
        (self.joint, self.motor) = (null_mut(), null_mut());
        *self.shows_active = false;
    }

    /// `SetShell`: an active joint goes from the island of one object to that of another.
    pub(super) unsafe fn belong_to(&mut self, shell: *mut Shell) {
        if self.is_active() && !self.shell.is_null() && self.shell != shell {
            for joint in self.own_joints() {
                remove_joint((*self.shell).island(), joint);
                add_joint((*shell).island(), joint);
            }
        }
        self.shell = shell;
    }

    /// `ReattachFirstElement`
    pub(super) unsafe fn hang_on(&mut self, first: *mut Part) {
        self.end();
        self.parts[0] = first;
        self.make();
        self.run();
    }
}

/// `Create`
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
pub(crate) unsafe fn xr_rs_ph_joint_create(j: &mut GameJoint) {
    j.make();
}

/// `RunSimulation`
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
pub(crate) unsafe fn xr_rs_ph_joint_run(j: &GameJoint) {
    j.run();
}

/// `Deactivate`
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
pub(crate) unsafe fn xr_rs_ph_joint_destroy(j: &mut GameJoint) {
    j.end();
}

/// `SetBreakable`. The first strength that it gets stays.
pub(crate) fn xr_rs_ph_joint_set_breakable(j: &mut GameJoint, force: f32) {
    j.strength.get_or_insert_with(|| Box::new(JointStrength::new(force)));
}

/// `SetAnchor` and the like
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_hold(j: &mut GameJoint, frame: i32, x: f32, y: f32, z: f32) {
    (j.anchor_frame, j.anchor) = (frame, Vec3::new(x, y, z));
}

/// `SetAxisDir` and the like
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
pub(crate) unsafe fn xr_rs_ph_joint_aim(j: &mut GameJoint, frame: i32, x: f32, y: f32, z: f32, axis: i32) {
    let number = axis_number(j.kind, axis);
    if number == -1 {
        return;
    }
    let a = &mut j.axes[number as usize];
    (a.frame, a.direction) = (frame, Vec3::new(x, y, z));
    // `SetAxisDirDynamic`: only a direction in the world is of use to ODE.
    if frame != WHOLE || !j.is_active() {
        return;
    }
    match (j.kind, axis) {
        (HINGE, _) => dJointSetHingeAxis(j.joint.cast(), x, y, z),
        (WHEEL, 0) => dJointSetHinge2Axis1(j.joint.cast(), x, y, z),
        (WHEEL, 1) => dJointSetHinge2Axis2(j.joint.cast(), x, y, z),
        // Not its direction, but its motor, which ODE has already
        (SLIDER, 0 | 1) => j.set(axis as usize, FORCE, j.axes[axis as usize].force),
        (CONTROL, 0..=2) => dJointSetAMotorAxis(j.motor.cast(), axis, 1, x, y, z),
        _ => {}
    }
}

/// `SetForce`, `SetVelocity`
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_motor(j: &mut GameJoint, is_speed: bool, value: f32, axis: i32) {
    let axis = axis_number(j.kind, axis);
    if j.kind == BALL {
        return;
    }
    if is_speed {
        j.each(axis, |a| a.speed = value);
    } else {
        j.each(axis, |a| a.force = value);
    }
    if j.is_active() {
        if is_speed {
            j.hand_on(axis, SPEED, |a| a.speed);
        } else {
            j.hand_on(axis, FORCE, |a| a.force);
        }
    }
}

/// `SetLimits`
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_limits(j: &mut GameJoint, low: f32, high: f32, axis: i32) {
    let number = axis_number(j.kind, axis);
    let [first, second] = j.parts;
    if number == -1 || first.is_null() || second.is_null() {
        return;
    }
    let a = &mut j.axes[number as usize];
    a.low = low;
    a.high = high;
    if j.is_active() {
        j.hand_on_limits(axis);
    }
}

/// `SetLoLimitDynamic`, `SetHiLimitDynamic`: only for ODE's joint
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_limit_now(j: &GameJoint, is_high: bool, axis: i32, value: f32) {
    if j.is_active() {
        let axis = if j.kind == HINGE || j.kind == WHEEL { 0 } else { axis as usize };
        j.set(axis, if is_high { HIGH } else { LOW }, value);
    }
}

/// `SetAxisSDfactors`: how soft the limits are
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_axis_springs(j: &mut GameJoint, spring: f32, damping: f32, axis: i32, world: &Springs) {
    let axis = axis_number(j.kind, axis);
    let (erp, cfm) = if j.kind == WHEEL { (1.0, 0.0) } else { world.numbers(world.spring * spring, world.damping * damping) };
    if j.kind != BALL {
        j.each(axis, |a| (a.erp, a.cfm) = (erp, cfm));
    }
    if j.is_active() {
        j.hand_on_springs(axis);
    }
}

/// `SetJointSDfactors`
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_springs(j: &mut GameJoint, spring: f32, damping: f32, world: &Springs) {
    let (all_spring, all_damping) = if j.kind == WHEEL { (WHEEL_SPRING, WHEEL_DAMPING) } else { (world.spring, world.damping) };
    (j.erp, j.cfm) = world.numbers(all_spring * spring, all_damping * damping);
    if j.is_active() {
        j.hand_on_softness();
    }
}

/// `GetJointSDfactors`, or with `of_joint` false `GetAxisSDfactors`. `out`: spring, damping
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_factors(j: &GameJoint, of_joint: bool, axis: i32, world: &Springs, out: &mut [f32; 2]) {
    let (erp, cfm) = if of_joint {
        (j.erp, j.cfm)
    } else {
        let Some(a) = j.axis_of(axis) else { return };
        (a.erp, a.cfm)
    };
    let (spring, damping) = world.factors(erp, cfm);
    *out = if of_joint && j.kind == WHEEL {
        [spring / WHEEL_SPRING, damping / WHEEL_DAMPING]
    } else {
        [spring / world.spring, damping / world.damping]
    };
}

/// `SetJointFudgefactorActive`: how much force a motor has when it leaves a limit
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_leaving(j: &GameJoint, value: f32) {
    if j.is_active() {
        j.set_leaving(value);
    }
}

// Questions. For an axis that there is not they change nothing.

impl GameJoint {
    fn axis_of(&self, axis: i32) -> Option<&Axis> {
        self.axes.get(usize::try_from(axis_number(self.kind, axis)).ok()?)
    }
}

/// `GetLimits`. If the first part is fixed to the world, ODE has turned the joint round.
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
pub(crate) unsafe fn xr_rs_ph_joint_get_limits(j: &GameJoint, axis: i32, low: &mut f32, high: &mut f32) {
    let Some(a) = j.axis_of(axis) else { return };
    (*low, *high) = if body_of(j.parts[0]).is_null() { (-a.high, -a.low) } else { (a.low, a.high) };
}

/// `GetMaxForceAndVelocity`
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
pub(crate) unsafe fn xr_rs_ph_joint_get_motor(j: &GameJoint, axis: i32, force: &mut f32, speed: &mut f32) {
    if let Some(a) = usize::try_from(axis).ok().and_then(|i| j.axes.get(i)) {
        (*force, *speed) = (a.force, a.speed);
    }
}

/// `GetAxisDirDynamic`: where it points in the world
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_axis_now(j: &GameJoint, axis: i32, out: &mut Vec3) {
    let mut to = [0.0; 3];
    match (j.kind, axis_number(j.kind, axis)) {
        _ if !j.is_active() => return,
        (HINGE, _) => dJointGetHingeAxis(j.joint.cast(), &mut to),
        (WHEEL, 0) => dJointGetHinge2Axis1(j.joint.cast(), &mut to),
        (WHEEL, _) => dJointGetHinge2Axis2(j.joint.cast(), &mut to),
        (SLIDER, _) => dJointGetSliderAxis(j.joint.cast(), &mut to),
        (CONTROL, number) => dJointGetAMotorAxis(j.motor.cast(), number, &mut to),
        _ => return,
    }
    *out = Vec3::new(to[0], to[1], to[2]);
}

/// `GetAnchorDynamic`. A slider has none.
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
pub(crate) unsafe fn xr_rs_ph_joint_anchor_now(j: &GameJoint, out: &mut Vec3) {
    let mut to = [0.0; 3];
    match j.kind {
        _ if !j.is_active() => return,
        SLIDER => return,
        // A wheel begins with the same anchors.
        HINGE | WHEEL => dJointGetHingeAnchor(j.joint.cast(), &mut to),
        _ => dJointGetBallAnchor(j.joint.cast(), &mut to),
    }
    *out = Vec3::new(to[0], to[1], to[2]);
}

/// `GetAxisAngle`. How far it has slid for the first axis of a slider. Infinite if there is no such angle.
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_angle(j: &GameJoint, axis: i32) -> f32 {
    match (j.kind, axis) {
        _ if !j.is_active() => f32::INFINITY,
        (HINGE, _) => dJointGetHingeAngle(j.joint.cast()),
        (WHEEL, _) => dJointGetHinge2Angle1(j.joint.cast()),
        (CONTROL, _) => dJointGetAMotorAngle(j.motor.cast(), axis),
        (SLIDER, 0) => dJointGetSliderPosition(j.joint.cast()),
        (SLIDER, 1) => dJointGetAMotorAngle(j.motor.cast(), 0),
        _ => f32::INFINITY,
    }
}

/// `GetAxisAngleRate`
///
/// # Safety
/// See [`xr_rs_ph_joint_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_joint_angle_rate(j: &GameJoint, axis: i32) -> f32 {
    match (j.kind, axis) {
        _ if !j.is_active() => 0.0,
        (HINGE, _) => dJointGetHingeAngleRate(j.joint.cast()),
        (WHEEL, 0) => dJointGetHinge2Angle1Rate(j.joint.cast()),
        (WHEEL, _) => dJointGetHinge2Angle2Rate(j.joint.cast()),
        (CONTROL, _) => dJointGetAMotorAngleRate(j.motor.cast(), axis),
        (SLIDER, 0) => dJointGetSliderPositionRate(j.joint.cast()),
        (SLIDER, 1) => dJointGetAMotorAngleRate(j.motor.cast(), 0),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_hold_zero() {
        assert_eq!(joint_limits(1.0, 2.0), (0.0, 1.0));
        assert_eq!(joint_limits(-2.0, -1.0), (-1.0, 0.0));
        assert_eq!(joint_limits(-1.0, 1.0), (-1.0, 1.0));
    }
}

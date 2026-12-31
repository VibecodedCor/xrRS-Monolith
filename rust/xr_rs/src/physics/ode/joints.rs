// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `joint.cpp`: what each kind of joint wants of its bodies, as rows for the solver, and how it is set up
//! and measured.
//!
//! Not here: the universal joint, functions that only add a torque, and questions that the game never asks.

use super::super::breaking::{transform, Matrix3};
use super::super::maths::ode_normalize;
use super::making::{create, Group};
use super::objects::{world as numbers, Body, Feedback, Joint, Kind, Known, Rows, Sizes, World, WorldLists};
use super::odemath::plane_space;
use super::rotation::{multiply1, multiply2, multiply3, Quaternion};
use super::spaces::Geom;
use super::step::{array, vector};
use crate::math::{crt, Vec3};
use std::f32::consts::PI;
use std::ffi::c_void;
use std::ptr::addr_of_mut;

const INFINITY: f32 = f32::INFINITY;

// ---- the bodies of a joint ---------------------------------------------------------------
// Bodies are only read and written a field at a time here: both ends of a joint, and the caller, can have the
// same one.

/// `dMULTIPLY0_331` with the body's matrix: from its own directions to those of the world
unsafe fn outward(b: *const Body, v: &[f32; 4]) -> Vec3 {
    transform(&(*b).r, vector(v))
}

/// `dMULTIPLY1_331`: the other way round
unsafe fn inward(b: *const Body, v: Vec3) -> Vec3 {
    let r: &Matrix3 = &(*b).r;
    let one = |i: usize| r[i] * v.x + r[i + 4] * v.y + r[i + 8] * v.z;
    Vec3::new(one(0), one(1), one(2))
}

unsafe fn place(b: *const Body) -> Vec3 {
    vector(&(*b).pos)
}

unsafe fn quaternion(b: *const Body) -> Quaternion {
    (*b).q
}

/// `dBodyAddForce`, `dBodyAddTorque`
unsafe fn push(b: *mut Body, by: Vec3) {
    for (to, by) in (&mut (*b).force).iter_mut().zip(array(by)) {
        *to += by;
    }
}
unsafe fn twist(b: *mut Body, by: Vec3) {
    for (to, by) in (&mut (*b).torque).iter_mut().zip(array(by)) {
        *to += by;
    }
}

/// The two bodies of a joint. A joint with nothing on its second end is fixed to the world. One that was attached the
/// other way round has the only body in front, too, and `REVERSE` set.
#[derive(Clone, Copy)]
struct Ends {
    one: *mut Body,
    two: Option<*mut Body>,
}

/// `dJOINT_REVERSE`: the bodies were given as none and one.
pub(super) const REVERSE: i32 = 2;
/// `dJOINT_TWOBODIES`: the joint needs both bodies. Nothing asks for this flag.
const TWO_BODIES: i32 = 4;

/// `None` if the joint is not attached
unsafe fn attached(j: *const Joint) -> Option<Ends> {
    let [a, b] = &(*j).node;
    let some = |b: *mut Body| (!b.is_null()).then_some(b);
    Some(Ends { one: some(a.body)?, two: some(b.body) })
}

unsafe fn ends(j: *const Joint) -> Ends {
    attached(j).expect("a joint in a step has a body")
}

impl Ends {
    /// Something that is kept in the directions of the second body, or of the world
    unsafe fn outward_of_two(self, v: &[f32; 4]) -> Vec3 {
        self.two.map_or(vector(v), |two| outward(two, v))
    }
    /// The turn of the second body against the first one
    unsafe fn turn_between(self) -> Quaternion {
        let q1 = quaternion(self.one);
        match self.two {
            Some(two) => multiply1(&q1, &quaternion(two)),
            None => [q1[0], -q1[1], -q1[2], -q1[3]],
        }
    }
    /// How far the turn is from `at_start`
    unsafe fn turned_since(self, at_start: &Quaternion) -> Quaternion {
        let q1 = quaternion(self.one);
        match self.two {
            Some(two) => multiply2(&multiply1(&q1, &quaternion(two)), at_start),
            None => multiply3(&q1, at_start),
        }
    }
}

// ---- writing rows ------------------------------------------------------------------------

impl Rows {
    unsafe fn write(&self, to: *mut f32, row: usize, v: Vec3) {
        *to.add(row * self.skip as usize).cast::<[f32; 3]>() = array(v);
    }
    unsafe fn write_one(&self, to: *mut f32, row: usize, column: usize, value: f32) {
        *to.add(row * self.skip as usize + column) = value;
    }
    /// Three rows that are the directions of the world. The zeros in them are not written, because the joint before
    /// may have left something there: see [`super::step::SPARE_ROW`].
    unsafe fn axes(&self, to: *mut f32, first: usize, one: f32) {
        for i in 0..3 {
            self.write_one(to, first + i, i, one);
        }
    }
    /// `dCROSSMAT` with `+`, `-`: three rows, the matrix that makes `a x b` of `b`. Without its zeros, too
    unsafe fn cross(&self, to: *mut f32, a: Vec3) {
        self.write_one(to, 0, 1, -a.z);
        self.write_one(to, 0, 2, a.y);
        self.write_one(to, 1, 0, a.z);
        self.write_one(to, 1, 2, -a.x);
        self.write_one(to, 2, 0, -a.y);
        self.write_one(to, 2, 1, a.x);
    }
    unsafe fn linear1(&self, row: usize, v: Vec3) {
        self.write(self.linear1, row, v);
    }
    unsafe fn angular1(&self, row: usize, v: Vec3) {
        self.write(self.angular1, row, v);
    }
    unsafe fn linear2(&self, row: usize, v: Vec3) {
        self.write(self.linear2, row, v);
    }
    unsafe fn angular2(&self, row: usize, v: Vec3) {
        self.write(self.angular2, row, v);
    }
    /// The speed that the joint wants along a row
    unsafe fn aim(&self, row: usize, speed: f32) {
        *self.c.add(row) = speed;
    }
    unsafe fn limits(&self, row: usize, low: f32, high: f32) {
        *self.low.add(row) = low;
        *self.high.add(row) = high;
    }
    unsafe fn soften(&self, row: usize, cfm: f32) {
        *self.cfm.add(row) = cfm;
    }
    /// How much of an error is taken away, per second
    fn correction(&self) -> f32 {
        self.steps_per_second * self.erp
    }
}


/// `setBall`: a point of the first body stays on one of the second body. Three rows
unsafe fn ball(e: Ends, to: &Rows, anchor1: &[f32; 4], anchor2: &[f32; 4]) {
    let a1 = outward(e.one, anchor1);
    let a2 = e.outward_of_two(anchor2);
    to.axes(to.linear1, 0, 1.0);
    to.cross(to.angular1, -a1);
    let mut error = a2;
    if let Some(two) = e.two {
        to.axes(to.linear2, 0, -1.0);
        to.cross(to.angular2, a2);
        error = a2 + place(two);
    }
    let error = error - a1 - place(e.one);
    let k = to.correction();
    for (row, error) in array(error).into_iter().enumerate() {
        to.aim(row, k * error);
    }
}

/// `setBall2`: the same with the first row along `axis`, where `erp` counts
unsafe fn ball_along(e: Ends, to: &Rows, anchor1: &[f32; 4], anchor2: &[f32; 4], axis: Vec3, erp: f32) {
    let (p, q) = plane_space(axis);
    let axes = [axis, p, q];
    let a1 = outward(e.one, anchor1);
    let mut a2 = e.outward_of_two(anchor2);
    for (row, axis) in axes.into_iter().enumerate() {
        to.linear1(row, axis);
        to.angular1(row, a1.cross(axis));
        if e.two.is_some() {
            to.linear2(row, -axis);
            to.angular2(row, -a2.cross(axis));
        }
    }
    let a1 = a1 + place(e.one);
    if let Some(two) = e.two {
        a2 += place(two);
    }
    let along = to.steps_per_second * erp;
    let k = to.correction();
    for (row, (axis, k)) in axes.into_iter().zip([along, k, k]).enumerate() {
        to.aim(row, k * (axis.dot(a2) - axis.dot(a1)));
    }
}

/// `setFixedOrientation`: the bodies keep their turn against each other. Three rows from `first`
unsafe fn fixed_turn(e: Ends, to: &Rows, at_start: &Quaternion, first: usize) {
    to.axes(to.angular1, first, 1.0);
    if e.two.is_some() {
        to.axes(to.angular2, first, -1.0);
    }
    // q and -q are the same turn: the short way.
    let [w, x, y, z] = e.turned_since(at_start);
    let error = if w < 0.0 { [-x, -y, -z, 0.0] } else { [x, y, z, 0.0] };
    let error = outward(e.one, &error);
    let k = to.correction();
    for (i, error) in array(error).into_iter().enumerate() {
        to.aim(first + i, 2.0 * k * error);
    }
}

// ---- a limit and a motor for one axis ------------------------------------------------------

/// `dxJointLimitMotor`
#[repr(C)]
pub struct Motor {
    speed: f32,
    /// The motor's greatest force. 0: no motor
    force: f32,
    low: f32,
    high: f32,
    /// `fudge_factor`: part of the force that a motor has when it leaves a limit
    leaving: f32,
    cfm: f32,
    stop_erp: f32,
    stop_cfm: f32,
    bounce: f32,
    /// 0 between the limits, 1 at the lower one, 2 at the upper one. Found when the joint tells its size.
    at: i32,
    /// How far beyond the limit
    beyond: f32,
}

const AT_LOW: i32 = 1;
const AT_HIGH: i32 = 2;

impl Motor {
    /// `set`: the parameter numbers of `common.h`. Ones that make no sense change nothing.
    fn set(&mut self, parameter: i32, value: f32) {
        match parameter {
            0 if value <= self.high => self.low = value,
            1 if value >= self.low => self.high = value,
            2 => self.speed = value,
            3 if value >= 0.0 => self.force = value,
            4 if (0.0..=1.0).contains(&value) => self.leaving = value,
            5 => self.bounce = value,
            6 => self.cfm = value,
            7 => self.stop_erp = value,
            8 => self.stop_cfm = value,
            _ => {}
        }
    }

    /// `testRotationalLimit`: is it at a limit?
    fn test(&mut self, at: f32) -> bool {
        if at <= self.low {
            self.at = AT_LOW;
            self.beyond = at - self.low;
        } else if at >= self.high {
            self.at = AT_HIGH;
            self.beyond = at - self.high;
        } else {
            self.at = 0;
        }
        self.at != 0
    }

    /// Is there a limit within one turn?
    fn limits_angle(&self) -> bool {
        (self.low >= -PI || self.high <= PI) && self.low <= self.high
    }

    /// `addLimot`: a row for the motor or the limit, if there is one. Says whether. `rotational`: around the axis, not
    /// along it
    unsafe fn add(&self, e: Ends, to: &Rows, row: usize, axis: Vec3, rotational: bool) -> bool {
        let mut powered = self.force > 0.0;
        if !powered && self.at == 0 {
            return false;
        }
        if rotational {
            to.angular1(row, axis);
        } else {
            to.linear1(row, axis);
        }
        // Forces along an axis act halfway between the bodies, so that they do not turn them.
        let mut lever = Vec3::splat(0.0);
        if let Some(two) = e.two {
            if rotational {
                to.angular2(row, -axis);
            } else {
                to.linear2(row, -axis);
                lever = ((place(two) - place(e.one)) * 0.5).cross(axis);
                to.angular1(row, lever);
                to.angular2(row, lever);
            }
        }

        let locked = self.low == self.high;
        if self.at != 0 && locked {
            powered = false;
        }
        if powered {
            to.soften(row, self.cfm);
            if self.at == 0 {
                to.aim(row, self.speed);
                to.limits(row, -self.force, self.force);
            } else {
                // A motor at a limit would need two rows. Instead its force is applied right away.
                let mut force = self.force;
                if self.speed > 0.0 {
                    force = -force;
                }
                if (self.at == AT_LOW && self.speed > 0.0) || (self.at == AT_HIGH && self.speed < 0.0) {
                    force *= self.leaving;
                }
                let act = if rotational { twist } else { push };
                act(e.one, axis * -force);
                if let Some(two) = e.two {
                    act(two, axis * force);
                    if !rotational {
                        twist(e.one, lever * -force);
                        twist(two, lever * -force);
                    }
                }
            }
        }
        if self.at != 0 {
            let k = to.steps_per_second * self.stop_erp;
            let mut aim = -k * self.beyond;
            to.soften(row, self.stop_cfm);
            if locked {
                to.limits(row, -INFINITY, INFINITY);
            } else {
                let low = self.at == AT_LOW;
                if low {
                    to.limits(row, 0.0, INFINITY);
                } else {
                    to.limits(row, -INFINITY, 0.0);
                }
                if self.bounce > 0.0 {
                    let speed_of = |b: *const Body| {
                        let speed = if rotational { vector(&(*b).turn) } else { vector(&(*b).speed) };
                        speed.dot(axis)
                    };
                    let mut speed = speed_of(e.one);
                    if let Some(two) = e.two {
                        speed -= speed_of(two);
                    }
                    let back = -self.bounce * speed;
                    if (low && speed < 0.0 && back > aim) || (!low && speed > 0.0 && back < aim) {
                        aim = back;
                    }
                }
            }
            to.aim(row, aim);
        }
        true
    }
}

// ---- the kinds of joints -------------------------------------------------------------------

/// `dxJointBall`
#[repr(C)]
pub struct Ball {
    joint: Joint,
    anchor1: [f32; 4],
    anchor2: [f32; 4],
}

/// `dxJointHinge`
#[repr(C)]
pub struct Hinge {
    joint: Joint,
    anchor1: [f32; 4],
    anchor2: [f32; 4],
    axis1: [f32; 4],
    axis2: [f32; 4],
    turn: Quaternion,
    motor: Motor,
}

/// `dxJointSlider`
#[repr(C)]
pub struct Slider {
    joint: Joint,
    axis1: [f32; 4],
    turn: Quaternion,
    offset: [f32; 4],
    motor: Motor,
}

/// `dxJointHinge2`: a wheel. It turns around the second axis, and the first one is for steering and springs.
#[repr(C)]
pub struct Wheel {
    joint: Joint,
    anchor1: [f32; 4],
    anchor2: [f32; 4],
    axis1: [f32; 4],
    axis2: [f32; 4],
    /// Of the angle that the axes should have
    cos: f32,
    sin: f32,
    /// What the steering angle is measured against
    v1: [f32; 4],
    v2: [f32; 4],
    motor1: Motor,
    motor2: Motor,
    spring_erp: f32,
    spring_cfm: f32,
}

/// `dxJointFixed`
#[repr(C)]
pub struct Fixed {
    joint: Joint,
    turn: Quaternion,
    offset: [f32; 4],
}

/// `dxJointAMotor`
#[repr(C)]
pub struct AngularMotor {
    joint: Joint,
    count: i32,
    mode: i32,
    /// What each axis turns with: 0 the world, 1 or 2 a body
    relative: [i32; 3],
    axis: [[f32; 4]; 3],
    motor: [Motor; 3],
    angle: [f32; 3],
    reference1: [f32; 4],
    reference2: [f32; 4],
}

/// `dxJointContact`, with `dContact` in it
#[repr(C)]
pub struct Contact {
    joint: Joint,
    rows: i32,
    _gap1: i32,
    surface: Surface,
    _gap2: i32,
    pos: [f32; 4],
    normal: [f32; 4],
    depth: f32,
    shapes: [*const u8; 2],
    direction: [f32; 4],
}

/// Where a contact is, and its two shapes
///
/// # Safety
/// The joint must be a contact.
pub unsafe fn contact_of(joint: *const Joint) -> (Vec3, [*mut Geom; 2]) {
    let contact = &*joint.cast::<Contact>();
    let [x, y, z, _] = contact.pos;
    (Vec3::new(x, y, z), contact.shapes.map(|shape| shape.cast_mut().cast()))
}

/// `dSurfaceParameters`
#[repr(C)]
struct Surface {
    mode: i32,
    friction: f32,
    friction2: f32,
    bounce: f32,
    bounce_speed: f32,
    soft_erp: f32,
    soft_cfm: f32,
    motion: [f32; 2],
    slip: [f32; 2],
}

/// The C++ (`joint.h`) has the same list.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<Motor>() == 44 && offset_of!(Motor, at) == 36);
    assert!(offset_of!(Ball, anchor1) == 136);
    assert!(offset_of!(Hinge, anchor1) == 136 && offset_of!(Hinge, turn) == 200 && offset_of!(Hinge, motor) == 216);
    assert!(offset_of!(Slider, axis1) == 136 && offset_of!(Slider, motor) == 184);
    assert!(offset_of!(Wheel, anchor1) == 136 && offset_of!(Wheel, cos) == 200 && offset_of!(Wheel, v1) == 208);
    assert!(offset_of!(Wheel, motor1) == 240 && offset_of!(Wheel, spring_erp) == 328);
    assert!(offset_of!(Fixed, turn) == 136 && offset_of!(Fixed, offset) == 152);
    assert!(offset_of!(AngularMotor, count) == 136 && offset_of!(AngularMotor, axis) == 156 && offset_of!(AngularMotor, motor) == 204);
    assert!(offset_of!(AngularMotor, angle) == 336 && offset_of!(AngularMotor, reference2) == 364);
    assert!(offset_of!(Contact, rows) == 136 && offset_of!(Contact, surface) == 144 && offset_of!(Surface, slip) == 36);
    assert!(offset_of!(Contact, pos) == 192 && offset_of!(Contact, depth) == 224 && offset_of!(Contact, direction) == 248);
};

/// `dContact...`: which numbers of a surface count
const FRICTION2: i32 = 0x1;
const DIRECTION: i32 = 0x2;
const BOUNCE: i32 = 0x4;
const SOFT_ERP: i32 = 0x8;
const SOFT_CFM: i32 = 0x10;
const MOTION: [i32; 2] = [0x20, 0x40];
const SLIP: [i32; 2] = [0x80, 0x100];
/// The friction is limited by the force of the contact.
const BY_FORCE: [i32; 2] = [0x1000, 0x2000];

const SPECIAL_CONTACT_FORCE: f32 = 1.0e5;

/// `getInfo1`: how many rows a joint has now. Finds out which limits it is at.
///
/// # Safety
/// The joint must be valid and attached.
pub unsafe fn sizes(joint: *mut Joint) -> Sizes {
    let all = |rows| Sizes { rows, free: rows };
    match (*(*joint).kind).known {
        Known::Contact | Known::SpecialContact => (*joint.cast::<Contact>()).sizes(),
        Known::Ball => all(3),
        Known::Hinge => (*joint.cast::<Hinge>()).sizes(),
        Known::Slider => (*joint.cast::<Slider>()).sizes(),
        Known::Wheel => (*joint.cast::<Wheel>()).sizes(),
        Known::Fixed => all(6),
        Known::AngularMotor => (*joint.cast::<AngularMotor>()).sizes(),
    }
}

/// `getInfo2`: the rows. A motor at a limit also pushes its bodies.
///
/// # Safety
/// The joint must be valid and attached, and `to` have room for the rows that [`sizes`] said.
pub unsafe fn rows(world: &World, joint: *mut Joint, to: &mut Rows) {
    match (*(*joint).kind).known {
        Known::Contact => (*joint.cast::<Contact>()).rows(world, to),
        Known::SpecialContact => {
            (*joint.cast::<Contact>()).rows(world, to);
            *to.high = SPECIAL_CONTACT_FORCE;
        }
        Known::Ball => {
            let j = &*joint.cast::<Ball>();
            ball(ends(joint), to, &j.anchor1, &j.anchor2);
        }
        Known::Hinge => (*joint.cast::<Hinge>()).rows(to),
        Known::Slider => (*joint.cast::<Slider>()).rows(to),
        Known::Wheel => (*joint.cast::<Wheel>()).rows(to),
        Known::Fixed => (*joint.cast::<Fixed>()).rows(to),
        Known::AngularMotor => (*joint.cast::<AngularMotor>()).rows(to),
    }
}

/// `getHingeAngle`: how far a hinge has turned since its axis was set, from -pi to pi
unsafe fn hinge_angle(e: Ends, axis: &[f32; 4], at_start: &Quaternion) -> f32 {
    let q = e.turned_since(at_start);
    let v = vector(&q[1..]);
    let cos = q[0];
    let sin = v.square_magnitude().sqrt();
    // q and -q are the same turn: the one along the axis.
    let mut angle = if v.dot(vector(axis)) >= 0.0 { 2.0 * crt::atan2f(sin, cos) } else { 2.0 * crt::atan2f(sin, -cos) };
    if angle > PI {
        angle -= 2.0 * PI;
    }
    -angle
}

impl Hinge {
    /// `hingeGetInfo1`
    unsafe fn sizes(&mut self) -> Sizes {
        let mut rows = if self.motor.force > 0.0 { 6 } else { 5 };
        if self.motor.limits_angle() {
            let angle = hinge_angle(ends(&self.joint), &self.axis1, &self.turn);
            if self.motor.test(angle) {
                rows = 6;
            }
        }
        Sizes { rows, free: 5 }
    }

    /// `hingeGetInfo2`
    unsafe fn rows(&self, to: &Rows) {
        let e = ends(&self.joint);
        ball(e, to, &self.anchor1, &self.anchor2);
        // Both bodies turn alike across the axis.
        let axis = outward(e.one, &self.axis1);
        let (p, q) = plane_space(axis);
        let error = axis.cross(e.outward_of_two(&self.axis2));
        let k = to.correction();
        for (row, across) in [(3, p), (4, q)] {
            to.angular1(row, across);
            if e.two.is_some() {
                to.angular2(row, -across);
            }
            to.aim(row, k * error.dot(across));
        }
        self.motor.add(e, to, 5, axis, true);
    }
}

impl Slider {
    /// `dJointGetSliderPosition`
    unsafe fn position(&self) -> f32 {
        let e = ends(&self.joint);
        let axis = outward(e.one, &self.axis1);
        let at = place(e.one) - e.outward_of_two(&self.offset);
        axis.dot(e.two.map_or(at, |two| at - place(two)))
    }

    /// `sliderGetInfo1`
    unsafe fn sizes(&mut self) -> Sizes {
        let mut rows = if self.motor.force > 0.0 { 6 } else { 5 };
        self.motor.at = 0;
        if (self.motor.low > -INFINITY || self.motor.high < INFINITY) && self.motor.low <= self.motor.high {
            let position = self.position();
            if self.motor.test(position) {
                rows = 6;
            }
        }
        Sizes { rows, free: 5 }
    }

    /// `sliderGetInfo2`
    unsafe fn rows(&self, to: &Rows) {
        let e = ends(&self.joint);
        fixed_turn(e, to, &self.turn, 0);
        // No sliding across the axis
        let axis = outward(e.one, &self.axis1);
        let (p, q) = plane_space(axis);
        let k = to.correction();
        let between = e.two.map(|two| place(two) - place(e.one));
        let offset = e.outward_of_two(&self.offset);
        let error = between.map_or_else(|| offset - place(e.one), |c| c + offset);
        for (row, across) in [(3, p), (4, q)] {
            if let Some(c) = between {
                to.angular2(row, c.cross(across) * 0.5);
                to.linear2(row, -across);
            }
            to.linear1(row, across);
            to.aim(row, k * across.dot(error));
        }
        self.motor.add(e, to, 5, axis, false);
    }
}

impl Contact {
    /// `contactGetInfo1`
    fn sizes(&mut self) -> Sizes {
        let s = &mut self.surface;
        let (mut rows, mut free) = (1, 0);
        if s.friction < 0.0 {
            s.friction = 0.0;
        }
        if s.mode & FRICTION2 != 0 {
            if s.friction2 < 0.0 {
                s.friction2 = 0.0;
            }
            for friction in [s.friction, s.friction2] {
                rows += i32::from(friction > 0.0);
                free += i32::from(friction == INFINITY);
            }
        } else {
            rows += if s.friction > 0.0 { 2 } else { 0 };
            free += if s.friction == INFINITY { 2 } else { 0 };
        }
        self.rows = rows;
        Sizes { rows, free }
    }

    /// `contactGetInfo2`
    unsafe fn rows(&self, world: &World, to: &Rows) {
        let e = ends(&self.joint);
        let s = &self.surface;
        let mut normal = vector(&self.normal);
        if self.joint.flags & REVERSE != 0 {
            normal = -normal;
        }
        let pos = vector(&self.pos);
        let c1 = pos - place(e.one);
        let c2 = e.two.map(|two| pos - place(two));
        let write = |row, axis: Vec3| {
            to.linear1(row, axis);
            to.angular1(row, c1.cross(axis));
            if let Some(c2) = c2 {
                to.linear2(row, -axis);
                to.angular2(row, -c2.cross(axis));
            }
        };

        // Apart along the normal, but not too fast
        write(0, normal);
        let erp = if s.mode & SOFT_ERP != 0 { s.soft_erp } else { to.erp };
        let k = to.steps_per_second * erp;
        let mut depth = self.depth - world.contact_depth;
        if depth < 0.0 {
            depth = 0.0;
        }
        let mut aim = if k * depth > world.contact_speed { world.contact_speed } else { k * depth };
        if s.mode & SOFT_CFM != 0 {
            to.soften(0, s.soft_cfm);
        }
        if s.mode & BOUNCE != 0 {
            let leaving = |b: *const Body, linear: Vec3, angular: Vec3| linear.dot(vector(&(*b).speed)) + angular.dot(vector(&(*b).turn));
            let mut outgoing = leaving(e.one, normal, c1.cross(normal));
            if let (Some(two), Some(c2)) = (e.two, c2) {
                outgoing += leaving(two, -normal, -c2.cross(normal));
            }
            if s.bounce_speed >= 0.0 && -outgoing > s.bounce_speed {
                let back = -s.bounce * outgoing;
                if back > aim {
                    aim = back;
                }
            }
        }
        to.aim(0, aim);
        to.limits(0, 0.0, INFINITY);
        if self.rows < 2 {
            return;
        }

        // Friction in one or two directions
        let across = if s.mode & DIRECTION != 0 {
            let first = vector(&self.direction);
            [first, normal.cross(first)]
        } else {
            plane_space(normal).into()
        };
        let friction = [s.friction, if s.mode & FRICTION2 != 0 { s.friction2 } else { s.friction }];
        for i in 0..self.rows as usize - 1 {
            let row = i + 1;
            write(row, across[i]);
            if s.mode & MOTION[i] != 0 {
                to.aim(row, s.motion[i]);
            }
            to.limits(row, -friction[i], friction[i]);
            if s.mode & BY_FORCE[i] != 0 {
                *to.limited_by.add(row) = 0;
            }
            if s.mode & SLIP[i] != 0 {
                to.soften(row, s.slip[i]);
            }
        }
    }
}

impl Wheel {
    /// `HINGE2_GET_AXIS_INFO`: the axes, their cross product, its length, and the cosine between them
    unsafe fn axes(&self, one: *const Body, two: *const Body) -> (Vec3, Vec3, Vec3, f32, f32) {
        let (axis1, axis2) = (outward(one, &self.axis1), outward(two, &self.axis2));
        let across = axis1.cross(axis2);
        (axis1, axis2, across, across.square_magnitude().sqrt(), axis1.dot(axis2))
    }

    /// `measureHinge2Angle`: the steering angle
    unsafe fn angle(&self, one: *const Body, two: *const Body) -> f32 {
        let axis = inward(one, outward(two, &self.axis2));
        let (x, y) = (vector(&self.v1).dot(axis), vector(&self.v2).dot(axis));
        -crt::atan2f(y, x)
    }

    /// `hinge2GetInfo1`
    unsafe fn sizes(&mut self) -> Sizes {
        let e = ends(&self.joint);
        let mut rows = 4;
        let mut at_limit = false;
        if self.motor1.limits_angle() {
            let angle = self.angle(e.one, e.two.expect("a wheel has two bodies"));
            at_limit = self.motor1.test(angle);
        }
        rows += i32::from(at_limit || self.motor1.force > 0.0);
        // No limits for the turning of the wheel
        self.motor2.at = 0;
        rows += i32::from(self.motor2.force > 0.0);
        Sizes { rows, free: 4 }
    }

    /// `hinge2GetInfo2`
    unsafe fn rows(&self, to: &Rows) {
        let e = ends(&self.joint);
        let two = e.two.expect("a wheel has two bodies");
        let (axis1, axis2, across, sin, cos) = self.axes(e.one, two);
        let across = ode_normalize(across);
        ball_along(e, to, &self.anchor1, &self.anchor2, axis1, self.spring_erp);
        // The angle between the axes stays.
        to.angular1(3, across);
        to.angular2(3, -across);
        to.aim(3, to.correction() * (self.cos * sin - self.sin * cos));
        let added = self.motor1.add(e, to, 4, axis1, true);
        self.motor2.add(e, to, if added { 5 } else { 4 }, axis2, true);
        to.soften(0, self.spring_cfm);
    }

    /// `makeHinge2V1andV2`
    unsafe fn measure_from_here(&mut self) {
        let Some(Ends { one, two: Some(two) }) = attached(&self.joint) else { return };
        let (axis1, axis2) = (outward(one, &self.axis1), outward(two, &self.axis2));
        let zero = Vec3::splat(0.0);
        if axis1 == zero || axis2 == zero || axis1 == axis2 {
            return;
        }
        let k = axis1.dot(axis2);
        let across = ode_normalize(axis2 - axis1 * k);
        put(&mut self.v1, inward(one, across));
        put(&mut self.v2, inward(one, axis1.cross(across)));
    }

    /// `dJointSetHinge2Axis1`, `dJointSetHinge2Axis2`. The C++ clears the fourth number of the first axis in both.
    unsafe fn set_axis(&mut self, second: bool, axis: Vec3) {
        if let Some(Ends { one, two: Some(two) }) = attached(&self.joint) {
            let axis = ode_normalize(axis);
            if second {
                put(&mut self.axis2, inward(two, axis));
            } else {
                put(&mut self.axis1, inward(one, axis));
            }
            self.axis1[3] = 0.0;
            (_, _, _, self.sin, self.cos) = self.axes(one, two);
        }
        self.measure_from_here();
    }
}

impl Fixed {
    /// `fixedGetInfo2`
    unsafe fn rows(&self, to: &Rows) {
        let e = ends(&self.joint);
        fixed_turn(e, to, &self.turn, 3);
        to.axes(to.linear1, 0, 1.0);
        let k = to.correction();
        let error = if let Some(two) = e.two {
            let offset = outward(e.one, &self.offset);
            to.cross(to.angular1, offset);
            to.axes(to.linear2, 0, -1.0);
            place(two) - place(e.one) + offset
        } else {
            vector(&self.offset) - place(e.one)
        };
        for (row, error) in array(error).into_iter().enumerate() {
            to.aim(row, k * error);
        }
    }
}

impl AngularMotor {
    /// `dAMotorEuler`: the axes are those of Euler angles.
    fn euler(&self) -> bool {
        self.mode == 1
    }

    /// `amotorComputeGlobalAxes`: the axes in the directions of the world. An axis of the first body is taken as it is,
    /// as if it was one of the world: the C++ has that mistake, and the game is made for it.
    unsafe fn axes(&self, e: Ends) -> [Vec3; 3] {
        if self.euler() {
            let first = outward(e.one, &self.axis[0]);
            let last = e.outward_of_two(&self.axis[2]);
            return [first, ode_normalize(last.cross(first)), last];
        }
        let mut axes = self.axis.map(|axis| vector(&axis));
        for i in 0..self.used() {
            if let (2, Some(two)) = (self.relative[i], e.two) {
                axes[i] = outward(two, &self.axis[i]);
            }
        }
        axes
    }

    fn used(&self) -> usize {
        self.count.clamp(0, 3) as usize
    }

    /// `amotorComputeEulerAngles`
    unsafe fn euler_angles(&self, e: Ends, axes: [Vec3; 3]) -> [f32; 3] {
        let reference1 = outward(e.one, &self.reference1);
        let reference2 = e.outward_of_two(&self.reference2);
        let [a, b, c] = axes;
        [
            -crt::atan2f(c.dot(a.cross(reference1)), c.dot(reference1)),
            -crt::atan2f(c.dot(a), c.dot(a.cross(b))),
            -crt::atan2f(reference2.dot(b), reference2.dot(b.cross(c))),
        ]
    }

    /// `amotorSetEulerReferenceVectors`
    unsafe fn measure_from_here(&mut self) {
        match attached(&self.joint) {
            Some(Ends { one, two: Some(two) }) => {
                put(&mut self.reference1, inward(one, outward(two, &self.axis[2])));
                put(&mut self.reference2, inward(two, outward(one, &self.axis[0])));
            }
            Some(Ends { one, two: None }) => {
                put(&mut self.reference1, inward(one, vector(&self.axis[2])));
                put(&mut self.reference2, outward(one, &self.axis[0]));
            }
            None => {}
        }
    }

    /// `amotorGetInfo1`
    unsafe fn sizes(&mut self) -> Sizes {
        if self.euler() {
            let e = ends(&self.joint);
            self.angle = self.euler_angles(e, self.axes(e));
        }
        let mut rows = 0;
        for i in 0..self.used() {
            let motor = &mut self.motor[i];
            rows += i32::from(motor.test(self.angle[i]) || motor.force > 0.0);
        }
        Sizes { rows, free: 0 }
    }

    /// `amotorGetInfo2`
    unsafe fn rows(&self, to: &Rows) {
        let e = ends(&self.joint);
        let mut axes = self.axes(e);
        if self.euler() {
            // What must not turn for an angle to stay is not the axis of that angle.
            let [a, b, c] = axes;
            axes = [b.cross(c), b, a.cross(b)];
        }
        let mut row = 0;
        for i in 0..self.used() {
            row += usize::from(self.motor[i].add(e, to, row, axes[i], true));
        }
    }

    /// `dJointSetAMotorAxis`. `axis` is in the directions of the world.
    unsafe fn set_axis(&mut self, which: i32, mut relative: i32, axis: Vec3) {
        let which = which.clamp(0, 2) as usize;
        let e = attached(&self.joint);
        let two = e.and_then(|e| e.two);
        if two.is_none() && relative == 2 {
            relative = 1;
        }
        self.relative[which] = relative;
        let axis = match (relative, e, two) {
            (1, Some(e), _) => inward(e.one, axis),
            (2.., _, Some(two)) => inward(two, axis),
            _ => axis,
        };
        put(&mut self.axis[which], ode_normalize(axis));
        if self.euler() {
            self.measure_from_here();
        }
    }
}

// ---- setting up and measuring --------------------------------------------------------------

/// The first three. The C++ seldom touches the fourth number of a vector.
fn put(to: &mut [f32; 4], v: Vec3) {
    to[..3].copy_from_slice(&array(v));
}

impl Hinge {
    /// `dJointSetHingeParam`
    pub fn set_parameter(&mut self, parameter: i32, value: f32) {
        self.motor.set(parameter, value);
    }
}

impl Slider {
    /// `dJointSetSliderParam`
    pub fn set_parameter(&mut self, parameter: i32, value: f32) {
        self.motor.set(parameter, value);
    }
}

impl Wheel {
    /// `dJointSetHinge2Param`
    pub fn set_parameter(&mut self, parameter: i32, value: f32) {
        match parameter {
            9 => self.spring_erp = value,
            10 => self.spring_cfm = value,
            _ if parameter & 0xff00 == 0x100 => self.motor2.set(parameter & 0xff, value),
            _ => self.motor1.set(parameter, value),
        }
    }
}

impl AngularMotor {
    /// `dJointSetAMotorParam`
    pub fn set_parameter(&mut self, parameter: i32, value: f32) {
        self.motor[(parameter >> 8).clamp(0, 2) as usize].set(parameter & 0xff, value);
    }
}

/// `setAnchors`
unsafe fn set_anchors(joint: *const Joint, at: Vec3, anchor1: &mut [f32; 4], anchor2: &mut [f32; 4]) {
    if let Some(e) = attached(joint) {
        put(anchor1, inward(e.one, at - place(e.one)));
        put(anchor2, e.two.map_or(at, |two| inward(two, at - place(two))));
    }
    anchor1[3] = 0.0;
    anchor2[3] = 0.0;
}

/// Rate of the turning between two bodies around an axis
unsafe fn turn_rate(e: Ends, axis: Vec3) -> f32 {
    let rate = axis.dot(vector(&(*e.one).turn));
    e.two.map_or(rate, |two| rate - axis.dot(vector(&(*two).turn)))
}

/// Where an anchor is now, by the body that was given first: in reverse that is none, so the anchor is one of the
/// world. Otherwise `out` stays if the joint has no body.
unsafe fn anchor_now(joint: *const Joint, anchor1: &[f32; 4], anchor2: &[f32; 4], out: *mut [f32; 3]) {
    if (*joint).flags & REVERSE != 0 {
        *out = array(vector(anchor2));
    } else if let Some(e) = attached(joint) {
        *out = array(outward(e.one, anchor1) + place(e.one));
    }
}

// ---- C interface: src/3rd party/ode/include/ode/objects.h ------------------------------------

/// # Safety
/// All functions here need valid pointers, to the kind of joint that is named, and valid bodies on it.
pub(crate) unsafe fn dJointSetBallAnchor(joint: *mut Ball, x: f32, y: f32, z: f32) {
    let j = &mut *joint;
    set_anchors(&j.joint, Vec3::new(x, y, z), &mut j.anchor1, &mut j.anchor2);
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetHingeAnchor(joint: *mut Hinge, x: f32, y: f32, z: f32) {
    let j = &mut *joint;
    set_anchors(&j.joint, Vec3::new(x, y, z), &mut j.anchor1, &mut j.anchor2);
    if let Some(e) = attached(&j.joint) {
        j.turn = e.turn_between();
    }
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetHingeAxis(joint: *mut Hinge, x: f32, y: f32, z: f32) {
    let j = &mut *joint;
    let Some(e) = attached(&j.joint) else { return };
    let axis = Vec3::new(x, y, z);
    let short = ode_normalize(axis);
    j.axis1 = with_zero(inward(e.one, short));
    // For the world it keeps its length.
    j.axis2 = with_zero(e.two.map_or(axis, |two| inward(two, short)));
    j.turn = e.turn_between();
}

fn with_zero(v: Vec3) -> [f32; 4] {
    [v.x, v.y, v.z, 0.0]
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHingeAngle(joint: *const Hinge) -> f32 {
    let j = &*joint;
    let Some(e) = attached(&j.joint) else { return 0.0 };
    let angle = hinge_angle(e, &j.axis1, &j.turn);
    if j.joint.flags & REVERSE != 0 { -angle } else { angle }
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHingeAngleRate(joint: *const Hinge) -> f32 {
    let j = &*joint;
    let Some(e) = attached(&j.joint) else { return 0.0 };
    let rate = turn_rate(e, outward(e.one, &j.axis1));
    if j.joint.flags & REVERSE != 0 { -rate } else { rate }
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetSliderAxis(joint: *mut Slider, x: f32, y: f32, z: f32) {
    let j = &mut *joint;
    let Some(e) = attached(&j.joint) else { return };
    j.axis1 = with_zero(inward(e.one, ode_normalize(Vec3::new(x, y, z))));
    j.turn = e.turn_between();
    put(&mut j.offset, e.two.map_or(place(e.one), |two| inward(two, place(e.one) - place(two))));
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetSliderPosition(joint: *const Slider) -> f32 {
    (*joint).position()
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetSliderPositionRate(joint: *const Slider) -> f32 {
    let j = &*joint;
    let e = ends(&j.joint);
    let axis = outward(e.one, &j.axis1);
    let rate = axis.dot(vector(&(*e.one).speed));
    e.two.map_or(rate, |two| rate - axis.dot(vector(&(*two).speed)))
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetHinge2Anchor(joint: *mut Wheel, x: f32, y: f32, z: f32) {
    let j = &mut *joint;
    set_anchors(&j.joint, Vec3::new(x, y, z), &mut j.anchor1, &mut j.anchor2);
    j.measure_from_here();
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHinge2Angle1(joint: *const Wheel) -> f32 {
    match attached(&(*joint).joint) {
        Some(Ends { one, two: Some(two) }) => (*joint).angle(one, two),
        _ => 0.0,
    }
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetFixed(joint: *mut Fixed) {
    let j = &mut *joint;
    let Some(e) = attached(&j.joint) else { return };
    j.turn = e.turn_between();
    match e.two {
        Some(two) => put(&mut j.offset, inward(e.one, place(e.one) - place(two))),
        None => j.offset = (*e.one).pos,
    }
}

/// Only for a body fixed to the world
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetFixedQuaternionPos(joint: *mut Fixed, q: *const Quaternion, pos: *const [f32; 4]) {
    let j = &mut *joint;
    if let Some(Ends { two: None, .. }) = attached(&j.joint) {
        let q = *q;
        j.turn = [q[0], -q[1], -q[2], -q[3]];
        j.offset = *pos;
    }
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetAMotorAxis(joint: *mut AngularMotor, which: i32, relative: i32, x: f32, y: f32, z: f32) {
    (*joint).set_axis(which, relative, Vec3::new(x, y, z));
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetAMotorMode(joint: *mut AngularMotor, mode: i32) {
    let j = &mut *joint;
    j.mode = mode;
    if j.euler() {
        j.count = 3;
        j.measure_from_here();
    }
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetAMotorParam(joint: *mut AngularMotor, parameter: i32, value: f32) {
    (*joint).set_parameter(parameter, value);
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetHinge2Axis1(joint: *mut Wheel, x: f32, y: f32, z: f32) {
    (*joint).set_axis(false, Vec3::new(x, y, z));
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetHinge2Axis2(joint: *mut Wheel, x: f32, y: f32, z: f32) {
    (*joint).set_axis(true, Vec3::new(x, y, z));
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHinge2Angle1Rate(joint: *const Wheel) -> f32 {
    let j = &*joint;
    attached(&j.joint).map_or(0.0, |e| turn_rate(e, outward(e.one, &j.axis1)))
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHinge2Angle2Rate(joint: *const Wheel) -> f32 {
    let j = &*joint;
    match attached(&j.joint) {
        Some(e @ Ends { two: Some(two), .. }) => turn_rate(e, outward(two, &j.axis2)),
        _ => 0.0,
    }
}

/// Where the anchor of the body that was given first is now
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetBallAnchor(joint: *const Ball, out: *mut [f32; 3]) {
    let j = &*joint;
    anchor_now(&j.joint, &j.anchor1, &j.anchor2, out);
}

/// See [`dJointGetBallAnchor`].
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHingeAnchor(joint: *const Hinge, out: *mut [f32; 3]) {
    let j = &*joint;
    anchor_now(&j.joint, &j.anchor1, &j.anchor2, out);
}

/// Not attached: `out` stays.
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHingeAxis(joint: *const Hinge, out: *mut [f32; 3]) {
    let j = &*joint;
    if let Some(e) = attached(&j.joint) {
        *out = array(outward(e.one, &j.axis1));
    }
}

/// Not attached: `out` stays.
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetSliderAxis(joint: *const Slider, out: *mut [f32; 3]) {
    let j = &*joint;
    if let Some(e) = attached(&j.joint) {
        *out = array(outward(e.one, &j.axis1));
    }
}

/// Not attached: `out` stays.
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHinge2Axis1(joint: *const Wheel, out: *mut [f32; 3]) {
    let j = &*joint;
    if let Some(e) = attached(&j.joint) {
        *out = array(outward(e.one, &j.axis1));
    }
}

/// Without a second body `out` stays.
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetHinge2Axis2(joint: *const Wheel, out: *mut [f32; 3]) {
    let j = &*joint;
    if let Some(Ends { two: Some(two), .. }) = attached(&j.joint) {
        *out = array(outward(two, &j.axis2));
    }
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetAMotorAxis(joint: *const AngularMotor, which: i32, out: *mut [f32; 3]) {
    let j = &*joint;
    let which = which.clamp(0, 2) as usize;
    let axis = &j.axis[which];
    match (j.relative[which], attached(&j.joint)) {
        (..=0, _) => *out = array(vector(axis)),
        (1, Some(e)) => *out = array(outward(e.one, axis)),
        (_, Some(e)) => *out = array(e.outward_of_two(axis)),
        _ => {}
    }
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetAMotorNumAxes(joint: *mut AngularMotor, count: i32) {
    let j = &mut *joint;
    j.count = if j.euler() { 3 } else { count.clamp(0, 3) };
}

/// The angle that the last step began with, for a motor with Euler angles
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetAMotorAngle(joint: *const AngularMotor, which: i32) -> f32 {
    (*joint).angle[which.clamp(0, 2) as usize]
}

/// ODE never had it: the C++ stopped the program here.
///
/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetAMotorAngleRate(_: *const AngularMotor, _: i32) -> f32 {
    0.0
}

// ---- creating ------------------------------------------------------------------------------

/// Everything that is not 0 at the start is set after [`create`].
const fn kind<T>(number: i32, known: Known) -> Kind {
    Kind { size: size_of::<T>() as i32, number, known }
}

static BALL: Kind = kind::<Ball>(1, Known::Ball);
static HINGE: Kind = kind::<Hinge>(2, Known::Hinge);
static SLIDER: Kind = kind::<Slider>(3, Known::Slider);
static CONTACT: Kind = kind::<Contact>(4, Known::Contact);
static SPECIAL_CONTACT: Kind = kind::<Contact>(4, Known::SpecialContact);
static WHEEL: Kind = kind::<Wheel>(6, Known::Wheel);
static FIXED: Kind = kind::<Fixed>(7, Known::Fixed);
static ANGULAR_MOTOR: Kind = kind::<AngularMotor>(9, Known::AngularMotor);

const X: [f32; 4] = [1.0, 0.0, 0.0, 0.0];
const Y: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// The surface and the place of a contact: `dContact`
type Touch = [u64; 15];
const _: () = assert!(size_of::<Contact>() == std::mem::offset_of!(Contact, surface) + size_of::<Touch>());

impl Motor {
    /// `init`: no motor and no limits. The softness is the world's at this moment.
    fn new() -> Motor {
        let World { cfm, erp, .. } = numbers();
        Motor {
            speed: 0.0,
            force: 0.0,
            low: -INFINITY,
            high: INFINITY,
            leaving: 1.0,
            cfm,
            stop_erp: erp,
            stop_cfm: cfm,
            bounce: 0.0,
            at: 0,
            beyond: 0.0,
        }
    }
}

unsafe fn create_contact(world: *mut WorldLists, group: *mut Group, kind: &'static Kind, touch: *const Touch) -> *mut Contact {
    let joint: *mut Contact = create(world, group, kind);
    addr_of_mut!((*joint).surface).cast::<Touch>().write(*touch);
    joint
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointCreateBall(world: *mut WorldLists, group: *mut Group) -> *mut Ball {
    create(world, group, &BALL)
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointCreateHinge(world: *mut WorldLists, group: *mut Group) -> *mut Hinge {
    let joint: *mut Hinge = create(world, group, &HINGE);
    let j = &mut *joint;
    j.axis1 = X;
    j.axis2 = X;
    j.motor = Motor::new();
    joint
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointCreateSlider(world: *mut WorldLists, group: *mut Group) -> *mut Slider {
    let joint: *mut Slider = create(world, group, &SLIDER);
    let j = &mut *joint;
    j.axis1 = X;
    j.motor = Motor::new();
    joint
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointCreateHinge2(world: *mut WorldLists, group: *mut Group) -> *mut Wheel {
    let World { cfm, erp, .. } = numbers();
    let joint: *mut Wheel = create(world, group, &WHEEL);
    let j = &mut *joint;
    j.joint.flags |= TWO_BODIES;
    (j.axis1, j.axis2) = (X, Y);
    (j.v1, j.v2) = (X, Y);
    (j.motor1, j.motor2) = (Motor::new(), Motor::new());
    (j.spring_erp, j.spring_cfm) = (erp, cfm);
    joint
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointCreateFixed(world: *mut WorldLists, group: *mut Group) -> *mut Fixed {
    create(world, group, &FIXED)
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointCreateAMotor(world: *mut WorldLists, group: *mut Group) -> *mut AngularMotor {
    let joint: *mut AngularMotor = create(world, group, &ANGULAR_MOTOR);
    (*joint).motor = [Motor::new(), Motor::new(), Motor::new()];
    joint
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointCreateContact(world: *mut WorldLists, group: *mut Group, touch: *const Touch) -> *mut Contact {
    create_contact(world, group, &CONTACT, touch)
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointCreateContactSpecial(world: *mut WorldLists, group: *mut Group, touch: *const Touch) -> *mut Contact {
    create_contact(world, group, &SPECIAL_CONTACT, touch)
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetData(joint: *mut Joint, data: *mut c_void) {
    (*joint).object.userdata = data;
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointGetData(joint: *const Joint) -> *mut c_void {
    (*joint).object.userdata
}

/// # Safety
/// See [`dJointSetBallAnchor`].
pub(crate) unsafe fn dJointSetFeedback(joint: *mut Joint, to: *mut Feedback) {
    (*joint).feedback = to;
}

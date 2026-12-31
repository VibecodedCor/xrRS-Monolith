// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `step.cpp`, and `dxStepBody` of `util.cpp`: one step of time for bodies and the joints between them,
//! with exact forces. For small groups: the work grows with the third power of the number of joint rows.
//!
//! The first version in the C++, `dInternalStepIsland_x1`, is called by nobody and not here.

use super::super::breaking::{to_world, transform, Matrix3};
use super::joints;
use super::lcp::{solve, Equations};
use super::matrix::{extent, pad};
use super::objects::{Body, Joint, JointNode, Rows, Sizes, World, FINITE_ROTATION, FINITE_ROTATION_AXIS, NO_GRAVITY};
use super::odemath::normalize4;
use super::outside::{say, Message};
use super::rotation::{matrix_from_quaternion, multiply0, quaternion_speed};
use super::scratch::Scratch;
use super::spaces::body_moved;
use crate::math::{crt, Vec3};
use std::arch::x86_64::*;

#[inline(always)]
pub(in crate::physics) fn vector(v: &[f32]) -> Vec3 {
    Vec3::new(v[0], v[1], v[2])
}

#[inline(always)]
pub(in crate::physics) fn array(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

/// `to += v * factor`, for the first three
#[inline(always)]
pub(super) fn add_scaled(to: &mut [f32], v: &[f32], factor: f32) {
    for i in 0..3 {
        to[i] += factor * v[i];
    }
}

/// `sinc`: `sin(x) / x`
fn sinc(x: f32) -> f32 {
    if (x.abs() as f64) < 1.0e-4 { 1.0 - x * x * 0.166_666_67 } else { crt::sinf(x) / x }
}

/// `dxStepBody`: moves and turns a body for the time `h`, without telling its shapes.
pub fn step_body(b: &mut Body, mut h: f32) {
    let speed = b.speed;
    add_scaled(&mut b.pos, &speed, h);
    let turn = vector(&b.turn);
    // By an angle however large, around the axis. Otherwise the turning is only added to the quaternion.
    let mut added = Some(turn);
    if b.flags & FINITE_ROTATION != 0 {
        let (around, angular_speed) = if b.flags & FINITE_ROTATION_AXIS != 0 {
            let axis = vector(&b.finite_rotation_axis);
            let k = axis.dot(turn);
            let around = axis.mul(k);
            added = Some(turn.sub(around));
            (around, k)
        } else {
            added = None;
            (turn, turn.square_magnitude().sqrt())
        };
        // The C++ goes on with half the time below, too.
        h *= 0.5;
        let theta = angular_speed * h;
        let s = sinc(theta) * h;
        b.q = multiply0(&[crt::cosf(theta), around.x * s, around.y * s, around.z * s], &b.q);
    }
    if let Some(turn) = added {
        let dq = quaternion_speed(turn, &b.q);
        for i in 0..4 {
            b.q[i] += h * dq[i];
        }
    }
    b.q = normalize4(b.q);
    for (i, row) in matrix_from_quaternion(&b.q).iter().enumerate() {
        b.r[i * 4..i * 4 + 3].copy_from_slice(row);
    }
}

/// Start of both steppers: numbers the bodies, and gives them the torque of their own turning and the weight.
/// Returns the inertia of each in the world, and the inverse.
///
/// # Safety
/// The bodies must be valid and different ones.
pub(super) unsafe fn prepare_bodies(world: &World, bodies: &[*mut Body]) -> (Scratch<Matrix3>, Scratch<Matrix3>) {
    let mut inertia = Scratch::with_room(bodies.len());
    let mut inverse = Scratch::with_room(bodies.len());
    for (i, &b) in bodies.iter().enumerate() {
        let b = &mut *b;
        b.object.tag = i as i32;
        let own = to_world(&b.mass.inertia, &b.r);
        inverse.push(to_world(&b.inverse_inertia, &b.r));
        let turn = vector(&b.turn);
        let torque = turn.cross(transform(&own, turn));
        for (to, by) in b.torque.iter_mut().zip(array(torque)) {
            *to -= by;
        }
        inertia.push(own);
        if b.flags & NO_GRAVITY == 0 {
            let mass = b.mass.mass;
            add_scaled(&mut b.force, &world.gravity, mass);
        }
    }
    (inertia, inverse)
}

/// A hinge or a wheel that was at a limit when its limits were taken away still remembers the limit. It then writes a
/// row that it did not ask for (`limit` in `joint.cpp`), over the first one of the next joint, which mostly
/// overwrites it. For the last joint the C++ writes over some other list. Here there is a spare row for that.
pub(super) const SPARE_ROW: usize = 1;

/// The rows of all joints in lists as long as there are rows
pub(super) struct Limits {
    pub c: Scratch<f32>,
    pub cfm: Scratch<f32>,
    pub low: Scratch<f32>,
    pub high: Scratch<f32>,
    pub limited_by: Scratch<i32>,
}

impl Limits {
    pub fn new(rows: usize, cfm: f32) -> Limits {
        Limits {
            c: Scratch::filled_with_spare(rows, SPARE_ROW, 0.0),
            cfm: Scratch::filled_with_spare(rows, SPARE_ROW, cfm),
            low: Scratch::filled_with_spare(rows, SPARE_ROW, f32::NEG_INFINITY),
            high: Scratch::filled_with_spare(rows, SPARE_ROW, f32::INFINITY),
            limited_by: Scratch::filled_with_spare(rows, SPARE_ROW, -1),
        }
    }

    /// Asks a joint for its rows. `first`: its first one of all. `j`: where they go, `skip` numbers apart, with the
    /// places of its four parts in the first one.
    ///
    /// # Safety
    /// The joint must be valid, and write no more than its rows and [`SPARE_ROW`]. `j` must have room for those.
    pub unsafe fn ask(&mut self, joint: *mut Joint, first: usize, rows: usize, world: &World, steps_per_second: f32, j: *mut f32, skip: usize, parts: [usize; 4]) {
        let [linear1, angular1, linear2, angular2] = parts.map(|part| j.add(part));
        let mut to = Rows {
            steps_per_second,
            erp: world.erp,
            linear1,
            angular1,
            linear2,
            angular2,
            skip: skip as i32,
            c: self.c.start().add(first),
            cfm: self.cfm.start().add(first),
            low: self.low.start().add(first),
            high: self.high.start().add(first),
            limited_by: self.limited_by.start().add(first),
        };
        joints::rows(world, joint, &mut to);
        for i in first..first + rows {
            if self.limited_by[i] >= 0 {
                self.limited_by[i] += first as i32;
                // No joint of ours does this. The C++ would read what lies there in memory.
                if self.limited_by[i] as usize >= self.c.len() {
                    say(Message::BadFriction, self.limited_by[i] as f32);
                    self.limited_by[i] = -1;
                    self.low[i] = 0.0;
                    self.high[i] = 0.0;
                }
            }
        }
    }
}

/// Speed that a body would get in one step without joints, times steps per second: linear, angular
pub(super) fn free_speed(b: &Body, inverse_inertia: &Matrix3, steps_per_second: f32) -> ([f32; 3], [f32; 3]) {
    let torque = array(transform(inverse_inertia, vector(&b.torque)));
    (
        [0, 1, 2].map(|i| b.force[i] * b.inverse_mass + b.speed[i] * steps_per_second),
        [0, 1, 2].map(|i| torque[i] + b.turn[i] * steps_per_second),
    )
}

// ---- the exact stepper -------------------------------------------------------------------

/// A row of a joint for one body: three linear numbers, one unused, three angular ones, one unused
const ROW: usize = 8;

/// Up to four rows of a joint for one body, by columns: for [`four_dots`]. A joint has up to
/// 6 rows, which makes two of these.
type Columns = [__m128; 6];

/// Where there are no rows it has any numbers.
#[inline(always)]
fn columns(rows: &[f32]) -> [Columns; 2] {
    let quad = |first: usize| {
        // SAFETY: every x64 processor can do this, and each row has 8 numbers.
        unsafe {
            let half = |part: usize| {
                let row = |i: usize| rows.get((first + i) * ROW + part..).and_then(|r| r.first_chunk::<4>());
                let mut c = [0, 1, 2, 3].map(|i| row(i).map_or(_mm_setzero_ps(), |r| _mm_loadu_ps(r.as_ptr())));
                let [c0, c1, c2, c3] = &mut c;
                _MM_TRANSPOSE4_PS(c0, c1, c2, c3);
                c
            };
            let ([a, b, c, _], [d, e, f, _]) = (half(0), half(4));
            [a, b, c, d, e, f]
        }
    };
    let first = quad(0);
    [first, if rows.len() > 4 * ROW { quad(4) } else { first }]
}

/// The sums of the products of a row with four others. They start with the first product, not with 0.
#[inline(always)]
fn four_dots(row: &[f32; ROW], others: &Columns) -> __m128 {
    // SAFETY: every x64 processor can do this.
    unsafe {
        let product = |i: usize, k: usize| _mm_mul_ps(_mm_set1_ps(row[i]), others[k]);
        let mut sum = product(0, 0);
        for (i, k) in [(1, 1), (2, 2), (4, 3), (5, 4), (6, 5)] {
            sum = _mm_add_ps(sum, product(i, k));
        }
        sum
    }
}

/// Writes the first numbers of `sum` to `to`, which has up to 4, or adds them to what is there.
#[inline(always)]
fn put(to: &mut [f32], sum: __m128, is_first: bool) {
    // SAFETY: every x64 processor can do this, and no more is read or written than there is.
    unsafe {
        let at = to.as_mut_ptr();
        let with = |old: __m128| if is_first { sum } else { _mm_add_ps(old, sum) };
        match to.len() {
            1 => _mm_store_ss(at, with(_mm_load_ss(at))),
            2 => _mm_storel_epi64(at.cast(), _mm_castps_si128(with(_mm_castsi128_ps(_mm_loadl_epi64(at.cast()))))),
            3 => {
                let new = with(_mm_movelh_ps(_mm_castsi128_ps(_mm_loadl_epi64(at.cast())), _mm_load_ss(at.add(2))));
                _mm_storel_epi64(at.cast(), _mm_castps_si128(new));
                _mm_store_ss(at.add(2), _mm_movehl_ps(new, new));
            }
            _ => {
                let to: &mut [f32; 4] = to.try_into().expect("up to four");
                _mm_storeu_ps(to.as_mut_ptr(), with(_mm_loadu_ps(to.as_ptr())));
            }
        }
    }
}

/// `Multiply1_8q1`: the force and the torque of rows with the strengths `lambda`
#[inline(always)]
fn force_of(rows: &[f32], lambda: &[f32]) -> [f32; ROW] {
    let mut sums = [0.0; ROW];
    for (row, lambda) in rows.as_chunks::<ROW>().0.iter().zip(lambda) {
        for (sum, row) in sums.iter_mut().zip(row) {
            *sum += row * lambda;
        }
    }
    sums
}

/// A row times the inverse mass of its body
#[inline(always)]
fn weighed(row: &[f32; ROW], inverse_mass: f32, inverse_inertia: &Matrix3) -> [__m128; 2] {
    // SAFETY: every x64 processor can do this, and all these places have four numbers.
    unsafe {
        let [r0, r1, r2] = [0, 4, 8].map(|i| _mm_loadu_ps(inverse_inertia.as_ptr().add(i)));
        let turn = |r, i: usize| _mm_mul_ps(_mm_set1_ps(row[4 + i]), r);
        [
            _mm_mul_ps(_mm_loadu_ps(row.as_ptr()), _mm_set1_ps(inverse_mass)),
            _mm_add_ps(_mm_add_ps(turn(r0, 0), turn(r1, 1)), turn(r2, 2)),
        ]
    }
}

/// An active joint
#[derive(Clone, Copy)]
struct Active {
    joint: *mut Joint,
    rows: usize,
    free: usize,
    first: usize,
    /// Numbers of its bodies
    body1: usize,
    body2: Option<usize>,
}

impl Active {
    /// Where its rows for its first or second body begin
    fn block(&self, second: bool) -> usize {
        ROW * (2 * self.first + if second { self.rows } else { 0 })
    }
    fn blocks(&self) -> impl Iterator<Item = (usize, usize)> {
        let first = (self.body1, self.block(false));
        std::iter::once(first).chain(self.body2.map(|b| (b, self.block(true))))
    }
}

/// `dInternalStepIsland`
///
/// # Safety
/// Bodies and joints must be valid, and the joints attached to these bodies only. The bodies may have other joints too.
pub unsafe fn step(world: &World, bodies: &[*mut Body], joints: &[*mut Joint], h: f32) {
    let steps_per_second = 1.0 / h;
    let (_, inverse) = prepare_bodies(world, bodies);

    let mut active: Scratch<Active> = Scratch::with_room(joints.len());
    for &joint in joints {
        let Sizes { rows, free } = joints::sizes(joint);
        (*joint).object.tag = -1;
        if rows > 0 {
            (*joint).object.tag = active.len() as i32;
            active.push(Active { joint, rows: rows as usize, free: free as usize, first: 0, body1: 0, body2: None });
        }
    }
    // First those without limits, then those with some limits, then the rest: that helps the solver.
    let mut m = 0;
    let mut free = 0;
    for pass in 0..3 {
        for a in &mut active {
            let is_in = match pass {
                0 => a.free == a.rows,
                1 => a.free > 0 && a.free < a.rows,
                _ => a.free == 0,
            };
            if is_in {
                a.first = m;
                m += a.rows;
            }
        }
        if pass == 0 {
            free = m;
        }
    }

    let mut force = Scratch::filled(bodies.len() * ROW, 0.0f32);
    if m > 0 {
        let mut limits = Limits::new(m, world.cfm);
        let mut j = Scratch::filled_with_spare(2 * m * ROW, 2 * SPARE_ROW * ROW, 0.0f32);
        for a in &mut active {
            let (first, second) = (a.block(false), a.block(true));
            limits.ask(a.joint, a.first, a.rows, world, steps_per_second, j.start(), ROW, [first, first + 4, second, second + 4]);
            let [node1, node2] = &(*a.joint).node;
            a.body1 = (*node1.body).object.tag as usize;
            a.body2 = (!node2.body.is_null()).then(|| (*node2.body).object.tag as usize);
        }

        // j * inverse mass
        let mut heavy = Scratch::filled(2 * m * ROW, 0.0f32);
        for a in &active {
            for (body, block) in a.blocks() {
                let inverse_mass = (*bodies[body]).inverse_mass;
                let inverse = &inverse[body];
                let rows = block..block + a.rows * ROW;
                for (from, to) in j[rows.clone()].as_chunks::<ROW>().0.iter().zip(heavy[rows].as_chunks_mut::<ROW>().0) {
                    let [linear, angular] = weighed(from, inverse_mass, inverse);
                    _mm_storeu_ps(to.as_mut_ptr(), linear);
                    _mm_storeu_ps(to.as_mut_ptr().add(4), angular);
                }
            }
        }

        // a = j * inverse mass * j^T, in blocks. Two joints have one only for the bodies they share.
        let skip = pad(m);
        let mut a = Scratch::filled(extent(m, m, skip), 0.0f32);
        let mut across: Scratch<[Columns; 2]> = Scratch::with_room(2 * active.len());
        for a in &active {
            let first = columns(&j[a.block(false)..][..a.rows * ROW]);
            across.push(first);
            // Without a second body nobody asks for the other ones.
            across.push(if a.body2.is_some() { columns(&j[a.block(true)..][..a.rows * ROW]) } else { first });
        }
        let mut add_block = |j1: &Active, second1: bool, j2: &Active, second2: bool, is_first: bool| {
            let others = &across[2 * (*j2.joint).object.tag as usize + second2 as usize];
            for (i, row) in heavy[j1.block(second1)..][..j1.rows * ROW].as_chunks::<ROW>().0.iter().enumerate() {
                let to = &mut a[(j1.first + i) * skip + j2.first..][..j2.rows];
                for (to, others) in to.chunks_mut(4).zip(others) {
                    put(to, four_dots(row, others), is_first);
                }
            }
        };
        // Joints without rows have the tag -1. A joint of another world (somebody carries this body, but is frozen) has an old one; the C++
        // took it for the number of a joint here and wrote wherever that led.
        let stepped = |node: *mut JointNode| active.get((*(*node).joint).object.tag as usize).filter(|a| a.joint == (*node).joint);
        for &body in bodies {
            let mut n1 = (*body).first_joint;
            while !n1.is_null() {
                let mut n2 = (*n1).next;
                while !n2.is_null() {
                    if let (Some(j1), Some(j2)) = (stepped(n1), stepped(n2)) {
                        let (j1, j2) = if j1.first < j2.first { (j2, j1) } else { (j1, j2) };
                        let is_second = |a: &Active| (*a.joint).node[1].body == body;
                        add_block(j1, is_second(j1), j2, is_second(j2), false);
                    }
                    n2 = (*n2).next;
                }
                n1 = (*n1).next;
            }
        }
        for j1 in &active {
            add_block(j1, false, j1, false, true);
            if j1.body2.is_some() {
                add_block(j1, true, j1, true, false);
            }
        }
        for i in 0..m {
            a[i * skip + i] += limits.cfm[i] * steps_per_second;
        }

        // The right side
        let mut speeds = Scratch::filled(bodies.len() * ROW, 0.0f32);
        for ((to, &b), inverse) in speeds.chunks_exact_mut(ROW).zip(bodies).zip(&inverse) {
            let (linear, angular) = free_speed(&*b, inverse, steps_per_second);
            to[..3].copy_from_slice(&linear);
            to[4..7].copy_from_slice(&angular);
        }
        let mut b = Scratch::filled(m, 0.0f32);
        for (a, across) in active.iter().zip(across.as_chunks::<2>().0) {
            for (nth, ((body, _), rows)) in a.blocks().zip(across).enumerate() {
                let speed = &speeds.as_chunks::<ROW>().0[body];
                for (to, rows) in b[a.first..][..a.rows].chunks_mut(4).zip(rows) {
                    put(to, four_dots(speed, rows), nth == 0);
                }
            }
        }
        for (b, c) in b.iter_mut().zip(&limits.c) {
            *b = c * steps_per_second - *b;
        }

        let (mut lambda, mut w) = (Scratch::filled(m, 0.0f32), Scratch::filled(m, 0.0f32));
        let equations = Equations {
            a: &mut a,
            x: &mut lambda,
            b: &mut b,
            w: &mut w,
            low: &mut limits.low,
            high: &mut limits.high,
            limited_by: Some(&mut limits.limited_by),
        };
        if let Err(size) = solve(equations, free) {
            say(Message::GaveUp, size);
        }

        for a in &active {
            let feedback = (*a.joint).feedback;
            for (nth, (body, block)) in a.blocks().enumerate() {
                let one = force_of(&j[block..][..a.rows * ROW], &lambda[a.first..]);
                for i in [0, 1, 2, 4, 5, 6] {
                    force[body * ROW + i] += one[i];
                }
                if let Some(feedback) = feedback.as_mut() {
                    let (force, torque) = if nth == 0 {
                        (&mut feedback.force1, &mut feedback.torque1)
                    } else {
                        (&mut feedback.force2, &mut feedback.torque2)
                    };
                    force[..3].copy_from_slice(&one[..3]);
                    torque[..3].copy_from_slice(&one[4..7]);
                }
            }
        }
    }

    for ((force, &b), inverse) in force.chunks_exact_mut(ROW).zip(bodies).zip(&inverse) {
        let b = &mut *b;
        for i in 0..3 {
            force[i] += b.force[i];
            force[4 + i] += b.torque[i];
        }
        for f in force.iter_mut() {
            *f *= h;
            if !f.is_finite() {
                *f = 0.0;
            }
        }
        let inverse_mass = b.inverse_mass;
        add_scaled(&mut b.speed, force, inverse_mass);
        add_scaled(&mut b.turn, &array(transform(inverse, vector(&force[4..]))), 1.0);
    }
    for &b in bodies {
        step_body(&mut *b, h);
        body_moved(b);
    }
    for &b in bodies {
        (*b).force = [0.0; 4];
        (*b).torque = [0.0; 4];
    }
}

/// `dxStepBody`: moves and turns a body by its speed.
///
/// # Safety
/// The body and its shapes must be valid.
pub(crate) unsafe fn dxStepBody(b: *mut Body, h: f32) {
    step_body(&mut *b, h);
    body_moved(b);
}

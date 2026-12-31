// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `quickstep.cpp`: one step of time for bodies and the joints between them, with forces that are only
//! approached. For large groups.
//!
//! Each round goes through all rows and corrects one after the other (SOR). Every fourth round they get another
//! random order. A step begins with the forces of the last one ("warm starting").

use super::super::breaking::{transform, Matrix3};
use super::joints;
use super::objects::{Body, Joint, World};
use super::outside::shuffle;
use super::scratch::Scratch;
use super::spaces::body_moved;
use super::step::{add_scaled, array, free_speed, prepare_bodies, step_body, vector, Limits, SPARE_ROW};

/// A row of a joint: linear and angular for the first body, then the same for the second one
const ROW: usize = 12;
type Row = [f32; ROW];

/// The numbers of the two bodies of a row
type Pair = (usize, Option<usize>);

/// Sum of products over a half of a row
#[inline(always)]
fn half_dot(sum: f32, row: &[f32], with: &[f32; 6]) -> f32 {
    let row: &[f32; 6] = row.try_into().unwrap();
    let mut sum = sum;
    for i in 0..6 {
        sum += row[i] * with[i];
    }
    sum
}

/// The same with the first product as the start of the sum
#[inline(always)]
fn half_dot_0(row: &[f32], with: &[f32; 6]) -> f32 {
    let row: &[f32; 6] = row.try_into().unwrap();
    with[0] * row[0] + with[1] * row[1] + with[2] * row[2] + with[3] * row[3] + with[4] * row[4] + with[5] * row[5]
}

#[inline(always)]
fn half_add(to: &mut [f32; 6], row: &[f32], factor: f32) {
    let row: &[f32; 6] = row.try_into().unwrap();
    for i in 0..6 {
        to[i] += factor * row[i];
    }
}

/// `compute_invM_JT`
unsafe fn times_inverse_mass(j: &[Row], pairs: &[Pair], bodies: &[*mut Body], inverse: &[Matrix3]) -> Scratch<Row> {
    let half = |to: &mut [f32], from: &[f32], body: usize| {
        let k = (*bodies[body]).inverse_mass;
        for i in 0..3 {
            to[i] = k * from[i];
        }
        to[3..6].copy_from_slice(&array(transform(&inverse[body], vector(&from[3..]))));
    };
    let mut out = Scratch::filled(j.len(), [0.0; ROW]);
    for ((to, from), &(body1, body2)) in out.iter_mut().zip(j).zip(pairs) {
        half(&mut to[..6], &from[..6], body1);
        if let Some(body2) = body2 {
            half(&mut to[6..], &from[6..], body2);
        }
    }
    out
}

/// `SOR_LCP`. `lambda`: strengths of the rows, from the last step at first. `j` and `b` are used up. Returns the
/// accelerations of the bodies.
fn approach(world: &World, count: usize, j: &mut [Row], heavy: &[Row], pairs: &[Pair], lambda: &mut [f32], b: &mut [f32], limits: &mut Limits) -> Scratch<[f32; 6]> {
    let m = j.len();
    for l in &mut *lambda {
        *l *= 0.9;
    }
    let mut high = Scratch::with_room(m);
    high.extend(limits.high.iter().copied());

    // multiply_invM_JT
    let mut acceleration = Scratch::filled(count, [0.0f32; 6]);
    for ((row, &(body1, body2)), &lambda) in heavy.iter().zip(pairs).zip(&*lambda) {
        half_add(&mut acceleration[body1], &row[..6], lambda);
        if let Some(body2) = body2 {
            half_add(&mut acceleration[body2], &row[6..], lambda);
        }
    }

    let mut scaled_cfm = Scratch::filled(m, 0.0f32);
    for i in 0..m {
        let columns = if pairs[i].1.is_some() { ROW } else { ROW / 2 };
        let mut sum = 0.0;
        for k in 0..columns {
            sum += heavy[i][k] * j[i][k];
        }
        let scale = world.over_relaxation / (sum + limits.cfm[i]);
        for a in &mut j[i] {
            *a *= scale;
        }
        b[i] *= scale;
        scaled_cfm[i] = scale * limits.cfm[i];
    }

    // Friction last. That ends with the first random order.
    let mut order: Scratch<i32> = Scratch::with_room(m);
    order.extend((0..m as i32).filter(|&i| limits.limited_by[i as usize] < 0));
    order.extend((0..m as i32).filter(|&i| limits.limited_by[i as usize] >= 0));

    for round in 0..world.iterations {
        if round & 3 == 0 {
            shuffle(&mut order);
        }
        for &i in &order {
            let i = i as usize;
            let by = limits.limited_by[i];
            if by >= 0 {
                limits.high[i] = (high[i] * lambda[by as usize]).abs();
                limits.low[i] = -limits.high[i];
            }
            let (body1, body2) = pairs[i];
            let row = &j[i];
            let mut delta = b[i] - lambda[i] * scaled_cfm[i];
            delta -= half_dot_0(&row[..6], &acceleration[body1]);
            if let Some(body2) = body2 {
                delta -= half_dot_0(&row[6..], &acceleration[body2]);
            }
            let new = lambda[i] + delta;
            if new < limits.low[i] {
                delta = limits.low[i] - lambda[i];
                lambda[i] = limits.low[i];
            } else if new > limits.high[i] {
                delta = limits.high[i] - lambda[i];
                lambda[i] = limits.high[i];
            } else {
                lambda[i] = new;
            }
            half_add(&mut acceleration[body1], &heavy[i][..6], delta);
            if let Some(body2) = body2 {
                half_add(&mut acceleration[body2], &heavy[i][6..], delta);
            }
        }
    }
    acceleration
}

/// `dxQuickStepper`
///
/// # Safety
/// Bodies and joints must be valid, and the joints attached to these bodies only.
pub unsafe fn quick_step(world: &World, bodies: &[*mut Body], joints: &[*mut Joint], h: f32) {
    let steps_per_second = 1.0 / h;
    let (inertia, inverse) = prepare_bodies(world, bodies);

    // Joints with rows: which, its first row, how many
    let mut active: Scratch<(*mut Joint, usize, usize)> = Scratch::with_room(joints.len());
    let mut m = 0;
    for &joint in joints {
        let rows = joints::sizes(joint).rows;
        if rows > 0 {
            active.push((joint, m, rows as usize));
            m += rows as usize;
        }
    }

    if m > 0 {
        let mut limits = Limits::new(m, world.cfm);
        let mut j = Scratch::filled_with_spare(m, SPARE_ROW, [0.0f32; ROW]);
        for &(joint, first, rows) in &active {
            let at = first * ROW;
            limits.ask(joint, first, rows, world, steps_per_second, j.start().cast(), ROW, [at, at + 3, at + 6, at + 9]);
        }
        let mut pairs: Scratch<Pair> = Scratch::with_room(m);
        for &(joint, _, rows) in &active {
            let [node1, node2] = &(*joint).node;
            let body2 = (!node2.body.is_null()).then(|| (*node2.body).object.tag as usize);
            pairs.extend(std::iter::repeat_n(((*node1.body).object.tag as usize, body2), rows));
        }

        let mut speeds: Scratch<[f32; 6]> = Scratch::with_room(bodies.len());
        speeds.extend(bodies.iter().zip(&*inverse).map(|(&b, inverse)| {
            let ([x, y, z], [u, v, w]) = free_speed(&*b, inverse, steps_per_second);
            [x, y, z, u, v, w]
        }));
        let mut b = Scratch::filled(m, 0.0f32);
        for i in 0..m {
            let (body1, body2) = pairs[i];
            let mut sum = half_dot(0.0, &j[i][..6], &speeds[body1]);
            if let Some(body2) = body2 {
                sum = half_dot(sum, &j[i][6..], &speeds[body2]);
            }
            b[i] = limits.c[i] * steps_per_second - sum;
            limits.cfm[i] *= steps_per_second;
        }

        let mut lambda = Scratch::filled(m, 0.0f32);
        for &(joint, first, rows) in &active {
            lambda[first..first + rows].copy_from_slice(&(&(*joint).lambda)[..rows]);
        }
        let heavy = times_inverse_mass(&j, &pairs, bodies, &inverse);
        let mut acceleration = approach(world, bodies.len(), &mut j, &heavy, &pairs, &mut lambda, &mut b, &mut limits);
        for &(joint, first, rows) in &active {
            (&mut (*joint).lambda)[..rows].copy_from_slice(&lambda[first..first + rows]);
        }

        let mut all_valid = true;
        for (a, &b) in acceleration.iter_mut().zip(bodies) {
            for a in &mut *a {
                if !a.is_finite() {
                    *a = 0.0;
                    all_valid = false;
                }
            }
            add_scaled(&mut (*b).speed, &a[..3], h);
            add_scaled(&mut (*b).turn, &a[3..], h);
        }
        if !all_valid {
            for &(joint, ..) in &active {
                (*joint).lambda = [0.0; 6];
            }
        }

        // For joints that report their forces: back from accelerations to forces
        if active.iter().any(|&(joint, ..)| !(*joint).feedback.is_null()) {
            for ((a, &b), inertia) in acceleration.iter_mut().zip(bodies).zip(&inertia) {
                for a in &mut a[..3] {
                    *a *= (*b).mass.mass;
                }
                let torque = array(transform(inertia, vector(&a[3..])));
                a[3..].copy_from_slice(&torque);
            }
            for &(joint, first, _) in &active {
                let Some(feedback) = (*joint).feedback.as_mut() else { continue };
                let (body1, body2) = pairs[first];
                feedback.force1[..3].copy_from_slice(&acceleration[body1][..3]);
                feedback.torque1[..3].copy_from_slice(&acceleration[body1][3..]);
                if let Some(body2) = body2 {
                    feedback.force2[..3].copy_from_slice(&acceleration[body2][..3]);
                    feedback.torque2[..3].copy_from_slice(&acceleration[body2][3..]);
                }
            }
        }
    }

    for (&b, inverse) in bodies.iter().zip(&inverse) {
        let b = &mut *b;
        for i in 0..3 {
            b.speed[i] += h * b.inverse_mass * b.force[i];
            b.torque[i] *= h;
        }
        add_scaled(&mut b.turn, &array(transform(inverse, vector(&b.torque))), 1.0);
    }
    for &b in bodies {
        step_body(&mut *b, h);
        body_moved(b);
    }
    for &b in bodies {
        (&mut (*b).force)[..3].fill(0.0);
        (&mut (*b).torque)[..3].fill(0.0);
    }
}

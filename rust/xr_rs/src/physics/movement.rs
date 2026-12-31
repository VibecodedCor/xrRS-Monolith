//! The arithmetic around moving bodies, ported from `src/xrPhysics`: everything here takes numbers
//! that ODE has worked out, or makes the numbers it gets.
//!
//! * [`walk_on_level`]: whether a walking character can climb what is in front of it, or bumps into
//!   it with its side (`CPHSimpleCharacter::ValidateWalkOnMesh`)
//! * [`position_between`], [`rotation_between`]: where to draw a body between two steps
//!   (`PHInterpolation.cpp`)
//! * [`speed_to_reach`]: what takes a bone of a body to where the animation has it
//!   (`CPHElement::AnimToVel`)
//! * [`limit`], [`limit_box_speed`]: speed limits (`dVectorLimit`, `CVelocityLimiter`)
//! * [`clamp_change`], [`difference`], [`speed_between`]: how far apart two poses are
//!   (`matrix_utils.h`)
//!
//! Every formula keeps the order of operations of the C++, and every comparison its direction.

#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]

use super::tri_collider::{box_touches, Level};
use crate::cdb::Hit;
use crate::math::{Box3, Matrix, Quat, Vec3, EPS_S};

/// `sgn`
#[inline(always)]
fn sign(v: f32) -> f32 {
    if v < 0.0 {
        -1.0
    } else {
        1.0
    }
}

// ---- walking -----------------------------------------------------------------------------

/// How far ahead of the character is looked.
const AHEAD: f32 = 0.4;
/// How much higher than the character the space that has to be free is.
const FREE_ABOVE: f32 = 1.5;
/// How much higher than the character the step to climb may be.
const STEP_ABOVE: f32 = 0.05;

/// `test_sides`: whether the triangle `v` is close to a box that stands upright. `half` is its
/// half size to the `side`, up and to the `front`.
///
/// The C++ starts with a test against the plane of the triangle. It reads a number that only debug
/// builds ever set, and with that number it lets everything through, so it is left out here.
fn near_sides(center: Vec3, side: Vec3, front: Vec3, half: Vec3, v: &[Vec3; 3]) -> bool {
    let side0 = v[1].sub(v[0]);
    let side1 = v[2].sub(v[1]);

    // To the side: from which corner the triangle reaches how far
    let (sd0, sd1) = (side0.dot(side), side1.dot(side));
    let (sign0, sign1) = (sign(sd0), sign(sd1));
    let (abs0, abs1) = (sign0 * sd0, sign1 * sd1);
    let (reach, towards, from) = if sign0 == sign1 {
        (abs0 + abs1, -sign0, v[2])
    } else if abs0 > abs1 {
        (abs0, sign0, v[0])
    } else {
        (abs1, sign1, v[1])
    };
    let dist = side.dot(from) - side.dot(center);
    let sign_dist = sign(dist);
    let abs_dist = sign_dist * dist;
    if sign_dist != towards {
        if abs_dist - reach > half.x {
            return false;
        }
    } else if abs_dist > half.x {
        return false;
    }

    // From above: across each edge
    let across = [
        Vec3::new(-side0.z, 0.0, side0.x),
        Vec3::new(-side1.z, 0.0, side1.x),
        Vec3::new(-(v[0].z - v[2].z), 0.0, v[0].x - v[2].x),
    ];
    for (i, across) in across.into_iter().enumerate() {
        let at_center = across.dot(center);
        let dist = at_center - across.dot(v[i]);
        let sign_dist = sign(dist);
        if sign(across.dot(v[(i + 2) % 3]) - at_center) != sign_dist
            && front.dot(across).abs() * half.z + side.dot(across).abs() * half.x < sign_dist * dist
        {
            return false;
        }
    }
    true
}

/// Answer of [`walk_on_level`]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum Walk {
    No = 0,
    /// There is something to climb, or the character does not try to move.
    Yes = 1,
    /// Something is too high to climb.
    Side = 2,
}

/// `ValidateWalkOnMesh`. `nearby`: the triangles in a box, given by its middle and half its size
///
/// # Safety
/// The numbers of the triangles must be those of `level`.
pub unsafe fn walk_on_level<'a>(
    nearby: impl FnOnce(Vec3, Vec3) -> &'a [Hit],
    passable: impl Fn(u32) -> bool,
    level: Level,
    pos: Vec3,
    accel: Vec3,
    radius: f32,
) -> Walk {
    let mag = accel.magnitude();
    if !(mag > 0.0) {
        return Walk::Yes;
    }
    let step = accel.mul(AHEAD / mag);
    let front = step.div(AHEAD);
    let side = Vec3::new(-front.z, 0.0, front.x);
    let ahead = pos.add(step);
    let above = Vec3::new(ahead.x, ahead.y + FREE_ABOVE, ahead.z);
    let ahead = Vec3::new(ahead.x, ahead.y + (radius + STEP_ABOVE), ahead.z);
    let size = Vec3::splat(radius);
    let size_above = Vec3::new(radius, radius + radius, radius);

    let around = |center: Vec3, size: Vec3| Box3 { min: center, max: center }.grow(size);
    let (center, half) = around(above, size_above).merge(&around(ahead, size)).center_half_size();
    let hits = nearby(center, half);

    let any = |center: Vec3, size: Vec3, half: Vec3| {
        hits.iter().any(|hit| {
            // The corners in the hit are those of the triangle, but the C++ reads both.
            !passable(hit.dummy & 0x3fff) && box_touches(center, size, &hit.verts) && {
                let tri = &*level.tris.offset(hit.id as isize);
                near_sides(center, side, front, half, &tri.verts.map(|i| *level.verts.add(i as usize)))
            }
        })
    };
    if any(above, size_above, Vec3::new(radius * 0.5, radius * 2.0, radius * 0.7)) {
        Walk::Side
    } else if any(ahead, size, Vec3::new(radius * 0.5, radius, radius * 0.7)) {
        Walk::Yes
    } else {
        Walk::No
    }
}

// ---- coming to rest ----------------------------------------------------------------------

/// `CPHInterpolation::InterpolatePosition`: `t` is 0 for `from`, 1 for `to`.
#[inline]
pub fn position_between(from: Vec3, to: Vec3, t: f32) -> Vec3 {
    from.lerp(to, t)
}

/// `CPHInterpolation::InterpolateRotation`
pub fn rotation_between(from: Quat, to: Quat, t: f32) -> Matrix {
    Matrix::from_quat(from.slerp(to, t))
}

// ---- speeds ------------------------------------------------------------------------------

/// `put_in_range`
#[inline]
pub fn put_in_range(v: Vec3, range: f32) -> Vec3 {
    let sqr = v.square_magnitude();
    if sqr > range * range {
        v.mul(range / sqr.sqrt())
    } else {
        v
    }
}

/// `dVectorLimit`: the vector made as short as `max`, or `None` if it is already.
#[inline]
pub fn limit(v: Vec3, max: f32) -> Option<Vec3> {
    let mag = v.dot(v).sqrt();
    (mag > max).then(|| v.div(mag / max))
}

/// `LimitBoxVelocity`, for a character whose box is changing its size: level and upright speed
/// have limits of their own. The flag tells whether one was reached.
pub fn limit_box_speed(v: Vec3, max_level: f32, max_y: f32) -> (Vec3, bool) {
    let (mut out, mut limited) = (v, false);
    let level = (v.x * v.x + v.z * v.z).sqrt();
    if level > max_level {
        let f = level / max_level;
        (out.x, out.z) = (v.x / f, v.z / f);
        limited = true;
    }
    let up = v.y.abs();
    if up > max_y {
        out.y = v.y / up * max_y;
        limited = true;
    }
    (out, limited)
}

/// `angular_diff`
#[inline]
fn angular(diff: &Matrix, dt: f32) -> Vec3 {
    let (i, j, k) = (diff.i, diff.j, diff.k);
    Vec3::new((k.y - j.z) / 2.0 / dt, (i.z - k.x) / 2.0 / dt, (j.x - i.y) / 2.0 / dt)
}

/// Speed of a movement and of a rotation
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Speed {
    pub linear: Vec3,
    pub angular: Vec3,
}

/// `VelocityToReach`: what takes a body from the pose `now` to the pose `goal` in the time `dt`,
/// within limits. The mass centers move from `center_now` to `center_goal`. The flag tells
/// whether it gets there.
pub fn speed_to_reach(
    now: &Matrix,
    goal: &Matrix,
    center_now: Vec3,
    center_goal: Vec3,
    dt: f32,
    max_linear: f32,
    max_angular: f32,
) -> (Speed, bool) {
    let diff = now.invert().mul_43(goal);
    let dt = if dt < EPS_S { EPS_S } else { dt };
    let linear = center_goal.sub(center_now).mul(1.0 / dt);
    let angular = angular(&diff, dt);
    let in_time = angular.square_magnitude() < max_angular * max_angular && linear.square_magnitude() < max_linear * max_linear;
    (Speed { linear: put_in_range(linear, max_linear), angular: put_in_range(angular, max_angular) }, in_time)
}

// ---- differences of poses ----------------------------------------------------------------

/// Axis and angle of a rotation, zeros for none.
#[inline]
fn axis_angle(m: &Matrix) -> (Vec3, f32) {
    // C++ would go on with a quaternion that was never set.
    let q = Quat::from_matrix(m).unwrap_or(Quat::new(0.0, 0.0, 0.0, 0.0));
    q.axis_angle().unwrap_or((Vec3::ZERO, 0.0))
}

/// `clamp_change`: brings `m` closer to `start`, not further away than `max_linear` and
/// `max_angular`. `None` if it was closer than the two other numbers and may stay as it is.
pub fn clamp_change(
    m: &Matrix,
    start: &Matrix,
    max_linear: f32,
    max_angular: f32,
    near_linear: f32,
    near_angular: f32,
) -> Option<Matrix> {
    let diff = start.invert().mul_43(m);
    let linear = diff.c.magnitude();
    let mut near = linear < near_linear;
    let c = if linear > max_linear { diff.c.mul(max_linear / linear) } else { diff.c };

    let mut q = Quat::from_matrix(&diff).unwrap_or(Quat::new(0.0, 0.0, 0.0, 0.0));
    let (axis, angle) = q.axis_angle().unwrap_or((Vec3::ZERO, 0.0));
    if angle.abs() > max_angular {
        q = Quat::from_axis_angle(axis, if angle < 0.0 { -max_angular } else { max_angular }).normalize();
    }
    if angle.abs() > near_angular {
        near = false;
    }
    (!near).then(|| {
        let mut diff = Matrix::from_quat(q);
        diff.c = c;
        start.mul_43(&diff)
    })
}

/// `get_diff_value`: distance and angle between two poses.
pub fn difference(m0: &Matrix, m1: &Matrix) -> (f32, f32) {
    let diff = m1.invert().mul_43(m0);
    (diff.c.magnitude(), axis_angle(&diff).1.abs())
}

/// `matrix_diff`: the speeds that lead from `m0` to `m1` in the time `dt`.
pub fn speed_between(m0: &Matrix, m1: &Matrix, dt: f32) -> Speed {
    let diff = m0.invert().mul_43(m1);
    Speed { linear: diff.c.mul(1.0 / dt), angular: angular(&diff, dt) }
}

// ---- C interface, only for the test rigs: oracle/common/now/matrix_utils.h ------------------------------

/// `limits`: greatest distance and angle, and the distance and angle that need no change.
///
/// # Safety
/// The pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_clamp_change(m: *mut Matrix, start: *const Matrix, limits: *const [f32; 4]) -> bool {
    let [max_linear, max_angular, near_linear, near_angular] = *limits;
    match clamp_change(&*m, &*start, max_linear, max_angular, near_linear, near_angular) {
        Some(clamped) => {
            *m = clamped;
            false
        }
        None => true,
    }
}

/// # Safety
/// The pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_difference(m0: *const Matrix, m1: *const Matrix, linear: *mut f32, angular: *mut f32) {
    (*linear, *angular) = difference(&*m0, &*m1);
}

/// # Safety
/// The pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_speed_between(m0: *const Matrix, m1: *const Matrix, dt: f32, out: *mut Speed) {
    *out = speed_between(&*m0, &*m1, dt);
}

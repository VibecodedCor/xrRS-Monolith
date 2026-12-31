// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `rotation.cpp`. Quaternions are (s, x, y, z): the angle's part first, then the axis.

use super::super::breaking::Matrix3;
use super::super::maths::{ode_normalize, recip_sqrt};
use super::odemath::plane_space;
use crate::math::{crt, Vec3};

pub type Quaternion = [f32; 4];

/// Rows of a rotation. The fourth number of each row of a [`Matrix3`] is left alone here, as in C++.
pub type Rows = [[f32; 3]; 3];

/// `dRFromAxisAndAngle`
pub fn matrix_from_axis_angle(axis: Vec3, angle: f32) -> Rows {
    matrix_from_quaternion(&quaternion_from_axis_angle(axis, angle))
}

/// `dRFromEulerAngles`
pub fn matrix_from_euler(phi: f32, theta: f32, psi: f32) -> Rows {
    let (sphi, cphi) = (crt::sinf(phi), crt::cosf(phi));
    let (stheta, ctheta) = (crt::sinf(theta), crt::cosf(theta));
    let (spsi, cpsi) = (crt::sinf(psi), crt::cosf(psi));
    [
        [cpsi * ctheta, spsi * ctheta, -stheta],
        [cpsi * stheta * sphi - spsi * cphi, spsi * stheta * sphi + cpsi * cphi, ctheta * sphi],
        [cpsi * stheta * cphi + spsi * sphi, spsi * stheta * cphi - cpsi * sphi, ctheta * cphi],
    ]
}

/// `dRFrom2Axes`: the first column along `a`, the second as close to `b` as it can be. `None` if one of
/// them has no length or they have the same direction.
pub fn matrix_from_2_axes(a: Vec3, b: Vec3) -> Option<Rows> {
    let l = a.square_magnitude().sqrt();
    if l <= 0.0 {
        return None;
    }
    let a = a.mul(1.0 / l);
    let k = a.x * b.x + a.y * b.y + a.z * b.z;
    let b = Vec3::new(b.x - k * a.x, b.y - k * a.y, b.z - k * a.z);
    let l = b.square_magnitude().sqrt();
    if l <= 0.0 {
        return None;
    }
    let b = b.mul(1.0 / l);
    Some([
        [a.x, b.x, -b.y * a.z + a.y * b.z],
        [a.y, b.y, -b.z * a.x + a.z * b.x],
        [a.z, b.z, -b.x * a.y + a.x * b.y],
    ])
}

/// `dRFromZAxis`: the third column along `axis`
pub fn matrix_from_z(axis: Vec3) -> Rows {
    let n = ode_normalize(axis);
    let (p, q) = plane_space(n);
    [[p.x, q.x, n.x], [p.y, q.y, n.y], [p.z, q.z, n.z]]
}

/// `dQFromAxisAndAngle`
pub fn quaternion_from_axis_angle(axis: Vec3, angle: f32) -> Quaternion {
    let l = axis.square_magnitude();
    if l > 0.0 {
        let angle = angle * 0.5;
        let s = crt::cosf(angle);
        let l = crt::sinf(angle) * recip_sqrt(l);
        [s, axis.x * l, axis.y * l, axis.z * l]
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

/// `dQMultiply0`: the turn `c`, then `b`
#[inline]
pub fn multiply0(b: &Quaternion, c: &Quaternion) -> Quaternion {
    [
        b[0] * c[0] - b[1] * c[1] - b[2] * c[2] - b[3] * c[3],
        b[0] * c[1] + b[1] * c[0] + b[2] * c[3] - b[3] * c[2],
        b[0] * c[2] + b[2] * c[0] + b[3] * c[1] - b[1] * c[3],
        b[0] * c[3] + b[3] * c[0] + b[1] * c[2] - b[2] * c[1],
    ]
}

/// `dQMultiply1`: the turn `c`, then `b` backwards
#[inline]
pub fn multiply1(b: &Quaternion, c: &Quaternion) -> Quaternion {
    [
        b[0] * c[0] + b[1] * c[1] + b[2] * c[2] + b[3] * c[3],
        b[0] * c[1] - b[1] * c[0] - b[2] * c[3] + b[3] * c[2],
        b[0] * c[2] - b[2] * c[0] - b[3] * c[1] + b[1] * c[3],
        b[0] * c[3] - b[3] * c[0] - b[1] * c[2] + b[2] * c[1],
    ]
}

/// `dQMultiply2`: the turn `c` backwards, then `b`
#[inline]
pub fn multiply2(b: &Quaternion, c: &Quaternion) -> Quaternion {
    [
        b[0] * c[0] + b[1] * c[1] + b[2] * c[2] + b[3] * c[3],
        -b[0] * c[1] + b[1] * c[0] - b[2] * c[3] + b[3] * c[2],
        -b[0] * c[2] + b[2] * c[0] - b[3] * c[1] + b[1] * c[3],
        -b[0] * c[3] + b[3] * c[0] - b[1] * c[2] + b[2] * c[1],
    ]
}

/// `dQMultiply3`: both backwards, `c` first
#[inline]
pub fn multiply3(b: &Quaternion, c: &Quaternion) -> Quaternion {
    [
        b[0] * c[0] - b[1] * c[1] - b[2] * c[2] - b[3] * c[3],
        -b[0] * c[1] - b[1] * c[0] + b[2] * c[3] - b[3] * c[2],
        -b[0] * c[2] - b[2] * c[0] + b[3] * c[1] - b[1] * c[3],
        -b[0] * c[3] - b[3] * c[0] + b[1] * c[2] - b[2] * c[1],
    ]
}

/// `dRfromQ`
#[inline]
pub fn matrix_from_quaternion(q: &Quaternion) -> Rows {
    let qq1 = 2.0 * q[1] * q[1];
    let qq2 = 2.0 * q[2] * q[2];
    let qq3 = 2.0 * q[3] * q[3];
    [
        [1.0 - qq2 - qq3, 2.0 * (q[1] * q[2] - q[0] * q[3]), 2.0 * (q[1] * q[3] + q[0] * q[2])],
        [2.0 * (q[1] * q[2] + q[0] * q[3]), 1.0 - qq1 - qq3, 2.0 * (q[2] * q[3] - q[0] * q[1])],
        [2.0 * (q[1] * q[3] - q[0] * q[2]), 2.0 * (q[2] * q[3] + q[0] * q[1]), 1.0 - qq1 - qq2],
    ]
}

/// `dQfromR`. From the trace if it is not negative, otherwise from the largest number on the diagonal.
pub fn quaternion_from_matrix(r: &Matrix3) -> Quaternion {
    let at = |row: usize, column: usize| r[row * 4 + column];
    let trace = at(0, 0) + at(1, 1) + at(2, 2);
    if trace >= 0.0 {
        let root = (trace + 1.0).sqrt();
        let s = 0.5 * (1.0 / root);
        return [0.5 * root, (at(2, 1) - at(1, 2)) * s, (at(0, 2) - at(2, 0)) * s, (at(1, 0) - at(0, 1)) * s];
    }
    let largest = if at(1, 1) > at(0, 0) {
        if at(2, 2) > at(1, 1) { 2 } else { 1 }
    } else if at(2, 2) > at(0, 0) {
        2
    } else {
        0
    };
    match largest {
        0 => {
            let root = ((at(0, 0) - (at(1, 1) + at(2, 2))) + 1.0).sqrt();
            let s = 0.5 * (1.0 / root);
            [(at(2, 1) - at(1, 2)) * s, 0.5 * root, (at(0, 1) + at(1, 0)) * s, (at(2, 0) + at(0, 2)) * s]
        }
        1 => {
            let root = ((at(1, 1) - (at(2, 2) + at(0, 0))) + 1.0).sqrt();
            let s = 0.5 * (1.0 / root);
            [(at(0, 2) - at(2, 0)) * s, (at(0, 1) + at(1, 0)) * s, 0.5 * root, (at(1, 2) + at(2, 1)) * s]
        }
        _ => {
            let root = ((at(2, 2) - (at(0, 0) + at(1, 1))) + 1.0).sqrt();
            let s = 0.5 * (1.0 / root);
            [(at(1, 0) - at(0, 1)) * s, (at(2, 0) + at(0, 2)) * s, (at(1, 2) + at(2, 1)) * s, 0.5 * root]
        }
    }
}

/// `dDQfromW`: how fast `q` changes at the turning speed `w`
#[inline]
pub fn quaternion_speed(w: Vec3, q: &Quaternion) -> Quaternion {
    [
        0.5 * (-w.x * q[1] - w.y * q[2] - w.z * q[3]),
        0.5 * (w.x * q[0] + w.y * q[3] - w.z * q[2]),
        0.5 * (-w.x * q[3] + w.y * q[0] + w.z * q[1]),
        0.5 * (w.x * q[2] - w.y * q[1] + w.z * q[0]),
    ]
}

// ---- What C++ calls: src/3rd party/ode/include/ode/rotation.h ------------------------------------

/// The fourth number of each row stays as it is.
unsafe fn write_rows(out: *mut Matrix3, rows: Rows) {
    let out = &mut *out;
    for (row, numbers) in rows.iter().enumerate() {
        out[row * 4..row * 4 + 3].copy_from_slice(numbers);
    }
}

/// # Safety
/// The pointers must be valid.
pub(crate) unsafe fn dRFromZAxis(out: *mut Matrix3, x: f32, y: f32, z: f32) {
    write_rows(out, matrix_from_z(Vec3::new(x, y, z)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_turn() {
        let q = quaternion_from_axis_angle(Vec3::new(0.0, 2.0, 0.0), std::f32::consts::FRAC_PI_2);
        let rows = matrix_from_quaternion(&q);
        assert!((rows[0][2] - 1.0).abs() < 1e-6 && (rows[2][0] + 1.0).abs() < 1e-6);
        let same = multiply1(&q, &q);
        assert!((same[0] - 1.0).abs() < 1e-6 && same[2].abs() < 1e-6);
    }

    #[test]
    fn no_matrix_from_equal_axes() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        assert!(matrix_from_2_axes(x, x).is_none());
        assert!(matrix_from_2_axes(Vec3::new(0.0, 0.0, 0.0), x).is_none());
    }
}

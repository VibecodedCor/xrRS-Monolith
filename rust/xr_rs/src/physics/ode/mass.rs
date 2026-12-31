// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `mass.cpp`, and the two sums of masses that `src/xrPhysics` adds: `dMassSub` and
//! `CPHShell::SmoothElementsInertia`.
//!
//! The C++ also tests whether each mass is possible, but does nothing with the answer in the builds
//! that the game uses (`dNODEBUG`).

use super::super::breaking::{transform, Mass, Matrix3};
use crate::math::Vec3;

/// `M_PI`. A float here, not a double: ODE defines its own.
const PI: f32 = std::f32::consts::PI;

/// A mass with its center in the origin, and the same inertia around every axis but `axis` (0 to 2)
fn round(mass: f32, across: f32, axis: usize, along: f32) -> Mass {
    let mut m = Mass { mass, center: [0.0; 4], inertia: [0.0; 12] };
    for i in 0..3 {
        m.inertia[i * 5] = if i == axis { along } else { across };
    }
    m
}

/// `dMassSetParameters`. `i`: 11, 22, 33, 12, 13, 23
pub fn parameters(mass: f32, center: Vec3, i: &[f32; 6]) -> Mass {
    let [xx, yy, zz, xy, xz, yz] = *i;
    Mass {
        mass,
        center: [center.x, center.y, center.z, 0.0],
        inertia: [xx, xy, xz, 0.0, xy, yy, yz, 0.0, xz, yz, zz, 0.0],
    }
}

/// `dMassSetSphere`
pub fn sphere(density: f32, radius: f32) -> Mass {
    sphere_total((4.0 / 3.0) * PI * radius * radius * radius * density, radius)
}

/// `dMassSetSphereTotal`
pub fn sphere_total(mass: f32, radius: f32) -> Mass {
    let i = 0.4 * mass * radius * radius;
    round(mass, i, 0, i)
}

/// `dMassSetCappedCylinder`: a cylinder with half a sphere at each end. `axis`: 0 to 2
pub fn capsule(density: f32, axis: usize, radius: f32, length: f32) -> Mass {
    let cylinder = PI * radius * radius * length * density;
    let caps = (4.0 / 3.0) * PI * radius * radius * radius * density;
    let across = cylinder * (0.25 * radius * radius + (1.0 / 12.0) * length * length)
        + caps * (0.4 * radius * radius + 0.375 * radius * length + 0.25 * length * length);
    let along = (cylinder * 0.5 + caps * 0.4) * radius * radius;
    round(cylinder + caps, across, axis, along)
}

/// `dMassSetCappedCylinderTotal`
pub fn capsule_total(mass: f32, axis: usize, radius: f32, length: f32) -> Mass {
    let mut m = capsule(1.0, axis, radius, length);
    adjust(&mut m, mass);
    m
}

/// `dMassSetCylinder`
pub fn cylinder(density: f32, axis: usize, radius: f32, length: f32) -> Mass {
    cylinder_total(PI * radius * radius * length * density, axis, radius, length)
}

/// `dMassSetCylinderTotal`
pub fn cylinder_total(mass: f32, axis: usize, radius: f32, length: f32) -> Mass {
    let r2 = radius * radius;
    round(mass, mass * (0.25 * r2 + (1.0 / 12.0) * length * length), axis, mass * 0.5 * r2)
}

/// `dMassSetBox`
pub fn cuboid(density: f32, size: Vec3) -> Mass {
    cuboid_total(size.x * size.y * size.z * density, size)
}

/// `dMassSetBoxTotal`
pub fn cuboid_total(mass: f32, size: Vec3) -> Mass {
    let Vec3 { x, y, z } = size;
    let mut m = round(mass, 0.0, 0, 0.0);
    m.inertia[0] = mass / 12.0 * (y * y + z * z);
    m.inertia[5] = mass / 12.0 * (x * x + z * z);
    m.inertia[10] = mass / 12.0 * (x * x + y * y);
    m
}

/// `dMassAdjust`: the same shape with another mass
pub fn adjust(m: &mut Mass, mass: f32) {
    let scale = mass / m.mass;
    m.mass = mass;
    for row in m.inertia.chunks_exact_mut(4) {
        for number in &mut row[..3] {
            *number *= scale;
        }
    }
}

/// `dCROSSMAT` twice, multiplied: the square of the matrix that makes the cross product with `v`.
/// Its zeros take part, as in C++: that decides what comes of infinite numbers.
fn cross_squared(v: [f32; 3]) -> Matrix3 {
    let [x, y, z] = v;
    let m = [0.0, -z, y, 0.0, z, 0.0, -x, 0.0, -y, x, 0.0, 0.0];
    let mut out = [0.0; 12];
    for column in 0..3 {
        let v = transform(&m, Vec3::new(m[column], m[4 + column], m[8 + column]));
        (out[column], out[4 + column], out[8 + column]) = (v.x, v.y, v.z);
    }
    out
}

/// Makes both halves the same.
fn mirror(i: &mut Matrix3) {
    i[4] = i[1];
    i[8] = i[2];
    i[9] = i[6];
}

/// `dMassTranslate`: the body moves by `way` relative to the point its inertia is about.
pub fn translate(m: &mut Mass, way: Vec3) {
    let c = [m.center[0], m.center[1], m.center[2]];
    let before = cross_squared(c);
    let after = cross_squared([way.x + c[0], way.y + c[1], way.z + c[2]]);
    for i in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
        m.inertia[i] += m.mass * (before[i] - after[i]);
    }
    mirror(&mut m.inertia);
    m.center[0] += way.x;
    m.center[1] += way.y;
    m.center[2] += way.z;
}

/// `dMassRotate`: the body turns around the point its inertia is about.
pub fn rotate(m: &mut Mass, r: &Matrix3) {
    let turned = super::super::breaking::to_world(&m.inertia, r);
    for i in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
        m.inertia[i] = turned[i];
    }
    mirror(&mut m.inertia);
    let c = transform(r, Vec3::new(m.center[0], m.center[1], m.center[2]));
    (m.center[0], m.center[1], m.center[2]) = (c.x, c.y, c.z);
}

/// `dMassAdd`
pub fn add(a: &mut Mass, b: &Mass) {
    let part = 1.0 / (a.mass + b.mass);
    for i in 0..3 {
        a.center[i] = (a.center[i] * a.mass + b.center[i] * b.mass) * part;
    }
    a.mass += b.mass;
    for i in 0..12 {
        a.inertia[i] += b.inertia[i];
    }
}

/// `dMassSub` of `src/xrPhysics/Physics.cpp`: what is left when `b` comes off
pub fn sub(a: &mut Mass, b: &Mass) {
    let part = 1.0 / (a.mass - b.mass);
    for i in 0..3 {
        a.center[i] = (a.center[i] * a.mass - b.center[i] * b.mass) * part;
    }
    a.mass -= b.mass;
    for i in 0..12 {
        a.inertia[i] -= b.inertia[i];
    }
}

/// Mass and inertia times `factor`
pub fn scale(m: &mut Mass, factor: f32) {
    m.mass *= factor;
    for number in &mut m.inertia {
        *number *= factor;
    }
}

/// `CPHShell::SmoothElementsInertia`, for one body: `1 - k` of its own mass and inertia, and
/// `share`, its part of those of all bodies together. Its center stays.
pub fn smooth(m: &mut Mass, share: &Mass, k: f32) {
    let center = m.center;
    scale(m, 1.0 - k);
    add(m, share);
    m.center = center;
}

// ---- What C++ calls: src/3rd party/ode/include/ode/mass.h ------------------------------------

/// # Safety
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_ode() {
        assert_eq!(size_of::<Mass>(), 17 * 4);
    }

    #[test]
    fn there_and_back() {
        let mut m = cuboid(2.0, Vec3::new(1.0, 2.0, 4.0));
        assert_eq!((m.mass, m.inertia[5]), (16.0, 16.0 / 12.0 * 17.0));
        let before = m.inertia;
        translate(&mut m, Vec3::new(1.0, 0.0, 0.0));
        assert!((m.inertia[5] - before[5] - 16.0).abs() < 1e-4);
        assert_eq!(m.center[0], 1.0);
        translate(&mut m, Vec3::new(-1.0, 0.0, 0.0));
        assert!((m.inertia[5] - before[5]).abs() < 1e-4);
    }
}

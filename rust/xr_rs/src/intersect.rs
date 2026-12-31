//! Shared intersection tests, ported from `cl_intersect.h`, of which the engine had three copies.
//!
//! `TestRayTri` is the same arithmetic as the test inside the ray query and lives in
//! [`crate::cdb::ray_tri`], and `IntersectRaySphere` is [`Sphere::intersect_line`]. Comparisons keep
//! the direction they have in C++, because it decides what NaN does.

#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_range_contains)]

use crate::cdb::{ray_tri, Corners};
use crate::math::{Obb, Sphere, Vec3};

/// `MgcSqrDistance`: squared distance from a point to the triangle `orig`, `orig + e0`,
/// `orig + e1`.
pub fn sqr_distance_to_tri(point: Vec3, orig: Vec3, e0: Vec3, e1: Vec3) -> f32 {
    let diff = orig.sub(point);
    let a00 = e0.square_magnitude();
    let a01 = e0.dot(e1);
    let a11 = e1.square_magnitude();
    let b0 = diff.dot(e0);
    let b1 = diff.dot(e1);
    let c = diff.square_magnitude();
    let det = (a00 * a11 - a01 * a01).abs();
    let s = a01 * b1 - a11 * b0;
    let t = a01 * b0 - a00 * b1;

    let at = |s: f32, t: f32| {
        s * (a00 * s + a01 * t + 2.0 * b0) + t * (a01 * s + a11 * t + 2.0 * b1) + c
    };
    let corner = |a: f32, b: f32| a + 2.0 * b + c; // the far end of one edge
    let along = |a: f32, b: f32| b * (-b / a) + c; // somewhere on one edge
    let edge = |a: f32, b: f32| {
        if b >= 0.0 {
            c
        } else if -b >= a {
            corner(a, b)
        } else {
            along(a, b)
        }
    };
    // The same edges again, coming from the regions beyond the third edge.
    let edge_from_far = |a: f32, b: f32, sum: f32| {
        if sum <= 0.0 {
            corner(a, b)
        } else if b >= 0.0 {
            c
        } else {
            along(a, b)
        }
    };
    let across = || a00 - 2.0 * a01 + a11;

    // The regions of the plane around the triangle, numbered as in C++.
    let sqr = if s + t <= det {
        if s < 0.0 {
            if t < 0.0 && b0 < 0.0 {
                // 4
                if -b0 >= a00 {
                    corner(a00, b0)
                } else {
                    along(a00, b0)
                }
            } else {
                edge(a11, b1) // 3, and the other half of 4
            }
        } else if t < 0.0 {
            edge(a00, b0) // 5
        } else {
            let inv = 1.0 / det; // 0: inside
            at(s * inv, t * inv)
        }
    } else if s < 0.0 {
        // 2
        let (tmp0, tmp1) = (a01 + b0, a11 + b1);
        if tmp1 > tmp0 {
            let (numer, denom) = (tmp1 - tmp0, across());
            if numer >= denom {
                corner(a00, b0)
            } else {
                let s = numer / denom;
                at(s, 1.0 - s)
            }
        } else {
            edge_from_far(a11, b1, tmp1)
        }
    } else if t < 0.0 {
        // 6
        let (tmp0, tmp1) = (a01 + b1, a00 + b0);
        if tmp1 > tmp0 {
            let (numer, denom) = (tmp1 - tmp0, across());
            if numer >= denom {
                corner(a11, b1)
            } else {
                let t = numer / denom;
                at(1.0 - t, t)
            }
        } else {
            edge_from_far(a00, b0, tmp1)
        }
    } else {
        // 1
        let numer = a11 + b1 - a01 - b0;
        if numer <= 0.0 {
            corner(a11, b1)
        } else {
            let denom = across();
            if numer >= denom {
                corner(a00, b0)
            } else {
                let s = numer / denom;
                at(s, 1.0 - s)
            }
        }
    };
    sqr.abs()
}

/// `EST_Result`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SphereTri {
    None = 0,
    Intersect = 1,
    /// The whole triangle is inside the sphere.
    Inside = 2,
}

/// `TestSphereTri` for a triangle given as a corner and two edges.
pub fn sphere_tri_edges(sphere: Sphere, orig: Vec3, e0: Vec3, e1: Vec3) -> SphereTri {
    let r_sqr = sphere.r * sphere.r;
    let v0 = orig.sub(sphere.p);
    let corners = [v0, v0.add(e0), v0.add(e1)];
    match corners.iter().filter(|v| v.square_magnitude() <= r_sqr).count() {
        3 => SphereTri::Inside,
        0 if !(sqr_distance_to_tri(sphere.p, orig, e0, e1) < r_sqr) => SphereTri::None,
        _ => SphereTri::Intersect,
    }
}

/// `TestSphereTri` for a triangle given as three corners.
pub fn sphere_tri(sphere: Sphere, p: Corners) -> SphereTri {
    sphere_tri_edges(sphere, *p[0], p[1].sub(*p[0]), p[2].sub(*p[0]))
}

/// `TestSphereOBB`.
pub fn sphere_obb(sphere: Sphere, b: &Obb) -> bool {
    let diff = sphere.p.sub(b.translate);
    let half = [b.halfsize.x, b.halfsize.y, b.halfsize.z];
    // How far the centre is outside the box along each axis, where it is outside at all.
    let mut beyond = [0.0f32; 3];
    let mut count = 0;
    for (axis, half) in b.rotate.axes().into_iter().zip(half) {
        let a = diff.dot(axis).abs();
        if !(a <= half) {
            beyond[count] = a - half;
            count += 1;
        }
    }
    let [x, y, z] = beyond;
    let r = sphere.r;
    match count {
        0 => true,
        1 => x <= r, // not squared: a negative radius never hits here
        2 => x * x + y * y <= r * r,
        _ => x * x + y * y + z * z <= r * r,
    }
}

/// `TestRayOBB`.
pub fn ray_obb(origin: Vec3, dir: Vec3, b: &Obb) -> bool {
    let diff = origin.sub(b.translate);
    let half = [b.halfsize.x, b.halfsize.y, b.halfsize.z];
    let axes = b.rotate.axes();
    let mut along = [0.0f32; 3];
    for (i, axis) in axes.into_iter().enumerate() {
        let w = dir.dot(axis);
        let d = diff.dot(axis);
        along[i] = w.abs();
        // Outside on this axis and not coming closer.
        if d.abs() > half[i] && d * w >= 0.0 {
            return false;
        }
    }
    let cross = dir.cross(diff);
    [(0, 1, 2), (1, 0, 2), (2, 0, 1)]
        .iter()
        .all(|&(i, j, k)| !(cross.dot(axes[i]).abs() > half[j] * along[k] + half[k] * along[j]))
}

// ---- C interface, declared for C++ in src/xrCDB/xr_rs_intersect.h ------------------------

/// Writes `u`, `v` and `range` only on a hit. C++ leaves half-finished numbers there on a miss.
///
/// # Safety
/// Every pointer must be to what the header says, and outputs must not overlap inputs.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_test_ray_tri(
    c: *const Vec3,
    d: *const Vec3,
    p: *const *const Vec3,
    u: *mut f32,
    v: *mut f32,
    range: *mut f32,
    cull: i32,
) -> i32 {
    match ray_tri(*c, *d, corners(p), cull != 0) {
        Some(hit) => {
            (*u, *v, *range) = (hit.u, hit.v, hit.range);
            1
        }
        None => 0,
    }
}

unsafe fn corners<'a>(p: *const *const Vec3) -> Corners<'a> {
    [&**p, &**p.add(1), &**p.add(2)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Matrix33;

    const fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }
    const TRI: [Vec3; 3] = [v(0.0, 0.0, 0.0), v(2.0, 0.0, 0.0), v(0.0, 0.0, 2.0)];
    const CUBE: Obb = Obb { rotate: Matrix33::IDENTITY, translate: Vec3::ZERO, halfsize: Vec3::splat(1.0) };

    #[test]
    fn distance_to_a_triangle() {
        let d = |p: Vec3| sqr_distance_to_tri(p, TRI[0], TRI[1], TRI[2]);
        assert_eq!(d(v(0.5, 3.0, 0.5)), 9.0); // above the middle
        assert_eq!(d(v(-1.0, 0.0, -1.0)), 2.0); // beyond a corner
        assert_eq!(d(v(1.0, 0.0, -2.0)), 4.0); // beyond an edge
        assert_eq!(d(v(2.0, 0.0, 2.0)), 2.0); // beyond the long edge
    }

    #[test]
    fn spheres() {
        let s = Sphere::new;
        assert_eq!(sphere_tri(s(v(0.5, 1.0, 0.5), 0.9), TRI.each_ref()), SphereTri::None);
        assert_eq!(sphere_tri(s(v(0.5, 1.0, 0.5), 1.1), TRI.each_ref()), SphereTri::Intersect);
        assert_eq!(sphere_tri(s(v(0.5, 1.0, 0.5), 9.0), TRI.each_ref()), SphereTri::Inside);
        assert!(sphere_obb(s(v(1.5, 0.0, 0.0), 0.5), &CUBE));
        assert!(!sphere_obb(s(v(1.5, 1.5, 0.0), 0.6), &CUBE));
        assert!(s(v(-5.0, 0.5, 0.0), 1.0).intersect_line(v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)));
    }

    #[test]
    fn rays_and_boxes() {
        assert!(ray_obb(v(-5.0, 0.5, 0.0), v(1.0, 0.0, 0.0), &CUBE));
        assert!(!ray_obb(v(-5.0, 0.5, 0.0), v(-1.0, 0.0, 0.0), &CUBE));
        assert!(!ray_obb(v(-5.0, 1.5, 0.0), v(1.0, 0.0, 0.0), &CUBE));
    }
}

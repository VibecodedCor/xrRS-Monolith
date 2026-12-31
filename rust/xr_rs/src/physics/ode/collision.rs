// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `collision_std.cpp` and `collision_util.cpp`: contacts between spheres, boxes, capsules ("capped
//! cylinders"), planes and rays, and the boxes around them.
//!
//! Odd behaviour of the C++ that is kept on purpose:
//!
//! * where two edges of boxes cross, up to 7 contacts come back, however many the caller asks for;
//! * for two of them, the first box is taken to be where the second one is ([`crossing_edges`]);
//! * capsules that lie side by side are asked for a second contact, and if that fails the first one
//!   is thrown away too.

// The comparisons are written the way C++ has them: that decides what NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::super::cylinder::{Frame, Solid};
use super::super::maths::ode_normalize;
use super::super::tri_collider::Contact;
use crate::math::{crt, Vec3};
use core::arch::x86_64::*;

const PI: f32 = std::f32::consts::PI;

/// Where two shapes touch. `normal` points into the first one, `depth` is how far they overlap. For a
/// ray it is the way along it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub pos: Vec3,
    pub normal: Vec3,
    pub depth: f32,
}

/// The most contacts that two shapes have
pub const MOST: usize = 8;

/// Up to [`MOST`] contacts
pub struct Hits {
    list: [Hit; MOST],
    count: usize,
}

impl Hits {
    fn new() -> Hits {
        Hits { list: [Hit { pos: Vec3::ZERO, normal: Vec3::ZERO, depth: 0.0 }; MOST], count: 0 }
    }
    #[inline(always)]
    fn push(&mut self, pos: Vec3, normal: Vec3, depth: f32) {
        self.list[self.count] = Hit { pos, normal, depth };
        self.count += 1;
    }
    pub fn as_slice(&self) -> &[Hit] {
        &self.list[..self.count]
    }
}

impl From<Option<Hit>> for Hits {
    fn from(hit: Option<Hit>) -> Hits {
        let mut hits = Hits::new();
        if let Some(h) = hit {
            hits.push(h.pos, h.normal, h.depth);
        }
        hits
    }
}

/// A plane: all points with `normal.dot(point) == distance`. What is below it is inside.
#[derive(Clone, Copy)]
pub struct Plane {
    pub normal: Vec3,
    pub distance: f32,
}

/// `dxCCylinder`: its axis is the third column of the rotation. `length` is without its round ends.
pub struct Capsule {
    pub f: Frame,
    pub radius: f32,
    pub length: f32,
}

impl Capsule {
    fn axis(&self) -> Vec3 {
        self.f.col[2]
    }
}

pub struct Ray {
    pub start: Vec3,
    pub dir: Vec3,
    pub length: f32,
}

#[inline(always)]
fn array(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

#[inline(always)]
fn vector(v: [f32; 3]) -> Vec3 {
    Vec3::new(v[0], v[1], v[2])
}

// ---- helpers: collision_util.cpp ---------------------------------------------------------

/// `dCollideSpheres`
pub fn spheres(p1: Vec3, r1: f32, p2: Vec3, r2: f32) -> Option<Hit> {
    let way = p1.sub(p2);
    let d = way.square_magnitude().sqrt();
    if d > r1 + r2 {
        return None;
    }
    if d <= 0.0 {
        return Some(Hit { pos: p1, normal: Vec3::new(1.0, 0.0, 0.0), depth: r1 + r2 });
    }
    let normal = way.mul(1.0 / d);
    let k = 0.5 * (r2 - r1 - d);
    Some(Hit { pos: p1.add(normal.mul(k)), normal, depth: r1 + r2 - d })
}

/// `dLineClosestApproach`: how far along each of two lines the points are that are closest to each
/// other. The directions have the length 1. Both 0 if the lines are almost parallel.
pub fn lines_closest(pa: Vec3, ua: Vec3, pb: Vec3, ub: Vec3) -> (f32, f32) {
    let p = pb.sub(pa);
    let uaub = ua.dot(ub);
    let q1 = ua.dot(p);
    let q2 = -ub.dot(p);
    let d = 1.0 - uaub * uaub;
    if d <= 0.0001 {
        (0.0, 0.0)
    } else {
        let d = 1.0 / d;
        ((q1 + uaub * q2) * d, (uaub * q1 + q2) * d)
    }
}

/// `dClosestLineSegmentPoints`: the points of two pieces of lines that are closest to each other
pub fn segments_closest(a1: Vec3, a2: Vec3, b1: Vec3, b2: Vec3) -> (Vec3, Vec3) {
    // An end of each
    let a1a2 = a2.sub(a1);
    let b1b2 = b2.sub(b1);
    let a1b1 = b1.sub(a1);
    let (da1, db1) = (a1a2.dot(a1b1), b1b2.dot(a1b1));
    if da1 <= 0.0 && db1 >= 0.0 {
        return (a1, b1);
    }
    let a1b2 = b2.sub(a1);
    let (da2, db2) = (a1a2.dot(a1b2), b1b2.dot(a1b2));
    if da2 <= 0.0 && db2 <= 0.0 {
        return (a1, b2);
    }
    let a2b1 = b1.sub(a2);
    let (da3, db3) = (a1a2.dot(a2b1), b1b2.dot(a2b1));
    if da3 >= 0.0 && db3 >= 0.0 {
        return (a2, b1);
    }
    let a2b2 = b2.sub(a2);
    let (da4, db4) = (a1a2.dot(a2b2), b1b2.dot(a2b2));
    if da4 >= 0.0 && db4 <= 0.0 {
        return (a2, b2);
    }

    // An end of one and the middle of the other
    let la = a1a2.dot(a1a2);
    if da1 >= 0.0 && da3 <= 0.0 {
        let along = a1a2.mul(da1 / la);
        if b1b2.dot(a1b1.sub(along)) >= 0.0 {
            return (a1.add(along), b1);
        }
    }
    if da2 >= 0.0 && da4 <= 0.0 {
        let along = a1a2.mul(da2 / la);
        if b1b2.dot(a1b2.sub(along)) <= 0.0 {
            return (a1.add(along), b2);
        }
    }
    let lb = b1b2.dot(b1b2);
    if db1 <= 0.0 && db2 >= 0.0 {
        let along = b1b2.mul(-db1 / lb);
        if a1a2.dot(a1b1.neg().sub(along)) >= 0.0 {
            return (a1, b1.add(along));
        }
    }
    if db3 <= 0.0 && db4 >= 0.0 {
        let along = b1b2.mul(-db3 / lb);
        if a1a2.dot(a2b1.neg().sub(along)) <= 0.0 {
            return (a2, b1.add(along));
        }
    }

    // The middle of both
    let k = a1a2.dot(b1b2);
    let det = la * lb - k * k;
    if det <= 0.0 {
        return (a1, b1);
    }
    let det = 1.0 / det;
    let alpha = (lb * da1 - k * db1) * det;
    let beta = (k * da1 - la * db1) * det;
    (a1.add(a1a2.mul(alpha)), b1.add(b1b2.mul(beta)))
}

/// `dClosestLineBoxPoints`: the points of the piece of a line from `p1` to `p2` and of a box that are
/// closest to each other. `side`: lengths of the sides
///
/// Walks along the line from one plane of a side to the next, until the distance grows again.
pub fn segment_box_closest(p1: Vec3, p2: Vec3, f: &Frame, side: Vec3) -> (Vec3, Vec3) {
    let way = p2.sub(p1);
    let mut s = array(f.local(p1.sub(f.p)));
    let mut v = array(f.local(way));
    // Mirrored, so that the line goes up along every axis
    let mut sign = [1.0f32; 3];
    for i in 0..3 {
        if v[i] < 0.0 {
            s[i] = -s[i];
            v[i] = -v[i];
            sign[i] = -1.0;
        }
    }
    let v2 = v.map(|v| v * v);
    let h = array(side.mul(0.5));

    // On which side of the box the point is, and where along the line that changes next
    let mut region = [0i32; 3];
    let mut next = [2.0f32; 3];
    for i in 0..3 {
        if v[i] > 0.0 {
            if s[i] < -h[i] {
                region[i] = -1;
                next[i] = (-h[i] - s[i]) / v[i];
            } else {
                region[i] = (s[i] > h[i]) as i32;
                next[i] = (h[i] - s[i]) / v[i];
            }
        }
    }

    // How fast the square of the distance grows
    let mut t = 0.0f32;
    let mut growth = 0.0f32;
    for i in 0..3 {
        growth -= (if region[i] != 0 { v2[i] } else { 0.0 }) * next[i];
    }
    if !(growth >= 0.0) {
        loop {
            let mut next_t = 1.0;
            for a in next {
                if a > t && a < 1.0 && a < next_t {
                    next_t = a;
                }
            }
            let mut next_growth = 0.0f32;
            for i in 0..3 {
                next_growth += (if region[i] != 0 { v2[i] } else { 0.0 }) * (next_t - next[i]);
            }
            if next_growth >= 0.0 {
                let m = (next_growth - growth) / (next_t - t);
                t -= growth / m;
                break;
            }
            for i in 0..3 {
                if next[i] == next_t {
                    next[i] = (h[i] - s[i]) / v[i];
                    region[i] += 1;
                }
            }
            t = next_t;
            growth = next_growth;
            if !(t < 1.0) {
                t = 1.0;
                break;
            }
        }
    }

    let mut on_box = [0.0f32; 3];
    for i in 0..3 {
        on_box[i] = sign[i] * (s[i] + t * v[i]);
        if on_box[i] < -h[i] {
            on_box[i] = -h[i];
        } else if on_box[i] > h[i] {
            on_box[i] = h[i];
        }
    }
    (p1.add(way.mul(t)), f.global(vector(on_box)).add(f.p))
}

// ---- box against box ---------------------------------------------------------------------

/// One round of `intersectRectQuad`: what of a shape with `count` corners is not beyond `sign * end` in the
/// direction `dir`. Returns how many corners that has. It stops when there are 8.
#[inline(always)]
fn cut(from: &[[f32; 2]; 8], count: usize, dir: usize, sign: f32, end: f32, to: &mut [[f32; 2]; 8]) -> usize {
    let mut left = 0;
    if count == 0 {
        return 0;
    }
    let other = 1 - dir;
    let line = sign * end;
    let mut point = from[0];
    let mut inside = sign * point[dir] < end;
    for i in 1..=count {
        let following = from[if i < count { i } else { 0 }];
        if inside {
            to[left] = point;
            left += 1;
            if left == 8 {
                return 8;
            }
        }
        let next_inside = sign * following[dir] < end;
        if inside != next_inside {
            to[left][other] =
                point[other] + (following[other] - point[other]) / (following[dir] - point[dir]) * (line - point[dir]);
            to[left][dir] = line;
            left += 1;
            if left == 8 {
                return 8;
            }
        }
        (point, inside) = (following, next_inside);
    }
    left
}

/// `intersectRectQuad`: the corners of what a rectangle, `h` to both sides of the origin, and a shape
/// with four corners have in common. Returns how many of the 8 there are.
pub fn rectangle_and_quad(h: [f32; 2], quad: &[[f32; 2]; 4]) -> ([[f32; 2]; 8], usize) {
    let mut from = [[0.0f32; 2]; 8];
    for (to, corner) in from.iter_mut().zip(quad) {
        // One number at a time: they have only just been written that way.
        *to = [corner[0], corner[1]];
    }
    let mut to = [[0.0f32; 2]; 8];
    let mut count = 4;
    // Cuts off what is outside of one side of the rectangle after the other. After four times it is back in `from`.
    for (dir, sign) in [(0, -1.0f32), (0, 1.0), (1, -1.0), (1, 1.0)] {
        count = cut(&from, count, dir, sign, h[dir], &mut to);
        std::mem::swap(&mut from, &mut to);
        if count == 8 {
            break;
        }
    }
    (from, count)
}

/// `cullPoints`: `m` of the points (at least 2, at most 8), which should be spread out well around their
/// middle. `first` is always the first of them.
pub fn cull_points(p: &[[f32; 2]], m: usize, first: usize) -> [usize; 8] {
    let n = p.len();
    let (cx, cy) = if n == 1 {
        (p[0][0], p[0][1])
    } else if n == 2 {
        (0.5 * (p[0][0] + p[1][0]), 0.5 * (p[0][1] + p[1][1]))
    } else {
        let (mut a, mut cx, mut cy) = (0.0f32, 0.0f32, 0.0f32);
        for i in 0..n - 1 {
            let q = p[i][0] * p[i + 1][1] - p[i + 1][0] * p[i][1];
            a += q;
            cx += q * (p[i][0] + p[i + 1][0]);
            cy += q * (p[i][1] + p[i + 1][1]);
        }
        let last = p[n - 1];
        let q = last[0] * p[0][1] - p[0][0] * last[1];
        let a = 1.0 / (3.0 * (a + q));
        (a * (cx + q * (last[0] + p[0][0])), a * (cy + q * (last[1] + p[0][1])))
    };
    let mut angles = [0.0f32; 8];
    for (angle, p) in angles.iter_mut().zip(p) {
        *angle = crt::atan2f(p[1] - cy, p[0] - cx);
    }

    let mut free = [true; 8];
    free[first] = false;
    let mut chosen = [0; 8];
    chosen[0] = first;
    for j in 1..m {
        let mut wanted = j as f32 * (2.0 * PI / m as f32) + angles[first];
        if wanted > PI {
            wanted -= 2.0 * PI;
        }
        let mut closest = 1e9f32;
        for i in 0..n {
            if free[i] {
                let mut diff = (angles[i] - wanted).abs();
                if diff > PI {
                    diff = 2.0 * PI - diff;
                }
                if diff < closest {
                    closest = diff;
                    chosen[j] = i;
                }
            }
        }
        free[chosen[j]] = false;
    }
    chosen
}

/// The direction in which two boxes overlap the least
struct Least {
    overlap: f32,
    /// 1 to 3: a side of the first box, 4 to 6: of the second one, 7 to 15: across an edge of both
    code: usize,
    /// For 7 to 15, as the first box sees it
    normal: Vec3,
    turned: bool,
}

/// `y, z, x`-like picks of the first three numbers, the fourth stays
macro_rules! pick {
    ($v:expr, $x:literal $y:literal $z:literal) => {
        _mm_shuffle_ps::<{ $x | $y << 2 | $z << 4 | 3 << 6 }>($v, $v)
    };
}

/// `dBoxBox`, first half: tries all 15 directions in which two boxes can be apart. `half1`, `half2`: half the
/// lengths of the sides
///
/// Three directions are done at once. Which of them says first that the boxes are apart does not matter.
#[inline(always)]
fn least_overlap(f1: &Frame, half1: Vec3, f2: &Frame, half2: Vec3) -> Option<Least> {
    const FUDGE: f32 = 1.05;
    let p = f2.p.sub(f1.p);
    // SAFETY: every x86-64 has SSE2.
    unsafe {
        let load = |v: Vec3| _mm_setr_ps(v.x, v.y, v.z, 0.0);
        let all = |x: f32| _mm_set1_ps(x);
        let (add, sub, mul) = (|a, b| _mm_add_ps(a, b), |a, b| _mm_sub_ps(a, b), |a, b| _mm_mul_ps(a, b));
        let abs = |v| _mm_andnot_ps(_mm_set1_ps(-0.0), v);
        let transposed = |[a, b, c]: [__m128; 3]| {
            let (low, high) = (_mm_unpacklo_ps(a, b), _mm_unpackhi_ps(a, b));
            [_mm_movelh_ps(low, c), _mm_shuffle_ps::<0b01_01_11_10>(low, c), _mm_shuffle_ps::<0b10_10_01_00>(high, c)]
        };
        // Whether one of the three says that the boxes are apart
        let apart = |s| _mm_movemask_ps(_mm_cmpgt_ps(s, _mm_setzero_ps())) & 7 != 0;

        let col1 = f1.col.map(load);
        let rows1 = transposed(col1);
        let rows2 = transposed(f2.col.map(load));
        // `local` of three vectors at once
        let into = |rows: &[__m128; 3], x, y, z| add(add(mul(rows[0], x), mul(rows[1], y)), mul(rows[2], z));

        let pp = into(&rows1, all(p.x), all(p.y), all(p.z));
        let r = f1.col.map(|u| into(&rows2, all(u.x), all(u.y), all(u.z)));
        let q = r.map(abs);
        let (a, b) = (half1, half2);
        let (a_all, b_all) = (load(a), load(b));

        let mut least = Least { overlap: f32::NEG_INFINITY, code: 0, normal: Vec3::ZERO, turned: false };
        let mut turned = 0;

        // The sides of the first box, then those of the second one
        let qt = transposed(q);
        let size = add(add(add(a_all, mul(all(b.x), qt[0])), mul(all(b.y), qt[1])), mul(all(b.z), qt[2]));
        let s1 = sub(abs(pp), size);
        if apart(s1) {
            return None;
        }
        let along = into(&rows2, all(p.x), all(p.y), all(p.z));
        let size = add(add(add(mul(all(a.x), q[0]), mul(all(a.y), q[1])), mul(all(a.z), q[2])), b_all);
        let s2 = sub(abs(along), size);
        if apart(s2) {
            return None;
        }

        // The edges of the first box, each across those of the second one
        let (bx, bz) = (pick!(b_all, 1 0 0), pick!(b_all, 2 2 1));
        let ppx = pick!(pp, 0 0 0);
        let ppy = pick!(pp, 1 1 1);
        let ppz = pick!(pp, 2 2 2);
        // Along which way the boxes lie, how large they are that way, and how long that way is
        let edges = |(pi, ri): (__m128, __m128), (pj, rj): (__m128, __m128), (ai, qi): (f32, __m128), (aj, qj): (f32, __m128), own: __m128| {
            let along = sub(mul(pi, ri), mul(pj, rj));
            let size = add(
                add(add(mul(all(ai), qi), mul(all(aj), qj)), mul(bx, pick!(own, 2 2 1))),
                mul(bz, pick!(own, 1 0 0)),
            );
            (along, sub(abs(along), size))
        };
        let across = [
            edges((ppz, r[1]), (ppy, r[2]), (a.y, q[2]), (a.z, q[1]), q[0]),
            edges((ppx, r[2]), (ppz, r[0]), (a.x, q[2]), (a.z, q[0]), q[1]),
            edges((ppy, r[0]), (ppx, r[1]), (a.x, q[1]), (a.y, q[0]), q[2]),
        ];
        if apart(_mm_max_ps(_mm_max_ps(across[0].1, across[1].1), across[2].1)) || across.iter().any(|x| apart(x.1)) {
            return None;
        }

        let numbers = |v| {
            let mut to = [0.0f32; 4];
            _mm_storeu_ps(to.as_mut_ptr(), v);
            to
        };
        for (first, along, s) in [(1, pp, s1), (4, along, s2)] {
            let s = numbers(s);
            for i in 0..3 {
                if s[i] > least.overlap {
                    (least.overlap, least.code, turned) = (s[i], first + i, _mm_movemask_ps(_mm_cmplt_ps(along, _mm_setzero_ps())) >> i & 1);
                }
            }
        }
        for (i, (along, s)) in across.into_iter().enumerate() {
            let (one, other) = [(2, 1), (2, 0), (1, 0)][i];
            let length = _mm_sqrt_ps(add(mul(r[one], r[one]), mul(r[other], r[other])));
            let is_long = _mm_movemask_ps(_mm_cmpgt_ps(length, _mm_setzero_ps()));
            let s = _mm_div_ps(s, length);
            let better = _mm_movemask_ps(_mm_cmpgt_ps(mul(s, all(FUDGE)), all(least.overlap))) & is_long & 7;
            if better == 0 {
                continue;
            }
            let s = numbers(s);
            for j in 0..3 {
                if better >> j & 1 != 0 && s[j] * FUDGE > least.overlap {
                    (least.overlap, least.code, turned) = (s[j], 7 + 3 * i + j, _mm_movemask_ps(_mm_cmplt_ps(along, _mm_setzero_ps())) >> j & 1);
                }
            }
        }
        if least.code > 6 {
            let j = (least.code - 7) % 3;
            let [r1, r2, r3] = r.map(|r| numbers(r)[j]);
            let n = match (least.code - 7) / 3 {
                0 => Vec3::new(0.0, -r3, r2),
                1 => Vec3::new(r3, 0.0, -r1),
                _ => Vec3::new(-r2, r1, 0.0),
            };
            least.normal = n.div(n.square_magnitude().sqrt());
        }
        least.turned = turned != 0;
        (least.code != 0).then_some(least)
    }
}

/// `CrossBoxSide44`: where a line meets the plane of a side of a box, if that is on the side. `axis`: of the
/// box, crosswise to the side, which is on its end `sign`
fn line_meets_side(point: Vec3, dir: Vec3, center: Vec3, f: &Frame, side: Vec3, axis: usize, sign: f32) -> Option<Vec3> {
    let side = array(side);
    let across = f.col[axis];
    let on_plane = center.add(across.mul(side[axis]).div(2.0).mul(sign));
    let length = (point.dot(across) - on_plane.dot(across)) / dir.dot(across);
    let hit = point.sub(dir.mul(length));
    for i in [(axis + 1) % 3, (axis + 2) % 3] {
        if (hit.dot(f.col[i]) - on_plane.dot(f.col[i])).abs() > side[i] / 2.0 {
            return None;
        }
    }
    Some(hit)
}

/// `dBoxBox` for two edges that cross: where they do, and where each edge leaves the other box.
/// `edges`: the axes that the edges go along
fn crossing_edges(f1: &Frame, side1: Vec3, f2: &Frame, side2: Vec3, normal: Vec3, depth: f32, edges: [usize; 2]) -> Hits {
    // The other two axes of a box, first the one that goes more along the normal
    let others = |f: &Frame, edge: usize| {
        let (i, j) = ((edge + 1) % 3, (edge + 2) % 3);
        if normal.dot(f.col[i]).abs() > normal.dot(f.col[j]).abs() { (i, j) } else { (j, i) }
    };
    let (more1, less1) = others(f1, edges[0]);
    let (more2, less2) = others(f2, edges[1]);
    let (half1, half2) = (array(side1.mul(0.5)), array(side2.mul(0.5)));

    // A corner on each edge
    let (mut pa, mut pb) = (f1.p, f2.p);
    for j in 0..3 {
        let sign = if normal.dot(f1.col[j]) > 0.0 { 1.0 } else { -1.0 };
        pa = pa.add(f1.col[j].mul(sign * half1[j]));
        let sign = if normal.dot(f2.col[j]) > 0.0 { -1.0 } else { 1.0 };
        pb = pb.add(f2.col[j].mul(sign * half2[j]));
    }
    let (ua, ub) = (f1.col[edges[0]], f2.col[edges[1]]);
    let (alpha, beta) = lines_closest(pa, ua, pb, ub);
    let on1 = pa.add(ua.mul(alpha));
    let on2 = pb.add(ub.mul(beta));

    let mut hits = Hits::new();
    hits.push(on1.add(on2).mul(0.5), normal, depth);
    let mut leaves = |from: Vec3, dir: Vec3, center: Vec3, f: &Frame, side: Vec3, axis: usize, sign: f32, more: usize| {
        if let Some(at) = line_meets_side(from, dir, center, f, side, axis, sign) {
            let up = f.col[more];
            let depth = depth - (up.dot(at.sub(from)) * up.dot(normal)).abs();
            if depth > 0.0 {
                hits.push(at, normal, depth);
            }
        }
    };
    let sign = if f2.p.sub(on1).dot(f2.col[less2]) > 0.0 { 1.0 } else { -1.0 };
    leaves(on1, ua, f2.p, f2, side2, less2, sign, more2);
    leaves(on1, ua, f2.p, f2, side2, edges[1], 1.0, more2);
    leaves(on1, ua, f2.p, f2, side2, edges[1], -1.0, more2);
    let sign = if f1.p.sub(on2).dot(f1.col[less1]) > 0.0 { 1.0 } else { -1.0 };
    leaves(on2, ub, f1.p, f1, side1, less1, sign, more1);
    // Not a slip here: the C++ has the center of the second box with the sides of the first one.
    leaves(on2, ub, f2.p, f1, side1, edges[0], 1.0, more1);
    leaves(on2, ub, f2.p, f1, side1, edges[0], -1.0, more1);
    hits
}

/// `dCollideBoxBox` with `dBoxBox`. `most`: how many contacts are wanted
pub fn boxes(f1: &Frame, side1: Vec3, f2: &Frame, side2: Vec3, most: usize) -> Hits {
    let (half1, half2) = (side1.mul(0.5), side2.mul(0.5));
    let Some(least) = least_overlap(f1, half1, f2, half2) else {
        return Hits::new();
    };
    let code = least.code;
    let normal = match code {
        1..=3 => f1.col[code - 1],
        4..=6 => f2.col[code - 4],
        _ => f1.global(least.normal),
    };
    let normal = if least.turned { normal.neg() } else { normal };
    let depth = -least.overlap;

    let mut hits = if code > 6 {
        crossing_edges(f1, side1, f2, side2, normal, depth, [(code - 7) / 3, (code - 7) % 3])
    } else if code <= 3 {
        side_and_box(f1, half1, f2, half2, code - 1, normal, most)
    } else {
        side_and_box(f2, half2, f1, half1, code - 4, normal.neg(), most)
    };
    // It points into the second box so far.
    for hit in &mut hits.list[..hits.count] {
        hit.normal = normal.neg();
    }
    hits
}

/// `dBoxBox` for a side of box a against the side of box b that looks at it most. `axis`: of a, crosswise to its
/// side. `normal`: out of a
fn side_and_box(fa: &Frame, half_a: Vec3, fb: &Frame, half_b: Vec3, axis: usize, normal: Vec3, most: usize) -> Hits {
    let mut hits = Hits::new();
    let (sa, sb) = (array(half_a), array(half_b));
    let along = array(fb.local(normal));
    let size = along.map(f32::abs);
    let facing = if size[1] > size[0] {
        if size[1] > size[2] { 1 } else { 2 }
    } else if size[0] > size[2] {
        0
    } else {
        2
    };
    let (a1, a2) = [(1, 2), (0, 2), (0, 1)][facing];
    let (code1, code2) = [(1, 2), (0, 2), (0, 1)][axis];

    // The middle of the side of b, and its corners as the side of a sees them
    let way = fb.p.sub(fa.p);
    let out = fb.col[facing].mul(sb[facing]);
    let center = if along[facing] < 0.0 { way.add(out) } else { way.sub(out) };
    let (c1, c2) = (center.dot(fa.col[code1]), center.dot(fa.col[code2]));
    let m11 = fa.col[code1].dot(fb.col[a1]);
    let m12 = fa.col[code1].dot(fb.col[a2]);
    let m21 = fa.col[code2].dot(fb.col[a1]);
    let m22 = fa.col[code2].dot(fb.col[a2]);
    let (k1, k2, k3, k4) = (m11 * sb[a1], m21 * sb[a1], m12 * sb[a2], m22 * sb[a2]);
    let quad = [
        [c1 - k1 - k3, c2 - k2 - k4],
        [c1 - k1 + k3, c2 - k2 + k4],
        [c1 + k1 + k3, c2 + k2 + k4],
        [c1 + k1 - k3, c2 + k2 - k4],
    ];
    let (mut corners, n) = rectangle_and_quad([sa[code1], sa[code2]], &quad);

    // Back to where that is on the side of b. Only what is inside of a stays.
    let det = 1.0 / (m11 * m22 - m12 * m21);
    let (m11, m12, m21, m22) = (m11 * det, m12 * det, m21 * det, m22 * det);
    let mut points = [(Vec3::ZERO, 0.0f32); 8];
    let mut count = 0;
    for j in 0..n {
        let corner = corners[j];
        let k1 = m22 * (corner[0] - c1) - m12 * (corner[1] - c2);
        let k2 = -m21 * (corner[0] - c1) + m11 * (corner[1] - c2);
        let point = center.add(fb.col[a1].mul(k1)).add(fb.col[a2].mul(k2));
        let depth = sa[axis] - normal.dot(point);
        if depth >= 0.0 {
            points[count] = (point, depth);
            corners[count] = corner;
            count += 1;
        }
    }
    let most = most.min(count).max(1);
    if count <= most {
        for &(point, depth) in &points[..count] {
            hits.push(point.add(fa.p), normal, depth);
        }
        return hits;
    }
    let mut deepest = 0;
    for i in 1..count {
        if points[i].1 > points[deepest].1 {
            deepest = i;
        }
    }
    for &i in &cull_points(&corners[..count], most, deepest)[..most] {
        hits.push(points[i].0.add(fa.p), normal, points[i].1);
    }
    hits
}

// ---- the other pairs: collision_std.cpp --------------------------------------------------

/// `dCollideSphereBox`
pub fn sphere_box(center: Vec3, radius: f32, f: &Frame, side: Vec3) -> Option<Hit> {
    let p = center.sub(f.p);
    let l = array(side.mul(0.5));
    let mut t = array(f.local(p));
    let mut outside = false;
    for i in 0..3 {
        if t[i] < -l[i] {
            t[i] = -l[i];
            outside = true;
        }
        if t[i] > l[i] {
            t[i] = l[i];
            outside = true;
        }
    }
    if !outside {
        // Out through the closest side
        let mut distance = l[0] - t[0].abs();
        let mut closest = 0;
        for i in 1..3 {
            let d = l[i] - t[i].abs();
            if d < distance {
                distance = d;
                closest = i;
            }
        }
        let mut out = [0.0; 3];
        out[closest] = if t[closest] > 0.0 { 1.0 } else { -1.0 };
        return Some(Hit { pos: center, normal: f.global(vector(out)), depth: distance + radius });
    }
    let q = f.global(vector(t));
    let r = p.sub(q);
    let depth = radius - r.dot(r).sqrt();
    if depth < 0.0 {
        return None;
    }
    Some(Hit { pos: q.add(f.p), normal: ode_normalize(r), depth })
}

/// `dCollideSpherePlane`
pub fn sphere_plane(center: Vec3, radius: f32, plane: Plane) -> Option<Hit> {
    let k = center.dot(plane.normal);
    let depth = plane.distance - k + radius;
    (depth >= 0.0).then(|| Hit { pos: center.sub(plane.normal.mul(radius)), normal: plane.normal, depth })
}

/// `dCollideBoxPlane`: up to three corners of the box
pub fn box_plane(f: &Frame, side: Vec3, plane: Plane, most: usize) -> Hits {
    let mut hits = Hits::new();
    let n = plane.normal;
    let side = array(side);
    // The sides along the normal
    let a = [0, 1, 2].map(|i| side[i] * n.dot(f.col[i]));
    let b = a.map(f32::abs);
    let mut depth = plane.distance + 0.5 * (b[0] + b[1] + b[2]) - n.dot(f.p);
    if depth < 0.0 {
        return hits;
    }
    let mut p = f.p;
    for i in 0..3 {
        let half = f.col[i].mul(0.5 * side[i]);
        p = if a[i] > 0.0 { p.sub(half) } else { p.add(half) };
    }
    hits.push(p, n, depth);
    // Two more, along the two sides that go down the least
    let (second, third) = if b[0] < b[1] && !(b[2] < b[0]) {
        (0, if b[1] < b[2] { 1 } else { 2 })
    } else if b[0] < b[1] || b[2] < b[1] {
        (2, if b[0] < b[1] { 0 } else { 1 })
    } else {
        (1, if b[0] < b[2] { 0 } else { 2 })
    };
    for i in [second, third].into_iter().take(most.clamp(1, 3) - 1) {
        depth -= b[i];
        if depth < 0.0 {
            break;
        }
        let along = f.col[i].mul(side[i]);
        hits.push(if a[i] > 0.0 { p.add(along) } else { p.sub(along) }, n, depth);
    }
    hits
}

/// `dCollideCCylinderSphere`
pub fn capsule_sphere(c: &Capsule, center: Vec3, radius: f32) -> Option<Hit> {
    let mut alpha = c.axis().dot(center.sub(c.f.p));
    let half = c.length * 0.5;
    if alpha > half {
        alpha = half;
    }
    if alpha < -half {
        alpha = -half;
    }
    spheres(c.f.p.add(c.axis().mul(alpha)), c.radius, center, radius)
}

/// `dCollideCCylinderBox`
pub fn capsule_box(c: &Capsule, f: &Frame, side: Vec3) -> Option<Hit> {
    let half = c.axis().mul(c.length * 0.5);
    let (on_axis, on_box) = segment_box_closest(c.f.p.add(half), c.f.p.sub(half), f, side);
    spheres(on_axis, c.radius, on_box, 0.0)
}

/// `dCollideCCylinderCCylinder`
pub fn capsules(c1: &Capsule, c2: &Capsule, most: usize) -> Hits {
    let (l1, l2) = (c1.length * 0.5, c2.length * 0.5);
    let (p1, p2) = (c1.f.p, c2.f.p);
    let axis1 = c1.axis();
    let mut axis2 = c2.axis();
    let cos = axis1.dot(axis2);
    if 1.0 - cos * cos < 1e-5 {
        // Side by side: contacts at both ends of the piece where they lie next to each other
        if cos < 0.0 {
            axis2 = axis2.neg();
        }
        let k = axis1.dot(p1.sub(p2));
        let (low1, low2) = (-l1, -l2 - k);
        let (high1, high2) = (l1, l2 - k);
        let low = if low1 > low2 { low1 } else { low2 };
        let high = if high1 < high2 { high1 } else { high2 };
        if low <= high {
            let at = |a: f32| spheres(p1.add(axis1.mul(a)), c1.radius, p2.add(axis2.mul(a + k)), c2.radius);
            if most >= 2 && low < high {
                if let Some(first) = at(low) {
                    if let Some(second) = at(high) {
                        let mut hits = Hits::from(Some(first));
                        hits.push(second.pos, second.normal, second.depth);
                        return hits;
                    }
                }
            }
            return at((low + high) * 0.5).into();
        }
    }
    let (a, b) = (axis1.mul(l1), axis2.mul(l2));
    let (on1, on2) = segments_closest(p1.add(a), p1.sub(a), p2.add(b), p2.sub(b));
    spheres(on1, c1.radius, on2, c2.radius).into()
}

/// `dCollideCCylinderPlane`: one or both ends
pub fn capsule_plane(c: &Capsule, plane: Plane, most: usize) -> Hits {
    let mut hits = Hits::new();
    let sign = if plane.normal.dot(c.axis()) > 0.0 { -1.0 } else { 1.0 };
    let half = c.axis().mul(c.length).mul(0.5).mul(sign);
    let depth = |end: Vec3| plane.distance - end.dot(plane.normal) + c.radius;
    let mut push = |end: Vec3, depth| hits.push(end.sub(plane.normal.mul(c.radius)), plane.normal, depth);
    let (first, second) = (c.f.p.add(half), c.f.p.sub(half));
    // NaN is a contact at the first end but not at the second one.
    let d = depth(first);
    if !(d < 0.0) {
        push(first, d);
        let d = depth(second);
        if most >= 2 && d >= 0.0 {
            push(second, d);
        }
    }
    hits
}

/// `ray_sphere_helper`. `out`: where the ray leaves the sphere, not where it goes in
fn ray_sphere_side(ray: &Ray, center: Vec3, radius: f32, out: bool) -> Option<Hit> {
    let q = ray.start.sub(center);
    let b = q.dot(ray.dir);
    let c = q.dot(q) - radius * radius;
    let k = b * b - c;
    if k < 0.0 {
        return None;
    }
    let k = k.sqrt();
    let mut alpha = if out && c >= 0.0 { -b + k } else { -b - k };
    if alpha < 0.0 {
        if out && c >= 0.0 {
            return None;
        }
        alpha = -b + k;
        if alpha < 0.0 {
            return None;
        }
    }
    if alpha > ray.length {
        return None;
    }
    let pos = ray.start.add(ray.dir.mul(alpha));
    let sign = if c < 0.0 || out { -1.0 } else { 1.0 };
    Some(Hit { pos, normal: ode_normalize(pos.sub(center).mul(sign)), depth: alpha })
}

/// `dCollideRaySphere`
pub fn ray_sphere(ray: &Ray, center: Vec3, radius: f32) -> Option<Hit> {
    ray_sphere_side(ray, center, radius, false)
}

/// `dCollideRayBox`
pub fn ray_box(ray: &Ray, f: &Frame, side: Vec3) -> Option<Hit> {
    let mut s = array(f.local(ray.start.sub(f.p)));
    let mut v = array(f.local(ray.dir));
    // Mirrored, so that the ray goes up along every axis
    let mut sign = [-1.0f32; 3];
    for i in 0..3 {
        if v[i] < 0.0 {
            s[i] = -s[i];
            v[i] = -v[i];
            sign[i] = 1.0;
        }
    }
    let h = array(side.mul(0.5));
    for i in 0..3 {
        if (s[i] < -h[i] && v[i] <= 0.0) || s[i] > h[i] {
            return None;
        }
    }
    if v[0] == 0.0 && v[1] == 0.0 && v[2] == 0.0 {
        return None;
    }
    let (mut low, mut high) = (f32::NEG_INFINITY, f32::INFINITY);
    let (mut low_side, mut high_side) = (0, 0);
    for i in 0..3 {
        if v[i] != 0.0 {
            let k = (-h[i] - s[i]) / v[i];
            if k > low {
                low = k;
                low_side = i;
            }
            let k = (h[i] - s[i]) / v[i];
            if k < high {
                high = k;
                high_side = i;
            }
        }
    }
    if low > high {
        return None;
    }
    let (alpha, n) = if low >= 0.0 { (low, low_side) } else { (high, high_side) };
    if alpha < 0.0 || alpha > ray.length {
        return None;
    }
    Some(Hit { pos: ray.start.add(ray.dir.mul(alpha)), normal: f.col[n].mul(sign[n]), depth: alpha })
}

/// `dCollideRayCCylinder`
pub fn ray_capsule(ray: &Ray, c: &Capsule) -> Option<Hit> {
    let half = c.length * 0.5;
    let axis = c.axis();
    let end = |k: f32| if k < 0.0 { -half } else { half };
    let from_center = ray.start.sub(c.f.p);
    let mut k = axis.dot(from_center);
    let q = axis.mul(k).sub(from_center);
    let cc = q.dot(q) - c.radius * c.radius;

    // Whether the ray starts inside
    let mut inside = false;
    if cc < 0.0 {
        if k < -half {
            k = -half;
        } else if k > half {
            k = half;
        }
        let r = c.f.p.add(axis.mul(k));
        inside = ray.start.sub(r).square_magnitude() < c.radius * c.radius;
    }

    // Against the cylinder without its ends, unless the ray starts above or below it. Then only an end
    // can be hit.
    let cap = if !inside && cc < 0.0 {
        end(k)
    } else {
        let uv = axis.dot(ray.dir);
        let r = axis.mul(uv).sub(ray.dir);
        let a = r.dot(r);
        let b = 2.0 * q.dot(r);
        let k = b * b - 4.0 * a * cc;
        if k < 0.0 {
            if !inside {
                return None;
            }
            end(uv)
        } else {
            let k = k.sqrt();
            let a = 1.0 / (2.0 * a);
            let mut alpha = (-b - k) * a;
            if alpha < 0.0 {
                alpha = (-b + k) * a;
                if alpha < 0.0 {
                    return None;
                }
            }
            if alpha > ray.length {
                return None;
            }
            let pos = ray.start.add(ray.dir.mul(alpha));
            let k = pos.sub(c.f.p).dot(axis);
            if k >= -half && k <= half {
                let sign = if inside { -1.0 } else { 1.0 };
                let normal = pos.sub(c.f.p.add(axis.mul(k))).mul(sign);
                return Some(Hit { pos, normal: ode_normalize(normal), depth: alpha });
            }
            end(k)
        }
    };
    ray_sphere_side(ray, c.f.p.add(axis.mul(cap)), c.radius, inside)
}

/// `dCollideRayPlane`
pub fn ray_plane(ray: &Ray, plane: Plane) -> Option<Hit> {
    let above = plane.distance - plane.normal.dot(ray.start);
    let sign = if above > 0.0 { -1.0 } else { 1.0 };
    let k = plane.normal.dot(ray.dir);
    if k == 0.0 {
        return None;
    }
    let alpha = above / k;
    if alpha < 0.0 || alpha > ray.length {
        return None;
    }
    Some(Hit { pos: ray.start.add(ray.dir.mul(alpha)), normal: plane.normal.mul(sign), depth: alpha })
}

// ---- boxes around them -------------------------------------------------------------------

fn around(p: Vec3, range: Vec3) -> [f32; 6] {
    [p.x - range.x, p.x + range.x, p.y - range.y, p.y + range.y, p.z - range.z, p.z + range.z]
}

/// `dxSphere::computeAABB`
pub fn sphere_bounds(center: Vec3, radius: f32) -> [f32; 6] {
    around(center, Vec3::new(radius, radius, radius))
}

/// `dxBox::computeAABB`
pub fn box_bounds(f: &Frame, side: Vec3) -> [f32; 6] {
    let [a, b, c] = [f.col[0].mul(side.x), f.col[1].mul(side.y), f.col[2].mul(side.z)];
    let range = Vec3::new(a.x.abs() + b.x.abs() + c.x.abs(), a.y.abs() + b.y.abs() + c.y.abs(), a.z.abs() + b.z.abs() + c.z.abs());
    around(f.p, range.mul(0.5))
}

/// `dxCCylinder::computeAABB`
pub fn capsule_bounds(c: &Capsule) -> [f32; 6] {
    let v = c.axis().mul(c.length);
    around(c.f.p, Vec3::new(v.x.abs() * 0.5 + c.radius, v.y.abs() * 0.5 + c.radius, v.z.abs() * 0.5 + c.radius))
}

/// `dxRay::computeAABB`
pub fn ray_bounds(ray: &Ray) -> [f32; 6] {
    let end = ray.start.add(ray.dir.mul(ray.length));
    // By their bits: the processor's minimum and maximum would turn numbers below 1e-38 into 0.
    let pair = |a: f32, b: f32| {
        let (less, a, b) = (a < b, a.to_bits(), b.to_bits());
        let mask = (less as u32).wrapping_neg();
        [(a & mask) | (b & !mask), (b & mask) | (a & !mask)].map(f32::from_bits)
    };
    let [x, y, z] = [pair(ray.start.x, end.x), pair(ray.start.y, end.y), pair(ray.start.z, end.z)];
    [x[0], x[1], y[0], y[1], z[0], z[1]]
}

// ---- for shapes.rs and spaces.rs -----------------------------------------------------------

/// `dSphereClass` and so on: `Geom::kind`
pub(in crate::physics) const SPHERE: u32 = 0;
pub(in crate::physics) const BOX: u32 = 1;
pub(super) const CAPSULE: u32 = 2;
pub(in crate::physics) const PLANE: u32 = 4;
pub(in crate::physics) const RAY: u32 = 5;

fn size(s: &Solid) -> Vec3 {
    Vec3::new(s.size[0], s.size[1], s.size[2])
}

unsafe fn capsule(s: &Solid) -> Capsule {
    Capsule { f: Frame::new(s), radius: s.size[0], length: s.size[1] }
}

unsafe fn ray(s: &Solid) -> Ray {
    Ray { start: *s.pos, dir: Frame::new(s).col[2], length: s.size[0] }
}

/// Writes the contacts and returns how many. `skip`: bytes from one to the next. [`Solid`] says what is in
/// `size`. Capsules have their radius and length there, and every shape but a plane has its rotation.
///
/// # Safety
/// The pointers must be valid, and `contact` must have room for as many as `most`, for boxes at least
/// for 7.
pub unsafe fn collide(shape1: u32, a: &Solid, shape2: u32, b: &Solid, most: i32, contact: *mut Contact, skip: i32) -> i32 {
    let most = most as usize;
    let plane = |s: &Solid| Plane { normal: size(s), distance: s.size[3] };
    let put = |i: usize, hit: &Hit| {
        let to = &mut *contact.byte_offset(i as isize * skip as isize);
        (to.pos[0], to.pos[1], to.pos[2]) = (hit.pos.x, hit.pos.y, hit.pos.z);
        (to.normal[0], to.normal[1], to.normal[2]) = (hit.normal.x, hit.normal.y, hit.normal.z);
        to.depth = hit.depth;
        to.g1 = a.geom;
        to.g2 = b.geom;
    };
    let hit = match (shape1, shape2) {
        (SPHERE, SPHERE) => spheres(*a.pos, a.size[0], *b.pos, b.size[0]),
        (SPHERE, BOX) => sphere_box(*a.pos, a.size[0], &Frame::new(b), size(b)),
        (SPHERE, PLANE) => sphere_plane(*a.pos, a.size[0], plane(b)),
        (CAPSULE, SPHERE) => capsule_sphere(&capsule(a), *b.pos, b.size[0]),
        (CAPSULE, BOX) => capsule_box(&capsule(a), &Frame::new(b), size(b)),
        (RAY, SPHERE) => ray_sphere(&ray(a), *b.pos, b.size[0]),
        (RAY, BOX) => ray_box(&ray(a), &Frame::new(b), size(b)),
        (RAY, CAPSULE) => ray_capsule(&ray(a), &capsule(b)),
        (RAY, PLANE) => ray_plane(&ray(a), plane(b)),
        _ => {
            let hits = match (shape1, shape2) {
                (BOX, BOX) => boxes(&Frame::new(a), size(a), &Frame::new(b), size(b), most),
                (BOX, PLANE) => box_plane(&Frame::new(a), size(a), plane(b), most),
                (CAPSULE, CAPSULE) => capsules(&capsule(a), &capsule(b), most),
                (CAPSULE, PLANE) => capsule_plane(&capsule(a), plane(b), most),
                _ => Hits::new(),
            };
            for (i, hit) in hits.as_slice().iter().enumerate() {
                put(i, hit);
            }
            return hits.count as i32;
        }
    };
    if let Some(hit) = &hit {
        put(0, hit);
    }
    hit.is_some() as i32
}

/// `dInfiniteAABB`
pub(in crate::physics) const ENDLESS: [f32; 6] = [-f32::INFINITY, f32::INFINITY, -f32::INFINITY, f32::INFINITY, -f32::INFINITY, f32::INFINITY];

/// `computeAABB` of any of them
pub(in crate::physics) unsafe fn bounds(shape: u32, a: &Solid) -> [f32; 6] {
    match shape {
        SPHERE => sphere_bounds(*a.pos, a.size[0]),
        BOX => box_bounds(&Frame::new(a), size(a)),
        CAPSULE => capsule_bounds(&capsule(a)),
        PLANE => ENDLESS,
        _ => ray_bounds(&ray(a)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upright(p: Vec3) -> Frame {
        Frame { p, col: [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)] }
    }

    #[test]
    fn a_box_on_a_box() {
        let one = Vec3::new(1.0, 1.0, 1.0);
        let (low, high) = (upright(Vec3::ZERO), upright(Vec3::new(0.25, 0.75, 0.0)));
        let hits = boxes(&high, one, &low, one, 8);
        assert_eq!(hits.count, 4);
        for hit in hits.as_slice() {
            assert_eq!((hit.normal, hit.depth), (Vec3::new(0.0, 1.0, 0.0), 0.25));
        }
        assert_eq!(boxes(&high, one, &low, one, 2).count, 2);
        assert_eq!(boxes(&upright(Vec3::new(0.0, 1.5, 0.0)), one, &low, one, 8).count, 0);
    }

    #[test]
    fn a_ray_into_a_capsule() {
        let c = Capsule { f: upright(Vec3::ZERO), radius: 1.0, length: 2.0 };
        let ray = Ray { start: Vec3::new(-3.0, 0.0, 0.0), dir: Vec3::new(1.0, 0.0, 0.0), length: 5.0 };
        assert_eq!(
            ray_capsule(&ray, &c),
            Some(Hit { pos: Vec3::new(-1.0, 0.0, 0.0), normal: Vec3::new(-1.0, 0.0, 0.0), depth: 2.0 })
        );
    }
}

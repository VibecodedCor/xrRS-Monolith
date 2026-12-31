//! A cylinder against a sphere, box, cylinder, plane or ray, ported from
//! `src/xrPhysics/dcylinder/dCylinder.cpp`. Car wheels, barrels, the legs of actors and stalkers
//! and the shells of monsters are cylinders. A cylinder against the level is in
//! [`super::tri_collider`].
//!
//! The shapes that touch are found by looking for a direction in which they are apart. If there is
//! none, the contact goes along the direction in which they overlap the least. The cylinder's axis
//! is the second column of its rotation.
//!
//! Odd behaviour of the C++ that is kept on purpose:
//!
//! * the number of contacts the caller has room for is not looked at. A place after the last
//!   contact may be written, so there have to be at least four;
//! * for the third side of a box, the direction from its edge to the cylinder is not used: the one
//!   for the second side is, once more ([`with_box`]);
//! * the sine of the angle between two cylinders is taken as the root of 1 - cos, not of
//!   1 - cos * cos;
//! * a ray along the axis divides 0 by 0 and always tries the upper end, also when it runs beside
//!   the cylinder;
//! * the end of a box or cylinder is chosen with `> 0`, so exactly crosswise counts as downwards.
//!
//! `dCylCyl` also has code for the flat end of the second cylinder, which nothing reaches.
//!
//! Every formula keeps the order of operations of the C++, and every comparison its direction.

#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_range_contains)]

use super::maths::ode_normalize;
use super::tri_collider::Contact;
use crate::math::{Vec3, SQRT1_2};
use core::ffi::c_void;

const SIN_PI_3: f32 = 0.866_025_403_784_438_646_763_723_170_752_936_2;
const COS_PI_3: f32 = 0.5;

/// A shape as the C++ side passes it in.
///
/// | shape    | `pos`    | `rot`     | `size`                    |
/// |----------|----------|-----------|---------------------------|
/// | sphere   | center   |           | radius                    |
/// | box      | center   | rotation  | lengths of the sides      |
/// | cylinder | center   | rotation  | radius, length            |
/// | plane    |          |           | normal, distance          |
/// | ray      | start    | direction | length                    |
#[repr(C)]
pub struct Solid {
    pub pos: *const Vec3,
    pub rot: *const f32,
    pub size: [f32; 4],
    pub geom: *const c_void,
}

pub const SPHERE: u32 = 0;
pub const BOX: u32 = 1;
pub const CYLINDER: u32 = 2;
pub const PLANE: u32 = 3;
pub const RAY: u32 = 4;

/// A box or cylinder: center, and the columns of its rotation.
pub struct Frame {
    pub p: Vec3,
    pub col: [Vec3; 3],
}

impl Frame {
    /// # Safety
    /// `pos` and `rot` must be valid.
    #[inline(always)]
    pub unsafe fn new(s: &Solid) -> Frame {
        let r = &*(s.rot as *const [f32; 12]);
        let col = |i: usize| Vec3::new(r[i], r[4 + i], r[8 + i]);
        Frame { p: *s.pos, col: [col(0), col(1), col(2)] }
    }
    /// The matrix transposed times `v`.
    #[inline(always)]
    pub fn local(&self, v: Vec3) -> Vec3 {
        Vec3::new(self.col[0].dot(v), self.col[1].dot(v), self.col[2].dot(v))
    }
    /// The matrix times `v`.
    #[inline(always)]
    pub fn global(&self, v: Vec3) -> Vec3 {
        let [a, b, c] = self.col;
        Vec3::new(
            a.x * v.x + b.x * v.y + c.x * v.z,
            a.y * v.x + b.y * v.y + c.y * v.z,
            a.z * v.x + b.z * v.y + c.z * v.z,
        )
    }
    /// From the axis straight to `q`.
    #[inline(always)]
    fn off_axis(&self, q: Vec3) -> Vec3 {
        let proj = q.dot(self.col[1]) - self.p.dot(self.col[1]);
        q.sub(self.p).sub(self.col[1].mul(proj))
    }
    /// The corner of a box that lies deepest against `dir`.
    #[inline(always)]
    fn corner_against(&self, dir: Vec3, half: Vec3) -> Vec3 {
        let mut at = self.p;
        for (i, half) in [half.x, half.y, half.z].into_iter().enumerate() {
            let sign = if dir.dot(self.col[i]) > 0.0 { -1.0 } else { 1.0 };
            at = at.add(self.col[i].mul(sign * half));
        }
        at
    }
}

#[inline(always)]
fn up_or_down(along: f32) -> f32 {
    if along > 0.0 {
        1.0
    } else {
        -1.0
    }
}

struct Cylinder {
    f: Frame,
    radius: f32,
    half: f32,
}

impl Cylinder {
    #[inline(always)]
    unsafe fn new(s: &Solid) -> Cylinder {
        Cylinder { f: Frame::new(s), radius: s.size[0], half: s.size[1] * 0.5 }
    }
    #[inline(always)]
    fn axis(&self) -> Vec3 {
        self.f.col[1]
    }
    /// The parts of `dir` across the axis, and their length.
    #[inline(always)]
    fn across(&self, dir: Vec3) -> (f32, f32, f32) {
        let (c1, c3) = (dir.dot(self.f.col[0]), dir.dot(self.f.col[2]));
        (c1, c3, (c1 * c1 + c3 * c3).sqrt())
    }
    /// The same, made one long. A direction along the axis has none.
    #[inline(always)]
    fn across_or_none(&self, dir: Vec3) -> (f32, f32, f32) {
        let (c1, c3, len) = self.across(dir);
        if len > 0.0 {
            (c1 / len, c3 / len, len)
        } else {
            (c1, c3, len)
        }
    }
    /// The point of the rim for a direction taken apart by [`Self::across`]. `side` is 1 for the
    /// deepest point along the direction, -1 for the deepest one against it.
    #[inline(always)]
    fn rim(&self, dir: Vec3, c1: f32, c3: f32, side: f32) -> Vec3 {
        let [a, axis, c] = self.f.col;
        let end = up_or_down(dir.dot(axis));
        let step = |at: Vec3, by: Vec3| if side > 0.0 { at.add(by) } else { at.sub(by) };
        let at = step(self.f.p, a.mul(c1 * self.radius));
        let at = step(at, axis.mul(end * self.half));
        step(at, c.mul(c3 * self.radius))
    }
    /// The same rim point, going to the middle of the flat end first. Returns that as well.
    #[inline(always)]
    fn end_and_rim(&self, dir: Vec3, c1: f32, c3: f32, side: f32) -> (Vec3, Vec3) {
        let [a, axis, c] = self.f.col;
        let end = up_or_down(dir.dot(axis));
        let step = |at: Vec3, by: Vec3| if side > 0.0 { at.add(by) } else { at.sub(by) };
        let center = step(self.f.p, axis.mul(end * self.half));
        let at = step(center, a.mul(c1 * self.radius));
        (center, step(at, c.mul(c3 * self.radius)))
    }
    /// How far it reaches along `dir`, in the two parts that the C++ adds in different orders.
    #[inline(always)]
    fn reach(&self, dir: Vec3) -> (f32, f32) {
        let cos = dir.dot(self.axis()).abs();
        let (_, _, sin) = self.across(dir);
        (sin * self.radius, cos * self.half)
    }
}

/// Where the contacts go.
struct Out {
    contact: *mut Contact,
    skip: isize,
    g1: *const c_void,
    g2: *const c_void,
}

impl Out {
    #[inline(always)]
    unsafe fn at(&self, i: i32) -> &mut Contact {
        &mut *self.contact.byte_offset(i as isize * self.skip)
    }
    #[inline(always)]
    unsafe fn put(&self, i: i32, pos: Vec3, depth: f32) {
        let c = self.at(i);
        (c.pos[0], c.pos[1], c.pos[2]) = (pos.x, pos.y, pos.z);
        c.depth = depth;
    }
    /// Writes a contact after the first `count`. It only counts if it is deeper than 0.
    #[inline(always)]
    unsafe fn put_deep(&self, count: &mut i32, pos: Vec3, depth: f32) {
        self.put(*count, pos, depth);
        if depth > 0.0 {
            *count += 1;
        }
    }
    unsafe fn finish(&self, count: i32, normal: Vec3) -> i32 {
        for i in 0..count {
            let c = self.at(i);
            (c.normal[0], c.normal[1], c.normal[2]) = (normal.x, normal.y, normal.z);
            (c.g1, c.g2) = (self.g1, self.g2);
        }
        count
    }
}

/// The direction with the least overlap so far.
struct Least {
    /// Minus the overlap
    s: f32,
    normal: Vec3,
    flip: bool,
    code: u32,
}

impl Least {
    const NONE: Least = Least { s: f32::NEG_INFINITY, normal: Vec3::ZERO, flip: false, code: 0 };

    /// `TEST`: false if the shapes are apart. `between` is the distance of the centers along the
    /// direction and `reach` how far both shapes reach.
    #[inline(always)]
    #[must_use]
    fn overlaps(&mut self, between: f32, reach: f32, normal: Vec3, code: u32) -> bool {
        let s = between.abs() - reach;
        if s > 0.0 {
            return false;
        }
        if s > self.s {
            *self = Least { s, normal, flip: between < 0.0, code };
        }
        true
    }
    /// The same for a direction that is not one long. One of no length is passed over.
    #[inline(always)]
    #[must_use]
    fn overlaps_scaled(&mut self, between: f32, reach: f32, normal: Vec3, code: u32) -> bool {
        let s = between.abs() - reach;
        if s > 0.0 {
            return false;
        }
        let len = normal.magnitude();
        if len > 0.0 {
            let s = s / len;
            if s > self.s {
                *self = Least { s, normal: normal.div(len), flip: between < 0.0, code };
            }
        }
        true
    }
    #[inline(always)]
    fn flipped(&self, normal: Vec3) -> Vec3 {
        if self.flip {
            normal.neg()
        } else {
            normal
        }
    }
}

/// `lineClosestApproach`: how far along each line the two are closest. Halfway between the two
/// points is the contact.
fn between_lines(pa: Vec3, ua: Vec3, pb: Vec3, ub: Vec3) -> Vec3 {
    let p = pb.sub(pa);
    let uaub = ua.dot(ub);
    let q1 = ua.dot(p);
    let q2 = -ub.dot(p);
    let d = 1.0 - uaub * uaub;
    let (alpha, beta) = if d <= 0.0 {
        (0.0, 0.0)
    } else {
        let d = 1.0 / d;
        ((q1 + uaub * q2) * d, (uaub * q1 + q2) * d)
    };
    pa.mad(ua, alpha).add(pb.mad(ub, beta)).mul(0.5)
}

/// `circleIntersection`: a point between two circles, given by center, normal and radius. Both are
/// cut with the line in which their planes meet, and the closest two of the cuts count. A circle
/// that misses the line still gets two points, which is what tells cylinders apart whose rims are
/// about to touch.
fn between_circles(n1: Vec3, cp1: Vec3, r1: f32, n2: Vec3, cp2: Vec3, r2: f32) -> Vec3 {
    let c1 = cp1.dot(n1);
    let c2 = cp2.dot(n2);
    let cos = n1.dot(n2);
    let sin_2 = 1.0 - cos * cos;
    let p1 = (c1 - c2 * cos) / sin_2;
    let p2 = (c2 - c1 * cos) / sin_2;
    let line = n1.mul(p1).add(n2.mul(p2));
    let n = n1.cross(n2);
    let a = n.dot(n);
    let cuts = |center: Vec3, r: f32| {
        let to_line = line.sub(center);
        let b = to_line.dot(n);
        let c = to_line.dot(to_line) - r * r;
        let b_a = b / a;
        let d = b_a * b_a - c;
        let (t1, t2) =
            if d < 0.0 { (-b_a + (-d).sqrt(), -b_a - (-d).sqrt()) } else { (-b_a - d.sqrt(), -b_a + d.sqrt()) };
        (line.mad(n, t1), line.mad(n, t2))
    };
    let (o1, o2) = cuts(cp1, r1);
    let (o3, o4) = cuts(cp2, r2);
    let nearest = |o: Vec3| {
        let (to3, to4) = (o3.sub(o), o4.sub(o));
        let (d3, d4) = (to3.dot(to3), to4.dot(to4));
        if d3 < d4 {
            (d3, o3)
        } else {
            (d4, o4)
        }
    };
    let (d1, near1) = nearest(o1);
    let (d2, near2) = nearest(o2);
    if d1 < d2 {
        o1.add(near1).mul(0.5)
    } else {
        o2.add(near2).mul(0.5)
    }
}

/// The other two points of the triangle on the flat end that starts at the rim point `c1`, `c3`:
/// how far each is along the first and third column.
#[inline(always)]
fn rest_of_triangle(c1: f32, c3: f32, radius: f32) -> [(f32, f32); 2] {
    [
        ((-c1 * COS_PI_3 - c3 * SIN_PI_3) * radius, (-c3 * COS_PI_3 + c1 * SIN_PI_3) * radius),
        ((-c1 * COS_PI_3 + c3 * SIN_PI_3) * radius, (-c3 * COS_PI_3 - c1 * SIN_PI_3) * radius),
    ]
}

/// `dCollideCylS`
unsafe fn with_sphere(cyl: &Cylinder, center: Vec3, sphere_radius: f32, out: &Out) -> i32 {
    let p = center.sub(cyl.f.p);
    let mut least = Least::NONE;
    let axis = cyl.axis();
    if !least.overlaps(p.dot(axis), sphere_radius + cyl.half, axis, 0) {
        return 0;
    }
    let side = ode_normalize(cyl.f.off_axis(center));
    if !least.overlaps(p.dot(side), sphere_radius + cyl.radius, side, 0) {
        return 0;
    }
    // From the rim
    let dir = ode_normalize(p);
    let (c1, c3, len) = cyl.across(dir);
    let edge = cyl.rim(dir, c1 / len, c3 / len, 1.0);
    let dir = ode_normalize(center.sub(edge));
    let (sin, cos) = cyl.reach(dir);
    if !least.overlaps(p.dot(dir), sphere_radius + sin + cos, dir, 0) {
        return 0;
    }
    let normal = least.flipped(least.normal);
    out.put(0, center.sub(normal.mul(sphere_radius)), -least.s);
    out.finish(1, normal.neg())
}

/// `dCollideCylB` with `dCylBox`
unsafe fn with_box(cyl: &Cylinder, other: &Frame, sides: Vec3, out: &Out) -> i32 {
    let (radius, hlz) = (cyl.radius, cyl.half);
    let half = sides.mul(0.5);
    let col = &other.col;
    let p = other.p.sub(cyl.f.p);
    let pp = cyl.f.local(p);
    // rel[i][j]: column i of the cylinder on column j of the box
    let rel = cyl.f.col.map(|c| col.map(|b| c.dot(b)));
    let q = rel.map(|r| r.map(f32::abs));
    let q2 = q[1];
    let mut least = Least::NONE;

    // The flat end against a corner
    if !least.overlaps(pp.y, hlz + half.x * q2[0] + half.y * q2[1] + half.z * q2[2], cyl.axis(), 0) {
        return 0;
    }
    // The rim against a side
    let sin = [
        (q2[2] * q2[2] + q2[1] * q2[1]).sqrt(),
        (q2[2] * q2[2] + q2[0] * q2[0]).sqrt(),
        (q2[1] * q2[1] + q2[0] * q2[0]).sqrt(),
    ];
    for i in 0..3 {
        if !least.overlaps(col[i].dot(p), radius * sin[i] + hlz * q2[i] + half.at(i), col[i], i as u32 + 1) {
            return 0;
        }
    }
    let box_reach = |dir: Vec3, i: usize| (dir.dot(col[i]) * half.at(i)).abs();

    // The round side against a corner, the one closest to the axis
    let corner = other.corner_against(ode_normalize(cyl.f.off_axis(other.p)), half);
    let dir = ode_normalize(cyl.f.off_axis(corner));
    let reach = radius + (box_reach(dir, 0) + box_reach(dir, 1) + box_reach(dir, 2));
    if !least.overlaps(p.dot(dir), reach, dir, 4) {
        return 0;
    }

    // The rim against an edge along each side of the box
    let mut from_edge = Vec3::ZERO;
    for (i, order) in [[1, 0, 2], [0, 1, 2], [1, 2, 0]].into_iter().enumerate() {
        // `from_edge` is the tangent of the side before, for the last one.
        if i < 2 {
            let proj = cyl.f.p.dot(col[i]) - other.p.dot(col[i]);
            from_edge = p.add(col[i].mul(proj));
        }
        from_edge = ode_normalize(from_edge);
        let (cos, sin) = (from_edge.dot(cyl.f.col[0]), from_edge.dot(cyl.f.col[2]));
        from_edge = cyl.f.col[2].mul(cos).sub(cyl.f.col[0].mul(sin));

        let dir = ode_normalize(from_edge.cross(col[i]));
        let (sin, cos) = cyl.reach(dir);
        let reach = sin + cos + (box_reach(dir, order[0]) + box_reach(dir, order[1]) + box_reach(dir, order[2]));
        if !least.overlaps(p.dot(dir), reach, dir, i as u32 + 5) {
            return 0;
        }
    }

    // The round side against an edge
    for (i, (a, b)) in [(1, 2), (0, 2), (0, 1)].into_iter().enumerate() {
        let between = pp.x * rel[2][i] - pp.z * rel[0][i];
        let reach = radius + half.at(a) * q2[b] + half.at(b) * q2[a];
        if !least.overlaps_scaled(between, reach, Vec3::new(rel[2][i], 0.0, -rel[0][i]), i as u32 + 8) {
            return 0;
        }
    }

    let code = least.code;
    let normal = least.flipped(if code > 7 { cyl.f.global(least.normal) } else { least.normal });
    let depth = -least.s;
    let mut count = 1;
    let pos = match code {
        8.. => {
            let (c1, c3, len) = cyl.across(normal);
            let pa = cyl.rim(normal, c1 / len, c3 / len, 1.0);
            between_lines(pa, cyl.axis(), other.corner_against(normal, half), col[code as usize - 8])
        }
        4 => corner,
        0 => other.corner_against(normal, half),
        _ => {
            let (c1, c3, len) = cyl.across(normal);
            let len = if len == 0.0 { 1.0 } else { len };
            let (c1, c3) = (c1 / len, c3 / len);
            let (center, edge) = cyl.end_and_rim(normal, c1, c3, 1.0);
            if code < 4 && sin[code as usize - 1] < SQRT1_2 {
                // Standing on it: two more points of the flat end
                let i = code as usize - 1;
                let center_depth = depth - radius * sin[i];
                for (a1, a3) in rest_of_triangle(c1, c3, radius) {
                    let pos = center.add(cyl.f.col[0].mul(a1)).add(cyl.f.col[2].mul(a3));
                    out.put_deep(&mut count, pos, center_depth + q[0][i] * a1 + q[2][i] * a3);
                }
            }
            edge
        }
    };
    out.put(0, pos, depth);
    out.finish(count, normal.neg())
}

/// `dCollideCylCyl` with `dCylCyl`
unsafe fn with_cylinder(a: &Cylinder, b: &Cylinder, out: &Out) -> i32 {
    let p = b.f.p.sub(a.f.p);
    let pp1 = a.f.local(p);
    let pp2 = b.f.local(p);
    let mut least = Least::NONE;

    // The flat end of the first
    let cos = a.axis().dot(b.axis()).abs();
    let sin = (1.0 - if cos > 1.0 { 1.0 } else { cos }).sqrt();
    if !least.overlaps(pp1.y, a.half + b.radius * sin + b.half * cos, a.axis(), 0) {
        return 0;
    }
    // The round sides
    let dir = ode_normalize(a.axis().cross(b.axis()));
    if !least.overlaps(p.dot(dir), a.radius + b.radius, dir, 6) {
        return 0;
    }
    // The round side of one against the rim of the other, at the point closest to the axis
    let rim_at = |of: &Cylinder, on: &Cylinder, pp: Vec3, side: f32| {
        let dir = ode_normalize(on.f.col[0].mul(pp.x).add(on.f.col[2].mul(pp.z)));
        let (c1, c3, len) = of.across(dir);
        of.rim(dir, c1 / len, c3 / len, side)
    };
    let pb = rim_at(b, a, pp1, -1.0);
    let dir = ode_normalize(a.f.off_axis(pb));
    let (sin, cos) = b.reach(dir);
    if !least.overlaps(p.dot(dir), a.radius + cos + sin, dir, 3) {
        return 0;
    }
    let pa = rim_at(a, b, pp2, 1.0);
    let dir = ode_normalize(b.f.off_axis(pa));
    let (sin, cos) = a.reach(dir);
    if !least.overlaps(p.dot(dir), b.radius + cos + sin, dir, 4) {
        return 0;
    }
    // The rims of the two ends that face each other, across the tangents of both
    let ca = a.f.p.add(a.axis().mul(up_or_down(pp1.y) * a.half));
    let cb = b.f.p.sub(b.axis().mul(up_or_down(pp2.y) * b.half));
    let point = between_circles(a.axis(), ca, a.radius, b.axis(), cb, b.radius);
    let tangent = |c: &Cylinder, center: Vec3| {
        let (c1, c3, _) = c.across(point.sub(center));
        c.f.col[0].mul(c3).sub(c.f.col[2].mul(c1))
    };
    let dir = ode_normalize(tangent(a, ca).cross(tangent(b, cb)));
    let (sin1, cos1) = a.reach(dir);
    let (sin2, cos2) = b.reach(dir);
    if !least.overlaps(p.dot(dir), (cos1 + sin1) + (cos2 + sin2), dir, 5) {
        return 0;
    }

    let normal = least.flipped(least.normal);
    let depth = -least.s;
    let mut count = 1;
    let pos = match least.code {
        3 => pb,
        4 => pa,
        5 => point,
        6 => {
            let (c1, c3, _) = a.across_or_none(normal);
            let pa = a.rim(normal, c1, c3, 1.0);
            let (c1, c3, _) = b.across_or_none(normal);
            let pb = b.rim(normal, c1, c3, -1.0);
            between_lines(pa, a.axis(), pb, b.axis())
        }
        _ => {
            // The second stands or lies on the end of the first: up to three points of its end
            let (c1, c3, len) = b.across_or_none(normal);
            let (center, edge) = b.end_and_rim(normal, c1, c3, -1.0);
            let center_depth = depth - b.radius * len;
            let (q1, q3) = (-normal.dot(b.f.col[0]), -normal.dot(b.f.col[2]));
            for (a1, a3) in rest_of_triangle(c1, c3, 1.0) {
                let (a1, a3) = (-a1 * b.radius, -a3 * b.radius);
                let pos = center.add(b.f.col[0].mul(a1)).add(b.f.col[2].mul(a3));
                out.put_deep(&mut count, pos, center_depth + q1 * a1 + q3 * a3);
            }
            edge
        }
    };
    out.put(0, pos, depth);
    out.finish(count, normal.neg())
}

/// `dCollideCylPlane`
unsafe fn with_plane(cyl: &Cylinder, n: Vec3, d: f32, out: &Out) -> i32 {
    let (radius, hlz) = (cyl.radius, cyl.half);
    let [a, axis, c] = cyl.f.col;
    let cos = n.dot(axis).abs();
    let cos = if cos < 1.0 { cos } else { 1.0 };
    let sin = (1.0 - cos * cos).sqrt();
    let dist = -d + n.dot(cyl.f.p);
    let depth = cos * hlz + sin * radius - dist;
    if depth < 0.0 {
        return 0;
    }
    let (q1, q3, len) = cyl.across(n);
    let q2 = n.dot(axis);
    let len = if len == 0.0 { 1.0 } else { len };
    let a1 = radius * q1 / len;
    let a2 = hlz * q2;
    let a3 = radius * q3 / len;
    let up = axis.mul(if a2 > 0.0 { hlz } else { -hlz });
    let pos = cyl.f.p.sub(a.mul(a1)).sub(c.mul(a3)).sub(up);
    out.put(0, pos, depth);
    let mut count = 1;
    if q2.abs() > SQRT1_2 {
        // Standing
        out.put_deep(&mut count, pos.add(a.mul(2.0 * a1)), depth - (q1 * 2.0 * a1).abs());
        out.put_deep(&mut count, pos.add(c.mul(2.0 * a3)), depth - (q3 * 2.0 * a3).abs());
    } else {
        // Lying
        out.put_deep(&mut count, pos.add(up.mul(2.0)), depth - (q2 * 2.0 * a2).abs());
    }
    out.finish(count, n)
}

/// `dCollideCylRay`
unsafe fn with_ray(cyl: &Cylinder, start: Vec3, dir: Vec3, length: f32, out: &Out) -> i32 {
    let (p, axis, half) = (cyl.f.p, cyl.axis(), cyl.half);
    let end = |k: f32| if k < 0.0 { -half } else { half };
    let cs = start.sub(p);
    let k = axis.dot(cs);
    let q = axis.mul(k).sub(cs);
    let c = q.dot(q) - cyl.radius * cyl.radius;
    let inside = c < 0.0 && !(k < -half || k > half);
    // Which end the ray may go through
    let cap = if !inside && c < 0.0 {
        end(k)
    } else {
        let uv = axis.dot(dir);
        let r = axis.mul(uv).sub(dir);
        let a = r.dot(r);
        let b = 2.0 * q.dot(r);
        let root = b * b - 4.0 * a * c;
        if root < 0.0 {
            // From inside the root is never negative, because c is.
            if !inside {
                return 0;
            }
            end(uv)
        } else {
            let root = root.sqrt();
            let a = 1.0 / (2.0 * a);
            let mut alpha = (-b - root) * a;
            if alpha < 0.0 {
                alpha = (-b + root) * a;
                if alpha < 0.0 {
                    return 0;
                }
            }
            if alpha > length {
                return 0;
            }
            let pos = start.mad(dir, alpha);
            let k = pos.sub(p).dot(axis);
            if k >= -half && k <= half {
                let sign = if inside { -1.0 } else { 1.0 };
                out.put(0, pos, alpha);
                return out.finish(1, ode_normalize(pos.sub(p.add(axis.mul(k))).mul(sign)));
            }
            end(k)
        }
    };
    let q = start.sub(p.add(axis.mul(cap)));
    let slope = dir.dot(axis);
    if slope == 0.0 {
        return 0;
    }
    let alpha = -q.dot(axis) / slope;
    if alpha < 0.0 || alpha > length {
        return 0;
    }
    out.put(0, start.mad(dir, alpha), alpha);
    out.finish(1, axis.mul(if cap < 0.0 { -1.0 } else { 1.0 }))
}

/// A cylinder against another shape of kind `with`. Returns the number of contacts.
///
/// # Safety
/// The pointers in the solids must fit their kind, and there must be room for four contacts, `skip`
/// bytes apart.
pub unsafe fn collide(with: u32, cylinder: &Solid, other: &Solid, contact: *mut Contact, skip: i32) -> i32 {
    let out = Out { contact, skip: skip as isize, g1: cylinder.geom, g2: other.geom };
    let cyl = Cylinder::new(cylinder);
    let size = other.size;
    match with {
        SPHERE => with_sphere(&cyl, *other.pos, size[0], &out),
        BOX => with_box(&cyl, &Frame::new(other), Vec3::new(size[0], size[1], size[2]), &out),
        CYLINDER => with_cylinder(&cyl, &Cylinder::new(other), &out),
        PLANE => with_plane(&cyl, Vec3::new(size[0], size[1], size[2]), size[3], &out),
        _ => with_ray(&cyl, *other.pos, *(other.rot as *const Vec3), size[0], &out),
    }
}

/// `dCylinderAABB`: least and greatest along each axis in turn.
pub fn bounds(pos: Vec3, r: &[f32; 12], radius: f32, length: f32) -> [f32; 6] {
    let mut aabb = [0.0; 6];
    for i in 0..3 {
        let row = &r[i * 4..];
        let range = 0.5 * (row[1] * length).abs() + (row[0] * row[0] + row[2] * row[2]).sqrt() * radius;
        aabb[i * 2] = pos.at(i) - range;
        aabb[i * 2 + 1] = pos.at(i) + range;
    }
    aabb
}

#[cfg(test)]
mod tests {
    use super::*;

    const UPRIGHT: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

    fn run(with: u32, other_pos: Vec3, other_rot: *const f32, size: [f32; 4]) -> (i32, [f32; 3], [f32; 3], f32) {
        const NONE: Contact =
            Contact { pos: [0.0; 4], normal: [0.0; 4], depth: 0.0, g1: core::ptr::null(), g2: core::ptr::null() };
        let null = core::ptr::null();
        let cylinder = Solid { pos: &Vec3::ZERO, rot: UPRIGHT.as_ptr(), size: [1.0, 2.0, 0.0, 0.0], geom: null };
        let other = Solid { pos: &other_pos, rot: other_rot, size, geom: null };
        let mut out = [NONE; 4];
        let count = unsafe { collide(with, &cylinder, &other, out.as_mut_ptr(), size_of::<Contact>() as i32) };
        let [x, y, z, _] = out[0].pos;
        let [i, j, k, _] = out[0].normal;
        (count, [x, y, z], [i, j, k], out[0].depth)
    }

    #[test]
    fn layout_matches_the_engine() {
        assert_eq!(size_of::<Solid>(), 40);
    }

    #[test]
    fn upright_cylinder() {
        let null = core::ptr::null();
        // A ball resting in its upper end
        assert_eq!(
            run(SPHERE, Vec3::new(0.0, 1.25, 0.0), null, [0.5; 4]),
            (1, [0.0, 0.75, 0.0], [-0.0, -1.0, -0.0], 0.25)
        );
        assert_eq!(run(SPHERE, Vec3::new(0.0, 1.75, 0.0), null, [0.5; 4]).0, 0);
        // The ground a quarter above its lower end: it stands on three points
        let (count, _, normal, depth) = run(PLANE, Vec3::ZERO, null, [0.0, 1.0, 0.0, -0.75]);
        assert_eq!((count, normal, depth), (3, [0.0, 1.0, 0.0], 0.25));
        // A ray from the side
        let dir = Vec3::new(-1.0, 0.0, 0.0);
        assert_eq!(
            run(RAY, Vec3::new(3.0, 0.5, 0.0), &dir.x, [5.0; 4]),
            (1, [1.0, 0.5, 0.0], [1.0, 0.0, 0.0], 2.0)
        );
        assert_eq!(bounds(Vec3::ZERO, &UPRIGHT, 1.0, 4.0), [-1.0, 1.0, -2.0, 2.0, -1.0, 1.0]);
    }
}

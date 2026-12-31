//! A sphere, box or cylinder against the triangles of the level, ported from
//! `src/xrPhysics/tri-colliderknoopc`. This is where everything that lies, rolls or walks on the
//! ground gets its contacts from.
//!
//! [`collide`] is `dcTriListCollider::CollideSphere`, `CollideBox` and `CollideCylinder` together
//! with `dSortTriPrimitiveCollide`:
//!
//! 1. The triangles near the shape are looked up. The list is kept with the shape and used again
//!    until the shape leaves the box it was made for.
//! 2. Triangles that have the shape's center in front of them give contacts one by one.
//! 3. Of the triangles that have the center behind them, the least deep one becomes the triangle
//!    the shape is pushed out of ("negative"), and so does the least deep passable one, such as
//!    water ("b negative"). Both are remembered between steps.
//!
//! Odd behaviour of the C++ that is kept on purpose:
//!
//! * the marks for corners and edges that already gave a contact are not cleared between calls,
//!   so a mark can be left from another shape. They belong to the level: [`super::shapes`];
//! * a cylinder touching the third corner with its flat end gets the second corner as contact;
//! * `circleLineIntersection` reads the cylinder's axis along the wrong direction of the matrix,
//!   and with it one of the unused elements;
//! * the axis from an edge to a cylinder always starts at the first corner of the triangle.
//!
//! Every formula keeps the order of operations of the C++, and every comparison its direction.

// The comparisons are written the way C++ has them on purpose.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_range_contains, clippy::too_many_arguments)]

use super::maths::{accurate_normalize, recip_sqrt};
use crate::cdb::Tri;
use crate::math::{Box3, Vec3, EPS_L, EPS_S, SQRT1_2};
use core::arch::x86_64::*;
use core::ffi::c_void;

const SIN_PI_3: f32 = 0.866_025_403_784_438_646_763_723_170_752_936_2;
const COS_PI_3: f32 = 0.5;

/// The box around a shape is made larger by this many seconds of its movement.
const LOOK_AHEAD: f32 = 0.04;

// ---- what the C++ side passes in ---------------------------------------------------------

/// `dContactGeom`. The fourth number of a vector is not used and never written.
#[repr(C)]
pub struct Contact {
    pub pos: [f32; 4],
    pub normal: [f32; 4],
    pub depth: f32,
    pub g1: *const c_void,
    pub g2: *const c_void,
}

/// From a `dContactGeom` back to the `dSurfaceParameters` of its `dContact`, whose first field is
/// `mode`.
const SURFACE_BEFORE_GEOM: usize = 48;

/// The moving shape. `size` is the radius, or the lengths of the sides, or radius and length.
#[repr(C)]
pub struct Body {
    pub shape: u32,
    pub size: [f32; 3],
    pub pos: *const [f32; 3],
    pub rot: *const [f32; 12],
    /// Null for a box without a body.
    pub velocity: *const [f32; 3],
    pub geom: *const c_void,
    pub level: *const c_void,
}

pub const SPHERE: u32 = 0;
pub const BOX: u32 = 1;
pub const CYLINDER: u32 = 2;

/// Where the shape's `dxGeomUserData` keeps what this code remembers between steps.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Memory {
    /// Minus infinity if there is none.
    pub last_pos: *mut Vec3,
    pub pushing_neg: *mut bool,
    pub pushing_b_neg: *mut bool,
    pub neg_tri: *mut *const Tri,
    pub b_neg_tri: *mut *const Tri,
    pub tri_material: *mut u16,
    pub last_aabb_pos: *mut Vec3,
    pub last_aabb_size: *mut Vec3,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Level {
    pub tris: *const Tri,
    pub verts: *const Vec3,
}

/// What [`collide`] asks of the engine.
#[allow(clippy::missing_safety_doc)]
pub trait Host {
    /// The numbers of the triangles near the shape, and one byte of marks for each. With `look_up`,
    /// they are first looked up again, in a box of half this size. Both must stay until [`collide`] is done.
    unsafe fn nearby(&self, look_up: Option<Vec3>) -> (*const [i32], *mut u8);
    /// Whether the material lets things through.
    unsafe fn passable(&self, material: u32) -> bool;
    /// The shape's own contact callback, if it has one.
    unsafe fn contact(&self, tri: *const Tri, contact: *mut Contact);
}

// ---- small tests -------------------------------------------------------------------------

#[inline(always)]
fn material(tri: &Tri) -> u32 {
    tri.dummy & 0x3fff
}

#[inline(always)]
fn sign_of(negative: bool) -> f32 {
    if negative {
        -1.0
    } else {
        1.0
    }
}

/// `Triangle`
#[derive(Clone, Copy)]
struct Triangle {
    side0: Vec3,
    side1: Vec3,
    norm: Vec3,
    /// From the shape's center to the plane, negative behind it.
    dist: f32,
    pos: f32,
    depth: f32,
    tri: *const Tri,
}

impl Triangle {
    const NONE: Triangle = Triangle {
        side0: Vec3::ZERO,
        side1: Vec3::ZERO,
        norm: Vec3::ZERO,
        dist: 0.0,
        pos: 0.0,
        depth: 0.0,
        tri: core::ptr::null(),
    };

    /// `CalculateTri`
    #[inline(always)]
    fn new(tri: *const Tri, p: Vec3, v: &[Vec3; 3]) -> Triangle {
        let side0 = v[1].sub(v[0]);
        let side1 = v[2].sub(v[1]);
        let norm = side0.cross(side1).normalize();
        let pos = v[0].dot(norm);
        Triangle { side0, side1, norm, dist: p.dot(norm) - pos, pos, depth: 0.0, tri }
    }

    /// `TriContainPoint`: whether the point is above or below the triangle.
    #[inline(always)]
    fn contains(&self, v: &[Vec3; 3], p: Vec3) -> bool {
        let before = |side: Vec3, v: Vec3| {
            let cross = self.norm.cross(side);
            cross.dot(p) < cross.dot(v)
        };
        !before(self.side0, v[0]) && !before(self.side1, v[1]) && !before(v[0].sub(v[2]), v[2])
    }
}

/// `PlanePoint`: where the way from `from` to `to` crosses the plane.
#[inline(always)]
fn plane_point(tri: &Triangle, from: Vec3, to: Vec3, from_dist: f32) -> Vec3 {
    let mul = from_dist / (tri.dist - from_dist);
    from.sub(to.sub(from).mul(mul))
}

/// How far the point is before the triangle, and which way that faces
pub(super) fn before(p: Vec3, corners: &[Vec3; 3]) -> (Vec3, f32) {
    let t = Triangle::new(core::ptr::null(), p, corners);
    (t.norm, t.dist)
}

/// `planeBoxOverlap`
#[inline(always)]
fn plane_overlaps_box(normal: Vec3, d: f32, half: Vec3) -> bool {
    let r = (half.x * normal.x).abs() + (half.y * normal.y).abs() + (half.z * normal.z).abs();
    d > -r && d < r
}

/// Three numbers and a zero
///
/// # Safety
/// The pointer must be valid.
#[inline(always)]
unsafe fn load(v: *const Vec3) -> __m128 {
    _mm_movelh_ps(_mm_castpd_ps(_mm_load_sd(v.cast())), _mm_load_ss(&(*v).z))
}

/// `aabb_tri_aabb`: the quick test, without the edges.
#[inline(always)]
pub fn box_may_touch(center: Vec3, half: Vec3, v: &[Vec3; 3]) -> bool {
    // SAFETY: the pointers come from references.
    unsafe { may_touch(load(&center), load(&half), [load(&v[0]), load(&v[1]), load(&v[2])]) }
}

/// [`box_may_touch`]. Every triangle near a shape comes through here, so it does all axes at once.
#[inline(always)]
unsafe fn may_touch(center: __m128, half: __m128, v: [__m128; 3]) -> bool {
    let v = v.map(|v| _mm_sub_ps(v, center));
    let minus = _mm_xor_ps(half, _mm_set1_ps(-0.0));
    let below = _mm_and_ps(_mm_and_ps(_mm_cmplt_ps(v[0], minus), _mm_cmplt_ps(v[1], minus)), _mm_cmplt_ps(v[2], minus));
    let above = _mm_and_ps(_mm_and_ps(_mm_cmpgt_ps(v[0], half), _mm_cmpgt_ps(v[1], half)), _mm_cmpgt_ps(v[2], half));
    if _mm_movemask_ps(_mm_or_ps(below, above)) & 7 != 0 {
        return false;
    }
    let (a, b) = (_mm_sub_ps(v[1], v[0]), _mm_sub_ps(v[2], v[1]));
    let yzx = |v: __m128| _mm_shuffle_ps::<0b11_00_10_01>(v, v);
    let zxy = |v: __m128| _mm_shuffle_ps::<0b11_01_00_10>(v, v);
    let normal = _mm_sub_ps(_mm_mul_ps(yzx(a), zxy(b)), _mm_mul_ps(zxy(a), yzx(b)));
    // `plane_overlaps_box`: both sums start with x, in the first and the second place.
    let reach = _mm_andnot_ps(_mm_set1_ps(-0.0), _mm_mul_ps(half, normal));
    let along = _mm_mul_ps(_mm_xor_ps(normal, _mm_set1_ps(-0.0)), v[0]);
    let xy = _mm_unpacklo_ps(reach, along);
    let z = _mm_unpackhi_ps(reach, along);
    let sums = _mm_add_ps(_mm_add_ps(xy, _mm_movehl_ps(xy, xy)), z);
    let d = _mm_shuffle_ps::<1>(sums, sums);
    _mm_comigt_ss(d, _mm_xor_ps(sums, _mm_set_ss(-0.0))) != 0 && _mm_comilt_ss(d, sums) != 0
}

/// `__aabb_tri`
pub fn box_touches(center: Vec3, half: Vec3, corners: &[Vec3; 3]) -> bool {
    let v = corners.map(|v| v.sub(center));
    let apart = |a: f32, b: f32, c: f32, half: f32| {
        let (mut min, mut max) = (a, a);
        if b < min {
            min = b;
        }
        if b > max {
            max = b;
        }
        if c < min {
            min = c;
        }
        if c > max {
            max = c;
        }
        min > half || max < -half
    };
    if apart(v[0].x, v[1].x, v[2].x, half.x)
        || apart(v[0].y, v[1].y, v[2].y, half.y)
        || apart(v[0].z, v[1].z, v[2].z, half.z)
    {
        return false;
    }
    let e0 = v[1].sub(v[0]);
    let e1 = v[2].sub(v[1]);
    let normal = e0.cross(e1);
    if !plane_overlaps_box(normal, normal.neg().dot(v[0]), half) {
        return false;
    }

    // The nine axes across an edge of each. The two corners are the ones that differ along it.
    let outside = |a: f32, b: f32, rad: f32| {
        let (min, max) = if a > b { (b, a) } else { (a, b) };
        min > rad || max < -rad
    };
    let on_x = |e: Vec3, a: Vec3, b: Vec3| {
        outside(e.z * a.y - e.y * a.z, e.z * b.y - e.y * b.z, e.z.abs() * half.y + e.y.abs() * half.z)
    };
    let on_y = |e: Vec3, a: Vec3, b: Vec3| {
        outside(e.x * a.z - e.z * a.x, e.x * b.z - e.z * b.x, e.z.abs() * half.x + e.x.abs() * half.z)
    };
    let on_z = |e: Vec3, a: Vec3, b: Vec3| {
        outside(e.y * a.x - e.x * a.y, e.y * b.x - e.x * b.y, e.y.abs() * half.x + e.x.abs() * half.y)
    };
    if on_x(e0, v[0], v[2]) || on_y(e0, v[0], v[2]) || on_z(e0, v[1], v[2]) {
        return false;
    }
    if on_x(e1, v[0], v[2]) || on_y(e1, v[0], v[2]) || on_z(e1, v[0], v[1]) {
        return false;
    }
    let e2 = corners[0].sub(corners[2]);
    !(on_x(e2, v[0], v[1]) || on_y(e2, v[0], v[1]) || on_z(e2, v[1], v[2]))
}

/// Direction and depth of a sphere's contact at `off` from the center.
#[inline(always)]
fn sphere_hit(off: Vec3, sqr: f32, radius: f32) -> (Vec3, f32) {
    let mag = sqr.sqrt();
    let norm = if mag > 0.0 { off.div(mag) } else { Vec3::new(0.0, 1.0, 0.0) };
    (norm, radius - mag)
}

/// `FragmentonSphereTest`
#[inline]
fn edge_sphere(center: Vec3, radius: f32, a: Vec3, b: Vec3) -> Option<(Vec3, f32)> {
    let v = b.sub(a);
    let t = -a.sub(center).dot(v) / v.dot(v);
    if t < 0.0 || t > 1.0 {
        return None;
    }
    let off = center.sub(a.mad(v, t));
    let sqr = off.dot(off);
    if sqr > radius * radius {
        return None;
    }
    Some(sphere_hit(off, sqr, radius))
}

/// `PointSphereTest`
#[inline]
fn point_sphere(center: Vec3, radius: f32, p: Vec3) -> Option<(Vec3, f32)> {
    let off = center.sub(p);
    let sqr = off.dot(off);
    if sqr > radius * radius {
        return None;
    }
    Some(sphere_hit(off, sqr, radius))
}

/// `CrossProjLine14`: the point of the edge from `p1` that is closest to the line through `p2`, if
/// it is on the edge and not further than `half` along the line.
#[inline]
fn edge_line(p1: Vec3, edge: Vec3, p2: Vec3, line: Vec3, half: f32) -> Option<Vec3> {
    let ac = p1.sub(p2);
    let along = line.dot(edge);
    let edge_2 = edge.dot(edge);
    let factor = edge_2 - along * along;
    if factor == 0.0 {
        return None;
    }
    let ac_edge = edge.dot(ac);
    let ac_line = ac.dot(line);
    let t1 = (ac_line * along - ac_edge) / factor;
    if t1 < 0.0 || t1 > 1.0 {
        return None;
    }
    let t2 = (ac_edge * along - ac_line * edge_2) / factor;
    if t2 > half || t2 < -half {
        return None;
    }
    Some(p1.mad(edge, t1))
}

/// `cylinderCrossesLine`: `dir` is the direction of the edge from `v0` to `v1`.
#[inline]
fn axis_edge(p: Vec3, axis: Vec3, half: f32, v0: Vec3, v1: Vec3, dir: Vec3) -> Option<Vec3> {
    let cos = dir.dot(axis);
    if !(cos.abs() < 1.0) {
        return None;
    }
    let sin2 = 1.0 - cos * cos;
    let vp = v0.sub(p);
    let c1 = vp.dot(dir);
    let c2 = vp.dot(axis);
    let t = (c2 * cos - c1) / sin2;
    let q = (c2 - c1 * cos) / sin2;
    if q.abs() > half {
        return None;
    }
    let edge = v1.sub(v0);
    if t * t > edge.dot(edge) {
        return None;
    }
    Some(v0.mad(dir, t))
}

/// `circleLineIntersection`: which of the two points where a line enters and leaves the sphere is
/// further along the axis. False if the line misses the sphere.
///
/// `cn` is three neighbours in the matrix from the axis' first element on. The C++ means the axis
/// there, but only the second use of it steps from row to row.
#[inline]
fn circle_line(cn: Vec3, axis: Vec3, center: Vec3, r: f32, dir: Vec3, p: Vec3, sign: f32) -> (bool, Vec3) {
    let lc = p.sub(center);
    let a = dir.dot(dir);
    let b = lc.dot(dir);
    let c = lc.dot(lc) - r * r;
    let b_a = b / a;
    let d = b_a * b_a - c;
    if d < 0.0 {
        return (false, p.sub(dir.mul(b)));
    }
    let first = p.mad(dir, -b_a - d.sqrt());
    let second = p.mad(dir, -b_a + d.sqrt());
    let center_at = sign * cn.dot(center);
    let dist1 = sign * axis.dot(first) - center_at;
    let dist2 = sign * axis.dot(second) - center_at;
    (true, if dist1 < dist2 { first } else { second })
}

/// `normalize_if_possible`
#[inline(always)]
fn normalize_if_possible(v: Vec3) -> Option<Vec3> {
    let sqr = v.dot(v);
    if sqr < EPS_S {
        return None;
    }
    Some(v.mul(recip_sqrt(sqr)))
}

// ---- marks and contacts ------------------------------------------------------------------

/// Marks of a triangle: corner or edge number i already gave a contact with a neighbour
/// (`fl_engaged_v0` and the others).
const CORNER: u8 = 1;
const EDGE: u8 = 1 << 3;

/// The triangles near the shape and their marks, looking at number `at`.
struct Nearby<'a> {
    ids: &'a [i32],
    marks: *mut u8,
    at: usize,
    tris: *const Tri,
}

impl Nearby<'_> {
    #[inline(always)]
    unsafe fn marked(&self, bits: u8) -> bool {
        *self.marks.add(self.at) & bits != 0
    }

    #[inline(always)]
    unsafe fn mark_later(&self, bits: impl Fn(&[u32; 3]) -> u8) {
        for (i, &id) in self.ids.iter().enumerate().skip(self.at + 1) {
            *self.marks.add(i) |= bits(&(*self.tris.offset(id as isize)).verts);
        }
    }

    /// `VxToGlClTriState`
    unsafe fn mark_corner(&self, v: u32) {
        self.mark_later(|t| {
            (t[0] == v) as u8 * CORNER | (t[1] == v) as u8 * (CORNER << 1) | (t[2] == v) as u8 * (CORNER << 2)
        })
    }

    /// `SideToGlClTriState`: the neighbour has the edge in the other direction.
    unsafe fn mark_edge(&self, v0: u32, v1: u32) {
        self.mark_later(|t| {
            (t[0] == v1 && t[1] == v0) as u8 * EDGE
                | (t[1] == v1 && t[2] == v0) as u8 * (EDGE << 1)
                | (t[2] == v1 && t[0] == v0) as u8 * (EDGE << 2)
        })
    }
}

/// The caller's array of contacts from some place on: `CONTACT(contact, i * skip)`.
#[derive(Clone, Copy)]
struct Out {
    first: *mut u8,
    skip: isize,
}

impl Out {
    #[inline(always)]
    fn at(self, i: i32) -> *mut Contact {
        self.first.wrapping_offset(i as isize * self.skip) as *mut Contact
    }
    #[inline(always)]
    fn from(self, i: i32) -> Out {
        Out { first: self.at(i) as *mut u8, ..self }
    }
    #[inline(always)]
    unsafe fn set_pos(self, i: i32, p: Vec3) {
        *(&raw mut (*self.at(i)).pos as *mut Vec3) = p;
    }
    #[inline(always)]
    unsafe fn pos(self, i: i32) -> Vec3 {
        *(&raw const (*self.at(i)).pos as *const Vec3)
    }
    #[inline(always)]
    unsafe fn set_normal(self, i: i32, n: Vec3) {
        *(&raw mut (*self.at(i)).normal as *mut Vec3) = n;
    }
    #[inline(always)]
    unsafe fn set_depth(self, i: i32, depth: f32) {
        (*self.at(i)).depth = depth;
    }
    #[inline(always)]
    unsafe fn set_mode(self, i: i32, material: u32) {
        *((self.at(i) as *mut u8).sub(SURFACE_BEFORE_GEOM) as *mut i32) = material as i32;
    }
}

// ---- the shapes --------------------------------------------------------------------------

struct Collider<'a, H> {
    host: &'a H,
    body: &'a Body,
    memory: Memory,
    /// Position and matrix of the shape. `col[i]` is `R + i` in steps of 4: axis i of the shape.
    p: Vec3,
    r: [f32; 12],
    col: [Vec3; 3],
}

impl<H: Host> Collider<'_, H> {
    /// `Proj`: how far the shape reaches along the normal from its center.
    #[inline]
    fn reach(&self, normal: Vec3) -> f32 {
        let size = self.body.size;
        match self.body.shape {
            SPHERE => size[0],
            BOX => self.box_reach(normal, [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5]),
            _ => self.cylinder_reach(normal, size[0], size[1] * 0.5),
        }
    }

    #[inline(always)]
    fn box_reach(&self, normal: Vec3, half: [f32; 3]) -> f32 {
        let side = |i: usize| (normal.dot(self.col[i]) * half[i]).abs();
        side(0) + side(1) + side(2)
    }

    #[inline(always)]
    fn cylinder_reach(&self, normal: Vec3, radius: f32, half: f32) -> f32 {
        let cos = normal.dot(self.col[1]).abs();
        let cos = if cos < 1.0 { cos } else { 1.0 };
        let sin = (1.0 - cos * cos).sqrt();
        cos * half + sin * radius
    }

    /// `Collide`: a triangle with the center in front of it.
    #[inline]
    unsafe fn front(&self, v: &[Vec3; 3], t: &Triangle, near: &Nearby, out: Out) -> i32 {
        match self.body.shape {
            SPHERE => self.sphere(v, t, near, out),
            BOX => self.cuboid(v, t, out),
            _ => self.cylinder(v, t, near, out, 3),
        }
    }

    /// `CollidePlain`: the plane of a triangle with the center behind it.
    unsafe fn behind(&self, t: &Triangle, flags: i32, out: Out) -> i32 {
        let max = (flags & 0xffff).clamp(1, 3);
        match self.body.shape {
            SPHERE => self.sphere_plane(t, out),
            BOX => self.cuboid_plane(t, max, out),
            _ => self.cylinder_plane(t, max, out),
        }
    }

    /// Fills in what all contacts of one triangle share and calls the shape's callback.
    #[inline(always)]
    unsafe fn finish(&self, count: i32, norm: Vec3, tri: *const Tri, out: Out) -> i32 {
        for i in 0..count {
            let c = out.at(i);
            (*c).g1 = self.body.level;
            (*c).g2 = self.body.geom;
            out.set_normal(i, norm);
            out.set_mode(i, material(&*tri));
        }
        if count != 0 {
            self.host.contact(tri, out.at(0));
        }
        count
    }

    // ---- sphere ----

    unsafe fn sphere_contact(&self, norm: Vec3, depth: f32, tri: *const Tri, out: Out) -> i32 {
        out.set_normal(0, norm.neg());
        out.set_depth(0, depth);
        out.set_pos(0, self.p.sub(norm.mul(self.body.size[0])));
        (*out.at(0)).g1 = self.body.level;
        (*out.at(0)).g2 = self.body.geom;
        let material = material(&*tri);
        *self.memory.tri_material = material as u16;
        self.host.contact(tri, out.at(0));
        out.set_mode(0, material); // after the callback, unlike the other shapes
        1
    }

    /// `dSortedTriSphere`
    unsafe fn sphere_plane(&self, t: &Triangle, out: Out) -> i32 {
        let depth = -t.dist + self.body.size[0];
        if depth >= 0.0 {
            self.sphere_contact(t.norm, depth, t.tri, out)
        } else {
            0
        }
    }

    /// `dTriSphere`
    unsafe fn sphere(&self, v: &[Vec3; 3], t: &Triangle, near: &Nearby, out: Out) -> i32 {
        let radius = self.body.size[0];
        let depth = -t.dist + radius;
        if depth < 0.0 {
            return 0;
        }
        if t.contains(v, self.p) {
            return self.sphere_contact(t.norm, depth, t.tri, out);
        }
        if near.marked(EDGE | EDGE << 1 | EDGE << 2) {
            return 0;
        }
        let ids = &(*t.tri).verts;
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            if let Some((norm, depth)) = edge_sphere(self.p, radius, v[i], v[j]) {
                near.mark_edge(ids[i], ids[j]);
                return self.sphere_contact(norm, depth, t.tri, out);
            }
        }
        if near.marked(CORNER | CORNER << 1 | CORNER << 2) {
            return 0;
        }
        for i in 0..3 {
            if let Some((norm, depth)) = point_sphere(self.p, radius, v[i]) {
                near.mark_corner(ids[i]);
                return self.sphere_contact(norm, depth, t.tri, out);
            }
        }
        0
    }

    // ---- box ----

    #[inline(always)]
    fn half_sides(&self) -> [f32; 3] {
        self.body.size.map(|s| s / 2.0)
    }

    /// The corner of the box deepest along `q`, and the lengths of the sides along it.
    #[inline(always)]
    fn deepest_corner(&self, half: [f32; 3], q: [f32; 3]) -> (Vec3, [f32; 3]) {
        let a = [2.0 * half[0] * q[0], 2.0 * half[1] * q[1], 2.0 * half[2] * q[2]];
        let mut pos = self.p;
        for i in 0..3 {
            let side = self.col[i].mul(half[i]);
            pos = if a[i] > 0.0 { pos.sub(side) } else { pos.add(side) };
        }
        (pos, a)
    }

    /// The corner next to `from` along side `i`.
    #[inline(always)]
    fn next_corner(&self, from: Vec3, half: [f32; 3], a: [f32; 3], i: usize) -> Vec3 {
        let side = self.col[i].mul(2.0 * half[i]);
        if a[i] > 0.0 {
            from.add(side)
        } else {
            from.sub(side)
        }
    }

    /// `dSortedTriBox`
    unsafe fn cuboid_plane(&self, t: &Triangle, max: i32, out: Out) -> i32 {
        let half = self.half_sides();
        let out_depth = self.box_reach(t.norm, half) - t.dist;
        if out_depth < 0.0 {
            return 0;
        }
        let norm = t.norm.mul(-1.0);
        let (pos, a) = self.deepest_corner(half, self.col.map(|c| t.norm.dot(c)));
        let b = a.map(f32::abs);

        // Up to two more corners, along the sides that go up the least.
        let mut count = 1;
        if max > 1 {
            for i in 1..max {
                out.set_normal(i, norm);
            }
            let (second, third) = if b[0] < b[1] {
                if b[2] < b[0] {
                    (2, if b[0] < b[1] { 0 } else { 1 })
                } else {
                    (0, if b[1] < b[2] { 1 } else { 2 })
                }
            } else if b[2] < b[1] {
                (2, if b[0] < b[1] { 0 } else { 1 })
            } else {
                (1, if b[0] < b[2] { 0 } else { 2 })
            };
            let mut depth = out_depth;
            for i in [second, third].into_iter().take(max as usize - 1) {
                depth -= b[i];
                if depth < 0.0 {
                    break;
                }
                out.set_pos(count, self.next_corner(pos, half, a, i));
                out.set_depth(count, depth);
                count += 1;
            }
        }
        out.set_pos(0, pos);
        out.set_depth(0, out_depth);
        self.finish(count, norm, t.tri, out)
    }

    /// `dTriBox`
    unsafe fn cuboid(&self, v: &[Vec3; 3], t: &Triangle, out: Out) -> i32 {
        let half = self.half_sides();
        let (p, col) = (self.p, self.col);
        let sides = [t.side0, t.side1, v[0].sub(v[2])];

        let dist = -t.dist;
        let depth = self.box_reach(t.norm, half) - dist.abs();
        if depth < 0.0 {
            return 0;
        }

        // The direction with the least depth so far, its sign, and where it came from.
        enum From {
            Plane,
            Corner(usize, usize),
            Edge(Vec3, Vec3),
        }
        let mut best = depth;
        let mut sign = sign_of(dist < 0.0);
        let mut from = From::Plane;

        // Axes of the box
        let mut inside = [true; 3];
        for i in 0..3 {
            let dist = v.map(|v| v.dot(col[i]) - p.dot(col[i]));
            let depth = dist.map(|d| half[i] - d.abs());
            for c in 0..3 {
                inside[c] = inside[c] && depth[c] > 0.0;
            }
            let ahead = dist.map(|d| d > 0.0);
            if ahead[0] == ahead[1] && ahead[1] == ahead[2] {
                let c = if depth[0] > depth[1] {
                    if depth[0] > depth[2] { 0 } else { 2 }
                } else if depth[1] > depth[2] {
                    1
                } else {
                    2
                };
                if !(depth[c] > 0.0) {
                    return 0;
                }
                if inside[c] && depth[c] < best {
                    best = depth[c];
                    sign = sign_of(dist[c] < 0.0);
                    from = From::Corner(c, i);
                }
            }
        }

        // Across an edge of each
        for (e, other) in [(0, 2), (1, 0), (2, 1)] {
            for i in 0..3 {
                let Some(axis) = normalize_if_possible(sides[e].cross(col[i])) else { continue };
                let (i1, i2) = ((i + 1) % 3, (i + 2) % 3);
                let reach = (axis.dot(col[i1]) * half[i1]).abs() + (axis.dot(col[i2]) * half[i2]).abs();
                let dist_e = v[e].dot(axis) - p.dot(axis);
                let dist_o = v[other].dot(axis) - p.dot(axis);
                if (dist_e > 0.0) != (dist_o > 0.0) {
                    continue;
                }
                let depth_e = reach - dist_e.abs();
                let depth_o = reach - dist_o.abs();
                if depth_e > depth_o {
                    if !(depth_e > 0.0) {
                        return 0;
                    }
                    if depth_e * 1.05 < best {
                        let s = sign_of(dist_e < 0.0);
                        let s1 = sign_of(s * axis.dot(col[i1]) < 0.0);
                        let s2 = sign_of(s * axis.dot(col[i2]) < 0.0);
                        let on_edge = p.add(col[i1].mul(half[i1]).mul(s1)).add(col[i2].mul(half[i2]).mul(s2));
                        if let Some(pos) = edge_line(v[e], sides[e], on_edge, col[i], half[i]) {
                            best = depth_e;
                            sign = s;
                            from = From::Edge(axis, pos);
                        }
                    }
                }
            }
        }

        let mut count = 1;
        let (norm, pos) = match from {
            From::Plane => {
                let (pos, a) = self.deepest_corner(half, self.col.map(|c| -sign * t.norm.dot(c)));
                let b = a.map(f32::abs);
                // Three more corners. One that is not deep enough is overwritten by the next, but
                // the last starts from the one before it all the same.
                let mut last = count;
                let mut add = |i: usize, from: Vec3, depth: f32| {
                    let depth = depth - b[i];
                    out.set_depth(count, depth);
                    out.set_pos(count, self.next_corner(from, half, a, i));
                    last = count;
                    if !(depth < 0.0) {
                        count += 1;
                    }
                    (out.pos(last), depth)
                };
                let least = if b[0] < b[1] { 0 } else { 1 };
                let next = if b[1 - least] < b[2] { 1 - least } else { 2 };
                add(least, pos, depth);
                let (corner, depth) = add(next, pos, depth);
                add(least, corner, depth);
                (t.norm.mul(sign), pos)
            }
            From::Corner(c, i) => (col[i].mul(sign), v[c]),
            From::Edge(axis, pos) => (axis.mul(sign), pos),
        };
        if norm.dot(t.norm) > 0.0 {
            return 0;
        }
        out.set_pos(0, pos);
        out.set_depth(0, best);
        self.finish(count, norm, t.tri, out)
    }

    // ---- cylinder ----

    /// The points where a cylinder's flat end or side touches a plane, up to three.
    /// `accept` looks at a point's position; the first one is dropped only if `check_first`.
    #[inline(always)]
    unsafe fn cylinder_points(
        &self,
        half: f32,
        q: [f32; 3],
        depth: f32,
        up: bool,
        side_depth: f32,
        accept: impl Fn(Vec3) -> bool,
        out: Out,
    ) -> i32 {
        let radius = self.body.size[0];
        let [q1, q2, q3] = q;
        let factor = (q1 * q1 + q3 * q3).sqrt();
        let (c1, c3) = if factor > 0.0 { (q1 / factor, q3 / factor) } else { (1.0, 0.0) };
        let (a1, a3) = (radius * c1, radius * c3);
        let center_depth = if factor > 0.0 { depth - a1 * q1 - a3 * q3 } else { depth };
        let end = if up { self.col[1].mul(half) } else { self.col[1].mul(-half) };
        let center = self.p.add(end);
        let on_rim = |a1: f32, a3: f32| center.add(self.col[0].mul(a1)).add(self.col[2].mul(a3));

        let first = on_rim(a1, a3);
        out.set_pos(0, first);
        let mut count = 0;
        if accept(first) {
            out.set_depth(0, depth);
            count = 1;
        }
        let mut add = |pos: Vec3, depth: f32| {
            out.set_pos(count, pos);
            out.set_depth(count, depth);
            if depth > 0.0 && accept(pos) {
                count += 1;
            }
        };
        if q2.abs() > SQRT1_2 {
            // On the flat end: two more points a third of the way around.
            for s in [1.0, -1.0] {
                let a1 = (-c1 * COS_PI_3 - s * (c3 * SIN_PI_3)) * radius;
                let a3 = (-c3 * COS_PI_3 + s * (c1 * SIN_PI_3)) * radius;
                add(on_rim(a1, a3), center_depth + q1 * a1 + q3 * a3);
            }
        } else {
            // On the side: the same point at the other end.
            add(first.sub(end.mul(2.0)), side_depth);
        }
        count
    }

    /// `dSortedTriCyl`
    unsafe fn cylinder_plane(&self, t: &Triangle, max: i32, out: Out) -> i32 {
        let half = self.body.size[1] / 2.0;
        let reach = self.cylinder_reach(t.norm, self.body.size[0], half);
        if t.dist > 0.0 {
            return 0;
        }
        let depth = reach - t.dist;
        if depth < 0.0 {
            return 0;
        }
        let q = self.col.map(|c| -1.0 * t.norm.dot(c));
        let a2 = half * q[1];
        let count = self.cylinder_points(half, q, depth, a2 > 0.0, depth - q[1] * 2.0 * a2, |_| true, out);
        self.finish(count.min(max), t.norm.mul(-1.0), t.tri, out)
    }

    /// `dTriCyl`
    unsafe fn cylinder(&self, v: &[Vec3; 3], t: &Triangle, near: &Nearby, out: Out, max: i32) -> i32 {
        let radius = self.body.size[0];
        let half = self.body.size[1] / 2.0;
        let (p, col) = (self.p, self.col);
        let axis = col[1];

        let reach = self.cylinder_reach(t.norm, radius, half);
        let dist = -t.dist;
        if dist > 0.0 {
            return 0;
        }
        let depth = reach - dist.abs();
        if depth < 0.0 {
            return 0;
        }

        enum From {
            Plane,
            Corner(usize, Vec3),
            Edge(usize, Vec3, Vec3),
        }
        let mut best = depth;
        let mut sign = -1.0;
        let mut from = From::Plane;

        // Along the axis
        let dist = v.map(|v| v.dot(axis) - p.dot(axis));
        let ahead = dist.map(|d| d > 0.0);
        let depth = dist.map(|d| half - d.abs());
        let between = depth.map(|d| d > 0.0);
        if ahead[0] == ahead[1] && ahead[1] == ahead[2] {
            let (c, contact) = if depth[0] > depth[1] {
                if depth[0] > depth[2] { (0, 0) } else { (2, 2) }
            } else if depth[1] > depth[2] {
                (1, 1)
            } else {
                (2, 1) // the wrong corner, as in the C++
            };
            if !between[c] {
                return 0;
            }
            if depth[c] < best {
                best = depth[c];
                sign = sign_of(!ahead[c]);
                from = From::Corner(contact, axis);
            }
        }

        // From the axis to a corner
        let mut corner_depth = 0.0;
        let mut corner_found = false;
        for c in 0..3 {
            if !between[c] {
                continue;
            }
            let along = v[c].dot(axis) - p.dot(axis);
            let dir = accurate_normalize(v[c].sub(p).sub(axis.mul(along)));
            let dist = v.map(|v| v.dot(dir) - p.dot(dir));
            let ahead = dist.map(|d| d > 0.0);
            let depth = dist.map(|d| radius - d.abs());
            if ahead[0] == ahead[1] && ahead[1] == ahead[2] {
                if !(depth[0] > 0.0 || depth[1] > 0.0 || depth[2] > 0.0) {
                    return 0;
                }
                let d = depth[c];
                if !(d < depth[(c + 1) % 3] || d < depth[(c + 2) % 3]) && d < best && d > corner_depth {
                    corner_depth = d;
                    corner_found = true;
                    sign = sign_of(!ahead[c]);
                    from = From::Corner(c, dir);
                }
            }
        }
        if corner_found {
            best = corner_depth;
        }

        // From the axis to an edge
        let mut sides = [t.side0, t.side1, v[0].sub(v[2])];
        let mut crossed = 3; // the edge found last
        for e in 0..3 {
            let (next, other) = ((e + 1) % 3, (e + 2) % 3);
            sides[e] = accurate_normalize(sides[e]);
            let Some(pos) = axis_edge(p, axis, half, v[e], v[next], sides[e]) else { continue };
            let dir = accurate_normalize(sides[e].cross(axis));
            let dist_e = v[e].dot(dir) - p.dot(dir);
            let dist_o = v[other].dot(dir) - p.dot(dir);
            if (dist_e > 0.0) == (dist_o > 0.0) {
                let depth_e = radius - dist_e.abs();
                let depth_o = radius - dist_o.abs();
                if depth_e > 0.0 {
                    if depth_e <= best && depth_e >= depth_o {
                        best = depth_e;
                        sign = sign_of(!(dist_e > 0.0));
                        from = From::Edge(e, dir, pos);
                        crossed = e;
                    }
                } else if depth_o < 0.0 {
                    return 0;
                }
            }
        }

        // From the rim of an end to an edge
        for e in 0..3 {
            if crossed == e {
                continue;
            }
            let (next, other) = ((e + 1) % 3, (e + 2) % 3);
            let side = sides[e];
            let along = p.dot(side) - v[e].dot(side);
            let away = p.sub(v[0]).sub(side.mul(along)); // from the first corner, as in the C++
            let s = sign_of(!(away.dot(axis) > 0.0));
            let center = p.sub(axis.mul(s).mul(half));
            let cn = Vec3::new(self.r[1], self.r[2], self.r[3]);
            let (hit, pos) = circle_line(cn, axis, center, radius, side, v[e], -s);
            let mut dir = pos.sub(center);
            if hit {
                let (cos0, cos2) = (dir.dot(col[0]), dir.dot(col[2]));
                let tangent = col[2].mul(cos0).sub(col[0].mul(cos2));
                dir = side.cross(tangent);
            }
            let dir = accurate_normalize(dir);
            let dist_e = v[e].dot(dir) - p.dot(dir);
            if dist_e * dir.dot(sides[next]) > 0.0 {
                let (cos0, cos1, cos2) = (dir.dot(col[0]), dir.dot(axis).abs(), dir.dot(col[2]));
                let sin1 = (cos0 * cos0 + cos2 * cos2).sqrt();
                let reach = cos1 * half + sin1 * radius;
                let dist_o = v[other].dot(dir) - p.dot(dir);
                if (dist_e > 0.0) == (dist_o > 0.0) {
                    let depth_e = reach - dist_e.abs();
                    let depth_o = reach - dist_o.abs();
                    if depth_e > 0.0 {
                        if depth_e < best {
                            best = depth_e;
                            sign = sign_of(!(dist_e > 0.0));
                            from = From::Edge(e, dir, pos);
                            crossed = 3;
                        }
                    } else if depth_o < 0.0 {
                        return 0;
                    }
                }
            }
        }

        let ids = &(*t.tri).verts;
        let (count, norm) = match from {
            From::Plane => {
                let norm = t.norm.mul(sign);
                let q = col.map(|c| norm.dot(c));
                let edges = [0, 1, 2].map(|e| {
                    let cross = t.norm.cross(sides[e]);
                    (cross, cross.dot(v[e]))
                });
                let accept = |pos: Vec3| edges.iter().all(|(cross, at)| cross.dot(pos) - at > 0.0);
                let side_depth = best - (q[1] * 2.0 * half).abs();
                (self.cylinder_points(half, q, best, q[1] > 0.0, side_depth, accept, out), norm)
            }
            From::Corner(c, dir) => {
                out.set_depth(0, best);
                if near.marked(CORNER << c) {
                    return 0;
                }
                near.mark_corner(ids[c]);
                out.set_pos(0, v[c]);
                (1, dir.mul(sign))
            }
            From::Edge(e, dir, pos) => {
                if near.marked(EDGE << e) {
                    return 0;
                }
                near.mark_edge(ids[e], ids[(e + 1) % 3]);
                out.set_depth(0, best);
                out.set_pos(0, pos);
                (1, dir.mul(sign))
            }
        };
        self.finish(count.min(max), norm, t.tri, out)
    }
}

// ---- all triangles -----------------------------------------------------------------------

/// Half the size of the box around the shape, with some room for its movement.
fn half_box(body: &Body, r: &[f32; 12]) -> Vec3 {
    let size = body.size;
    let half = match body.shape {
        SPHERE => Vec3::splat(size[0]),
        BOX => {
            let row = |i: usize| {
                ((size[0] * r[i]).abs() + (size[1] * r[i + 1]).abs() + (size[2] * r[i + 2]).abs()) / 2.0
                    + 10.0 * EPS_L
            };
            Vec3::new(row(0), row(4), row(8))
        }
        _ => {
            let row = |i: usize| {
                0.5 * (r[i + 1] * size[1]).abs() + ((r[i] * r[i] + r[i + 2] * r[i + 2]).sqrt() * size[0])
            };
            Vec3::new(row(0), row(4), row(8))
        }
    };
    match unsafe { body.velocity.as_ref() } {
        Some(&v) => half.add(Vec3::from(v).abs().mul(LOOK_AHEAD)),
        None => half,
    }
}

/// `negative_tri_set_ignored_by_positive_tri`
unsafe fn ignored(neg: &Triangle, pos: &Triangle, verts: *const Vec3) -> bool {
    let (n, p) = (&(*neg.tri).verts, &(*pos.tri).verts);
    let common = n.map(|v| p.contains(&v));
    let not_above = |i: usize| !common[i] && !(neg.norm.dot(*verts.add(p[i] as usize)) > neg.pos);
    (common[0] && common[1] && common[2]) || not_above(0) || not_above(1) || not_above(2)
}

/// `SetBackTrajectoryCnt`: a contact that pushes back to where the shape was.
unsafe fn push_back<H: Host>(c: &Collider<H>, last_pos: Vec3, t: &Triangle, out: Out) -> i32 {
    (*out.at(0)).g1 = c.body.level;
    (*out.at(0)).g2 = c.body.geom;
    let back = last_pos.sub(c.p).neg();
    let sqr = back.dot(back);
    if sqr < EPS_S {
        out.set_normal(0, Vec3::new(0.0, -1.0, 0.0));
        out.set_depth(0, 0.0);
    } else {
        let depth = sqr.sqrt();
        out.set_depth(0, depth);
        out.set_normal(0, back.mul(1.0 / depth));
    }
    out.set_pos(0, c.p);
    out.set_mode(0, material(&*t.tri));
    c.host.contact(t.tri, out.at(0));
    1
}

/// Finds the contacts of a shape with the level. Returns their number.
///
/// # Safety
/// Everything in `body`, `memory` and `level` must be valid, and `host` must keep to [`Host`]. `contact` must have room for `flags & 0xffff` contacts, `skip` bytes
/// apart, each inside a `dContact`.
pub unsafe fn collide<H: Host>(
    host: &H,
    body: &Body,
    memory: Memory,
    level: Level,
    query_scale: f32,
    flags: i32,
    contact: *mut Contact,
    skip: i32,
) -> i32 {
    let r = *body.rot;
    let p = Vec3::from(*body.pos);
    let col = [0, 1, 2].map(|i| Vec3::new(r[i], r[4 + i], r[8 + i]));
    let c = Collider { host, body, memory, p, r, col };
    let out = Out { first: contact as *mut u8, skip: skip as isize };
    let corners = |tri: *const Tri| (*tri).verts.map(|v| *level.verts.add(v as usize));

    let last_pos = *memory.last_pos;
    let no_last_pos = last_pos.x == f32::NEG_INFINITY;
    let half = half_box(body, &r);
    let known = Box3::from_center(*memory.last_aabb_pos, *memory.last_aabb_size);
    let look_up = no_last_pos || !known.contains_box(&Box3::from_center(p, half));
    let wide = half.mul(query_scale);
    let (ids, marks) = host.nearby(look_up.then_some(wide));
    if look_up {
        *memory.last_aabb_pos = p;
        *memory.last_aabb_size = wide;
    }
    let ids = &*ids;

    let mut ret = 0;
    let mut in_front: Vec<Triangle> = Vec::new(); // only without a last position
    let (mut neg_depth, mut b_neg_depth) = (f32::INFINITY, f32::INFINITY);
    let mut intersect = false;
    let was_pushing = *memory.pushing_neg;
    let was_pushing_b = *memory.pushing_b_neg;
    let (mut neg, mut b_neg) = (Triangle::NONE, Triangle::NONE);
    let mut neg_contains_center = true;

    if was_pushing {
        let tri = *memory.neg_tri;
        let v = corners(tri);
        neg = Triangle::new(tri, p, &v);
        neg_contains_center = neg.contains(&v, p);
        // Beside the triangle it goes back to where it was last. If that is not known the contact begins anew.
        if if neg_contains_center { neg.dist < 0.0 } else { !no_last_pos } {
            neg.depth = c.reach(neg.norm) - neg.dist;
            neg_depth = neg.depth;
            intersect = true;
        } else {
            *memory.pushing_neg = false;
            neg_contains_center = true;
        }
    }
    if was_pushing_b {
        let tri = *memory.b_neg_tri;
        b_neg = Triangle::new(tri, p, &corners(tri));
        if b_neg.dist < 0.0 {
            b_neg.depth = c.reach(b_neg.norm) - b_neg.dist;
            b_neg_depth = b_neg.depth;
        } else {
            *memory.pushing_b_neg = false;
        }
    }

    let pushing = *memory.pushing_neg;
    let mut passed_any = false;
    let mut near = Nearby { ids, marks, at: 0, tris: level.tris };
    let (center4, half4) = (load(&p), load(&half));
    for (at, &id) in ids.iter().enumerate() {
        near.at = at;
        let tri = level.tris.offset(id as isize);
        if !may_touch(center4, half4, (*tri).verts.map(|v| load(level.verts.add(v as usize)))) {
            continue;
        }
        let v = corners(tri);
        let mut t = Triangle::new(tri, p, &v);
        if !(t.dist < 0.0) {
            if ret > flags.wrapping_sub(10) {
                continue;
            }
            if !pushing && (!intersect || no_last_pos) {
                ret += c.front(&v, &t, &near, out.from(ret));
            }
            if no_last_pos {
                in_front.push(t);
            }
            continue;
        }

        // From infinitely far it would be no number, or minus infinity, as the triangle lies.
        let last_dist = if no_last_pos { 0.0 } else { last_pos.dot(t.norm) - t.pos };
        if !(last_dist >= 0.0 || pushing) || !box_touches(p, half, &v) {
            continue;
        }
        let passable = host.passable(material(&*tri));
        let contains_center = t.contains(&v, p);
        let mut passed = false;
        if !pushing && !passed_any {
            if !no_last_pos && !passable {
                // Did the center go through this triangle since the last step?
                let was = intersect;
                intersect = intersect || t.contains(&v, plane_point(&t, last_pos, p, last_dist));
                passed = intersect && !was;
                passed_any = passed;
            } else if contains_center && c.reach(t.norm) > -t.dist {
                intersect = true;
            }
        } else {
            intersect = true;
        }

        // Neither takes over from a triangle that faces the other way.
        let faces = |other: &Triangle| other.norm.dot(t.norm) > -SQRT1_2;
        if !passable && (passed || contains_center && no_last_pos) {
            t.depth = c.reach(t.norm) - t.dist;
            if neg_depth > t.depth && (!was_pushing || faces(&neg)) && (!was_pushing_b || faces(&b_neg)) {
                neg_depth = t.depth;
                neg = t;
                *memory.neg_tri = tri;
            }
        }
        if !passed && passable {
            t.depth = c.reach(t.norm) - t.dist;
            if b_neg_depth > t.depth && (!was_pushing_b || faces(&b_neg)) && (!pushing || !was_pushing || faces(&neg)) {
                b_neg_depth = t.depth;
                b_neg = t;
                *memory.b_neg_tri = tri;
            }
        }
    }

    if intersect && neg_depth < f32::INFINITY {
        // Those in front only decide how a contact begins.
        let hidden = !pushing && in_front.iter().any(|t| t.contains(&corners(t.tri), p) && ignored(&neg, t, level.verts));
        if !hidden {
            if neg_contains_center {
                let count = c.behind(&neg, flags, out);
                *memory.pushing_neg = count != 0;
                if count != 0 {
                    ret = count;
                }
            } else {
                ret = push_back(&c, last_pos, &neg, out);
            }
        }
    }
    if b_neg_depth < f32::INFINITY && !in_front.iter().any(|t| ignored(&b_neg, t, level.verts)) {
        let pushing = *memory.pushing_neg;
        let mut count = 0;
        if ret < flags.wrapping_sub(10) {
            count = c.behind(&b_neg, flags, if pushing { out.from(ret) } else { out });
        }
        *memory.pushing_b_neg = count != 0;
        if pushing {
            ret += count;
        } else if count != 0 {
            ret = count;
        }
    }
    if !*memory.pushing_neg {
        *memory.last_pos = p;
    }
    ret
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(size_of::<Contact>(), 56);
        assert_eq!(size_of::<Body>(), 56);
    }

    /// A ball of radius 1 half a unit above a big triangle.
    #[test]
    fn ball_on_the_ground() {
        struct OneTriangle(core::cell::Cell<u8>);
        impl Host for OneTriangle {
            unsafe fn nearby(&self, _: Option<Vec3>) -> (*const [i32], *mut u8) {
                (&[0], self.0.as_ptr())
            }
            unsafe fn passable(&self, _: u32) -> bool {
                false
            }
            unsafe fn contact(&self, _: *const Tri, _: *mut Contact) {}
        }
        #[repr(C)]
        struct Slot {
            surface: [i32; 12],
            geom: Contact,
        }

        let tri = Tri { verts: [0, 1, 2], dummy: 5 };
        let verts = [Vec3::new(-9.0, 0.0, -9.0), Vec3::new(0.0, 0.0, 9.0), Vec3::new(9.0, 0.0, -9.0)];
        let pos = [0.0, 0.5, 0.0];
        let rot = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let (mut last_pos, mut aabb_pos, mut aabb_size) = (Vec3::splat(f32::NEG_INFINITY), Vec3::ZERO, Vec3::ZERO);
        let (mut pushing, mut pushing_b, mut material) = (false, false, 0u16);
        let (mut neg, mut b_neg) = (core::ptr::null(), core::ptr::null());
        let null = core::ptr::null();
        let mut slot = Slot {
            surface: [0; 12],
            geom: Contact { pos: [0.0; 4], normal: [0.0; 4], depth: 0.0, g1: null, g2: null },
        };
        let body =
            Body { shape: SPHERE, size: [1.0, 0.0, 0.0], pos: &pos, rot: &rot, velocity: core::ptr::null(), geom: null, level: null };
        let memory = Memory {
            last_pos: &mut last_pos,
            pushing_neg: &mut pushing,
            pushing_b_neg: &mut pushing_b,
            neg_tri: &mut neg,
            b_neg_tri: &mut b_neg,
            tri_material: &mut material,
            last_aabb_pos: &mut aabb_pos,
            last_aabb_size: &mut aabb_size,
        };
        let host = OneTriangle(0.into());
        let level = Level { tris: &tri, verts: verts.as_ptr() };
        let count = unsafe { collide(&host, &body, memory, level, 1.3, 60, &mut slot.geom, 120) };
        assert_eq!(count, 1);
        assert_eq!(slot.geom.normal[..3], [0.0, -1.0, 0.0]);
        assert_eq!(slot.geom.pos[..3], [0.0, -0.5, 0.0]);
        assert_eq!((slot.geom.depth, slot.surface[0], material), (0.5, 5, 5));
        assert_eq!(last_pos, Vec3::from(pos));
        assert!(!pushing);
    }
}

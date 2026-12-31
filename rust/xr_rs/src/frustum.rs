//! View frustums and other convex volumes made of planes, ported from `src/xrCDB/Frustum.cpp`.
//!
//! Plane normals point outwards: a point is inside when it is behind every plane.
//!
//! Where the C++ code would write past its fixed arrays (more than 12 planes or 48 corners),
//! this one ignores the extra entries.

// Written the way C++ has them on purpose.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use core::arch::x86_64::*;
use crate::math::{Matrix, Plane, Vec2, Vec3, EPS_L, EPS_S};

/// `FRUSTUM_MAXPLANES`.
pub const MAX_PLANES: usize = 12;
/// `FRUSTUM_SAFE`.
pub const MAX_POINTS: usize = MAX_PLANES * 4;

pub const P_LEFT: u32 = 1 << 0;
pub const P_RIGHT: u32 = 1 << 1;
pub const P_TOP: u32 = 1 << 2;
pub const P_BOTTOM: u32 = 1 << 3;
pub const P_NEAR: u32 = 1 << 4;
pub const P_FAR: u32 = 1 << 5;

/// `EFC_Visible`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visible {
    None = 0,
    Partial = 1,
    Fully = 2,
}

/// `sPoly`: a polygon with room for 48 corners.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Poly {
    points: [Vec3; MAX_POINTS],
    count: u32,
}

impl Default for Poly {
    fn default() -> Self {
        Poly { points: [Vec3::default(); MAX_POINTS], count: 0 }
    }
}

impl Poly {
    pub fn new(points: &[Vec3]) -> Poly {
        let mut p = Poly::default();
        p.set(points);
        p
    }
    #[inline]
    pub fn set(&mut self, points: &[Vec3]) {
        let n = points.len().min(MAX_POINTS);
        self.points[..n].copy_from_slice(&points[..n]);
        self.count = n as u32;
    }
    #[inline(always)]
    fn len(&self) -> usize {
        (self.count as usize).min(MAX_POINTS)
    }
    #[inline(always)]
    pub fn points(&self) -> &[Vec3] {
        &self.points[..self.len()]
    }
    #[inline(always)]
    fn push(&mut self, p: Vec3) {
        if let Some(slot) = self.points.get_mut(self.count as usize) {
            *slot = p;
            self.count += 1;
        }
    }
}

/// `CFrustum::fplane`: a plane that remembers which corner of a box is farthest along it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FrustumPlane {
    pub plane: Plane,
    /// One bit per axis, set where the normal is negative: x is 4, y is 2, z is 1.
    pub aabb_overlap_id: u32,
}

impl From<Plane> for FrustumPlane {
    fn from(plane: Plane) -> Self {
        // `!(x >= 0)`, so that NaN counts as negative like in C++.
        let bit = |x: f32, bit: u32| !(x >= 0.0) as u32 * bit;
        let n = plane.n;
        FrustumPlane { plane, aabb_overlap_id: bit(n.x, 4) | bit(n.y, 2) | bit(n.z, 1) }
    }
}

impl FrustumPlane {
    /// `AABB_OverlapPlane`. `min` and `max` with 1 as their fourth number.
    #[inline(always)]
    fn overlap(&self, min: __m128, max: __m128) -> Visible {
        const N: u32 = u32::MAX;
        /// All bits set where the normal is negative, by `aabb_overlap_id`
        static NEGATIVE: [Lanes; 8] = [
            Lanes([0, 0, 0, 0]),
            Lanes([0, 0, N, 0]),
            Lanes([0, N, 0, 0]),
            Lanes([0, N, N, 0]),
            Lanes([N, 0, 0, 0]),
            Lanes([N, 0, N, 0]),
            Lanes([N, N, 0, 0]),
            Lanes([N, N, N, 0]),
        ];
        // SAFETY: SSE2 is part of every x86_64 CPU, and a plane is four numbers without gaps.
        unsafe {
            let negative = _mm_load_ps(NEGATIVE[self.aabb_overlap_id as usize & 7].0.as_ptr() as *const f32);
            let plane = _mm_loadu_ps(&self.plane as *const Plane as *const f32);
            let pick = |a, b| _mm_or_ps(_mm_and_ps(negative, a), _mm_andnot_ps(negative, b));
            let classify = |corner| {
                let parts = _mm_mul_ps(plane, corner);
                let xy = _mm_add_ss(parts, _mm_shuffle_ps::<1>(parts, parts));
                let xyz = _mm_add_ss(xy, _mm_movehl_ps(parts, parts));
                _mm_add_ss(xyz, _mm_shuffle_ps::<3>(parts, parts))
            };
            let zero = _mm_setzero_ps();
            if _mm_comigt_ss(classify(pick(max, min)), zero) != 0 {
                return Visible::None;
            }
            if _mm_comile_ss(classify(pick(min, max)), zero) != 0 {
                return Visible::Fully;
            }
        }
        Visible::Partial
    }
}

#[repr(C, align(16))]
struct Lanes([u32; 4]);

/// With 1 as the fourth number, which a plane multiplies its distance with
#[inline(always)]
fn corner(v: Vec3) -> __m128 {
    // SAFETY: SSE is part of every x86_64 CPU.
    unsafe { _mm_setr_ps(v.x, v.y, v.z, 1.0) }
}

/// `CFrustum`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Frustum {
    planes: [FrustumPlane; MAX_PLANES],
    p_count: i32,
}

impl Frustum {
    #[inline(always)]
    pub fn planes(&self) -> &[FrustumPlane] {
        &self.planes[..self.p_count.clamp(0, MAX_PLANES as i32) as usize]
    }

    /// `getMask`: one bit per plane.
    pub fn mask(&self) -> u32 {
        (1 << self.planes().len()) - 1
    }

    pub fn clear(&mut self) {
        self.p_count = 0;
    }

    /// `_add`.
    pub fn add(&mut self, plane: Plane) {
        let n = self.planes().len();
        if n < MAX_PLANES {
            self.planes[n] = plane.into();
            self.p_count = n as i32 + 1;
        }
    }

    // ---- tests ----
    // `mask` has a bit for every plane still worth testing. Planes the object is entirely
    // behind lose theirs, so that parts of the object can skip them.

    fn test(&self, mask: &mut u32, one: impl Fn(&FrustumPlane) -> Visible) -> Visible {
        for (i, p) in self.planes().iter().enumerate() {
            let bit = 1 << i;
            if *mask & bit != 0 {
                match one(p) {
                    Visible::Fully => *mask &= !bit,
                    Visible::None => {
                        *mask = 0;
                        return Visible::None;
                    }
                    Visible::Partial => {}
                }
            }
        }
        if *mask != 0 {
            Visible::Partial
        } else {
            Visible::Fully
        }
    }

    pub fn test_sphere(&self, c: Vec3, r: f32, mask: &mut u32) -> Visible {
        self.test(mask, |p| sphere_side(p, c, r))
    }

    /// `testSphere_dirty`: only whether any of it can be seen.
    pub fn test_sphere_dirty(&self, c: Vec3, r: f32) -> bool {
        !self.planes().iter().any(|p| p.plane.classify(c) > r)
    }

    #[inline(always)]
    pub fn test_aabb(&self, min: Vec3, max: Vec3, mask: &mut u32) -> Visible {
        let (min, max) = (corner(min), corner(max));
        self.test(mask, |p| p.overlap(min, max))
    }

    /// `testSAABB`: the sphere first, and the box where the sphere does not decide.
    pub fn test_saabb(&self, c: Vec3, r: f32, min: Vec3, max: Vec3, mask: &mut u32) -> Visible {
        let (min, max) = (corner(min), corner(max));
        self.test(mask, |p| match sphere_side(p, c, r) {
            Visible::Partial => p.overlap(min, max),
            decided => decided,
        })
    }

    /// `testPolyInside_dirty`: whether all points are inside.
    pub fn test_poly_inside_dirty(&self, points: &[Vec3]) -> bool {
        !self.planes().iter().any(|p| points.iter().any(|&v| p.plane.classify(v) > 0.0))
    }

    /// `testPolyInside`: whether any part of the polygon is inside.
    pub fn test_poly_inside(&self, points: &[Vec3]) -> bool {
        self.clip_poly(&mut Poly::new(points), &mut Poly::default()).is_some()
    }

    /// `ClipPoly`: cuts the polygon in `s` down to the part inside. The result is in one of
    /// the two buffers, and both are overwritten.
    pub fn clip_poly<'p>(&self, s: &'p mut Poly, d: &'p mut Poly) -> Option<&'p mut Poly> {
        let (mut src, mut dest) = (d, s);
        for plane in self.planes() {
            let plane = &plane.plane;
            core::mem::swap(&mut src, &mut dest);
            dest.count = 0;

            let corners = src.points();
            let &first = corners.first()?;
            let first_side = plane.classify(first);
            let (mut a, mut a_side) = (first, first_side);
            for i in 1..=corners.len() {
                let (b, b_side) = match corners.get(i) {
                    Some(&b) => (b, plane.classify(b)),
                    None => (first, first_side),
                };
                if !a.similar(b, EPS_S) {
                    if a_side < 0.0 {
                        dest.push(a);
                    }
                    // The edge crosses the plane. Not symmetric: a corner exactly on the
                    // plane counts as outside.
                    let crosses = if a_side < 0.0 { b_side >= 0.0 } else { b_side < 0.0 };
                    if crosses {
                        let dir = b.sub(a);
                        let denum = plane.n.dot(dir);
                        if denum != 0.0 {
                            dest.push(a.mad(dir, -a_side / denum));
                        }
                    }
                }
                (a, a_side) = (b, b_side);
            }
            if dest.count < 3 {
                return None;
            }
        }
        Some(dest)
    }

    // ---- construction ----

    /// `CreateFromPoints`: a pyramid from `cop` through the edges of a polygon.
    pub fn create_from_points(&mut self, p: &[Vec3], cop: Vec3) {
        self.clear();
        let Some(&last) = p.last() else { return };
        for edge in p.windows(2) {
            self.add(Plane::from_points_precise(cop, edge[0], edge[1]));
        }
        self.add(Plane::from_points_precise(cop, last, p[0]));
    }

    /// `CreateFromPlanes`.
    pub fn create_from_planes(&mut self, p: &[Plane]) {
        self.clear();
        for plane in p {
            self.add(plane.normalize());
        }
    }

    /// `CreateFromPortal`: what can be seen from `base` through a polygon. Simplifies the
    /// polygon and turns it to face the viewer where needed.
    pub fn create_from_portal(&mut self, poly: &mut Poly, base: Vec3, full_xform: &Matrix) {
        let plane_of = |p: &Poly| Plane::from_points_precise(p.points[0], p.points[1], p.points[2]);
        let mut plane = plane_of(poly);
        if poly.len() > 6 {
            simplify_poly_aabb(poly, &plane);
            plane = plane_of(poly);
        }
        if plane.classify(base) < 0.0 {
            let n = poly.len();
            poly.points[..n].reverse();
            plane = plane_of(poly);
        }
        self.create_from_points(poly.points(), base);
        self.add(plane);
        self.add(clip_plane(full_xform, 2, false).normalize());
    }

    /// `CreateFromClipPoly`: a pyramid from `base` through the part of a polygon inside
    /// `clip`. Returns false and leaves the frustum alone if there is none.
    pub fn create_from_clip_poly(&mut self, p: &[Vec3], base: Vec3, clip: &Frustum) -> bool {
        let (mut a, mut b) = (Poly::new(p), Poly::default());
        match clip.clip_poly(&mut a, &mut b) {
            Some(poly) => {
                self.create_from_points(poly.points(), base);
                true
            }
            None => false,
        }
    }

    /// `CreateOccluder`: the volume hidden behind a polygon, left open at the edges that lie
    /// on a plane of `clip`.
    pub fn create_occluder(&mut self, p: &[Vec3], base: Vec3, clip: &Frustum) {
        if p.len() < 3 {
            return;
        }
        let next = |i: usize| p[if i + 1 >= p.len() { 0 } else { i + 1 }];
        let open = |i: usize| {
            clip.planes().iter().any(|c| {
                c.plane.classify(p[i]).abs() < EPS_L && c.plane.classify(next(i)).abs() < EPS_L
            })
        };
        // Worked out first, because `clip` is allowed to be a copy of this frustum.
        let mut out = Frustum::default();
        out.add(Plane::from_points_precise(p[0], p[1], p[2]));
        for (i, &corner) in p.iter().enumerate() {
            if !open(i) {
                out.add(Plane::from_points_precise(base, corner, next(i)));
            }
        }
        *self = out;
    }

    /// `CreateFromMatrix`: the planes named in `mask` of a view-projection matrix.
    pub fn create_from_matrix(&mut self, m: &Matrix, mask: u32) {
        self.clear();
        // In the order C++ adds them, which is not the order of the bits.
        let mut side = |bit: u32, column: usize, plus: bool| {
            if mask & bit != 0 {
                self.add(clip_plane(m, column, plus).normalize());
            }
        };
        side(P_LEFT, 0, true);
        side(P_RIGHT, 0, false);
        side(P_TOP, 1, false);
        side(P_BOTTOM, 1, true);
        side(P_FAR, 2, false);
        side(P_NEAR, 2, true);
    }
}

#[inline(always)]
fn sphere_side(p: &FrustumPlane, c: Vec3, r: f32) -> Visible {
    let side = p.plane.classify(c);
    if side > r {
        Visible::None
    } else if side.abs() >= r {
        Visible::Fully
    } else {
        Visible::Partial
    }
}

/// One side of the clip volume: `-(w + column)` or `-(w - column)`, not normalized.
#[inline(always)]
fn clip_plane(m: &Matrix, column: usize, plus: bool) -> Plane {
    let side = |v: Vec3, w: f32| {
        let c = [v.x, v.y, v.z][column];
        -(if plus { w + c } else { w - c })
    };
    Plane::new(Vec3::new(side(m.i, m.iw), side(m.j, m.jw), side(m.k, m.kw)), side(m.c, m.cw))
}

/// `SimplifyPoly_AABB`: replaces a polygon by a rectangle around it in its own plane.
fn simplify_poly_aabb(poly: &mut Poly, plane: &Plane) {
    let n = plane.n;
    let y = if n.y.abs() > 0.99 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let up = n.cross(y.cross(n));
    let view = Matrix::camera_dir(poly.points[0], n, up);

    let (mut min, mut max) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
    for &v in poly.points() {
        let t = view.transform_tiny32(v);
        (min, max) = (min.min(t), max.max(t));
    }

    let inv = view.invert();
    let back = |x: f32, y: f32| inv.transform_tiny23(Vec2::new(x, y));
    poly.set(&[back(min.x, min.y), back(min.x, max.y), back(max.x, max.y), back(max.x, min.y)]);
}

// ---- the same tests for four planes at once ------------------------------------------------

/// The planes of a [`Frustum`] in groups of four.
pub struct Sides {
    groups: [FourPlanes; MAX_PLANES / 4],
    used: usize,
}

#[derive(Clone, Copy)]
struct FourPlanes {
    n: [__m128; 3],
    d: __m128,
    /// All bits set where the normal is negative.
    negative: [__m128; 3],
}

// SAFETY of the blocks below: SSE2 is part of every x86_64 CPU.
impl FourPlanes {
    #[inline(always)]
    fn classify(&self, v: [__m128; 3]) -> __m128 {
        let n = &self.n;
        unsafe {
            let xy = _mm_add_ps(_mm_mul_ps(n[0], v[0]), _mm_mul_ps(n[1], v[1]));
            _mm_add_ps(_mm_add_ps(xy, _mm_mul_ps(n[2], v[2])), self.d)
        }
    }
}

#[inline(always)]
fn four_times(v: Vec3) -> [__m128; 3] {
    [v.x, v.y, v.z].map(|x| unsafe { _mm_set1_ps(x) })
}

impl Sides {
    pub fn new(frustum: &Frustum) -> Sides {
        let planes = frustum.planes();
        let all = |of: &dyn Fn(&FrustumPlane) -> f32, group: usize| {
            let lane = |i: usize| planes.get(4 * group + i).map_or(0.0, of);
            unsafe { _mm_setr_ps(lane(0), lane(1), lane(2), lane(3)) }
        };
        let negative = |bit: u32, group| all(&|p| if p.aabb_overlap_id & bit != 0 { f32::from_bits(!0) } else { 0.0 }, group);
        let groups = [0, 1, 2].map(|g| FourPlanes {
            n: [all(&|p| p.plane.n.x, g), all(&|p| p.plane.n.y, g), all(&|p| p.plane.n.z, g)],
            d: all(&|p| p.plane.d, g),
            negative: [negative(4, g), negative(2, g), negative(1, g)],
        });
        Sides { groups, used: planes.len().div_ceil(4) }
    }

    /// [`Frustum::test_aabb`] for the boxes in `asked` out of eight that share their sides: bit 0 of a box's
    /// number says which of the two `(min, max)` along x it has, bit 1 along y and bit 2 along z. Returns
    /// a bit for each box that is not outside, and the planes in `mask` that cut it.
    #[inline(always)]
    pub fn boxes_touched(&self, sides: &[[(f32, f32); 2]; 3], asked: u8, mask: u32) -> (u8, [u32; 8]) {
        let (mut touched, mut masks) = (asked, [mask; 8]);
        for (i, group) in self.groups[..self.used].iter().enumerate() {
            let planes = mask >> (4 * i) & 15;
            if planes == 0 {
                continue;
            }
            // The products in `classify`, for the nearest and the farthest corners
            let products = [0, 1, 2].map(|axis| {
                sides[axis].map(|(min, max)| unsafe {
                    let (min, max) = (_mm_set1_ps(min), _mm_set1_ps(max));
                    let (n, negative) = (group.n[axis], group.negative[axis]);
                    let pick = |a, b| _mm_or_ps(_mm_and_ps(negative, a), _mm_andnot_ps(negative, b));
                    [_mm_mul_ps(n, pick(max, min)), _mm_mul_ps(n, pick(min, max))]
                })
            });
            let mut left = touched;
            while left != 0 {
                let at = left.trailing_zeros() as usize;
                left &= left - 1;
                let [x, y, z] = [0, 1, 2].map(|axis| &products[axis][at >> axis & 1]);
                let (outside, inside) = unsafe {
                    let [nearest, farthest] =
                        [0, 1].map(|i| _mm_add_ps(_mm_add_ps(_mm_add_ps(x[i], y[i]), z[i]), group.d));
                    let zero = _mm_setzero_ps();
                    (_mm_movemask_ps(_mm_cmpgt_ps(nearest, zero)), _mm_movemask_ps(_mm_cmple_ps(farthest, zero)))
                };
                if outside as u32 & planes != 0 {
                    touched &= !(1 << at);
                }
                masks[at] &= !((inside as u32 & planes) << (4 * i));
            }
        }
        (touched, masks)
    }

    /// Whether [`Frustum::test_sphere`] with the planes in `mask` finds any of it inside.
    #[inline(always)]
    pub fn sphere_touched(&self, c: Vec3, r: f32, mask: u32) -> bool {
        let (c, r) = (four_times(c), unsafe { _mm_set1_ps(r) });
        for (i, group) in self.groups[..self.used].iter().enumerate() {
            let asked = mask >> (4 * i) & 15;
            if asked != 0 {
                let outside = unsafe { _mm_movemask_ps(_mm_cmpgt_ps(group.classify(c), r)) };
                if outside as u32 & asked != 0 {
                    return false;
                }
            }
        }
        true
    }
}

// ---- C interface, declared for C++ in src/xrCDB/xr_rs_cdb.h ------------------------------
//
// Safety, for all of these: pointers must be to live objects of the C++ type named in the
// header, `count` must be the length of the array before it, and nothing written to may
// overlap anything else passed in.

unsafe fn slice<'a, T>(p: *const T, count: i32) -> &'a [T] {
    if p.is_null() || count <= 0 {
        &[]
    } else {
        core::slice::from_raw_parts(p, count as usize)
    }
}

/// `mm` is min and max one after the other, as in C++.
#[inline(always)]
unsafe fn min_max(mm: *const f32) -> (Vec3, Vec3) {
    let v = |i: usize| *mm.add(i);
    (Vec3::new(v(0), v(1), v(2)), Vec3::new(v(3), v(4), v(5)))
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_test_sphere(f: *const Frustum, c: *const Vec3, r: f32, mask: *mut u32) -> u32 {
    (*f).test_sphere(*c, r, &mut *mask) as u32
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_test_sphere_dirty(f: *const Frustum, c: *const Vec3, r: f32) -> i32 {
    (*f).test_sphere_dirty(*c, r) as i32
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_test_aabb(f: *const Frustum, mm: *const f32, mask: *mut u32) -> u32 {
    let (min, max) = min_max(mm);
    (*f).test_aabb(min, max, &mut *mask) as u32
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_test_saabb(
    f: *const Frustum,
    c: *const Vec3,
    r: f32,
    mm: *const f32,
    mask: *mut u32,
) -> u32 {
    let (min, max) = min_max(mm);
    (*f).test_saabb(*c, r, min, max, &mut *mask) as u32
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_test_poly_inside_dirty(f: *const Frustum, p: *const Vec3, count: i32) -> i32 {
    (*f).test_poly_inside_dirty(slice(p, count)) as i32
}

/// Returns `s`, `d` or null, like `ClipPoly`.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_clip_poly(f: *const Frustum, s: *mut Poly, d: *mut Poly) -> *mut Poly {
    match (*f).clip_poly(&mut *s, &mut *d) {
        Some(p) => p,
        None => core::ptr::null_mut(),
    }
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_from_points(f: *mut Frustum, p: *const Vec3, count: i32, cop: *const Vec3) {
    (*f).create_from_points(slice(p, count), *cop);
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_from_planes(f: *mut Frustum, p: *const Plane, count: i32) {
    (*f).create_from_planes(slice(p, count));
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_from_portal(
    f: *mut Frustum,
    poly: *mut Poly,
    base: *const Vec3,
    full_xform: *const Matrix,
) {
    (*f).create_from_portal(&mut *poly, *base, &*full_xform);
}

/// `clip` may be the same frustum as `f`.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_from_clip_poly(
    f: *mut Frustum,
    p: *const Vec3,
    count: i32,
    base: *const Vec3,
    clip: *const Frustum,
) -> i32 {
    let clip = *clip;
    (*f).create_from_clip_poly(slice(p, count), *base, &clip) as i32
}

/// `clip` may be the same frustum as `f`.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_occluder(
    f: *mut Frustum,
    p: *const Vec3,
    count: i32,
    base: *const Vec3,
    clip: *const Frustum,
) {
    let clip = *clip;
    (*f).create_occluder(slice(p, count), *base, &clip);
}

/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frustum_from_matrix(f: *mut Frustum, m: *const Matrix, mask: u32) {
    (*f).create_from_matrix(&*m, mask);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box from -1 to 1.
    fn cube() -> Frustum {
        let mut f = Frustum::default();
        let side = |x, y, z| Plane { n: Vec3::new(x, y, z), d: -2.0 };
        f.create_from_planes(&[
            side(2.0, 0.0, 0.0),
            side(-2.0, 0.0, 0.0),
            side(0.0, 2.0, 0.0),
            side(0.0, -2.0, 0.0),
            side(0.0, 0.0, 2.0),
            side(0.0, 0.0, -2.0),
        ]);
        f
    }

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(core::mem::size_of::<Plane>(), 16);
        assert_eq!(core::mem::size_of::<FrustumPlane>(), 20);
        assert_eq!(core::mem::size_of::<Frustum>(), 244);
        assert_eq!(core::mem::size_of::<Poly>(), 580);
    }

    #[test]
    fn box_and_sphere_visibility() {
        let f = cube();
        assert_eq!(f.mask(), 0x3f);
        let test = |c: f32, h: f32| {
            let mut mask = f.mask();
            let v = f.test_aabb(Vec3::new(c - h, -h, -h), Vec3::new(c + h, h, h), &mut mask);
            (v, mask)
        };
        assert_eq!(test(0.0, 0.5), (Visible::Fully, 0));
        assert_eq!(test(1.0, 0.5), (Visible::Partial, 1));
        assert_eq!(test(3.0, 0.5), (Visible::None, 0));

        let mut mask = f.mask();
        assert_eq!(f.test_sphere(Vec3::new(-1.0, 0.0, 0.0), 0.5, &mut mask), Visible::Partial);
        assert_eq!(mask, 2);
        assert!(f.test_sphere_dirty(Vec3::new(1.4, 0.0, 0.0), 0.5));
        assert!(!f.test_sphere_dirty(Vec3::new(1.6, 0.0, 0.0), 0.5));
    }

    #[test]
    fn clipping_cuts_the_corner_off() {
        let f = cube();
        let tri = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 0.5, 0.0)];
        let (mut a, mut b) = (Poly::new(&tri), Poly::default());
        let out = f.clip_poly(&mut a, &mut b).expect("it reaches into the cube");
        assert_eq!(out.points().len(), 4);
        assert!(out.points().iter().all(|p| p.x <= 1.0));

        let far = tri.map(|p| p.add(Vec3::new(5.0, 0.0, 0.0)));
        assert!(!f.test_poly_inside(&far));
        assert!(f.test_poly_inside(&tri));
        assert!(!f.test_poly_inside_dirty(&tri));
    }

    #[test]
    fn too_many_planes_are_dropped() {
        let mut f = Frustum::default();
        f.create_from_planes(&[Plane { n: Vec3::new(0.0, 1.0, 0.0), d: 0.0 }; 20]);
        assert_eq!(f.planes().len(), MAX_PLANES);
        assert_eq!(f.mask(), 0xfff);
    }
}

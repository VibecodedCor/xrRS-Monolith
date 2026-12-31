//! Collision geometry of the level and of objects (`CDB::MODEL`) and the queries against it (`CDB::COLLIDER`), ported
//! from `xrCDB_ray.cpp`, `xrCDB_box.cpp`, `xrCDB_frustum.cpp` and `sse_intersect.h`, which were in `src/xrCDB`.
//!
//! Results come
//! out in the same order as in C++, because callers use "the first one".
//!
//! Every formula keeps the C++ order of operations, and every comparison keeps its direction:
//! `!(a > b)` and `a <= b` differ for NaN, and bad geometry does reach this code.

// The comparisons are written the way C++ has them on purpose.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_range_contains)]
#![allow(clippy::too_many_arguments)]

use crate::frustum::{Frustum, Poly, Visible};
use crate::math::Obb;
pub use ray_tree::RayTree;
pub use solid::Solid;
use core::arch::x86_64::*;
use std::sync::OnceLock;

mod build;
pub mod ray_tree;
mod solid;

// These live in `crate::math`. They are here too for the modules that still take them from here.
pub use crate::math::{scalar::max as std_max, scalar::min as std_min, Vec3, EPS, EPS_L, EPS_S};

/// Skip triangles facing away from the ray.
pub const OPT_CULL: u32 = 1 << 0;
/// Stop soon after the first hit. As in C++ this is checked between the two children of a
/// node, so a leaf pair can still report two.
pub const OPT_ONLYFIRST: u32 = 1 << 1;
/// Keep only the hit closest to the ray start.
pub const OPT_ONLYNEAREST: u32 = 1 << 2;
/// Box and frustum queries: test triangles exactly instead of roughly.
pub const OPT_FULL_TEST: u32 = 1 << 3;

// ---- ray against box ---------------------------------------------------------------------

/// `ray_t`.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub pos: Vec3,
    pub inv_dir: Vec3,
    pub fwd_dir: Vec3,
}

impl Ray {
    pub fn new(pos: Vec3, dir: Vec3) -> Ray {
        // The box test wants the infinities that a zero direction gives.
        Ray { pos, inv_dir: Vec3::new(1.0 / dir.x, 1.0 / dir.y, 1.0 / dir.z), fwd_dir: dir }
    }
}

#[inline(always)]
fn load(v: Vec3) -> __m128 {
    // SAFETY: SSE is part of every x86_64 CPU.
    unsafe { _mm_setr_ps(v.x, v.y, v.z, 0.0) }
}

/// `isect_sse`: whether the ray hits the box, and the distance to it (negative from inside).
/// The operand order of each min and max filters out the NaN from `0 * infinity`.
#[inline(always)]
fn isect_sse_ps(box_min: __m128, box_max: __m128, pos: __m128, inv_dir: __m128) -> (bool, f32) {
    // SAFETY: SSE is part of every x86_64 CPU.
    unsafe {
        let plus_inf = _mm_set1_ps(f32::INFINITY);
        let minus_inf = _mm_set1_ps(f32::NEG_INFINITY);

        let l1 = _mm_mul_ps(_mm_sub_ps(box_min, pos), inv_dir);
        let l2 = _mm_mul_ps(_mm_sub_ps(box_max, pos), inv_dir);

        let mut lmax = _mm_max_ps(_mm_min_ps(l1, plus_inf), _mm_min_ps(l2, plus_inf));
        let mut lmin = _mm_min_ps(_mm_max_ps(l1, minus_inf), _mm_max_ps(l2, minus_inf));

        // Fold x, y, z together. The unused fourth lane never reaches the result.
        lmax = _mm_min_ss(lmax, _mm_shuffle_ps::<0x39>(lmax, lmax));
        lmin = _mm_max_ss(lmin, _mm_shuffle_ps::<0x39>(lmin, lmin));
        lmax = _mm_min_ss(lmax, _mm_movehl_ps(lmax, lmax));
        lmin = _mm_max_ss(lmin, _mm_movehl_ps(lmin, lmin));

        let hit = _mm_comige_ss(lmax, _mm_setzero_ps()) & _mm_comige_ss(lmax, lmin);
        (hit != 0, _mm_cvtss_f32(lmin))
    }
}

pub fn isect_sse(min: Vec3, max: Vec3, ray: &Ray) -> (bool, f32) {
    isect_sse_ps(load(min), load(max), load(ray.pos), load(ray.inv_dir))
}

/// `_box_sse` for a cube; `r` is half of its half size.
pub fn ray_cube(ray: &Ray, center: Vec3, r: f32) -> (bool, f32) {
    let vr = Vec3::splat(r + r);
    isect_sse(center.sub(vr), center.add(vr), ray)
}

// ---- ray against triangle ----------------------------------------------------------------

/// The corners of a triangle, left where they are: copying them first costs nearly a tenth of the
/// time of a ray query.
pub type Corners<'a> = [&'a Vec3; 3];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TriHit {
    pub u: f32,
    pub v: f32,
    pub range: f32,
}

/// `cform_ray_collider::_tri`. The range can be negative: the caller checks it.
#[inline(always)]
pub fn ray_tri(pos: Vec3, dir: Vec3, p: Corners, cull: bool) -> Option<TriHit> {
    let p = p.map(|v| *v);
    let edge1 = p[1].sub(p[0]);
    let edge2 = p[2].sub(p[0]);
    let pvec = dir.cross(edge2);
    let det = edge1.dot(pvec);
    if cull {
        if det < EPS {
            return None;
        }
        let tvec = pos.sub(p[0]);
        let u = tvec.dot(pvec);
        if u < 0.0 || u > det {
            return None;
        }
        let qvec = tvec.cross(edge1);
        let v = dir.dot(qvec);
        if v < 0.0 || u + v > det {
            return None;
        }
        let range = edge2.dot(qvec);
        let inv_det = 1.0 / det;
        Some(TriHit { u: u * inv_det, v: v * inv_det, range: range * inv_det })
    } else {
        if det > -EPS && det < EPS {
            return None;
        }
        let inv_det = 1.0 / det;
        let tvec = pos.sub(p[0]);
        let u = tvec.dot(pvec) * inv_det;
        if u < 0.0 || u > 1.0 {
            return None;
        }
        let qvec = tvec.cross(edge1);
        let v = dir.dot(qvec) * inv_det;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        Some(TriHit { u, v, range: edge2.dot(qvec) * inv_det })
    }
}

// ---- axis-aligned box against box and triangle -------------------------------------------

/// `cform_box_collider`, without the query state.
#[derive(Clone, Copy, Debug)]
pub struct AaBox {
    min: Vec3,
    max: Vec3,
    center: Vec3,
    extents: Vec3,
}

impl AaBox {
    pub fn new(center: Vec3, extents: Vec3) -> AaBox {
        AaBox { min: center.sub(extents), max: center.add(extents), center, extents }
    }

    #[inline]
    pub fn hits_box(&self, c: Vec3, e: Vec3) -> bool {
        !(self.max.x < c.x - e.x
            || self.max.y < c.y - e.y
            || self.max.z < c.z - e.z
            || self.min.x > c.x + e.x
            || self.min.y > c.y + e.y
            || self.min.z > c.z + e.z)
    }

    /// Separating axis test: the box axes, the plane of the triangle and, with `full`, the
    /// nine axes across one edge of each. Without them a near miss can count as a hit.
    pub fn hits_tri(&self, p: Corners, full: bool) -> bool {
        let p = p.map(|v| *v);
        let ext = self.extents;
        let v = [p[0].sub(self.center), p[1].sub(self.center), p[2].sub(self.center)];

        let apart = |a: f32, b: f32, c: f32, e: f32| {
            let (mut min, mut max) = (a, a);
            for x in [b, c] {
                if x < min {
                    min = x;
                }
                if x > max {
                    max = x;
                }
            }
            min > e || max < -e
        };
        if apart(v[0].x, v[1].x, v[2].x, ext.x)
            || apart(v[0].y, v[1].y, v[2].y, ext.y)
            || apart(v[0].z, v[1].z, v[2].z, ext.z)
        {
            return false;
        }

        let e0 = v[1].sub(v[0]);
        let e1 = v[2].sub(v[1]);
        let normal = e0.cross(e1);
        if !plane_hits_box(normal, normal.neg().dot(v[0]), ext) {
            return false;
        }

        if full {
            // Both ends of an edge land on the same point of these axes, so two vertices are
            // enough: one end and the opposite corner. Which end is taken decides the
            // rounding, so the choice made in C++ is kept for every axis.
            let on_x = |e: Vec3, a: Vec3, b: Vec3| {
                let (min, max) = (e.z * a.y - e.y * a.z, e.z * b.y - e.y * b.z);
                axis_misses(min, max, e.z.abs() * ext.y + e.y.abs() * ext.z)
            };
            let on_y = |e: Vec3, a: Vec3, b: Vec3| {
                let (min, max) = (e.x * a.z - e.z * a.x, e.x * b.z - e.z * b.x);
                axis_misses(min, max, e.z.abs() * ext.x + e.x.abs() * ext.z)
            };
            let on_z = |e: Vec3, a: Vec3, b: Vec3| {
                let (min, max) = (e.y * a.x - e.x * a.y, e.y * b.x - e.x * b.y);
                axis_misses(min, max, e.y.abs() * ext.x + e.x.abs() * ext.y)
            };
            // Taken from the original vertices, unlike the other two edges.
            let e2 = p[0].sub(p[2]);
            if on_x(e0, v[0], v[2])
                || on_y(e0, v[0], v[2])
                || on_z(e0, v[1], v[2])
                || on_x(e1, v[0], v[2])
                || on_y(e1, v[0], v[2])
                || on_z(e1, v[0], v[1])
                || on_x(e2, v[0], v[1])
                || on_y(e2, v[0], v[1])
                || on_z(e2, v[1], v[2])
            {
                return false;
            }
        }
        true
    }
}

#[inline(always)]
fn axis_misses(a: f32, b: f32, rad: f32) -> bool {
    let (min, max) = if a > b { (b, a) } else { (a, b) };
    min > rad || max < -rad
}

/// `planeBoxOverlap`: whether a plane cuts a box centred on the origin.
#[inline]
pub fn plane_hits_box(normal: Vec3, d: f32, half: Vec3) -> bool {
    let near = |n: f32, h: f32| if n > 0.0 { -h } else { h };
    let vmin = Vec3::new(near(normal.x, half.x), near(normal.y, half.y), near(normal.z, half.z));
    if normal.dot(vmin) + d > 0.0 {
        return false;
    }
    normal.dot(vmin.neg()) + d >= 0.0
}

// ---- the model ---------------------------------------------------------------------------

/// `CDB::TRI`. `dummy` packs material (14 bits), two flags and sector (16 bits).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Tri {
    pub verts: [u32; 3],
    pub dummy: u32,
}

impl Tri {
    /// Its number among all materials
    pub fn material(&self) -> u16 {
        (self.dummy & 0x3fff) as u16
    }
    /// `suppress_wm`: nothing leaves a mark on it.
    pub(crate) fn takes_no_marks(&self) -> bool {
        self.dummy & 1 << 15 != 0
    }
}

/// `CDB::RESULT`. Only ray queries fill `range`, `u` and `v`; for the others they are 0.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    pub verts: [Vec3; 3],
    pub dummy: u32,
    pub id: i32,
    pub range: f32,
    pub u: f32,
    pub v: f32,
}

/// Vertices, triangles and tree of a `CDB::MODEL`.
///
/// The vertices and triangles have fixed places, which C++ knows. It may change them, such as the material of a triangle.
pub struct LevelModel {
    verts: *mut [Vec3],
    tris: *mut [Tri],
    /// `None` in it: there is not one good triangle.
    tree: OnceLock<Option<RayTree>>,
}

// SAFETY: the two pointers are this one's own, and nothing in Rust writes through them.
unsafe impl Send for LevelModel {}
unsafe impl Sync for LevelModel {}

impl LevelModel {
    /// Without its tree yet: no query has a result before [`LevelModel::build_tree`].
    pub fn new(verts: &[Vec3], tris: &[Tri]) -> LevelModel {
        LevelModel { verts: Box::into_raw(verts.into()), tris: Box::into_raw(tris.into()), tree: OnceLock::new() }
    }

    /// Returns how many triangles have a corner that is not there: no query finds those.
    pub fn build_tree(&self) -> usize {
        self.wait();
        self.tris().iter().filter(|t| t.verts.iter().any(|&v| v as usize >= self.verts.len())).count()
    }

    /// Until the tree is there. If nobody makes it yet, this does.
    pub fn wait(&self) {
        self.tree.get_or_init(|| build::build(self.verts(), self.tris()));
    }

    /// As [`Self::new`], from places in a file that need not be even
    ///
    /// # Safety
    /// There are as many of both.
    pub unsafe fn from_file(verts: *const Vec3, vert_count: usize, tris: *const Tri, tri_count: usize) -> LevelModel {
        unsafe fn copy<T: Copy>(from: *const T, count: usize) -> *mut [T] {
            let mut to = Vec::<T>::with_capacity(count);
            core::ptr::copy_nonoverlapping(from.cast::<u8>(), to.as_mut_ptr().cast::<u8>(), count * size_of::<T>());
            to.set_len(count);
            Box::into_raw(to.into_boxed_slice())
        }
        LevelModel { verts: copy(verts, vert_count), tris: copy(tris, tri_count), tree: OnceLock::new() }
    }

    #[inline]
    pub fn verts(&self) -> &[Vec3] {
        // SAFETY: from a box, which goes with `self`.
        unsafe { &*self.verts }
    }

    #[inline]
    pub fn tris(&self) -> &[Tri] {
        // SAFETY: as above.
        unsafe { &*self.tris }
    }

    pub fn tree(&self) -> Option<&RayTree> {
        self.tree.get()?.as_ref()
    }

    /// For the queries. `None` before the tree is there.
    #[inline]
    pub fn view(&self) -> Option<Model<'_>> {
        Some(Model { tree: self.tree()?, verts: self.verts(), tris: self.tris() })
    }

    /// The memory it takes
    pub fn bytes(&self) -> usize {
        size_of::<Self>() + size_of_val(self.verts()) + size_of_val(self.tris()) + self.tree().map_or(0, RayTree::bytes)
    }

    /// [`box_query`], with nothing found before the tree is there.
    pub fn box_query(&self, center: Vec3, half: Vec3, mode: u32, emit: &mut dyn FnMut(&Hit)) {
        if let Some(model) = self.view() {
            box_query(model, center, half, mode, emit);
        }
    }
}

impl Drop for LevelModel {
    fn drop(&mut self) {
        // SAFETY: both came from boxes, and nothing uses them any more.
        unsafe {
            drop(Box::from_raw(self.verts));
            drop(Box::from_raw(self.tris));
        }
    }
}

/// A [`LevelModel`] that is ready.
#[derive(Clone, Copy)]
pub struct Model<'a> {
    tree: &'a RayTree,
    verts: &'a [Vec3],
    tris: &'a [Tri],
}

impl<'a> Model<'a> {
    /// The triangle and its corners. `None` for a number outside the model, where C++ would
    /// read past the end.
    #[inline(always)]
    pub(crate) fn tri(&self, prim: u32) -> Option<(u32, Corners<'a>)> {
        let t = self.tris.get(prim as usize)?;
        let v = |i: usize| self.verts.get(t.verts[i] as usize);
        Some((t.dummy, [v(0)?, v(1)?, v(2)?]))
    }
}

/// One kind of query: what to do at a box and at a triangle.
trait Query {
    /// What a node passes down to its children.
    type State: Copy;
    /// `None` to skip everything in this box.
    fn enter(&mut self, center: Vec3, extents: Vec3, state: Self::State) -> Option<Self::State>;
    /// `enter` for two boxes at once: their middles and half their sizes along x, y and z. `None` if the
    /// triangles in the first one can change the answer for the second one, or if it is no faster.
    #[inline(always)]
    fn enter_two(&mut self, _: &[[f32; 4]; 3], _: Self::State) -> Option<[Option<Self::State>; 2]> {
        None
    }
    fn prim(&mut self, prim: u32);
    /// Checked between the two children of a node.
    fn stop(&self) -> bool;
}

/// Where the hits of a query go, with the "only first" rule.
struct Sink<'s> {
    emit: &'s mut dyn FnMut(&Hit),
    only_first: bool,
    any: bool,
}

impl<'s> Sink<'s> {
    fn new(mode: u32, emit: &'s mut dyn FnMut(&Hit)) -> Self {
        Sink { emit, only_first: mode & OPT_ONLYFIRST != 0, any: false }
    }
    fn add(&mut self, hit: &Hit) {
        self.any = true;
        (self.emit)(hit);
    }
    #[inline(always)]
    fn stop(&self) -> bool {
        self.only_first && self.any
    }
}

struct RayQuery<'a, 's> {
    model: Model<'a>,
    ray: Ray,
    // Two of its parts again, ready for the box test.
    pos: __m128,
    inv_dir: __m128,
    range: f32,
    cull: bool,
    nearest: bool,
    best: Option<Hit>,
    sink: Sink<'s>,
}

impl Query for RayQuery<'_, '_> {
    type State = ();

    #[inline(always)]
    fn enter(&mut self, center: Vec3, extents: Vec3, _: ()) -> Option<()> {
        let (c, e) = (load(center), load(extents));
        // SAFETY: SSE is part of every x86_64 CPU.
        let (min, max) = unsafe { (_mm_sub_ps(c, e), _mm_add_ps(c, e)) };
        let (hit, dist) = isect_sse_ps(min, max, self.pos, self.inv_dir);
        if !hit || dist > self.range {
            return None;
        }
        Some(())
    }

    #[inline(always)]
    fn prim(&mut self, prim: u32) {
        let Some((dummy, p)) = self.model.tri(prim) else { return };
        let Some(t) = ray_tri(self.ray.pos, self.ray.fwd_dir, p, self.cull) else { return };
        if t.range <= 0.0 || t.range > self.range {
            return;
        }
        let hit = Hit { verts: p.map(|v| *v), dummy, id: prim as i32, range: t.range, u: t.u, v: t.v };
        if !self.nearest {
            self.sink.add(&hit);
            return;
        }
        if let Some(best) = &self.best {
            if !(hit.range < best.range) {
                return;
            }
        }
        self.best = Some(hit);
        // From here on only boxes and triangles closer than this one matter.
        self.range = t.range;
    }

    #[inline(always)]
    fn stop(&self) -> bool {
        self.sink.stop() || (self.sink.only_first && self.best.is_some())
    }
}

/// `COLLIDER::ray_query`. Reports nothing when `start` is not a finite point.
pub fn ray_query(model: Model, start: Vec3, dir: Vec3, range: f32, mode: u32, emit: &mut dyn FnMut(&Hit)) {
    if !(start.x.is_finite() && start.y.is_finite() && start.z.is_finite()) {
        return;
    }
    if !model.tree.deep {
        return model.tree.ray_query(&model, start, dir, range, mode, emit);
    }
    let ray = Ray::new(start, dir);
    let mut q = RayQuery {
        model,
        ray,
        pos: load(ray.pos),
        inv_dir: load(ray.inv_dir),
        range,
        cull: mode & OPT_CULL != 0,
        nearest: mode & OPT_ONLYNEAREST != 0,
        best: None,
        sink: Sink::new(mode, emit),
    };
    model.tree.search(&mut q, ());
    if let Some(best) = q.best {
        q.sink.add(&best);
    }
}

/// The two pairs of numbers for one direction in [`Query::enter_two`], in the first two places.
#[inline(always)]
fn middles_and_halves(axis: &[f32; 4]) -> (__m128, __m128) {
    // SAFETY: SSE is part of every x86_64 CPU, and four numbers are read.
    unsafe {
        let all = _mm_loadu_ps(axis.as_ptr());
        (all, _mm_movehl_ps(all, all))
    }
}

/// The two box queries differ only in their tests.
trait Volume {
    fn hits_box(&self, center: Vec3, extents: Vec3) -> bool;
    /// `hits_box` for two boxes, see [`Query::enter_two`]: a bit for each.
    fn hits_two(&self, boxes: &[[f32; 4]; 3]) -> i32;
    fn hits_tri(&self, p: Corners, full: bool) -> bool;
}

impl Volume for AaBox {
    #[inline(always)]
    fn hits_box(&self, center: Vec3, extents: Vec3) -> bool {
        AaBox::hits_box(self, center, extents)
    }
    #[inline(always)]
    fn hits_two(&self, boxes: &[[f32; 4]; 3]) -> i32 {
        let sides = [(self.min.x, self.max.x), (self.min.y, self.max.y), (self.min.z, self.max.z)];
        // SAFETY: SSE is part of every x86_64 CPU.
        unsafe {
            let mut apart = _mm_setzero_ps();
            for (axis, (min, max)) in boxes.iter().zip(sides) {
                let (c, e) = middles_and_halves(axis);
                let below = _mm_cmplt_ps(_mm_set1_ps(max), _mm_sub_ps(c, e));
                let above = _mm_cmpgt_ps(_mm_set1_ps(min), _mm_add_ps(c, e));
                apart = _mm_or_ps(apart, _mm_or_ps(below, above));
            }
            !_mm_movemask_ps(apart) & 3
        }
    }
    #[inline(always)]
    fn hits_tri(&self, p: Corners, full: bool) -> bool {
        AaBox::hits_tri(self, p, full)
    }
}

impl Volume for Obb {
    #[inline(always)]
    fn hits_box(&self, center: Vec3, extents: Vec3) -> bool {
        Obb::hits_box(self, center, extents)
    }
    #[inline(always)]
    fn hits_two(&self, boxes: &[[f32; 4]; 3]) -> i32 {
        let (center, half, axes) = (self.translate, self.halfsize, self.rotate.axes());
        let abs = axes.map(Vec3::abs);
        // SAFETY: SSE is part of every x86_64 CPU.
        unsafe {
            let sign = _mm_set1_ps(-0.0);
            let numbers = boxes.map(|axis| middles_and_halves(&axis));
            let diff = [0, 1, 2].map(|i| _mm_sub_ps(_mm_set1_ps(center.at(i)), numbers[i].0));
            let extents = numbers.map(|(_, e)| e);
            let dot = |a: [__m128; 3], b: Vec3| {
                let part = |i: usize| _mm_mul_ps(a[i], _mm_set1_ps(b.at(i)));
                _mm_add_ps(_mm_add_ps(part(0), part(1)), part(2))
            };
            let mut apart = _mm_setzero_ps();
            for i in 0..3 {
                let radius = half.x * abs[0].at(i) + half.y * abs[1].at(i) + half.z * abs[2].at(i);
                let reach = _mm_add_ps(extents[i], _mm_set1_ps(radius));
                apart = _mm_or_ps(apart, _mm_cmpgt_ps(_mm_andnot_ps(sign, diff[i]), reach));
            }
            if _mm_movemask_ps(apart) & 3 == 3 {
                return 0;
            }
            for i in 0..3 {
                let reach = _mm_add_ps(_mm_set1_ps(half.at(i)), dot(extents, abs[i]));
                apart = _mm_or_ps(apart, _mm_cmpgt_ps(_mm_andnot_ps(sign, dot(diff, axes[i])), reach));
            }
            !_mm_movemask_ps(apart) & 3
        }
    }
    #[inline(always)]
    fn hits_tri(&self, p: Corners, full: bool) -> bool {
        Obb::hits_tri(self, p.map(|v| *v), full)
    }
}

struct VolumeQuery<'a, 's, V> {
    model: Model<'a>,
    volume: V,
    full: bool,
    sink: Sink<'s>,
}

impl<V: Volume> Query for VolumeQuery<'_, '_, V> {
    type State = ();

    #[inline(always)]
    fn enter(&mut self, center: Vec3, extents: Vec3, _: ()) -> Option<()> {
        self.volume.hits_box(center, extents).then_some(())
    }
    #[inline(always)]
    fn enter_two(&mut self, boxes: &[[f32; 4]; 3], _: ()) -> Option<[Option<()>; 2]> {
        let hit = self.volume.hits_two(boxes);
        Some([(hit & 1 != 0).then_some(()), (hit & 2 != 0).then_some(())])
    }
    #[inline(always)]
    fn prim(&mut self, prim: u32) {
        let Some((dummy, p)) = self.model.tri(prim) else { return };
        if self.volume.hits_tri(p, self.full) {
            self.sink.add(&Hit { verts: p.map(|v| *v), dummy, id: prim as i32, ..Hit::default() });
        }
    }
    #[inline(always)]
    fn stop(&self) -> bool {
        self.sink.stop()
    }
}

fn volume_query<V: Volume>(model: Model, volume: V, mode: u32, emit: &mut dyn FnMut(&Hit)) {
    let full = mode & OPT_FULL_TEST != 0;
    let mut q = VolumeQuery { model, volume, full, sink: Sink::new(mode, emit) };
    model.tree.search(&mut q, ());
}

/// `COLLIDER::box_query`.
pub fn box_query(model: Model, center: Vec3, dim: Vec3, mode: u32, emit: &mut dyn FnMut(&Hit)) {
    volume_query(model, AaBox::new(center, dim), mode, emit);
}

/// `COLLIDER::obb_query`. The C++ side passes its `box_mode` here, not its `obb_mode`, as it has always done.
pub fn obb_query(model: Model, obb: &Obb, mode: u32, emit: &mut dyn FnMut(&Hit)) {
    volume_query(model, *obb, mode, emit);
}

struct FrustumQuery<'a, 's> {
    model: Model<'a>,
    frustum: &'a Frustum,
    full: bool,
    src: Poly,
    dst: Poly,
    sink: Sink<'s>,
}

impl Query for FrustumQuery<'_, '_> {
    /// The planes that still cut the box; children need no test against the others.
    type State = u32;

    #[inline(always)]
    fn enter(&mut self, center: Vec3, extents: Vec3, mut mask: u32) -> Option<u32> {
        let (min, max) = (center.sub(extents), center.add(extents));
        match self.frustum.test_aabb(min, max, &mut mask) {
            Visible::None => None,
            _ => Some(mask),
        }
    }
    #[inline(always)]
    fn prim(&mut self, prim: u32) {
        let Some((dummy, p)) = self.model.tri(prim) else { return };
        if self.full {
            self.src.set(&p.map(|v| *v));
            if self.frustum.clip_poly(&mut self.src, &mut self.dst).is_none() {
                return;
            }
        }
        self.sink.add(&Hit { verts: p.map(|v| *v), dummy, id: prim as i32, ..Hit::default() });
    }
    #[inline(always)]
    fn stop(&self) -> bool {
        self.sink.stop()
    }
}

/// `COLLIDER::frustum_query`.
pub fn frustum_query(model: Model, frustum: &Frustum, mode: u32, emit: &mut dyn FnMut(&Hit)) {
    let mut q = FrustumQuery {
        model,
        frustum,
        full: mode & OPT_FULL_TEST != 0,
        src: Poly::default(),
        dst: Poly::default(),
        sink: Sink::new(mode, emit),
    };
    model.tree.search(&mut q, frustum.mask());
}

// ---- C interface, declared for C++ in src/xrCDB/xr_rs_cdb.h ------------------------------

/// Called once per result. Must not throw.
pub type CEmit = unsafe extern "C" fn(ctx: *mut core::ffi::c_void, hit: *const Hit);

/// `own_verts` and `own_tris` get the places of the copies.
///
/// # Safety
/// `verts` and `tris` must point to that many.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_model_new(
    verts: *const Vec3,
    verts_count: u32,
    tris: *const Tri,
    tris_count: u32,
    own_verts: *mut *mut Vec3,
    own_tris: *mut *mut Tri,
) -> *mut LevelModel {
    let verts = core::slice::from_raw_parts(verts, verts_count as usize);
    let tris = core::slice::from_raw_parts(tris, tris_count as usize);
    let model = LevelModel::new(verts, tris);
    *own_verts = model.verts as *mut Vec3;
    *own_tris = model.tris as *mut Tri;
    Box::into_raw(Box::new(model))
}

/// # Safety
/// `model` must come from [`xr_rs_cdb_model_new`], and is gone afterwards. It may be null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_model_free(model: *mut LevelModel) {
    if !model.is_null() {
        drop(Box::from_raw(model));
    }
}

/// [`LevelModel::build_tree`].
///
/// # Safety
/// `model` must come from [`xr_rs_cdb_model_new`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_model_build_tree(model: *const LevelModel) -> u32 {
    (*model).build_tree() as u32
}

/// # Safety
/// `model` must come from [`xr_rs_cdb_model_new`] or be null; `start` and `dir` must be readable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_ray_query(
    model: *const LevelModel,
    start: *const Vec3,
    dir: *const Vec3,
    range: f32,
    mode: u32,
    emit: CEmit,
    ctx: *mut core::ffi::c_void,
) {
    let Some(model) = model.as_ref().and_then(LevelModel::view) else { return };
    ray_query(model, *start, *dir, range, mode, &mut |h| emit(ctx, h));
}

/// # Safety
/// `model` must come from [`xr_rs_cdb_model_new`] or be null; `center` and `dim` must be readable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_box_query(
    model: *const LevelModel,
    center: *const Vec3,
    dim: *const Vec3,
    mode: u32,
    emit: CEmit,
    ctx: *mut core::ffi::c_void,
) {
    let Some(model) = model.as_ref().and_then(LevelModel::view) else { return };
    box_query(model, *center, *dim, mode, &mut |h| emit(ctx, h));
}

/// # Safety
/// `model` must come from [`xr_rs_cdb_model_new`] or be null; `obb` must point to an `Fobb`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_obb_query(
    model: *const LevelModel,
    obb: *const Obb,
    mode: u32,
    emit: CEmit,
    ctx: *mut core::ffi::c_void,
) {
    let Some(model) = model.as_ref().and_then(LevelModel::view) else { return };
    obb_query(model, &*obb, mode, &mut |h| emit(ctx, h));
}

/// # Safety
/// `model` must come from [`xr_rs_cdb_model_new`] or be null; `frustum` must point to a `CFrustum`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_frustum_query(
    model: *const LevelModel,
    frustum: *const Frustum,
    mode: u32,
    emit: CEmit,
    ctx: *mut core::ffi::c_void,
) {
    let Some(model) = model.as_ref().and_then(LevelModel::view) else { return };
    frustum_query(model, &*frustum, mode, &mut |h| emit(ctx, h));
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: Vec3 = Vec3::new(0.0, 0.0, 0.0);

    /// Two floor triangles at y = 0 and y = -1. The upper one comes first in the tree.
    fn floors() -> LevelModel {
        let mut verts = Vec::new();
        for y in [0.0, -9.0] {
            verts.push(Vec3::new(-1.0, y, -1.0));
            verts.push(Vec3::new(0.0, y, 1.0));
            verts.push(Vec3::new(1.0, y, -1.0));
        }
        let model = LevelModel::new(&verts, &[Tri { verts: [3, 4, 5], dummy: 7 }, Tri { verts: [0, 1, 2], dummy: 9 }]);
        assert!(model.view().is_none());
        assert_eq!(model.build_tree(), 0);
        model
    }

    /// Upwards from below both of them
    fn ray(model: &LevelModel, mode: u32, range: f32) -> Vec<(i32, f32)> {
        let mut out = Vec::new();
        let (start, up) = (Vec3::new(0.0, -11.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        ray_query(model.view().unwrap(), start, up, range, mode, &mut |h| out.push((h.id, h.range)));
        out
    }

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(core::mem::size_of::<Tri>(), 16);
        assert_eq!(core::mem::size_of::<Hit>(), 56);
        assert_eq!(core::mem::size_of::<Obb>(), 60);
    }

    #[test]
    fn ray_modes() {
        let m = floors();
        assert_eq!(ray(&m, 0, 100.0), [(1, 11.0), (0, 2.0)]);
        assert_eq!(ray(&m, OPT_ONLYFIRST, 100.0), [(1, 11.0)]);
        assert_eq!(ray(&m, OPT_ONLYNEAREST, 100.0), [(0, 2.0)]);
        assert_eq!(ray(&m, 0, 2.5), [(0, 2.0)]);
        assert_eq!(ray(&m, 0, 1.0), []);
    }

    #[test]
    fn ray_from_nowhere_is_refused() {
        let start = Vec3::new(f32::NAN, 0.0, 0.0);
        ray_query(floors().view().unwrap(), start, O, 1.0, 0, &mut |_| panic!("no results expected"));
    }

    #[test]
    fn box_and_obb_modes() {
        let model = floors();
        let m = model.view().unwrap();
        let ids = |mode, y: f32, half: f32| {
            let (c, e) = (Vec3::new(0.0, y, 0.0), Vec3::new(half, half, half));
            let mut aa = Vec::new();
            box_query(m, c, e, mode, &mut |h| aa.push(h.id));
            let mut oriented = Vec::new();
            let obb = Obb { translate: c, halfsize: e, ..Obb::UNIT };
            obb_query(m, &obb, mode, &mut |h| oriented.push(h.id));
            assert_eq!(aa, oriented);
            aa
        };
        assert_eq!(ids(OPT_FULL_TEST, 0.0, 0.25), [1]);
        assert_eq!(ids(OPT_FULL_TEST, -4.5, 5.0), [1, 0]);
        assert_eq!(ids(OPT_FULL_TEST | OPT_ONLYFIRST, -4.5, 5.0), [1]);
        assert_eq!(ids(0, 3.0, 0.5), []);
    }

    #[test]
    fn a_file_need_not_be_even() {
        let corners = [Vec3::new(-1.0, 0.0, -1.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, -1.0)];
        let mut file = vec![0u8];
        file.extend(corners.iter().flat_map(|v| [v.x, v.y, v.z]).flat_map(f32::to_le_bytes));
        file.extend([0u32, 1, 2, 7, 2, 1, 0, 8].iter().flat_map(|n| n.to_le_bytes()));
        let m = unsafe { LevelModel::from_file(file.as_ptr().add(1).cast(), 3, file.as_ptr().add(37).cast(), 2) };
        assert!(m.view().is_none());
        m.wait();
        assert_eq!(ray(&m, 0, 100.0).len(), 2);
        assert_eq!((m.build_tree(), m.tris()[1].dummy), (0, 8));
    }

    #[test]
    fn damaged_triangles_are_skipped() {
        let corners = [Vec3::new(-1.0, 0.0, -1.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, -1.0)];
        let tris = [[0, 1, 50], [0, 1, 2], [u32::MAX, 0, 0]].map(|verts| Tri { verts, dummy: 0 });
        let m = LevelModel::new(&corners, &tris);
        assert_eq!(m.build_tree(), 2);
        let mut found = Vec::new();
        m.box_query(O, Vec3::splat(1.0), 0, &mut |h| found.push(h.id));
        ray_query(m.view().unwrap(), Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 9.0, 0, &mut |h| found.push(h.id));
        assert_eq!(found, [1, 1]);
    }
}

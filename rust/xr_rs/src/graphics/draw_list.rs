//! Which parts of the level are drawn, and in which order. Ported from `r__dsgraph_build.cpp`, and
//! from the parts of `r__dsgraph_render.cpp` and `r__dsgraph_render_lods.cpp` that need no Direct3D.
//!
//! The geometry of a sector is a tree of visuals. [`walk`] goes down it, leaves out what is outside
//! the view, hidden or too small, chooses between a distant tree and its picture, and hands what is
//! left to [`super::level_lists`]. [`sort_items`] sorts a list of C++, and [`lod_quad`] makes the
//! picture of a distant tree. What moves is listed by [`super::moving_lists`].

use super::model::{kind, Visual, IGNORE_OPTIMIZATION, NO_SHADOW};
use super::settings::*;
use crate::frustum::{Frustum, Visible, MAX_PLANES};
use crate::math::scalar::{clamp, clamp_i, i_floor};
use crate::math::{crt, Box3, Matrix, Sphere, Vec2, Vec3, EPS};
use core::arch::x86_64::*;
use core::cell::RefCell;

// ---- the walk through a sector ---------------------------------------------------------------

/// Something that stays as long as it may be drawn
pub(super) type VisualPtr = *const Visual;

/// Where the camera is, and what counts as too small.
pub struct View {
    camera: Vec3,
    /// `r_ssaDISCARD`, `r_ssaLOD_A`, `r_ssaLOD_B`
    discard: f32,
    lod_a: f32,
    lod_b: f32,
    /// `ps_r__ssaDISCARD_fade_k`, `ps_r__ssaDISCARD_exp`
    fade: f32,
    fade_power: f32,
    /// `far_plane` of the weather, `ps_r4_full_detail_distance_scale`
    far_plane: f32,
    full_detail: f32,
    /// `Device.dwFrame`
    frame: u32,
    options: u32,
}
impl View {
    /// `far_plane`: below 0 without a weather
    pub(super) fn new(camera: Vec3, frame: u32, normal: bool, shadow_map: bool, far_plane: f32) -> Self {
        let full_detail = ps_r4_full_detail_distance_scale.get();
        let less = normal && full_detail < 1.0 && far_plane >= 0.0;
        let options = [(normal, NORMAL | TEST_HIDDEN), (shadow_map, ALL_TREES), (less, LESS_FAR_AWAY)];
        View {
            camera,
            discard: r_ssaDISCARD.get(),
            lod_a: r_ssaLOD_A.get(),
            lod_b: r_ssaLOD_B.get(),
            fade: ps_r__ssaDISCARD_fade_k.get(),
            fade_power: ps_r__ssaDISCARD_exp.get(),
            far_plane: if less { far_plane } else { 1.0 },
            full_detail: if less { full_detail } else { 1.0 },
            frame,
            options: options.iter().fold(0, |all, &(is, bits)| if is { all | bits } else { all }),
        }
    }
}

/// Bits of `options`. The picture for the player, not a shadow.
const NORMAL: u32 = 1 << 0;
/// Ask whether something hides it.
const TEST_HIDDEN: u32 = 1 << 1;
/// Trees are always drawn in full, for shadow maps.
const ALL_TREES: u32 = 1 << 2;
/// Far away, leave out more: `full_detail` counts.
const LESS_FAR_AWAY: u32 = 1 << 3;

/// `CalcSSA`: how large something looks, and the square of its distance.
#[inline(always)]
fn ssa(camera: Vec3, center: Vec3, radius: f32) -> (f32, f32) {
    let dist_sqr = camera.distance_to_sqr(center) + EPS;
    (radius * radius / dist_sqr, dist_sqr)
}

/// `GetFvectorHash`
fn hash(p: Vec3) -> u32 {
    let mut h = p.x.to_bits().wrapping_mul(73856093) ^ p.y.to_bits().wrapping_mul(19349663) ^ p.z.to_bits().wrapping_mul(83492791);
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ h >> 16
}

/// Four planes of a frustum, and for every axis whether the normal is negative.
#[derive(Clone, Copy)]
struct Four {
    normal: [__m128; 3],
    d: __m128,
    negative: [__m128; 3],
}

/// A frustum made ready to test many boxes against it.
#[derive(Clone, Copy)]
struct Planes {
    fours: [Four; MAX_PLANES / 4],
    count: usize,
}

impl Planes {
    fn new(frustum: &Frustum) -> Planes {
        let planes = frustum.planes();
        let four = |first: usize| {
            let get = |f: &dyn Fn(usize) -> f32| {
                let [a, b, c, d] = [0, 1, 2, 3].map(|i| if first + i < planes.len() { f(first + i) } else { 0.0 });
                // SAFETY: every x86_64 processor has SSE2.
                unsafe { _mm_setr_ps(a, b, c, d) }
            };
            let negative = |bit: u32| get(&|i| if planes[i].aabb_overlap_id & bit != 0 { f32::from_bits(u32::MAX) } else { 0.0 });
            Four {
                normal: [get(&|i| planes[i].plane.n.x), get(&|i| planes[i].plane.n.y), get(&|i| planes[i].plane.n.z)],
                d: get(&|i| planes[i].plane.d),
                negative: [negative(4), negative(2), negative(1)],
            }
        };
        Planes { fours: [four(0), four(4), four(8)], count: planes.len() }
    }

    /// `testSAABB`, four planes at a time, with sums in the same order. The planes do not depend on
    /// each other: outside of any of them is outside, and each gives only its own bit of the mask.
    #[inline(always)]
    fn test(&self, Sphere { p, r }: &Sphere, bounds: &Box3, mask: &mut u32) -> Visible {
        // SAFETY: every x86_64 processor has SSE2.
        unsafe {
            let all = |v: Vec3| [_mm_set1_ps(v.x), _mm_set1_ps(v.y), _mm_set1_ps(v.z)];
            let (center, min, max) = (all(*p), all(bounds.min), all(bounds.max));
            let (radius, zero) = (_mm_set1_ps(*r), _mm_setzero_ps());
            let wanted = *mask & ((1 << self.count) - 1);
            let mut fully = 0;
            for (i, four) in self.fours.iter().enumerate() {
                let wanted = wanted >> (4 * i) & 15;
                if wanted == 0 {
                    continue;
                }
                let classify = |v: [__m128; 3]| {
                    let [x, y, z] = [0, 1, 2].map(|k| _mm_mul_ps(four.normal[k], v[k]));
                    _mm_add_ps(_mm_add_ps(_mm_add_ps(x, y), z), four.d)
                };
                // The corner that is `a` where the normal is negative
                let corner = |a: [__m128; 3], b: [__m128; 3]| {
                    [0, 1, 2].map(|k| _mm_or_ps(_mm_and_ps(four.negative[k], a[k]), _mm_andnot_ps(four.negative[k], b[k])))
                };
                let side = classify(center);
                let by_sphere = _mm_cmpge_ps(_mm_andnot_ps(_mm_set1_ps(-0.0), side), radius);
                let box_outside = _mm_cmpgt_ps(classify(corner(max, min)), zero);
                let outside = _mm_or_ps(_mm_cmpgt_ps(side, radius), _mm_andnot_ps(by_sphere, box_outside));
                if _mm_movemask_ps(outside) as u32 & wanted != 0 {
                    return Visible::None;
                }
                let box_inside = _mm_cmple_ps(classify(corner(min, max)), zero);
                fully |= (_mm_movemask_ps(_mm_or_ps(by_sphere, box_inside)) as u32 & wanted) << (4 * i);
            }
            *mask &= !fully;
        }
        if *mask != 0 {
            Visible::Partial
        } else {
            Visible::Fully
        }
    }
}

/// What a [`Walk`] asks about a visual, and where it puts it. All need a valid one.
pub(super) trait Sink {
    /// Whether nothing hides it
    unsafe fn visible(&self, visual: VisualPtr) -> bool;
    /// Whether it shines, and so is drawn however small it is
    unsafe fn emissive(&self, visual: VisualPtr) -> bool;
    /// The picture of a tree
    unsafe fn lod(&mut self, visual: VisualPtr, dist_sqr: f32, ssa: f32);
    unsafe fn insert(&mut self, visual: VisualPtr, dist_sqr: f32, radius: f32, ssa: f32);
}

/// How many visuals ahead the memory is asked for
const AHEAD: usize = 4;

/// One walk. All its functions need valid visuals, laid out as `view.layout` says.
struct Walk<'a, S> {
    view: &'a View,
    host: S,
    frustums: &'a [Planes],
    /// With more than one frustum: the planes still to be tested, for each frustum, of all visuals
    /// from the root to this one.
    masks: Vec<u32>,
    /// `fullDetailDistance` and `transitionRange`
    detail_distance: f32,
    transition: f32,
    /// `fade_start`
    fade_start: f32,
}

impl<'a, S: Sink> Walk<'a, S> {
    fn new(view: &'a View, host: S, frustums: &'a [Planes], masks: Vec<u32>) -> Self {
        let detail_distance = greater(100.0, view.far_plane * view.full_detail);
        Walk {
            view,
            host,
            frustums,
            masks,
            detail_distance,
            transition: greater(1.0, view.far_plane - detail_distance),
            fade_start: view.discard * view.fade,
        }
    }

    fn option(&self, bit: u32) -> bool {
        self.view.options & bit != 0
    }

    #[inline(always)]
    unsafe fn is_left_out(&self, visual: VisualPtr) -> bool {
        visual.is_null() || !self.option(NORMAL) && (*visual).flags & NO_SHADOW != 0
    }

    /// `add_Static`: for a single frustum. `mask`: its planes that are still to be tested.
    unsafe fn add(&mut self, visual: VisualPtr, mut mask: u32) {
        if self.is_left_out(visual) {
            return;
        }
        let vis = &raw const (*visual).vis;
        let seen = self.frustums[0].test(&(*vis).sphere, &(*vis).bounds, &mut mask);
        if seen == Visible::None || !self.is_seen(visual) {
            return;
        }
        if seen == Visible::Partial && (*visual).kind == kind::GROUP {
            let children = (*visual).parts.all();
            for (i, &child) in children.iter().enumerate() {
                self.fetch(children, i);
                self.add(child, mask);
            }
        } else {
            self.add_kind(visual);
        }
    }

    /// `add_Static_MultiFrustum`. The masks of the visual above are at the end of `masks`, and are
    /// there again afterwards.
    unsafe fn add_multi(&mut self, visual: VisualPtr) {
        if self.is_left_out(visual) {
            return;
        }
        let above = self.masks.len() - self.frustums.len();
        let (any, fully) = self.test_frustums(visual, above);
        if any && self.is_seen(visual) {
            if !fully && (*visual).kind == kind::GROUP {
                let children = (*visual).parts.all();
                for (i, &child) in children.iter().enumerate() {
                    self.fetch(children, i);
                    self.add_multi(child);
                }
            } else {
                self.add_kind(visual);
            }
        }
        self.masks.truncate(above + self.frustums.len());
    }

    /// Pushes the masks for what is below this visual. Returns whether it is inside of any frustum,
    /// and whether it is fully inside of one.
    unsafe fn test_frustums(&mut self, visual: VisualPtr, above: usize) -> (bool, bool) {
        let vis = &raw const (*visual).vis;
        let (mut any, mut fully) = (false, false);
        for (i, frustum) in self.frustums.iter().enumerate() {
            let mut mask = self.masks[above + i];
            let seen = match mask {
                0 => Visible::None,
                _ => frustum.test(&(*vis).sphere, &(*vis).bounds, &mut mask),
            };
            // If it is fully inside of one, nobody asks for the masks.
            self.masks.push(if seen == Visible::Partial { mask } else { 0 });
            any |= seen != Visible::None;
            fully |= seen == Visible::Fully;
        }
        (any, fully)
    }

    /// Neither too far away nor hidden.
    #[inline(always)]
    unsafe fn is_seen(&self, visual: VisualPtr) -> bool {
        if self.option(LESS_FAR_AWAY) && self.is_far(visual) {
            return false;
        }
        if !self.option(TEST_HIDDEN) {
            return true;
        }
        if self.view.frame < (*visual).vis.hom_frame {
            return true;
        }
        self.host.visible(visual)
    }

    /// `R4FullDetailRejectStatic`
    unsafe fn is_far(&self, visual: VisualPtr) -> bool {
        if (*visual).flags & IGNORE_OPTIMIZATION != 0 || (*visual).kind == kind::FAR {
            return false;
        }
        let Sphere { p, r } = (*visual).vis.sphere;
        let (ssa, dist_sqr) = ssa(self.view.camera, p, r);
        let nearest = dist_sqr.sqrt() - r;
        if nearest <= self.detail_distance {
            return false;
        }
        let transition = clamp((nearest - self.detail_distance) / self.transition, 0.0, 1.0);
        ssa <= self.view.discard * (1.0 + transition * 11.0)
    }

    /// Asks for the memory of the visuals that come soon after number `i`. They are all over the memory, and
    /// a level has more of them than stay in the cache from one picture to the next.
    #[inline(always)]
    fn fetch(&self, visuals: &[*mut Visual], i: usize) {
        // At the start of a list, all of the first ones
        let from = if i == 0 { 1 } else { i + AHEAD };
        for &visual in visuals.get(from..(i + AHEAD + 1).min(visuals.len())).unwrap_or_default() {
            for at in [0, 64] {
                // SAFETY: a hint, which may point anywhere.
                unsafe { _mm_prefetch::<_MM_HINT_T0>(visual.wrapping_byte_add(at).cast()) };
            }
        }
    }

    /// `add_leafs_Static`: everything here is in view.
    unsafe fn add_all(&mut self, visuals: &'a [*mut Visual]) {
        for (i, &visual) in visuals.iter().enumerate() {
            self.fetch(visuals, i);
            if !visual.is_null() && self.is_seen(visual) {
                self.add_kind(visual);
            }
        }
    }

    /// `add_leaf_Static` after its tests.
    unsafe fn add_kind(&mut self, visual: VisualPtr) {
        match (*visual).kind {
            kind::GROUP => self.add_all((*visual).parts.all()),
            kind::FAR => self.add_lod(visual),
            _ => self.insert(visual),
        }
    }

    /// A tree, or something else that is a picture from far away. In between it is both.
    unsafe fn add_lod(&mut self, visual: VisualPtr) {
        let Sphere { p, r } = (*visual).vis.sphere;
        let (ssa, dist_sqr) = ssa(self.view.camera, p, r);
        let ssa = ssa * (*visual).far_factor;
        if ssa < self.view.lod_a {
            if ssa < self.view.discard {
                return;
            }
            self.host.lod(visual, dist_sqr, ssa);
        }
        if ssa > self.view.lod_b || self.option(ALL_TREES) {
            self.add_all((*visual).parts.all());
        }
    }

    /// The first half of `r_dsgraph_insert_static`: leaves out what is too small. Near the limit,
    /// only some of it, chosen by its place.
    #[inline(always)]
    unsafe fn insert(&mut self, visual: VisualPtr) {
        let Sphere { p, r } = (*visual).vis.sphere;
        let (ssa, dist_sqr) = ssa(self.view.camera, p, r);
        if (ssa < self.view.discard || ssa < self.fade_start)
            && (*visual).flags & IGNORE_OPTIMIZATION == 0
            && self.is_too_small(p, ssa)
            && !self.host.emissive(visual)
        {
            return;
        }
        self.host.insert(visual, dist_sqr, r, ssa);
    }

    fn is_too_small(&self, p: Vec3, ssa: f32) -> bool {
        if ssa < self.view.discard {
            return true;
        }
        let survives = (ssa - self.view.discard) / (self.fade_start - self.view.discard);
        hash(p) as f32 * (1.0 / 4294967296.0) > power(survives, self.view.fade_power)
    }
}

/// Goes through everything below `root`, with a mask for each of the frustums.
pub(super) unsafe fn walk(view: &View, root: VisualPtr, frustums: &[Frustum], masks: &[u32], sink: impl Sink) {
    if let [frustum] = frustums {
        let planes = [Planes::new(frustum)];
        Walk::new(view, sink, &planes, Vec::new()).add(root, masks[0]);
    } else if frustums.len() > 1 {
        let planes: Vec<Planes> = frustums.iter().map(Planes::new).collect();
        let mut stack = Vec::with_capacity(16 * masks.len());
        stack.extend_from_slice(masks);
        Walk::new(view, sink, &planes, stack).add_multi(root);
    }
}

/// `_powf`
fn power(x: f32, y: f32) -> f32 {
    let is = |n: f32| (y - n).abs() < EPS;
    if is(2.0) {
        x * x
    } else if is(0.5) {
        x.sqrt()
    } else if is(1.0) {
        x
    } else if is(0.0) {
        1.0
    } else {
        crt::powf(x, y)
    }
}

/// `std::max(a, b)`
fn greater(a: f32, b: f32) -> f32 {
    if a < b {
        b
    } else {
        a
    }
}

// ---- things that move --------------------------------------------------------------------------

/// Whether something that moves looks smaller than `least`. `scale` is for the radius.
pub(super) fn looks_smaller(camera: Vec3, sphere: &Sphere, scale: f32, xform: &Matrix, least: f32) -> bool {
    ssa(camera, xform.transform_tiny(sphere.p), sphere.r * scale).0 < least
}

// ---- sorting -----------------------------------------------------------------------------------

/// How the items of a list are sorted. The key is at the start of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// `DSGraphItem<float, false>`: nearest first.
    Near,
    /// `DSGraphItem<float, true>`: farthest first.
    Far,
    /// `RenderPacket`: two numbers of 64 bits, made of the state, shaders and textures.
    State,
}

#[derive(Default)]
struct Scratch {
    short: Vec<u64>,
    long: Vec<([u64; 2], u32)>,
    /// `order[i]`: which item comes to place `i`
    order: Vec<u32>,
    kinds: Kinds,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::default();
}

/// Sorts `count` items of `SIZE` bytes in place, as `std::stable_sort` would: equal ones stay in
/// order. Sorts small keys and moves every item only once, because the items are large.
///
/// # Safety
/// The items must be there, and must not mind being moved as bytes.
pub unsafe fn sort_items<const SIZE: usize>(items: *mut [u8; SIZE], count: usize, order: Order) {
    if count < 2 || u32::try_from(count).is_err() {
        return;
    }
    SCRATCH.with_borrow_mut(|s| {
        match order {
            Order::Near | Order::Far => {
                // The key and then the number, as one number.
                s.short.clear();
                s.short.extend((0..count).map(|i| {
                    let key = ordered(items.add(i).cast::<f32>().read_unaligned());
                    let key = if order == Order::Far { !key } else { key };
                    (key as u64) << 32 | i as u64
                }));
                s.short.sort_unstable();
                s.order.clear();
                s.order.extend(s.short.iter().map(|&k| k as u32));
            }
            Order::State => {
                let keys = (0..count).map(|i| items.add(i).cast::<[u64; 2]>().read_unaligned());
                if count < MANY {
                    s.long.clear();
                    s.long.extend(keys.zip(0..));
                    s.long.sort_unstable();
                    s.order.clear();
                    s.order.extend(s.long.iter().map(|k| k.1));
                } else {
                    s.kinds.order(keys, count, &mut s.order);
                }
            }
        }
        // Round every circle of places that take each other's items.
        let order = &mut s.order[..];
        for start in 0..count {
            let mut from = order[start] as usize;
            if from == start {
                continue;
            }
            let mut to = start;
            let spare = items.add(start).read();
            while from != start {
                items.add(from).copy_to_nonoverlapping(items.add(to), 1);
                order[to] = to as u32;
                to = from;
                from = order[to] as usize;
            }
            items.add(to).write(spare);
            order[to] = to as u32;
        }
    });
}

/// From how many on [`Kinds`] is faster than sorting.
const MANY: usize = 48;

/// Many packets have the same key. This finds the different keys, and sorts only those.
#[derive(Default)]
struct Kinds {
    /// Hash table: number of a kind plus one, or 0
    table: Vec<u32>,
    /// Key, how many, and number
    kinds: Vec<([u64; 2], u32, u32)>,
    /// The kind of every item
    kind_of: Vec<u32>,
    /// For every kind: where its next item goes
    place: Vec<u32>,
}

impl Kinds {
    fn order(&mut self, keys: impl Iterator<Item = [u64; 2]>, count: usize, order: &mut Vec<u32>) {
        let size = (count * 2).next_power_of_two();
        let shift = 64 - size.trailing_zeros();
        self.table.clear();
        self.table.resize(size, 0);
        self.kinds.clear();
        self.kind_of.clear();
        self.kind_of.extend(keys.map(|key| {
            let mixed = (key[0] ^ key[1].rotate_left(29)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut slot = (mixed >> shift) as usize;
            loop {
                let found = self.table[slot];
                if found == 0 {
                    self.kinds.push((key, 1, self.kinds.len() as u32));
                    self.table[slot] = self.kinds.len() as u32;
                    return self.kinds.len() as u32 - 1;
                }
                let kind = &mut self.kinds[found as usize - 1];
                if kind.0 == key {
                    kind.1 += 1;
                    return found - 1;
                }
                slot = (slot + 1) & (size - 1);
            }
        }));
        self.kinds.sort_unstable_by_key(|k| k.0);
        self.place.clear();
        self.place.resize(self.kinds.len(), 0);
        let mut next = 0;
        for &(_, many, kind) in &self.kinds {
            self.place[kind as usize] = next;
            next += many;
        }
        order.clear();
        order.resize(count, 0);
        for (i, &kind) in self.kind_of.iter().enumerate() {
            let place = &mut self.place[kind as usize];
            order[*place as usize] = i as u32;
            *place += 1;
        }
    }
}

/// A number that is smaller for a smaller float.
fn ordered(f: f32) -> u32 {
    // Without a minus on zero
    let bits = (f + 0.0).to_bits();
    if bits >> 31 != 0 {
        !bits
    } else {
        bits | 1 << 31
    }
}

// ---- pictures of distant trees -----------------------------------------------------------------

/// `FLOD::_vertex`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LodVertex {
    pub(super) v: Vec3,
    pub(super) t: Vec2,
    pub(super) rgb_hemi: u32,
    pub(super) sun: u8,
}

/// `FLOD::_face`: how something looks from one side, which `n` points to
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LodFace {
    pub(super) v: [LodVertex; 4],
    pub(super) n: Vec3,
}

/// `FLOD::_hw`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LodOut {
    p: [Vec3; 2],
    n: [Vec3; 2],
    sun_af: u32,
    t: [Vec2; 2],
    rgb_hemi: [u32; 2],
}

/// The middle of `r_dsgraph_render_lods`: the four corners of the picture of a tree. It is a mix of
/// those two of its eight sides that face the camera most.
pub fn lod_quad(camera: Vec3, sphere: &Sphere, ssa: f32, ssa_b: f32, ssa_range: f32, faces: &[LodFace; 8], mut out: impl FnMut(LodOut)) {
    let byte = |f: f32| clamp_i(i_floor(f), 0, 255) as u32;
    let strength = byte((1.0 - (ssa - ssa_b) / ssa_range) * 255.0);
    let dir = sphere.p.sub(camera).normalize();
    let shift = dir.mul(-0.5 * sphere.r);

    // Those that face the camera most are last. Of equal ones the later.
    let mut sides = [(0.0, 0); 8];
    for (i, face) in faces.iter().enumerate() {
        let side = (dir.dot(face.n), i);
        let mut to = i;
        while to > 0 && side.0 < sides[to - 1].0 {
            sides[to] = sides[to - 1];
            to -= 1;
        }
        sides[to] = side;
    }
    let [.., (third, _), (second, b), (best, a)] = sides;
    let mix = byte((0.5 + 0.5 * (1.0 - (second - third) / (best - third))) * 255.5);
    let (a, b) = (&faces[a], &faces[b]);
    for i in [3, 0, 2, 1] {
        let (va, vb) = (&a.v[i], &b.v[i]);
        out(LodOut {
            p: [vb.v.add(shift), va.v.add(shift)],
            n: [b.n, a.n],
            sun_af: mix << 24 | (vb.sun as u32) << 16 | (va.sun as u32) << 8 | strength,
            t: [vb.t, va.t],
            rgb_hemi: [vb.rgb_hemi, va.rgb_hemi],
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn layouts_match_the_header() {
        assert_eq!(size_of::<LodVertex>(), 28);
        assert_eq!((size_of::<LodFace>(), size_of::<LodOut>()), (124, 76));
    }

    #[test]
    fn equal_keys_stay_in_order() {
        let keys = [2.0f32, 1.0, 2.0, -1.0, 0.0, -0.0, 1.0];
        let items = |order| {
            let mut v: Vec<(f32, u32)> = keys.iter().zip(0..).map(|(&k, i)| (k, i)).collect();
            unsafe { sort_items::<8>(v.as_mut_ptr().cast(), v.len(), order) };
            v.iter().map(|i| i.1).collect::<Vec<_>>()
        };
        assert_eq!(items(Order::Near), [3, 4, 5, 1, 6, 0, 2]);
        assert_eq!(items(Order::Far), [0, 2, 1, 6, 4, 5, 3]);
        // Many packets, by both ways to sort them
        for count in [MANY - 1, MANY, 1000] {
            let mut v: Vec<([u64; 2], u64)> = (0..count as u64).map(|i| ([i * i % 5, i * 7 % 11], i)).collect();
            let mut expected = v.clone();
            expected.sort_by_key(|i| i.0);
            unsafe { sort_items::<24>(v.as_mut_ptr().cast(), count, Order::State) };
            assert_eq!(v, expected);
        }
    }
    #[test]
    fn four_planes_at_a_time() {
        let mut n = 1u32;
        let mut some = || {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (n >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        let mut seen = [0; 3];
        for _ in 0..20_000 {
            let mut place = |by: f32| Vec3::new(some() * by, some() * by, some() * by);
            let mut f = Frustum::default();
            for _ in 0..MAX_PLANES {
                let n = place(1.0);
                f.add(crate::math::Plane { n: n.div(n.square_magnitude().sqrt()), d: -2.5 + place(0.5).x });
            }
            let (p, size) = (place(2.0), place(1.0));
            let size = Vec3::new(size.x.abs(), size.y.abs(), size.z.abs());
            let (sphere, bounds) = (Sphere { p, r: size.x + size.y }, Box3 { min: p.sub(size), max: p.add(size) });
            let (mut one, mut four) = (f.mask(), f.mask());
            let expected = f.test_saabb(p, sphere.r, bounds.min, bounds.max, &mut one);
            assert!(Planes::new(&f).test(&sphere, &bounds, &mut four) == expected);
            if expected != Visible::None {
                assert_eq!(one, four);
            }
            seen[expected as usize] += 1;
        }
        assert!(seen.iter().all(|&n| n > 100), "{seen:?}");
    }
}

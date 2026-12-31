//! The list of everything with a place in the level (objects, lights, physics), ported from
//! `ISpatial.cpp`, `ISpatial_q_*.cpp` and `ISpatial_verify.cpp`, which were in `src/xrCDB`: `ISpatial_DB` and its queries.
//!
//! It is an octree of cubes. Each is loose: it holds things that stick out by up to its own half
//! size, so where a thing goes depends only on its centre and radius, and it can move a little
//! without changing place.
//!
//! The things themselves belong to C++. The tree keeps their addresses and reads their type and
//! bounding sphere at every query, because the engine changes both without telling it.
//! A [`Space`] is what the game has: a tree with its lock, which counts the things in it ([`Thing`]).

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::cdb::{ray_cube, Ray};
use crate::frustum::{Frustum, Sides};
use crate::math::{Pick, Sphere, Vec3, EPS_L};
use core::arch::x86_64::*;
use core::ffi::c_void;
use core::mem::MaybeUninit;
use core::ptr::{null, null_mut, NonNull};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::AcqRel, Ordering::Relaxed};
#[cfg(any(not(windows), feature = "rigs"))]
use core::sync::atomic::{AtomicPtr, Ordering::Acquire, Ordering::Release};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Cubes of this half size are not divided further.
const SMALLEST: f32 = 8.0;
/// Half size of the root, whatever the level's own size: C++ ignores the box it is given.
const ROOT_CENTER: Vec3 = Vec3::new(0.0, 0.0, 0.0);
const ROOT_RADIUS: f32 = 1024.0;

/// `O_ONLYFIRST`: stop after one result.
pub const ONLY_FIRST: u32 = 1 << 0;
/// `O_ONLYNEAREST`, rays only: skip what is farther than a result found before it.
pub const ONLY_NEAREST: u32 = 1 << 1;

/// Which of the eight children lies where: bit 0 is x, bit 1 is y, bit 2 is z.
const OFFSETS: [Vec3; 8] = [
    Vec3::new(-1.0, -1.0, -1.0),
    Vec3::new(1.0, -1.0, -1.0),
    Vec3::new(-1.0, 1.0, -1.0),
    Vec3::new(1.0, 1.0, -1.0),
    Vec3::new(-1.0, -1.0, 1.0),
    Vec3::new(1.0, -1.0, 1.0),
    Vec3::new(-1.0, 1.0, 1.0),
    Vec3::new(1.0, 1.0, 1.0),
];

/// The start of `ISpatial::SpatialData`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Body {
    /// `STYPE_*` flags.
    pub kind: u32,
    pub sphere: Sphere,
}

/// Something in the tree.
#[derive(Clone, Copy, Debug)]
struct Item {
    /// `ISpatial*`: only handed back.
    object: *mut c_void,
    body: *const Body,
}

impl Item {
    #[inline(always)]
    fn body(&self) -> Body {
        // SAFETY: `Tree::insert` demands that it stays valid until `remove`. Other threads may
        // write it meanwhile, in C++ too: then the query sees the old numbers or the new ones.
        unsafe { self.body.read_volatile() }
    }
}

/// Number of a node in [`Tree::nodes`].
type NodeId = u32;
const ROOT: NodeId = 0;
/// As a child: there is none. Works because the root is nobody's child.
const NONE: NodeId = 0;

#[derive(Default)]
struct Node {
    items: Vec<Item>,
    children: [NodeId; 8],
    parent: NodeId,
    /// One bit for each child that there is.
    used: u8,
}

impl Node {
    fn is_empty(&self) -> bool {
        self.items.is_empty() && self.used == 0
    }
}

/// Where something went: `node_ptr`, `node_center` and `node_radius` of its `SpatialData`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Never 0. Pass it to [`Tree::remove`].
    pub node: usize,
    pub center: Vec3,
    /// How far things may reach from the centre: twice the half size of the cube.
    pub radius: f32,
}

/// `spatial_inside` and `verify_sp`: whether the whole sphere is inside the cube. NaN is.
pub fn fits(center: Vec3, radius: f32, sphere: Sphere) -> bool {
    let (p, c) = (sphere.p, center);
    let dr = -(-radius + sphere.r);
    !(p.x < c.x - dr
        || p.x > c.x + dr
        || p.y < c.y - dr
        || p.y > c.y + dr
        || p.z < c.z - dr
        || p.z > c.z + dr)
}

/// `ISpatial_DB`.
pub struct Tree {
    /// The root is the first. Nodes no longer used stay, to be used again.
    nodes: Vec<Node>,
    unused: Vec<NodeId>,
    objects: usize,
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

impl Tree {
    pub fn new() -> Tree {
        Tree { nodes: vec![Node::default()], unused: Vec::new(), objects: 0 }
    }

    pub fn object_count(&self) -> usize {
        self.objects
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len() - self.unused.len()
    }

    /// Adds something. What does not fit into the root cube goes into the root too, with a
    /// place that it does not fit, so that it is moved as soon as it comes back.
    ///
    /// # Safety
    /// `body` must stay readable until [`Self::remove`].
    pub unsafe fn insert(&mut self, object: *mut c_void, body: *const Body) -> Place {
        let sphere = (*body).sphere;
        let (mut node, mut center, mut radius) = (ROOT, ROOT_CENTER, ROOT_RADIUS);
        let fits_root = fits(center, radius, sphere);
        if fits_root {
            while radius > SMALLEST {
                let half = radius / 2.0;
                if !(sphere.r < half) {
                    break;
                }
                let p = sphere.p;
                let octant = (p.x > center.x) as usize
                    + 2 * (p.y > center.y) as usize
                    + 4 * (p.z > center.z) as usize;
                center = center.mad(OFFSETS[octant], half);
                radius = half;
                node = self.child(node, octant);
            }
            radius *= 2.0;
        }
        self.nodes[node as usize].items.push(Item { object, body });
        self.objects += 1;
        Place { node: node as usize + 1, center, radius }
    }

    /// The child of a node, made if there is none.
    fn child(&mut self, parent: NodeId, octant: usize) -> NodeId {
        let child = self.nodes[parent as usize].children[octant];
        if child != NONE {
            return child;
        }
        let child = self.unused.pop().unwrap_or_else(|| {
            self.nodes.push(Node::default());
            (self.nodes.len() - 1) as NodeId
        });
        self.nodes[child as usize].parent = parent;
        self.nodes[parent as usize].children[octant] = child;
        self.nodes[parent as usize].used |= 1 << octant;
        child
    }

    /// Takes something out of the node where [`Self::insert`] put it, and drops nodes that are
    /// empty now. False if it is not there.
    pub fn remove(&mut self, node: usize, object: *mut c_void) -> bool {
        let Some(mut id) = node.checked_sub(1).filter(|&id| id < self.nodes.len()) else {
            return false;
        };
        let items = &mut self.nodes[id].items;
        let Some(at) = items.iter().position(|i| i.object == object) else {
            return false;
        };
        items.swap_remove(at);
        self.objects -= 1;
        while id != ROOT as usize && self.nodes[id].is_empty() {
            let parent = self.nodes[id].parent as usize;
            let above = &mut self.nodes[parent];
            if let Some(octant) = above.children.iter().position(|&c| c as usize == id) {
                above.children[octant] = NONE;
                above.used &= !(1 << octant);
            }
            self.unused.push(id as NodeId);
            id = parent;
        }
        true
    }

    /// Empties the tree and hands out what was in it.
    pub fn take_all(&mut self, emit: &mut dyn FnMut(*mut c_void)) {
        for node in core::mem::take(self).nodes {
            node.items.iter().for_each(|i| emit(i.object));
        }
    }

    /// `q_box` and `q_sphere`: everything with one of the flags in `mask` whose bounding sphere's
    /// own box touches the box.
    pub fn query_box(&self, options: u32, mask: u32, center: Vec3, size: Vec3, emit: &mut dyn FnMut(*mut c_void)) {
        let q = BoxQuery {
            tree: self,
            mask,
            min: center.sub(size),
            max: center.add(size),
            only_first: options & ONLY_FIRST != 0,
        };
        let (min, max) = cube(ROOT_CENTER, 2.0 * ROOT_RADIUS);
        if boxes_touch(min, max, q.min, q.max) {
            q.walk(ROOT, ROOT_CENTER, ROOT_RADIUS, emit);
        }
    }

    /// `q_frustum`: everything with one of the flags in `mask` whose sphere is at least partly in
    /// the frustum.
    pub fn query_frustum(&self, mask: u32, frustum: &Frustum, emit: &mut dyn FnMut(*mut c_void)) {
        let waiting = [const { MaybeUninit::uninit() }; AHEAD];
        let mut q = FrustumQuery { tree: self, mask, sides: Sides::new(frustum), waiting, count: 0, emit };
        let (min, max) = cube(ROOT_CENTER, 2.0 * ROOT_RADIUS);
        let sides = [(min.x, max.x), (min.y, max.y), (min.z, max.z)].map(|side| [side; 2]);
        let (touched, planes) = q.sides.boxes_touched(&sides, 1, frustum.mask());
        if touched != 0 {
            q.walk(ROOT, ROOT_CENTER, ROOT_RADIUS, planes[0]);
        }
        q.look_at_waiting();
    }

    /// `q_ray`: everything with all of the flags in `mask` whose sphere the ray hits.
    #[allow(clippy::too_many_arguments)]
    pub fn query_ray(
        &self,
        options: u32,
        mask: u32,
        start: Vec3,
        dir: Vec3,
        range: f32,
        emit: &mut dyn FnMut(*mut c_void),
    ) {
        let mut q = RayQuery {
            tree: self,
            mask,
            ray: Ray::new(start, dir),
            range,
            only_first: options & ONLY_FIRST != 0,
            nearest: options & ONLY_NEAREST != 0,
        };
        let (hit, distance) = ray_cube(&q.ray, ROOT_CENTER, ROOT_RADIUS);
        if hit && !(distance > range) {
            q.walk(&Ray4::new(&q.ray), ROOT, ROOT_CENTER, ROOT_RADIUS, emit);
        }
    }

    /// `verify`: counts everything by walking the tree and compares with the totals.
    pub fn verify(&self) -> bool {
        let (mut nodes, mut objects) = (0, 0);
        let mut todo = vec![ROOT];
        while let Some(id) = todo.pop() {
            let node = &self.nodes[id as usize];
            nodes += 1;
            objects += node.items.len();
            todo.extend(node.children.iter().filter(|&&c| c != NONE));
        }
        nodes == self.node_count() && objects == self.objects
    }
}

/// `Fbox::intersect`. The direction of the comparisons lets NaN through.
#[inline(always)]
fn boxes_touch(a_min: Vec3, a_max: Vec3, b_min: Vec3, b_max: Vec3) -> bool {
    !(a_max.x < b_min.x
        || a_max.y < b_min.y
        || a_max.z < b_min.z
        || a_min.x > b_max.x
        || a_min.y > b_max.y
        || a_min.z > b_max.z)
}

#[inline(always)]
fn cube(center: Vec3, r: f32) -> (Vec3, Vec3) {
    let r = Vec3::new(r, r, r);
    (center.sub(r), center.add(r))
}

/// Asks for the memory at `p` without waiting for it.
#[inline(always)]
fn prefetch<T>(p: *const T) {
    // SAFETY: a prefetch is a hint and never faults.
    unsafe { _mm_prefetch::<_MM_HINT_T0>(p as *const i8) };
}

struct BoxQuery<'a> {
    tree: &'a Tree,
    mask: u32,
    min: Vec3,
    max: Vec3,
    only_first: bool,
}

impl BoxQuery<'_> {
    /// What is in a node that the box touches. True to stop: something was found, and one is enough.
    fn walk(&self, node: NodeId, center: Vec3, radius: f32, emit: &mut dyn FnMut(*mut c_void)) -> bool {
        let node = &self.tree.nodes[node as usize];
        for item in &node.items {
            let body = item.body();
            if body.kind & self.mask == 0 {
                continue;
            }
            let (min, max) = cube(body.sphere.p, body.sphere.r);
            if boxes_touch(min, max, self.min, self.max) {
                emit(item.object);
                if self.only_first {
                    return true;
                }
            }
        }
        if node.used == 0 {
            return false;
        }
        let half = radius / 2.0;
        let mut left = self.touched_children(center, half) & node.used;
        while left != 0 {
            let octant = left.trailing_zeros() as usize;
            left &= left - 1;
            if self.walk(node.children[octant], center.mad(OFFSETS[octant], half), half, emit) {
                return true;
            }
        }
        false
    }

    /// `boxes_touch` for the eight children of a node, `half` being their half size: one bit for each.
    /// Along an axis there are only two kinds of children.
    #[inline(always)]
    fn touched_children(&self, center: Vec3, half: f32) -> u8 {
        let reach = 2.0 * half;
        let along = |c: f32, min: f32, max: f32, low: u8| {
            let touches = |c: f32| !((c + reach < min) | (c - reach > max)) as u8;
            // All bits of a kind of children, or none
            (low * touches(c + -1.0 * half)) | (!low * touches(c + 1.0 * half))
        };
        along(center.x, self.min.x, self.max.x, 0b0101_0101)
            & along(center.y, self.min.y, self.max.y, 0b0011_0011)
            & along(center.z, self.min.z, self.max.z, 0b0000_1111)
    }
}

/// How many things a [`FrustumQuery`] finds before it looks at them.
const AHEAD: usize = 32;

/// Most of its time went into waiting for the memory of one thing after the other, so it asks for several
/// at once and looks at them later, in the same order.
struct FrustumQuery<'a> {
    tree: &'a Tree,
    mask: u32,
    sides: Sides,
    /// Things and the planes that cut through their node; the first `count` are there.
    waiting: [MaybeUninit<(Item, u32)>; AHEAD],
    count: usize,
    emit: &'a mut dyn FnMut(*mut c_void),
}

impl FrustumQuery<'_> {
    /// What is in a node and below. `planes`: the planes of the frustum that cut through the node.
    fn walk(&mut self, node: NodeId, center: Vec3, radius: f32, planes: u32) {
        let tree = self.tree;
        let node = &tree.nodes[node as usize];
        for item in &node.items {
            if self.count == AHEAD {
                self.look_at_waiting();
            }
            prefetch(item.body);
            self.waiting[self.count].write((*item, planes));
            self.count += 1;
        }
        if node.used == 0 {
            return;
        }
        let half = radius / 2.0;
        let sides = [center.x, center.y, center.z].map(|c| {
            [-1.0, 1.0].map(|offset| {
                let c = c + offset * half;
                (c - 2.0 * half, c + 2.0 * half)
            })
        });
        let (mut left, planes) = self.sides.boxes_touched(&sides, node.used, planes);
        while left != 0 {
            let octant = left.trailing_zeros() as usize;
            left &= left - 1;
            self.walk(node.children[octant], center.mad(OFFSETS[octant], half), half, planes[octant]);
        }
    }

    fn look_at_waiting(&mut self) {
        for waiting in &self.waiting[..self.count] {
            // SAFETY: the first `count` have been written.
            let (item, planes) = unsafe { waiting.assume_init_ref() };
            let body = item.body();
            if body.kind & self.mask != 0 && self.sides.sphere_touched(body.sphere.p, body.sphere.r, *planes) {
                (self.emit)(item.object);
            }
        }
        self.count = 0;
    }
}

struct RayQuery<'a> {
    tree: &'a Tree,
    mask: u32,
    ray: Ray,
    range: f32,
    only_first: bool,
    nearest: bool,
}

impl RayQuery<'_> {
    /// A node that the ray enters. True to stop, as in [`BoxQuery::walk`].
    fn walk(&mut self, ray: &Ray4, node: NodeId, center: Vec3, radius: f32, emit: &mut dyn FnMut(*mut c_void)) -> bool {
        let tree = self.tree;
        let node = &tree.nodes[node as usize];
        if self.items(node, emit) {
            return true;
        }
        if node.used == 0 {
            return false;
        }
        let half = radius / 2.0;
        let (hit, distance) = ray.enters_children(center, half);
        let mut left = hit & node.used as u32;
        while left != 0 {
            let octant = left.trailing_zeros() as usize;
            left &= left - 1;
            // A thing found meanwhile may have shortened the range.
            if !(distance[octant] > self.range)
                && self.walk(ray, node.children[octant], center.mad(OFFSETS[octant], half), half, emit)
            {
                return true;
            }
        }
        false
    }

    /// The things in a node. True to stop.
    #[inline(always)]
    fn items(&mut self, node: &Node, emit: &mut dyn FnMut(*mut c_void)) -> bool {
        for item in &node.items {
            let body = item.body();
            if body.kind & self.mask != self.mask {
                continue;
            }
            // A sphere behind the start or out of range can still be reported, with the distance.
            let hits = body.sphere.intersect_points(self.ray.pos, self.ray.fwd_dir, self.range);
            if hits.result == Pick::None {
                continue;
            }
            let (inside, at) = (hits.result == Pick::OriginInside, hits.at[0]);
            if !inside && !(at < self.range) {
                continue;
            }
            if self.nearest {
                if !inside || at < self.range {
                    self.range = at;
                }
            }
            emit(item.object);
            if self.only_first {
                return true;
            }
        }
        false
    }
}

/// A ray with every number four times.
struct Ray4 {
    pos: [__m128; 3],
    inv: [__m128; 3],
}

impl Ray4 {
    fn new(ray: &Ray) -> Ray4 {
        // SAFETY: SSE is part of every x86_64 CPU.
        let four = |v: Vec3| [v.x, v.y, v.z].map(|x| unsafe { _mm_set1_ps(x) });
        Ray4 { pos: four(ray.pos), inv: four(ray.inv_dir) }
    }

    /// `ray_cube` for the eight children of a node, `half` being their half size: one bit for each
    /// that the ray enters, and how far away they are. Along an axis there are only two kinds of children.
    #[inline(always)]
    fn enters_children(&self, center: Vec3, half: f32) -> (u32, [f32; 8]) {
        // SAFETY: SSE is part of every x86_64 CPU.
        unsafe {
            let (plus_inf, minus_inf) = (_mm_set1_ps(f32::INFINITY), _mm_set1_ps(f32::NEG_INFINITY));
            let reach = half + half;
            let along = |axis: usize, c: f32| {
                let (a, b) = (c + -1.0 * half, c + 1.0 * half);
                let sides = _mm_setr_ps(a - reach, b - reach, a + reach, b + reach);
                let l = _mm_mul_ps(_mm_sub_ps(sides, self.pos[axis]), self.inv[axis]);
                // The operand order filters out the NaN from `0 * infinity`.
                let (high, low) = (_mm_min_ps(l, plus_inf), _mm_max_ps(l, minus_inf));
                (_mm_max_ps(high, _mm_movehl_ps(high, high)), _mm_min_ps(low, _mm_movehl_ps(low, low)))
            };
            let (x, y, z) = (along(0, center.x), along(1, center.y), along(2, center.z));
            let leaves = _mm_min_ps(_mm_movelh_ps(x.0, x.0), _mm_unpacklo_ps(y.0, y.0));
            let enters = _mm_max_ps(_mm_movelh_ps(x.1, x.1), _mm_unpacklo_ps(y.1, y.1));
            let mut distance = [0.0; 8];
            let mut hits = 0;
            for (i, (leaves_z, enters_z)) in [
                (_mm_shuffle_ps::<0>(z.0, z.0), _mm_shuffle_ps::<0>(z.1, z.1)),
                (_mm_shuffle_ps::<0x55>(z.0, z.0), _mm_shuffle_ps::<0x55>(z.1, z.1)),
            ]
            .into_iter()
            .enumerate()
            {
                let (leaves, enters) = (_mm_min_ps(leaves, leaves_z), _mm_max_ps(enters, enters_z));
                let hit = _mm_and_ps(_mm_cmpge_ps(leaves, _mm_setzero_ps()), _mm_cmpge_ps(leaves, enters));
                hits |= (_mm_movemask_ps(hit) as u32) << (4 * i);
                _mm_storeu_ps(distance.as_mut_ptr().add(4 * i), enters);
            }
            (hits, distance)
        }
    }
}

// ---- the things and the lists that the game has --------------------------------------------

/// `ISpatial`: the place of a thing in a list, counted by whoever has it. C++ makes and deletes it.
#[repr(C)]
pub struct Thing {
    _functions: usize,
    refs: AtomicU32,
    _room: u32,
    // From here on `SpatialData`
    body: Body,
    node_center: Vec3,
    /// Where it was when its sector was looked for
    last_sector_point: Vec3,
    node_radius: f32,
    /// [`Place::node`], or 0 if it is in no list
    node: AtomicUsize,
    sector: *mut c_void,
    /// `ISpatial_DB`, which begins with the address of its [`Space`]
    space: *const *const Space,
    /// `CObject`. Null if it is something else, or being destroyed
    object: *mut c_void,
    /// Where its owner keeps an `ICollisionForm`. Null if it never has one
    form: *const *const c_void,
    /// `IRenderable`: what is drawn there. Null if it shows nothing, or is being destroyed
    drawn: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(Thing, body) == 16 && core::mem::offset_of!(Thing, node) == 64 && size_of::<Thing>() == 112);
    assert!(core::mem::offset_of!(Thing, space) == 80 && core::mem::offset_of!(Thing, object) == 88);
};

/// Deletes an `ISpatial`, in a rig
#[cfg(any(not(windows), feature = "rigs"))]
static DELETE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// Where the part of a [`Thing`] is that is not of its class, `ISpatial::spatial`
pub(crate) const BODY: usize = core::mem::offset_of!(Thing, body);

/// `ISpatialShared`: a thing that stays as long as this. For the renderer it is only a pointer.
#[repr(transparent)]
pub struct Shared(NonNull<Thing>);

// SAFETY: the count is atomic, and the rest is read as C++ does it.
unsafe impl Send for Shared {}

impl Thing {
    /// `spatial.type`, as what the tree finds it
    pub fn kind_mut(&mut self) -> &mut u32 {
        &mut self.body.kind
    }
    /// `spatial.sphere`
    pub fn ball_mut(&mut self) -> &mut Sphere {
        &mut self.body.sphere
    }
    pub fn is_listed(&self) -> bool {
        self.node.load(Relaxed) != 0
    }
    /// `CObject`. Null if it is something else, or being destroyed
    pub fn object(&self) -> *mut c_void {
        self.object
    }
    /// `IRenderable`, or null
    pub fn drawn(&self) -> *mut c_void {
        self.drawn
    }
    pub fn ball(&self) -> Sphere {
        self.body.sphere
    }
    pub fn set_ball(&mut self, to: Sphere) {
        self.body.sphere = to
    }
    pub fn body(&self) -> Body {
        self.body
    }
    /// For its owner: the `IRenderable` that is there, and where it keeps what rays hit. Null takes them back.
    pub(crate) fn shows(&mut self, drawn: *mut c_void, form: *const *const c_void) {
        (self.drawn, self.form) = (drawn, form);
    }
    /// Tell the [`Space`] too.
    pub fn set_sphere(&mut self, p: Vec3, r: f32) {
        self.body.sphere = Sphere { p, r };
    }
}

/// A [`Thing`] whose owner is Rust's: `ISpatial` with its `RawOwner`
#[repr(C)]
struct Owned {
    thing: Thing,
    owner: *mut c_void,
}

/// The place of something of Rust's, which stays in no list at first. `list`: one of [`crate::level_space`]
pub(crate) unsafe fn new_thing(kind: u32, list: *const *const Space, owner: *mut c_void) -> Shared {
    let new = crate::engine_core::memory::alloc_raw(size_of::<Owned>()).cast::<Owned>();
    new.write_bytes(0, 1);
    let thing = &raw mut (*new).thing;
    (*new).owner = owner;
    (*thing).refs = AtomicU32::new(1);
    (*thing).body.kind = kind;
    (*thing).space = list;
    Shared(NonNull::new_unchecked(thing))
}
/// What is drawn there, which begins as an `IRenderable` does. Null: nothing any more
pub(crate) unsafe fn set_drawn(thing: &Shared, it: *mut c_void) {
    (*thing.thing()).drawn = it;
}
/// Whoever [`new_thing`] was told
pub(crate) unsafe fn owner_of(thing: &Shared) -> *mut c_void {
    (*thing.thing().cast::<Owned>()).owner
}
/// The owner goes away, but a list or somebody who has asked one may have the thing still.
pub(crate) unsafe fn owner_goes(thing: &Shared) {
    (*thing.thing().cast::<Owned>()).owner = null_mut();
}

impl Shared {
    /// Whose place it is, where that one has its shape, and what of it is drawn. Each may be null, when it goes.
    pub(crate) fn is_of(&self, object: *mut c_void, form: *const *const c_void, drawn: *mut c_void) {
        let thing = self.0.as_ptr();
        // SAFETY: the thing is there, and others read these whole.
        unsafe {
            (&raw mut (*thing).object).write_volatile(object);
            (&raw mut (*thing).form).write_volatile(form);
            (&raw mut (*thing).drawn).write_volatile(drawn);
        }
    }

    pub(crate) fn thing(&self) -> *mut Thing {
        self.0.as_ptr()
    }
    /// # Safety
    /// Somebody else has it too.
    unsafe fn of(thing: *mut c_void) -> Shared {
        let thing = NonNull::new_unchecked(thing.cast::<Thing>());
        thing.as_ref().refs.fetch_add(1, Relaxed);
        Shared(thing)
    }

    pub fn address(&self) -> *mut c_void {
        self.0.as_ptr().cast()
    }

    /// `CObject`. Null if it is none, or is being destroyed. Changes at any time
    pub fn object(&self) -> *mut c_void {
        // SAFETY: the thing is there.
        unsafe { (&raw const (*self.0.as_ptr()).object).read_volatile() }
    }

    /// Whether it is in that list now, also if it is just being moved from one node to another
    pub fn is_in(&self, space: &Space) -> bool {
        // SAFETY: as above
        let is_listed = || unsafe { self.0.as_ref() }.is_listed();
        is_listed() || {
            let _still = space.read();
            is_listed()
        }
    }

    /// `ICollisionForm`, or null
    pub fn form(&self) -> *const c_void {
        // SAFETY: as above. The place is in the owner, who takes it back when it goes.
        unsafe {
            let form = (&raw const (*self.0.as_ptr()).form).read_volatile();
            if form.is_null() { null() } else { form.read_unaligned() }
        }
    }

    /// Its flags and sphere as they are now
    pub fn body(&self) -> Body {
        // SAFETY: as above
        unsafe { (&raw const (*self.0.as_ptr()).body).read_volatile() }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: it was counted. Who counts it down to nothing is the last to have it.
        unsafe {
            if self.0.as_ref().refs.fetch_sub(1, AcqRel) == 1 {
                delete(self.0.as_ptr());
            }
        }
    }
}

/// `~ISpatial`. It is in no list any more, since a list has it too.
unsafe fn delete(thing: *mut Thing) {
    #[cfg(any(not(windows), feature = "rigs"))]
    {
        let delete = DELETE.load(Acquire);
        if !delete.is_null() {
            return core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Thing)>(delete)(thing);
        }
    }
    crate::engine_core::memory::free(thing.cast());
}

pub(crate) fn new_space() -> *mut Space {
    Box::into_raw(Box::default())
}

/// `ISpatial_DB`: a tree with a lock. It has none before there is a level, and things stay outside.
/// It has one reference to each thing in it.
#[derive(Default)]
pub struct Space {
    tree: RwLock<Option<Tree>>,
}

// SAFETY: the addresses in the tree are those of things that it has.
unsafe impl Sync for Space {}
unsafe impl Send for Space {}

impl Space {
    fn read(&self) -> RwLockReadGuard<'_, Option<Tree>> {
        self.tree.read().unwrap_or_else(|e| e.into_inner())
    }
    fn write(&self) -> RwLockWriteGuard<'_, Option<Tree>> {
        self.tree.write().unwrap_or_else(|e| e.into_inner())
    }

    /// The list that the thing says it belongs to
    unsafe fn of<'a>(thing: *const Thing) -> Option<&'a Space> {
        (*thing).space.as_ref().and_then(|space| space.as_ref())
    }

    /// `ISpatial::Register`
    pub(crate) unsafe fn enter(thing: *mut Thing) {
        if (*thing).node.load(Relaxed) != 0 {
            return;
        }
        let mut tree = Space::of(thing).expect("a thing without a list").write();
        if (*thing).node.load(Relaxed) != 0 {
            return;
        }
        if let Some(tree) = &mut *tree {
            Space::put(tree, thing);
            (*thing).refs.fetch_add(1, Relaxed);
        }
        (*thing).sector = null_mut();
    }

    unsafe fn put(tree: &mut Tree, thing: *mut Thing) {
        let place = tree.insert(thing.cast(), &raw const (*thing).body);
        ((*thing).node_center, (*thing).node_radius) = (place.center, place.radius);
        (*thing).node.store(place.node, Relaxed);
    }

    /// `ISpatial::Unregister`
    pub(crate) unsafe fn leave(thing: *mut Thing) {
        if (*thing).node.load(Relaxed) == 0 {
            return;
        }
        let mut last = None; // goes after the lock
        let mut tree = Space::of(thing).expect("a thing without a list").write();
        let node = (*thing).node.load(Relaxed);
        if let (Some(tree), true) = (&mut *tree, node != 0) {
            if tree.remove(node, thing.cast()) {
                last = Some(Shared(NonNull::new_unchecked(thing)));
            }
            (*thing).node.store(0, Relaxed);
            (*thing).sector = null_mut();
        }
        drop(tree);
        drop(last);
    }

    /// `ISpatial::Move`: to another node, if it does not fit any more
    pub(crate) unsafe fn moved(thing: *mut Thing) {
        if (*thing).node.load(Relaxed) == 0 {
            return;
        }
        let mut tree = Space::of(thing).expect("a thing without a list").write();
        let node = (*thing).node.load(Relaxed);
        if let (Some(tree), true) = (&mut *tree, node != 0) {
            if !fits((*thing).node_center, (*thing).node_radius, (*thing).body.sphere) && tree.remove(node, thing.cast()) {
                Space::put(tree, thing);
            }
        }
    }

    /// `q_ray`, see [`Tree::query_ray`]
    pub fn ray(&self, mask: u32, start: Vec3, dir: Vec3, range: f32, to: &mut Vec<Shared>) {
        if let Some(tree) = &*self.read() {
            // SAFETY: the tree has them.
            tree.query_ray(0, mask, start, dir, range, &mut |thing| to.push(unsafe { Shared::of(thing) }));
        }
    }

    /// `q_box`, see [`Tree::query_box`]
    pub fn in_box(&self, mask: u32, center: Vec3, half_size: Vec3, to: &mut Vec<Shared>) {
        if let Some(tree) = &*self.read() {
            // SAFETY: as above
            tree.query_box(0, mask, center, half_size, &mut |thing| to.push(unsafe { Shared::of(thing) }));
        }
    }

    /// `q_frustum`, see [`Tree::query_frustum`]
    pub fn in_frustum(&self, mask: u32, view: &Frustum, to: &mut Vec<Shared>) {
        if let Some(tree) = &*self.read() {
            // SAFETY: as above
            tree.query_frustum(mask, view, &mut |thing| to.push(unsafe { Shared::of(thing) }));
        }
    }

    /// Everything goes, but may stay with others: it has to forget the list, or it would ask it later.
    fn empty(&self) {
        let mut left = Vec::new();
        let mut tree = self.write();
        if let Some(mut tree) = tree.take() {
            // SAFETY: the references of the tree
            tree.take_all(&mut |thing| left.push(Shared(unsafe { NonNull::new_unchecked(thing.cast()) })));
        }
        for thing in &left {
            // SAFETY: the things are there, and nobody changes them without the lock.
            unsafe {
                let thing = thing.0.as_ptr();
                (*thing).node.store(0, Relaxed);
                (*thing).sector = null_mut();
            }
        }
        // Those nobody else has are deleted when nothing refers to this list any more.
        drop(tree);
        drop(left);
    }
}

// ---- C interface, declared for C++ in src/xrCDB/xr_rs_spatial.h ---------------------------

/// Called once for each thing that is found, in the order C++ had, while the list cannot change
pub type Emit = unsafe extern "C" fn(ctx: *mut c_void, thing: *mut c_void);

/// # Safety
/// It comes from [`xr_rs_space_new`], and nobody uses it any more.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_space_free(space: *mut Space) {
    (*space).empty();
    drop(Box::from_raw(space));
}

/// There is a level now. Things that come from now on are in the list. Nothing happens the second time.
#[no_mangle]
pub extern "C" fn xr_rs_space_begin(space: &Space) {
    space.write().get_or_insert_with(Tree::new);
}

#[no_mangle]
pub extern "C" fn xr_rs_space_has_begun(space: &Space) -> bool {
    space.read().is_some()
}

/// # Safety
/// See [`xr_rs_space_has`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_space_enter(thing: *mut Thing) {
    Space::enter(thing);
}

/// # Safety
/// See [`xr_rs_space_has`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_space_leave(thing: *mut Thing) {
    Space::leave(thing);
}

/// # Safety
/// See [`xr_rs_space_has`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_space_moved(thing: *mut Thing) {
    Space::moved(thing);
}

/// `ISpatial::spatial_updatesector`: where the thing is now, by its owner. Its sector is looked for if it is elsewhere, or has none.
///
/// # Safety
/// See [`xr_rs_space_has`].
#[no_mangle]
pub unsafe fn xr_rs_space_sector(thing: *mut Thing, place: &Vec3) {
    let last = (*thing).last_sector_point;
    let is_a_place = place.x.is_finite() && place.y.is_finite() && place.z.is_finite();
    let place = if is_a_place { *place } else { last };
    if !place.similar(last, EPS_L) || (*thing).sector.is_null() {
        let sector = crate::graphics::sector::xr_rs_sector_at(&place);
        if !sector.is_null() {
            (*thing).sector = sector.cast_mut().cast();
        }
    }
    (*thing).last_sector_point = place;
}

/// How many nodes and things there are, and whether that is right
#[cfg(any(not(windows), feature = "rigs"))]
#[no_mangle]
pub extern "C" fn xr_rs_space_verify(space: &Space, nodes: &mut u32, things: &mut u32) -> bool {
    let tree = space.read();
    let tree = tree.as_ref();
    *nodes = tree.map_or(0, Tree::node_count) as u32;
    *things = tree.map_or(0, Tree::object_count) as u32;
    tree.is_none_or(Tree::verify)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(x: f32, y: f32, z: f32, r: f32) -> Box<Body> {
        Box::new(Body { kind: 4, sphere: Sphere::new(Vec3::new(x, y, z), r) })
    }

    fn object(n: usize) -> *mut c_void {
        core::ptr::without_provenance_mut(n * 16)
    }

    fn in_box(t: &Tree, options: u32, center: Vec3, r: f32) -> Vec<usize> {
        let mut found = Vec::new();
        t.query_box(options, 4, center, Vec3::new(r, r, r), &mut |o| found.push(o.addr() / 16));
        found
    }

    #[test]
    fn size_and_place_decide_the_node() {
        let mut t = Tree::new();
        let small = body(100.0, 0.5, -100.0, 1.0);
        let place = unsafe { t.insert(object(1), &*small) };
        assert_eq!((place.center, place.radius), (Vec3::new(104.0, 8.0, -104.0), 16.0));
        assert_eq!(t.node_count(), 8); // half sizes 1024, 512 ... 8
        let large = body(0.0, 0.0, 0.0, 600.0);
        assert_eq!(unsafe { t.insert(object(2), &*large) }.radius, 2048.0);
        // Outside: in the root, with a place it does not fit.
        let far = body(5000.0, 0.0, 0.0, 1.0);
        let out = unsafe { t.insert(object(3), &*far) };
        assert_eq!((out.node, out.radius), (1, 1024.0));
        assert!(!fits(out.center, out.radius, far.sphere));
        assert!(t.verify());
    }

    #[test]
    fn empty_nodes_go_away_and_come_back() {
        let mut t = Tree::new();
        let b = body(1.0, 1.0, 1.0, 1.0);
        let first = unsafe { t.insert(object(1), &*b) };
        let second = unsafe { t.insert(object(2), &*b) };
        assert_eq!(first, second);
        assert!(!t.remove(first.node, object(3)));
        assert!(t.remove(first.node, object(1)));
        assert_eq!(t.node_count(), 8);
        assert!(t.remove(first.node, object(2)));
        assert_eq!((t.node_count(), t.object_count()), (1, 0));
        assert!(t.verify());
        unsafe { t.insert(object(1), &*b) };
        assert_eq!((t.nodes.len(), t.node_count()), (8, 8));
        assert!(!t.remove(0, object(1)) && !t.remove(99, object(1)));
    }

    #[test]
    fn queries_find_what_is_there() {
        let mut t = Tree::new();
        let bodies = [body(10.0, 0.0, 0.0, 1.0), body(20.0, 0.0, 0.0, 1.0), body(-90.0, 0.0, 0.0, 1.0)];
        for (i, b) in bodies.iter().enumerate() {
            unsafe { t.insert(object(i + 1), &**b) };
        }
        assert_eq!(in_box(&t, 0, Vec3::new(15.0, 0.0, 0.0), 5.0), [1, 2]);
        assert_eq!(in_box(&t, ONLY_FIRST, Vec3::new(15.0, 0.0, 0.0), 5.0).len(), 1);
        assert_eq!(in_box(&t, 0, Vec3::new(15.0, 0.0, 0.0), 3.0), [0; 0]);
        let ray = |options, mask, range| {
            let mut found = Vec::new();
            let (o, x) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
            t.query_ray(options, mask, o, x, range, &mut |o| found.push(o.addr() / 16));
            found
        };
        assert_eq!(ray(0, 4, 100.0), [1, 2]);
        assert_eq!(ray(0, 4, 15.0), [1]);
        assert_eq!(ray(0, 5, 100.0), [0; 0]); // needs all the flags
    }

    #[test]
    fn type_and_sphere_are_read_when_asked() {
        let mut t = Tree::new();
        let mut b = body(1.0, 1.0, 1.0, 1.0);
        let p: *mut Body = &mut *b;
        unsafe { t.insert(object(1), p) };
        assert_eq!(in_box(&t, 0, Vec3::new(4.0, 1.0, 1.0), 1.0), [0; 0]);
        unsafe { (*p).sphere.r = 3.0 };
        assert_eq!(in_box(&t, 0, Vec3::new(4.0, 1.0, 1.0), 1.0), [1]);
        unsafe { (*p).kind = 3 };
        assert_eq!(in_box(&t, 0, Vec3::new(4.0, 1.0, 1.0), 1.0), [0; 0]);
    }
}

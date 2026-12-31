//! The box tree of a collision model laid out for rays: a cache line holds the two boxes under a node,
//! which are tested together, and the triangles lie in the order in which a ray meets them. The other
//! queries use it as well. It takes about 57 bytes a triangle, and that of OPCODE took 40. Copies of the corners next
//! to the triangles would make rays about 4% faster and take 24 more.
//!
//! A ray gets the same answer from it as from the tree of OPCODE, to the last bit and in the same order. Both boxes are tested when the node is entered, but whether
//! the second one is still near enough is decided when its turn comes.

use super::{isect_sse, Hit, Model, Query, Tri, Ray, OPT_CULL, OPT_ONLYFIRST, OPT_ONLYNEAREST};
use crate::math::{Vec3, EPS};
use core::arch::x86_64::*;
use core::mem::MaybeUninit;

/// What is under a node: two boxes, two triangles or one of each.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Fork {
    /// For x, y and z: the middles of both boxes, then half their sizes. Not their sides, because those
    /// worked out from these are not always the ones that these can be worked out from again.
    boxes: [[f32; 4]; 3],
    /// A [`Fork`], or triangles, see [`Link`].
    inside: [Link; 2],
    unused: [u32; 2],
}

impl Fork {
    fn fill(&mut self, i: usize, inside: Link, (c, e): (Vec3, Vec3)) {
        self.inside[i] = inside;
        for (axis, (center, extent)) in self.boxes.iter_mut().zip([(c.x, e.x), (c.y, e.y), (c.z, e.z)]) {
            (axis[i], axis[i + 2]) = (center, extent);
        }
    }
}

/// The number of a `Fork`, or of a `Triangle` with one of the two flags.
type Link = u32;
const ONE_TRIANGLE: Link = 1 << 31;
/// This one and the next.
const TWO_TRIANGLES: Link = 1 << 30;
const NUMBER: Link = TWO_TRIANGLES - 1;

/// Its corners by number, and its own.
#[repr(C)]
#[derive(Clone, Copy)]
struct Triangle {
    verts: [u32; 3],
    id: u32,
}

pub struct RayTree {
    /// The middle and half the size of the box around everything
    top: (Vec3, Vec3),
    first: Link,
    /// Too deep for the links that can wait in [`RayTree::ray_query`]
    pub(super) deep: bool,
    forks: Vec<Fork>,
    triangles: Vec<Triangle>,
}

/// How many links can wait while a ray goes through the tree.
const WAITING: usize = 256;

/// What a node of the tree has on one side.
pub enum Under<N> {
    Triangle(u32),
    Node(N),
}

impl RayTree {
    /// The tree that starts with `root`. `look` gives the middle of a node's box and half its size, and what is on both
    /// sides. `None` if the tree is too large, has a triangle that is not there, or there are no `corners`. A triangle
    /// with a corner that is not there gets one that no ray meets.
    pub fn new<N>(root: N, tris: &[Tri], corners: usize, mut look: impl FnMut(N) -> ((Vec3, Vec3), [Under<N>; 2])) -> Option<RayTree> {
        // Every triangle comes once. Forks are fewer than half of them where most triangles lie in pairs
        let (forks, triangles) = (Vec::with_capacity(tris.len() / 2), Vec::with_capacity(tris.len()));
        let mut tree = RayTree { top: (Vec3::ZERO, Vec3::ZERO), first: 0, deep: false, forks, triangles };
        // Nodes to come, how deep they are, and where their number and box go. The first child is always next, so
        // that it lies right behind its parent.
        let mut todo = vec![(root, 1, None)];
        while let Some((node, depth, parent)) = todo.pop() {
            tree.deep |= depth >= WAITING;
            if tree.forks.len() >= NUMBER as usize {
                return None;
            }
            let (area, under) = look(node);
            let link = match under {
                [Under::Triangle(a), Under::Triangle(b)] => {
                    let first = tree.triangles.len() as u32;
                    tree.add_triangle(tris, corners, a)?;
                    tree.add_triangle(tris, corners, b)?;
                    first | TWO_TRIANGLES
                }
                under => {
                    let at = tree.forks.len();
                    tree.forks.push(Fork { boxes: [[0.0; 4]; 3], inside: [0; 2], unused: [0; 2] });
                    for (i, under) in under.into_iter().enumerate().rev() {
                        match under {
                            Under::Triangle(id) => {
                                let link = tree.triangles.len() as u32 | ONE_TRIANGLE;
                                // With a box that every ray enters
                                tree.forks[at].fill(i, link, (Vec3::splat(0.0), Vec3::splat(f32::INFINITY)));
                                tree.add_triangle(tris, corners, id)?;
                            }
                            Under::Node(below) => todo.push((below, depth + 1, Some((at, i)))),
                        }
                    }
                    at as u32
                }
            };
            match parent {
                Some((fork, i)) => tree.forks[fork].fill(i, link, area),
                None => (tree.first, tree.top) = (link, area),
            }
        }
        tree.forks.shrink_to_fit();
        tree.triangles.shrink_to_fit();
        Some(tree)
    }

    fn add_triangle(&mut self, tris: &[Tri], corners: usize, id: u32) -> Option<()> {
        let mut verts = tris.get(id as usize)?.verts;
        if corners == 0 || self.triangles.len() >= NUMBER as usize {
            return None;
        }
        if verts.iter().any(|&v| v as usize >= corners) {
            verts = [0; 3];
        }
        self.triangles.push(Triangle { verts, id });
        Some(())
    }

    /// Whether both are the same tree in the same order, to the last bit. NaN is the same as NaN.
    pub fn same_as(&self, other: &RayTree) -> bool {
        let same = |a: f32, b: f32| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan();
        let boxes = |t: &RayTree| -> Vec<f32> {
            let ((c, e), forks) = (t.top, t.forks.iter().flat_map(|f| f.boxes.into_iter().flatten()));
            [c.x, c.y, c.z, e.x, e.y, e.z].into_iter().chain(forks).collect()
        };
        let links = |t: &RayTree| -> Vec<u32> {
            let triangles = t.triangles.iter().flat_map(|t| t.verts.into_iter().chain([t.id]));
            [t.first, t.deep as u32].into_iter().chain(t.forks.iter().flat_map(|f| f.inside)).chain(triangles).collect()
        };
        let (a, b) = (boxes(self), boxes(other));
        links(self) == links(other) && a.len() == b.len() && a.iter().zip(&b).all(|(&a, &b)| same(a, b))
    }

    pub fn bytes(&self) -> usize {
        self.forks.len() * size_of::<Fork>() + self.triangles.len() * size_of::<Triangle>()
    }

    #[inline(always)]
    fn place(&self, link: Link) -> *const i8 {
        if link & !NUMBER == 0 {
            self.forks.as_ptr().wrapping_add(link as usize) as *const i8
        } else {
            self.triangles.as_ptr().wrapping_add((link & NUMBER) as usize) as *const i8
        }
    }

    /// Any query: a box, then all of its first side, then the second
    pub(super) fn search<Q: Query>(&self, q: &mut Q, state: Q::State) {
        if let Some(state) = q.enter(self.top.0, self.top.1, state) {
            self.search_under(q, self.first, state);
        }
    }

    fn search_under<Q: Query>(&self, q: &mut Q, mut link: Link, mut state: Q::State) {
        // First child by recursion, second by going round again.
        while link & !NUMBER == 0 {
            let fork = &self.forks[link as usize];
            let both = q.enter_two(&fork.boxes, state);
            let enter = |q: &mut Q, i: usize| {
                if fork.inside[i] & ONE_TRIANGLE != 0 {
                    return Some(state);
                }
                if let Some(both) = both {
                    return both[i];
                }
                let [x, y, z] = &fork.boxes;
                q.enter(Vec3::new(x[i], y[i], z[i]), Vec3::new(x[i + 2], y[i + 2], z[i + 2]), state)
            };
            if let Some(state) = enter(q, 0) {
                // SAFETY: a prefetch is a hint and never faults.
                unsafe { _mm_prefetch::<_MM_HINT_T0>(self.place(fork.inside[1])) };
                self.search_under(q, fork.inside[0], state);
            }
            if q.stop() {
                return;
            }
            let Some(inside) = enter(q, 1) else { return };
            (link, state) = (fork.inside[1], inside);
        }
        let first = (link & NUMBER) as usize;
        q.prim(self.triangles[first].id);
        if link & TWO_TRIANGLES != 0 && !q.stop() {
            q.prim(self.triangles[first + 1].id);
        }
    }

    /// [`super::ray_query`] from a finite `start`. Not in a `deep` tree.
    pub fn ray_query(&self, model: &Model, start: Vec3, dir: Vec3, range: f32, mode: u32, emit: &mut dyn FnMut(&Hit)) {
        if mode & OPT_CULL != 0 {
            self.walk::<true>(model, start, dir, range, mode, emit);
        } else {
            self.walk::<false>(model, start, dir, range, mode, emit);
        }
    }

    fn walk<const CULL: bool>(&self, model: &Model, start: Vec3, dir: Vec3, mut range: f32, mode: u32, emit: &mut dyn FnMut(&Hit)) {
        let ray = Ray::new(start, dir);
        let (enters, distance) = isect_sse(self.top.0.sub(self.top.1), self.top.0.add(self.top.1), &ray);
        if !enters || distance > range {
            return;
        }
        let (nearest, only_first) = (mode & OPT_ONLYNEAREST != 0, mode & OPT_ONLYFIRST != 0);
        let mut best: Option<(u32, [f32; 3])> = None;
        let report = |id: u32, [range, u, v]: [f32; 3], emit: &mut dyn FnMut(&Hit)| {
            if let Some((dummy, p)) = model.tri(id) {
                emit(&Hit { verts: p.map(|v| *v), dummy, id: id as i32, range, u, v });
            }
        };
        let ray4 = Ray4::new(&ray);
        let mut waiting = [const { MaybeUninit::<(Link, f32)>::uninit() }; WAITING];
        let mut count = 0;
        let mut now = self.first;
        'all: loop {
            if now & !NUMBER == 0 {
                let fork = &self.forks[now as usize];
                let (hit, distance) = ray4.enters(fork);
                let first = hit & 1 != 0 && !(distance[0] > range);
                let second = hit & 2 != 0 && !(distance[1] > range);
                if first {
                    if second {
                        waiting[count].write((fork.inside[1], distance[1]));
                        // Most of the time goes into waiting for memory.
                        // SAFETY: a prefetch is a hint and never faults.
                        unsafe { _mm_prefetch::<_MM_HINT_T0>(self.place(fork.inside[1])) };
                        count += 1;
                    }
                    now = fork.inside[0];
                    continue;
                }
                if second {
                    now = fork.inside[1];
                    continue;
                }
            } else {
                let at = (now & NUMBER) as usize;
                let these = &self.triangles[at..at + 1 + (now & TWO_TRIANGLES != 0) as usize];
                let (hit, found) = ray4.meets::<CULL>(these, model.verts);
                for (i, triangle) in these.iter().enumerate() {
                    let t = [found[0][i], found[1][i], found[2][i]];
                    if hit & (1 << i) == 0 || t[0] <= 0.0 || t[0] > range {
                        continue;
                    }
                    if !nearest {
                        report(triangle.id, t, emit);
                    } else {
                        if best.is_some_and(|(_, b)| !(t[0] < b[0])) {
                            continue;
                        }
                        best = Some((triangle.id, t));
                        range = t[0];
                    }
                    if only_first {
                        break 'all;
                    }
                }
            }
            // On to the next one that is still near enough
            loop {
                if count == 0 {
                    break 'all;
                }
                count -= 1;
                // SAFETY: the first `count` have been written.
                let (link, distance) = unsafe { waiting[count].assume_init() };
                if !(distance > range) {
                    now = link;
                    break;
                }
            }
        }
        if let Some((id, t)) = best {
            report(id, t, emit);
        }
    }
}

type V3 = [__m128; 3];

/// A ray with every number four times.
struct Ray4 {
    pos: V3,
    inv: V3,
    dir: V3,
}

// SAFETY of all the blocks below: SSE is part of every x86_64 CPU.
#[inline(always)]
fn dot(a: V3, b: V3) -> __m128 {
    unsafe { _mm_add_ps(_mm_add_ps(_mm_mul_ps(a[0], b[0]), _mm_mul_ps(a[1], b[1])), _mm_mul_ps(a[2], b[2])) }
}

#[inline(always)]
fn cross(a: V3, b: V3) -> V3 {
    let part = |i: usize, j: usize| unsafe { _mm_sub_ps(_mm_mul_ps(a[i], b[j]), _mm_mul_ps(a[j], b[i])) };
    [part(1, 2), part(2, 0), part(0, 1)]
}

impl Ray4 {
    fn new(ray: &Ray) -> Ray4 {
        let four = |v: Vec3| [v.x, v.y, v.z].map(|x| unsafe { _mm_set1_ps(x) });
        Ray4 { pos: four(ray.pos), inv: four(ray.inv_dir), dir: four(ray.fwd_dir) }
    }

    /// `isect_sse` for two boxes: which ones the ray enters, and how far away.
    #[inline(always)]
    fn enters(&self, fork: &Fork) -> (u32, [f32; 2]) {
        unsafe {
            let (plus_inf, minus_inf) = (_mm_set1_ps(f32::INFINITY), _mm_set1_ps(f32::NEG_INFINITY));
            let minus = _mm_setr_ps(-0.0, -0.0, 0.0, 0.0);
            // Where the ray leaves and enters both slabs. The operand order filters out the NaN from
            // `0 * infinity`.
            let along = |axis: usize| {
                let numbers = _mm_load_ps(fork.boxes[axis].as_ptr());
                let extents = _mm_xor_ps(_mm_movehl_ps(numbers, numbers), minus);
                // The low sides of both boxes, then the high ones
                let sides = _mm_add_ps(_mm_movelh_ps(numbers, numbers), extents);
                let l = _mm_mul_ps(_mm_sub_ps(sides, self.pos[axis]), self.inv[axis]);
                let (high, low) = (_mm_min_ps(l, plus_inf), _mm_max_ps(l, minus_inf));
                (_mm_max_ps(high, _mm_movehl_ps(high, high)), _mm_min_ps(low, _mm_movehl_ps(low, low)))
            };
            let (x, y, z) = (along(0), along(1), along(2));
            let leaves = _mm_min_ps(_mm_min_ps(x.0, y.0), z.0);
            let enters = _mm_max_ps(_mm_max_ps(x.1, y.1), z.1);
            let hit = _mm_and_ps(_mm_cmpge_ps(leaves, _mm_setzero_ps()), _mm_cmpge_ps(leaves, enters));
            let distance = [_mm_cvtss_f32(enters), _mm_cvtss_f32(_mm_shuffle_ps::<1>(enters, enters))];
            (_mm_movemask_ps(hit) as u32, distance)
        }
    }

    /// `ray_tri` for one or two triangles: which ones the ray meets, and the range, u and v.
    #[inline(always)]
    fn meets<const CULL: bool>(&self, triangles: &[Triangle], verts: &[Vec3]) -> (u32, [[f32; 4]; 3]) {
        let (a, b) = (&triangles[0], &triangles[triangles.len() - 1]);
        // The comparisons say who is out, so that NaN stays in, as in C++.
        unsafe {
            // The first two places: the same number of both triangles
            let both = |i: usize| {
                let (a, b) = (&verts[a.verts[i] as usize], &verts[b.verts[i] as usize]);
                [(a.x, b.x), (a.y, b.y), (a.z, b.z)].map(|(a, b)| _mm_unpacklo_ps(_mm_set_ss(a), _mm_set_ss(b)))
            };
            let (corner, second, third) = (both(0), both(1), both(2));
            let edge1 = [0, 1, 2].map(|i| _mm_sub_ps(second[i], corner[i]));
            let edge2 = [0, 1, 2].map(|i| _mm_sub_ps(third[i], corner[i]));
            let pvec = cross(self.dir, edge2);
            let det = dot(edge1, pvec);
            let (zero, one, eps) = (_mm_setzero_ps(), _mm_set1_ps(1.0), _mm_set1_ps(EPS));
            let tvec = [0, 1, 2].map(|i| _mm_sub_ps(self.pos[i], corner[i]));
            let qvec = cross(tvec, edge1);
            let inv_det = _mm_div_ps(one, det);
            let (mut u, mut v) = (dot(tvec, pvec), dot(self.dir, qvec));
            let too_flat = if CULL {
                _mm_cmplt_ps(det, eps)
            } else {
                (u, v) = (_mm_mul_ps(u, inv_det), _mm_mul_ps(v, inv_det));
                _mm_and_ps(_mm_cmpgt_ps(det, _mm_set1_ps(-EPS)), _mm_cmplt_ps(det, eps))
            };
            let most = if CULL { det } else { one };
            let out_u = _mm_or_ps(_mm_cmplt_ps(u, zero), _mm_cmpgt_ps(u, most));
            let out_v = _mm_or_ps(_mm_cmplt_ps(v, zero), _mm_cmpgt_ps(_mm_add_ps(u, v), most));
            let hit = !_mm_movemask_ps(_mm_or_ps(too_flat, _mm_or_ps(out_u, out_v))) as u32 & 3;
            let mut found = [[0.0; 4]; 3];
            if hit != 0 {
                if CULL {
                    (u, v) = (_mm_mul_ps(u, inv_det), _mm_mul_ps(v, inv_det));
                }
                let range = _mm_mul_ps(dot(edge2, qvec), inv_det);
                for (to, x) in found.iter_mut().zip([range, u, v]) {
                    _mm_storeu_ps(to.as_mut_ptr(), x);
                }
            }
            (hit, found)
        }
    }
}

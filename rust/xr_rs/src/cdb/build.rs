//! Makes the box tree of a collision model, ported from the builder of OPCODE 1.2 (`OPC_AABBTree.cpp`), which
//! was in `src/xrCDB`, as `CDB::MODEL::build_tree` used it.
//!
//! Which triangle comes first in an answer follows from this tree, and callers take the first one. So the
//! boxes, the sums and the order in which triangles change places are those of the C++ side, to the last bit.

use super::ray_tree::{RayTree, Under};
use super::{std_max, std_min, Tri};
use crate::math::Vec3;
use core::arch::x86_64::*;

/// A triangle with what the builder asks of it again and again. The fourth number of the sides stays 0.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Item {
    min: [f32; 4],
    max: [f32; 4],
    middle: [f32; 3],
    id: u32,
}

/// Some of the items, next to each other: the first one and how many.
type Part = (usize, usize);

/// `None` if there are fewer than two triangles or no vertices. A corner that is not there counts as one at zero.
pub(super) fn build(verts: &[Vec3], tris: &[Tri]) -> Option<RayTree> {
    const THIRD: f32 = 0.333_333_34;
    if tris.len() < 2 || verts.is_empty() || u32::try_from(tris.len()).is_err() {
        return None;
    }
    let mut items = Vec::with_capacity(tris.len());
    for (id, tri) in tris.iter().enumerate() {
        let mut p = [Vec3::ZERO; 3];
        for (p, &v) in p.iter_mut().zip(&tri.verts) {
            *p = verts.get(v as usize).copied().unwrap_or(Vec3::ZERO);
        }
        let p = p.map(|p| [p.x, p.y, p.z]);
        let (mut min, mut max) = ([0.0; 4], [0.0; 4]);
        for axis in 0..3 {
            min[axis] = p.iter().fold(f32::MAX, |m, p| std_min(m, p[axis]));
            max[axis] = p.iter().fold(-f32::MAX, |m, p| std_max(m, p[axis]));
        }
        let middle = [0, 1, 2].map(|axis| (p[0][axis] + p[1][axis] + p[2][axis]) * THIRD);
        items.push(Item { min, max, middle, id: id as u32 });
    }
    let all: Part = (0, items.len());
    RayTree::new(all, tris, verts.len(), |(first, count)| {
        let (area, above) = split(&mut items[first..first + count]);
        let under = |(first, count): Part| if count == 1 { Under::Triangle(items[first].id) } else { Under::Node((first, count)) };
        (area, [under((first, above)), under((first + above, count - above))])
    })
}

/// The middle and half the size of the box around the items, and how many of them go to the first side: those are
/// moved to the front.
fn split(items: &mut [Item]) -> ((Vec3, Vec3), usize) {
    // SAFETY: SSE2 is part of every x86_64 CPU, and four numbers are read or written each time.
    let (center, extents, axis) = unsafe {
        // The operand order keeps what was there before when both are the same or the new one is NaN.
        let (mut min, mut max) = (_mm_set1_ps(f32::MAX), _mm_set1_ps(-f32::MAX));
        let mut sum = _mm_setzero_ps();
        for item in &*items {
            min = _mm_min_ps(_mm_load_ps(item.min.as_ptr()), min);
            max = _mm_max_ps(_mm_load_ps(item.max.as_ptr()), max);
            sum = _mm_add_ps(sum, middle(item));
        }
        let half = _mm_set1_ps(0.5);
        let (center, extents) = (_mm_mul_ps(_mm_add_ps(max, min), half), _mm_mul_ps(_mm_sub_ps(max, min), half));

        // The axis along which the middles are spread most
        let mean = _mm_mul_ps(sum, _mm_set1_ps(1.0 / items.len() as f32));
        let mut spread = _mm_setzero_ps();
        for item in &*items {
            let off = _mm_sub_ps(middle(item), mean);
            spread = _mm_add_ps(spread, _mm_mul_ps(off, off));
        }
        let spread = numbers(_mm_mul_ps(spread, _mm_set1_ps(1.0 / (items.len() - 1) as f32)));
        let mut axis = 0;
        for other in [1, 2] {
            if spread[other] > spread[axis] {
                axis = other;
            }
        }
        (numbers(center), numbers(extents), axis)
    };

    let mut above = 0;
    for i in 0..items.len() {
        if items[i].middle[axis] > center[axis] {
            items.swap(i, above);
            above += 1;
        }
    }
    if above == 0 || above == items.len() {
        above = items.len() / 2;
    }
    let vector = |v: [f32; 4]| Vec3::new(v[0], v[1], v[2]);
    ((vector(center), vector(extents)), above)
}

/// With 0 in the place of the number of the triangle
#[inline(always)]
fn middle(item: &Item) -> __m128 {
    // SAFETY: as above. The middle and the number lie next to each other.
    unsafe {
        let all = _mm_load_si128((&raw const *item).byte_add(32) as *const __m128i);
        _mm_castsi128_ps(_mm_and_si128(all, _mm_setr_epi32(-1, -1, -1, 0)))
    }
}

fn numbers(v: __m128) -> [f32; 4] {
    let mut out = [0.0; 4];
    // SAFETY: as above.
    unsafe { _mm_storeu_ps(out.as_mut_ptr(), v) };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_in_one_place_are_halved() {
        let verts = [Vec3::new(1.0, 2.0, 3.0); 3];
        let mut items: Vec<Item> = Vec::new();
        for id in 0..5 {
            let side = [1.0, 2.0, 3.0, 0.0];
            items.push(Item { min: side, max: side, middle: [1.0, 2.0, 3.0], id });
        }
        let ((center, extents), first) = split(&mut items);
        assert_eq!((center, extents, first), (Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO, 2));
        assert!(items.iter().map(|i| i.id).eq(0..5));
        assert!(build(&verts, &[Tri { verts: [0, 1, 2], dummy: 0 }]).is_none());
        assert!(build(&[], &[Tri { verts: [0, 1, 2], dummy: 0 }; 2]).is_none());
        assert!(build(&verts, &[Tri { verts: [0, 1, 2], dummy: 0 }; 2]).is_some());
    }

    #[test]
    fn a_deep_tree_still_answers() {
        // Every triangle is twice as far away as the one before, so that each split takes one off.
        let mut verts = Vec::new();
        let mut tris = Vec::new();
        for i in 0..1000u32 {
            let at = |axis: u32| if i % 3 == axis { 2f32.powi(120 - (i / 3) as i32 % 240) } else { 0.0 };
            for d in [0.0, 1e-3, 2e-3] {
                verts.push(Vec3::new(at(0) * (1.0 + d), at(1) * (1.0 + d), at(2) * (1.0 + d)));
            }
            tris.push(Tri { verts: [3 * i, 3 * i + 1, 3 * i + 2], dummy: 0 });
        }
        assert!(build(&verts, &tris).is_some_and(|t| t.deep));
    }
}

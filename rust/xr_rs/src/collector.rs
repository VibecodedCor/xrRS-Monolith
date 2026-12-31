//! Turning loose triangles into a mesh with shared corners, ported from
//! `src/xrCDB/xrCDB_Collector.cpp`: `CDB::Collector`.

use core::arch::x86_64::*;
use crate::cdb::Tri;
use crate::math::Vec3;

/// The first of `verts` closer than `eps` to `v` on every axis (`Collector::VPack`).
///
/// Looks at four at once: a level asks this for every corner of its sound and hiding geometry, and each
/// time the whole list is gone through.
pub fn find_similar(verts: &[Vec3], v: Vec3, eps: f32) -> Option<usize> {
    let mut groups = verts.chunks_exact(4);
    // SAFETY: SSE is part of every x86_64 CPU, and a group is 12 numbers without gaps.
    let found = unsafe {
        let wanted = [_mm_setr_ps(v.x, v.y, v.z, v.x), _mm_setr_ps(v.y, v.z, v.x, v.y), _mm_setr_ps(v.z, v.x, v.y, v.z)];
        let (sign, eps) = (_mm_set1_ps(-0.0), _mm_set1_ps(eps));
        (&mut groups).enumerate().find_map(|(i, group)| {
            let numbers = group.as_ptr() as *const f32;
            let near = |k: usize| {
                let away = _mm_sub_ps(_mm_loadu_ps(numbers.add(4 * k)), wanted[k]);
                (_mm_movemask_ps(_mm_cmplt_ps(_mm_andnot_ps(sign, away), eps)) as u32) << (4 * k)
            };
            let near = near(0) | near(1) | near(2);
            // One bit for each corner whose three numbers are all near
            let all = near & near >> 1 & near >> 2 & 0b001_001_001_001;
            (all != 0).then(|| 4 * i + all.trailing_zeros() as usize / 3)
        })
    };
    let rest = groups.remainder();
    found.or_else(|| Some(verts.len() - rest.len() + rest.iter().position(|p| p.similar(v, eps))?))
}

/// `CDB::Collector` for whoever needs no C++ for it.
#[derive(Default)]
pub struct Collector {
    pub verts: Vec<Vec3>,
    pub faces: Vec<Tri>,
}

impl Collector {
    /// `add_face_packed_D`: reuses corners that are already there.
    pub fn add_face_packed(&mut self, v: [Vec3; 3], dummy: u32, eps: f32) {
        let verts = v.map(|v| {
            find_similar(&self.verts, v, eps).unwrap_or_else(|| {
                self.verts.push(v);
                self.verts.len() - 1
            }) as u32
        });
        self.faces.push(Tri { verts, dummy });
    }
}

/// `u32(-1)` in the output of [`calc_adjacency`]: no neighbour.
pub const NO_NEIGHBOUR: u32 = u32::MAX;

/// `calc_adjacency`: for every edge of every face, the face on the other side.
///
/// Where a face has the same edge twice (two of its corners are one vertex) and a third face is on
/// that edge, the order of the two shows in the result. The edge with the lower number comes first,
/// as in C++ since it sorts with `std::stable_sort`.
pub fn calc_adjacency(faces: &[Tri], dest: &mut [u32]) {
    struct Edge {
        verts: (u32, u32),
        face: u32,
        edge: u32,
    }
    dest.fill(NO_NEIGHBOUR);
    let mut edges = Vec::with_capacity(faces.len() * 3);
    for (face, f) in faces.iter().enumerate() {
        for edge in 0..3 {
            let (a, b) = (f.verts[edge], f.verts[(edge + 1) % 3]);
            edges.push(Edge { verts: (a.min(b), a.max(b)), face: face as u32, edge: edge as u32 });
        }
    }
    edges.sort_unstable_by_key(|e| (e.verts, e.face, e.edge));

    // Pairs up neighbours in the sorted list; a third face on the same edge starts a new pair.
    let mut i = 0;
    while i + 1 < edges.len() {
        let (a, b) = (&edges[i], &edges[i + 1]);
        if a.verts == b.verts {
            dest[(a.face * 3 + a.edge) as usize] = b.face;
            dest[(b.face * 3 + b.edge) as usize] = a.face;
            i += 1;
        }
        i += 1;
    }
}

// ---- C interface, declared for C++ in src/xrCDB/xr_rs_collector.h ------------------------
//
// C++ keeps its public arrays, so these work on arrays and not on a Rust object.

unsafe fn slice<'a, T>(p: *const T, count: u32) -> &'a [T] {
    if p.is_null() || count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(p, count as usize)
    }
}

unsafe fn slice_mut<'a, T>(p: *mut T, count: usize) -> &'a mut [T] {
    if p.is_null() || count == 0 {
        &mut []
    } else {
        core::slice::from_raw_parts_mut(p, count)
    }
}

/// The number of the first similar corner, or `count` if there is none.
///
/// # Safety
/// `verts` must point to `count` corners, and `v` to one.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_find_similar(verts: *const Vec3, count: u32, v: *const Vec3, eps: f32) -> u32 {
    find_similar(slice(verts, count), *v, eps).map_or(count, |i| i as u32)
}

/// # Safety
/// `faces` must point to `count` triangles, and `dest` to room for three numbers for each.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cdb_calc_adjacency(faces: *const Tri, count: u32, dest: *mut u32) {
    calc_adjacency(slice(faces, count), slice_mut(dest, count as usize * 3));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_shares_its_diagonal() {
        let p = |x, z| Vec3::new(x, 0.0, z);
        let mut c = Collector::default();
        c.add_face_packed([p(0.0, 0.0), p(0.0, 1.0), p(1.0, 1.0)], 5, 0.01);
        c.add_face_packed([p(0.001, 0.0), p(1.0, 1.0), p(1.0, 0.0)], 5, 0.01);
        assert_eq!(c.verts.len(), 4);
        assert_eq!(c.faces[1].verts, [0, 2, 3]);
        let mut near = [0; 6];
        calc_adjacency(&c.faces, &mut near);
        let none = NO_NEIGHBOUR;
        assert_eq!(near, [none, none, 1, 0, none, none]);
    }
}

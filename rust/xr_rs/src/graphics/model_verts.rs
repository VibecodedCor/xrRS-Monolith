//! Vertices of models with bones when a model is loaded: packing them for the graphics card, which
//! bones they use, and which triangles each bone moves. And moving them on the CPU, for models with
//! more bones than the graphics card takes. Ported from `src/Layers/xrRender/FSkinned.cpp`,
//! `CSkeletonX::_Load` in `SkeletonX.cpp`, and `src/xrCPU_Pipe/xrSkin2W.cpp`. Who calls it: [`super::model_part`].
//!
//! In a file, 1 to 4 bones move a vertex, the same number for all vertices of a part. `N` is this
//! number here, see [`super::skin`].

use super::rays::shapes::Corner;
use super::skin::{blend2, blend3, blend4, bone, position, weight, Bones};
use crate::math::color::rgba;
use crate::math::scalar::i_floor;
use crate::math::{Vec2, Vec3};

/// `vertBoned1W` to `vertBoned4W`, in bytes.
pub(super) const SIZES: [usize; 4] = [60, 64, 70, 76];

// After the position come normal, tangent and binormal, then the weights, then the place on the texture.
unsafe fn vector<const N: usize>(v: *const u8, i: usize) -> Vec3 {
    v.add(if N == 1 { 0 } else { N * 2 } + 12 * i).cast::<Vec3>().read_unaligned()
}
unsafe fn uv<const N: usize>(v: *const u8) -> Vec2 {
    v.add(if N == 1 { 48 } else { N * 2 + 48 + 4 * (N - 1) }).cast::<Vec2>().read_unaligned()
}

unsafe fn vertices<const N: usize>(verts: *const u8, count: u32) -> impl Iterator<Item = *const u8> {
    (0..count as usize).map(move |i| verts.add(i * SIZES[N - 1]))
}

// ---- packing -----------------------------------------------------------------------------

/// `q_N`: from -1..1 to a byte.
fn pack_unit(x: f32) -> u32 {
    i_floor((x + 1.0) * 127.5).clamp(0, 255) as u32
}
/// From 0..1 to a byte.
fn pack_weight(x: f32) -> u32 {
    i_floor(x * 255.0 + 0.5).clamp(0, 255) as u32
}
fn pack_direction(v: Vec3, fourth: u32) -> u32 {
    let v = v.normalize_safe();
    rgba(pack_unit(v.x), pack_unit(v.y), pack_unit(v.z), fourth)
}

/// Writes `vertHW_1W` to `vertHW_4W`. The shader takes three registers for a bone, so the number of
/// a bone is that of its first register, in as many bits as there is room for.
pub(super) unsafe fn pack<const N: usize>(verts: *const u8, count: u32, to: *mut u32) {
    let mut to = to;
    let mut put = |x: u32| {
        to.write_unaligned(x);
        to = to.add(1);
    };
    for v in vertices::<N>(verts, count) {
        let register = |i| u32::from(bone::<N>(v, i)) * 3;
        let byte = |i| register(i) & 0xFF;
        let float = |i| f32::from(register(i) as i16);
        let part = |i| pack_weight(weight::<N>(v, i));
        // Next to normal, tangent and binormal
        let extra = match N {
            1 => [byte(0), 0, 0],
            2 => [part(0), 0, 0],
            3 => [part(0), part(1), byte(2)],
            _ => [part(0), part(1), part(2)],
        };
        let (p, uv) = (position::<N>(v), uv::<N>(v));
        for x in [p.x, p.y, p.z, 1.0] {
            put(x.to_bits());
        }
        for (i, extra) in extra.into_iter().enumerate() {
            put(pack_direction(vector::<N>(v, i + 1), extra));
        }
        put(uv.x.to_bits());
        put(uv.y.to_bits());
        match N {
            2 | 3 => {
                put(float(0).to_bits());
                put(float(1).to_bits());
            }
            4 => put(rgba(byte(0), byte(1), byte(2), byte(3))),
            _ => {}
        }
    }
}

/// The vertices as rays want them, see `rays/shapes.rs`
pub(super) unsafe fn corners<const N: usize>(verts: *const u8, count: u32) -> Vec<Corner> {
    let one = |v| {
        let p = position::<N>(v);
        let (mut bones, mut weights) = ([bone::<N>(v, 0) as u8; 4], [0; 4]);
        let mut left = 255;
        for i in 0..N {
            // The last one has what the others leave.
            let part = if i + 1 == N { left } else { pack_weight(weight::<N>(v, i)).min(left) };
            left -= part;
            (bones[i], weights[i]) = (bone::<N>(v, i) as u8, part as u8);
        }
        Corner { at: [p.x, p.y, p.z], bones, weights }
    };
    vertices::<N>(verts, count).map(one).collect()
}

// ---- bones -------------------------------------------------------------------------------

/// The bones that move the vertices, in the order they first appear.
pub(super) unsafe fn used_bones<const N: usize>(verts: *const u8, count: u32) -> Vec<u16> {
    let mut seen = [0u64; 1024];
    let mut bones = Vec::new();
    for v in vertices::<N>(verts, count) {
        for i in 0..N {
            let bone = bone::<N>(v, i);
            let (word, bit) = (&mut seen[usize::from(bone / 64)], 1u64 << (bone % 64));
            if *word & bit == 0 {
                *word |= bit;
                bones.push(bone);
            }
        }
    }
    bones
}

/// For each bone, the numbers of the triangles that it moves a corner of. Once for every time that a
/// corner names the bone, so mostly three times and more. In a file, bones that are not
/// needed for a corner have the same number as another one.
pub(super) unsafe fn faces_of_bones<const N: usize>(verts: *const u8, vert_count: u32, first_vert: u32, indices: &[u16], bone_count: u32) -> Vec<Vec<u16>> {
    let mut faces = vec![Vec::new(); bone_count as usize];
    for (i, &index) in indices.iter().enumerate() {
        let vert = first_vert.wrapping_add(u32::from(index));
        if vert >= vert_count {
            continue;
        }
        let v = verts.add(vert as usize * SIZES[N - 1]);
        for k in 0..N {
            if let Some(faces) = faces.get_mut(usize::from(bone::<N>(v, k))) {
                faces.push((i / 3) as u16);
            }
        }
    }
    faces
}

// ---- moving vertices ---------------------------------------------------------------------

/// `vertRender`
#[repr(C, packed)]
pub struct Moved {
    p: Vec3,
    n: Vec3,
    uv: Vec2,
}

/// `xrSkin1W_x86` to `xrSkin4W_x86`. `None` if a vertex names a bone that does not exist.
pub(super) unsafe fn move_verts<const N: usize>(verts: *const u8, count: u32, bones: &Bones, to: *mut Moved) -> Option<()> {
    for (i, v) in vertices::<N>(verts, count).enumerate() {
        let (p, n) = (position::<N>(v), vector::<N>(v, 1));
        let moved = |i| {
            let m = bones.get(bone::<N>(v, i))?;
            Some((m.transform_tiny(p), m.transform_dir(n)))
        };
        let w = |i| weight::<N>(v, i);
        let (p, n) = match N {
            1 => moved(0)?,
            2 if bone::<N>(v, 0) == bone::<N>(v, 1) => moved(0)?,
            2 => {
                let ((p0, n0), (p1, n1)) = (moved(0)?, moved(1)?);
                (blend2([p0, p1], w(0)), blend2([n0, n1], w(0)))
            }
            3 => {
                let ((p0, n0), (p1, n1), (p2, n2)) = (moved(0)?, moved(1)?, moved(2)?);
                (blend3([p0, p1, p2], w(0), w(1)), blend3([n0, n1, n2], w(0), w(1)))
            }
            _ => {
                let ((p0, n0), (p1, n1), (p2, n2), (p3, n3)) = (moved(0)?, moved(1)?, moved(2)?, moved(3)?);
                let (weights, last) = ([w(0), w(1), w(2)], 1.0 - w(0) - w(1) - w(2));
                (blend4([p0, p1, p2, p3], weights, last), blend4([n0, n1, n2, n3], weights, last))
            }
        };
        to.add(i).write(Moved { p, n, uv: uv::<N>(v) });
    }
    Some(())
}

/// The function for `links` bones. Any other number is taken for 4.
macro_rules! by_links {
    ($links:expr, $f:ident) => {
        match $links {
            1 => $f::<1>,
            2 => $f::<2>,
            3 => $f::<3>,
            _ => $f::<4>,
        }
    };
}

pub(super) use by_links;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_out_of_range() {
        let vertex = [0u8; 60]; // moved by bone 0
        unsafe {
            assert_eq!(faces_of_bones::<1>(vertex.as_ptr(), 1, 0, &[0, 1, 0, 0], 1), [[0, 0, 1]]);
            assert_eq!(faces_of_bones::<1>(vertex.as_ptr(), 1, 1, &[0], 1), [[0u16; 0]]);
            assert!(faces_of_bones::<1>(vertex.as_ptr(), 1, 0, &[0], 0).is_empty());
        }
    }
}

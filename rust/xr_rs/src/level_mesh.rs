//! Loading the level's collision mesh, `level.cform`: the layout of the file, from
//! `CObjectSpace::Load` in `src/xrCDB/xr_area.cpp`, and the translation of its materials, from
//! `CLevel::Load_GameSpecific_CFORM` in `src/xrGame/Level_load.cpp`.

use crate::cdb::Tri;
use crate::math::Vec3;

/// `CFORM_CURRENT_VERSION`.
const VERSION: u32 = 4;
/// `sizeof(hdrCFORM)`: version, the two counts and the bounding box.
const HEADER: usize = 36;

/// Why a file cannot be used. C++ stops the game for the first and the last, and reads past the
/// end of the file for the second.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Version = 1,
    TooShort = 2,
    /// Fewer than 4 corners or 2 triangles.
    Empty = 3,
}

/// `hdrCFORM`, and where the corners and triangles start in the file.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub min: Vec3,
    pub max: Vec3,
    pub vert_count: u32,
    pub tri_count: u32,
    pub verts_at: u64,
    pub tris_at: u64,
}

/// Reads the header of `level.cform`.
pub fn layout(file: &[u8]) -> Result<Layout, Error> {
    let word = |i: usize| -> Option<u32> {
        let bytes = file.get(i * 4..i * 4 + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let vector = |i: usize| -> Option<Vec3> {
        let f = |i| word(i).map(f32::from_bits);
        Some(Vec3::new(f(i)?, f(i + 1)?, f(i + 2)?))
    };
    if word(0).ok_or(Error::TooShort)? != VERSION {
        return Err(Error::Version);
    }
    let header = || Some((word(1)?, word(2)?, vector(3)?, vector(6)?));
    let (vert_count, tri_count, min, max) = header().ok_or(Error::TooShort)?;
    // C++ takes the counts as signed numbers.
    if (vert_count as i32) < 4 || (tri_count as i32) < 2 {
        return Err(Error::Empty);
    }
    let verts_at = HEADER as u64;
    let tris_at = verts_at + vert_count as u64 * size_of::<Vec3>() as u64;
    if tris_at + tri_count as u64 * size_of::<Tri>() as u64 > file.len() as u64 {
        return Err(Error::TooShort);
    }
    Ok(Layout { min, max, vert_count, tri_count, verts_at, tris_at })
}

/// What the translation needs of a game material (`SGameMtl`), in the order of the library.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Material {
    pub id: i32,
    /// `SGameMtl::Flags`.
    pub flags: u32,
}

/// `flDynamic`: only for objects, never in a level's mesh.
const DYNAMIC: u32 = 1 << 8;
const SUPPRESS_SHADOWS: u32 = 1 << 10;
const SUPPRESS_WALLMARKS: u32 = 1 << 11;

/// `CDB::TRI::dummy`: 14 bits of material, two flags, 16 bits of sector.
const MATERIAL_BITS: u32 = 0x3fff;
const TRI_SUPPRESS_SHADOWS: u32 = 1 << 14;
const TRI_SUPPRESS_WALLMARKS: u32 = 1 << 15;

/// Replaces the material ids in the file by the numbers of the materials in the library, and
/// copies two of their flags. Stops at a triangle whose material is not there and returns its
/// number; the ones before it are done.
///
/// If two materials share an id the first one counts. So it is in C++ with up to 126 static
/// materials; with more, C++ leaves it to `std::sort`.
pub fn translate_materials(materials: &[Material], tris: &mut [Tri]) -> Result<(), usize> {
    const MISSING: u32 = u32::MAX;
    let mut table = vec![MISSING; MATERIAL_BITS as usize + 1];
    for (index, m) in materials.iter().enumerate() {
        // An id that does not fit into 14 bits cannot be in a file.
        let Some(entry) = usize::try_from(m.id).ok().and_then(|id| table.get_mut(id)) else {
            continue;
        };
        if m.flags & DYNAMIC == 0 && *entry == MISSING {
            // The number is a u16 in C++ and is then cut to 14 bits.
            *entry = index as u32 & MATERIAL_BITS;
            if m.flags & SUPPRESS_SHADOWS != 0 {
                *entry |= TRI_SUPPRESS_SHADOWS;
            }
            if m.flags & SUPPRESS_WALLMARKS != 0 {
                *entry |= TRI_SUPPRESS_WALLMARKS;
            }
        }
    }
    for (i, tri) in tris.iter_mut().enumerate() {
        let entry = table[(tri.dummy & MATERIAL_BITS) as usize];
        if entry == MISSING {
            return Err(i);
        }
        tri.dummy = tri.dummy & 0xffff_0000 | entry;
    }
    Ok(())
}

// ---- C interface, for the rig ------------------------

/// Returns 0 and fills `out`, or returns an [`Error`].
///
/// # Safety
/// `file` must point to `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cform_layout(file: *const u8, len: usize, out: *mut Layout) -> i32 {
    if file.is_null() {
        return Error::TooShort as i32;
    }
    match layout(core::slice::from_raw_parts(file, len)) {
        Ok(l) => {
            *out = l;
            0
        }
        Err(e) => e as i32,
    }
}

/// Returns how many triangles are done: `tri_count`, or the number of the first one whose material
/// is not there.
///
/// # Safety
/// The pointers must point to that many materials and triangles.
#[cfg(not(windows))] // for the rig oracle/cdb
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cform_materials(
    materials: *const Material,
    material_count: u32,
    tris: *mut Tri,
    tri_count: u32,
) -> u32 {
    if tris.is_null() || tri_count == 0 {
        return 0;
    }
    let materials = if materials.is_null() || material_count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(materials, material_count as usize)
    };
    let tris = core::slice::from_raw_parts_mut(tris, tri_count as usize);
    match translate_materials(materials, tris) {
        Ok(()) => tri_count,
        Err(at) => at as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(version: u32, verts: u32, tris: u32) -> Vec<u8> {
        let mut f: Vec<u8> = [version, verts, tris].iter().flat_map(|v| v.to_le_bytes()).collect();
        for i in 0..6 {
            f.extend((i as f32).to_le_bytes());
        }
        f.resize(36 + verts as usize * 12 + tris as usize * 16, 0);
        f
    }

    #[test]
    fn finds_the_parts_of_the_file() {
        let l = layout(&file(4, 5, 2)).unwrap();
        assert_eq!((l.min, l.max), (Vec3::new(0.0, 1.0, 2.0), Vec3::new(3.0, 4.0, 5.0)));
        assert_eq!((l.vert_count, l.tri_count, l.verts_at, l.tris_at), (5, 2, 36, 96));
    }

    #[test]
    fn refuses_bad_files() {
        assert_eq!(layout(&file(3, 5, 2)), Err(Error::Version));
        assert_eq!(layout(&file(4, 3, 2)), Err(Error::Empty));
        assert_eq!(layout(&file(4, 5, 1)), Err(Error::Empty));
        let good = file(4, 5, 2);
        for len in [0, 3, 4, 35, 36, good.len() - 1] {
            assert_eq!(layout(&good[..len]), Err(Error::TooShort));
        }
        let mut huge = good;
        huge[4..12].copy_from_slice(&[0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff, 0x7f]);
        assert_eq!(layout(&huge), Err(Error::TooShort));
    }

    #[test]
    fn translates_materials() {
        let m = |id, flags| Material { id, flags };
        let library = [m(7, DYNAMIC), m(9, SUPPRESS_SHADOWS), m(7, SUPPRESS_WALLMARKS), m(9, 0), m(-1, 0)];
        let tri = |dummy| Tri { verts: [0, 1, 2], dummy };
        let mut tris = [tri(0x0005_c007), tri(0x8000_0009), tri(8), tri(9)];
        assert_eq!(translate_materials(&library, &mut tris), Err(2));
        assert_eq!(tris.map(|t| t.dummy), [0x0005_8002, 0x8000_4001, 8, 9]);
    }
}

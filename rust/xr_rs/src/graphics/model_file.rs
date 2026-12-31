//! Reading a model from its file: where its vertices and triangles are, the levels of detail, what a
//! tree looks like, and the pictures that stand for things far away. Then which level of detail is
//! drawn, and how the wind moves trees. Ported from the `Load` and `Render` of
//! `src/Layers/xrRender/FVisual.cpp`, `FProgressive.cpp`, `FSkinned.cpp`, `FTreeVisual.cpp` and `FLOD.cpp`.
//!
//! A function reads the numbers, and [`super::model`] keeps them and makes the buffers of the graphics card. If a file is
//! not as it should be, a function gives nothing, and the game stops with the name of the file.
//! Vertices of models with bones are in [`super::model_verts`].

use super::draw_list::{LodFace, LodVertex};
use super::drawing::Level;
use crate::core_code::stream::{Chunk, Reader};
use crate::math::scalar::i_floor;
use crate::math::{crt, Box3, Matrix, Vec3, Vec4, PI, PI_MUL_2};
use core::mem::size_of;
use std::sync::{Mutex, PoisonError};

// `OGF_Chuncks`
const VERTICES: u32 = 3;
const INDICES: u32 = 4;
const LEVELS: u32 = 6;
const VERTEX_CONTAINER: u32 = 7;
const INDEX_CONTAINER: u32 = 8;
const PICTURES: u32 = 11;
const TREE: u32 = 12;
const TREE_LEVELS: u32 = 20;
const CONTAINER: u32 = 21;
const FAST: u32 = 22;

/// The reader at the data of a chunk that is not packed. None if there is no such chunk, or nothing in it.
pub(super) fn find<'a>(data: &Reader<'a>, id: u32) -> Option<Reader<'a>> {
    let mut r = data.clone();
    let found = r.find_chunk(id)?;
    (found.size != 0 && !found.compressed).then_some(r)
}
/// A chunk, unpacked. Like the game's, its reader does not stop where the chunk says.
pub(super) fn open<'a>(data: &Reader<'a>, id: u32) -> Option<Chunk<'a>> {
    data.clone().open_chunk(id).ok()?
}
/// The chunks 0, 1, 2 and so on until one is missing. One search goes on where the one before ended: from the beginning, numbers
/// from 0x810 would be taken for those of a `.thm` file, whose sizes are repaired.
pub(super) fn numbered<'a>(data: &Reader<'a>) -> impl Iterator<Item = Chunk<'a>> {
    let mut data = data.clone();
    (0..).map_while(move |i| data.open_chunk(i).ok()?)
}
pub(super) fn u32s<const N: usize>(r: &mut Reader) -> Option<[u32; N]> {
    let mut out = [0; N];
    for x in &mut out {
        *x = r.r_u32().ok()?;
    }
    Some(out)
}

// ---- meshes ------------------------------------------------------------------------------

/// A part of the buffers of the level: `OGF_GCONTAINER`
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Container {
    pub(super) vertex_buffer: u32,
    pub(super) first_vertex: u32,
    pub(super) vertices: u32,
    pub(super) index_buffer: u32,
    pub(super) first_index: u32,
    pub(super) indices: u32,
}

fn container(r: &mut Reader) -> Option<Container> {
    let [vertex_buffer, first_vertex, vertices, index_buffer, first_index, indices] = u32s(r)?;
    Some(Container { vertex_buffer, first_vertex, vertices, index_buffer, first_index, indices })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mesh<'a> {
    OfLevel {
        main: Container,
        /// Without what is not needed for shadows
        fast: Option<Container>,
    },
    /// In the file itself
    Own { vertices: Vertices<'a>, indices: &'a [u8] },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Vertices<'a> {
    /// `D3DFVF_`, or for models with bones their number. It says what a vertex has.
    pub(super) format: u32,
    pub(super) count: u32,
    /// From the first one to the end of the file
    pub(super) bytes: &'a [u8],
}

/// `Fvisual::Load`
pub(super) fn mesh<'a>(data: &Reader<'a>) -> Option<Mesh<'a>> {
    if let Some(mut r) = find(data, CONTAINER) {
        let main = container(&mut r)?;
        let fast = match open(data, FAST) {
            Some(fast) => Some(container(&mut fast.reader().open_chunk(CONTAINER).ok()??.reader())?),
            None => None,
        };
        return Some(Mesh::OfLevel { main, fast });
    }
    // A container of an older kind, which the game never learned to read
    if find(data, VERTEX_CONTAINER).is_some() {
        return None;
    }
    own_mesh(data).map(|(vertices, indices)| Mesh::Own { vertices, indices })
}
/// Vertices and indices in the file itself
pub(super) fn own_mesh<'a>(data: &Reader<'a>) -> Option<(Vertices<'a>, &'a [u8])> {
    if find(data, INDEX_CONTAINER).is_some() {
        return None;
    }
    let mut r = find(data, VERTICES)?;
    let [format, count] = u32s(&mut r)?;
    let vertices = Vertices { format, count, bytes: r.memory().get(r.tell() as usize..)? };
    let mut r = find(data, INDICES)?;
    let [count] = u32s(&mut r)?;
    // All of them have to be there.
    let indices = r.r(i32::try_from(count).ok()?.checked_mul(2)?).ok()?;
    Some((vertices, indices))
}

/// `FProgressive::Load`: the levels of detail, each a part of the triangles, and the reserved numbers. `fast`: of the mesh for
/// shadows
pub(super) fn levels(data: &Reader, fast: bool) -> Option<(Box<[Level]>, [u32; 4])> {
    let of_fast;
    let mut from = if fast {
        of_fast = open(data, FAST)?;
        of_fast.reader()
    } else {
        data.clone()
    };
    let levels = from.open_chunk(LEVELS).ok()??;
    let mut r = levels.reader();
    let reserved = u32s(&mut r)?;
    let [count] = u32s(&mut r)?;
    // If there are fewer in the chunk than it says, the next ones are what comes behind it in the file, as in the C++.
    let count = count.min(((r.memory().len() - r.tell() as usize) / size_of::<Level>()) as u32);
    let bytes = r.r(count as i32 * size_of::<Level>() as i32).ok()?;
    // SAFETY: as many bytes as are read, and any bytes will do for a level.
    let all = (0..count as usize).map(|i| unsafe { bytes.as_ptr().cast::<Level>().add(i).read_unaligned() });
    Some((all.collect(), reserved))
}

/// Which level is drawn: 0, the finest, at 1.
pub(super) fn pick_level(detail: f32, count: u32) -> i32 {
    i_floor((1.0 - detail) * (count.wrapping_sub(1)) as f32 + 0.5)
}

// ---- trees -------------------------------------------------------------------------------

/// `_5color`: light from all sides, from the sky and from the sun
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Light {
    rgb: Vec3,
    hemi: f32,
    sun: f32,
}

/// Where a tree is, and how much light it gets
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TreeLook {
    pub(super) xform: Matrix,
    pub(super) scale: Light,
    pub(super) bias: Light,
}

/// `FTreeVisual::Load`
pub(super) fn tree(data: &Reader) -> Option<(Container, TreeLook)> {
    let mesh = container(&mut find(data, CONTAINER)?)?;
    let mut r = find(data, TREE)?;
    let m: [f32; 16] = r.r_floats().ok()?;
    let mut light = || {
        let [x, y, z, hemi, sun] = r.r_floats().ok()?;
        Some(Light { rgb: Vec3::new(x, y, z).mul(0.5), hemi: hemi * 0.5, sun: sun * 0.5 })
    };
    let (scale, bias) = (light()?, light()?);
    // SAFETY: both are 16 floats in a row.
    let xform = unsafe { core::mem::transmute::<[f32; 16], Matrix>(m) };
    Some((mesh, TreeLook { xform, scale, bias }))
}

/// Which of the [`Level`]s in the geometry of the level a tree has
pub(super) fn tree_levels(data: &Reader) -> Option<u32> {
    find(data, TREE_LEVELS)?.r_u32().ok()
}

/// What `FTreeVisual_setup::calculate` reads
#[repr(C)]
pub struct WindInput {
    pub(super) time: f32,
    /// Seconds for a turn of the wind
    pub(super) turn: f32,
    pub(super) strength: f32,
    /// `ps_r__Tree_Wave`
    pub(super) wave: Vec3,
    pub(super) wave_speed: f32,
    /// `FTreeVisual_quant`
    pub(super) steps: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Wind {
    pub(super) scale: f32,
    pub(super) wave: Vec4,
    pub(super) wind: Vec4,
    /// In the last picture with trees, for the vectors of motion
    pub(super) wave_before: Vec4,
    pub(super) wind_before: Vec4,
}

/// The frame, and its wind
static WIND: Mutex<(u32, Wind)> = {
    let none = Vec4::new(0.0, 0.0, 0.0, 0.0);
    Mutex::new((0, Wind { scale: 0.0, wave: none, wind: none, wave_before: none, wind_before: none }))
};

fn wind(w: &WindInput, before: &Wind) -> Wind {
    let turn = PI_MUL_2 * w.time / w.turn;
    let dir = Vec4::new(crt::sinf(turn), 0.0, crt::cosf(turn), 0.0).normalize();
    Wind {
        scale: 1.0 / w.steps as f32,
        wave: Vec4::new(w.wave.x, w.wave.y, w.wave.z, w.time * w.wave_speed).div(PI_MUL_2),
        wind: dir.mul(w.strength),
        wave_before: before.wave,
        wind_before: before.wind,
    }
}

/// What the shader of a tree gets
pub(super) struct TreeShader {
    /// From the tree to the eye
    pub xform_v: Matrix,
    pub scale: [f32; 4],
    pub bias: [f32; 4],
    /// Scale and bias, and nothing
    pub sun: [f32; 4],
}

/// `FTreeVisual::Render`. `s`: how strong the light of the level is.
#[inline(always)]
pub(super) fn tree_shader(view: &Matrix, tree: &TreeLook, s: f32) -> TreeShader {
    let TreeLook { xform, scale, bias } = tree;
    let s = s * 1.3333;
    let four = |l: &Light| [s * l.rgb.x, s * l.rgb.y, s * l.rgb.z, s * l.hemi];
    TreeShader { xform_v: view.mul_43(xform), scale: four(scale), bias: four(bias), sun: [s * scale.sun, s * bias.sun, 0.0, 0.0] }
}

// ---- pictures of things far away ---------------------------------------------------------

/// `FLOD::Load`
/// Also gives how much of its bounding sphere the thing fills, about.
pub(super) fn pictures(data: &Reader, bounds: &Box3, radius: f32) -> Option<([LodFace; 8], f32)> {
    let mut r = find(data, PICTURES)?;
    let mut side = || {
        let bytes = r.r(size_of::<[LodVertex; 4]>() as i32).ok()?;
        // SAFETY: as many bytes as are read, and any bytes will do for a vertex.
        let v = unsafe { bytes.as_ptr().cast::<[LodVertex; 4]>().read_unaligned() };
        let at = v.map(|v| v.v);
        let sum = (0..4).fold(Vec3::ZERO, |sum, i| sum.add(Vec3::normal_of(at[i], at[(i + 1) % 4], at[(i + 2) % 4])));
        Some(LodFace { v, n: sum.div(4.0).normalize().mul(-1.0) })
    };
    let out = [side()?, side()?, side()?, side()?, side()?, side()?, side()?, side()?];
    let half = bounds.half_size();
    // The middle one of the three
    let mut sizes = [half.x, half.y, half.z];
    sizes.sort_by(f32::total_cmp);
    let (a, r) = (sizes[1], radius);
    let area = 4.0 * (0.5 * (r * r * crt::asinf(a / r) + a * (r * r - a * a).sqrt()));
    Some((out, area / (PI * r * r)))
}

// ---- C interface, only for rigs: xr_rs_model.h of oracle/common/last_layers.sh ----

/// The wind of a frame. It blows once in each, whoever asks.
#[no_mangle]
pub extern "C" fn xr_rs_tree_wind(input: &WindInput, frame: u32, out: &mut Wind) {
    let mut last = WIND.lock().unwrap_or_else(PoisonError::into_inner);
    if last.0 != frame {
        *last = (frame, wind(input, &last.1));
    }
    *out = last.1;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(out: &mut Vec<u8>, id: u32, data: &[u8]) {
        out.extend(id.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
    }
    fn numbers(n: &[u32]) -> Vec<u8> {
        n.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn sizes_as_in_cpp() {
        assert_eq!([size_of::<WindInput>(), size_of::<Wind>(), size_of::<LodFace>(), size_of::<Level>()], [32, 68, 124, 8]);
    }

    #[test]
    fn a_level_has_more_parts_than_a_thm_number() {
        let mut file = Vec::new();
        for i in 0..2100u32 {
            put(&mut file, i, &numbers(&[i, 7])[..5 + i as usize % 4]);
        }
        let all: Vec<u32> = numbered(&Reader::new(&file).unwrap()).map(|c| c.reader().r_u32().unwrap()).collect();
        assert_eq!(all, (0..2100).collect::<Vec<_>>());
    }

    #[test]
    fn meshes_in_the_file_and_in_the_level() {
        let mut own = Vec::new();
        put(&mut own, VERTICES, &numbers(&[0x112, 1, 7, 7, 7]));
        put(&mut own, INDICES, &numbers(&[4, 0x10000, 0x30002]));
        let Some(Mesh::Own { vertices, indices }) = mesh(&Reader::new(&own).unwrap()) else { panic!() };
        assert_eq!((vertices.format, vertices.count, vertices.bytes.as_ptr(), indices), (0x112, 1, own[16..].as_ptr(), &own[40..]));
        assert!(mesh(&Reader::new(&own[..own.len() - 1]).unwrap()).is_none());
        let mut packed = own.clone();
        packed[3] |= 0x80;
        assert!(mesh(&Reader::new(&packed).unwrap()).is_none());

        let mut fast = Vec::new();
        put(&mut fast, CONTAINER, &numbers(&[6, 5, 4, 3, 2, 1]));
        put(&mut fast, LEVELS, &numbers(&[1, 2, 3, 4, 1, 9, 9]));
        let mut level = Vec::new();
        put(&mut level, CONTAINER, &numbers(&[1, 2, 3, 4, 5, 6]));
        put(&mut level, FAST, &fast);
        let Some(Mesh::OfLevel { main, fast: Some(fast) }) = mesh(&Reader::new(&level).unwrap()) else { panic!() };
        assert_eq!((main.vertices, fast.vertices), (3, 4));
        let (all, reserved) = levels(&Reader::new(&level).unwrap(), true).unwrap();
        assert_eq!((all.len(), reserved), (1, [1, 2, 3, 4]));
        assert!(levels(&Reader::new(&level).unwrap(), false).is_none());
    }

    #[test]
    fn finest_level_when_near() {
        assert_eq!([1.0, 0.5, 0.0].map(|d| pick_level(d, 11)), [0, 5, 10]);
    }
}

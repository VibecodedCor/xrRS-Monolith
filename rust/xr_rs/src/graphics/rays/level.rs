//! The level as rays see it, made from the files `level` and `level.geom`: triangles of one material together, and trees as one
//! shape each that stands in many places. Needs no graphics card, and any thread may do it.

use super::shapes::{Level, Part, Place, Shape, HERE};
use crate::core_code::stream::Reader;
use crate::graphics::model::kind;
use crate::graphics::model_file::{self, find, numbered, u32s, Container};
use crate::graphics::shader_make::Element9;
use std::collections::HashMap;

/// Chunks of `level.geom`, and of the file `level`
const VERTICES: u32 = 9;
const INDICES: u32 = 10;
const WINDOWS: u32 = 11;
const VISUALS: u32 = 3;
/// `OGF_HEADER`: version, kind, number of the shader
const HEADER: u32 = 1;
/// `D3DDECLUSAGE_TEXCOORD`, `D3DDECLTYPE_SHORT2`, `_SHORT4`
const UV: u8 = 5;
const SHORT2: u8 = 6;
const SHORT4: u8 = 7;
/// How many steps a picture has in the numbers of a vertex: walls (`unpack_tc_base`), trees (`FTreeVisual_quant`)
const STEPS: f32 = 1024.0;
const TREE_STEPS: f32 = 2048.0;

/// What a shader of the level is for rays
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Looks {
    /// Water, glass, effects: rays do not see it.
    Nothing,
    Solid,
    /// Leaves and fences: the picture says where nothing is.
    Holes,
}

/// A buffer of vertices in the file
struct Vertices<'a> {
    bytes: &'a [u8],
    size: usize,
    count: u32,
    /// Where the place on the picture is, if it is made of whole numbers
    uv: Option<usize>,
}
#[derive(Default)]
struct Geometry<'a> {
    vertices: Vec<Vertices<'a>>,
    indices: Vec<&'a [u8]>,
    /// For each tree with levels of detail its finest: the first index, and how many
    windows: Vec<[u32; 2]>,
}
impl<'a> Geometry<'a> {
    fn read(file: &'a [u8]) -> Option<Self> {
        let mut r = Reader::new(file).ok()?;
        let mut to = Self::default();
        let chunk = |r: &mut Reader, id| r.find_chunk(id).filter(|found| !found.compressed).is_some();
        if !chunk(&mut r, VERTICES) {
            return None;
        }
        for _ in 0..r.r_u32().ok()? {
            let mut format = Vec::new();
            loop {
                let bytes = r.r(size_of::<Element9>() as i32).ok()?;
                // SAFETY: any bytes are one of these.
                let element = unsafe { bytes.as_ptr().cast::<Element9>().read_unaligned() };
                if element.is_end() {
                    break;
                }
                format.push(element);
                if format.len() > 64 {
                    return None;
                }
            }
            let size = Element9::size_together(&format, 0);
            let count = r.r_u32().ok()?;
            let bytes = r.r(i32::try_from(count.checked_mul(size)?).ok()?).ok()?;
            let uv = format.iter().map(Element9::parts).find(|p| p.2 == UV && p.3 == 0 && matches!(p.1, SHORT2 | SHORT4));
            to.vertices.push(Vertices { bytes, size: size as usize, count, uv: uv.map(|p| p.0.into()) });
        }
        if !chunk(&mut r, INDICES) {
            return None;
        }
        for _ in 0..r.r_u32().ok()? {
            let count = r.r_u32().ok()?;
            to.indices.push(r.r(i32::try_from(count.checked_mul(2)?).ok()?).ok()?);
        }
        if chunk(&mut r, WINDOWS) {
            for _ in 0..r.r_u32().ok()? {
                let _reserved: [u32; 4] = u32s(&mut r)?;
                let count = r.r_u32().ok()?;
                let bytes = r.r(i32::try_from(count.checked_mul(8)?).ok()?).ok()?;
                // `FSlideWindow`: the first index, how many triangles, how many vertices
                let finest = bytes.first_chunk::<8>().map(|b| [u32::from_le_bytes([b[0], b[1], b[2], b[3]]), 3 * u32::from(u16::from_le_bytes([b[4], b[5]]))]);
                to.windows.push(finest.unwrap_or_default());
            }
        }
        Some(to)
    }
}

/// Puts together what is drawn. Vertices that parts share are there once.
struct Maker<'a> {
    from: Geometry<'a>,
    level: Level,
    /// By buffer and first vertex: where its vertices are in `level`, and how many
    known: HashMap<[u32; 2], [u32; 2]>,
    looks: &'a [Looks],
}
impl Maker<'_> {
    /// The numbers of the vertices for these triangles. None if they are not in the file.
    fn triangles(&mut self, c: &Container, [first, count]: [u32; 2]) -> Option<Vec<u32>> {
        let base = self.vertices(c)?;
        let all = self.from.indices.get(c.index_buffer as usize)?;
        let start = (c.first_index.checked_add(first)? as usize).checked_mul(2)?;
        let bytes = all.get(start..start.checked_add(count as usize / 3 * 6)?)?;
        let index = |b: &[u8]| Some(u32::from(u16::from_le_bytes([b[0], b[1]]))).filter(|&i| i < c.vertices).map(|i| base + i);
        bytes.chunks_exact(2).map(index).collect()
    }
    fn vertices(&mut self, c: &Container) -> Option<u32> {
        let key = [c.vertex_buffer, c.first_vertex];
        if let Some(&[base, _]) = self.known.get(&key).filter(|have| have[1] >= c.vertices) {
            return Some(base);
        }
        let v = self.from.vertices.get(c.vertex_buffer as usize)?;
        let end = c.first_vertex.checked_add(c.vertices).filter(|&end| end <= v.count && v.size >= 12)?;
        let base = u32::try_from(self.level.corners.len()).ok()?;
        for one in v.bytes[c.first_vertex as usize * v.size..end as usize * v.size].chunks_exact(v.size) {
            self.level.corners.push(core::array::from_fn(|i| f32::from_le_bytes(core::array::from_fn(|b| one[4 * i + b]))));
            let uv = v.uv.and_then(|at| one.get(at..at + 4)).map_or([0; 2], |b| [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])]);
            self.level.uvs.push(uv);
        }
        self.known.insert(key, [base, c.vertices]);
        Some(base)
    }
    fn part(&mut self, indices: &[u32], material: u32, steps: f32) {
        self.level.parts.push(Part { first_index: self.level.indices.len() as u32, indices: indices.len() as u32, material, steps, holes: self.looks[material as usize] == Looks::Holes });
        self.level.indices.extend_from_slice(indices);
    }
}

/// `looks`: for each shader of the level. Parts that make no sense are left out. None if a file is damaged as a whole.
pub fn read(level: &[u8], geometry: &[u8], looks: &[Looks]) -> Option<Level> {
    let mut m = Maker { from: Geometry::read(geometry)?, level: Level::default(), known: HashMap::new(), looks };
    let mut file = Reader::new(level).ok()?;
    let visuals = file.open_chunk(VISUALS).ok()??;

    let mut walls: Vec<Vec<u32>> = vec![Vec::new(); looks.len()];
    let mut trees: HashMap<[u32; 5], u32> = HashMap::new();
    for one in numbered(&Reader::new(visuals.data()).ok()?) {
        let data = one.reader();
        let Some(header) = find(&data, HEADER).and_then(|mut r| r.r(4).ok()) else { continue };
        let material = u32::from(u16::from_le_bytes([header[2], header[3]]));
        if looks.get(material as usize).is_none_or(|&l| l == Looks::Nothing) {
            continue;
        }
        match u32::from(header[1]) {
            shape @ (kind::PLAIN | kind::LEVELS) => {
                let Some(model_file::Mesh::OfLevel { main, .. }) = model_file::mesh(&data) else { continue };
                let range = if shape == kind::PLAIN {
                    [0, main.indices]
                } else {
                    let Some((all, _)) = model_file::levels(&data, false) else { continue };
                    let Some(finest) = all.first() else { continue };
                    [finest.first_index, 3 * u32::from(finest.triangles)]
                };
                if let Some(indices) = m.triangles(&main, range) {
                    walls[material as usize].extend(indices);
                }
            }
            shape @ (kind::TREE | kind::TREE_LEVELS) => {
                let Some((c, look)) = model_file::tree(&data) else { continue };
                let range = if shape == kind::TREE {
                    [0, c.indices]
                } else {
                    let window = model_file::tree_levels(&data).and_then(|i| m.from.windows.get(i as usize).copied());
                    let Some(window) = window else { continue };
                    window
                };
                let key = [c.vertex_buffer, c.first_vertex, c.index_buffer, c.first_index + range[0], material];
                let shape = match trees.get(&key) {
                    Some(&shape) => shape,
                    None => {
                        let Some(indices) = m.triangles(&c, range).filter(|i| !i.is_empty()) else { continue };
                        let shape = m.level.shapes.len() as u32;
                        m.level.shapes.push(Shape { first_part: m.level.parts.len() as u32, parts: 1 });
                        m.part(&indices, material, TREE_STEPS);
                        trees.insert(key, shape);
                        shape
                    }
                };
                m.level.places.push(Place { shape, transform: columns(&look.xform) });
            }
            _ => {}
        }
    }

    let first_part = m.level.parts.len() as u32;
    for (material, indices) in walls.iter().enumerate().filter(|(_, i)| !i.is_empty()) {
        m.part(indices, material as u32, STEPS);
    }
    let parts = m.level.parts.len() as u32 - first_part;
    if parts > 0 {
        m.level.places.push(Place { shape: m.level.shapes.len() as u32, transform: HERE });
        m.level.shapes.push(Shape { first_part, parts });
    }
    Some(m.level)
}

/// The engine multiplies a row with its matrices, Direct3D 12 a column.
pub fn columns(m: &crate::math::Matrix) -> [f32; 12] {
    [m.i.x, m.j.x, m.k.x, m.c.x, m.i.y, m.j.y, m.k.y, m.c.y, m.i.z, m.j.z, m.k.z, m.c.z]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: u32, data: Vec<u8>) -> Vec<u8> {
        [id.to_le_bytes().to_vec(), (data.len() as u32).to_le_bytes().to_vec(), data].concat()
    }
    fn words(all: &[u32]) -> Vec<u8> {
        all.iter().flat_map(|n| n.to_le_bytes()).collect()
    }
    fn header(kind: u8, material: u8) -> Vec<u8> {
        let mut h = vec![0; 44];
        h[..4].copy_from_slice(&[4, kind, material, 0]);
        chunk(1, h)
    }

    #[test]
    fn walls_and_trees() {
        // Four corners with whole numbers for the picture, two triangles
        let format = [Element9::new(0, 2, 0, 0), Element9::new(12, SHORT2, UV, 0), Element9::END];
        let mut geometry = words(&[1]);
        geometry.extend(format.iter().flat_map(|e| e.number().to_le_bytes()));
        geometry.extend(words(&[4]));
        for i in 0..4 {
            geometry.extend([i as f32, 0.0, 1.0].iter().flat_map(|f| f.to_le_bytes()));
            geometry.extend([i as i16 * 1024, -5].iter().flat_map(|n| n.to_le_bytes()));
        }
        let indices: Vec<u8> = [0u16, 1, 2, 2, 1, 3].iter().flat_map(|i| i.to_le_bytes()).collect();
        let window = [words(&[1, 0, 0, 0, 0, 1, 3]), vec![1, 0, 4, 0]].concat();
        let geometry = [chunk(9, geometry), chunk(10, [words(&[1, 6]), indices].concat()), chunk(11, window)].concat();

        let mesh = |indices| chunk(21, words(&[0, 0, 4, 0, 0, indices]));
        let mut tree: Vec<f32> = vec![0.0; 26];
        (tree[0], tree[5], tree[10], tree[15], tree[12], tree[13]) = (2.0, 2.0, 2.0, 1.0, 7.0, 8.0);
        let tree = chunk(12, tree.iter().flat_map(|f| f.to_le_bytes()).collect());
        let visuals = [
            [header(0, 1), mesh(6)].concat(),
            [header(0, 2), mesh(6)].concat(), // seen by nobody
            [header(7, 3), mesh(6), tree.clone()].concat(),
            [header(7, 3), mesh(6), tree.clone()].concat(),
            [header(11, 3), mesh(6), tree, chunk(20, words(&[0]))].concat(),
            [header(0, 1), chunk(21, words(&[0, 2, 4, 0, 0, 6]))].concat(), // vertices that are not there
        ];
        let visuals = visuals.into_iter().enumerate().flat_map(|(i, v)| chunk(i as u32, v)).collect();
        let level = read(&chunk(3, visuals), &geometry, &[Looks::Nothing, Looks::Solid, Looks::Nothing, Looks::Holes]).unwrap();

        assert_eq!((level.corners.len(), level.uvs[3]), (4, [3072, -5]));
        assert_eq!(level.shapes, [Shape { first_part: 0, parts: 1 }, Shape { first_part: 1, parts: 1 }, Shape { first_part: 2, parts: 1 }]);
        assert_eq!(level.parts[1], Part { first_index: 6, indices: 3, material: 3, steps: TREE_STEPS, holes: true });
        assert_eq!(level.parts[2], Part { first_index: 9, indices: 6, material: 1, steps: STEPS, holes: false });
        assert_eq!(level.indices[6..9], [2, 1, 3]);
        assert_eq!(level.places.iter().map(|p| p.shape).collect::<Vec<_>>(), [0, 0, 1, 2]);
        assert_eq!(level.places[0].transform, [2.0, 0.0, 0.0, 7.0, 0.0, 2.0, 0.0, 8.0, 0.0, 0.0, 2.0, 0.0]);
        assert!(read(&[], &geometry, &[]).is_none() && read(&geometry, &geometry[..30], &[]).is_none());
    }
}

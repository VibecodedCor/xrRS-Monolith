//! Models of grass, which rain drops and lightning also use: reads them from `level.details` and `.dm` files, and puts the
//! triangles in an order that suits the graphics card. What `CDetail` had for it.

use super::painter::{Format, ShaderRef, FLOAT2, FLOAT3, FLOAT4, POSITION, SHORT4, TEXCOORD};
use super::shader_make::Element9;
use crate::core_code::stream::Reader;
use crate::math::{Box3, Sphere, Vec2, Vec3, Vec4};
use core::cmp::Reverse;
use core::ffi::CStr;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub p: Vec3,
    pub uv: Vec2,
}

/// The same for the graphics card.
#[repr(C)]
pub struct Corner {
    /// `w`: the height, 1 at the top
    p: Vec4,
    uv: Vec2,
}

/// `vertHW`: for shaders that find their blade in an array of constants, by a number in the vertex
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbered {
    p: Vec3,
    /// Texture coordinates and height, 16384 for 1
    uv_height: [i16; 3],
    blade: i16,
}

/// [`Corner`]
pub static WHOLE: Format = Format::new(&[Element9::new(0, FLOAT4, POSITION, 0), Element9::new(16, FLOAT2, TEXCOORD, 0)], 24);
/// [`Numbered`]
pub static IN_ARRAY: Format = Format::new(&[Element9::new(0, FLOAT3, POSITION, 0), Element9::new(12, SHORT4, TEXCOORD, 0)], 20);

pub(super) struct Model {
    pub(super) vertices: Vec<Vertex>,
    pub(super) indices: Vec<u16>,
    pub(super) corners: Vec<Corner>,
    pub(super) bounds: Box3,
    pub(super) flags: u32,
    pub(super) scales: [f32; 2],
}

/// Takes a text off the front of a file.
fn text<'a>(file: &mut &'a [u8]) -> Option<&'a CStr> {
    let text = CStr::from_bytes_until_nul(file).ok()?;
    *file = &file[text.count_bytes() + 1..];
    Some(text)
}

impl Model {
    /// With the names of its shader and texture. `None` if the file is broken.
    pub(super) fn read(mut file: &[u8], cache: usize) -> Option<(Model, [&CStr; 2])> {
        let names = [text(&mut file)?, text(&mut file)?];
        let mut r = Reader::new(file).ok()?;
        let flags = r.r_u32().ok()?;
        let scales = [r.r_float().ok()?, r.r_float().ok()?];
        let (vertices, indices) = (r.r_u32().ok()? as usize, r.r_u32().ok()? as usize);
        let bytes = r.r(i32::try_from(vertices.checked_mul(size_of::<Vertex>())?).ok()?).ok()?;
        let float = |b: &[u8], i: usize| f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        let vertices: Vec<Vertex> = (bytes.chunks_exact(size_of::<Vertex>()))
            .map(|b| Vertex { p: Vec3::new(float(b, 0), float(b, 1), float(b, 2)), uv: Vec2 { x: float(b, 3), y: float(b, 4) } })
            .collect();
        if indices % 3 != 0 {
            return None;
        }
        // The C++ drew triangles with vertices that are not there, or that the file does not have, as whatever the graphics
        // card made of them. They are left out, the rest of the model stays.
        let bytes = &r.memory()[r.tell() as usize..];
        let triangles = bytes.chunks_exact(6).take(indices / 3).map(|t| [0, 2, 4].map(|i| u16::from_le_bytes([t[i], t[i + 1]])));
        let indices: Vec<u16> = triangles.filter(|t| t.iter().all(|&i| (i as usize) < vertices.len())).flatten().collect();

        let bounds = vertices.iter().fold(Box3::EMPTY, |b, v| b.modify(v.p));
        let (vertices, indices) = suit(vertices, indices, cache);
        let height = bounds.max.y - bounds.min.y;
        let corners = vertices.iter().map(|v| Corner { p: Vec4::new(v.p.x, v.p.y, v.p.z, v.p.y / height), uv: v.uv }).collect();
        Some((Model { vertices, indices, corners, bounds, flags, scales }, names))
    }

    /// The vertices once for each of `blades` that are drawn together. `step`: how far their numbers are apart
    pub(super) fn numbered(&self, blades: u32, step: u32) -> impl Iterator<Item = Numbered> + '_ {
        let short = |v: f32| (v * 16384.0).floor().clamp(-32768.0, 32767.0) as i16;
        (0..blades).flat_map(move |n| {
            self.corners.iter().map(move |c| Numbered { p: Vec3::new(c.p.x, c.p.y, c.p.z), uv_height: [c.uv.x, c.uv.y, c.p.w].map(short), blade: (n * step) as i16 })
        })
    }
    pub(super) fn numbered_indices(&self, blades: u32) -> impl Iterator<Item = u16> + '_ {
        (0..blades).flat_map(move |n| self.indices.iter().map(move |&i| i + n as u16 * self.vertices.len() as u16))
    }
}

/// A model that is written into the buffers of a frame anew each time: lightning, and splashes of rain
pub struct Small {
    model: Model,
    shader: Option<ShaderRef>,
    pub sphere: Sphere,
}
impl Small {
    /// `None` if the file is broken
    pub fn read(file: &[u8]) -> Option<Small> {
        let (model, [shader, texture]) = Model::read(file, CACHE)?;
        let (p, r) = model.bounds.sphere();
        Some(Small { model, shader: ShaderRef::make(shader, texture), sphere: Sphere { p, r } })
    }
    /// Nothing is seen of it.
    pub fn none() -> Small {
        let model = Model { vertices: Vec::new(), indices: Vec::new(), corners: Vec::new(), bounds: Box3::EMPTY, flags: 0, scales: [0.0; 2] };
        Small { model, shader: None, sphere: Sphere { p: Vec3::ZERO, r: 0.0 } }
    }
    pub fn vertices(&self) -> &[Vertex] {
        &self.model.vertices
    }
    pub fn indices(&self) -> &[u16] {
        &self.model.indices
    }
    /// Uses its shader, with this element
    pub fn shader(&self, element: u32) {
        if let Some(shader) = &self.shader {
            shader.set(element);
        }
    }
}
/// How many vertices graphics cards remember
pub(super) const CACHE: usize = 24;

// ---- the order of the triangles ----------------------------------------------------------

/// The last vertices that a graphics card has worked on. It need not do these again.
struct Cache {
    last: Vec<u16>,
    size: usize,
}

impl Cache {
    fn new(size: usize) -> Cache {
        Cache { last: Vec::with_capacity(size + 1), size }
    }
    /// How many of these it has to work on.
    fn draw(&mut self, triangle: &[u16]) -> usize {
        let mut work = 0;
        for i in triangle {
            if !self.last.contains(i) {
                self.last.insert(0, *i);
                self.last.truncate(self.size);
                work += 1;
            }
        }
        work
    }
}

/// How many vertices a graphics card works on for these triangles.
fn work(indices: &[u16], cache: usize) -> usize {
    let mut cache = Cache::new(cache);
    indices.chunks_exact(3).map(|t| cache.draw(t)).sum()
}

/// `CDetail::Optimize`: another order of triangles and vertices, if that is less work.
fn suit(vertices: Vec<Vertex>, indices: Vec<u16>, cache: usize) -> (Vec<Vertex>, Vec<u16>) {
    let better = near_each_other(vertices.len(), &indices, cache);
    if work(&better, cache) >= work(&indices, cache) {
        return (vertices, indices);
    }
    // Vertices in the order in which they are needed first, and at last those that no triangle has.
    let mut place = vec![None; vertices.len()];
    let mut order = Vec::with_capacity(vertices.len());
    for i in better.iter().copied().chain(0..vertices.len() as u16) {
        place[i as usize].get_or_insert_with(|| {
            order.push(vertices[i as usize]);
            order.len() as u16 - 1
        });
    }
    let indices = better.iter().filter_map(|&i| place[i as usize]).collect();
    (order, indices)
}

/// Goes on with the triangle that has the most vertices in the cache. Of equals, with the one whose vertices are needed by the
/// fewest others, then with the first one.
fn near_each_other(vertices: usize, indices: &[u16], cache: usize) -> Vec<u16> {
    let triangle = |t: usize| &indices[3 * t..][..3];
    let mut waiting: Vec<Vec<usize>> = vec![Vec::new(); vertices]; // for each vertex, the triangles
    for (n, &i) in indices.iter().enumerate() {
        waiting[i as usize].push(n / 3);
    }
    let mut done = vec![false; indices.len() / 3];
    let mut first_left = 0;
    let mut cache = Cache::new(cache);
    let mut out = Vec::with_capacity(indices.len());
    while out.len() < indices.len() {
        while done[first_left] {
            first_left += 1;
        }
        let next = (cache.last.iter().flat_map(|&i| &waiting[i as usize]).copied())
            .max_by_key(|&t| {
                let corners = triangle(t);
                let known = corners.iter().filter(|i| cache.last.contains(i)).count();
                let others: usize = corners.iter().map(|&i| waiting[i as usize].len()).sum();
                (known, Reverse(others), Reverse(t))
            })
            .unwrap_or(first_left);
        done[next] = true;
        cache.draw(triangle(next));
        out.extend_from_slice(triangle(next));
        for &i in triangle(next) {
            waiting[i as usize].retain(|&t| t != next);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout() {
        assert_eq!([size_of::<Vertex>(), size_of::<Corner>(), size_of::<Numbered>()], [20, 24, 20]);
    }

    #[test]
    fn several_at_once() {
        let mut file = b"shader\0texture\0".to_vec();
        for n in [0u32, 0, 0, 3, 3] {
            file.extend(n.to_le_bytes());
        }
        for x in [0.0f32, 1.0, 0.0, 0.5, 0.25, 1.0, 1.0, 0.0, 1.0, 9.0, 0.0, 3.0, 0.0, -9.0, 0.0] {
            file.extend(x.to_le_bytes());
        }
        for i in [0u16, 1, 2] {
            file.extend(i.to_le_bytes());
        }
        let (model, _) = Model::read(&file, 24).unwrap();
        let all: Vec<_> = model.numbered(3, 4).collect();
        assert_eq!(all.len(), 9);
        assert_eq!(all[6], Numbered { p: Vec3::new(0.0, 1.0, 0.0), uv_height: [8192, 4096, 8192], blade: 8 });
        assert_eq!((all[1].uv_height, all[5].uv_height[0], all[5].blade), ([16384, 32767, 8192], -32768, 4));
        assert_eq!(model.numbered_indices(3).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    }

    /// A field of 20 x 20 squares, its triangles mixed up.
    #[test]
    fn less_work() {
        let mut triangles = Vec::new();
        for n in (0..400).map(|n| n * 157 % 400) {
            let a = (n / 20 * 21 + n % 20) as u16;
            triangles.extend([[a, a + 1, a + 21], [a + 1, a + 22, a + 21]]);
        }
        let indices: Vec<u16> = triangles.iter().flatten().copied().collect();
        let vertices = (0..441).map(|i| Vertex { p: Vec3::new(i as f32, 0.0, 0.0), uv: Vec2 { x: 0.0, y: 0.0 } }).collect();
        let (vertices, better) = suit(vertices, indices.clone(), 24);
        assert!(work(&better, 24) < 600 && work(&indices, 24) > 1000, "{} {}", work(&better, 24), work(&indices, 24));
        let mut same: Vec<[u16; 3]> = better.chunks(3).map(|t| [0, 1, 2].map(|k| vertices[t[k] as usize].p.x as u16)).collect();
        same.sort();
        triangles.sort();
        assert_eq!(same, triangles);
    }

    #[test]
    fn broken() {
        let mut file = b"shader\0texture\0".to_vec();
        for n in [0u32, 0, 0, 1, 3] {
            file.extend(n.to_le_bytes());
        }
        file.extend([0; 26]);
        assert!(Model::read(&file, 24).is_some());
        let left = |file: &[u8]| Model::read(file, 24).map(|(model, _)| model.indices.len());
        assert_eq!((left(&file), left(&file[..file.len() - 1]), left(&file[..file.len() - 7])), (Some(3), Some(0), None));
        *file.last_mut().unwrap() = 1; // no such vertex
        assert_eq!(left(&file), Some(0));
        assert!(Model::read(b"shader", 24).is_none());
    }
}

//! `CLevelGraph`, ported from `src/xrGame/level_graph.cpp`, `level_graph_inline.h`,
//! `level_graph_vertex.cpp` and `level_graph_vertex_inline.h`.
//!
//! A level is a grid of square cells. Each vertex is one walkable cell: a packed position, a
//! packed plane that gives its slope, links to its four neighbours, and how much cover it offers
//! to each side. Vertices are sorted by cell, and one cell can hold several (floors of a house).
//!
//! Every formula keeps the C++ order of operations and every comparison its direction.

#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]

use super::Mask;
use crate::math::{Vec2, PI, PI_DIV_2, PI_MUL_2};
use crate::cdb::{std_max, std_min, Vec3, EPS, EPS_L, EPS_S};
use crate::net_packet::{angle_normalize, i_floor};
use std::sync::OnceLock;

/// `u32(-1)`: no vertex.
pub const NONE: u32 = u32::MAX;
pub const LINK_MASK: u32 = (1 << 26) - 1;
/// `LINK_MASK` of version 10.
const OLD_LINK_MASK: u32 = 0x007f_ffff;

pub(crate) fn v2d(v: Vec3) -> Vec2 {
    Vec2 { x: v.x, y: v.z }
}
pub(super) fn v3d(v: Vec2) -> Vec3 {
    Vec3::new(v.x, 0.0, v.y)
}
fn sqr(x: f32) -> f32 {
    x * x
}
pub(super) fn fis_zero(x: f32, eps: f32) -> bool {
    x.abs() < eps
}
fn distance_to_xz(a: Vec3, b: Vec3) -> f32 {
    distance_to_xz_sqr(a, b).sqrt()
}
pub(super) fn distance_to_xz_sqr(a: Vec3, b: Vec3) -> f32 {
    (a.x - b.x) * (a.x - b.x) + (a.z - b.z) * (a.z - b.z)
}

/// `hdrNODES`, the start of `level.ai`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub version: u32,
    pub count: u32,
    /// Side of a cell in metres.
    pub cell_size: f32,
    pub factor_y: f32,
    pub min: Vec3,
    pub max: Vec3,
    pub guid: [u64; 2],
}

/// `NodeCompressed13`: a vertex of version 13, 25 bytes, the form both versions have in memory.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    links: [u8; 13],
    high: u16,
    low: u16,
    plane: u16,
    xz: u32,
    y: u16,
}

impl Vertex {
    /// Is there any cover on any side?
    pub fn has_cover(&self) -> bool {
        (self.high | self.low) != 0
    }
    #[inline(always)]
    pub fn link(&self, i: u32) -> u32 {
        let (offset, shift) = ((i * 26 / 8) as usize, i * 26 % 8);
        let l = &self.links;
        u32::from_le_bytes([l[offset], l[offset + 1], l[offset + 2], l[offset + 3]]) >> shift & LINK_MASK
    }
    fn set_link(&mut self, i: u32, value: u32) {
        let (offset, shift) = ((i * 26 / 8) as usize, i * 26 % 8);
        let l = &mut self.links[offset..offset + 4];
        let packed = u32::from_le_bytes([l[0], l[1], l[2], l[3]]);
        l.copy_from_slice(&((packed & !(LINK_MASK << shift)) | value << shift).to_le_bytes());
    }
    #[inline(always)]
    pub fn position(&self) -> Position {
        Position { xz: self.xz, y: self.y }
    }
}

/// `CLevelGraph::CPosition`: cell number and height, 6 bytes.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Position {
    pub xz: u32,
    pub y: u16,
}

/// Bytes of a vertex of version 10, the one the game ships with.
pub const OLD_VERTEX_SIZE: usize = 23;

/// The loop of `CLevelGraph::CLevelGraph` that brings version 10 vertices to the new form.
pub fn expand_old_vertices(old: &[u8], out: &mut [Vertex]) {
    for (o, v) in old.chunks_exact(OLD_VERTEX_SIZE).zip(out) {
        let u32_at = |i: usize| u32::from_le_bytes([o[i], o[i + 1], o[i + 2], o[i + 3]]);
        let u16_at = |i: usize| u16::from_le_bytes([o[i], o[i + 1]]);
        *v = Vertex::default();
        for (i, link) in [u32_at(0), u32_at(2) >> 7, u32_at(5) >> 6, u32_at(8) >> 5].into_iter().enumerate() {
            let link = link & OLD_LINK_MASK;
            v.set_link(i as u32, if link == OLD_LINK_MASK { LINK_MASK } else { link });
        }
        v.high = u16_at(12);
        v.low = u16_at(14);
        v.plane = u16_at(16);
        v.xz = u32_at(18) & 0x00ff_ffff;
        v.y = u16_at(21);
    }
}

/// Things the C++ code writes to the game's log on the way.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    /// "segment has null length"
    NullSegment = 0,
    /// "Can't find intersection segment"
    NoSegment = 1,
    /// `vertex_id` was asked about a position outside the level
    InvalidPosition = 2,
    /// `check_position_in_direction` was given a destination outside the level
    InvalidDestination = 3,
}

/// Four corners of a cell on its slope: `SContour`.
pub(super) type Contour = [Vec3; 4];

/// `ELineIntersections`. In C++ "none" and "collinear" are both 0.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Crossing {
    None,
    At(f32, f32),
    Equal,
}

struct Plane {
    n: Vec3,
    d: f32,
}

impl Plane {
    fn classify(&self, v: Vec3) -> f32 {
        self.n.dot(v) + self.d
    }
    /// Height of the plane above (x, z), as `build` and `intersectRayPoint` compute it for an
    /// upward ray that starts at height `y`. None for a vertical plane.
    fn height(&self, x: f32, y: f32, z: f32) -> Option<f32> {
        let up = Vec3::new(0.0, 1.0, 0.0);
        let numer = self.classify(Vec3::new(x, y, z));
        let denom = self.n.dot(up);
        if denom.abs() < EPS_S {
            return None;
        }
        let dist = -(numer / denom);
        Some(y + up.y * dist)
    }
}

/// `pvDecompress` with its table, which `net_packet` computes anew each time.
fn decompress_normal(m: u16) -> Vec3 {
    static TABLE: OnceLock<Box<[Vec3]>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..=u16::MAX)
            .map(|m| {
                let [x, y, z] = crate::net_packet::pv_decompress(m);
                Vec3::new(x, y, z)
            })
            .collect()
    });
    table[m as usize]
}

/// A point of a straight path and the vertex it belongs to.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PathPoint {
    pub position: Vec3,
    pub vertex_id: u32,
}

/// Which walk over the cells `walk` does: the three C++ functions share their loop.
#[derive(Clone, Copy, PartialEq)]
enum Walk {
    Check,
    Mark,
    Farthest { check_access: bool },
}

/// The floor of a cell: its middle and the plane it lies in.
pub(super) struct Floor {
    pub middle: Vec3,
    plane: Plane,
}

impl Floor {
    #[inline]
    pub fn y(&self, x: f32, z: f32) -> f32 {
        self.plane.height(x, self.middle.y, z).unwrap_or(self.middle.y)
    }
}

/// Tells without looking at its corners that a cell is further away than the best one so far.
struct Reach {
    cells: Cells,
    /// Middle of the cell 0
    corner: Vec2,
    cell_size: f32,
    position: Vec2,
    limit_sqr: f32,
}

impl Reach {
    fn new(graph: &LevelGraph, position: Vec3) -> Self {
        let h = graph.header;
        Reach { cells: graph.cells(), corner: v2d(h.min), cell_size: h.cell_size, position: v2d(position), limit_sqr: f32::INFINITY }
    }
    /// `best_sqr` is the square of the smallest distance so far. A corner is 0.708 cells from the
    /// middle; what the limit has beyond that is much more than all roundings together.
    fn set_best(&mut self, best_sqr: f32) {
        self.limit_sqr = sqr((best_sqr.sqrt() + self.cell_size * 0.71 + 0.02) * 1.002);
    }
    #[inline(always)]
    fn is_beyond(&self, xz: u32) -> bool {
        let (x, z) = self.cells.unpack(xz);
        let dx = x as f32 * self.cell_size + self.corner.x - self.position.x;
        let dz = z as f32 * self.cell_size + self.corner.y - self.position.y;
        dx * dx + dz * dz > self.limit_sqr
    }
}

/// Splits many cell numbers into row and place in it, without a division for each.
#[derive(Clone, Copy)]
pub struct Cells {
    row_length: u32,
    /// 2^64 divided by the row length, rounded up. The product with a cell number is exact in its
    /// upper half, as for any 32 bit number.
    inverse: u64,
}

impl Cells {
    /// `unpack_xz`
    #[inline(always)]
    pub fn unpack(&self, xz: u32) -> (u32, u32) {
        let x = match self.row_length {
            0 => return (0, 0),
            1 => xz,
            _ => ((self.inverse as u128 * xz as u128) >> 64) as u32,
        };
        (x, xz - x * self.row_length)
    }
}

#[derive(Clone, Copy)]
pub struct LevelGraph<'a> {
    pub header: &'a Header,
    pub vertices: &'a [Vertex],
    pub mask: Mask<'a>,
    pub row_length: u32,
    pub column_length: u32,
    pub max_x: u32,
    pub max_z: u32,
    pub note: &'a dyn Fn(Note, Vec3),
}

impl<'a> LevelGraph<'a> {
    /// The sizes the C++ constructor works out: row length, column length, `max_x`, `max_z`.
    pub fn new(header: &'a Header, vertices: &'a [Vertex], mask: Mask<'a>, note: &'a dyn Fn(Note, Vec3)) -> Self {
        let cells = |from: f32, to: f32| i_floor((to - from) / header.cell_size + EPS_L + 1.5) as u32;
        let mut g = LevelGraph {
            header,
            vertices,
            mask,
            row_length: cells(header.min.z, header.max.z),
            column_length: cells(header.min.x, header.max.x),
            max_x: 0,
            max_z: 0,
            note,
        };
        (g.max_x, g.max_z) = g.unpack_xz(g.pack_position(header.max).xz);
        g
    }

    #[inline(always)]
    pub fn vertex_count(&self) -> u32 {
        self.vertices.len() as u32
    }
    pub fn valid(&self, id: u32) -> bool {
        (id as usize) < self.vertices.len()
    }
    #[inline(always)]
    pub fn accessible(&self, id: u32) -> bool {
        self.valid(id) && self.mask.get(id)
    }
    /// The caller has checked the number. The C++ side is not always as careful, so a wrong one
    /// gives an empty vertex here where C++ reads past the array.
    #[inline(always)]
    pub fn vertex(&self, id: u32) -> Vertex {
        match self.vertices.get(id as usize) {
            Some(&vertex) => vertex,
            None => {
                super::note_outside();
                Vertex::default()
            }
        }
    }

    pub fn cells(&self) -> Cells {
        let inverse = u64::MAX.checked_div(self.row_length as u64).unwrap_or(0).wrapping_add(1);
        Cells { row_length: self.row_length, inverse }
    }

    #[inline(always)]
    pub fn unpack_xz(&self, xz: u32) -> (u32, u32) {
        match self.row_length {
            0 => (0, 0),
            row => (xz / row, xz % row),
        }
    }
    fn unpack_xz_float(&self, xz: u32) -> Vec2 {
        let (x, z) = self.unpack_xz(xz);
        Vec2 {
            x: x as f32 * self.header.cell_size + self.header.min.x,
            y: z as f32 * self.header.cell_size + self.header.min.z,
        }
    }
    pub fn unpack_position(&self, p: Position) -> Vec3 {
        let v = self.unpack_xz_float(p.xz);
        Vec3::new(v.x, (p.y as f32 / 65535.0) * self.header.factor_y + self.header.min.y, v.y)
    }
    pub fn position(&self, id: u32) -> Vec3 {
        self.unpack_position(self.vertex(id).position())
    }
    fn cell(&self, x: f32, z: f32) -> (i32, i32) {
        let h = self.header;
        (i_floor((x - h.min.x) / h.cell_size + 0.5), i_floor((z - h.min.z) / h.cell_size + 0.5))
    }
    fn pack_xz(&self, x: f32, z: f32) -> u32 {
        let (x, z) = self.cell(x, z);
        (x as u32).wrapping_mul(self.row_length).wrapping_add(z as u32)
    }
    pub fn pack_position(&self, p: Vec3) -> Position {
        let h = self.header;
        let y = i_floor(65535.0 * (p.y - h.min.y) / h.factor_y + EPS_S);
        Position { xz: self.pack_xz(p.x, p.z), y: y.clamp(0, 65535) as u16 }
    }
    pub fn valid_position(&self, p: Vec3) -> bool {
        self.valid_xz(p).is_some()
    }
    /// The number of the column of cells at a valid position, that of `pack_position`.
    #[inline]
    pub fn valid_xz(&self, p: Vec3) -> Option<u32> {
        let h = self.header;
        if p.x < h.min.x - h.cell_size * 0.5
            || p.x > h.max.x + h.cell_size * 0.5
            || p.z < h.min.z - h.cell_size * 0.5
            || p.z > h.max.z + h.cell_size * 0.5
        {
            return None;
        }
        let (x, z) = self.cell(p.x, p.z);
        let xz = (x as u32).wrapping_mul(self.row_length).wrapping_add(z as u32);
        (z < self.row_length as i32 && x < self.column_length as i32 && xz < u32::MAX).then_some(xz)
    }
    /// `inside` for a flat position, which does not ask whether the position is in the level.
    pub fn is_over(&self, id: u32, p: Vec2) -> bool {
        self.pack_xz(p.x, p.y) == self.vertex(id).xz
    }
    /// `inside`
    pub fn inside(&self, id: u32, p: Vec3) -> bool {
        self.valid_position(p) && self.pack_xz(p.x, p.z) == self.vertex(id).xz
    }

    /// `vertex_plane_y`. For a vertical plane C++ returns whatever was in memory; this returns
    /// the height of the vertex.
    pub fn plane_y(&self, v: &Vertex, x: f32, z: f32) -> f32 {
        self.floor(v).y(x, z)
    }

    /// The same for several places in one cell.
    pub(super) fn floor(&self, v: &Vertex) -> Floor {
        let middle = self.unpack_position(v.position());
        let n = decompress_normal(v.plane).normalize();
        Floor { middle, plane: Plane { n, d: -n.dot(middle) } }
    }

    /// The plane that the cell lies in.
    pub(super) fn slope(&self, id: u32) -> crate::math::Plane {
        let v = self.vertex(id);
        crate::math::Plane::from_point_unit_normal(self.unpack_position(v.position()), decompress_normal(v.plane))
    }

    pub(crate) fn contour(&self, id: u32) -> Contour {
        let v = self.vertex(id);
        let p = self.unpack_position(v.position());
        let n = decompress_normal(v.plane);
        let plane = Plane { n, d: -n.dot(p) };
        let st = self.header.cell_size / 2.0;
        [(-st, -st), (st, -st), (st, st), (-st, st)].map(|(dx, dz)| {
            // p.x - st and p.x + -st are the same number
            let mut c = Vec3::new(p.x + dx, p.y, p.z + dz);
            c.y -= plane.classify(c) / plane.n.y;
            c
        })
    }

    /// `distance(position, vertex)`: squared distance to the edge of the cell.
    pub fn distance(&self, id: u32, position: Vec3) -> f32 {
        nearest_on_contour(position, &self.contour(id)).0
    }

    // ---- which vertex is a position in ------------------------------------------------

    /// First vertex whose cell is not below `xz`: `std::lower_bound`.
    pub(super) fn lower_bound(&self, xz: u32) -> usize {
        self.vertices.partition_point(|v| v.xz < xz)
    }

    /// `vertex(position)`: the nearest of all vertices by the edges of their cells. Slow.
    pub fn nearest_of_all(&self, position: Vec3) -> u32 {
        let mut min_dist = f32::MAX;
        let mut selected = NONE;
        let mut reach = Reach::new(self, position);
        for (id, v) in self.vertices.iter().enumerate() {
            if reach.is_beyond(v.xz) {
                continue;
            }
            let best = self.distance(id as u32, position);
            if best < min_dist {
                min_dist = best;
                selected = id as u32;
                reach.set_best(best);
            }
        }
        selected
    }

    /// `vertex_id(position)`: the vertex of the position's cell, preferring the nearest one
    /// below it.
    pub fn vertex_id(&self, position: Vec3) -> u32 {
        if !self.valid_position(position) {
            (self.note)(Note::InvalidPosition, position);
            return NONE;
        }
        let xz = self.pack_xz(position.x, position.z);
        let first = self.lower_bound(xz);
        let mut best = NONE;
        let mut y = 0.0;
        for (id, v) in self.vertices.iter().enumerate().skip(first).take_while(|(_, v)| v.xz == xz) {
            let new_y = self.plane_y(v, position.x, position.z);
            let better = if best == NONE {
                true
            } else if y <= position.y {
                new_y <= position.y && position.y - new_y < position.y - y
            } else {
                new_y <= position.y || new_y - position.y < y - position.y
            };
            if better {
                y = new_y;
                best = id as u32;
            }
        }
        best
    }

    /// `vertex(current, position)`: where something that was in `current` is now.
    pub fn find_vertex(&self, current: u32, position: Vec3) -> u32 {
        if self.valid_position(position) {
            if self.valid(current) && self.inside(current, position) {
                return current;
            }
            let id = self.vertex_id(position);
            if self.valid(id) {
                if !self.valid(current) {
                    return id;
                }
                let (a, b) = (self.vertex(current), self.vertex(id));
                if (0..4).any(|i| a.link(i) == id) || (0..4).any(|i| b.link(i) == current) {
                    return id;
                }
                let y0 = self.plane_y(&a, position.x, position.z);
                let y1 = self.plane_y(&b, position.x, position.z);
                let (dist0, dist1) = (position.y - y0, position.y - y1);
                let too_far = position.y > y0
                    && if position.y > y1 { dist1 - dist0 > 1.0 } else { dist0 - dist1 > 1.0 };
                if !too_far {
                    return id;
                }
            }
        }
        if !self.valid(current) {
            return self.nearest_of_all(position);
        }
        let guess = self.guess_vertex_id(current, position);
        if guess != current {
            return guess;
        }
        // Outside the graph: the nearest of the current vertex and its neighbours
        let mut best = current;
        let mut best_sqr = position.distance_to_sqr(nearest_on_contour(position, &self.contour(current)).1);
        let v = self.vertex(current);
        for id in (0..4).map(|i| v.link(i)).filter(|&id| self.valid(id)) {
            let sqr = position.distance_to_sqr(nearest_on_contour(position, &self.contour(id)).1);
            if best_sqr > sqr {
                best_sqr = sqr;
                best = id;
            }
        }
        best
    }

    /// `guess_vertex_id`: the nearest vertex among the cells up to four away.
    fn guess_vertex_id(&self, current: u32, position: Vec3) -> u32 {
        const AROUND: u32 = 4;
        let xz = if self.valid_position(position) {
            self.pack_xz(position.x, position.z)
        } else {
            self.vertex(current).xz
        };
        let (x, z) = self.unpack_xz(xz);
        let mut result = current;
        let mut result_distance = nearest_on_contour(position, &self.contour(current)).0;
        let mut reach = Reach::new(self, position);
        reach.set_best(result_distance);
        let start = |v: u32| (v as i32).wrapping_sub(AROUND as i32).max(0) as u32;
        for i in start(x)..=self.max_x.min(x.wrapping_add(AROUND)) {
            // The cells of a row follow each other in the graph
            let row = i.wrapping_mul(self.row_length);
            let last = row.wrapping_add(self.max_z.min(z.wrapping_add(AROUND)));
            let mut next = self.lower_bound(row.wrapping_add(start(z)));
            while let Some(xz) = self.vertices.get(next).map(|v| v.xz).filter(|&xz| xz <= last) {
                let first = next;
                next += self.vertices[first..].iter().take_while(|v| v.xz == xz).count();
                if reach.is_beyond(xz) {
                    continue;
                }
                let mut best = first as u32;
                let (mut best_distance, mut best_point) = nearest_on_contour(position, &self.contour(best));
                for id in first + 1..next {
                    let (distance, point) = nearest_on_contour(position, &self.contour(id as u32));
                    if distance >= best_distance {
                        continue;
                    }
                    best_point = point;
                    best_distance = distance;
                    best = id as u32;
                }
                if (best_point.y - position.y).abs() >= 3.0 || result_distance <= best_distance {
                    continue;
                }
                result_distance = best_distance;
                result = best;
                reach.set_best(result_distance);
            }
        }
        result
    }

    /// The vertices `iterate_vertices` visits, as a range. The C++ one goes one past the last
    /// cell, and so does this.
    pub fn vertices_between(&self, min: Vec3, max: Vec3) -> (u32, u32) {
        let count = self.vertices.len();
        let first = if self.valid_position(min) { self.lower_bound(self.pack_xz(min.x, min.z)) } else { 0 };
        let last = if self.valid_position(max) {
            let xz = self.pack_xz(max.x, max.z);
            (self.vertices.partition_point(|v| v.xz <= xz) + 1).min(count)
        } else {
            count
        };
        (first as u32, last as u32)
    }

    pub fn nearby_vertices(&self, position: Vec3, radius: f32, found: &mut dyn FnMut(u32)) {
        let radius_sqr = sqr(radius);
        for (id, v) in self.vertices.iter().enumerate() {
            if distance_to_xz_sqr(self.unpack_position(v.position()), position) < radius_sqr {
                found(id as u32);
            }
        }
    }

    // ---- walking from cell to cell along the edges of their contours -------------------

    /// `choose_point`: does the way from `start` to `finish` leave through the side shared with
    /// vertex `id`, and is that further than the best so far?
    fn choose_point(&self, start: Vec3, finish: Vec3, contour: &Contour, id: u32, best: &mut Vec3, chosen: &mut u32) {
        let next = self.contour(id);
        let (v1, v2) = self.shared_segment(&next, contour);
        if crossing(start.x, start.z, finish.x, finish.z, v1.x, v1.z, v2.x, v2.z) == Crossing::None {
            return;
        }
        for i in 0..4 {
            let (p1, p2) = (next[i], next[(i + 1) % 4]);
            match crossing(start.x, start.z, finish.x, finish.z, p1.x, p1.z, p2.x, p2.z) {
                Crossing::At(x, z) => {
                    // Only x and z of this point are ever used
                    let p = Vec3::new(x, 0.0, z);
                    if distance_to_xz(finish, p) < distance_to_xz(finish, *best) + EPS_L {
                        *best = p;
                        *chosen = id;
                    }
                }
                Crossing::Equal => {
                    let (d1, d2) = (distance_to_xz(start, p1), distance_to_xz(start, p2));
                    let far = distance_to_xz(start, *best);
                    if d1 > far {
                        *best = if d1 > d2 { p1 } else { p2 };
                        *chosen = id;
                    } else if d2 > far {
                        *best = p2;
                        *chosen = id;
                    }
                }
                Crossing::None => {}
            }
        }
    }

    /// `intersect(segment, contour0, contour1)`: the side two cells have in common. When there is
    /// none, C++ leaves the segment as it was in memory; here it is all zeros.
    fn shared_segment(&self, c0: &Contour, c1: &Contour) -> (Vec3, Vec3) {
        let mut first = None;
        for &p in c0.iter().filter(|p| inside_contour(**p, c1)) {
            match first {
                None => first = Some(p),
                Some(v1) => return (v1, p),
            }
        }
        let from_c0 = first.is_some();
        for &p in c1.iter().filter(|p| inside_contour(**p, c0)) {
            match first {
                None => first = Some(p),
                Some(v1) if from_c0 && similar_xz(v1, p) => {}
                Some(v1) => return (v1, p),
            }
        }
        let note = if first.is_some() { Note::NullSegment } else { Note::NoSegment };
        (self.note)(note, Vec3::default());
        let v1 = first.unwrap_or_default();
        (v1, v1)
    }

    /// The game itself no longer uses these walks. On a way that runs exactly along the border of
    /// cells the C++ ones can go round in circles for ever; this one gives up, as if the way were
    /// blocked, once it has entered more cells than there are ways into one.
    fn walk(&self, start_id: u32, start: Vec3, finish: Vec3, kind: Walk, step: &mut dyn FnMut(u32)) -> Result<(f32, u32), f32> {
        let distance = if kind == Walk::Check {
            distance_to_xz(start, finish)
        } else {
            start.distance_to_sqr(finish).sqrt()
        };
        let mut best = start;
        let mut done = 0.0;
        let mut previous = NONE;
        let mut current = start_id;
        let mut steps_left = self.vertices.len() * 4;
        while !self.inside(current, finish) && done < distance + EPS_L {
            if steps_left == 0 {
                return Err(done);
            }
            steps_left -= 1;
            let mut chosen = NONE;
            let contour = self.contour(current);
            let v = self.vertex(current);
            for id in (0..4).map(|i| v.link(i)) {
                if self.valid(id) && previous != id {
                    self.choose_point(start, finish, &contour, id, &mut best, &mut chosen);
                }
            }
            if chosen == NONE {
                return Err(done);
            }
            if kind == (Walk::Farthest { check_access: true }) && !self.accessible(chosen) {
                return Err(done);
            }
            done = distance_to_xz(start, best);
            previous = current;
            current = chosen;
            step(current);
        }
        Ok((done, current))
    }

    /// `check_position_in_direction` with four arguments: the distance to `finish` if one can
    /// walk there straight, otherwise `max_distance`.
    pub fn straight_distance(&self, start_id: u32, start: Vec3, finish: Vec3, max_distance: f32) -> f32 {
        match self.walk(start_id, start, finish, Walk::Check, &mut |_| {}) {
            Ok((_, id))
                if self.inside(id, finish) && (self.plane_y(&self.vertex(id), finish.x, finish.z) - finish.y).abs() < 0.5 =>
            {
                distance_to_xz(start, finish)
            }
            _ => max_distance,
        }
    }

    /// `mark_nodes_in_direction`: reports every vertex entered and returns how far it got.
    pub fn mark_in_direction(&self, start_id: u32, start: Vec3, finish: Vec3, step: &mut dyn FnMut(u32)) -> f32 {
        self.walk(start_id, start, finish, Walk::Mark, step).map_or_else(|done| done, |r| r.0)
    }

    /// `farthest_vertex_in_direction`: like `mark_in_direction`, but can stop at the edge of a
    /// restricted area.
    pub fn farthest_in_direction(&self, start_id: u32, start: Vec3, finish: Vec3, check_access: bool, step: &mut dyn FnMut(u32)) -> f32 {
        self.walk(start_id, start, finish, Walk::Farthest { check_access }, step).map_or_else(|done| done, |r| r.0)
    }

    // ---- walking from cell to cell with boxes ------------------------------------------

    /// The box of a cell seen from above, as (min, max).
    fn cell_box(&self, v: &Vertex) -> (Vec2, Vec2) {
        let half = self.header.cell_size * 0.5;
        let half = Vec2 { x: half, y: half };
        let centre = self.unpack_xz_float(v.xz);
        (centre.sub(half), centre.add(half))
    }

    /// `check_position_in_direction_slow`: the vertex at `finish` if one can walk there straight.
    pub fn check_position(&self, start_id: u32, start: Vec2, finish: Vec2) -> u32 {
        if !self.valid_position(v3d(finish)) {
            (self.note)(Note::InvalidDestination, v3d(finish));
            return NONE;
        }
        let xz = self.pack_xz(finish.x, finish.y);
        self.check(start_id, start, finish, &|_, v| v.xz == xz)
    }

    /// `check_vertex_in_direction_slow`: can one walk straight to the middle of vertex `finish`?
    pub fn check_vertex(&self, start_id: u32, start: Vec2, finish: u32) -> bool {
        self.check(start_id, start, v2d(self.position(finish)), &|id, _| id == finish) != NONE
    }

    /// `check_position_in_direction` with three arguments.
    pub fn straight_to_position(&self, start_id: u32, start: Vec2, finish: Vec2) -> Option<u32> {
        if self.is_over(start_id, finish) {
            return Some(start_id);
        }
        Some(self.check_position(start_id, start, finish)).filter(|&id| self.valid(id))
    }

    /// `check_vertex_in_direction`
    pub fn straight_to_vertex(&self, start_id: u32, start: Vec2, finish: u32) -> bool {
        start_id == finish || self.check_vertex(start_id, start, finish)
    }

    fn check(&self, start_id: u32, start: Vec2, dest: Vec2, is_goal: &dyn Fn(u32, &Vertex) -> bool) -> u32 {
        let dir = dest.sub(start);
        let mut current = start_id;
        let mut previous = NONE;
        let mut best_sqr = distance_sqr(self.unpack_xz_float(self.vertex(start_id).xz), dest);
        // Between cells that are equally far from the end C++ can go round in circles for ever,
        // which would freeze the game. Nothing that ends enters this many.
        'cells: for _ in 0..=self.vertices.len() * 4 {
            let from = self.vertex(current);
            for next in (0..4).map(|i| from.link(i)) {
                if next == previous || !self.valid(next) {
                    continue;
                }
                let v = self.vertex(next);
                let (min, max) = self.cell_box(&v);
                if !pick_exact(min, max, start, dir) {
                    continue;
                }
                if is_goal(next, &v) {
                    return if self.accessible(next) { next } else { NONE };
                }
                let dist = distance_sqr(min.add(max).mul(0.5), dest);
                if dist > best_sqr {
                    continue;
                }
                if !self.accessible(next) {
                    return NONE;
                }
                best_sqr = dist;
                previous = current;
                current = next;
                continue 'cells;
            }
            break;
        }
        NONE
    }

    /// The `create_straight_path` that the detail paths use: the points where a straight way
    /// crosses from cell to cell. False if it is blocked; the points up to there are reported.
    /// Without `assign_y` the heights are 0, where C++ leaves them unset.
    pub fn straight_path(
        &self,
        start_id: u32,
        start: Vec2,
        dest: Vec2,
        assign_y: bool,
        add_first: bool,
        point: &mut dyn FnMut(PathPoint),
    ) -> bool {
        if !self.valid_position(v3d(dest)) {
            return false;
        }
        let mut add = |on: u32, p: Vec2, vertex_id: u32| {
            let y = if assign_y { self.plane_y(&self.vertex(on), p.x, p.y) } else { 0.0 };
            point(PathPoint { position: Vec3::new(p.x, y, p.y), vertex_id });
        };
        let dest_xz = self.pack_xz(dest.x, dest.y);
        if add_first {
            add(start_id, start, start_id);
        }
        if self.vertex(start_id).xz == dest_xz {
            add(start_id, dest, start_id);
            return true;
        }
        let dir = dest.sub(start);
        let mut current = start_id;
        let mut previous = start_id;
        let mut best_sqr = distance_sqr(self.unpack_xz_float(self.vertex(start_id).xz), dest);
        // As in `check`
        'cells: for _ in 0..=self.vertices.len() * 4 {
            let from = self.vertex(current);
            for i in 0..4 {
                let next = from.link(i);
                if next == previous || !self.valid(next) {
                    continue;
                }
                let v = self.vertex(next);
                let (min, max) = self.cell_box(&v);
                if !pick_exact(min, max, start, dir) {
                    continue;
                }
                let dist = distance_sqr(min.add(max).mul(0.5), dest);
                if dist > best_sqr && dest_xz != v.xz {
                    continue;
                }
                if !self.accessible(next) {
                    return false;
                }
                best_sqr = dist;
                // The side of the next cell that faces this one
                let (a, b) = match i {
                    0 => (max, Vec2 { x: max.x, y: min.y }),
                    1 => (min, Vec2 { x: max.x, y: min.y }),
                    2 => (min, Vec2 { x: min.x, y: max.y }),
                    _ => (max, Vec2 { x: min.x, y: max.y }),
                };
                let mut p = crossing_no_check(start, dest, a, b);
                p.x = clamp(p.x, std_min(a.x, b.x), std_max(a.x, b.x));
                p.y = clamp(p.y, std_min(a.y, b.y), std_max(a.y, b.y));
                add(current, p, next);
                if dest_xz == v.xz {
                    add(current, dest, next);
                    return true;
                }
                previous = current;
                current = next;
                continue 'cells;
            }
            break;
        }
        false
    }

    /// `neighbour_in_direction`: is there a free cell next to this one that way?
    pub fn neighbour_in_direction(&self, direction: Vec3, start_id: u32) -> bool {
        let mut dir = v2d(direction);
        let m = (dir.x * dir.x + dir.y * dir.y).sqrt();
        if m != 0.0 {
            dir = Vec2 { x: dir.x / m, y: dir.y / m };
        }
        let v = self.vertex(start_id);
        let start = self.unpack_xz_float(v.xz);
        let dest = dir.mul(self.header.cell_size * 4.0).add(start);
        let best_sqr = distance_sqr(start, dest);
        (0..4).map(|i| v.link(i)).filter(|&id| self.accessible(id)).any(|id| {
            let (min, max) = self.cell_box(&self.vertex(id));
            pick_exact(min, max, start, dir) && !(distance_sqr(min.add(max).mul(0.5), dest) > best_sqr)
        })
    }

    /// `assign_y_values`, one point of the path at a time: see [`Ground::y`].
    pub fn ground(&self) -> Ground<'_, 'a> {
        Ground { graph: self, vertex_id: NONE, y: 0.0, plane: Plane { n: Vec3::default(), d: 0.0 }, last: 0.0 }
    }

    // ---- cover -------------------------------------------------------------------------

    /// The four cover values of a vertex, 0 to 1.
    fn cover(&self, id: u32, high: bool) -> [f32; 4] {
        let v = self.vertex(id);
        let packed = if high { v.high } else { v.low };
        [0, 4, 8, 12].map(|shift| (packed >> shift & 15) as f32 / 15.0)
    }

    /// `high_cover_in_direction` and `low_cover_in_direction`
    pub fn cover_in_direction(&self, angle: f32, id: u32, high: bool) -> f32 {
        let [b1, b0, b3, b2] = self.cover(id, high);
        let (angle, b0, b1) = if angle < PI_DIV_2 {
            (angle, b0, b1)
        } else if angle < PI {
            (angle - PI_DIV_2, b1, b2)
        } else if angle < 3.0 * PI_DIV_2 {
            (angle - PI, b2, b3)
        } else {
            (angle - 3.0 * PI_DIV_2, b3, b0)
        };
        (b1 - b0) * angle / PI_DIV_2 + b0
    }

    /// `compute_high_square` and `compute_low_square`: how much cover there is within
    /// `angle_of_view` to both sides of `angle`.
    pub fn cover_square(&self, angle: f32, angle_of_view: f32, id: u32, high: bool) -> f32 {
        cover_square(angle, angle_of_view, self.cover(id, high))
    }

    /// `vertex_high_cover` and `vertex_low_cover`
    pub fn total_cover(&self, id: u32, high: bool) -> f32 {
        let c = self.cover(id, high);
        (0..4).fold(0.0, |sum, i| sum + square(c[i], c[(i + 1) % 4], PI_DIV_2))
    }

    /// `vertex_high_cover_angle` and `vertex_low_cover_angle`: the angle with the least cover, or
    /// with the most.
    pub fn cover_angle(&self, id: u32, step: f32, high: bool, most: bool) -> f32 {
        let cover = self.cover(id, high);
        let mut best_angle = 0.0;
        let mut best = cover_square(0.0, PI_DIV_2, cover);
        let mut angle = step;
        while angle <= PI_MUL_2 {
            let value = cover_square(angle, PI_DIV_2, cover);
            let better = if most { value > best } else { value < best };
            if better {
                best = value;
                best_angle = angle;
            }
            angle += step;
        }
        best_angle
    }
}

/// The state `assign_y_values` keeps from point to point.
pub struct Ground<'g, 'a> {
    graph: &'g LevelGraph<'a>,
    vertex_id: u32,
    y: f32,
    plane: Plane,
    last: f32,
}

impl Ground<'_, '_> {
    /// The height of the ground at (x, z) in the given vertex. On a vertical plane C++ repeats
    /// the height of the point before, and so does this.
    pub fn y(&mut self, vertex_id: u32, x: f32, z: f32) -> f32 {
        if self.vertex_id != vertex_id {
            let v = self.graph.vertex(vertex_id);
            let p = self.graph.unpack_position(v.position());
            let n = decompress_normal(v.plane).normalize();
            self.plane = Plane { n, d: -n.dot(p) };
            self.y = p.y;
            self.vertex_id = vertex_id;
        }
        self.last = self.plane.height(x, self.y, z).unwrap_or(self.last);
        self.last
    }
}

fn distance_sqr(a: Vec2, b: Vec2) -> f32 {
    sqr(a.x - b.x) + sqr(a.y - b.y)
}

/// `clamp` of `vector.h`: NaN stays NaN.
fn clamp(v: f32, low: f32, high: f32) -> f32 {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

/// `Fbox2::pick_exact`: does the line (not only the part between its ends) cross the box?
fn pick_exact(min: Vec2, max: Vec2, start: Vec2, dir: Vec2) -> bool {
    let (rvmin, rvmax) = (min.sub(start), max.sub(start));
    if dir.x.abs() != 0.0 {
        for x in [rvmin.x, rvmax.x] {
            let yt = x / dir.x * dir.y;
            if yt >= rvmin.y - EPS && yt <= rvmax.y + EPS {
                return true;
            }
        }
    }
    if dir.y.abs() != 0.0 {
        for y in [rvmin.y, rvmax.y] {
            let xt = y / dir.y * dir.x;
            if xt >= rvmin.x - EPS && xt <= rvmax.x + EPS {
                return true;
            }
        }
    }
    false
}

/// The six coefficients and four sides that `intersect` and `intersect_no_check` start with.
struct Lines {
    a1: f32,
    b1: f32,
    c1: f32,
    a2: f32,
    b2: f32,
    c2: f32,
    r1: f32,
    r2: f32,
    r3: f32,
    r4: f32,
}

impl Lines {
    #[inline(always)]
    fn new(x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32, x4: f32, y4: f32) -> Lines {
        let (a1, b1, c1) = (y2 - y1, x1 - x2, x2 * y1 - x1 * y2);
        let (a2, b2, c2) = (y4 - y3, x3 - x4, x4 * y3 - x3 * y4);
        Lines {
            a1,
            b1,
            c1,
            a2,
            b2,
            c2,
            r1: a2 * x1 + b2 * y1 + c2,
            r2: a2 * x2 + b2 * y2 + c2,
            r3: a1 * x3 + b1 * y3 + c1,
            r4: a1 * x4 + b1 * y4 + c1,
        }
    }
    fn equal(&self) -> bool {
        fis_zero(self.r1 * self.r2, EPS_S) && fis_zero(self.r3 * self.r4, EPS_S)
    }
    fn denom(&self) -> f32 {
        self.a1 * self.b2 - self.a2 * self.b1
    }
    fn at(&self, denom: f32) -> (f32, f32) {
        ((self.b1 * self.c2 - self.b2 * self.c1) / denom, (self.a2 * self.c1 - self.a1 * self.c2) / denom)
    }
}

/// `intersect` for two line segments
pub(super) fn crossing(x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32, x4: f32, y4: f32) -> Crossing {
    let l = Lines::new(x1, y1, x2, y2, x3, y3, x4, y4);
    let same_side = |a: f32, b: f32| a * b > EPS && !fis_zero(a, EPS_L) && !fis_zero(b, EPS_L);
    if same_side(l.r3, l.r4) || same_side(l.r1, l.r2) {
        return Crossing::None;
    }
    if l.equal() {
        return Crossing::Equal;
    }
    let denom = l.denom();
    if fis_zero(denom, EPS_S) {
        return Crossing::None;
    }
    let (x, y) = l.at(denom);
    Crossing::At(x, y)
}

/// `intersect_no_check`: the point where the lines cross, or `b` when they do not.
fn crossing_no_check(from: Vec2, to: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let l = Lines::new(from.x, from.y, to.x, to.y, a.x, a.y, b.x, b.y);
    let denom = l.denom();
    if l.equal() || fis_zero(denom, EPS_S) {
        return b;
    }
    let (x, y) = l.at(denom);
    Vec2 { x, y }
}

fn similar_xz(a: Vec3, b: Vec3) -> bool {
    (a.x - b.x).abs() < EPS_L && (a.z - b.z).abs() < EPS_L
}

fn inside_contour(p: Vec3, c: &Contour) -> bool {
    c[0].x - EPS_L <= p.x && c[0].z - EPS_L <= p.z && c[2].x + EPS_L >= p.x && c[2].z + EPS_L >= p.z
}

/// `nearest` for a segment: squared distance from `p` and the point.
fn nearest_on_segment(p: Vec3, a: Vec3, b: Vec3) -> (f32, Vec3) {
    let c = p.sub(a);
    let v = b.sub(a);
    let d = v.square_magnitude().sqrt();
    let v = Vec3::new(v.x / d, v.y / d, v.z / d);
    let t = v.dot(c);
    let point = if t <= 0.0 {
        a
    } else if t >= d {
        b
    } else {
        a.mad(v, t)
    };
    (p.distance_to_sqr(point), point)
}

/// `nearest` for a contour
pub(super) fn nearest_on_contour(p: Vec3, c: &Contour) -> (f32, Vec3) {
    let mut best = nearest_on_segment(p, c[0], c[1]);
    for (a, b) in [(c[1], c[2]), (c[2], c[3]), (c[3], c[0])] {
        let side = nearest_on_segment(p, a, b);
        if side.0 < best.0 {
            best = side;
        }
    }
    best
}

/// `square`: the area under the cover curve between two directions
fn square(a1: f32, b1: f32, alpha: f32) -> f32 {
    let a = 2.0 * (b1 - a1) / PI;
    let b = a1;
    alpha * alpha * alpha * a * a / 6.0 + alpha * alpha * a * b / 2.0 + alpha * b * b / 2.0
}

/// `compute_square`
fn cover_square(angle: f32, angle_of_view: f32, [b1, b0, b3, b2]: [f32; 4]) -> f32 {
    let angle = angle_normalize(angle);
    // The quarter that the angle is in, from b0 to b1, with the one before and the one after
    let (angle, b0, b1, b2, b3) = if angle < PI_DIV_2 {
        (angle, b0, b1, b2, b3)
    } else if angle < PI {
        (angle - PI_DIV_2, b1, b2, b2, b0)
    } else if angle < 3.0 * PI_DIV_2 {
        (angle - PI, b2, b3, b2, b1)
    } else {
        (angle - 3.0 * PI_DIV_2, b3, b0, b2, b2)
    };
    if angle + angle_of_view >= PI_DIV_2 {
        let after = square(b1, b2, angle_of_view + angle - PI_DIV_2);
        if angle - angle_of_view < 0.0 {
            after + square(b0, b1, PI_DIV_2) + square(b0, b3, angle_of_view - angle)
        } else {
            after + square(b1, b0, PI_DIV_2 - (angle - angle_of_view))
        }
    } else {
        let whole = square(b0, b1, angle + angle_of_view);
        if angle - angle_of_view < 0.0 {
            whole + square(b0, b3, angle_of_view - angle)
        } else {
            whole - square(b0, b1, angle - angle_of_view)
        }
    }
}

#[cfg(test)]
mod cell_tests {
    use super::Cells;

    #[test]
    fn cells_are_split_as_by_division() {
        for row_length in (1..70).chain([1023, 1024, 1025, 46_341, 65_535, 1 << 31, u32::MAX]) {
            let inverse = (u64::MAX / row_length as u64).wrapping_add(1);
            let cells = Cells { row_length, inverse };
            let near = (0..200u32).flat_map(|k| [k, u32::MAX - k, k.wrapping_mul(row_length).wrapping_sub(1), k.wrapping_mul(0x9E37_79B1)]);
            for xz in near {
                assert_eq!(cells.unpack(xz), (xz / row_length, xz % row_length), "{xz} {row_length}");
            }
        }
        assert_eq!(Cells { row_length: 0, inverse: 1 }.unpack(5), (0, 0));
    }
}

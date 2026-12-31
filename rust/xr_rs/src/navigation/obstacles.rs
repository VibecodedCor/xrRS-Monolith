//! Things that stand in the way of NPCs: `ai_obstacle` and `obstacles_query` in `src/xrGame`.

use super::level_graph::{LevelGraph, Vertex};
use crate::math::scalar::{max, min};
use crate::math::{Matrix, Plane, Vec3, EPS_L};

/// The corners of a box from -1 to 1, in the order of `local_points`.
const CORNERS: [Vec3; 8] = [
    Vec3::new(-1.0, -1.0, -1.0),
    Vec3::new(-1.0, -1.0, 1.0),
    Vec3::new(-1.0, 1.0, 1.0),
    Vec3::new(-1.0, 1.0, -1.0),
    Vec3::new(1.0, 1.0, 1.0),
    Vec3::new(1.0, 1.0, -1.0),
    Vec3::new(1.0, -1.0, 1.0),
    Vec3::new(1.0, -1.0, -1.0),
];

/// Three corners for each side of the box.
const SIDES: [[usize; 3]; 6] = [[0, 3, 5], [1, 2, 3], [6, 5, 4], [4, 2, 1], [3, 2, 4], [1, 0, 6]];

struct Solid {
    sides: [Plane; 6],
}

impl Solid {
    /// Is any of the six places from here up, 30 cm apart, inside? An NPC needs that much room.
    fn blocks(&self, place: Vec3) -> bool {
        let mut place = place;
        for _ in 0..6 {
            if !self.sides.iter().any(|side| side.classify(place) > EPS_L) {
                return true;
            }
            place.y += 0.3;
        }
        false
    }

    /// `ai_obstacle::inside`: is a corner or the middle of the cell blocked?
    fn blocks_cell(&self, graph: &LevelGraph, vertex: &Vertex) -> bool {
        let floor = graph.floor(vertex);
        let middle = floor.middle;
        let half = graph.header.cell_size * 0.5 - EPS_L;
        let corner = |x: f32, z: f32| self.blocks(Vec3::new(x, floor.y(x, z), z));
        corner(middle.x + half, middle.z + half)
            || corner(middle.x + half, middle.z - half)
            || corner(middle.x - half, middle.z + half)
            || corner(middle.x - half, middle.z - half)
            || self.blocks(middle)
    }
}

/// `compute_impl`: the cells that an object blocks, in the order of the graph. `shape` makes its box of
/// one from -1 to 1.
pub fn blocked_cells(graph: &LevelGraph, shape: &Matrix, out: &mut Vec<u32>) {
    let corners = CORNERS.map(|p| shape.transform_tiny(p));
    let mut low = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
    // `flt_min` is the smallest number above 0, so the box always reaches up to the middle of the world
    let mut high = Vec3::new(f32::MIN_POSITIVE, f32::MIN_POSITIVE, f32::MIN_POSITIVE);
    for p in corners {
        low = Vec3::new(min(low.x, p.x), min(low.y, p.y), min(low.z, p.z));
        high = Vec3::new(max(high.x, p.x), max(high.y, p.y), max(high.z, p.z));
    }
    let solid = Solid { sides: SIDES.map(|[a, b, c]| Plane::from_points(corners[a], corners[b], corners[c])) };
    let h = graph.header;
    let on_level = |p: Vec3| {
        Vec3::new(
            min(max(p.x, h.min.x), h.max.x),
            min(max(p.y, h.min.y), h.max.y),
            min(max(p.z, h.min.z), h.max.z),
        )
    };
    let cell_of = |p: Vec3| graph.unpack_xz(graph.pack_position(on_level(p)).xz);
    let ((x_min, z_min), (x_max, z_max)) = (cell_of(low), cell_of(high));
    for x in x_min..=x_max {
        let row = x.wrapping_mul(graph.row_length);
        let (first, last) = (row.wrapping_add(z_min), row.wrapping_add(z_max));
        if z_min > z_max {
            continue;
        }
        // The cells of a row follow each other in the graph
        let first = graph.lower_bound(first);
        for (at, vertex) in graph.vertices[first..].iter().enumerate() {
            if vertex.position().xz > last {
                break;
            }
            if solid.blocks_cell(graph, vertex) {
                out.push((first + at) as u32);
            }
        }
    }
}

/// `obstacles_query::merge`: `std::set_union` of two sorted lists.
fn join(a: &[u32], b: &[u32], out: &mut Vec<u32>) {
    out.clear();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (x, y) = (a[i], b[j]);
        out.push(if y < x { y } else { x });
        i += (x <= y) as usize;
        j += (y <= x) as usize;
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
}

/// `compute_area`: all cells that some objects block together, sorted.
pub fn join_all<'a>(areas: impl Iterator<Item = &'a [u32]>, out: &mut Vec<u32>) {
    out.clear();
    let mut joined = Vec::new();
    for area in areas {
        if out.is_empty() {
            out.extend_from_slice(area);
            continue;
        }
        join(out, area, &mut joined);
        std::mem::swap(out, &mut joined);
    }
}

/// `too_far_predicate`, the other way around: is any of the cells nearer than `radius` to `place`?
pub fn is_near(graph: &LevelGraph, area: &[u32], place: Vec3, radius: f32) -> bool {
    let radius_sqr = radius * radius;
    area.iter().any(|&cell| graph.position(cell).distance_to_sqr(place) < radius_sqr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_areas() {
        let areas: [&[u32]; 4] = [&[], &[3, 5, 9], &[1, 5, 6], &[9, 12]];
        let mut out = vec![7];
        join_all(areas.into_iter(), &mut out);
        assert_eq!(out, [1, 3, 5, 6, 9, 12]);
    }
}

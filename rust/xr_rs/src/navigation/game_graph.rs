//! `CGameGraph` and `CGameLevelCrossTable`, ported from `src/xrGame/game_graph_inline.h` and
//! `game_level_cross_table_inline.h`.
//!
//! The game graph covers all levels with a few thousand points that offline NPCs travel between.
//! Its vertices, edges and death points lie in the spawn file one after the other, and the
//! vertices say where in that block their edges are. A cross table tells for each cell of one
//! level which point of the game graph is nearest.

use super::Mask;
use crate::cdb::Vec3;

/// `GameGraph::CVertex`, 42 bytes.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub level_point: Vec3,
    pub game_point: Vec3,
    /// Level in the low 8 bits, vertex of that level's graph above.
    level_and_vertex: u32,
    pub terrain: [u8; 4],
    edge_offset: u32,
    death_point_offset: u32,
    edge_count: u8,
    death_point_count: u8,
}

/// `GameGraph::CEdge`, 6 bytes.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edge {
    pub vertex_id: u16,
    pub distance: f32,
}

/// Bytes of `GameGraph::CLevelPoint`.
pub const DEATH_POINT_SIZE: usize = 20;

impl Vertex {
    pub fn level_id(&self) -> u8 {
        self.level_and_vertex as u8
    }
    pub fn level_vertex_id(&self) -> u32 {
        self.level_and_vertex >> 8
    }
    pub fn edge_count(&self) -> u32 {
        self.edge_count as u32
    }
    pub(super) fn set_level_id(&mut self, level: u8) {
        self.level_and_vertex = (self.level_and_vertex & !0xff) | level as u32;
    }
    /// Says where in the block the edges and death points of this vertex are.
    pub(super) fn set_lists(&mut self, edges_at: u32, edges: u8, death_points_at: u32, death_points: u8) {
        self.edge_offset = edges_at;
        self.edge_count = edges;
        self.death_point_offset = death_points_at;
        self.death_point_count = death_points;
    }
    pub(super) fn as_bytes(&self) -> &[u8] {
        // SAFETY: a packed struct of numbers has no gaps.
        unsafe { std::slice::from_raw_parts((self as *const Vertex).cast(), size_of::<Vertex>()) }
    }
}

static NO_VERTEX: Vertex = Vertex {
    level_point: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
    game_point: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
    level_and_vertex: 0,
    terrain: [0; 4],
    edge_offset: 0,
    death_point_offset: 0,
    edge_count: 0,
    death_point_count: 0,
};

#[derive(Clone, Copy)]
pub struct GameGraph<'a> {
    /// Vertices, edges and death points.
    block: &'a [u8],
    count: u32,
    pub enabled: Mask<'a>,
}

impl<'a> GameGraph<'a> {
    /// Where there is no graph.
    pub const NOTHING: Self = GameGraph { block: &[], count: 0, enabled: Mask { words: &[] } };

    /// None if the block is shorter than its vertices.
    pub fn new(block: &'a [u8], count: u32, enabled: Mask<'a>) -> Option<Self> {
        (block.len() >= count as usize * size_of::<Vertex>()).then_some(GameGraph { block, count, enabled })
    }

    pub fn vertices(&self) -> &'a [Vertex] {
        // SAFETY: `new` checked the length; `Vertex` is plain numbers without alignment.
        unsafe { std::slice::from_raw_parts(self.block.as_ptr().cast(), self.count as usize) }
    }

    /// An empty vertex for a number that is out of range, where C++ reads past the end.
    pub fn vertex(&self, id: u32) -> &'a Vertex {
        self.vertices().get(id as usize).unwrap_or_else(|| {
            super::note_outside();
            &NO_VERTEX
        })
    }

    pub fn accessible(&self, id: u32) -> bool {
        id < self.count && self.enabled.get(id)
    }

    /// The edges of a vertex; none if the file says they are outside the block.
    pub fn edges(&self, v: &Vertex) -> &'a [Edge] {
        let count = v.edge_count as usize;
        let from = v.edge_offset as usize;
        match self.block.get(from..from + count * size_of::<Edge>()) {
            // SAFETY: as in `vertices`, and `get` checked the range.
            Some(bytes) => unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast(), count) },
            None => &[],
        }
    }

    /// The death points of a vertex, as they are.
    pub fn death_points(&self, v: &Vertex) -> &'a [[u8; DEATH_POINT_SIZE]] {
        let count = v.death_point_count as usize;
        let from = v.death_point_offset as usize;
        match self.block.get(from..from + count * DEATH_POINT_SIZE) {
            // SAFETY: arrays of bytes, and `get` checked the range.
            Some(bytes) => unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast(), count) },
            None => &[],
        }
    }

    /// `distance` between two neighbours; None if they are not (C++ stops the game).
    pub fn distance(&self, from: u32, to: u32) -> Option<f32> {
        self.edges(self.vertex(from)).iter().find(|e| e.vertex_id as u32 == to).map(|e| e.distance)
    }

    /// `nearest_vertex`: the vertex of a level nearest to a point of that level, and how far it is.
    pub fn nearest(&self, level_id: u8, point: Vec3) -> Option<(u32, f32)> {
        let mut best = None;
        let mut distance = f32::MAX;
        for (id, v) in self.vertices().iter().enumerate().filter(|(_, v)| v.level_id() == level_id) {
            let current = { v.level_point }.distance_to_sqr(point).sqrt();
            // Not `current < distance`: C++ takes NaN
            if current >= distance {
                continue;
            }
            distance = current;
            best = Some(id as u32);
        }
        best.map(|id| (id, distance))
    }

    /// The first vertex of a level, which `set_current_level` remembers.
    pub fn first_of_level(&self, level_id: u32) -> Option<u32> {
        self.vertices().iter().position(|v| v.level_id() as u32 == level_id).map(|id| id as u32)
    }
}

/// `mask`: does a terrain mask fit a vertex? 255 fits everything.
pub fn terrain_fits(mask: [u8; 4], terrain: [u8; 4]) -> bool {
    mask.iter().zip(terrain).all(|(&m, t)| m == t || m == 255)
}

/// `CGameLevelCrossTable::CHeader`, 44 bytes.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrossHeader {
    pub version: u32,
    pub level_vertex_count: u32,
    pub game_vertex_count: u32,
    pub level_guid: [u64; 2],
    pub game_guid: [u64; 2],
}

/// `CGameLevelCrossTable::CCell`, 6 bytes: the nearest game vertex and the way to it.
pub type CrossCell = Edge;

/// Finds the table of the `index`th level in the block of all tables, each led by its size:
/// the walk in `set_current_level`. None if the block ends first.
pub fn cross_table(tables: &[u8], index: usize) -> Option<(CrossHeader, &[CrossCell])> {
    let mut rest = tables;
    for _ in 0..index {
        rest = rest.get(size_at(rest)?..)?;
    }
    let table = rest.get(4..size_at(rest)?)?;
    let cells = table.get(size_of::<CrossHeader>()..)?;
    // SAFETY: the line above shows the table is long enough; the header is plain numbers.
    let header: CrossHeader = unsafe { table.as_ptr().cast::<CrossHeader>().read_unaligned() };
    let count = header.level_vertex_count as usize;
    if cells.len() < count.checked_mul(size_of::<CrossCell>())? {
        return None;
    }
    // SAFETY: the length was just checked; cells are plain numbers without alignment.
    Some((header, unsafe { std::slice::from_raw_parts(cells.as_ptr().cast(), count) }))
}

fn size_at(block: &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(block.get(..4)?.try_into().ok()?) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(size_of::<Vertex>(), 42);
        assert_eq!(size_of::<Edge>(), 6);
        assert_eq!(size_of::<CrossHeader>(), 44);
    }

    #[test]
    fn damaged_tables_are_refused() {
        assert!(cross_table(&[], 0).is_none());
        assert!(cross_table(&[200, 0, 0, 0], 1).is_none());
        let mut table = vec![0u8; 54];
        table[0] = 54;
        table[8] = 1;
        assert_eq!(cross_table(&table, 0).unwrap().1.len(), 1);
        table[8] = 2;
        assert!(cross_table(&table, 0).is_none());
    }

    #[test]
    fn damaged_edges_are_ignored() {
        let v = Vertex { edge_offset: 40, edge_count: 1, ..Default::default() };
        // SAFETY: a packed struct of numbers as bytes.
        let block = unsafe { std::slice::from_raw_parts((&v as *const Vertex).cast::<u8>(), 42) };
        let g = GameGraph::new(block, 1, Mask::new(&[1])).unwrap();
        assert!(g.edges(g.vertex(0)).is_empty());
        assert!(GameGraph::new(block, 2, Mask::new(&[3])).is_none());
    }
}

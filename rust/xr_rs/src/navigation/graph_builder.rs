//! `CGameGraphBuilder`: a copy of the game graph that spawn packs and overlays change before a new
//! game: they add levels, replace them, and add or cut links. Ported from
//! `src/xrGame/game_graph_builder.cpp`. The names of the levels and their place in the header stay in
//! C++; here are the vertices, edges, death points and the cells of the cross tables.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::game_graph::{CrossCell, Edge, GameGraph, Vertex, DEATH_POINT_SIZE};
use super::note_outside;
use crate::math::Vec3;

/// In a list of new vertex ids: this vertex of the pack was not taken over.
pub const NOT_TAKEN: u32 = u32::MAX;
/// The ids have 16 bits, and the last one means "none".
const MOST_VERTICES: usize = 0xffff;
/// The number of edges of a vertex has 8 bits.
const MOST_EDGES: usize = 255;

type DeathPoint = [u8; DEATH_POINT_SIZE];

#[derive(Clone, Default)]
struct Node {
    data: Vertex,
    edges: Vec<Edge>,
    points: Vec<DeathPoint>,
}

impl Node {
    fn level(&self) -> u8 {
        self.data.level_id()
    }
    fn game_point(&self) -> Vec3 {
        self.data.game_point
    }
    /// Copies a vertex of a pack to a level that lies at `offset`.
    fn take(&mut self, pack: &GameGraph, id: u32, level: u8, offset: Vec3) {
        self.data = *pack.vertex(id);
        self.data.set_level_id(level);
        self.data.game_point = { self.data.level_point }.add(offset);
        self.points = pack.death_points(pack.vertex(id)).to_vec();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// The pack has no vertices for the level.
    Empty,
    /// There would be too many vertices.
    Full,
}

/// What `substitute` did with the vertices of the level.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Substituted {
    pub reused: u32,
    pub added: u32,
    pub placeholders: u32,
}

/// What `append_edges` did with the edges of a pack.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Appended {
    pub added: u32,
    pub no_level: u32,
    pub unresolved: u32,
}

/// Which level of this graph a level of the pack is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LevelHere {
    Is(u8),
    /// It is not in this graph.
    NotInstalled,
    /// Not even the pack knows it.
    Unknown,
}

pub struct Builder {
    nodes: Vec<Node>,
}

impl Builder {
    pub fn new(base: &GameGraph) -> Builder {
        let copy = |v: &Vertex| Node { data: *v, edges: base.edges(v).to_vec(), points: base.death_points(v).to_vec() };
        Builder { nodes: base.vertices().iter().map(copy).collect() }
    }

    /// Vertices, edges and death points.
    pub fn counts(&self) -> [u32; 3] {
        let sum = |count: fn(&Node) -> usize| self.nodes.iter().map(count).sum::<usize>() as u32;
        [self.nodes.len() as u32, sum(|n| n.edges.len()), sum(|n| n.points.len())]
    }

    pub fn game_point(&self, id: u32) -> Vec3 {
        self.nodes.get(id as usize).map_or(Vec3::ZERO, Node::game_point)
    }

    /// The level of each vertex, to be read while edges change.
    fn levels(&self) -> impl Fn(u16) -> Option<u8> {
        let levels: Vec<u8> = self.nodes.iter().map(Node::level).collect();
        move |id| {
            let level = levels.get(id as usize).copied();
            if level.is_none() {
                // An edge that leads nowhere: C++ reads past the list
                note_outside();
            }
            level
        }
    }

    /// `find_vertex`: the vertex of a level nearest to a place there, and how far it is.
    pub fn find(&self, level: u8, point: Vec3) -> Option<(u32, f32)> {
        let mut best = None;
        let mut distance = f32::MAX;
        for (id, node) in self.nodes.iter().enumerate().filter(|(_, n)| n.level() == level) {
            let current = { node.data.level_point }.distance_to(point);
            if current >= distance {
                continue;
            }
            distance = current;
            best = Some(id as u32);
        }
        best.map(|id| (id, distance))
    }

    pub fn has_edge(&self, from: u32, to: u32) -> bool {
        self.nodes[from as usize].edges.iter().any(|e| e.vertex_id as u32 == to)
    }

    /// False if the vertex has as many edges as it can have.
    pub fn add_edge(&mut self, from: u32, to: u32, distance: f32) -> bool {
        let edges = &mut self.nodes[from as usize].edges;
        let room = edges.len() < MOST_EDGES;
        if room {
            edges.push(Edge { vertex_id: to as u16, distance });
        }
        room
    }

    /// Removes the edges for which `cut(level of the start, end)` holds and counts them.
    fn cut(&mut self, mut cut: impl FnMut(u8, u16) -> bool) -> u32 {
        let mut removed = 0;
        for node in &mut self.nodes {
            let (level, before) = (node.level(), node.edges.len());
            node.edges.retain(|e| !cut(level, e.vertex_id));
            removed += before - node.edges.len();
        }
        removed as u32
    }

    pub fn remove_edge(&mut self, from: u32, to: u32) -> u32 {
        let edges = &mut self.nodes[from as usize].edges;
        let before = edges.len();
        edges.retain(|e| e.vertex_id as u32 != to);
        (before - edges.len()) as u32
    }

    /// `remove_level_edges`: cuts all edges between two levels, or inside one if they are the same.
    pub fn remove_level_edges(&mut self, a: u8, b: u8) -> u32 {
        let level_of = self.levels();
        self.cut(|from, to| {
            let other = if from == a { b } else { a };
            (from == a || from == b) && level_of(to) == Some(other)
        })
    }

    /// `isolate_level`: cuts all edges between a level and the others.
    pub fn isolate_level(&mut self, level: u8) -> u32 {
        let level_of = self.levels();
        self.cut(|from, to| level_of(to).is_some_and(|to| (from == level) != (to == level)))
    }

    /// `set_level_offset`: moves a level on the global map. Returns how many edges have a new length.
    pub fn move_level(&mut self, level: u8, by: Vec3) -> u32 {
        for node in self.nodes.iter_mut().filter(|n| n.level() == level) {
            node.data.game_point = node.game_point().add(by);
        }
        self.reweight(level)
    }

    /// `reweight_cross_edges`: edges between a level and the others are as long as the way on the
    /// global map.
    fn reweight(&mut self, level: u8) -> u32 {
        let places: Vec<(u8, Vec3)> = self.nodes.iter().map(|n| (n.level(), n.game_point())).collect();
        let mut count = 0;
        for (node, &(from, place)) in self.nodes.iter_mut().zip(&places) {
            for edge in &mut node.edges {
                let Some(&(to, target)) = places.get(edge.vertex_id as usize) else {
                    note_outside();
                    continue;
                };
                if (from == level) != (to == level) {
                    edge.distance = place.distance_to(target);
                    count += 1;
                }
            }
        }
        count
    }

    /// `append_level`: adds the vertices of a level of a pack as level `level`. `ids` gets their new
    /// ids; if there is no room, those of the level are taken back.
    pub fn append(&mut self, pack: &GameGraph, pack_level: u8, level: u8, offset: Vec3, ids: &mut [u32]) -> Result<u32, Refused> {
        let before = self.nodes.len();
        let theirs = || (0..).zip(pack.vertices()).filter(|(_, v)| v.level_id() == pack_level).map(|(id, _)| id);
        for id in theirs() {
            if self.nodes.len() >= MOST_VERTICES {
                self.nodes.truncate(before);
                theirs().for_each(|id: u32| ids[id as usize] = NOT_TAKEN);
                return Err(Refused::Full);
            }
            ids[id as usize] = self.nodes.len() as u32;
            let mut node = Node::default();
            node.take(pack, id, level, offset);
            self.nodes.push(node);
        }
        match (self.nodes.len() - before) as u32 {
            0 => Err(Refused::Empty),
            count => Ok(count),
        }
    }

    /// `substitute_level`: puts the vertices of a pack in the place of those of a level. Edges to
    /// other levels stay. If the pack has fewer vertices, the rest stands in for the first one.
    pub fn substitute(
        &mut self,
        pack: &GameGraph,
        pack_level: u8,
        level: u8,
        offset: Vec3,
        ids: &mut [u32],
    ) -> Result<Substituted, Refused> {
        let ours: Vec<u32> = (0..).zip(&self.nodes).filter(|(_, n)| n.level() == level).map(|(id, _)| id).collect();
        let theirs: Vec<u32> =
            (0..).zip(pack.vertices()).filter(|(_, v)| v.level_id() == pack_level).map(|(id, _)| id).collect();
        if theirs.is_empty() {
            return Err(Refused::Empty);
        }
        let shared = ours.len().min(theirs.len());
        if self.nodes.len() + (theirs.len() - shared) > MOST_VERTICES {
            return Err(Refused::Full);
        }

        for (k, &id) in theirs.iter().enumerate() {
            let place = ours.get(k).copied().unwrap_or(self.nodes.len() as u32);
            if k >= shared {
                self.nodes.push(Node::default());
            }
            ids[id as usize] = place;
            self.nodes[place as usize].take(pack, id, level, offset);
        }

        // Inside the level the edges of the pack count
        let level_of = self.levels();
        for &id in &ours {
            self.nodes[id as usize].edges.retain(|e| level_of(e.vertex_id) != Some(level));
        }
        for &id in &theirs {
            for edge in pack.edges(pack.vertex(id)) {
                let to = edge.vertex_id as u32;
                if pack.vertex(to).level_id() != pack_level {
                    continue;
                }
                if let Some(&new) = ids.get(to as usize) {
                    // One too many is left out without a word
                    self.add_edge(ids[id as usize], new, edge.distance);
                }
            }
        }

        for &id in &ours[shared..] {
            let Node { data, points, .. } = self.nodes[ours[0] as usize].clone();
            let node = &mut self.nodes[id as usize];
            (node.data, node.points) = (data, points);
            self.add_edge(id, ours[0], 0.0);
        }
        self.reweight(level);
        Ok(Substituted {
            reused: shared as u32,
            added: (theirs.len() - shared) as u32,
            placeholders: (ours.len() - shared) as u32,
        })
    }

    /// `append_edges`: adds the edges of a pack that touch a vertex taken over. If only one end was,
    /// the other is the nearest vertex of the same level here, up to `tolerance` away.
    pub fn append_edges(&mut self, pack: &GameGraph, ids: &[u32], levels: &dyn Fn(u8) -> LevelHere, tolerance: f32) -> Appended {
        let mut result = Appended::default();
        for (id, vertex) in (0..).zip(pack.vertices()) {
            for edge in pack.edges(vertex) {
                let end = edge.vertex_id as u32;
                let Some(&to) = ids.get(end as usize) else {
                    result.unresolved += 1;
                    continue;
                };
                let from = ids[id as usize];
                if from == NOT_TAKEN && to == NOT_TAKEN {
                    continue;
                }
                let (mut a, mut b) = (from, to);
                if from == NOT_TAKEN || to == NOT_TAKEN {
                    let foreign = pack.vertex(if from == NOT_TAKEN { id } else { end });
                    let level = match levels(foreign.level_id()) {
                        LevelHere::Is(level) => level,
                        LevelHere::NotInstalled => {
                            result.no_level += 1;
                            continue;
                        }
                        LevelHere::Unknown => {
                            result.unresolved += 1;
                            continue;
                        }
                    };
                    let found = self.find(level, foreign.level_point).filter(|&(_, distance)| distance <= tolerance);
                    let Some((nearest, _)) = found else {
                        result.unresolved += 1;
                        continue;
                    };
                    if from == NOT_TAKEN {
                        a = nearest;
                    } else {
                        b = nearest;
                    }
                }
                if self.has_edge(a, b) {
                    continue;
                }
                if self.add_edge(a, b, edge.distance) {
                    result.added += 1;
                } else {
                    result.unresolved += 1;
                }
            }
        }
        result
    }

    /// The first part of `build`: writes vertices, edges and death points one after the other, as
    /// they lie in a spawn file. False if `out` does not have their size.
    pub fn write(&self, out: &mut [u8]) -> bool {
        let [vertices, edges, points] = self.counts();
        let edges_from = vertices as usize * size_of::<Vertex>();
        let points_from = edges_from + edges as usize * size_of::<Edge>();
        if out.len() != points_from + points as usize * DEATH_POINT_SIZE {
            return false;
        }
        let (mut at, mut edge_at, mut point_at) = (0, edges_from, points_from);
        let mut put = |at: &mut usize, bytes: &[u8]| {
            out[*at..*at + bytes.len()].copy_from_slice(bytes);
            *at += bytes.len();
        };
        for node in &self.nodes {
            let mut vertex = node.data;
            vertex.set_lists(edge_at as u32, node.edges.len() as u8, point_at as u32, node.points.len() as u8);
            put(&mut at, vertex.as_bytes());
            for edge in &node.edges {
                put(&mut edge_at, &edge.vertex_id.to_le_bytes());
                put(&mut edge_at, &edge.distance.to_le_bytes());
            }
            for point in &node.points {
                put(&mut point_at, point);
            }
        }
        true
    }
}

/// From `validate_cross_table`: the first cell that belongs to a vertex of another level.
pub fn foreign_cell(cells: &[CrossCell], pack: &GameGraph, level: u8) -> Option<u32> {
    let vertices = pack.vertices();
    let is_ours = |c: &CrossCell| vertices.get(c.vertex_id as usize).is_some_and(|v| v.level_id() == level);
    cells.iter().position(|c| !is_ours(c)).map(|i| i as u32)
}

/// From `build`: gives the cells of a pack's cross table the new ids of the vertices.
pub fn renumber_cells(cells: &mut [CrossCell], ids: &[u32]) {
    for cell in cells {
        cell.vertex_id = ids.get(cell.vertex_id as usize).copied().unwrap_or(NOT_TAKEN) as u16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::Mask;

    /// Two levels of two vertices each, linked in a row.
    fn block() -> Vec<u8> {
        let mut nodes = vec![Node::default(); 4];
        for (i, node) in nodes.iter_mut().enumerate() {
            node.data.set_level_id(1 + i as u8 / 2);
            node.data.level_point = Vec3::new(i as f32, 0.0, 0.0);
            node.data.game_point = Vec3::new(10.0 * i as f32, 0.0, 0.0);
            node.points = vec![[i as u8; DEATH_POINT_SIZE]; i % 2];
            for to in [i.wrapping_sub(1), i + 1] {
                if to < 4 {
                    node.edges.push(Edge { vertex_id: to as u16, distance: 10.0 });
                }
            }
        }
        let builder = Builder { nodes };
        let [v, e, p] = builder.counts().map(|n| n as usize);
        assert_eq!([v, e, p], [4, 6, 2]);
        let mut out = vec![0; v * 42 + e * 6 + p * 20];
        assert!(builder.write(&mut out));
        out
    }
    fn graph(block: &[u8]) -> GameGraph<'_> {
        GameGraph::new(block, 4, Mask::new(&[15])).unwrap()
    }

    #[test]
    fn written_as_read() {
        let block = block();
        let builder = Builder::new(&graph(&block));
        let mut again = vec![0; block.len()];
        assert!(builder.write(&mut again));
        assert_eq!(block, again);
        assert!(!builder.write(&mut again[1..]));
    }

    #[test]
    fn levels_are_cut_moved_and_added() {
        let block = block();
        let pack = graph(&block);
        let mut builder = Builder::new(&pack);
        assert_eq!(builder.move_level(2, Vec3::new(5.0, 0.0, 0.0)), 2);
        assert_eq!({ builder.nodes[1].edges[1].distance }, 15.0);
        assert_eq!(builder.isolate_level(2), 2);
        let mut ids = vec![NOT_TAKEN; 4];
        assert_eq!(builder.append(&pack, 2, 7, Vec3::ZERO, &mut ids), Ok(2));
        assert_eq!(ids, [NOT_TAKEN, NOT_TAKEN, 4, 5]);
        assert_eq!(builder.append(&pack, 9, 8, Vec3::ZERO, &mut ids), Err(Refused::Empty));
        let here = |level| if level == 1 { LevelHere::Is(1) } else { LevelHere::Unknown };
        let edges = builder.append_edges(&pack, &ids, &here, 0.5);
        assert_eq!(edges, Appended { added: 4, no_level: 0, unresolved: 0 });
        assert!(builder.has_edge(1, 4) && builder.has_edge(4, 1) && builder.has_edge(4, 5));
    }
}

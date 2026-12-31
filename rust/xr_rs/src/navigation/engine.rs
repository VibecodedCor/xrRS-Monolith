//! `CGraphEngine` and the path managers it uses, ported from `src/xrGame`: `graph_engine_inline.h`
//! and the `path_manager_*_inline.h` files.

use super::game_graph::{terrain_fits, Edge, GameGraph};
use super::level_graph::{distance_to_xz_sqr, Cells, LevelGraph, Vertex, NONE};
use super::search::{NewestFirst, Problem, Search};
use crate::cdb::Vec3;
use crate::net_packet::i_floor;

/// `SBaseParameters`: when to give up.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_range: f32,
    pub max_iterations: u32,
    pub max_visited: u32,
}

/// What to look for on a level.
#[derive(Clone, Copy, Debug)]
pub enum LevelQuery {
    /// `CBaseParameters`: a way to this vertex.
    Path(u32),
    /// `CFlooder`: every vertex within range of the start, in the order they are reached.
    Flood,
    /// `CNearestVertexParameters`: the reachable vertex within range nearest to a point.
    Nearest(Vec3),
}

/// What to look for on the game graph.
#[derive(Clone, Copy, Debug)]
pub enum GameQuery<'a> {
    /// `CBaseParameters`: a way to this vertex.
    Path(u32),
    /// `CGameLevelParams`: a way to the nearest vertex of a level.
    Level(u32),
    /// `CGameVertexParams`: a way to this vertex over the kinds of terrain listed.
    Terrain(u32, &'a [[u8; 4]]),
}

/// `CGraphEngine`, the part that searches the level graph and the game graph.
pub struct Engine {
    search: Search<f32, NewestFirst>,
    around: Around,
    visited: u32,
    /// The vertices the last search found.
    pub path: Vec<u32>,
}

impl Engine {
    pub fn new(max_vertex_count: u32) -> Self {
        Engine { search: Search::new(NewestFirst::default(), max_vertex_count), around: Around::default(), visited: 0, path: Vec::new() }
    }

    /// How many vertices the last search looked at.
    pub fn visited(&self) -> u32 {
        self.visited
    }

    /// Searches the level graph from `start`. Returns what C++ returns: true only if a way was
    /// found, so never for `Flood` and `Nearest`, which leave their answer in `path` all the same.
    pub fn search_level(&mut self, graph: &LevelGraph, start: u32, query: LevelQuery, limits: Limits) -> bool {
        self.path.clear();
        let goal = if let LevelQuery::Path(goal) = query { goal } else { start };
        if !graph.valid(start) || !graph.valid(goal) {
            super::note_outside();
            return false;
        }
        let mut found = None;
        match query {
            LevelQuery::Path(goal) => {
                let cells = graph.cells();
                let goal_xz = cells.unpack(graph.vertex(goal).position().xz);
                let mut way = LevelPath { graph, cells, start, goal, goal_xz, best: Vertex::default(), estimate: 0.0, limits };
                way.estimate = way.from(graph.vertex(start).position().xz);
                found = self.search.find(&mut way);
                self.visited = self.search.visited();
            }
            LevelQuery::Flood => {
                let path = &mut self.path;
                self.visited = self.around.visit(graph, start, limits, |id, _| path.push(id));
            }
            LevelQuery::Nearest(target) => {
                let mut best = f32::MAX;
                let path = &mut self.path;
                self.visited = self.around.visit(graph, start, limits, |id, v| {
                    let distance = distance_to_xz_sqr(target, graph.unpack_position(v.position()));
                    if distance < best {
                        best = distance;
                        path.clear();
                        path.push(id);
                    }
                });
            }
        }
        if let Some(goal) = found {
            self.search.path(goal, &mut self.path);
        }
        found.is_some()
    }

    /// Searches the game graph from `start`. The goal is the last vertex of `path`.
    pub fn search_game(&mut self, graph: &GameGraph, start: u32, query: GameQuery) -> bool {
        self.path.clear();
        let count = graph.vertices().len() as u32;
        if start >= count {
            super::note_outside();
            return false;
        }
        let (goal, level, terrain) = match query {
            GameQuery::Path(goal) => (goal, None, None),
            GameQuery::Level(level) => (NONE, Some(level), None),
            // Where the start itself may not be entered, the terrain does not matter
            GameQuery::Terrain(goal, masks) => (goal, None, Some(masks).filter(|m| may_enter(graph, start, Some(m)))),
        };
        if level.is_none() && goal >= count {
            super::note_outside();
            return false;
        }
        let found = self.search.find(&mut GamePath {
            graph,
            start,
            goal,
            goal_point: if level.is_none() { graph.vertex(goal).game_point } else { Vec3::default() },
            level,
            terrain,
            edges: &[],
        });
        self.visited = self.search.visited();
        if let Some(goal) = found {
            self.search.path(goal, &mut self.path);
        }
        found.is_some()
    }
}

/// `CPathManager` for the level graph with `CBaseParameters`
struct LevelPath<'g, 'a> {
    graph: &'g LevelGraph<'a>,
    cells: Cells,
    start: u32,
    goal: u32,
    goal_xz: (u32, u32),
    /// The vertex whose neighbours are looked at
    best: Vertex,
    /// `from` it, or from the start at the beginning
    estimate: f32,
    limits: Limits,
}

impl LevelPath<'_, '_> {
    /// The estimate from this cell to the goal
    #[inline(always)]
    fn from(&self, xz: u32) -> f32 {
        let ((x1, z1), (x3, z3)) = (self.cells.unpack(xz), self.goal_xz);
        let cells = x3.abs_diff(x1).wrapping_add(z3.abs_diff(z1)) as i32;
        2.0 * self.graph.header.cell_size * cells as f32
    }
}

impl Problem<f32> for LevelPath<'_, '_> {
    fn start(&mut self) -> u32 {
        self.start
    }
    /// Does not look at `id`: C++ measures from the vertex the search came from, so all its new
    /// neighbours get the same estimate. NPC routes depend on that.
    fn estimate(&self, _id: u32) -> f32 {
        self.estimate
    }
    fn is_goal(&mut self, id: u32) -> bool {
        if id == self.goal {
            return true;
        }
        self.best = self.graph.vertex(id);
        self.estimate = self.from(self.best.position().xz);
        false
    }
    fn is_limit_reached(&self, iteration: u32, visited: u32, best: f32) -> bool {
        let l = &self.limits;
        best >= l.max_range || iteration >= l.max_iterations || visited >= l.max_visited
    }
    fn neighbours(&self) -> u32 {
        4
    }
    fn neighbour(&mut self, i: u32) -> Option<u32> {
        Some(self.best.link(i))
    }
    fn may_enter(&self, id: u32) -> bool {
        self.graph.accessible(id)
    }
    fn cost(&self, _i: u32) -> f32 {
        self.graph.header.cell_size
    }
}

/// The searches with `CFlooder` and with `CNearestVertexParameters`: they visit everything around
/// the start and never have a goal.
///
/// Every step costs the same and nothing is estimated, so all vertices that are `n` steps away have
/// the same `f`. The general search would take them all, the one met last first, before any that is
/// `n + 1` steps away. That needs no queue, only the list of vertices in the order they are met.
#[derive(Default)]
struct Around {
    met: Vec<u32>,
    /// One bit for each vertex: is it in `met`? All 0 between searches.
    is_met: Vec<u64>,
}

impl Around {
    /// Returns how many vertices the search has met.
    fn visit(&mut self, graph: &LevelGraph, start: u32, limits: Limits, mut visit: impl FnMut(u32, &Vertex)) -> u32 {
        let cell = graph.header.cell_size;
        let max_cells_sqr = i_floor(limits.max_range * limits.max_range / (cell * cell) + 0.5) as u32;
        let cells = graph.cells();
        let start_xz = cells.unpack(graph.vertex(start).position().xz);
        let may_enter = |id: u32| {
            if !graph.accessible(id) {
                return false;
            }
            let (x, z) = cells.unpack(graph.vertex(id).position().xz);
            let sqr = |d: u32| d.wrapping_mul(d);
            sqr(start_xz.0.wrapping_sub(x)).wrapping_add(sqr(start_xz.1.wrapping_sub(z))) <= max_cells_sqr
        };

        let words = graph.vertices.len().div_ceil(64);
        if self.is_met.len() < words {
            self.is_met.resize(words, 0);
        }
        let (met, is_met) = (&mut self.met, &mut self.is_met[..]);
        met.clear();
        met.push(start);
        is_met[start as usize / 64] |= 1 << (start % 64);
        let mut iteration = 0;
        let mut step = 0..1;
        'search: while !step.is_empty() {
            for at in step.clone().rev() {
                if iteration >= limits.max_iterations || met.len() as u32 >= limits.max_visited {
                    break 'search;
                }
                iteration += 1;
                let id = met[at];
                let vertex = &graph.vertices[id as usize];
                visit(id, vertex);
                for i in 0..4 {
                    let id = vertex.link(i);
                    // A link that leads nowhere has no word
                    let Some(word) = is_met.get_mut(id as usize / 64) else { continue };
                    let bit = 1 << (id % 64);
                    if *word & bit == 0 && may_enter(id) {
                        *word |= bit;
                        met.push(id);
                    }
                }
            }
            step = step.end..met.len();
        }
        for &id in met.iter() {
            is_met[id as usize / 64] = 0;
        }
        met.len() as u32
    }
}

/// `CPathManager` for the game graph with all three kinds of parameters
struct GamePath<'g, 'a> {
    graph: &'g GameGraph<'a>,
    start: u32,
    goal: u32,
    goal_point: Vec3,
    /// Set if any vertex of this level will do.
    level: Option<u32>,
    terrain: Option<&'g [[u8; 4]]>,
    /// The ways out of the vertex whose neighbours are looked at.
    edges: &'g [Edge],
}

fn may_enter(graph: &GameGraph, id: u32, terrain: Option<&[[u8; 4]]>) -> bool {
    graph.accessible(id)
        && terrain.is_none_or(|masks| {
            let kind = graph.vertex(id).terrain;
            masks.iter().any(|&m| terrain_fits(m, kind))
        })
}

impl Problem<f32> for GamePath<'_, '_> {
    fn start(&mut self) -> u32 {
        self.start
    }
    fn estimate(&self, id: u32) -> f32 {
        if self.level.is_some() {
            return 0.0;
        }
        self.goal_point.distance_to_sqr(self.graph.vertex(id).game_point).sqrt()
    }
    fn is_goal(&mut self, id: u32) -> bool {
        let best = self.graph.vertex(id);
        self.edges = self.graph.edges(best);
        match self.level {
            Some(level) => best.level_id() as u32 == level,
            None => id == self.goal,
        }
    }
    fn is_limit_reached(&self, _iteration: u32, _visited: u32, _best: f32) -> bool {
        false
    }
    fn neighbours(&self) -> u32 {
        self.edges.len() as u32
    }
    fn neighbour(&mut self, i: u32) -> Option<u32> {
        Some(self.edges.get(i as usize)?.vertex_id as u32)
    }
    fn may_enter(&self, id: u32) -> bool {
        may_enter(self.graph, id, self.terrain)
    }
    fn cost(&self, i: u32) -> f32 {
        self.edges.get(i as usize).map_or(0.0, |e| e.distance)
    }
}

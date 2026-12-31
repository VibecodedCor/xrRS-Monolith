//! How NPCs find their way: the level graph (`level.ai`), the game graph with its cross tables,
//! and the searches over them. Ported from `src/xrGame`.
//!
//! - [`level_graph`]: `CLevelGraph`, the grid of walkable cells of one level.
//! - [`game_graph`]: `CGameGraph` and `CGameLevelCrossTable`, the coarse graph over all levels.
//! - [`graph_builder`]: `CGameGraphBuilder`, which adds the levels of spawn packs to the game graph.
//! - [`level_links`]: the ways between levels that `spawn_overlays.ltx` adds and cuts.
//! - [`search`]: `CAStar`, `CDijkstra` and the containers they keep their vertices in.
//! - [`engine`]: `CGraphEngine`, the searches of the two graphs.
//! - [`known`]: `CGraphEngine`, the search for the plans of NPCs.
//! - [`detail_path`]: `CDetailPathManager`, how it rounds the corners of a way over a level.
//! - [`smooth_way`]: `CDetailPathManager`, that way itself and what it was to look like.
//! - [`patrol`]: `CPatrolPathManager`, the next point of a patrol path.
//! - [`covers`]: `CCoverManager` and the evaluators, where NPCs take cover.
//! - [`restrictions`]: `CSpaceRestriction` and the zones it is made of, where an NPC may go.
//! - [`journey`]: `CMovementManager`, where somebody is on the way, and the stages from a target to a path.
//! - [`travel`]: `CMovementManager`, how those paths are searched and built.
//! - [`movement`]: `CMovementManager` as a whole: who goes, along which way, and past which zones.
//! - [`following`]: `CMovementManager`, the way along that path.
//! - [`steering`]: the stalker and monster movement managers, where they want to go and how fast.
//! - [`obstacles`]: `ai_obstacle` and `obstacles_query`, the cells that things block.
//! - [`here`]: `CAI_Space`, what is loaded now.
//! - [`cells_ffi`], [`ffi`], [`ways_ffi`], [`smooth_way_ffi`], [`journey_ffi`] and [`steering_ffi`]: the C interface, declared for C++ in
//!   `src/xrGame/xr_rs_navigation.h`, `xr_rs_ways.h`, `xr_rs_smooth_way.h`,
//!   `xr_rs_journey.h` and `xr_rs_steering.h`.
//!
//! [`ways_ffi`] owns the level graph and the mask of a game graph, whose vertices stay in the file of
//! spawns. Many routes cost the same, and which one an NPC takes depends on the order in which the open list hands out
//! equal vertices, so the containers are copied exactly and not only the algorithm.

pub mod cells_ffi;
pub mod covers;
pub mod detail_path;
pub mod engine;
pub mod ffi;
pub mod following;
pub mod game_graph;
pub mod graph_builder;
#[cfg(not(windows))]
pub mod graph_builder_ffi;
pub mod habits;
pub mod here;
pub mod known;
pub mod level_graph;
pub mod level_links;
pub mod movement;
pub mod obstacles;
pub mod patrol;
pub mod patrol_ffi;
pub mod paths;
pub mod paths_ffi;
pub mod restrictions;
pub mod search;
pub mod smooth_way;
pub mod smooth_way_ffi;
pub mod steering;
pub mod steering_ffi;
pub mod journey;
pub mod journey_ffi;
pub mod travel;
pub mod ways_ffi;
pub mod whole_map;
pub mod zones;
pub mod zones_ffi;

thread_local! {
    static OUTSIDE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Notes that a vertex was asked for that the graph does not have. C++ reads past its array then, so
/// check mode must not count a difference as a mistake.
#[cold]
fn note_outside() {
    OUTSIDE.with(|count| count.set(count.get().wrapping_add(1)));
}

/// How often that happened on this thread.
pub fn outside() -> u32 {
    OUTSIDE.with(|count| count.get())
}

/// One bit per vertex, 1 for a vertex that may be walked on. The C++ side changes them between
/// searches (restricted areas, obstacles).
#[derive(Clone, Copy)]
pub struct Mask<'a> {
    words: &'a [u32],
}

impl<'a> Mask<'a> {
    pub fn new(words: &'a [u32]) -> Self {
        Mask { words }
    }
    #[inline(always)]
    pub fn get(self, id: u32) -> bool {
        self.words.get((id >> 5) as usize).is_some_and(|w| w >> (id & 31) & 1 != 0)
    }
}

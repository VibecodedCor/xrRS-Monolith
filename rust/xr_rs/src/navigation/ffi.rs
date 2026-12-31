//! The C interface of the navigation code, declared for C++ in `src/xrGame/xr_rs_navigation.h`.
//!
//! Each call gets a view of its graph: of what `ways_ffi` owns.

#![cfg_attr(windows, allow(dead_code, unused_imports))] // most of it is only for the rigs

use super::detail_path::Point;
use super::engine::{Engine, GameQuery, Limits, LevelQuery};
use super::game_graph::{cross_table, GameGraph};
use super::level_graph::{expand_old_vertices, Header, LevelGraph, Note, PathPoint, Vertex, NONE, OLD_VERTEX_SIZE};
use super::restrictions::{self, Area, Limits as Restriction, Member, Near, Part, Sides, Touched, Volume, Zones};
use super::{covers, following, Mask};
use crate::cdb::Vec3;
use crate::collide_form::ZoneShape;
use crate::math::{Matrix, Sphere, Vec2};
use core::ffi::c_void;
use std::slice::{from_raw_parts, from_raw_parts_mut};

/// `xr_rs_nav_level`: a loaded `CLevelGraph`.
#[repr(C)]
pub struct CLevel {
    pub(super) header: *const Header,
    pub(super) vertices: *const Vertex,
    /// One bit per vertex, in 32-bit words.
    pub(super) mask: *const u32,
    pub(super) row_length: u32,
    pub(super) column_length: u32,
    pub(super) max_x: u32,
    pub(super) max_z: u32,
    pub(super) note: CNote,
}

/// Writes one of the lines of [`Note`] to the log.
pub(super) type CNote = extern "C" fn(kind: u32, position: *const Vec3);

/// Those lines in the log of the game
pub(super) const NOTE: CNote = {
    extern "C" fn note(kind: u32, position: *const Vec3) {
        // SAFETY: only `with` calls it.
        let Vec3 { x, y, z } = unsafe { *position };
        let line = match kind {
            0 => "! AI_PathNodes: segment has null length".to_string(),
            1 => "! AI_PathNodes: Can't find intersection segment".to_string(),
            2 => format!("{{@}} --- Invalid position for CLevelGraph::vertex_id specified: [{x:.6}][{y:.6}][{z:.6}]"),
            _ => format!("{{@}} --- Invalid destination [{x:.6}][{z:.6}]"),
        };
        crate::configs::log(line.as_bytes());
    }
    note
};

/// `xr_rs_nav_game`: a loaded `CGameGraph`.
#[repr(C)]
pub struct CGame {
    /// Vertices, edges and death points in one block.
    pub(super) block: *const u8,
    pub(super) mask: *const u32,
    pub(super) block_size: u32,
    pub(super) vertex_count: u32,
}

type CEmit = extern "C" fn(ctx: *mut c_void, vertex_id: u32);
type CPoint = extern "C" fn(ctx: *mut c_void, point: *const PathPoint);

unsafe fn mask<'a>(words: *const u32, count: u32) -> Mask<'a> {
    Mask::new(list(words, count.div_ceil(32)))
}

/// A C array that may be null when it is empty.
pub(super) unsafe fn list<'a, T>(data: *const T, count: u32) -> &'a [T] {
    if data.is_null() || count == 0 {
        &[]
    } else {
        from_raw_parts(data, count as usize)
    }
}

/// Calls `f` with the graph.
pub(crate) unsafe fn with<R>(level: *const CLevel, f: impl FnOnce(&LevelGraph) -> R) -> R {
    let level = &*level;
    let note = |kind: Note, position: Vec3| (level.note)(kind as u32, &position);
    let header = &*level.header;
    f(&LevelGraph {
        header,
        vertices: list(level.vertices, header.count),
        mask: mask(level.mask, header.count),
        row_length: level.row_length,
        column_length: level.column_length,
        max_x: level.max_x,
        max_z: level.max_z,
        note: &note,
    })
}

pub(crate) unsafe fn game<'a>(graph: *const CGame) -> Option<GameGraph<'a>> {
    let graph = &*graph;
    GameGraph::new(list(graph.block, graph.block_size), graph.vertex_count, mask(graph.mask, graph.vertex_count))
}

// ---- level graph ----------------------------------------------------------------------------

/// Fills row length, column length, `max_x` and `max_z`.
///
/// # Safety
/// `header` must point to the start of a `level.ai`, `out` to four numbers.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_level_sizes(header: *const Header, out: *mut [u32; 4]) {
    let g = LevelGraph::new(&*header, &[], Mask::new(&[]), &|_, _| {});
    *out = [g.row_length, g.column_length, g.max_x, g.max_z];
}

/// Brings version 10 vertices to the form of version 13.
///
/// # Safety
/// `old` must point to `count` old vertices and `out` to room for as many new ones, zeroed.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_level_expand(old: *const u8, count: u32, out: *mut Vertex) {
    if count != 0 {
        let count = count as usize;
        expand_old_vertices(from_raw_parts(old, count * OLD_VERTEX_SIZE), from_raw_parts_mut(out, count));
    }
}

/// `vertex(position)`
///
/// # Safety
/// For this and all functions below: the graph and the points must be readable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_vertex_nearest(level: *const CLevel, position: *const Vec3) -> u32 {
    with(level, |g| g.nearest_of_all(*position))
}

/// `vertex_id(position)`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_vertex_id(level: *const CLevel, position: *const Vec3) -> u32 {
    with(level, |g| g.vertex_id(*position))
}

/// `vertex(current, position)`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_vertex_find(level: *const CLevel, current: u32, position: *const Vec3) -> u32 {
    with(level, |g| g.find_vertex(current, *position))
}

/// `distance(position, vertex)`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_vertex_distance(level: *const CLevel, id: u32, position: *const Vec3) -> f32 {
    with(level, |g| g.distance(id, *position))
}

/// `check_position_in_direction` with a distance to return when the way is blocked
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_straight_distance(
    level: *const CLevel,
    id: u32,
    start: *const Vec3,
    finish: *const Vec3,
    max_distance: f32,
) -> f32 {
    with(level, |g| g.straight_distance(id, *start, *finish, max_distance))
}

/// `mark_nodes_in_direction`: calls `emit` for each vertex on the way.
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_mark(
    level: *const CLevel,
    id: u32,
    start: *const Vec3,
    finish: *const Vec3,
    emit: CEmit,
    ctx: *mut c_void,
) -> f32 {
    with(level, |g| g.mark_in_direction(id, *start, *finish, &mut |id| emit(ctx, id)))
}

/// `farthest_vertex_in_direction`: calls `emit` for each vertex on the way.
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_farthest(
    level: *const CLevel,
    id: u32,
    start: *const Vec3,
    finish: *const Vec3,
    check_access: i32,
    emit: CEmit,
    ctx: *mut c_void,
) -> f32 {
    with(level, |g| g.farthest_in_direction(id, *start, *finish, check_access != 0, &mut |id| emit(ctx, id)))
}

/// `check_position_in_direction_slow`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_check_position(
    level: *const CLevel,
    id: u32,
    start: *const Vec2,
    finish: *const Vec2,
) -> u32 {
    with(level, |g| g.check_position(id, *start, *finish))
}

/// `check_vertex_in_direction_slow`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_check_vertex(level: *const CLevel, id: u32, start: *const Vec2, finish: u32) -> i32 {
    with(level, |g| g.check_vertex(id, *start, finish)) as i32
}

/// `create_straight_path`: calls `point` for each point of the way, also if it is blocked later.
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_straight_path(
    level: *const CLevel,
    id: u32,
    start: *const Vec2,
    finish: *const Vec2,
    assign_y: i32,
    add_first: i32,
    point: CPoint,
    ctx: *mut c_void,
) -> i32 {
    with(level, |g| {
        g.straight_path(id, *start, *finish, assign_y != 0, add_first != 0, &mut |p| point(ctx, &p)) as i32
    })
}

/// `assign_y_values`: `positions` and `vertex_ids` are fields of the first of `count` path
/// points, which are `stride` bytes apart.
///
/// # Safety
/// The fields of all points must be readable and the positions writable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_assign_y(
    level: *const CLevel,
    positions: *mut Vec3,
    vertex_ids: *const u32,
    stride: usize,
    count: usize,
) {
    with(level, |g| {
        let mut ground = g.ground();
        for i in 0..count {
            let position = &mut *positions.byte_add(i * stride);
            position.y = ground.y(*vertex_ids.byte_add(i * stride), position.x, position.z);
        }
    });
}

/// `neighbour_in_direction`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_neighbour(level: *const CLevel, id: u32, direction: *const Vec3) -> i32 {
    with(level, |g| g.neighbour_in_direction(*direction, id)) as i32
}

/// `nearby_vertices`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_nearby(
    level: *const CLevel,
    position: *const Vec3,
    radius: f32,
    emit: CEmit,
    ctx: *mut c_void,
) {
    with(level, |g| g.nearby_vertices(*position, radius, &mut |id| emit(ctx, id)))
}

/// The first vertex `iterate_vertices` visits and the one after the last.
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`; `out` must have room for two numbers.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_between(level: *const CLevel, min: *const Vec3, max: *const Vec3, out: *mut [u32; 2]) {
    let (first, last) = with(level, |g| g.vertices_between(*min, *max));
    *out = [first, last];
}

/// `high_cover_in_direction`, `low_cover_in_direction`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_cover_in_direction(level: *const CLevel, id: u32, angle: f32, high: i32) -> f32 {
    with(level, |g| g.cover_in_direction(angle, id, high != 0))
}

/// `compute_high_square`, `compute_low_square`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_cover_square(level: *const CLevel, id: u32, angle: f32, view: f32, high: i32) -> f32 {
    with(level, |g| g.cover_square(angle, view, id, high != 0))
}

/// `vertex_high_cover`, `vertex_low_cover`
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_cover_total(level: *const CLevel, id: u32, high: i32) -> f32 {
    with(level, |g| g.total_cover(id, high != 0))
}

/// `vertex_high_cover_angle`, `vertex_low_cover_angle`: the angle with the most or least cover
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_cover_angle(level: *const CLevel, id: u32, step: f32, high: i32, most: i32) -> f32 {
    with(level, |g| g.cover_angle(id, step, high != 0, most != 0))
}

// ---- game graph -----------------------------------------------------------------------------

/// `nearest_vertex`. Returns `u32(-1)` and leaves `distance` alone if the level has no vertices.
///
/// # Safety
/// The graph and `point` must be readable, `distance` writable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_game_nearest(
    graph: *const CGame,
    level_id: u32,
    point: *const Vec3,
    distance: *mut f32,
) -> u32 {
    match game(graph).and_then(|g| g.nearest(level_id as u8, *point)) {
        Some((id, d)) => {
            *distance = d;
            id
        }
        None => NONE,
    }
}

/// `distance` between neighbours. Returns 0 if they are not neighbours.
///
/// # Safety
/// The graph must be readable, `distance` writable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_game_distance(graph: *const CGame, from: u32, to: u32, distance: *mut f32) -> i32 {
    let found = game(graph).and_then(|g| g.distance(from, to));
    if let Some(d) = found {
        *distance = d;
    }
    found.is_some() as i32
}

/// The vertex `set_current_level` picks for a level, or `u32(-1)`.
///
/// # Safety
/// The graph must be readable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_game_first_of_level(graph: *const CGame, level_id: u32) -> u32 {
    game(graph).and_then(|g| g.first_of_level(level_id)).unwrap_or(NONE)
}

/// The cross table of the `index`th level: the byte its header starts at, or 0 if the block of
/// `size` bytes ends before the table does.
///
/// # Safety
/// `tables` must point to `size` bytes.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_cross_table(tables: *const u8, size: usize, index: u32) -> usize {
    let tables = from_raw_parts(tables, size);
    cross_table(tables, index as usize).map_or(0, |(_, cells)| {
        cells.as_ptr() as usize - tables.as_ptr() as usize - size_of::<super::game_graph::CrossHeader>()
    })
}

// ---- searches -------------------------------------------------------------------------------

/// What a search found. The path stays valid until the next search with the same engine.
#[repr(C)]
pub struct CPath {
    vertices: *const u32,
    count: u32,
    /// How many vertices the search looked at.
    visited: u32,
}

/// `CGraphEngine::CGraphEngine`
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_nav_engine_new(max_vertex_count: u32) -> *mut Engine {
    Box::into_raw(Box::new(Engine::new(max_vertex_count)))
}

/// # Safety
/// `engine` must come from `xr_rs_nav_engine_new` and not be used again.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_engine_free(engine: *mut Engine) {
    if !engine.is_null() {
        drop(Box::from_raw(engine));
    }
}

unsafe fn answer(engine: &Engine, out: *mut CPath) {
    *out = CPath { vertices: engine.path.as_ptr(), count: engine.path.len() as u32, visited: engine.visited() };
}

/// Searches the level graph. `kind` is 0 for a way to `goal`, 1 for everything within range and
/// 2 for the vertex nearest to `target`, the only kind that reads it.
///
/// # Safety
/// `engine` must come from `xr_rs_nav_engine_new` and not be in use; the rest must be readable
/// and `out` writable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_search_level(
    engine: *mut Engine,
    level: *const CLevel,
    kind: u32,
    start: u32,
    goal: u32,
    limits: *const Limits,
    target: *const Vec3,
    out: *mut CPath,
) -> i32 {
    let engine = &mut *engine;
    let query = match kind {
        0 => LevelQuery::Path(goal),
        1 => LevelQuery::Flood,
        _ => LevelQuery::Nearest(*target),
    };
    let found = with(level, |g| engine.search_level(g, start, query, *limits));
    answer(engine, out);
    found as i32
}

/// Searches the game graph. `kind` is 0 for a way to `goal`, 1 for a way to level `goal` and 2
/// for a way to `goal` over the `terrain_count` kinds of terrain at `terrain`.
///
/// # Safety
/// As for `xr_rs_nav_search_level`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_nav_search_game(
    engine: *mut Engine,
    graph: *const CGame,
    kind: u32,
    start: u32,
    goal: u32,
    terrain: *const [u8; 4],
    terrain_count: u32,
    out: *mut CPath,
) -> i32 {
    let engine = &mut *engine;
    let query = match kind {
        0 => GameQuery::Path(goal),
        1 => GameQuery::Level(goal),
        _ => GameQuery::Terrain(goal, list(terrain, terrain_count)),
    };
    let found = game(graph).is_some_and(|g| engine.search_game(&g, start, query));
    answer(engine, out);
    found as i32
}

/// How often this thread asked for a vertex that the graph does not have.
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_nav_outside() -> u32 {
    super::outside()
}

// ---- following a path -------------------------------------------------------------------------

/// `path_position`
///
/// # Safety
/// The path and `from` must be readable and `out` writable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_move_along(
    path: *const Point,
    count: u32,
    at: u32,
    from: *const Vec3,
    speed: f32,
    time: f32,
    out: *mut following::Progress,
) {
    *out = following::go_along(list(path, count), at, *from, speed, time);
}

/// # Safety
/// `progress` must be readable and `out` writable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_move_stride_of(progress: *const following::Progress, speed: f32, time: f32, out: *mut following::Stride) {
    *out = following::stride(&*progress, speed, time);
}

/// `predict_position`; returns the point of the path.
///
/// # Safety
/// The path and `from` must be readable and `out` writable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_move_predict(
    path: *const Point,
    count: u32,
    at: u32,
    from: *const Vec3,
    speed: f32,
    time: f32,
    out: *mut Vec3,
) -> u32 {
    let (place, at) = following::predict(list(path, count), at, *from, speed, time);
    *out = place;
    at
}

/// # Safety
/// The path must be readable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_move_is_length(path: *const Point, count: u32, at: u32, length: f32) -> i32 {
    following::is_length_at_least(list(path, count), at, length) as i32
}

// ---- covers -----------------------------------------------------------------------------------

/// A list for C++, which stays as it is until the next call that gives one on this thread.
#[repr(C)]
pub struct CList<T> {
    items: *const T,
    count: u32,
}

/// The cells that are cover points.
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`; `out` must be writable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cover_points(level: *const CLevel, out: *mut CList<u32>) {
    thread_local!(static POINTS: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) });
    POINTS.with_borrow_mut(|points| {
        *points = with(level, |g| covers::cover_points(g));
        *out = CList { items: points.as_ptr(), count: points.len() as u32 };
    });
}

/// A tree for the covers of a level with this bounding box.
///
/// # Safety
/// `min` and `max` must be readable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cover_tree_new(min: *const Vec3, max: *const Vec3, min_cell_size: f32) -> *mut covers::Tree {
    Box::into_raw(Box::new(covers::Tree::new(*min, *max, min_cell_size)))
}

/// # Safety
/// `tree` must come from `xr_rs_cover_tree_new` and not be used again.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cover_tree_free(tree: *mut covers::Tree) {
    if !tree.is_null() {
        drop(Box::from_raw(tree));
    }
}

/// `cover` is only kept as an address.
///
/// # Safety
/// See `xr_rs_cover_tree_clear`; `position` must be readable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cover_tree_insert(tree: *mut covers::Tree, cover: *const c_void, position: *const Vec3) {
    (*tree).insert(cover as usize, *position);
}

/// 0 if the cover is not in the tree.
///
/// # Safety
/// See `xr_rs_cover_tree_insert`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cover_tree_remove(tree: *mut covers::Tree, cover: *const c_void, position: *const Vec3) -> i32 {
    (*tree).remove(cover as usize, *position) as i32
}

/// Finds covers. `what` is 0 for all of them, 1 for those up to `radius` away on the map and 2 for
/// those among these that `best_cover` looks at.
///
/// # Safety
/// `tree` must come from `xr_rs_cover_tree_new` and not be changed meanwhile, `position` must be
/// readable and `out` writable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cover_tree_find(
    tree: *const covers::Tree,
    what: u32,
    position: *const Vec3,
    radius: f32,
    out: *mut CList<usize>,
) {
    thread_local!(static FOUND: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) });
    FOUND.with_borrow_mut(|found| {
        found.clear();
        match what {
            0 => (*tree).all(found),
            1 => (*tree).around(*position, radius, found),
            _ => (*tree).candidates(*position, radius, found),
        }
        *out = CList { items: found.as_ptr(), count: found.len() as u32 };
    });
}

/// `xr_rs_cover_question`: what an evaluator was told, and the cover to rate.
#[repr(C)]
pub struct CCoverQuestion {
    kind: u32,
    start: Vec3,
    enemy: Vec3,
    my_position: Vec3,
    min_distance: f32,
    max_distance: f32,
    current_distance: f32,
    deviation: f32,
    best_direction: Vec3,
    position: Vec3,
    vertex_id: u32,
    weight: f32,
    smart_covers_only: u8,
    after_best: u8,
    teammates: Option<extern "C" fn(ctx: *const c_void, position: *const Vec3) -> u32>,
    ctx: *const c_void,
}

/// Is this cover better than the best one so far, whose value is `best`? Then sets `best` to its own.
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`; `question` must be readable, its function must accept its `ctx`,
/// and `best` must be writable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cover_rate(level: *const CLevel, question: *const CCoverQuestion, best: *mut f32) -> i32 {
    use covers::Kind;
    let q = &*question;
    let kind = match q.kind {
        0 => Kind::CloseToEnemy,
        1 => Kind::FarFromEnemy,
        2 => Kind::Best,
        3 => Kind::Angle,
        4 => Kind::Safe,
        5 => Kind::Ambush,
        6 => Kind::Monster,
        _ => return 0,
    };
    let search = covers::Search {
        kind,
        start: q.start,
        enemy: q.enemy,
        my_position: q.my_position,
        min_distance: q.min_distance,
        max_distance: q.max_distance,
        current_distance: q.current_distance,
        deviation: q.deviation,
        best_direction: q.best_direction,
        smart_covers_only: q.smart_covers_only != 0,
    };
    let point = covers::Point {
        position: q.position,
        vertex_id: q.vertex_id,
        weight: q.weight,
        after_best: q.after_best != 0,
    };
    let teammates = || q.teammates.map_or(0, |count| count(q.ctx, &q.position));
    match with(level, |g| covers::rate(g, &search, &point, *best, teammates)) {
        Some(value) => {
            *best = value;
            1
        }
        None => 0,
    }
}

/// The direction in which a cell has the most cover.
///
/// # Safety
/// See `xr_rs_nav_vertex_nearest`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cover_direction(level: *const CLevel, vertex_id: u32) -> f32 {
    with(level, |g| covers::most_cover(g, vertex_id))
}

// ---- where an NPC may go ----------------------------------------------------------------------

/// `xr_rs_zone_volume`: one zone at its place.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CVolume {
    bounds: Sphere,
    spheres: *const Sphere,
    boxes: *const Sides,
    sphere_count: u32,
    box_count: u32,
    /// Not 0 if there is no such zone on the level.
    missing: u32,
}

impl From<CVolume> for Member<'_> {
    fn from(v: CVolume) -> Self {
        if v.missing != 0 {
            return Member::Missing;
        }
        // SAFETY: who passes one of these promises that its lists are readable.
        let (spheres, boxes) = unsafe { (list(v.spheres, v.sphere_count), list(v.boxes, v.box_count)) };
        Member::Zone(Volume { bounds: v.bounds, spheres, boxes })
    }
}

/// `xr_rs_zone_look`: what an area is made of at the moment. Its zones are pointers that only C++
/// understands.
#[repr(C)]
struct CLook {
    bounds: Sphere,
    /// Of a single zone. Null if there are several.
    zone: *const CVolume,
    zones: *const *const c_void,
    count: u32,
    /// It is not on the level: every place counts as inside.
    missing: u32,
}

/// `xr_rs_zone_asked`: an area that is only looked at when that matters. Most questions about a
/// place are settled by the sphere around the area or by the first of many zones.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CAsked {
    /// Null if there is no such area.
    area: *const c_void,
    look: extern "C" fn(*const c_void, *mut CLook),
    /// The volumes of some of its zones
    volumes: extern "C" fn(*const *const c_void, u32, *mut *const CVolume),
    border: extern "C" fn(*const c_void, *mut CList<u32>),
}

impl Zones for CAsked {
    fn any_touches(&self, s: &Sphere) -> bool {
        self.any_touches_part(Near::new(s.p, s.r), || [*s], Part::Any)
    }
    fn any_touches_part<const N: usize>(&self, near: Near, spheres: impl FnOnce() -> [Sphere; N], part: Part) -> bool {
        let mut look = std::mem::MaybeUninit::uninit();
        (self.look)(self.area, look.as_mut_ptr());
        // SAFETY: C++ has filled it in, and what it points to stays as it is during the call.
        unsafe {
            let look = look.assume_init();
            if look.missing != 0 {
                return true;
            }
            let is_near = |v: &CVolume| v.missing != 0 || near.may_touch(&v.bounds);
            if let Some(zone) = look.zone.as_ref() {
                return is_near(zone) && Touched::new(spheres(), part, None).is_ok_and(|mut touched| touched.add(&Member::from(*zone)));
            }
            if !near.may_touch(&look.bounds) {
                return false;
            }
            let (mut spheres, mut touched) = (Some(spheres), None);
            for zones in list(look.zones, look.count).chunks(32) {
                let mut volumes = [const { std::mem::MaybeUninit::<*const CVolume>::uninit() }; 32];
                (self.volumes)(zones.as_ptr(), zones.len() as u32, volumes.as_mut_ptr().cast());
                for zone in volumes[..zones.len()].iter().map(|v| &*v.assume_init()).filter(|v| is_near(v)) {
                    if let Some(spheres) = spheres.take() {
                        match Touched::new(spheres(), part, Some(&look.bounds)) {
                            Ok(t) => touched = Some(t),
                            Err(answer) => return answer,
                        }
                    }
                    if touched.as_mut().is_some_and(|t| t.add(&Member::from(*zone))) {
                        return true;
                    }
                }
            }
            false
        }
    }
}

impl CAsked {
    fn border<'a>(&self) -> &'a [u32] {
        let mut cells = CList { items: std::ptr::null(), count: 0 };
        (self.border)(self.area, &mut cells);
        // SAFETY: see above
        unsafe { items(&cells) }
    }
}

/// `xr_rs_zone_limits`
#[repr(C)]
pub struct CLimits {
    within: CAsked,
    without: CAsked,
}

impl CAsked {
    fn area(&self) -> Option<Area<CAsked>> {
        (!self.area.is_null()).then_some(Area { zones: *self })
    }
}

impl CLimits {
    fn restriction(&self) -> Restriction<CAsked> {
        Restriction { within: self.within.area(), without: self.without.area() }
    }
}

unsafe fn items<'a, T>(items: *const CList<T>) -> &'a [T] {
    list((*items).items, (*items).count)
}

/// Gives a list of cells to C++.
pub(super) unsafe fn give_cells(cells: Vec<u32>, out: *mut CList<u32>) {
    thread_local!(static CELLS: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) });
    CELLS.with_borrow_mut(|kept| {
        *kept = cells;
        *out = CList { items: kept.as_ptr(), count: kept.len() as u32 };
    });
}

/// Writes the spheres and boxes of a zone at their place, in the order of `shapes`.
///
/// # Safety
/// For this and the functions below: what the pointers point to must be readable, with the lists in
/// it. `spheres` and `boxes` must have room for as many as there are among `shapes`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_place(
    place: *const Matrix,
    shapes: *const ZoneShape,
    count: u32,
    mut spheres: *mut Sphere,
    mut boxes: *mut Sides,
) {
    let sphere = |s| {
        spheres.write(s);
        spheres = spheres.add(1);
    };
    let cuboid = |b| {
        boxes.write(b);
        boxes = boxes.add(1);
    };
    restrictions::place_shapes(&*place, list(shapes, count), sphere, cuboid);
}

/// # Safety
/// See `xr_rs_zone_place`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_touches(volume: *const CVolume, sphere: *const Sphere) -> i32 {
    let area = Area { zones: std::slice::from_ref(&*volume) };
    area.touches(&*sphere) as i32
}

/// The border of the zone in `limits.within`, whose shapes are given again as they are without its
/// place.
///
/// # Safety
/// See `xr_rs_zone_place`. The list stays as it is until the next call that gives one.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_border(
    level: *const CLevel,
    limits: *const CLimits,
    place: *const Matrix,
    shapes: *const ZoneShape,
    count: u32,
    out: *mut CList<u32>,
) {
    let cells = (*limits).within.area().map(|zone| with(level, |g| restrictions::border_of_zone(g, &zone, &*place, list(shapes, count))));
    give_cells(cells.unwrap_or_default(), out);
}

/// The sphere around the zones of a list.
///
/// # Safety
/// See `xr_rs_zone_place`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_around(spheres: *const Sphere, count: u32, out: *mut Sphere) {
    *out = restrictions::around(list(spheres, count));
}

/// The border of the zones in `limits.within` from the borders of each.
///
/// # Safety
/// See `xr_rs_zone_border`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_union_border(
    level: *const CLevel,
    limits: *const CLimits,
    borders: *const CList<u32>,
    out: *mut CList<u32>,
) {
    let cells = (*limits).within.area().map(|zones| with(level, |g| restrictions::border_of_union(g, &zones, items(borders))));
    give_cells(cells.unwrap_or_default(), out);
}

/// The border of an area to stay in with one to keep out of.
///
/// # Safety
/// See `xr_rs_zone_border`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_limits_border(
    level: *const CLevel,
    limits: *const CLimits,
    out: *mut CList<u32>,
) {
    let limits = &*limits;
    give_cells(with(level, |g| limits.restriction().border(g, || limits.within.border(), || limits.without.border())), out);
}

/// The cells of a border with a neighbour inside the limits, or outside if `inside` is 0.
///
/// # Safety
/// See `xr_rs_zone_border`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_limits_exits(
    level: *const CLevel,
    limits: *const CLimits,
    border: *const CList<u32>,
    inside: i32,
    out: *mut CList<u32>,
) {
    let limits = (*limits).restriction();
    give_cells(with(level, |g| limits.exits(g, items(border), inside != 0)), out);
}

/// The cell and place nearest to `position`, or `u32::MAX`. `result` stays as it is if no place is
/// found.
///
/// # Safety
/// See `xr_rs_zone_place`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_limits_nearest(
    level: *const CLevel,
    limits: *const CLimits,
    exits: *const CList<u32>,
    position: *const Vec3,
    inside: i32,
    result: *mut Vec3,
) -> u32 {
    let limits = (*limits).restriction();
    let Some((id, place)) = with(level, |g| limits.nearest(g, items(exits), *position, inside != 0)) else { return NONE };
    if let Some(place) = place {
        *result = place;
    }
    id
}

/// # Safety
/// See `xr_rs_zone_place`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_limits_allow(
    level: *const CLevel,
    limits: *const CLimits,
    sphere: *const Sphere,
) -> i32 {
    let limits = &*limits;
    with(level, |g| limits.restriction().allows(g, &*sphere, || limits.within.border(), || limits.without.border())) as i32
}

/// # Safety
/// See `xr_rs_zone_place`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_limits_allow_cell(level: *const CLevel, limits: *const CLimits, id: u32, radius: f32) -> i32 {
    with(level, |g| (*limits).restriction().allows_cell(g, id, radius)) as i32
}

/// Works on lists of zone names with commas and returns the length of the result: 0 sorts `names`,
/// 1 adds those of `other`, 2 takes them away, 3 takes the single name `other` away. `u32::MAX` if
/// that is not in the list, `u32::MAX - 1` if `out` is too small.
///
/// # Safety
/// `names` and `other` must be null or C strings, and `out` must have room for `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_names(
    what: u32,
    names: *const core::ffi::c_char,
    other: *const core::ffi::c_char,
    out: *mut u8,
    size: u32,
) -> u32 {
    let text = |p: *const core::ffi::c_char| if p.is_null() { &[][..] } else { core::ffi::CStr::from_ptr(p).to_bytes() };
    let (names, other) = (text(names), text(other));
    let result = match what {
        0 => restrictions::normalize(names),
        1 => restrictions::join(names, other),
        2 => restrictions::without(names, other),
        _ => match restrictions::remove(names, other) {
            Some(rest) => rest,
            None => return NONE,
        },
    };
    if result.len() >= size as usize {
        return NONE - 1;
    }
    out.copy_from_nonoverlapping(result.as_ptr(), result.len());
    out.add(result.len()).write(0);
    result.len() as u32
}

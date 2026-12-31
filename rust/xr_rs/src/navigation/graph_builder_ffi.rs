//! The builder of [`super::graph_builder`] for the rigs in `oracle/navigation` and `oracle/level_links`, which compare it with the
//! C++ before. The game uses it through `spawned/assembly.rs`.

use super::ffi::{game, list, CGame};
use super::game_graph::CrossCell;
use super::graph_builder::{self, Appended, LevelHere, Refused, Substituted};
use super::level_graph::NONE;
use crate::math::Vec3;
use std::slice::from_raw_parts_mut;

/// Copies a game graph to change it. Null if its vertices are damaged.
///
/// # Safety
/// `base` must describe a loaded game graph.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_new(base: *const CGame) -> *mut graph_builder::Builder {
    game(base).map_or(std::ptr::null_mut(), |g| Box::into_raw(Box::new(graph_builder::Builder::new(&g))))
}

/// # Safety
/// `builder` must come from `xr_rs_graph_new` and not be used again.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_free(builder: *mut graph_builder::Builder) {
    if !builder.is_null() {
        drop(Box::from_raw(builder));
    }
}

/// Vertices, edges and death points.
///
/// # Safety
/// For this and all that follow: `builder` must come from `xr_rs_graph_new` and not be in use on
/// another thread, pointers must be readable or, where they are not `const`, writable, and vertex
/// ids must be below the number of vertices.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_counts(builder: *const graph_builder::Builder, out: *mut [u32; 3]) {
    *out = (*builder).counts();
}

/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_game_point(builder: *const graph_builder::Builder, id: u32, out: *mut Vec3) {
    *out = (*builder).game_point(id);
}

/// The vertex of a level nearest to `point`, or `u32::MAX`.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_find(
    builder: *const graph_builder::Builder,
    level: u8,
    point: *const Vec3,
    distance: *mut f32,
) -> u32 {
    let (id, how_far) = (*builder).find(level, *point).unwrap_or((NONE, f32::MAX));
    *distance = how_far;
    id
}

/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_has_edge(builder: *const graph_builder::Builder, from: u32, to: u32) -> i32 {
    (*builder).has_edge(from, to) as i32
}

/// 0 if the vertex has no room for another edge.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_add_edge(builder: *mut graph_builder::Builder, from: u32, to: u32, distance: f32) -> i32 {
    (*builder).add_edge(from, to, distance) as i32
}

/// Returns how many edges were removed, as the next two do.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_remove_edge(builder: *mut graph_builder::Builder, from: u32, to: u32) -> u32 {
    (*builder).remove_edge(from, to)
}

/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_remove_level_edges(builder: *mut graph_builder::Builder, a: u8, b: u8) -> u32 {
    (*builder).remove_level_edges(a, b)
}

/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_isolate_level(builder: *mut graph_builder::Builder, level: u8) -> u32 {
    (*builder).isolate_level(level)
}

/// Returns how many edges have a new length.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_move_level(builder: *mut graph_builder::Builder, level: u8, by: *const Vec3) -> u32 {
    (*builder).move_level(level, *by)
}

fn refusal(reason: Refused) -> u32 {
    match reason {
        Refused::Empty => 1,
        Refused::Full => 2,
    }
}

/// `xr_rs_graph_pack_level`: a level of a pack and where it goes.
#[repr(C)]
pub struct CPackLevel {
    pack: CGame,
    offset: Vec3,
    pack_level: u8,
    level: u8,
}

/// 0 if the vertices of the level were added, 1 if there are none, 2 if there is no room. `ids` has
/// an entry for each vertex of the pack.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_append(builder: *mut graph_builder::Builder, from: *const CPackLevel, ids: *mut u32) -> u32 {
    let from = &*from;
    let Some(pack) = game(&from.pack) else { return 1 };
    let ids = from_raw_parts_mut(ids, from.pack.vertex_count as usize);
    (*builder).append(&pack, from.pack_level, from.level, from.offset, ids).map_or_else(refusal, |_| 0)
}

/// The same for a level that is there already. `out` is only set if the answer is 0.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_substitute(
    builder: *mut graph_builder::Builder,
    from: *const CPackLevel,
    ids: *mut u32,
    out: *mut Substituted,
) -> u32 {
    let from = &*from;
    let Some(pack) = game(&from.pack) else { return 1 };
    let ids = from_raw_parts_mut(ids, from.pack.vertex_count as usize);
    match (*builder).substitute(&pack, from.pack_level, from.level, from.offset, ids) {
        Ok(done) => {
            *out = done;
            0
        }
        Err(reason) => refusal(reason),
    }
}

/// `levels` says for each level id of the pack which level it is here: its id, -1 if it is not
/// installed, -2 if the pack does not know it either.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_append_edges(
    builder: *mut graph_builder::Builder,
    pack: *const CGame,
    ids: *const u32,
    id_count: u32,
    levels: *const [i32; 256],
    tolerance: f32,
    out: *mut Appended,
) {
    let levels = &*levels;
    let here = |level: u8| match levels[level as usize] {
        -1 => LevelHere::NotInstalled,
        id => u8::try_from(id).map_or(LevelHere::Unknown, LevelHere::Is),
    };
    *out = game(pack).map_or(Appended::default(), |pack| {
        (*builder).append_edges(&pack, list(ids, id_count), &here, tolerance)
    });
}

/// Writes vertices, edges and death points one after the other. 0 if `size` is not theirs.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_write(builder: *const graph_builder::Builder, out: *mut u8, size: usize) -> i32 {
    (*builder).write(from_raw_parts_mut(out, size)) as i32
}

/// The first cell of a cross table that belongs to another level, or `u32::MAX`.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_foreign_cell(cells: *const CrossCell, count: u32, pack: *const CGame, level: u8) -> u32 {
    game(pack).and_then(|pack| graph_builder::foreign_cell(list(cells, count), &pack, level)).unwrap_or(NONE)
}

/// Gives the cells of a cross table the new ids of their vertices.
///
/// # Safety
/// See `xr_rs_graph_counts`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_graph_renumber(cells: *mut CrossCell, count: u32, ids: *const u32, id_count: u32) {
    if count != 0 {
        graph_builder::renumber_cells(from_raw_parts_mut(cells, count as usize), list(ids, id_count));
    }
}

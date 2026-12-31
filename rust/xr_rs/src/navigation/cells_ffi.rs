//! What C++ asks about the cells of the level (`src/xrGame/level_graph.h`) and what ways it wants (`xr_rs_search.h`).
//! Was in `src/xrGame/level_graph_inline.h`, `level_graph_vertex_inline.h`, `graph_engine.cpp` and in the rats and mutants.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
//!
//! # Safety
//! The level is that of [`super::here`]. Cells are its own where it is not said otherwise.

#![allow(clippy::missing_safety_doc)]

use super::ffi::with;
use super::here;
use super::journey::Route;
use super::level_graph::{v2d, LevelGraph, NONE};
use super::ways_ffi::OwnedLevel;
use crate::math::Vec3;

/// How many cells the search for an NPC looks at before it gives up (`SBaseParameters`)
const MOST_VISITED: u32 = 65500;

impl LevelGraph<'_> {
    /// The cell under or over a place, of those within `reach` the first
    pub(crate) fn cell_near(&self, place: Vec3, reach: f32) -> Option<u32> {
        let xz = self.valid_xz(place)?;
        let first = self.lower_bound(xz);
        let here = self.vertices.iter().enumerate().skip(first).take_while(|(_, v)| v.position().xz == xz);
        here.map(|(id, v)| (id, self.unpack_position(v.position()), v))
            .find(|(_, middle, v)| (self.plane_y(v, middle.x, middle.z) - place.y).abs() < reach)
            .map(|(id, ..)| id as u32)
    }

    /// The cell that somebody from `from` stands on at a place of the level, if there is one there
    pub(crate) fn cell_from(&self, from: u32, place: Vec3) -> Option<u32> {
        let is_there = |&id: &u32| self.valid(id) && self.inside(id, place);
        Some(from).filter(is_there).or_else(|| Some(self.find_vertex(from, place)).filter(is_there))
    }
}

unsafe fn of<R>(level: &OwnedLevel, act: impl FnOnce(&LevelGraph) -> R) -> R {
    with(level.view(), act)
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_cell_place(level: &OwnedLevel, cell: u32, to: &mut Vec3) {
    *to = of(level, |g| g.position(cell));
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_cell_height(level: &OwnedLevel, cell: u32, x: f32, z: f32) -> f32 {
    of(level, |g| g.plane_y(&g.vertex(cell), x, z))
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_cell_holds(level: &OwnedLevel, cell: u32, place: &Vec3) -> bool {
    of(level, |g| g.inside(cell, *place))
}

/// The corners: least x and z, most x, most of both, most z
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cell_corners(level: &OwnedLevel, cell: u32, to: &mut [Vec3; 4]) {
    *to = of(level, |g| g.contour(cell));
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_cell_angle(level: &OwnedLevel, cell: u32, step: f32, most: bool) -> f32 {
    of(level, |g| g.cover_angle(cell, step, true, most))
}

/// Any number
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cell_is_open(level: &OwnedLevel, cell: u32) -> bool {
    of(level, |g| g.accessible(cell))
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_cells_have(level: &OwnedLevel, place: &Vec3) -> bool {
    of(level, |g| g.valid_position(*place))
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_cells_at(level: &OwnedLevel, place: &Vec3) -> u32 {
    of(level, |g| g.vertex_id(*place))
}

/// `from` may be any number.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cells_find(level: &OwnedLevel, from: u32, place: &Vec3) -> u32 {
    of(level, |g| g.find_vertex(from, *place))
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_cells_near(level: &OwnedLevel, place: &Vec3, reach: f32) -> u32 {
    of(level, |g| g.cell_near(*place, reach)).unwrap_or(NONE)
}

/// The cell there if one can walk straight to it
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cells_straight(level: &OwnedLevel, from: u32, start: &Vec3, end: &Vec3) -> u32 {
    of(level, |g| g.straight_to_position(from, v2d(*start), v2d(*end))).unwrap_or(NONE)
}

/// Is a place on the level but not over a cell that one gets to from `from`?
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cells_miss(level: &OwnedLevel, from: u32, place: &Vec3) -> bool {
    of(level, |g| g.valid_position(*place) && g.cell_from(from, *place).is_none())
}

/// The height of the ground there, if it is over a cell that one gets to from `from`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cells_ground(level: &OwnedLevel, from: u32, place: &Vec3, height: &mut f32) -> bool {
    let found = of(level, |g| {
        let cell = g.valid_position(*place).then(|| g.cell_from(from, *place)).flatten()?;
        Some(g.plane_y(&g.vertex(cell), place.x, place.z))
    });
    found.map(|found| *height = found).is_some()
}

// ---- searches ----

fn search(route: &Route, from: u32, to: u32, search: impl FnOnce() -> Option<()>) {
    route.searched(from, to, !route.is_no_way(from, to) && search().is_some());
}

#[no_mangle]
pub extern "C" fn xr_rs_search_has_way(from: u32, to: u32, most_visited: u32) -> bool {
    here::way_over_cells(from, to, most_visited, |_| ()).is_some()
}

#[no_mangle]
pub extern "C" fn xr_rs_search_nearest(from: u32, place: &Vec3, range: f32) -> u32 {
    here::nearest_reachable(from, *place, range).unwrap_or(NONE)
}


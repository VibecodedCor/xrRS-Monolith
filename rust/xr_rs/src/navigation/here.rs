//! What the game has loaded now: the map of all levels, that of the level that is played, and the engine that searches
//! both for ways. Was in `src/xrGame/ai_space.cpp`, `level_graph.cpp` and `graph_engine.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::engine::{Engine, GameQuery, LevelQuery, Limits};
use super::ffi::with;
use super::level_graph::{LevelGraph, NONE};
use super::ways_ffi::OwnedLevel;
use super::whole_map::{table_header, Map};
use super::zones::Shared as Restrictions;
use crate::ai_space::xr_rs_ai as HERE;
use crate::file_system::game::files;
use crate::math::Vec3;
use crate::spawned::host::show;
use core::ptr::null_mut;
use core::sync::atomic::Ordering;
use std::ffi::CStr;
use std::sync::{Mutex, OnceLock, PoisonError, TryLockError};

static RESTRICTIONS: OnceLock<Restrictions> = OnceLock::new();
/// Its memory is for one search at a time, and grows with the level.
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

/// Not to be kept: it goes with the game that is played.
pub fn map<'a>() -> Option<&'a Map> {
    // SAFETY: C++ takes it back before it closes the map.
    unsafe { HERE.map.load(Ordering::Acquire).as_ref() }
}

fn owned_level<'a>() -> Option<&'a OwnedLevel> {
    // SAFETY: as above
    unsafe { HERE.level.load(Ordering::Acquire).as_ref() }
}

/// Does something with the level that is played and its number, if there is one.
pub fn level<R>(act: impl FnOnce(&LevelGraph, u32) -> R) -> Option<R> {
    let level = owned_level()?;
    // SAFETY: it owns what it shows.
    Some(unsafe { with(level.view(), |graph| act(graph, level.id.load(Ordering::Relaxed))) })
}

/// The number of the level that is played
pub(crate) fn level_number() -> Option<u32> {
    owned_level().map(|level| level.id.load(Ordering::Relaxed))
}

/// The level that is played, as C++ gets it. Null if there is none
pub(crate) fn shown() -> *const super::ffi::CLevel {
    owned_level().map_or(core::ptr::null(), |level| level.view())
}

/// The level that is played with all that belongs to it. Null if there is none
pub(crate) fn played() -> *const OwnedLevel {
    HERE.level.load(Ordering::Acquire)
}

/// The place of the game graph that a cell of the level that is played belongs to
pub fn place_of(cell: u32) -> Option<u16> {
    let (_, cells) = super::game_graph::cross_table(map()?.table(u8::try_from(level(|_, id| id)?).ok()?)?, 0)?;
    cells.get(cell as usize).map(|cell| cell.vertex_id)
}

/// Were the cells of the level that is played and the table of their places built together?
pub(crate) fn level_matches_its_table() -> bool {
    let table = || super::game_graph::cross_table(map()?.table(u8::try_from(level_number()?).ok()?)?, 0);
    table().map(|(_, cells)| cells.len() as u32) == level(|graph, _| graph.vertex_count())
}

pub fn has_level() -> bool {
    owned_level().is_some()
}

/// `CSpaceRestrictionManager`: which zones the level has, and in which of them each NPC has to stay or may not go. Cleared for each level
pub fn restrictions() -> &'static Restrictions {
    RESTRICTIONS.get_or_init(Restrictions::new)
}

fn forget_engine() {
    *ENGINE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Searches with the engine. `act` calls nothing that could start another search or wait for one.
pub(super) fn search<R>(act: impl FnOnce(&mut Engine) -> R) -> R {
    let mut engine = match ENGINE.try_lock() {
        Ok(engine) => engine,
        Err(TryLockError::Poisoned(engine)) => engine.into_inner(),
        Err(TryLockError::WouldBlock) => ENGINE.lock().unwrap_or_else(PoisonError::into_inner),
    };
    act(engine.get_or_insert_with(|| {
        let places = map().map_or(0, |map| map.graph().vertices().len() as u32);
        Engine::new(places.max(owned_level().map_or(0, OwnedLevel::count)))
    }))
}

/// A way from cell to cell, if there is one
pub fn way_over_cells<R>(from: u32, to: u32, most_visited: u32, take: impl FnOnce(&[u32]) -> R) -> Option<R> {
    if from == NONE || to == NONE {
        return None;
    }
    let limits = Limits { max_range: f32::MAX, max_iterations: u32::MAX, max_visited: most_visited };
    level(|level, _| search(|engine| engine.search_level(level, from, LevelQuery::Path(to), limits).then(|| take(&engine.path)))).flatten()
}

/// The cell nearest to a place among those that one can walk to within `range`
pub fn nearest_reachable(from: u32, place: Vec3, range: f32) -> Option<u32> {
    let limits = Limits { max_range: range, max_iterations: u32::MAX, max_visited: u32::MAX };
    level(|level, _| {
        search(|engine| {
            engine.search_level(level, from, LevelQuery::Nearest(place), limits);
            engine.path.first().copied()
        })
    })
    .flatten()
}

/// A way over the map of all levels, only through these kinds of terrain, if there is one
pub fn way_over_map<R>(from: u32, to: u32, terrains: &[[u8; 4]], take: impl FnOnce(&[u32]) -> R) -> Option<R> {
    if from == NONE || to == NONE {
        return None;
    }
    let graph = map()?.graph();
    search(|engine| engine.search_game(&graph, from, GameQuery::Terrain(to, terrains)).then(|| take(&engine.path)))
}

/// # Safety
/// It stays until another one is given, or null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_here_map(map: *mut Map) {
    forget_engine();
    HERE.map.store(map, Ordering::Release);
}

/// # Safety
/// It stays until another one is given, or null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_here_level(level: *mut OwnedLevel, id: u32) {
    if let Some(level) = level.as_ref() {
        level.id.store(id, Ordering::Relaxed);
    }
    forget_engine();
    HERE.level.store(level, Ordering::Release);
}

fn play(name: &[u8]) -> Result<Box<OwnedLevel>, &'static CStr> {
    const NO_LEVEL: &CStr = c"There is no specified level in the game graph!";
    let map = map().ok_or(NO_LEVEL)?;
    let row = map.level(name).ok_or(NO_LEVEL)?;
    let files = files();
    let file = files.open(&files.path_in(c"$level$", b"level.ai")).ok_or(c"Cannot open level.ai")?;
    let level = OwnedLevel::read(file)?;
    map.play(row.id);
    let table = map.table(row.id).and_then(table_header).ok_or(c"cross_table doesn't correspond to the AI-map")?;
    if { table.level_guid } != level.guid() {
        return Err(c"cross_table doesn't correspond to the AI-map");
    }
    if { table.game_guid } != map.header.guid {
        return Err(c"graph doesn't correspond to the cross table");
    }
    let (cells, expected) = (level.count(), { table.level_vertex_count });
    if cells != expected {
        let name = show(name);
        crate::configs::log(format!(
            "! [spawn_overlays] level '{name}': levels\\{name}\\level.ai has {cells} AI nodes but the game graph was built for {expected}, with the same GUID; the level files and the spawn are different builds"
        ).as_bytes());
    }
    if row.guid != level.guid() {
        return Err(c"graph doesn't correspond to the AI-map");
    }
    level.id.store(row.id.into(), Ordering::Relaxed);
    Ok(Box::new(level))
}

/// Loads the cells of a level of the map, which is played from now on, and the points of paths get their cells.
///
/// # Safety
/// [`leave`] was called since the last time.
pub(crate) unsafe fn begin(name: &[u8]) -> Result<(), &'static CStr> {
    let level = Box::into_raw(play(name)?);
    forget_engine();
    HERE.level.store(level, Ordering::Release);
    super::paths_ffi::xr_rs_ways_resolve();
    Ok(())
}

/// The level is over, if there was one.
///
/// # Safety
/// The level came from [`begin`], and nobody uses it any more.
pub(crate) unsafe fn leave() {
    crate::doors::leave();
    let level = HERE.level.swap(null_mut(), Ordering::AcqRel);
    if !level.is_null() {
        drop(Box::from_raw(level));
    }
    forget_engine();
}

/// [`begin`], for `oracle/spawns`. The answer is what is wrong, or null.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_here_play(name: *const core::ffi::c_char) -> *const core::ffi::c_char {
    begin(CStr::from_ptr(name).to_bytes()).err().map_or(core::ptr::null(), CStr::as_ptr)
}

#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_here_leave() {
    leave();
}

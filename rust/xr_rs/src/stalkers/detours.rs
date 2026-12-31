//! How a stalker goes around what stands in his way: what cells a thing covers (`ai_obstacle`), the things that he knows
//! and those that he goes around (`obstacles_query`, `static_obstacles_avoider`), and how he looks for a way until
//! nothing is in it (`stalker_movement_manager_obstacles`, `moving_objects::query_action_static`).
//!
//! That NPCs wait for each other (`moving_objects_dynamic.cpp`, `dynamic_obstacles_avoider`) is switched off in every
//! version that people play, so it is not here. The paths themselves are in [`Journey`].
//!
//! The game calls back while it is asked: a path that is made anew comes here again. Nothing is borrowed then.

use crate::crc::crc32c_raw;
use crate::math::scalar::i_floor;
use crate::math::{Matrix, Vec3, EPS};
use crate::navigation::ffi::{with, CLevel};
use crate::navigation::journey::Journey;
use crate::navigation::level_graph::LevelGraph;
use crate::navigation::obstacles::{blocked_cells, is_near, join_all};
use crate::navigation::steering_ffi::CNpc;
use crate::navigation::ways_ffi::OwnedLevel;
use crate::stop::{if_thrown, until_thrown};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::mem::swap;
use core::ptr::{null, null_mut};

/// He looks so far ahead, in seconds, in steps of this length.
const AHEAD: f32 = 1.0;
const STEP: f32 = 0.5;
/// If something is in his way, he goes around all that is so much further away too.
const MORE: f32 = 2.0;
/// Things that moved count within this distance. In the first second of the game only near ones do.
const FAR: f32 = 100.0;
const NEAR: f32 = 2.0;
const FIRST_SECOND: f32 = NEAR + 1000.0;
/// What is further away from him is forgotten when he goes elsewhere.
const KEEPS: f32 = 5.0;
const ANYWHERE: f32 = 10000.0;
/// If there was no way, he walks on without looking for so long.
const PAUSE: u32 = 1000;

/// The cells that a thing covers.
#[derive(Default)]
pub struct Footprint {
    cells: RefCell<Vec<u32>>,
    crc: Cell<u32>,
    /// Has it not moved since they were found?
    is_current: Cell<bool>,
}

impl Footprint {
    fn look(&self, graph: &LevelGraph, shape: &Matrix) {
        let mut cells = self.cells.borrow_mut();
        cells.clear();
        blocked_cells(graph, shape, &mut cells);
        // Of the bytes of the cells only as many as there are cells, as C++ did
        let bytes = cells.iter().flat_map(|cell| cell.to_le_bytes());
        let bytes: Vec<u8> = bytes.take(cells.len()).collect();
        self.crc.set(if bytes.is_empty() { 0 } else { crc32c_raw(&bytes, u32::MAX) });
    }
}

/// An object of the game (`CGameObject`).
pub(super) type Thing = *const c_void;

/// `obstacles_query`: things, and the cells that they cover together.
#[derive(Clone, Default)]
struct Things {
    /// Each with the crc of its footprint when the cells were found
    all: Vec<(Thing, u32)>,
    cells: Vec<u32>,
    crc: u32,
    is_current: bool,
}

impl Things {
    fn clear(&mut self) {
        self.all.clear();
        self.cells.clear();
        self.crc = 0;
    }

    fn add(&mut self, thing: Thing) {
        if self.all.iter().all(|(known, _)| *known != thing) {
            self.is_current = false;
            self.all.push((thing, u32::MAX));
        }
    }

    /// The thing is gone from the game. The cells stay until the next look.
    fn forget(&mut self, thing: Thing) {
        self.all.retain(|(known, _)| *known != thing);
    }

    /// `compute_area`. Returns whether other cells are covered now.
    fn look(&mut self, game: Game) -> bool {
        let before = self.crc;
        self.is_current = true;
        self.crc = 0;
        for (thing, crc) in &mut self.all {
            *crc = game.footprint(*thing).crc.get();
            self.crc ^= *crc;
        }
        let areas: Vec<_> = self.all.iter().map(|(thing, _)| game.footprint(*thing).cells.borrow()).collect();
        join_all(areas.iter().map(|cells| &cells[..]), &mut self.cells);
        self.crc != before
    }

    fn cells(&mut self, game: Game) -> &[u32] {
        if !self.is_current {
            self.look(game);
        }
        &self.cells
    }

    fn is_as(&mut self, other: &mut Things, game: Game) -> bool {
        self.crc == other.crc && self.cells(game) == other.cells(game)
    }

    /// Has one of them moved that is nearer than `radius`?
    fn has_moved(&self, place: Vec3, radius: f32, game: Game) -> bool {
        self.all.iter().any(|&(thing, crc)| game.footprint(thing).crc.get() != crc && place.distance_to(game.place_of(thing)) < radius)
    }

    fn update(&mut self, place: Vec3, radius: f32, game: Game) -> bool {
        self.has_moved(place, radius, game) && self.look(game)
    }

    /// Adds others. Returns whether there is something new to go around.
    fn learn(&mut self, others: &Things, place: Vec3, radius: f32, game: Game) -> bool {
        for &(thing, _) in &others.all {
            self.add(thing);
        }
        if !self.is_current {
            return self.look(game);
        }
        let has_moved = self.has_moved(place, radius, game);
        if has_moved {
            self.look(game);
        }
        has_moved
    }

    /// Keeps only those that cover a cell nearer than `radius`.
    fn keep_near(&mut self, place: Vec3, radius: f32, game: Game) {
        self.update(place, radius, game);
        let count = self.all.len();
        self.all.retain(|&(thing, _)| game.is_near(&game.footprint(thing).cells.borrow(), place, radius));
        if self.all.len() != count {
            self.look(game);
        }
    }
}

/// What the game is asked and told.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    /// ([`Vec3`], filled in) Where he is, and where he was when the game took note of that last
    Place,
    NotedPlace,
    /// (seconds; [`Vec3`], filled in) Where he will be
    Predict,
    /// How much room he needs (a number)
    Room,
    /// ([`CThing`]) Fills in where it is, or how large
    PlaceOf,
    SizeOf,
    /// Looks for a way: `CMovementManager::build_level_path`
    FindWay,
    /// May he go on, as to the doors?
    AreDoorsReady,
    /// `CMovementManager::update_path`
    UpdateWay,
    /// (does he stand still?) `CMovementManager::move_along_path`
    Follow,
}

#[repr(C)]
pub(super) struct CThing {
    pub(super) thing: Thing,
    pub(super) place: Vec3,
    pub(super) radius: f32,
}

/// The game, for one call.
#[repr(C)]
pub struct CHost {
    ctx: *mut c_void,
    ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, a: u32, thing: *mut c_void) -> u32,
    /// The cells that a thing covers now. Null if the game threw.
    footprint: unsafe extern "C" fn(ctx: *mut c_void, thing: Thing) -> *const Footprint,
    /// What stands around a place that one has to go around, except himself. Valid until it is asked again.
    find: unsafe extern "C" fn(ctx: *mut c_void, middle: *const Vec3, radius: f32, count: *mut u32) -> *const Thing,
    /// The way that he goes, and the zones that he minds
    journey: *const Journey,
    npc: *const CNpc,
    level: *const OwnedLevel,
    now: u32,
    /// The cell where he is
    cell: u32,
    thrown: Cell<i32>,
}

impl CHost {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ctx: *mut c_void, ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, a: u32, thing: *mut c_void) -> u32, footprint: unsafe extern "C" fn(ctx: *mut c_void, thing: Thing) -> *const Footprint, find: unsafe extern "C" fn(ctx: *mut c_void, middle: *const Vec3, radius: f32, count: *mut u32) -> *const Thing, journey: *const Journey, npc: *const CNpc, level: *const OwnedLevel, now: u32, cell: u32) -> Self {
        CHost { ctx, ask, footprint, find, journey, npc, level, now, cell, thrown: Cell::new(0) }
    }
}

#[derive(Clone, Copy)]
struct Game<'a>(&'a CHost);

// SAFETY, for all of these: the host is what `src/xrGame/stalker_movement_manager_obstacles.cpp` makes, and the things
// are those that it gave. Things that go are forgotten first (`Detours::forget`).
impl<'a> Game<'a> {
    fn check(self) {
        if_thrown(self.0.thrown.get() != 0);
    }
    fn ask(self, what: Ask, a: u32, thing: *mut c_void) -> u32 {
        let answer = unsafe { (self.0.ask)(self.0.ctx, what, a, thing) };
        self.check();
        answer
    }
    fn act(self, what: Ask, a: u32) {
        self.ask(what, a, null_mut());
    }
    fn number(self, what: Ask) -> u32 {
        self.ask(what, 0, null_mut())
    }
    fn is(self, what: Ask) -> bool {
        self.number(what) != 0
    }
    fn hand<T>(self, what: Ask, a: u32, mut thing: T) -> T {
        self.ask(what, a, (&raw mut thing).cast());
        thing
    }

    fn journey(self) -> &'a Journey {
        unsafe { &*self.0.journey }
    }
    /// The cell to which he goes
    fn target(self) -> u32 {
        self.journey().level().dest()
    }

    fn place(self) -> Vec3 {
        self.hand(Ask::Place, 0, Vec3::default())
    }
    fn footprint(self, thing: Thing) -> &'a Footprint {
        let footprint = unsafe { (self.0.footprint)(self.0.ctx, thing) };
        self.check();
        unsafe { &*footprint }
    }
    fn about(self, what: Ask, thing: Thing) -> CThing {
        self.hand(what, 0, CThing { thing, place: Vec3::default(), radius: 0.0 })
    }
    fn place_of(self, thing: Thing) -> Vec3 {
        self.about(Ask::PlaceOf, thing).place
    }
    fn find(self, middle: Vec3, radius: f32) -> Vec<Thing> {
        let mut count = 0;
        let things = unsafe { (self.0.find)(self.0.ctx, &middle, radius, &mut count) };
        self.check();
        if count == 0 {
            Vec::new()
        } else {
            unsafe { core::slice::from_raw_parts(things, count as usize) }.to_vec()
        }
    }
    fn is_near(self, cells: &[u32], place: Vec3, radius: f32) -> bool {
        unsafe { with((*self.0.level).view(), |graph| is_near(graph, cells, place, radius)) }
    }
}

/// What one stalker goes around.
#[derive(Default)]
pub struct Detours {
    /// What was in his way just now, and the time before
    found: RefCell<Things>,
    found_before: RefCell<Things>,
    /// All that he knows of
    known: RefCell<Things>,
    /// What his way goes around
    avoided: RefCell<Things>,
    /// `found`, when a way was put aside
    found_aside: RefCell<Things>,
    has_way_aside: Cell<bool>,
    needs_new_way: Cell<bool>,
    has_failed: Cell<bool>,
    failed_at: Cell<u32>,
    target: Cell<u32>,
}

impl Detours {
    pub(super) fn new() -> Self {
        Detours { target: Cell::new(u32::MAX), ..Detours::default() }
    }

    /// `move_along_path`
    fn go(&self, game: Game) {
        if !game.is(Ask::AreDoorsReady) {
            game.act(Ask::Follow, 1);
            return;
        }
        if game.0.now >= self.failed_at.get().wrapping_add(PAUSE) && game.journey().moves() {
            self.look_ahead(game.hand(Ask::NotedPlace, 0, Vec3::default()), game.hand(Ask::Predict, AHEAD.to_bits(), Vec3::default()), game);
            self.decide(true, game);
            if self.needs_new_way.get() {
                // Over the level, and then the smooth one
                game.journey().level().outdate();
                for _ in 0..2 {
                    game.journey().hurry();
                    game.act(Ask::UpdateWay, 0);
                }
            }
        }
        game.act(Ask::Follow, 0);
    }

    /// `static_obstacles_avoider::on_before_query`, `moving_objects::query_action_static`: what is in his way between
    /// two places? If there is something, he goes around all that is near.
    fn look_ahead(&self, start: Vec3, end: Vec3, game: Game) {
        self.found.swap(&self.found_before);
        self.found.borrow_mut().clear();
        self.needs_new_way.set(false);

        let middle = start.average(end);
        let radius = end.distance_to(middle);
        let things = game.find(middle, radius + EPS);
        if !things.is_empty() && is_blocked(end, &things, game) {
            let things = game.find(middle, radius + MORE + EPS);
            let mut found = self.found.borrow_mut();
            things.into_iter().for_each(|thing| found.add(thing));
        }
    }

    /// `static_obstacles_avoider::process_query`: takes note of what was found. `is_walking`: he may take another way.
    /// Can he go on? That is only asked while he looks for a way.
    fn decide(&self, is_walking: bool, game: Game) -> bool {
        if !self.has_found_more(game) {
            if is_walking {
                self.refresh(game);
            }
            return true;
        }
        let is_up_to_date = !is_walking || self.is_up_to_date(game);
        let radius = if is_walking { attention(game) } else { 0.0 };
        if !self.known.borrow_mut().learn(&self.found.borrow(), game.place(), radius, game) {
            if is_up_to_date {
                self.avoid_known();
            }
            if is_walking {
                self.refresh(game);
            }
            return true;
        }
        if !self.is_way_around(&self.known, game) {
            if is_walking {
                self.refresh(game);
            }
            return false;
        }
        self.avoid_known();
        self.needs_new_way.set(true);
        true
    }

    /// `new_obstacles_found`
    fn has_found_more(&self, game: Game) -> bool {
        let mut found = self.found.borrow_mut();
        !found.all.is_empty() && !found.cells(game).is_empty() && (!found.is_as(&mut self.found_before.borrow_mut(), game) || self.has_failed.get())
    }

    /// Does he go around all that he knows?
    fn is_up_to_date(&self, game: Game) -> bool {
        self.avoided.borrow_mut().is_as(&mut self.known.borrow_mut(), game)
    }

    fn avoid_known(&self) {
        self.avoided.borrow_mut().clone_from(&self.known.borrow());
    }

    /// `can_build_restricted_path`
    fn is_way_around(&self, things: &RefCell<Things>, game: Game) -> bool {
        let cells = things.borrow_mut().cells(game).to_vec();
        // SAFETY: see `Game`. Searches wait for each other, and only they look at what is closed.
        let is_there = unsafe { game.journey().is_way_around(game.0.level, &*game.0.npc, game.0.cell, &cells) };
        self.has_failed.set(!is_there);
        is_there
    }

    /// `refresh_objects`: has something that he goes around moved?
    fn refresh(&self, game: Game) {
        let radius = attention(game);
        let mut before = {
            let mut avoided = self.avoided.borrow_mut();
            if !avoided.has_moved(game.place(), radius, game) {
                return;
            }
            let before = avoided.clone();
            if !avoided.look(game) {
                return;
            }
            before
        };
        if !self.is_way_around(&self.avoided, game) {
            swap(&mut *self.avoided.borrow_mut(), &mut before);
            if self.is_up_to_date(game) {
                self.known.borrow_mut().look(game);
            }
            return;
        }
        self.known.borrow_mut().update(game.place(), radius, game);
        self.needs_new_way.set(true);
    }

    /// `build_level_path`: looks for ways until nothing is in his way. If there is none around it all, he forgets it
    /// once.
    fn find_way(&self, game: Game) {
        if self.target.get() != game.target() {
            for things in [&self.known, &self.avoided] {
                things.borrow_mut().keep_near(game.place(), KEEPS, game);
            }
        }
        self.failed_at.set(0);
        self.has_failed.set(false);
        self.has_way_aside.set(game.journey().set_aside());
        if self.has_way_aside.get() {
            self.found_aside.borrow_mut().clone_from(&self.found.borrow());
        }
        self.known.borrow_mut().clone_from(&self.avoided.borrow());
        self.known.borrow_mut().update(game.place(), ANYWHERE, game);

        let mut has_forgotten = false;
        while !self.has_failed.get() {
            game.act(Ask::FindWay, 0);
            // Only once. After that he takes any way, as far as he found one then.
            if game.journey().level().has_failed() && !has_forgotten {
                has_forgotten = true;
                self.clear(game);
                game.act(Ask::FindWay, 0);
                if game.journey().level().has_failed() {
                    break;
                }
            }
            if self.is_way_free(game) {
                break;
            }
        }
        self.target.set(game.target());
    }

    fn clear(&self, game: Game) {
        for things in [&self.found_before, &self.found, &self.known, &self.avoided, &self.found_aside] {
            things.borrow_mut().clear();
        }
        game.journey().forget_failure();
        game.journey().level().forget_no_way();
    }

    /// `simulate_path_navigation`: walks along the way in his mind. Is nothing there that it does not go around yet?
    fn is_way_free(&self, game: Game) -> bool {
        let journey = game.journey();
        let (mut place, mut point) = (game.place(), 0);
        let mut before = place;
        while !journey.smooth().is_over_at(!journey.smooth().is_patrol(), point) {
            self.look_ahead(place, before, game);
            if !self.decide(false, game) {
                self.failed_at.set(game.0.now);
                self.has_failed.set(true);
                if self.has_way_aside.get() {
                    journey.take_back();
                    self.found_aside.swap(&self.found);
                }
                return false;
            }
            if self.needs_new_way.get() {
                return false;
            }
            before = place;
            (place, point) = journey.walk(place, point);
        }
        true
    }

    /// `remove_links`
    fn forget(&self, thing: Thing) {
        for things in [&self.found, &self.known, &self.avoided, &self.found_before] {
            things.borrow_mut().forget(thing);
        }
    }
}

/// `refresh_radius`
fn attention(game: Game) -> f32 {
    if (game.0.now as f32) < FIRST_SECOND {
        NEAR
    } else {
        FAR
    }
}

/// `collided_static`: does he touch one of them on the way to `end`?
fn is_blocked(end: Vec3, things: &[Thing], game: Game) -> bool {
    let start = game.hand(Ask::NotedPlace, 0, Vec3::default());
    let room = f32::from_bits(game.number(Ask::Room));
    let is_hit = |at: Vec3| things.iter().any(|&thing| game.place_of(thing).distance_to(at) <= game.about(Ask::SizeOf, thing).radius + room);
    let steps = i_floor(end.distance_to(start) / STEP + 0.5) as u32;
    (0..steps).any(|i| {
        is_hit(if i == 0 {
            start
        } else if i + 1 == steps {
            end
        } else {
            game.hand(Ask::Predict, (i as f32 * STEP).to_bits(), Vec3::default())
        })
    })
}

/// The entries for `src/xrGame/xr_rs_stalker_detours.h`.
///
/// # Safety
/// The footprints and detours are from the entries that make them, and every pointer is good for the call.
#[allow(clippy::missing_safety_doc)]
pub(crate) mod ffi {
    use super::*;
    use crate::game_settings::ps_ai_walk_around_vehicles;
    use crate::gear::shapes;
    use crate::graphics::hands::{self as models, Bones};

    #[no_mangle]
    pub extern "C" fn xr_rs_footprint_new() -> *mut Footprint {
        Box::into_raw(Box::default())
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_footprint_free(footprint: *mut Footprint) {
        drop(Box::from_raw(footprint));
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_footprint_moved(footprint: &Footprint) {
        footprint.is_current.set(false);
    }

    /// `ai_obstacle`: the footprint of a thing with a model as it is now, half a cell larger all around. It is looked at if it has moved.
    #[no_mangle]
    pub unsafe extern "C-unwind" fn xr_rs_footprint_now(footprint: &Footprint, bones: Bones, world: &Matrix, level: *const CLevel) -> *const Footprint {
        if !footprint.is_current.replace(true) {
            let seen = (0..models::bone_count(bones))
                .filter(|&bone| models::is_seen(bones, bone))
                .map(|bone| shapes::Bone { bone: models::bone_now(bones, bone).read_unaligned(), shape: models::cube(bones, bone).read_unaligned() });
            with(level, |graph| {
                let half = 1.0 * graph.header.cell_size * 0.5;
                footprint.look(graph, &shapes::around_bones(world, seen, Vec3::new(half, half, half), ps_ai_walk_around_vehicles.get() != 0))
            });
        }
        footprint
    }

    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_detours_forget(detours: &Detours, thing: Thing) {
        detours.forget(thing);
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_detours_go(detours: &Detours, host: &CHost) {
        until_thrown(|| detours.go(Game(host)));
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_detours_find_way(detours: &Detours, host: &CHost) {
        until_thrown(|| detours.find_way(Game(host)));
    }
    /// The cells that his way goes around. Valid until he goes or looks for a way.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_detours_cells(detours: &Detours, host: &CHost, count: &mut u32) -> *const u32 {
        let mut found = null();
        *count = 0;
        until_thrown(|| {
            let mut avoided = detours.avoided.borrow_mut();
            let cells = avoided.cells(Game(host));
            (found, *count) = (cells.as_ptr(), cells.len() as u32);
        });
        found
    }
}

//! `CMovementManager` and `CRestrictedObject`: how somebody comes along the way that [`super::journey`] knows, and which zones keep
//! it from going somewhere. Declared for C++ in `src/xrGame/xr_rs_movement.h`.
//!
//! Another thread may build the way while the game looks at it, see [`super::journey`]. A script that fails is thrown through here,
//! so nothing is borrowed while the game is asked.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // Every movement is from `xr_rs_movement_new`, and what it goes on is loaded.

use super::detail_path::Point;
use super::ffi::with;
use super::habits::{Habits, Usual, Which};
use super::here;
use super::following::{go_along, is_length_at_least, predict, stride};
use super::journey::{Journey, Step, Talk, Walker, PATH_COMPLETED, PATH_VERIFICATION};
use super::patrol::{Choice, Npc};
use super::paths::Way;
use super::smooth_way::SmoothWay;
use super::steering::Spot;
use super::steering_ffi::CNpc;
use super::ways_ffi::OwnedLevel;
use super::whole_map::Map;
use super::zones::Shared as Zones;
use super::zones_ffi::*;
use crate::configs::{log, stop, Config};
use crate::creatures;
use crate::alife::game::{life, life_of};
use crate::alife::life::List;
use crate::area;
use crate::engine_device;
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeMonsterAbstractFields, ALifeObjectFields, AbstractFields, Entity, List as CList, Terrain};
use crate::entities::terrain;
use crate::grass::xr_rs_grass_follow;
use crate::ground::Place;
use crate::game_settings::{
    monsterStuckFix, movement_manager_move_along_path_query_pos_threshold as SEARCH_AGAIN_AFTER,
    movement_manager_move_along_path_query_pos_threshold_sqr as SEARCH_AGAIN_AFTER_SQR, RESTRICTION_REBUILD_SMOOTH_FRAMES,
};
use crate::leftovers::rules::Body as Neck;
use crate::math::scalar::is_zero;
use crate::math::{Sphere, Vec3, EPS, EPS_L, EPS_S};
use crate::object::Object;
use crate::physics::mover::Mover;
use crate::rules::sight::Turn;
use crate::scripts::calls::{Callback, Function};
use crate::scripts::engine::engine;
use crate::scripts::errors::Kind as Sort;
use crate::scripts::lua::State;
use crate::whole;
use core::cell::{Cell, UnsafeCell};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;

const NOWHERE: u32 = u32::MAX;
/// `DISTANCE_PHISICS_ENABLE_CHARACTERS`
const NEAR: f32 = 2.0;
/// So far from the path the physics may be
const PRECISION: f32 = 0.5;

/// `SBoneRotation`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Turning {
    now: [f32; 3],
    wanted: [f32; 3],
    speed: f32,
}

/// `SMovement`: C++ reads the public part of it and sets some.
#[repr(C)]
pub struct Movement {
    journey: *const Journey,
    npc: CNpc,
    body: Cell<Turning>,
    /// `CRestrictedObject::is_actual`: does its way mind the zones that it has now?
    minds_zones: Cell<bool>,

    owner: Object,
    habits: Cell<&'static dyn Habits>,
    /// Where it may be in the game: which kinds of places fit
    terrains: UnsafeCell<Vec<Terrain>>,
    /// A script that says whether it goes on past a point of its patrol
    asks: UnsafeCell<Callback>,
    /// The names of its zones, as they were when C++ asked for them last
    zone_names: UnsafeCell<[CString; 4]>,
    /// Its place among those who bend the grass, and when it was there
    in_grass: UnsafeCell<(u8, u32)>,
    /// The patrol path, and its name
    path: Cell<*const Way>,
    path_name: UnsafeCell<CString>,
    /// Whether something solid is near, and where that was looked for
    is_near: Cell<bool>,
    looked_at: Cell<Vec3>,
}

/// `CAI_ObjectLocation`: where an object is on the level, and in the game
#[repr(C)]
pub struct Whereabouts {
    cell: u32,
    point: u16,
}

const _: () = assert!(size_of::<Whereabouts>() == 8);

fn text(name: *const c_char) -> String {
    if name.is_null() {
        return String::new();
    }
    // SAFETY: a text of the game
    unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
}

// ---- what the ways ask, see `CNpc` ----

unsafe fn of<'a>(movement: *mut c_void) -> &'a Movement {
    &*movement.cast()
}
extern "C" fn allow_place(movement: *mut c_void, place: *const Vec3) -> i32 {
    // SAFETY: as `CNpc` says, for all of these
    unsafe { of(movement).may_stand(place.read_unaligned(), EPS_L) }.into()
}
extern "C" fn allow_cell(movement: *mut c_void, cell: u32) -> i32 {
    unsafe { of(movement).may_enter(cell, EPS_L) }.into()
}
extern "C" fn nearest(movement: *mut c_void, place: *const Vec3, found: *mut Vec3) -> u32 {
    unsafe { of(movement).nearest(place, found) }
}
extern "C" fn straight(movement: *mut c_void, cell: u32, from: *const Vec3, to: *const Vec3) -> u32 {
    unsafe {
        let me = of(movement);
        let (from, to) = (from.read_unaligned(), to.read_unaligned());
        me.close_between(from, to);
        let found = super::cells_ffi::xr_rs_cells_straight(&*me.level(), cell, &from, &to);
        me.open(false);
        found
    }
}
extern "C" fn no_cover(_: *mut c_void, _: *const Vec3, _: *mut Spot) -> i32 {
    0
}
extern "C" fn unreachable(_: *mut c_void, _: *const Vec3) -> u32 {
    NOWHERE
}
extern "C" fn close(movement: *mut c_void, from: u32, to: u32, is_only_zones: bool) {
    unsafe { of(movement).close(from, to, is_only_zones) }
}
extern "C" fn open(movement: *mut c_void, is_only_zones: bool) {
    unsafe { of(movement).open(is_only_zones) }
}

/// Which way of a patrol it takes
struct Patrolling<'a>(&'a Movement);

impl Npc for Patrolling<'_> {
    fn may_enter(&mut self, position: &Vec3) -> bool {
        // SAFETY: as for the whole file
        unsafe { self.0.may_stand(*position, EPS_L) }
    }
    fn draw(&mut self, max: f32) -> f32 {
        creatures::random().rand_f_max(max)
    }
}

impl Movement {
    pub(crate) fn journey(&self) -> &Journey {
        // SAFETY: from `xr_rs_movement_new`, and it goes with this
        unsafe { &*self.journey }
    }

    pub(crate) fn smooth(&self) -> &SmoothWay {
        self.journey().smooth()
    }

    pub(crate) fn owner(&self) -> Object {
        self.owner
    }

    pub(super) fn habits(&self) -> &'static dyn Habits {
        self.habits.get()
    }

    pub(crate) fn body(&self) -> *mut Turn {
        self.body.as_ptr().cast()
    }

    /// From now on it does as they say. They stay as long as it does.
    pub(crate) fn takes_habits(&self, habits: &'static dyn Habits) {
        self.habits.set(habits);
    }

    pub(crate) fn terrains(&self) -> &[Terrain] {
        // SAFETY: it changes only when it comes, before it looks for a way.
        unsafe { &*self.terrains.get() }
    }

    /// `can_use_distributed_computations`: `may` says whether the game lets other threads do such things
    pub(crate) fn may_defer(&self, may: bool) -> bool {
        monsterStuckFix.get() == 0 && !self.journey().is_at_once() && may
    }

    /// `set_level_dest_vertex`, whatever its habits are
    pub(crate) unsafe fn go_to_cell(&self, cell: u32) {
        if with((*self.level()).view(), |graph| graph.valid(cell)) {
            self.journey().go_to_cell(cell);
        } else {
            log(format!("! [CMovementManager::set_level_dest_vertex] ignoring invalid level vertex id [{cell}] for object [{}]", self.name()).as_bytes());
        }
    }

    /// Without a script it goes on.
    pub(super) unsafe fn asks_script(&self, point: u32) -> bool {
        Callback::ask::<bool>(self.asks.get(), (f64::from(point),)).unwrap_or(true)
    }

    /// The zones in its record count, those with a name and those of the simulation.
    pub(crate) unsafe fn comes(&self, record: Entity) {
        let (monster, creature) = (record.of::<ALifeMonsterAbstractFields>(), record.of::<ALifeCreatureAbstractFields>());
        let names = [&monster.out_space_restrictors, &monster.in_space_restrictors].map(|names| names.c_text());
        let more = [&creature.out_restrictions, &creature.in_restrictions].map(|zones| named(zones.all(), |id| name_of_ours(id)));
        xr_rs_zones_welcome(self.zones(), self.now(), self.owner.id(), &names, &[CNamedList::of(&more[0]), CNamedList::of(&more[1])]);
        self.mind_zones(true);
    }

    unsafe fn now(&self) -> u32 {
        (*engine_device::data()).time.global_ms
    }

    /// Zones to stay in and to keep out of, from now on or no more
    pub(crate) unsafe fn change_zones(&self, zones: [&[u16]; 2], starts: bool) {
        if zones.iter().all(|zones| zones.is_empty()) {
            return;
        }
        let all = zones.map(|zones| named(zones, |id| name_here(id)));
        let mut told = Told { who: self, event: if starts { ADD_ZONE } else { REMOVE_ZONE } };
        let lists = [CNamedList::of(&all[0]), CNamedList::of(&all[1])];
        xr_rs_zones_mind(self.zones(), self.now(), self.owner.id(), &lists, starts, (&raw mut told).cast(), tell);
        self.mind_zones(false);
    }

    /// How its body is turned to the side, and up or down
    pub(crate) fn is_turned(&self) -> (f32, f32) {
        let [yaw, pitch, _] = self.body.get().now;
        (yaw, pitch)
    }

    /// Where it may go
    pub(crate) fn npc(&self) -> &CNpc {
        &self.npc
    }

    pub(crate) unsafe fn level(&self) -> *const OwnedLevel {
        here::played()
    }

    unsafe fn zones<'a>(&self) -> &'a Zones {
        here::restrictions()
    }

    fn name(&self) -> String {
        text(self.owner.name().c_str().map_or(null(), CStr::as_ptr))
    }

    /// Of `CCustomMonster::Exec_Look`: it turns to where it wants to look. Its head has another speed up and down.
    pub(crate) fn turns(&self, time: f32, pitch_speed: f32) {
        let mut body = self.body.get();
        let mut neck = Neck { now: [body.now[0], body.now[1]], to: [body.wanted[0], body.wanted[1]] };
        neck.turn([body.speed, pitch_speed], time);
        body.now[..2].copy_from_slice(&neck.now);
        body.wanted[..2].copy_from_slice(&neck.to);
        self.body.set(body);
    }

    /// `enable_movement`
    pub(crate) fn enable(&self, yes: bool) {
        self.journey().enable(yes, self.owner.position());
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.journey().is_enabled()
    }

    /// It has turned there already.
    pub(crate) fn faces(&self, yaw: f32, pitch: f32) {
        let mut body = self.body.get();
        (body.now[0], body.now[1]) = (yaw, pitch);
        (body.wanted[0], body.wanted[1]) = (yaw, pitch);
        self.body.set(body);
    }

    /// Of `CCustomMonster::net_Spawn`: on where he was going, if his zones allow it. `here` and `next`: points of the game. Returns
    /// the cell to go to: he stays, or goes to the nearest place where he may be. [`NOWHERE`] if there is none.
    pub(crate) unsafe fn first_goal(&self, at: &mut Whereabouts, here: u32, next: u32) -> u32 {
        let points = here::map().expect("the game has its graph").graph();
        let is_known = |point: u32| (point as usize) < points.vertices().len();
        if is_known(here) {
            at.point = here as u16;
        }
        let level = here::level(|_, id| id).unwrap_or(0);
        if is_known(next) {
            let next_one = points.vertex(next);
            if u32::from(next_one.level_id()) == level && self.may_enter(next_one.level_vertex_id(), EPS_L) {
                self.journey().go_to_point(next);
            }
        }
        if self.may_enter(at.cell, EPS_L) {
            return at.cell;
        }
        let mut place = Vec3::ZERO;
        let cell = self.nearest(&with((*self.level()).view(), |graph| graph.position(at.cell)), &mut place);
        if cell == NOWHERE || !self.may_enter(cell, EPS_L) {
            return NOWHERE;
        }
        self.smooth().go_to(place);
        cell
    }

    // ---- zones ----

    pub(crate) unsafe fn may_stand(&self, place: Vec3, radius: f32) -> bool {
        xr_rs_zones_allow(self.zones(), self.level(), self.now(), self.owner.id(), &Sphere { p: place, r: radius }) != 0
    }

    pub(crate) unsafe fn may_enter(&self, cell: u32, radius: f32) -> bool {
        xr_rs_zones_allow_cell(self.zones(), self.level(), self.now(), self.owner.id(), cell, radius) != 0
    }

    pub(crate) unsafe fn nearest(&self, place: *const Vec3, found: *mut Vec3) -> u32 {
        let (place, mut result) = (place.read_unaligned(), found.read_unaligned());
        let cell = xr_rs_zones_nearest(self.zones(), self.level(), self.now(), self.owner.id(), &place, &mut result);
        found.write_unaligned(result);
        cell
    }

    unsafe fn avoided(&self) -> (*const u32, u32) {
        self.habits().avoids()
    }

    /// `add_border`: keeps searches between two cells inside its zones, and out of what it goes around
    pub(crate) unsafe fn close(&self, from: u32, to: u32, is_only_zones: bool) {
        xr_rs_zones_close_border(self.zones(), self.level(), self.now(), self.owner.id(), from, None);
        if !is_only_zones {
            let (cells, count) = self.avoided();
            xr_rs_level_close_cells(self.level(), cells, count, from, to);
        }
    }

    /// The same between two places
    unsafe fn close_between(&self, from: Vec3, to: Vec3) {
        xr_rs_zones_close_border(self.zones(), self.level(), self.now(), self.owner.id(), NOWHERE, Some(&from));
        let (cells, count) = self.avoided();
        xr_rs_level_close_cells_between(self.level(), cells, count, &from, &to);
    }

    /// `remove_border`
    pub(crate) unsafe fn open(&self, is_only_zones: bool) {
        xr_rs_zones_open_border(self.zones(), self.level(), self.owner.id());
        if !is_only_zones {
            let (cells, count) = self.avoided();
            xr_rs_level_open_cells(self.level(), cells, count);
        }
    }

    /// `actual`
    unsafe fn mind_zones(&self, yes: bool) {
        self.minds_zones.set(yes);
        if !yes {
            self.habits().zones_changed(self);
        }
    }

    /// Tells the server that a zone counts for it from now on, or not any more.
    unsafe fn tell_server(&self, event: u16, zone: Option<u16>, kind: u32) {
        let mut packet = creatures::event(event, self.owner.id());
        if let Some(zone) = zone {
            creatures::put(packet.w_u16(zone));
        }
        creatures::put(packet.w_u32(kind));
        creatures::send(packet);
    }

    /// `on_restrictions_change`
    pub(super) unsafe fn zones_changed(&self) {
        self.journey().zones_changed(RESTRICTION_REBUILD_SMOOTH_FRAMES.get() as u32);
        self.undefer(Which::Level);
        self.undefer(Which::Smooth);
    }

    // ---- the way ----

    unsafe fn undefer(&self, which: Which) {
        self.journey().set_waits(false);
        self.habits().defer(self, which, false);
    }

    /// Calls `f` with who it is and where.
    unsafe fn walks<R>(&self, f: impl FnOnce(&Walker) -> R) -> R {
        let level_id = here::level(|_, id| id).unwrap_or(0);
        let level = (*here::played()).view();
        let Place { cell, point } = *self.owner.stands_on();
        let game_vertex = u32::from(point);
        let is_between_levels = self.journey().goes_between_levels();
        let terrains: Vec<[u8; 4]> = if is_between_levels {
            self.terrains().iter().map(|terrain| core::array::from_fn(|i| terrain.0.at(i))).collect()
        } else {
            Vec::new()
        };
        f(&Walker {
            level,
            game: if is_between_levels { here::map().map_or(null(), |map| map.game().view()) } else { null() },
            game_vertex,
            cell,
            place: self.owner.position(),
            direction: Vec3::from_hp(-self.body.get().now[0], 0.0),
            npc: &self.npc,
            are_zones_actual: self.minds_zones.as_ptr(),
            terrains: terrains.as_ptr(),
            terrain_count: terrains.len() as u32,
            level_id,
            now: self.now(),
        })
    }

    /// For one frame
    unsafe fn look_ahead(&self) {
        let journey = self.journey();
        if journey.is_enabled() && journey.state() != PATH_VERIFICATION && journey.state() != PATH_COMPLETED {
            self.update();
        }
        journey.count_frame();
    }

    /// `update_path`
    unsafe fn update(&self) {
        let journey = self.journey();
        if !journey.is_enabled() || journey.waits() {
            return;
        }
        let mut talk = Talk::new(journey);
        // A script may move it in between.
        while self.walks(|himself| journey.go_on(himself, &mut talk)) {
            let (step, value) = talk.question();
            let answer = self.carry_out(step, value);
            talk.answer(answer);
        }
        journey.set_at_once(false);
    }

    unsafe fn carry_out(&self, step: Step, value: u32) -> u32 {
        let journey = self.journey();
        match step {
            Step::MayDeferLevelWay => return self.habits().may_defer(self, Which::Level).into(),
            Step::MayDeferSmoothWay => return self.habits().may_defer(self, Which::Smooth).into(),
            Step::DoesPatrolGoOn => return self.habits().goes_on(self, journey.patrol().at()).into(),
            Step::ReportNoGameWay => {
                if tells_no_way(self.owner) {
                    self.report_no_way();
                }
            }
            Step::Teleport => self.teleport(value),
            Step::ReportBadCell => {
                log(format!("! [CMovementManager::process_game_path::ePathStateBuildLevelPath] cannot build path, invalid dest_level_vertex_id {value}, object {}", self.name()).as_bytes())
            }
            Step::ReportBadAllowedCell => log(
                format!("! [CMovementManager::process_game_path::ePathStateBuildLevelPath] cannot build path after accessible_nearest check, invalid dest_level_vertex_id {value}, object {}", self.name())
                    .as_bytes(),
            ),
            Step::ChoosePatrolPoint => self.choose_point(),
            Step::DeferLevelWay => {
                // Before it waits, or it might do so for ever
                if self.now() >= journey.retry_at() {
                    journey.set_waits(true);
                    self.habits().defer(self, Which::Level, true);
                }
            }
            Step::DeferSmoothWay => {
                journey.set_waits(true);
                self.habits().defer(self, Which::Smooth, true);
            }
            Step::BuildLevelWay => self.habits().build_level_way(self),
            Step::BuildSmoothWay => self.build_smooth_way(),
        }
        0
    }

    pub(crate) unsafe fn build_level_way(&self) {
        if self.walks(|himself| self.journey().build_level_way(himself)) {
            self.habits().is_built();
            self.journey().smooth_way_built();
        }
    }

    pub(crate) unsafe fn build_smooth_way(&self) {
        self.walks(|himself| self.journey().build_smooth_way(himself));
        self.habits().is_built();
        self.journey().smooth_way_built();
    }

    /// `show_game_path_info`
    unsafe fn report_no_way(&self) {
        let Some(graph) = here::map().map(Map::graph) else { return };
        let say = |line: String| log(line.as_bytes());
        let point = |id: u32| {
            let place = { graph.vertex(id).level_point };
            format!("[{:.6}][{:.6}][{:.6}]", place.x, place.y, place.z)
        };
        let mask = |mask: [u8; 4]| mask.map(|part| format!("[{part}]")).concat();
        let here = u32::from((*self.owner.stands_on()).point);
        let target = self.journey().game().dest() & 0xffff;
        say(format!("! Cannot build GAME path! (object {})", self.name()));
        let level = crate::the_level::name();
        // SAFETY: a text of the level that is played
        let level = if level.is_null() { "".into() } else { unsafe { CStr::from_ptr(level) }.to_string_lossy() };
        say(format!("! CURRENT LEVEL : {level}"));
        say(format!("! CURRENT game point position : {}", point(here)));
        if target as usize >= graph.vertices().len() {
            return say(format!("! TARGET game vertex is invalid : [{target}]"));
        }
        say(format!("! TARGET LEVEL : {}", here::map().and_then(|map| map.level_of_id(graph.vertex(target).level_id().into())).map_or("".into(), |level| level.name.to_string_lossy())));
        say(format!("! TARGET  game point position : {}", point(target)));
        say(format!("! Target point mask {}", mask(graph.vertex(target).terrain)));
        let own = self.terrains();
        say(format!("! Object masks ({}) :", own.len()));
        for terrain in own {
            say(format!("!   {}", mask(core::array::from_fn(|i| terrain.0.at(i)))));
        }
    }

    unsafe fn teleport(&self, to: u32) {
        let Some(graph) = here::map().map(Map::graph) else { return };
        let to = to & 0xffff;
        let (cell, place) = (graph.vertex(to).level_vertex_id(), { graph.vertex(to).level_point });
        let mut packet = creatures::event(TELEPORT, self.owner.id());
        creatures::put(packet.w_u16(to as u16));
        creatures::put(packet.w_u32(cell));
        creatures::put(packet.w_vec3([place.x, place.y, place.z]));
        creatures::send(packet);
    }

    // ---- a patrol ----

    /// `select_point`
    unsafe fn choose_point(&self) {
        let (patrol, level_way) = (self.journey().patrol(), self.journey().level());
        let Some(way) = self.path.get().as_ref() else { return };
        let mut cell = level_way.dest();
        let choice = patrol.choose(&way.path(), self.owner.position(), &mut Patrolling(self), &mut cell);
        if choice == Choice::Nowhere {
            level_way.end_at((*self.owner.stands_on()).cell);
            return;
        }
        level_way.end_at(cell);
        if choice != Choice::Arrived {
            let here = way.path().cell_of(patrol.at());
            if !with((*self.level()).view(), |graph| here.is_some_and(|cell| graph.valid(cell))) {
                let (path, point) = (&*self.path_name.get(), way.name_of(patrol.at()));
                stop(format!("patrol path[{}], point on path [{}],object [{}]", path.to_string_lossy(), point.to_string_lossy(), self.name()).as_bytes());
            }
        }
        if choice == Choice::Goes {
            return;
        }
        self.habits().has_come(self, patrol.at());
        let Some(way) = self.path.get().as_ref() else { return };
        let mut cell = level_way.dest();
        patrol.go_on(&way.path(), &mut Patrolling(self), &mut cell);
        level_way.end_at(cell);
    }

    /// Whether its patrol path has such a point. If not, whoever wrote the script hears of it.
    unsafe fn has_point(&self, point: u32) -> bool {
        let name = self.name();
        let Some(way) = self.path.get().as_ref() else {
            complain(format!("Path not specified (object {name})!"));
            return false;
        };
        if way.path().cell_of(point).is_none() {
            complain(format!("Start point violates path bounds {} (object {name})!", (*self.path_name.get()).to_string_lossy()));
            return false;
        }
        true
    }

    // ---- along it ----

    /// `move_along_path`. `to`: where it is after that
    pub(crate) unsafe fn move_along(&self, body: *mut Mover, to: &mut Vec3, time: f32) {
        let (journey, smooth) = (self.journey(), self.smooth());
        *to = self.owner.position();
        let follow = |speed| {
            let mut at = smooth.at();
            let points = smooth.points();
            crate::physics::mover::xr_rs_mover_follow(body, points.as_ptr().cast(), points.len(), speed, &mut at, PRECISION, &self.owner.position());
            smooth.set_at(at);
        };
        if !journey.moves() {
            journey.set_speed(0.0);
            if Mover::is_awake(body) {
                follow(0.0);
                *to = Mover::at(body);
            }
            self.habits().feels(self, body);
            return;
        }
        if !Mover::is_there(body) || time < EPS {
            return;
        }

        let wanted = journey.wanted_speed();
        let before = smooth.at();
        let mut progress = go_along(smooth.points(), before, *to, wanted, time);
        *to = progress.place;
        if before != progress.at {
            smooth.passes();
            self.habits().passes(before);
        }
        smooth.set_at(progress.at);
        if progress.distance_to_next < EPS_L {
            let count = smooth.points().len() as u32;
            smooth.set_at(if progress.at.wrapping_add(1) < count { progress.at + 1 } else { count.wrapping_sub(1) });
            journey.set_speed(0.0);
            return;
        }

        // Only near something solid the physics moves it.
        if self.looked_at.get().distance_to_sqr(*to) > SEARCH_AGAIN_AFTER_SQR.get() {
            let more = if Mover::is_awake(body) { 0.5 } else { 0.0 };
            self.is_near.set(area::touching(*to, NEAR + SEARCH_AGAIN_AFTER.get() + more).iter().any(|thing| thing.address() != self.owner.address()));
            self.looked_at.set(*to);
        }
        progress.place = *to;
        let stride = stride(&progress, wanted, time);
        *to = stride.place;
        if !Mover::is_on_its_own(body) {
            Mover::push_on(body, stride.velocity);
        }
        if self.is_near.get() {
            let frame = (*engine_device::data()).time.delta;
            if crate::physics::mover::xr_rs_mover_try(body, to, frame) {
                Mover::keep_exact(body);
            } else {
                *to = Mover::at(body);
                follow(wanted);
                self.habits().feels(self, body);
            }
            *to = Mover::at(body);
        } else {
            Mover::put_to_rest(body, *to);
        }
        journey.set_speed(stride.speed);
        if smooth.is_over_at(true, smooth.at()) && !Mover::is_on_its_own(body) {
            Mover::stop(body);
            journey.set_speed(0.0);
        }
    }
}

/// `GE_TELEPORT_OBJECT` and those after it
const TELEPORT: u16 = 10;
const ADD_ZONE: u16 = 11;
const REMOVE_ZONE: u16 = 12;
const REMOVE_ALL_ZONES: u16 = 13;
/// `eRestrictorTypeIn`, `eRestrictorTypeOut`
const KEEPS_OUT: u32 = 4;
const KEEPS_IN: u32 = 5;

// ---- the C interface ----

#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_new(owner: Object) -> *mut Movement {
    let journey = Journey::new();
    journey.keep_smooth(Box::into_raw(Box::new(SmoothWay::new())));
    let movement = Box::into_raw(Box::new(Movement {
        journey: Box::into_raw(Box::new(journey)),
        npc: CNpc::with_borders(null_mut(), allow_place, allow_cell, nearest, straight, no_cover, unreachable, creatures::random(), close, open),
        body: Cell::default(),
        minds_zones: Cell::new(false),
        owner,
        habits: Cell::new(&Usual),
        terrains: Default::default(),
        asks: Default::default(),
        zone_names: Default::default(),
        in_grass: Default::default(),
        path: Cell::new(null()),
        path_name: UnsafeCell::default(),
        is_near: Cell::new(false),
        looked_at: Cell::new(Vec3::new(f32::MAX, f32::MAX, f32::MAX)),
    }));
    (*movement).npc.set_context(movement.cast());
    movement
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_free(movement: *mut Movement) {
    let movement = Box::from_raw(movement);
    let journey = Box::from_raw(movement.journey.cast_mut());
    drop(Box::from_raw((&raw const *journey.smooth()).cast_mut()));
}

/// `reinit`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_begin_again(movement: &Movement) {
    movement.journey().begin_again(movement.owner.position());
    movement.smooth().begin_again();
    movement.path.set(null());
    movement.journey().patrol().begin_again();
    (*movement.asks.get()).clear();
    movement.habits().begins_again();
}

/// `Load`: `section` names the kinds of places where it may be, or has them itself.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_learn_places(movement: &Movement, section: *const c_char) {
    terrain::load(&mut *movement.terrains.get(), whole::lines_of_config(), CStr::from_ptr(section).to_bytes());
}

/// `reload`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_read(movement: &Movement, section: *const c_char) {
    if let Some(own) = (*movement.owner.life()).ini.cast::<crate::engine_core::configs::Ini>().as_ref().and_then(|ini| crate::engine_core::configs::config_of(ini).as_ref()) {
        terrain::load_own(&mut *movement.terrains.get(), own);
    }
    movement.habits().reads(section);
}

/// `net_Destroy`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_go_away(movement: &Movement) {
    movement.undefer(Which::Level);
    movement.undefer(Which::Smooth);
    xr_rs_zones_forget(movement.zones(), movement.now(), movement.owner.id());
}

/// The name of a zone of the simulation, if it is on this level. Null for none
unsafe fn name_of_ours(id: u16) -> *const c_char {
    let Some(map) = here::map().filter(|_| !life().is_null()) else { return null() };
    let Some(zone) = life_of(List::Objects, id) else { return null() };
    let level = map.graph().vertex(zone.of::<ALifeObjectFields>().graph_id.into()).level_id();
    if here::level(|_, played| played == u32::from(level)) != Some(true) {
        return null();
    }
    zone.of::<AbstractFields>().name_replace
}

/// The name of a zone that is on the level now. Null for none
unsafe fn name_here(id: u16) -> *const c_char {
    whole::game().find_any(id).map_or(null(), |zone| zone.name().c_str().map_or(null(), CStr::as_ptr))
}

/// Whether to write into the log that there is no way between levels. A script may forbid it.
unsafe fn tells_no_way(who: Object) -> bool {
    Function::find_for::<bool>(b"_G.CAI_Stalker__PathBuildFailCallback").map_or(true, |f| f.ask((who.for_scripts(),)))
}

/// A mistake in a script
unsafe fn complain(what: String) {
    engine().script_log(Sort::Error, what.as_bytes());
}

/// Zones that have a name count.
unsafe fn named(zones: &[u16], name: impl Fn(u16) -> *const c_char) -> Vec<CNamed> {
    zones.iter().map(|&id| CNamed::new(name(id), id)).filter(|zone| !zone.is_none()).collect()
}

/// `on_frame`. `to`: where it is after that
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_frame(movement: &Movement, body: *mut Mover, to: &mut Vec3, time: f32) {
    movement.look_ahead();
    movement.habits().moves(movement, body, to, time);
    let (place, next) = &mut *movement.in_grass.get();
    xr_rs_grass_follow(movement.owner.id(), place, next, &movement.owner.position(), -1.0, 1.0, true);
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_update(movement: &Movement) {
    movement.update();
}

/// `set_level_dest_vertex`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_go_to_cell(movement: &Movement, cell: u32) {
    movement.habits().go_to_cell(movement, cell);
}

#[no_mangle]
pub extern "C" fn xr_rs_movement_go_to_point(movement: &Movement, point: u32) {
    movement.journey().go_to_point(point);
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_zones_changed(movement: &Movement) {
    movement.habits().zones_changed(movement);
}

/// `clear_path`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_clear(movement: &Movement) {
    movement.smooth().clear();
    movement.undefer(Which::Smooth);
}

/// `speed`: how fast it really comes ahead
#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_speed(movement: &Movement, body: *const Mover) -> f32 {
    let speed = movement.journey().speed();
    if is_zero(speed, EPS_S) {
        0.0
    } else if Mover::is_awake(body) {
        Mover::speed_ahead(body)
    } else {
        speed
    }
}

/// `distance_to_destination_greater`
#[no_mangle]
pub extern "C" fn xr_rs_movement_is_farther(movement: &Movement, distance: f32) -> bool {
    let points: &[Point] = movement.smooth().points();
    points.len() < 2 || movement.journey().is_completed() || is_length_at_least(points, movement.smooth().at(), distance)
}

/// `predict_position`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_predict(movement: &Movement, time: f32, place: &mut Vec3) {
    let speed = movement.habits().speed_ahead(movement);
    *place = predict(movement.smooth().points(), movement.smooth().at(), movement.owner.position(), speed, time).0;
}

// ---- a patrol

/// A function on the stack that a script gives, with what it is told first. 0: none
#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_ask_on(movement: &Movement, l: *mut State, function: c_int, with: c_int) {
    *movement.asks.get() = if function == 0 { Callback::default() } else { Callback::at(l, function, with) };
}

/// `CPatrolPathManager::set_path`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_take_path(movement: &Movement, path: *const Way, name: *const c_char) {
    if movement.path.replace(path) != path {
        *movement.path_name.get() = if name.is_null() { CString::default() } else { CStr::from_ptr(name).to_owned() };
        movement.journey().patrol().take_other_path();
    }
}

/// `path_name`: null without a path, and a script hears of it
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_path_name(movement: &Movement) -> *const c_char {
    if !movement.path.get().is_null() {
        return (*movement.path_name.get()).as_ptr();
    }
    complain(format!("Path not specified (object {})!", movement.name()));
    null()
}

/// `set_previous_point`, or `set_start_point`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_set_point(movement: &Movement, point: u32, is_start: bool) {
    if movement.has_point(point) {
        movement.journey().patrol().set_point(point, is_start);
    }
}

// ---- its zones

#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_may_stand(movement: &Movement, place: &Vec3, radius: f32) -> bool {
    movement.may_stand(*place, radius)
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_may_enter(movement: &Movement, cell: u32, radius: f32) -> bool {
    movement.may_enter(cell, radius)
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_mind_zones(movement: &Movement, yes: bool) {
    movement.mind_zones(yes);
}

struct Told<'a> {
    who: &'a Movement,
    event: u16,
}

extern "C-unwind" fn tell(told: *mut c_void, zone: u16, which: u32) {
    // SAFETY: from `xr_rs_movement_change_zones`
    unsafe {
        let told = &*told.cast::<Told>();
        told.who.tell_server(told.event, Some(zone), if which != 0 { KEEPS_OUT } else { KEEPS_IN });
    }
}

/// `add_restrictions` and `remove_restrictions`: to stay in, and to keep out of
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_change_zones(movement: &Movement, zones: &[&CList<u16>; 2], starts: bool) {
    movement.change_zones([zones[0].all(), zones[1].all()], starts);
}

/// The same with lists of names
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_change_named(movement: &Movement, names: &[*const c_char; 2], starts: bool) {
    if names.iter().all(|&names| names.is_null() || *names == 0) {
        return;
    }
    let (add, remove) = if starts { (Some(names), None) } else { (None, Some(names)) };
    xr_rs_zones_change(movement.zones(), movement.now(), movement.owner.id(), add, remove);
    movement.mind_zones(false);
}

/// The names of the zones in which it stays (0) and out of which it keeps (1); 2 and 3: only those that it had when it came
unsafe fn zone_names(movement: &Movement, which: u32) -> CString {
    let id = movement.owner.id();
    let length = xr_rs_zones_names(movement.zones(), which, id, null_mut(), 0) as usize;
    let mut names = vec![0; length + 1];
    xr_rs_zones_names(movement.zones(), which, id, names.as_mut_ptr(), names.len() as u32);
    CStr::from_bytes_until_nul(&names).map_or_else(|_| CString::default(), CStr::to_owned)
}

/// The same for C++. They stay until somebody asks again.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_movement_zone_names(movement: &Movement, which: u32) -> *const c_char {
    let kept = &mut (*movement.zone_names.get())[which as usize];
    *kept = zone_names(movement, which);
    kept.as_ptr()
}

/// `remove_all_restrictions`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_movement_forget_zones(movement: &Movement) {
    movement.tell_server(REMOVE_ALL_ZONES, None, KEEPS_IN);
    movement.tell_server(REMOVE_ALL_ZONES, None, KEEPS_OUT);
    let id = movement.owner.id();
    if (0..2).any(|which| xr_rs_zones_names(movement.zones(), which, id, null_mut(), 0) != 0) {
        movement.mind_zones(false);
    }
    xr_rs_zones_restrict(movement.zones(), movement.now(), id, c"".as_ptr(), c"".as_ptr());
}

const _: () = assert!(size_of::<Turning>() == 28);

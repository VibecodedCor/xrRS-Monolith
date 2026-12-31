//! How those travel who are offline, as scripts see it: where a character or squad goes over the places of all levels
//! (`CALifeMonsterMovementManager` and its two parts), and what a smart terrain tells them (`CALifeSmartTerrainTask`). Was in
//! `src/xrGame/alife_monster_*_manager*.cpp` and `alife_smart_terrain_task*.cpp`. The travel itself is in `alife/travel.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{known, overload, Choice, Maybe, New, Nothing, Pointer, Text};
use super::bind::whole::Whole;
use super::crossroads;
use super::lua::State;
use super::patrols::{self, Point, Way};
use crate::alife::travel::Movement;
use crate::entities::brain::Brain;
use crate::entities::fields::Entity;
use crate::math::Vec3;
use crate::navigation::{here, paths_ffi};
use core::ffi::CStr;

/// `CALifeMonsterDetailPathManager`: the movement, of which scripts see the target here
#[repr(transparent)]
pub struct Detail(Movement);
/// `CALifeMonsterPatrolPathManager`: the movement again, with the patrol path
#[repr(transparent)]
pub struct Patrol(Movement);
/// `CALifeHumanBrain`. The first is `CALifeMonsterBrain`.
#[repr(transparent)]
pub struct HumanBrain(Brain);

/// `CALifeSmartTerrainTask`: a point of a patrol path, or a place and a vertex
pub struct Task {
    /// Null if it is not of a path
    way: Way,
    point: u32,
    place: u16,
    vertex: u32,
}
known!(Movement = "CALifeMonsterMovementManager@", Detail = "CALifeMonsterDetailPathManager@", Patrol = "CALifeMonsterPatrolPathManager@", Brain = "CALifeMonsterBrain@", HumanBrain = "CALifeHumanBrain@", Task = "CALifeSmartTerrainTask@");

const NO_PLACE: u16 = u16::MAX;
const NO_VERTEX: u32 = u32::MAX;

impl Task {
    unsafe fn at_point(name: Text, point: u32) -> Result<Self, String> {
        let way = paths_ffi::find(CStr::from_ptr(name.0).to_bytes());
        if patrols::point_of(way, Some(&point)).is_some() {
            return Ok(Self { way, point, place: NO_PLACE, vertex: NO_VERTEX });
        }
        let name = CStr::from_ptr(name.0).to_string_lossy();
        Err(if way.is_null() { format!("There is no patrol path {name}") } else { format!("Patrol path {name} has no point {point}") })
    }

    /// Asked for each time: the points of a path are put right when a character is sent along it.
    unsafe fn point(&self) -> Option<Point> {
        patrols::point_of(self.way, Some(&self.point))
    }

    pub(crate) unsafe fn place(&self) -> u16 {
        self.point().map_or(self.place, |point| point.crossing)
    }

    pub(crate) unsafe fn vertex(&self) -> u32 {
        self.point().map_or(self.vertex, |point| point.cell)
    }

    pub(crate) unsafe fn position(&self) -> Vec3 {
        if let Some(point) = self.point() {
            return point.place;
        }
        let place = *crossroads::whole().vertex(self.place.into());
        // Where the cell is, if that level is the one that is played
        let cell = here::level(|cells, id| (id == place.level_id().into() && cells.valid(self.vertex)).then(|| cells.position(self.vertex)));
        cell.flatten().unwrap_or(place.level_point)
    }
}

/// A squad can be sent to a place before the cells of its level are there. The place knows its own cell.
unsafe fn own_vertex(place: u16, vertex: u32) -> u32 {
    let graph = crossroads::whole();
    if vertex == NO_VERTEX && usize::from(place) < graph.vertices().len() { graph.vertex(place.into()).level_vertex_id() } else { vertex }
}

impl Detail {
    fn go_to(&mut self, place: u16, vertex: u32, position: Vec3) {
        let way = &mut self.0.way;
        (way.target_place, way.target_vertex, way.target_position) = (place.into(), vertex, position);
    }
}

impl Patrol {
    unsafe fn target(&self) -> Result<Point, &'static str> {
        let patrol = &self.0.patrol;
        patrols::point_of(patrol.points.cast_const().cast(), Some(&patrol.current)).ok_or("he is at no point of a patrol path")
    }
}

/// An enum as scripts see it
fn number(choice: u32) -> f64 {
    f64::from(choice as i32)
}

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_journeys(l: *mut State) {
    type M = *mut Movement;
    type D = *mut Detail;
    type P = *mut Patrol;
    type T = *const Task;
    Whole::<Task>::new(c"CALifeSmartTerrainTask")
        .made_or_refused_by(|path: Text| Task::at_point(path, 0))
        .made_or_refused_by(|path: Text, point: u32| Task::at_point(path, point))
        .made_by(|place: u16, vertex: u32| Task { way: core::ptr::null(), point: 0, place, vertex: own_vertex(place, vertex) })
        .functions(vec![
            (c"game_vertex_id", vec![overload(|t: T| f64::from((*t).place()))]),
            (c"level_vertex_id", vec![overload(|t: T| f64::from((*t).vertex()))]),
            (c"position", vec![overload(|t: T| New((*t).position()))]),
        ])
        .register(l, None);
    Whole::<Detail>::new(c"CALifeMonsterDetailPathManager")
        .functions(vec![
            (c"target", vec![
                overload(|d: D, place: u16, vertex: u32, position: Vec3| {
                    (*d).go_to(place, vertex, position);
                    Nothing
                }),
                overload(|d: D, place: u16| {
                    let at = *crossroads::whole().vertex(place.into());
                    (*d).go_to(place, at.level_vertex_id(), at.level_point);
                    Nothing
                }),
                // Nil changes nothing.
                overload(|d: D, task: Maybe<Task>| {
                    if let Some(task) = task.0.as_ref() {
                        (*d).go_to(task.place(), task.vertex(), task.position());
                    }
                    Nothing
                }),
            ]),
            (c"speed", vec![
                overload(|d: D, speed: f32| {
                    (*d).0.way.speed = speed;
                    Nothing
                }),
                overload(|d: D| (*d).0.way.speed),
            ]),
            (c"completed", vec![overload(|d: D| (*d).0.is_there())]),
            (c"actual", vec![overload(|d: D| (*d).0.is_on_the_way())]),
            (c"failed", vec![overload(|d: D| (*d).0.places.is_empty())]),
        ])
        .register(l, None);
    Whole::<Patrol>::new(c"CALifeMonsterPatrolPathManager")
        .functions(vec![
            (c"path", vec![overload(|p: P, name: Text| {
                let way = patrols::find(name);
                let patrol = &mut (*p).0.patrol;
                patrol.actual &= u32::from(patrol.points.cast_const().cast() == way);
                patrol.points = way.cast_mut().cast();
                Nothing
            })]),
            (c"start_type", vec![
                overload(|p: P, kind: Choice| {
                    (*p).0.patrol.start = kind.0 as u32;
                    Nothing
                }),
                overload(|p: P| number((*p).0.patrol.start)),
            ]),
            (c"route_type", vec![
                overload(|p: P, kind: Choice| {
                    (*p).0.patrol.route = kind.0 as u32;
                    Nothing
                }),
                overload(|p: P| number((*p).0.patrol.route)),
            ]),
            (c"actual", vec![overload(|p: P| (*p).0.patrol.actual != 0)]),
            (c"completed", vec![overload(|p: P| (*p).0.patrol.actual != 0 && (*p).0.patrol.completed != 0)]),
            (c"start_vertex_index", vec![overload(|p: P, index: u32| {
                (*p).0.patrol.start_point = index;
                Nothing
            })]),
            (c"use_randomness", vec![
                overload(|p: P, yes: bool| {
                    (*p).0.patrol.random = yes.into();
                    Nothing
                }),
                overload(|p: P| (*p).0.patrol.random != 0),
            ]),
            (c"target_game_vertex_id", vec![overload(|p: P| (*p).target().map(|point| f64::from(point.crossing)))]),
            (c"target_level_vertex_id", vec![overload(|p: P| (*p).target().map(|point| f64::from(point.cell)))]),
            (c"target_position", vec![overload(|p: P| (*p).target().map(|point| New(point.place)))]),
        ])
        .register(l, None);
    Whole::<Movement>::new(c"CALifeMonsterMovementManager")
        .functions(vec![
            (c"detail", vec![overload(|m: M| Pointer::<Detail>(m.cast()))]),
            (c"patrol", vec![overload(|m: M| Pointer::<Patrol>(m.cast()))]),
            (c"path_type", vec![
                overload(|m: M, kind: Choice| {
                    (*m).path = kind.0 as u32;
                    Nothing
                }),
                overload(|m: M| number((*m).path)),
            ]),
            (c"actual", vec![overload(|_: M| true)]),
            (c"completed", vec![overload(|_: M| true)]),
        ])
        .register(l, None);
    Whole::<Brain>::new(c"CALifeMonsterBrain")
        .functions(vec![
            (c"movement", vec![overload(|b: *const Brain| Pointer((&raw const (*b).movement).cast_mut()))]),
            (c"update", vec![overload(|b: *mut Brain| {
                Brain::update(Entity::new((*b).owner));
                Nothing
            })]),
            (c"can_choose_alife_tasks", vec![overload(|b: *mut Brain, can: bool| {
                (*b).can_choose = can;
                Nothing
            })]),
        ])
        .register(l, None);
    Whole::<HumanBrain>::new(c"CALifeHumanBrain").derived_from::<Brain>(0).register(l, None);
}

// ---- for C++, declared in src/xrGame/alife_smart_terrain_task.h ----

/// # Safety
/// A script has made `task`, here and in the next two.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_task_place(task: &Task) -> u16 {
    task.place()
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_task_vertex(task: &Task) -> u32 {
    task.vertex()
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_task_position(task: &Task, position: &mut Vec3) {
    *position = task.position();
}

//! How those who are offline travel over the game graph, from `alife_monster_movement_manager`,
//! `alife_monster_detail_path_manager` and `alife_monster_patrol_path_manager`.

use super::host::{Host, Need, Result};
use super::life::{Face, Life};
use super::switching;
use crate::entities::fields::{List, Terrain as Kinds};
use crate::math::Vec3;
use crate::navigation::game_graph::GameGraph;

/// `XrRsLifeMovement`: by what way somebody goes who is offline. C++ sees all but the places.
#[repr(C)]
pub struct Movement {
    pub way: Way,
    pub patrol: Patrol,
    who: Traveller,
    /// `EPathType`
    pub path: u32,
    /// The target first and the place where he is last, so that those he has reached are taken off the end.
    pub places: Places,
    /// Where he is, in the object itself
    place: *const u16,
    vertex: *const u32,
}

impl Movement {
    /// On no way yet, and with the target where he is
    ///
    /// # Safety
    /// The pointers stay valid as long as this is used.
    pub unsafe fn new(place: *const u16, vertex: *const u32, position: Vec3) -> Self {
        let who =
            Traveller { now: 0, time_factor: 1.0, speed_on_level: 0.0, speed_elsewhere: 0.0, terrain_count: 0, terrains: core::ptr::null() };
        let way = Way { target_position: position, target_vertex: *vertex, target_place: (*place).into(), ..Way::default() };
        Movement { way, patrol: Patrol::default(), who, path: path::NONE, places: Places::new(), place, vertex }
    }

    pub unsafe fn is_there(&self) -> bool {
        self.way.target_place == u32::from(*self.place) && self.way.target_vertex == *self.vertex
    }

    /// He knows the time and how fast he is now. The terrains stay as they are until he has gone.
    pub fn prepare(&mut self, now: u64, time_factor: f32, speed_on_level: f32, speed_elsewhere: f32, terrains: &List<Kinds>) {
        let terrains = terrains.all();
        self.who = Traveller {
            now,
            time_factor,
            speed_on_level,
            speed_elsewhere,
            terrain_count: terrains.len() as u32,
            terrains: if terrains.is_empty() { core::ptr::null() } else { terrains.as_ptr().cast() },
        };
    }

    /// The way he is on leads to his target.
    pub fn is_on_the_way(&self) -> bool {
        self.places.first() == Some(&self.way.target_place)
    }
}

/// `MovementManager::EPathType`
pub mod path {
    pub const GAME: u32 = 0;
    pub const PATROL: u32 = 2;
    pub const NONE: u32 = 3;
}

type Places = Vec<u32>;

/// Where somebody goes, and how far he is: `CALifeMonsterDetailPathManager`
#[repr(C)]
#[derive(Default)]
pub struct Way {
    /// In milliseconds of the game world.
    last_update: u64,
    pub target_position: Vec3,
    pub target_vertex: u32,
    pub target_place: u32,
    /// How far he is from the last place.
    walked: f32,
    pub speed: f32,
}

/// `GameGraph::STerrainPlace`: a kind of terrain that somebody may walk on. The count is always 4.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Terrain {
    mask: [u8; 4],
    _count: u32,
}

/// `XrRsLifeTraveller`: what counts for one update.
#[repr(C)]
pub struct Traveller {
    now: u64,
    /// How much faster than the player's the world's time goes.
    time_factor: f32,
    /// Metres per second on the level that is played, and elsewhere.
    speed_on_level: f32,
    speed_elsewhere: f32,
    terrain_count: u32,
    terrains: *const Terrain,
}

impl Traveller {
    unsafe fn terrain_masks(&self) -> Vec<[u8; 4]> {
        if self.terrain_count == 0 {
            return Vec::new();
        }
        core::slice::from_raw_parts(self.terrains, self.terrain_count as usize).iter().map(|terrain| terrain.mask).collect()
    }
}

/// The place after the one where he is.
fn next(places: &[u32]) -> Option<u32> {
    places.iter().rev().nth(1).copied()
}

/// `CALifeMonsterMovementManager::update`
///
/// # Safety
/// The pointers are valid, and nobody else uses `movement` meanwhile but [`Need::GoToPoint`].
pub unsafe fn update(life: *mut Life, face: Face, movement: *mut Movement, host: Host) -> Result<()> {
    if (*movement).path == path::PATROL {
        let object = (*life).object(face);
        let (place, vertex) = (object.place() as u32, object.vertex());
        if !(*movement).patrol.points.is_null() {
            (*movement).patrol.update(place, vertex, &host.graph(), face, host)?;
            host.number(Need::GoToPoint, movement.cast(), (*movement).patrol.current)?;
        }
    }
    if matches!((*movement).path, path::GAME | path::PATROL) {
        (*movement).go(life, face, host)?;
    }
    Ok(())
}

impl Movement {
    /// `CALifeMonsterDetailPathManager::update`
    unsafe fn go(&mut self, life: *mut Life, face: Face, host: Host) -> Result<()> {
        let object = (*life).object(face);
        let now = self.who.now;
        if now <= self.way.last_update {
            return Ok(());
        }
        // At the first update, the time since the last one would be the age of the world.
        if self.way.last_update != 0 && !self.is_there() && self.find(life, object.place() as u32, &host.graph()) {
            self.follow(life, face, host)?;
        }
        self.way.last_update = now;
        Ok(())
    }

    /// Finds a new way if the one there is leads elsewhere. No if there is none.
    unsafe fn find(&mut self, life: *mut Life, from: u32, graph: &GameGraph) -> bool {
        if self.is_on_the_way() {
            return true;
        }
        let old_next = next(&self.places);
        self.places.clear();
        if (*life).find_way(graph, from, self.way.target_place, &self.who.terrain_masks(), &mut self.places) {
            // What he has walked so far counts if the new way begins like the old one.
            if self.places.len() > 1 && next(&self.places) != old_next {
                self.way.walked = 0.0;
            }
        }
        !self.places.is_empty()
    }

    unsafe fn follow(&mut self, life: *mut Life, face: Face, host: Host) -> Result<()> {
        let Movement { way, who, places, .. } = self;
        let object = (*life).object(face);
        if places.last() != Some(&(object.place() as u32)) {
            places.clear();
        }
        if places.len() == 1 {
            way.walked = 0.0;
            object.set_vertex(way.target_vertex);
            object.set_position(way.target_position);
            return Ok(());
        }
        let graph = host.graph();
        let mut seconds = (who.now - way.last_update) as f32 / 1000.0;
        while let Some(next) = next(places) {
            let place = object.place() as u32;
            let is_on_level = (*life).level_id() == Some(graph.vertex(place).level_id());
            way.speed = if is_on_level { who.speed_on_level } else { who.speed_elsewhere };
            let step = seconds / who.time_factor * way.speed;
            // A way only leads over neighbours. If somebody has moved him all the same, he needs another one.
            let Some(distance) = graph.distance(place, next) else {
                places.clear();
                break;
            };
            if distance > step + way.walked {
                way.walked += step;
                break;
            }
            let rest = step + way.walked - distance;
            seconds = rest * who.time_factor / way.speed;
            way.walked = 0.0;
            places.pop();
            switching::change_place(life, face, object.place(), next as u16, host)?;
        }
        Ok(())
    }
}

/// `CALifeMonsterDetailPathManager::draw_level_position`: where he is between two places.
///
/// # Safety
/// The pointers are valid.
pub unsafe fn position_on_the_way(life: *mut Life, face: Face, movement: *const Movement, host: Host) -> Vec3 {
    let (movement, object, graph) = (&*movement, (*life).object(face), host.graph());
    if let Some(next) = next(&movement.places) {
        let (here, next) = (graph.vertex(object.place() as u32), graph.vertex(next));
        if here.level_id() == next.level_id() {
            let from = here.level_point;
            let direction = { next.level_point }.sub(from).normalize();
            return from.mad(direction, movement.way.walked);
        }
    }
    object.position()
}

/// `CALifeMonsterPatrolPathManager`. Yes and no are 1 and 0.
#[repr(C)]
pub struct Patrol {
    /// The path, a `CPatrolPath`, or null
    pub points: Face,
    pub start: u32,
    pub route: u32,
    pub random: u32,
    pub start_point: u32,
    pub actual: u32,
    pub completed: u32,
    pub current: u32,
    pub previous: u32,
}

// EPatrolStartType
const FIRST: u32 = 0;
const LAST: u32 = 1;
const NEAREST: u32 = 2;
const POINT: u32 = 3;
// EPatrolRouteType
const STOP: u32 = 0;
const CONTINUE: u32 = 1;

const NONE: u32 = u32::MAX;

impl Default for Patrol {
    fn default() -> Self {
        Patrol {
            points: core::ptr::null_mut(),
            start: NEAREST,
            route: CONTINUE,
            random: 1,
            start_point: NONE,
            actual: 1,
            completed: 1,
            current: NONE,
            previous: NONE,
        }
    }
}

impl Patrol {
    /// `place` and `vertex` are where he is.
    unsafe fn update(&mut self, place: u32, vertex: u32, graph: &GameGraph, face: Face, host: Host) -> Result<()> {
        if self.actual != 0 && self.completed != 0 {
            return Ok(());
        }
        if self.actual == 0 {
            self.begin(place, graph, host)?;
        }
        if place == host.number(Need::PointPlace, self.points, self.current)?
            && vertex == host.number(Need::PointVertex, self.points, self.current)?
        {
            self.go_on(face, host)?;
        }
        Ok(())
    }

    fn begin(&mut self, place: u32, graph: &GameGraph, host: Host) -> Result<()> {
        self.previous = NONE;
        self.actual = 1;
        self.completed = 0;
        self.current = match self.start {
            FIRST => 0,
            LAST => host.number(Need::PointCount, self.points, 0)?.wrapping_sub(1),
            POINT => self.start_point,
            _ => self.nearest(place, graph, host)?,
        };
        Ok(())
    }

    /// Chooses the next point.
    fn go_on(&mut self, face: Face, host: Host) -> Result<()> {
        let count = host.number(Need::WayCount, self.points, self.current)?;
        let ways = (0..count).map(|i| host.number(Need::WayTo, self.points, i)).collect::<Result<Vec<u32>>>()?;
        let others = ways.iter().filter(|&&to| to != self.previous).count();
        if others == 0 {
            if self.route == STOP || ways.is_empty() {
                self.completed = 1;
                return Ok(());
            }
            // Back to where the object came from
            std::mem::swap(&mut self.current, &mut self.previous);
        }
        let chosen = if self.random != 0 { host.number(Need::Random, face, others as u32)? } else { 0 };
        let way = ways.iter().copied().filter(|&to| to != self.previous).nth(chosen as usize);
        self.previous = self.current;
        if let Some(way) = way {
            self.current = way;
        }
        Ok(())
    }

    /// The first point at his place, or else the one nearest on the map of the whole world.
    fn nearest(&self, here: u32, graph: &GameGraph, host: Host) -> Result<u32> {
        let from = graph.vertex(here).game_point;
        let mut best = (NONE, f32::MAX);
        for i in 0..host.number(Need::PointCount, self.points, 0)? {
            let point = host.number(Need::PointAt, self.points, i)?;
            let place = host.number(Need::PointPlace, self.points, point)?;
            if place == here {
                return Ok(point);
            }
            let distance = from.distance_to(graph.vertex(place).game_point);
            if distance < best.1 {
                best = (point, distance);
            }
        }
        Ok(best.0)
    }
}

//! Where NPCs that walk want to go and how fast: the maths and the decisions of
//! `stalker_movement_manager_base`, `stalker_movement_manager_obstacles`,
//! `stalker_movement_manager_smart_cover`, `CControlPathBuilder`, `CControlPathBuilderBase`,
//! `CControlDirection` and `CControlMovementBase` in `src/xrGame`.
//!
//! What an NPC is told and what it finds out stays in the C++ objects. Each function here gets what it
//! needs and says what to change.

#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]

use super::detail_path::{Point, Velocity};
use super::level_graph::{crossing, v2d, Crossing, LevelGraph, NONE};
use super::note_outside;
use crate::math::random::Random;
use crate::math::scalar::{clamp, is_zero, min, similar};
use crate::math::{angle, crt, Matrix, Vec2, Vec3, EPS, EPS_L, EPS_S, PI, PI_DIV_2, PI_DIV_6, PI_DIV_8, PI_MUL_2};

/// Which places and cells an NPC may go to: its `CRestrictedObject`.
pub trait Zones {
    fn allow_place(&mut self, place: Vec3) -> bool;
    fn allow_cell(&mut self, cell: u32) -> bool;
    /// `accessible_nearest`: the nearest allowed cell and the place in it. The cell can be [`NONE`].
    fn nearest(&mut self, place: Vec3) -> (u32, Vec3);
    /// `check_position_in_direction` between `add_border` and `remove_border`: the cell at `to` if the
    /// NPC can walk there straight without crossing a border.
    fn straight(&mut self, cell: u32, from: Vec3, to: Vec3) -> u32;
}

/// A cell and a place in it, or [`NONE`] for a place whose cell is not known yet.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub cell: u32,
    pub place: Vec3,
}

// ---- stalkers: from what is wanted to a speed -------------------------------------------------

// `StalkerMovement::eVelocities`: a velocity is one of each kind
pub const STANDING: u32 = 1;
pub const WALK: u32 = 1 << 1;
pub const RUN: u32 = 1 << 2;
pub const STAND: u32 = 1 << 3;
pub const CROUCH: u32 = 1 << 4;
pub const DANGER: u32 = 1 << 6;
pub const FREE: u32 = 1 << 7;
pub const PANIC: u32 = 1 << 8;
pub const FORWARD: u32 = 1 << 31;
pub const BACKWARD: u32 = 1 << 30;

// `EMentalState`
const IN_DANGER: u32 = 0;
const CALM: u32 = 1;
const IN_PANIC: u32 = 2;
// `EBodyState`
const CROUCHES: u32 = 0;
const STANDS: u32 = 1;
// `EMovementType`
const WALKS: u32 = 0;
const RUNS: u32 = 1;
const WAITS: u32 = 2;

/// The velocities to build a path with: those that may be used, and of them those to use if possible.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Velocities {
    pub allowed: u32,
    pub desirable: u32,
    /// `set_try_min_time(true)`. Otherwise that stays as it was.
    pub hurry: u32,
}

/// `setup_velocities`
pub fn velocities(mental: u32, body: u32, movement: u32) -> Velocities {
    let mut wanted = FORWARD;
    match body {
        CROUCHES => wanted |= CROUCH,
        _ => wanted |= STAND,
    }
    match mental {
        IN_DANGER => wanted |= DANGER,
        CALM => wanted |= FREE,
        IN_PANIC => wanted |= PANIC,
        _ => {}
    }
    match movement {
        WALKS => wanted |= WALK,
        RUNS => wanted |= RUN,
        _ => wanted = (wanted | STANDING) & !(BACKWARD | FORWARD),
    }
    if wanted & DANGER != 0 {
        Velocities { allowed: wanted | STANDING, desirable: wanted, hurry: 0 }
    } else {
        Velocities { allowed: wanted | WALK | STANDING, desirable: wanted | STANDING, hurry: 1 }
    }
}

/// What a stalker does at its place on the path. C++ fills it in, [`pace`] changes it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub mental: u32,
    pub body: u32,
    pub movement: u32,
    /// Metres per second
    pub speed: f32,
    /// Where the body is turned to.
    pub yaw: f32,
    pub body_speed: f32,
    pub head_speed: f32,
    pub danger_head_speed: f32,
    /// Where body and head shall turn to, if `turns`.
    pub target_yaw: f32,
    pub turns: u32,
    /// Is the stalker free to look around? Before and after.
    pub looks: u32,
    /// The point of the path at which it turned last.
    pub last_turn: u32,
}

impl Pace {
    /// `setup_head_speed`. `looked` is what `looks` was before.
    fn set_head_speed(&mut self, looked: bool) {
        if self.mental != CALM {
            self.head_speed = self.danger_head_speed;
        } else if looked {
            self.head_speed = PI_DIV_2;
        }
    }
    /// `setup_body_orientation`
    fn turn_along(&mut self, path: &[Point], at: usize) {
        if let Some(yaw) = yaw_of_part(path, at) {
            self.target_yaw = yaw;
            self.turns = 1;
            self.head_speed = self.body_speed;
        }
    }
    /// `path_direction_angle`: how far it is turned away from the path.
    fn angle_to_path(&self, path: &[Point], at: usize) -> f32 {
        yaw_of_part(path, at).map_or(0.0, |yaw| angle::difference(yaw, self.yaw))
    }
}

fn yaw_of_part(path: &[Point], at: usize) -> Option<f32> {
    let (from, to) = (path.get(at)?, path.get(at.checked_add(1)?)?);
    Some(-to.position.sub(from.position).h())
}

/// `velocity`: the one with this id.
pub fn velocity(velocities: &[Velocity], id: u32) -> Velocity {
    velocities.iter().find(|v| v.id == id).copied().unwrap_or_else(|| {
        note_outside();
        Velocity { id, linear: 0.0, angular: 0.0, real_angular: 0.0 }
    })
}

/// `parse_velocity_mask`: how the stalker goes on from point `at`. `waits` if there is nowhere to go.
pub fn pace(path: &[Point], at: u32, velocities: &[Velocity], waits: bool, p: &mut Pace) {
    if path.is_empty() || at != p.last_turn {
        p.last_turn = u32::MAX;
    }
    let looked = p.looks != 0;
    p.looks = 1;
    p.turns = 0;
    let i = at as usize;
    let point = path.get(i).filter(|_| !waits && p.movement != WAITS);
    let Some(&(mut point)) = point else {
        p.speed = 0.0;
        p.body_speed = if p.mental != IN_DANGER { PI_DIV_2 } else { PI_MUL_2 };
        p.set_head_speed(looked);
        p.movement = WAITS;
        return;
    };
    let mut now = velocity(velocities, point.velocity);
    if is_zero(now.linear, EPS_S) {
        // It has to turn on the spot first
        if p.mental == CALM {
            p.turn_along(path, i);
            p.looks = 0;
        }
        if p.mental != CALM || is_zero(p.angle_to_path(path, i), EPS_L) || p.last_turn == at {
            p.last_turn = at;
            p.looks = 1;
            if let Some(&next) = path.get(i + 1) {
                point = next;
                now = velocity(velocities, point.velocity);
            }
        }
    } else if p.mental == IN_PANIC {
        if !is_zero(p.angle_to_path(path, i), PI_DIV_8 * 0.5) {
            point.velocity = point.velocity & !(FREE | DANGER | PANIC) | DANGER;
            now = velocity(velocities, point.velocity);
        }
    } else if p.mental != IN_DANGER {
        let turned = is_zero(p.angle_to_path(path, i), now.real_angular);
        if !turned {
            p.turn_along(path, i);
            now.linear = 0.0;
            now.real_angular = PI;
        }
        p.looks = turned as u32;
    }

    p.speed = now.linear;
    p.body_speed = now.real_angular;
    match point.velocity & (STAND | CROUCH) {
        STAND => p.body = STANDS,
        CROUCH => p.body = CROUCHES,
        _ => {}
    }
    match point.velocity & (FREE | DANGER | PANIC) {
        FREE => p.mental = CALM,
        DANGER => p.mental = IN_DANGER,
        PANIC => p.mental = IN_PANIC,
        _ => {}
    }
    match point.velocity & (STANDING | WALK | RUN) {
        STANDING => p.movement = WAITS,
        WALK => p.movement = WALKS,
        RUN => p.movement = RUNS,
        _ => {}
    }
    p.set_head_speed(looked);
}

/// `check_for_bad_path`: is there a corner ahead that is too sharp to run around?
pub fn has_sharp_corner(path: &[Point], at: u32, place: Vec3) -> bool {
    const SHARP: f32 = PI_DIV_2 - PI_DIV_8;
    const LOOK_AHEAD: f32 = 2.0;
    let i = at as usize;
    let Some(ahead) = path.get(i..).filter(|ahead| ahead.len() > 2) else { return false };
    let mut distance = ahead[1].position.distance_to(place);
    let current = ahead[1].position.sub(ahead[0].position);
    let current = if current.magnitude() >= EPS_L { current.normalize() } else { Vec3::new(0.0, 0.0, 1.0) };
    for part in ahead[1..].windows(2) {
        let next = part[1].position.sub(part[0].position);
        let length = next.magnitude();
        distance += length;
        if length < EPS_L {
            continue;
        }
        if crt::acosf(current.dot(next.normalize())) > SHARP {
            return true;
        }
        if distance >= LOOK_AHEAD {
            return false;
        }
    }
    false
}

/// `distance_to_line`: from `p` to the line from `from` to `to`.
fn distance_to_line(from: Vec3, to: Vec3, p: Vec3) -> f32 {
    if from.similar(p, EPS_L) || to.similar(p, EPS_L) {
        return 0.0;
    }
    let way = p.sub(from);
    let distance = way.magnitude();
    if from.similar(to, EPS_L) {
        return distance;
    }
    let line = to.sub(from).normalize();
    let cos = way.normalize().dot(line);
    if cos < 0.0 {
        return distance;
    }
    let past = p.sub(to);
    if past.dot(line.neg()) < 0.0 {
        return past.magnitude();
    }
    distance * (1.0 - cos * cos).sqrt()
}

/// `update_object_on_the_way`: is something at `place` within a metre of the next `distance` metres of
/// the path?
pub fn is_on_the_way(path: &[Point], at: u32, place: Vec3, distance: f32) -> bool {
    let mut gone = 0.0;
    for part in path.get(at as usize..).unwrap_or(&[]).windows(2) {
        let (from, to) = (part[0].position, part[1].position);
        if distance_to_line(from, to, place) < 1.0 {
            return true;
        }
        gone += from.distance_to(to);
        if gone > distance {
            return false;
        }
    }
    false
}

/// `get_distance`: how far along the part from `a1` to `a2` it crosses the door from `b1` to `b2`, or -1.
fn distance_to_door(a1: Vec3, a2: Vec3, b1: Vec3, b2: Vec3, safe: f32) -> f32 {
    match crossing(a1.x, a1.z, a2.x, a2.z, b1.x, b1.z, b2.x, b2.z) {
        Crossing::Equal => 0.0,
        // "None" is the same number as "collinear" in C++, so this is what happens to most doors
        Crossing::None => {
            let part = v2d(a2).sub(v2d(a1));
            let to_door = v2d(b1).sub(v2d(a1));
            let length = part.magnitude();
            let to_door_length = to_door.magnitude();
            let along = part.div(length).dot(to_door);
            if (to_door_length * to_door_length + along * along).sqrt() >= safe {
                -1.0
            } else {
                0.0
            }
        }
        Crossing::At(x, z) => Vec2 { x, y: z }.distance_to(v2d(a1)),
    }
}

/// `is_going_through`: how far it is to the door along a part of the path, for the nearest such part
/// within `max_distance`; -1 if there is none. The door goes from the middle of `door` to `end` in it.
pub fn distance_through(path: &[Point], at: u32, door: &Matrix, end: Vec3, max_distance: f32) -> f32 {
    const SAFE: f32 = 0.35;
    let stop = door.transform_tiny(end);
    let (mut gone, mut nearest) = (0.0, f32::MAX);
    for part in path.get(at as usize..).unwrap_or(&[]).windows(2) {
        let (from, to) = (part[0].position, part[1].position);
        let distance = distance_to_door(from, to, door.c, stop, SAFE);
        if distance > -1.0 {
            // `std::min`
            nearest = min(nearest, distance);
        }
        gone += from.distance_to(to);
        if gone > max_distance {
            break;
        }
    }
    if nearest == f32::MAX {
        -1.0
    } else {
        nearest
    }
}

/// `nearest_action`: a way into or out of a smart cover.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Entrance {
    /// In the space of the cover
    pub place: Vec3,
    pub body: u32,
    /// An animation has to fit in there.
    pub has_animation: u32,
}

/// `nearest_action`: which of the entrances is nearest to `position`, and where it is. It has to be on
/// the ground, and `in_sight`. One for the wanted posture is not given up for one with another.
pub fn nearest_entrance(
    graph: &LevelGraph,
    cover: &Matrix,
    entrances: &[Entrance],
    position: Vec3,
    wanted_body: Option<u32>,
    mut in_sight: impl FnMut(Vec3) -> bool,
) -> Option<(usize, Spot)> {
    let mut best = None;
    let mut best_sqr = f32::MAX;
    let mut best_body = u32::MAX;
    for (i, entrance) in entrances.iter().enumerate() {
        let place = cover.transform_tiny(entrance.place);
        let sqr = place.distance_to_sqr(position);
        if sqr > best_sqr {
            continue;
        }
        let mut cell = NONE;
        if entrance.has_animation != 0 {
            if !graph.valid_position(place) {
                continue;
            }
            cell = graph.vertex_id(place);
            if !graph.valid(cell) {
                continue;
            }
            let ground = graph.plane_y(&graph.vertex(cell), place.x, place.z);
            if !similar(ground, place.y, 2.0) || !in_sight(place) {
                continue;
            }
        }
        if wanted_body.is_some_and(|wanted| entrance.body != wanted && best_body == wanted) {
            continue;
        }
        best_body = entrance.body;
        best_sqr = sqr;
        best = Some((i, Spot { cell, place }));
    }
    best
}

/// A place to shoot from in a smart cover.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Loophole {
    /// In the space of the cover, like `direction`
    pub place: Vec3,
    pub direction: Vec3,
    /// The whole angle
    pub field_of_view: f32,
    pub range: f32,
    pub usable: u32,
}

impl Loophole {
    /// `in_fov`: how far a target is from the middle of the view, if it is in view and not too near.
    fn angle_to(&self, cover: &Matrix, target: Vec3) -> Option<f32> {
        let direction = target.sub(cover.transform_tiny(self.place));
        if direction.magnitude() < 1.0 {
            return None;
        }
        let angle = crt::acosf(cover.transform_dir(self.direction).normalize().dot(direction.normalize()));
        if angle >= self.field_of_view / 2.0 { None } else { Some(angle) }
    }
    /// `is_position_in_fov`
    pub fn sees(&self, cover: &Matrix, target: Vec3) -> bool {
        self.angle_to(cover, target).is_some()
    }
}

/// `best_loophole`: the one that looks most towards the target, and how well it does. With `min_distance`
/// the target has to be in view, in range and further away than that.
pub fn best_loophole(cover: &Matrix, loopholes: &[Loophole], target: Vec3, min_distance: Option<f32>) -> (Option<usize>, f32) {
    let (mut best, mut value) = (None, f32::MAX);
    for (i, loophole) in loopholes.iter().enumerate().filter(|(_, l)| l.usable != 0) {
        let place = cover.transform_tiny(loophole.place);
        let (angle, rating) = if let Some(min_distance) = min_distance {
            let distance = place.distance_to(target);
            if distance > loophole.range || distance <= min_distance {
                continue;
            }
            let Some(angle) = loophole.angle_to(cover, target).map(f32::abs) else { continue };
            (angle, 2.0 * angle / loophole.field_of_view)
        } else {
            let direction = target.sub(place).normalize_safe();
            let angle = crt::acosf(cover.transform_dir(loophole.direction).normalize().dot(direction));
            (angle, angle)
        };
        // As in C++, an angle is compared with a rating
        if angle >= value {
            continue;
        }
        (best, value) = (Some(i), rating);
    }
    (best, value)
}

// ---- stalkers: where to go --------------------------------------------------------------------

/// `set_nearest_accessible_position`, and the end of `reach_enter_location`: brings a place down to the
/// ground of its cell and out of forbidden zones. Without a place to go to the cell is not valid.
/// The second answer is whether the place itself was allowed.
pub fn settle(graph: &LevelGraph, zones: &mut impl Zones, wanted: Spot) -> (Spot, bool) {
    let Spot { cell, mut place } = wanted;
    if graph.inside(cell, place) {
        place.y = graph.plane_y(&graph.vertex(cell), place.x, place.z);
    } else {
        place = graph.position(cell);
    }
    let is_allowed = zones.allow_place(place);
    let from = if !is_allowed {
        place
    } else if !zones.allow_cell(cell) {
        graph.position(cell)
    } else {
        return (Spot { cell, place }, true);
    };
    let (cell, found) = zones.nearest(from);
    // Without an allowed cell the place stays as it is
    let place = if cell == NONE { place } else { found };
    (Spot { cell, place }, is_allowed)
}

/// Where a path shall end, from `setup_movement_params`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// The cell stays as it is.
    Place(Vec3),
    Spot(Spot),
    /// There is no allowed cell.
    Nowhere,
}

/// The part of `setup_movement_params` that turns what the stalker wants into a place it may go to.
/// Without a `wanted` place it is the middle of `cell`, which has to be valid.
pub fn aim(graph: &LevelGraph, zones: &mut impl Zones, wanted: Option<Vec3>, cell: u32) -> Aim {
    let allowed = match wanted {
        Some(place) => zones.allow_place(place),
        None => zones.allow_cell(cell),
    };
    let place = wanted.unwrap_or_else(|| graph.position(cell));
    if allowed {
        return Aim::Place(place);
    }
    let (cell, place) = zones.nearest(place);
    if graph.valid(cell) {
        Aim::Spot(Spot { cell, place })
    } else {
        Aim::Nowhere
    }
}

// ---- monsters: where to go --------------------------------------------------------------------

/// What a monster's path builder is told about its target.
pub trait Hunt: Zones {
    fn random(&mut self) -> &mut Random;
    /// The best cover near a place, if covers are to be used.
    fn cover(&mut self, near: Vec3) -> Option<Spot>;
    /// `find_nearest_vertex`: the cell nearest to a place that the monster can reach.
    fn reachable(&mut self, near: Vec3) -> u32;
}

/// What a monster wants with its target: `m_target_type`.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Reach,
    Flee,
    /// Nobody has said yet. The C++ never sets this at first, so a monster that has just appeared has
    /// whatever was in its memory, and that is mostly neither of the two.
    Unsaid,
}

/// A monster looking for the end of its next path: `CControlPathBuilderBase`.
pub struct Hunter<'g, 'a, H> {
    pub graph: &'g LevelGraph<'a>,
    pub hunt: H,
    /// Where the monster is.
    pub at: Spot,
}

const FAR: f32 = 30.0;
const ATTEMPTS: u32 = 5;

impl<H: Hunt> Hunter<'_, '_, H> {
    /// `set_target_accessible`
    pub fn allowed(&mut self, place: Vec3) -> Spot {
        if self.hunt.allow_place(place) {
            return Spot { cell: NONE, place };
        }
        let (cell, place) = self.hunt.nearest(place);
        Spot { cell, place }
    }

    /// Somewhere far away in any direction, also up or down.
    fn anywhere(&mut self) -> Spot {
        let direction = Vec3::random_dir(self.hunt.random());
        let place = self.at.place.mad(direction, FAR);
        self.allowed(place)
    }

    /// `fix_position`: to the ground of the cell and out of forbidden zones.
    pub fn fix(&mut self, place: Vec3, cell: u32) -> Vec3 {
        let mut place = place;
        place.y = self.graph.plane_y(&self.graph.vertex(cell), place.x, place.z);
        if self.hunt.allow_place(place) {
            place
        } else {
            self.hunt.nearest(place).1
        }
    }

    /// `valid_and_accessible`
    pub fn fix_if_allowed(&mut self, spot: Spot) -> Option<Vec3> {
        let valid = self.graph.valid(spot.cell) && self.graph.inside(spot.cell, spot.place) && self.hunt.allow_cell(spot.cell);
        valid.then(|| self.fix(spot.place, spot.cell))
    }

    fn is_here(&self, place: Vec3) -> bool {
        place.similar(self.at.place, 0.5)
    }

    /// `find_target_point_set`: towards the target, or away from it.
    pub fn find(&mut self, target: Spot, wish: Wish) -> Spot {
        let mut found = target;
        if wish == Wish::Reach {
            if let Some(place) = self.fix_if_allowed(found) {
                return Spot { place, ..found };
            }
            // The target is out of reach: go anywhere
            if !self.hunt.allow_place(found.place) {
                found = self.anywhere();
                if found.cell != NONE {
                    return found;
                }
            }
        }
        found.cell = NONE;
        if wish == Wish::Flee {
            let direction = self.at.place.sub(found.place).normalize_safe();
            found.place = self.at.place.mad(direction, FAR);
        }
        if !self.hunt.allow_place(found.place) {
            let (cell, place) = self.hunt.nearest(found.place);
            found = Spot { cell, place };
        }
        for _ in 0..ATTEMPTS {
            if !self.is_here(found.place) {
                break;
            }
            found = self.anywhere();
        }
        if found.cell != NONE {
            return found;
        }
        if !self.graph.valid_position(found.place) {
            return self.find_after_failure();
        }
        self.find_cell(found.place)
    }

    /// `find_target_point_failed`: anywhere else.
    pub fn find_after_failure(&mut self) -> Spot {
        let mut found = self.at;
        for _ in 0..ATTEMPTS {
            found = self.anywhere();
            if !self.is_here(found.place) {
                break;
            }
        }
        if found.cell != NONE {
            return found;
        }
        self.find_cell(found.place)
    }

    /// `find_node`: a cell for a place, by and by further from it.
    pub fn find_cell(&mut self, place: Vec3) -> Spot {
        let Spot { cell: here, place: from } = self.at;
        let cell = self.hunt.straight(here, from, place);
        if self.graph.valid(cell) && self.hunt.allow_cell(cell) {
            return Spot { cell, place: self.fix(place, cell) };
        }
        if self.graph.valid_position(place) {
            let cell = self.graph.vertex_id(place);
            if self.graph.valid(cell) && self.hunt.allow_cell(cell) {
                return Spot { cell, place: self.fix(place, cell) };
            }
        }
        if let Some(cover) = self.hunt.cover(place) {
            return cover;
        }
        let cell = self.hunt.reachable(place);
        Spot { cell, place: self.graph.position(cell) }
    }

    /// `get_node_in_radius`: a cell that can be reached straight from the middle of `from`.
    pub fn cell_in_radius(&mut self, from: u32, min_radius: f32, max_radius: f32, attempts: u32) -> (u32, bool) {
        let middle = self.graph.position(from);
        let mut cell = NONE;
        for _ in 0..attempts {
            let direction = Vec3::random_dir(self.hunt.random()).normalize();
            let distance = self.hunt.random().rand_f_range(min_radius, max_radius);
            cell = self.hunt.straight(from, middle, middle.mad(direction, distance));
            if cell != NONE && self.hunt.allow_cell(cell) {
                return (cell, true);
            }
        }
        (cell, false)
    }
}

// `CControlPathBuilderBase::m_state`
const PATH_VALID: u32 = 1;
const WAIT_FOR_PATH: u32 = 1 << 1;
const PATH_END: u32 = 1 << 2;
const NO_PATH: u32 = 1 << 3;
const PATH_FAILED: u32 = 1 << 4;

/// How a monster's search for a path stands. Times are in milliseconds of the game.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Search {
    pub now: u32,
    pub target_set: u32,
    pub path_updated: u32,
    pub path_built: u32,
    pub rebuild_time: u32,
    pub failed_since: u32,
    /// `m_distance_to_path_end`: nearer to the end than this the path counts as walked.
    pub end_distance: f32,
    pub has_path: u8,
    pub at_end: u8,
    pub path_actual: u8,
    pub failed: u8,
    pub target_actual: u8,
    /// The monster is in the cell it was sent to.
    pub arrived: u8,
}

/// `update_path_builder_state`
pub fn search_state(s: &Search) -> u32 {
    let mut state = if s.has_path == 0 {
        NO_PATH
    } else if s.at_end != 0 {
        PATH_END
    } else {
        PATH_VALID
    };
    if s.target_set > s.path_updated || (s.path_actual == 0 && s.path_built < s.target_set) {
        state |= WAIT_FOR_PATH;
    }
    if s.failed != 0 {
        state = (state | PATH_FAILED) & !(PATH_VALID | WAIT_FOR_PATH);
    }
    state
}

/// `global_failed`
pub fn failed_lately(s: &Search) -> bool {
    const FAILED_FOR: u32 = 3000;
    s.failed_since.wrapping_add(FAILED_FOR) > s.now
}

/// `target_point_need_update`: is it time to look for another target? `is_path_end` is only asked if it
/// matters.
pub fn needs_target(state: u32, s: &Search, is_path_end: impl FnOnce() -> bool) -> bool {
    if state & PATH_FAILED != 0 {
        true
    } else if state == PATH_VALID {
        if is_path_end() {
            return true;
        }
        if s.target_actual != 0 && !failed_lately(s) {
            return false;
        }
        s.target_set == 0 || s.target_set.wrapping_add(s.rebuild_time) < s.now
    } else if state & WAIT_FOR_PATH != 0 {
        false
    } else if state & NO_PATH != 0 {
        true
    } else {
        state & PATH_END != 0 && s.arrived == 0
    }
}

/// `is_path_end`, for a monster that is on a path: is its end nearer than `distance`?
pub fn is_near_end(path: &[Point], at: u32, place: Vec3, distance: f32) -> bool {
    let Some(ahead) = path.get(at as usize..).and_then(|p| p.get(1..)).filter(|p| !p.is_empty()) else { return true };
    let mut left = place.distance_to(ahead[0].position);
    for part in ahead.windows(2) {
        left += part[0].position.distance_to(part[1].position);
        if left > distance {
            break;
        }
    }
    left < distance
}

// ---- monsters: speed and turning --------------------------------------------------------------

/// `get_velocity_from_path`: how fast to go and to turn. From a point where it turns on the spot it is
/// what comes after.
pub fn path_velocity(path: &[Point], at: u32, velocities: &[Velocity]) -> (f32, f32) {
    let i = at as usize;
    let Some(point) = path.get(i) else {
        note_outside();
        return (0.0, 0.0);
    };
    let mut v = velocity(velocities, point.velocity);
    if is_zero(v.linear, EPS_S) {
        // A velocity of u32::MAX counts as none
        if let Some(next) = path.get(i + 1).filter(|p| p.velocity != NONE) {
            v = velocity(velocities, next.velocity);
        }
    }
    (v.linear.abs(), v.real_angular)
}

/// `velocity_lerp`: what `current` is after `time`. It never goes below 0, even if the target is.
pub fn approach(current: f32, target: f32, acceleration: f32, time: f32) -> f32 {
    if similar(current, target, EPS) {
        current
    } else if target > current {
        let faster = current + acceleration * time;
        if faster > target { target } else { faster }
    } else {
        let slower = current - acceleration * time;
        if slower < 0.0 { 0.0 } else { slower }
    }
}

/// One axis a monster turns around.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub angle: f32,
    pub speed: f32,
    pub acceleration: f32,
    pub target_angle: f32,
    pub target_speed: f32,
}

impl Axis {
    /// Turns for a while. True if it has just reached the target.
    fn turn(&mut self, time: f32, normalize: fn(f32) -> f32) -> bool {
        self.angle = normalize(self.angle);
        self.target_angle = normalize(self.target_angle);
        let was_there = similar(self.angle, self.target_angle, EPS);
        angle::turn(&mut self.angle, self.target_angle, self.speed, time);
        !was_there && similar(self.angle, self.target_angle, EPS)
    }
}

/// The body of a monster: `CControlDirection`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub heading: Axis,
    pub pitch: Axis,
}

/// `CControlDirection::update_frame` after `pitch_correction`. `velocity` is the current one and the
/// one it is getting to, if the speed of turning depends on them. The result has bit 0 for a heading
/// and bit 1 for a pitch that was reached just now.
pub fn turn(body: &mut Body, velocity: Option<(f32, f32)>, time: f32) -> u32 {
    let Body { heading, pitch } = body;
    let difference = clamp(angle::difference(pitch.angle, pitch.target_angle) * 4.0, PI_DIV_6, 5.0 * PI_DIV_6);
    pitch.speed = difference;
    pitch.target_speed = difference;
    heading.speed = match velocity {
        // Slower while it speeds up
        Some((current, target)) if !is_zero(current, EPS_S) && !is_zero(target, EPS_S) => heading.target_speed * current / (target + EPS_L),
        _ => approach(heading.speed, heading.target_speed, heading.acceleration, time),
    };
    let heading_reached = heading.turn(time, angle::normalize);
    pitch.speed = approach(pitch.speed, pitch.target_speed, pitch.acceleration, time);
    let pitch_reached = pitch.turn(time, angle::normalize_signed);
    heading_reached as u32 | (pitch_reached as u32) << 1
}

/// `pitch_correction` by the path: along the part it is on, if that is longer than a metre.
pub fn pitch_of_path(path: &[Point], at: u32) -> Option<f32> {
    let (from, to) = (path.get(at as usize)?.position, path.get((at as usize).checked_add(1)?)?.position);
    (from.distance_to_sqr(to) > 1.0).then(|| -to.sub(from).p())
}

/// `pitch_correction` by the ground: along the slope of the cell in the direction it looks in.
pub fn pitch_of_ground(graph: &LevelGraph, cell: u32, place: Vec3, direction: Vec3) -> f32 {
    let plane = graph.slope(cell);
    let on_ground = plane.project(place);
    -plane.project(on_ground.mad(direction, 1.0)).sub(on_ground).p()
}

/// `face_target`: the heading to look at `place`, turned a little further to the side it comes from.
pub fn heading_to(from: Vec3, place: Vec3, current: f32, further: f32) -> f32 {
    let yaw = -place.sub(from).h();
    angle::normalize(yaw + if angle::normalize_signed(yaw - current) > 0.0 { further } else { -further })
}

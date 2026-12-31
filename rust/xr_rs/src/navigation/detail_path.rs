//! `CDetailPathManager::build_smooth_path`, ported from `src/xrGame/detail_path_manager_smooth.cpp`
//! and `detail_path_manager_inline.h`.
//!
//! The level graph gives a way from cell to cell. Here it becomes one that somebody can walk:
//! as few key points as possible, each in sight of the one before, and between two of them an arc,
//! a straight line along a tangent and another arc. How tight an arc is depends on the speed, and
//! every speed the NPC may use is tried until one fits between the walls.

#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]

use super::level_graph::{nearest_on_contour, v2d, v3d, LevelGraph, NONE};
use super::note_outside;
use crate::math::scalar::{clamp, i_floor, is_zero, similar};
use crate::math::{crt, Vec2, Vec3, EPS, EPS_L, EPS_S, PI, PI_MUL_2};

/// An entry of `CDetailPathManager::VELOCITIES`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Velocity {
    /// A bit for each kind of movement it stands for.
    pub id: u32,
    /// Metres per second; below 0 for walking backwards.
    pub linear: f32,
    pub angular: f32,
    pub real_angular: f32,
}

/// `STravelPathPoint`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub position: Vec3,
    pub vertex_id: u32,
    pub velocity: u32,
}

/// `STravelPoint`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KeyPoint {
    pub position: Vec2,
    pub vertex_id: u32,
}

/// What the manager was told before it was asked for a path.
pub struct Request<'a> {
    /// The way from cell to cell; never empty.
    pub level_path: &'a [u32],
    pub velocities: &'a [Velocity],
    pub start_position: Vec3,
    pub start_direction: Vec3,
    pub dest_position: Vec3,
    pub dest_direction: Vec3,
    /// The velocities that may be used, and those of them to try first.
    pub velocity_mask: u32,
    pub desirable_mask: u32,
    /// How far a patrol path goes on past its end.
    pub extrapolate_length: f32,
    pub try_min_time: bool,
    pub use_dest_orientation: bool,
    pub state_patrol_path: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// None of the velocities may be used.
    NoVelocity,
    None,
    Found,
}

/// Builds paths and keeps the last one.
#[derive(Default)]
pub struct Builder {
    /// Empty unless a path was found.
    pub points: Vec<Point>,
    pub key_points: Vec<KeyPoint>,
    /// The destination, moved into its cell if it was outside.
    pub corrected_dest_position: Vec3,
    /// The last point before the part that a patrol path adds; only set if a path was found.
    pub last_patrol_point: u32,
    attempt: Vec<Point>,
    usable: Vec<Velocity>,
}

/// `STrajectoryPoint` without its circle
#[derive(Clone, Copy, Default)]
struct Stop {
    at: KeyPoint,
    direction: Vec2,
}

/// `SCirclePoint`: a circle that an NPC turns on, the point where it changes to the straight line
/// or comes from it, and the angle between there and the NPC's own place.
#[derive(Clone, Copy, Default)]
struct Turn {
    center: Vec2,
    radius: f32,
    point: Vec2,
    angle: f32,
}

/// A `Stop` with one of the velocities to try
#[derive(Clone, Copy)]
struct Moving {
    stop: Stop,
    velocity: Velocity,
}

/// The velocities to use for the straight parts: the highest and the lowest of the desirable ones.
#[derive(Clone, Copy)]
struct Straight {
    forward: u32,
    backward: u32,
}

/// Where the path is not to be found, the reason C++ gives up without a word.
struct Blocked;

fn is_negative(a: f32) -> bool {
    !is_zero(a, EPS_S) && a < 0.0
}

/// An angle in the range from 0 to 2 pi.
fn yaw(direction: Vec2) -> f32 {
    not_negative(direction.h())
}
fn not_negative(angle: f32) -> f32 {
    if angle >= 0.0 {
        angle
    } else {
        angle + PI_MUL_2
    }
}

/// `adjust_point`
fn on_circle(center: Vec2, yaw: f32, radius: f32) -> Vec2 {
    center.mad(Vec2::new(-crt::sinf(yaw), crt::cosf(yaw)), radius)
}

/// `assign_angle`: how far to turn from one yaw to another, given on which side.
/// `other_way` is for the end of the line if both velocities have the same sign.
fn turn_angle(from: f32, to: f32, positive: bool, other_way: bool) -> f32 {
    let angle = if positive {
        if to >= from {
            to - from
        } else {
            PI_MUL_2 - from + to
        }
    } else if to <= from {
        to - from
    } else {
        to - from - PI_MUL_2
    };
    if !other_way {
        angle
    } else if angle <= 0.0 {
        angle + PI_MUL_2
    } else {
        angle - PI_MUL_2
    }
}

/// `compute_circles`: the two circles that touch the direction at a stop.
fn circles(m: &Moving) -> Option<[Turn; 2]> {
    if is_zero(m.velocity.angular, EPS_S) {
        return None;
    }
    let radius = m.velocity.linear.abs() / m.velocity.angular;
    let (p, d) = (m.stop.at.position, m.stop.direction);
    let turn = |x, y| Turn { center: Vec2::new(x, y), radius, ..Turn::default() };
    Some([
        turn(d.y * radius + p.x, -d.x * radius + p.y),
        turn(-d.y * radius + p.x, d.x * radius + p.y),
    ])
}

/// `coincide_directions`: does the line leave the circle the way the NPC goes round it?
fn directions_agree(start: &Turn, start_cross: f32, dest: &Turn, dest_cross: f32) -> bool {
    let line = dest.point.sub(start.point);
    if is_zero(start_cross, EPS_S) {
        dest_cross * line.cross_z(dest.point.sub(dest.center)) >= 0.0
    } else {
        start_cross * line.cross_z(start.point.sub(start.center)) >= 0.0
    }
}

/// `compute_tangent`: the line from one circle to the other that fits the directions on both, given
/// by its end on each. `same_sign`: both velocities go forwards or both go backwards.
fn tangent(start: &Stop, on_start: &Turn, dest: &Stop, on_dest: &Turn, same_sign: bool) -> Option<[Turn; 2]> {
    // Yaw as seen from the centre, and on which side of its direction the NPC has the centre
    let seen = |stop: &Stop, turn: &Turn| {
        let mut direction = stop.at.position.sub(turn.center);
        if is_zero(direction.square_magnitude(), EPS_S) {
            direction = stop.direction;
        }
        (yaw(direction), stop.direction.cross_z(direction))
    };
    let (start_yaw, start_cross) = seen(start, on_start);
    let (dest_yaw, dest_cross) = seen(dest, on_dest);

    let yaw1 = yaw(on_dest.center.sub(on_start.center));
    let mut yaw2 = yaw1;
    let (r1, r2) = (on_start.radius, on_dest.radius);
    let cosine = if start_cross * dest_cross >= 0.0 {
        // Tangents on the outside
        if on_start.center.similar(on_dest.center, EPS_S) {
            if !similar(r1, r2, EPS_S) {
                return None;
            }
            // One and the same circle
            let mut first = *on_start;
            first.point = on_circle(on_start.center, dest_yaw, r1);
            first.angle = turn_angle(start_yaw, dest_yaw, start_cross >= 0.0, false);
            return Some([first, Turn { angle: 0.0, ..first }]);
        }
        let distance = on_start.center.distance_to(on_dest.center);
        let difference = r1 - r2;
        if difference.abs() > distance && !similar(difference.abs(), distance, EPS_S) {
            return None;
        }
        difference / distance
    } else {
        // Tangents that cross between the circles
        let distance = on_start.center.distance_to(on_dest.center);
        if r1 + r2 > distance && !similar(r1 + r2, distance, EPS_S) {
            return None;
        }
        yaw2 = if yaw1 < PI { yaw1 + PI } else { yaw1 - PI };
        (r1 + r2) / distance
    };
    let alpha = not_negative(crt::acosf(clamp(cosine, -0.99999, 0.99999)));

    let ends = |to1: f32, to2: f32, wrap: fn(f32) -> f32| {
        let (mut a, mut b) = (*on_start, *on_dest);
        a.point = on_circle(a.center, to1, r1);
        b.point = on_circle(b.center, to2, r2);
        a.angle = turn_angle(start_yaw, wrap(to1), start_cross >= 0.0, false);
        b.angle = turn_angle(dest_yaw, wrap(to2), dest_cross >= 0.0, same_sign);
        [a, b]
    };
    let below_full = |a: f32| if a < PI_MUL_2 { a } else { a - PI_MUL_2 };
    let first = ends(yaw1 + alpha, yaw2 + alpha, below_full);
    if directions_agree(&first[0], start_cross, &first[1], dest_cross) {
        return Some(first);
    }
    Some(ends(yaw1 - alpha, yaw2 - alpha, not_negative))
}

/// `build_circle_trajectory` from the stop to `turn.point`. At the start of the path it returns the
/// vertex where the arc ends; at the end, where it goes against the direction of the path, the arc
/// is added the other way round.
fn add_arc(graph: &LevelGraph, m: &Moving, turn: &Turn, at_start: bool, path: &mut Vec<Point>) -> Result<u32, Blocked> {
    const MIN_DISTANCE: f32 = 0.1;
    let KeyPoint { position: place, mut vertex_id } = m.stop.at;
    let velocity = m.velocity.id;
    let length = turn.radius * turn.angle.abs();
    if length <= MIN_DISTANCE {
        let position = v3d(place);
        if at_start || path.last().is_some_and(|p| !p.position.similar(position, EPS_S)) {
            path.push(Point { position, vertex_id, velocity });
        }
        return Ok(vertex_id);
    }
    let from = path.len();
    let mut direction = place.sub(turn.center);
    if !is_zero(direction.square_magnitude(), EPS_S) {
        direction = direction.normalize();
    } else {
        direction = Vec2::new(1.0, 0.0);
    }
    let steps = if is_zero(m.velocity.angular, EPS_S) {
        1
    } else {
        let by_angle = i_floor(turn.angle.abs() / m.velocity.angular * 10.0 + 1.5);
        match by_angle.min(i_floor(length / MIN_DISTANCE + 1.5)) {
            0 => 1,
            steps => steps,
        }
    };
    let last = if at_start { steps } else { steps - 1 };

    let sin_of_sum = |(sin_a, cos_a): (f32, f32), (sin_b, cos_b): (f32, f32)| sin_a * cos_b + cos_a * sin_b;
    let cos_of_sum = |(sin_a, cos_a): (f32, f32), (sin_b, cos_b): (f32, f32)| cos_a * cos_b - sin_a * sin_b;
    let begin = (-direction.x, direction.y);
    let step = (crt::sinf(turn.angle / steps as f32), crt::cosf(turn.angle / steps as f32));
    let mut turned = (0.0, 1.0);
    let mut previous = place;
    for _ in 0..=last {
        let p = Vec2::new(
            -sin_of_sum(begin, turned) * turn.radius + turn.center.x,
            cos_of_sum(begin, turned) * turn.radius + turn.center.y,
        );
        vertex_id = graph.straight_to_position(vertex_id, previous, p).ok_or(Blocked)?;
        path.push(Point { position: v3d(p), vertex_id, velocity });
        turned = (sin_of_sum(step, turned), cos_of_sum(step, turned));
        previous = p;
    }
    if !at_start {
        path[from..].reverse();
    }
    Ok(vertex_id)
}

/// `create_straight_path` with the points added to a path
fn add_line(graph: &LevelGraph, vertex_id: u32, start: Vec2, finish: Vec2, velocity: u32, path: &mut Vec<Point>) -> bool {
    graph.straight_path(vertex_id, start, finish, false, false, &mut |p| {
        path.push(Point { position: p.position, vertex_id: p.vertex_id, velocity })
    })
}

/// `build_trajectory`: arc, line, arc.
fn add_trajectory(
    graph: &LevelGraph,
    start: &Moving,
    dest: &Moving,
    [leave, arrive]: &[Turn; 2],
    straight: u32,
    path: &mut Vec<Point>,
) -> Result<(), Blocked> {
    let vertex_id = add_arc(graph, start, leave, true, path)?;
    if graph.is_over(vertex_id, arrive.point) {
        path.push(Point { position: v3d(arrive.point), vertex_id, velocity: straight });
    } else if !add_line(graph, vertex_id, leave.point, arrive.point, straight, path) {
        return Err(Blocked);
    }
    add_arc(graph, dest, arrive, false, path).map(|_| ())
}

/// `std::sort` of up to four entries. Entries of the same time keep their order; the comparisons are
/// those of Microsoft's library, which count if a time is not a number.
fn sort_by_time(list: &mut [(f32, [Turn; 2])]) {
    for i in 1..list.len() {
        let entry = list[i];
        let mut at = i;
        if entry.0 < list[0].0 {
            at = 0;
        } else {
            while entry.0 < list[at - 1].0 {
                at -= 1;
            }
        }
        list[at..=i].rotate_right(1);
    }
}

/// `validate_vertex_position`: moves a position that is not in its cell to the nearest place there.
fn into_cell(graph: &LevelGraph, p: KeyPoint) -> Vec2 {
    if graph.valid_position(v3d(p.position)) && graph.is_over(p.vertex_id, p.position) {
        return p.position;
    }
    let contour = graph.contour(p.vertex_id);
    let nearest = nearest_on_contour(v3d(p.position), &contour).1;
    let inwards = contour[0].add(contour[2]).mul(0.5).sub(nearest).normalize().mul(EPS_L);
    v2d(nearest.add(inwards))
}

fn direction_or_north(direction: Vec2) -> Vec2 {
    if direction.square_magnitude() < EPS_L {
        Vec2::new(0.0, 1.0)
    } else {
        direction.normalize()
    }
}

/// `compute_better_key_point`: moves the middle one of three key points towards the inside of the
/// corner, as far as both ways stay free. `reverse`: the ways are walked from the end.
fn pull_in(graph: &LevelGraph, p0: &KeyPoint, p1: &KeyPoint, p2: &KeyPoint, reverse: bool) -> KeyPoint {
    let mut result = *p1;
    let dist02 = p2.position.distance_to(p0.position);
    let dist12 = p2.position.distance_to(p1.position);
    let to1 = p1.position.sub(p2.position).normalize();
    let to0 = p0.position.sub(p2.position).normalize();
    let cos_alpha = clamp(to1.dot(to0), -0.99999, 0.99999);
    let direction = to1.mul(-1.0);
    let (mut a, mut b, mut c) = (0.0f32, 1.0f32, 1.0f32);
    let d = dist12 - dist02 / cos_alpha * 0.5;
    let (from, to) = if reverse { (p2, p0) } else { (p0, p2) };
    loop {
        let position = direction.mul(d * c).add(p1.position);
        if !graph.valid_position(v3d(position)) {
            return *p1;
        }
        let vertex_id = graph.straight_to_position(from.vertex_id, from.position, position);
        match vertex_id.filter(|&id| graph.straight_to_position(id, position, to.position).is_some()) {
            Some(vertex_id) => {
                a = c;
                result = KeyPoint { position, vertex_id };
            }
            None => b = c,
        }
        c = (a + b) * 0.5;
        if similar(a, b, 0.01) {
            return result;
        }
    }
}

/// `better_key_point`: is the corner at `a` wider than at `b`?
fn is_wider(p0: &KeyPoint, p2: &KeyPoint, a: &KeyPoint, b: &KeyPoint) -> bool {
    let cosine = |corner: &KeyPoint| {
        let to = |p: &KeyPoint| p.position.sub(corner.position).normalize();
        to(p0).dot(to(p2))
    };
    cosine(a) < cosine(b)
}

impl Builder {
    /// `build_smooth_path`
    pub fn build(&mut self, graph: &LevelGraph, request: &Request) -> Way {
        self.points.clear();
        let stop = |position: Vec3, direction: Vec2, vertex_id: u32| {
            let position = into_cell(graph, KeyPoint { position: v2d(position), vertex_id });
            Stop { at: KeyPoint { position, vertex_id }, direction: direction_or_north(direction) }
        };
        let (Some(&first), Some(&last)) = (request.level_path.first(), request.level_path.last()) else {
            return Way::None;
        };
        let start = stop(request.start_position, v2d(request.start_direction), first);
        let dest_direction =
            if request.use_dest_orientation { v2d(request.dest_direction) } else { Vec2::new(0.0, 1.0) };
        let dest = stop(request.dest_position, dest_direction, last);
        let Vec2 { x, y: z } = dest.at.position;
        self.corrected_dest_position = Vec3::new(x, graph.plane_y(&graph.vertex(last), x, z), z);

        let Some(straight) = self.choose_velocities(request) else { return Way::NoVelocity };
        if self.find_key_points(graph, request.level_path, &start.at, &dest.at).is_err() {
            return Way::None;
        }
        self.improve_key_points(graph);
        if self.connect_key_points(graph, request, start, dest, straight).is_err() {
            self.points.clear();
            return Way::None;
        }
        self.add_patrol_point(graph, request);
        let mut ground = graph.ground();
        for p in &mut self.points {
            p.position.y = ground.y(p.vertex_id, p.position.x, p.position.z);
        }
        Way::Found
    }

    /// The part of `init_build` about velocities. The desirable ones come first, the last of them at
    /// the front.
    fn choose_velocities(&mut self, request: &Request) -> Option<Straight> {
        let has = |mask: u32, id: u32| mask & id == id;
        let mut straight = Straight { forward: NONE, backward: NONE };
        let (mut highest, mut lowest) = (-f32::MAX, f32::MAX);
        self.usable.clear();
        for v in request.velocities.iter().filter(|v| has(request.velocity_mask, v.id)) {
            if !has(request.desirable_mask, v.id) {
                self.usable.push(*v);
                continue;
            }
            self.usable.insert(0, *v);
            if highest < v.linear {
                straight.forward = v.id;
                highest = v.linear;
            }
            if lowest > v.linear {
                straight.backward = v.id;
                lowest = v.linear;
            }
        }
        (!self.usable.is_empty()).then_some(straight)
    }

    /// `fill_key_points`: goes over the way from cell to cell and leaves out what can be walked past
    /// in a straight line. How far that is, it finds by halving.
    fn find_key_points(&mut self, graph: &LevelGraph, way: &[u32], start: &KeyPoint, dest: &KeyPoint) -> Result<(), Blocked> {
        self.key_points.clear();
        let mut from = *start;
        let sees_dest = |from: &KeyPoint| graph.straight_to_position(from.vertex_id, from.position, dest.position).is_some();
        let n = way.len() - 1;
        let mut done = 0;
        // Cell `i` can be reached, `m` can not (or is the last), and `j` is tried next
        let (mut i, mut j, mut m) = (0, n, n);
        while done < n {
            if graph.straight_to_vertex(from.vertex_id, from.position, way[j]) && (j != n || sees_dest(&from)) {
                i = j;
                j = (i + m) / 2;
            } else {
                m = j;
                j = (i + j) / 2;
            }
            if i + 1 < m {
                continue;
            }
            if i <= done {
                return Err(Blocked);
            }
            done = i;
            self.key_points.push(from);
            if i == n {
                if !sees_dest(&from) {
                    return Err(Blocked);
                }
                self.key_points.push(*dest);
                break;
            }
            from = KeyPoint { vertex_id: way[done], position: v2d(graph.position(way[done])) };
            (j, m) = (n, n);
        }
        Ok(())
    }

    /// `postprocess_key_points`
    fn improve_key_points(&mut self, graph: &LevelGraph) {
        let points = &mut self.key_points;
        if points.len() < 3 {
            return;
        }
        if points[points.len() - 2].position.similar(points[points.len() - 1].position, EPS_S) {
            points.pop();
        }
        for i in 1..points.len() - 1 {
            let (before, after) = (points[i - 1], points[i + 1]);
            let a = pull_in(graph, &before, &points[i], &after, false);
            let b = pull_in(graph, &after, &points[i], &before, true);
            points[i] = if is_wider(&before, &after, &a, &b) { a } else { b };
        }
    }

    /// `build_path_via_key_points`
    fn connect_key_points(
        &mut self,
        graph: &LevelGraph,
        request: &Request,
        start: Stop,
        dest: Stop,
        straight: Straight,
    ) -> Result<(), Blocked> {
        let mut from = start;
        // No key points at all: start and end are in the same cell
        let count = self.key_points.len().max(2);
        for i in 1..count {
            if i == count - 1 {
                return self.connect(graph, request, &from, &dest, true, straight);
            }
            let at = self.key_points[i];
            let direction = self.key_points[i + 1].position.sub(at.position).normalize();
            self.connect(graph, request, &from, &Stop { at, direction }, false, straight)?;

            // Go on in the direction in which the path arrives
            let mut arrival;
            loop {
                let [.., a, b] = self.points[..] else {
                    // C++ looks in front of the first point
                    note_outside();
                    return Err(Blocked);
                };
                arrival = v2d(b.position).sub(v2d(a.position));
                if !is_zero(arrival.magnitude(), EPS_S) {
                    break;
                }
                self.points.pop();
            }
            arrival = arrival.normalize();
            self.points.pop();
            if self.points.last().is_some_and(|p| is_negative(linear_velocity(request, p.velocity))) {
                arrival = arrival.mul(-1.0);
            }
            from = Stop { at, direction: arrival };
        }
        Ok(())
    }

    /// `compute_path`: tries all velocities at both ends and adds the first way that fits, or with
    /// `try_min_time` the quickest.
    fn connect(
        &mut self,
        graph: &LevelGraph,
        request: &Request,
        start: &Stop,
        dest: &Stop,
        is_last: bool,
        straight: Straight,
    ) -> Result<(), Blocked> {
        const STAND: [Velocity; 1] = [Velocity { id: NONE, linear: 0.0, angular: PI_MUL_2, real_angular: PI_MUL_2 }];
        let Builder { points, attempt, usable, .. } = self;
        let at_end = if is_last && !request.use_dest_orientation { &STAND[..] } else { &usable[..] };
        let size = points.len();
        let mut min_time = f32::MAX;
        for &velocity in usable.iter() {
            let mut from = Moving { stop: *start, velocity };
            let start_backwards = is_negative(velocity.linear);
            let line = if start_backwards { straight.backward } else { straight.forward };
            if start_backwards {
                from.stop.direction = from.stop.direction.mul(-1.0);
            }
            // Stays set for all that follow, as in C++
            let mut dest_backwards = false;
            for &velocity in at_end {
                let mut to = Moving { stop: *dest, velocity };
                dest_backwards |= is_negative(velocity.linear);
                if start_backwards {
                    to.stop.direction = to.stop.direction.mul(-1.0);
                }
                attempt.clear();
                let same_sign = start_backwards == dest_backwards;
                let Some(time) = quickest_trajectory(graph, request, &from, &to, same_sign, line, attempt) else {
                    continue;
                };
                if !request.try_min_time || time < min_time {
                    min_time = time;
                    points.truncate(size);
                    points.extend_from_slice(attempt);
                    if !request.try_min_time {
                        return Ok(());
                    }
                }
            }
        }
        if similar(min_time, f32::MAX, EPS) {
            Err(Blocked)
        } else {
            Ok(())
        }
    }

    /// `add_patrol_point`: a patrol path goes on in a straight line, so that the NPC does not slow
    /// down before the next one is ready.
    fn add_patrol_point(&mut self, graph: &LevelGraph, request: &Request) {
        self.last_patrol_point = (self.points.len() as u32).wrapping_sub(1);
        if !request.state_patrol_path || is_zero(request.extrapolate_length, EPS_S) {
            return;
        }
        let [.., before, last] = self.points[..] else { return };
        let mut direction = last.position.sub(before.position);
        direction.y = 0.0;
        if !(direction.magnitude() > EPS_S) {
            return;
        }
        let finish = last.position.add(direction.normalize().mul(request.extrapolate_length));
        add_line(graph, last.vertex_id, v2d(last.position), v2d(finish), last.velocity, &mut self.points);
    }
}

/// `velocity(id).linear_velocity`. C++ reads past the list if none of the velocities is desirable and
/// the straight parts have none.
fn linear_velocity(request: &Request, id: u32) -> f32 {
    request.velocities.iter().find(|v| v.id == id).map_or_else(
        || {
            note_outside();
            0.0
        },
        |v| v.linear,
    )
}

/// `compute_trajectory`: finds the up to four ways of arc, line and arc, and adds the quickest that
/// is free. Returns the time it takes.
fn quickest_trajectory(
    graph: &LevelGraph,
    request: &Request,
    start: &Moving,
    dest: &Moving,
    same_sign: bool,
    straight: u32,
    path: &mut Vec<Point>,
) -> Option<f32> {
    let (start_circles, dest_circles) = (circles(start)?, circles(dest)?);
    let mut ways = [(0.0, [Turn::default(); 2]); 4];
    let mut count = 0;
    for a in &start_circles {
        for b in &dest_circles {
            let Some(ends) = tangent(&start.stop, a, &dest.stop, b, same_sign) else { continue };
            if ends.iter().all(|t| graph.valid_position(v3d(t.point))) {
                ways[count].1 = ends;
                count += 1;
            }
        }
    }
    let ways = &mut ways[..count];
    let speed = linear_velocity(request, straight).abs();
    let slowness = if is_zero(speed, EPS_S) { 0.0 } else { 1.0 / speed };
    for (time, [leave, arrive]) in ways.iter_mut() {
        *time = leave.angle.abs() / start.velocity.angular
            + arrive.angle.abs() / dest.velocity.angular
            + leave.point.distance_to(arrive.point) * slowness;
    }
    sort_by_time(ways);
    ways.iter().find_map(|(time, ends)| {
        path.clear();
        add_trajectory(graph, start, dest, ends, straight, path).is_ok().then_some(*time)
    })
}

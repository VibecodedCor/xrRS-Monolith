//! `CMovementManager`: how somebody follows the smooth path. Ported from `src/xrGame/movement_manager*.cpp`, with the choice
//! of the next place to wander to from `game_location_selector_inline.h` and two sums over the path from
//! `detail_path_manager.cpp`. How it gets to that path is in [`super::journey`].

use super::detail_path::Point;
use super::game_graph::{terrain_fits, GameGraph};
use super::note_outside;
use crate::math::{Vec3, EPS_L};

// ---- along the path ---------------------------------------------------------------------------

/// Where an NPC is on its path after a while (`path_position`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    /// The last point it has passed, or where it was.
    pub place: Vec3,
    /// From there to the next point, not normalized.
    pub to_next: Vec3,
    /// How far it still goes from there. The path is over if this is 0 and `at` the last point.
    pub left: f32,
    pub distance_to_next: f32,
    /// The point of the path that it is at.
    pub at: u32,
}

/// `path_position`. There must be a point after `at`.
pub fn go_along(path: &[Point], at: u32, from: Vec3, speed: f32, time: f32) -> Progress {
    let mut left = speed * time;
    let mut i = at as usize;
    let Some(last) = path.len().checked_sub(1).filter(|&last| i < last) else {
        note_outside();
        return Progress { place: from, to_next: Vec3::default(), left: 0.0, distance_to_next: 0.0, at };
    };
    let position = |i: usize| path[i].position;
    // It may have been pushed past points, or taken a corner short
    while i + 1 < last {
        let to_current = from.distance_to(position(i));
        let to_next = from.distance_to(position(i + 1));
        let between = position(i).distance_to(position(i + 1));
        if !(to_current > between && to_current > to_next) {
            break;
        }
        i += 1;
    }
    let mut place = from;
    let mut to_next = position(i + 1).sub(place);
    let mut distance_to_next = to_next.magnitude();
    while left > distance_to_next {
        place = position(i + 1);
        left -= distance_to_next;
        i += 1;
        if i == last {
            left = 0.0;
            break;
        }
        to_next = position(i + 1).sub(place);
        distance_to_next = to_next.magnitude();
    }
    Progress { place, to_next, left, distance_to_next, at: i as u32 }
}

/// One step of an NPC, for the physics (`move_along_path`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stride {
    pub place: Vec3,
    pub velocity: Vec3,
    /// The speed it has then.
    pub speed: f32,
}

/// From what [`go_along`] found to the place the NPC wants to be at and how it gets there.
pub fn stride(p: &Progress, speed: f32, time: f32) -> Stride {
    let motion = p.to_next.mul(p.left / p.distance_to_next);
    let mut direction = p.to_next.normalize_safe();
    // Never quite straight up or down
    if direction.y > 0.9 {
        direction.y = 0.8;
    }
    if direction.y < -0.9 {
        direction.y = -0.8;
    }
    let real_speed = (motion.magnitude() + speed * time - p.left) / time;
    Stride {
        place: p.place.add(motion),
        velocity: direction.normalize_safe().mul(speed),
        speed: 0.5 * speed + 0.5 * real_speed,
    }
}

/// `predict_position`: where an NPC will be, and the point of the path that it is at then.
pub fn predict(path: &[Point], at: u32, from: Vec3, speed: f32, time: f32) -> (Vec3, u32) {
    let Some(last) = path.len().checked_sub(1) else { return (from, at) };
    let mut i = at as usize;
    if i > last {
        note_outside();
        return (path[last].position, last as u32);
    }
    let mut start = from;
    let mut left = speed * time;
    let mut first = true;
    while i < last {
        let next = path[i + 1].position;
        let distance = start.distance_to(next);
        // In the middle of the path it has passed a point that it is exactly at
        if if first { distance >= left } else { distance > left } {
            let place = if next.similar(start, EPS_L) { next } else { next.sub(start).normalize().mul(left).add(start) };
            return (place, i as u32);
        }
        left -= distance;
        i += 1;
        start = next;
        first = false;
    }
    (path[last].position, last as u32)
}

fn lengths(path: &[Point], at: u32) -> impl Iterator<Item = f32> + '_ {
    path.get(at as usize..).unwrap_or(&[]).windows(2).map(|p| p[0].position.distance_to(p[1].position))
}

/// `update_distance_to_target`: the length of the path from a point to its end.
pub fn length_from(path: &[Point], at: u32) -> f32 {
    lengths(path, at).fold(0.0, |sum, d| sum + d)
}

/// `distance_to_destination_greater`: is the rest of the path at least so long?
pub fn is_length_at_least(path: &[Point], at: u32, length: f32) -> bool {
    let mut sum = 0.0;
    lengths(path, at).any(|d| {
        sum += d;
        sum >= length
    })
}

/// `location_on_path`: the end of the first part of the path that is longer than `distance`, else the
/// last point. C++ never adds the parts up, and scripts have got used to what it answers.
pub fn point_after(path: &[Point], at: u32, distance: f32) -> Option<&Point> {
    match lengths(path, at).position(|d| d > distance) {
        Some(i) => path.get(at as usize + i + 1),
        None => path.last(),
    }
}

// ---- where to wander --------------------------------------------------------------------------

/// What only the game knows.
pub trait Wanderer {
    /// May the NPC go to this cell of the level?
    fn may_enter(&mut self, cell: u32) -> bool;
    /// `Random.randI(0, count)`
    fn draw(&mut self, count: u32) -> u32;
}

/// `select_random_location`: the next vertex of the game graph for an NPC that has no goal, on the
/// same level. It turns back only if there is no other way.
pub fn wander(graph: &GameGraph, level: u8, start: u32, previous: u32, terrains: &[[u8; 4]], npc: &mut impl Wanderer) -> u32 {
    let mut ways = Vec::new();
    for edge in graph.edges(graph.vertex(start)) {
        let id = edge.vertex_id as u32;
        if id == previous {
            continue;
        }
        let vertex = graph.vertex(id);
        if vertex.level_id() != level || !npc.may_enter(vertex.level_vertex_id()) {
            continue;
        }
        // The more of the NPC's terrains it is, the more likely it is chosen
        let fitting = terrains.iter().filter(|&&mask| terrain_fits(mask, vertex.terrain)).count();
        ways.extend(std::iter::repeat_n(id, fitting));
    }
    if ways.is_empty() {
        let back = start != previous && npc.may_enter(graph.vertex(previous).level_vertex_id());
        return if back { previous } else { start };
    }
    let choice = npc.draw(ways.len() as u32) as usize;
    ways.get(choice).copied().unwrap_or(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(xs: &[f32]) -> Vec<Point> {
        xs.iter().map(|&x| Point { position: Vec3::new(x, 0.0, 0.0), vertex_id: 0, velocity: 0 }).collect()
    }

    #[test]
    fn walks_from_point_to_point() {
        let p = path(&[0.0, 1.0, 3.0, 6.0]);
        let progress = go_along(&p, 0, Vec3::new(0.5, 0.0, 0.0), 1.0, 1.0);
        assert_eq!((progress.at, progress.place.x, progress.left, progress.distance_to_next), (1, 1.0, 0.5, 2.0));
        assert_eq!(stride(&progress, 1.0, 1.0).place.x, 1.5);
        assert_eq!(predict(&p, 0, Vec3::new(0.5, 0.0, 0.0), 1.0, 1.0), (Vec3::new(1.5, 0.0, 0.0), 1));
        let end = go_along(&p, 0, Vec3::default(), 100.0, 1.0);
        assert_eq!((end.at, end.place.x, end.left), (3, 6.0, 0.0));
        assert_eq!(length_from(&p, 1), 5.0);
        assert!(is_length_at_least(&p, 1, 5.0) && !is_length_at_least(&p, 2, 5.0));
        assert_eq!(point_after(&p, 0, 1.5).unwrap().position.x, 3.0);
    }
}

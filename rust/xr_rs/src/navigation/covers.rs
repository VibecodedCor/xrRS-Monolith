//! Where NPCs take cover: which cells of a level are cover points, the tree that finds those around a
//! place, and how each kind of search rates a point. Ported from `src/xrGame/cover_manager.cpp`,
//! `quadtree_inline.h`, `cover_evaluators.cpp` and `ai/monsters/monster_cover_manager.cpp`.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::level_graph::LevelGraph;
use crate::math::{angle, crt, scalar, Vec3, EPS_L, EPS_S, PI_DIV_2, PI_DIV_6, PI_MUL_2};

/// `compute_static_cover`: the cells at the corners of walls and other obstacles.
pub fn cover_points(graph: &LevelGraph) -> Vec<u32> {
    let count = graph.vertex_count();
    // `edge_vertex`: a cell next to one that cannot be entered. The C++ also asks for less than 16
    // units of cover on that side, but there are never more than 15.
    let at_edge: Vec<bool> = (0..count)
        .map(|id| {
            let v = graph.vertex(id);
            v.has_cover() && (0..4).any(|i| !graph.valid(v.link(i)))
        })
        .collect();
    let critical = |id: u32| {
        let v = graph.vertex(id);
        // `cover`: is the cell one step along `first` and one along `second` at an edge too?
        let continues = |first: u32, second: u32| {
            let next = v.link(first);
            graph.valid(next) && {
                let next = graph.vertex(next).link(second);
                graph.valid(next) && at_edge[next as usize]
            }
        };
        // `critical_point`: blocked on one side, and a neighbour across is blocked or at an edge
        [(0, 1, 3), (2, 1, 3), (1, 0, 2), (3, 0, 2)].iter().any(|&(side, a, b)| {
            !graph.valid(v.link(side))
                && (!graph.valid(v.link(a)) || !graph.valid(v.link(b)) || continues(a, side) || continues(b, side))
        })
    };
    (0..count).filter(|&id| at_edge[id as usize] && critical(id)).collect()
}

/// `CQuadTree<CCoverPoint>`. The covers are known by their address. In which order
/// they are found depends on the order in which they came, and the first of equal covers is taken.
pub struct Tree {
    center: Vec3,
    radius: f32,
    max_depth: u32,
    /// Children are places in `nodes`, or in `covers` below the last level, plus 1. 0 is none.
    root: u32,
    nodes: Vec<[u32; 4]>,
    free_nodes: Vec<u32>,
    covers: Vec<Cover>,
    free_covers: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Cover {
    object: usize,
    position: Vec3,
    next: u32,
}

/// `neighbour_index`: 2 for the half with the larger x, 1 for the half with the larger z.
fn quarter(position: Vec3, center: Vec3) -> u32 {
    let (x, z) = (!(position.x <= center.x), !(position.z <= center.z));
    (x as u32) << 1 | z as u32
}
fn center_of(quarter: u32, center: Vec3, distance: f32) -> Vec3 {
    let step = |bit: u32, c: f32| if quarter & bit != 0 { c + distance } else { c - distance };
    Vec3::new(step(2, center.x), center.y, step(1, center.z))
}

impl Tree {
    pub fn new(min: Vec3, max: Vec3, min_cell_size: f32) -> Tree {
        let radius = scalar::max(max.x - min.x, max.z - min.z) * 0.5;
        // C++ takes logarithms in single precision. That matters only if the size of the level in
        // cells is a power of two times the root of two, to seven digits.
        let depth = (f64::from(2.0 * radius / min_cell_size).log2() + 0.5).floor().abs();
        Tree {
            center: min.add(max).mul(0.5),
            radius,
            max_depth: if depth <= 32.0 { depth as u32 } else { 0 },
            root: 0,
            nodes: Vec::new(),
            free_nodes: Vec::new(),
            covers: Vec::new(),
            free_covers: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.root = 0;
        self.nodes.clear();
        self.free_nodes.clear();
        self.covers.clear();
        self.free_covers.clear();
    }

    fn child(&mut self, parent: Option<(u32, u32)>) -> &mut u32 {
        match parent {
            None => &mut self.root,
            Some((node, quarter)) => &mut self.nodes[node as usize - 1][quarter as usize],
        }
    }

    pub fn insert(&mut self, object: usize, position: Vec3) {
        let (mut center, mut distance) = (self.center, self.radius);
        let mut place = None;
        for _ in 0..self.max_depth {
            let mut node = *self.child(place);
            if node == 0 {
                node = self.free_nodes.pop().unwrap_or_else(|| {
                    self.nodes.push([0; 4]);
                    self.nodes.len() as u32
                });
                *self.child(place) = node;
            }
            distance *= 0.5;
            let q = quarter(position, center);
            center = center_of(q, center, distance);
            place = Some((node, q));
        }
        let cover = Cover { object, position, next: *self.child(place) };
        let id = match self.free_covers.pop() {
            Some(id) => {
                self.covers[id as usize - 1] = cover;
                id
            }
            None => {
                self.covers.push(cover);
                self.covers.len() as u32
            }
        };
        *self.child(place) = id;
    }

    /// Takes a cover out. False if it is not there.
    pub fn remove(&mut self, object: usize, position: Vec3) -> bool {
        let (mut center, mut distance) = (self.center, self.radius);
        let mut way = Vec::with_capacity(self.max_depth as usize);
        for _ in 0..self.max_depth {
            let node = *self.child(way.last().copied());
            if node == 0 {
                return false;
            }
            distance *= 0.5;
            let q = quarter(position, center);
            center = center_of(q, center, distance);
            way.push((node, q));
        }
        let (mut previous, mut id) = (0, *self.child(way.last().copied()));
        while id != 0 && self.covers[id as usize - 1].object != object {
            (previous, id) = (id, self.covers[id as usize - 1].next);
        }
        if id == 0 {
            return false;
        }
        let next = self.covers[id as usize - 1].next;
        if previous != 0 {
            self.covers[previous as usize - 1].next = next;
        } else {
            *self.child(way.last().copied()) = next;
        }
        self.free_covers.push(id);
        // Nodes that have become empty go too
        while let Some((node, _)) = way.pop() {
            if self.nodes[node as usize - 1] != [0; 4] {
                break;
            }
            self.free_nodes.push(node);
            *self.child(way.last().copied()) = 0;
        }
        true
    }

    pub fn all(&self, found: &mut Vec<usize>) {
        self.visit_all(self.root, 0, found);
    }
    fn visit_all(&self, node: u32, depth: u32, found: &mut Vec<usize>) {
        if node == 0 {
            return;
        }
        if depth == self.max_depth {
            found.extend(self.list(node).map(|c| c.object));
            return;
        }
        for child in self.nodes[node as usize - 1] {
            self.visit_all(child, depth + 1, found);
        }
    }

    /// The covers of a cell of the tree.
    fn list(&self, first: u32) -> impl Iterator<Item = &Cover> {
        let get = |id: u32| self.covers.get((id as usize).wrapping_sub(1));
        std::iter::successors(get(first), move |c| get(c.next))
    }

    /// `nearest`: all covers up to `radius` away, no matter how much higher or lower.
    pub fn around(&self, position: Vec3, radius: f32, found: &mut Vec<usize>) {
        let sqr = radius * radius;
        self.visit(self.root, self.center, self.radius, 0, position, radius, &mut |c| {
            if c.position.distance_to_xz_sqr(position) <= sqr {
                found.push(c.object);
            }
        });
    }

    /// The covers that `best_cover` looks at: up to `radius` away and on the same floor.
    pub fn candidates(&self, position: Vec3, radius: f32, found: &mut Vec<usize>) {
        let sqr = radius * radius;
        self.visit(self.root, self.center, self.radius, 0, position, radius, &mut |c| {
            if c.position.distance_to_xz_sqr(position) <= sqr
                && !(sqr < position.distance_to_sqr(c.position))
                && !((position.y - c.position.y).abs() > 3.0)
            {
                found.push(c.object);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(
        &self,
        node: u32,
        center: Vec3,
        distance: f32,
        depth: u32,
        position: Vec3,
        radius: f32,
        found: &mut impl FnMut(&Cover),
    ) {
        if node == 0 {
            return;
        }
        if depth == self.max_depth {
            self.list(node).for_each(found);
            return;
        }
        let distance = distance * 0.5;
        let children = self.nodes[node as usize - 1];
        let mut enter = |q: u32| {
            self.visit(children[q as usize], center_of(q, center, distance), distance, depth + 1, position, radius, found)
        };
        // Does the circle cross the lines between the quarters?
        let (dx, dz) = (position.x - center.x, position.z - center.z);
        let (crosses_x, crosses_z) = (dx.abs() < radius, dz.abs() < radius);
        if crosses_x && crosses_z && dz * dz + dx * dx < radius * radius {
            (0..4).for_each(enter);
            return;
        }
        let q = quarter(position, center);
        enter(q);
        if crosses_z {
            enter(q ^ 1);
        }
        if crosses_x {
            enter(q ^ 2);
        }
    }
}

/// Which evaluator asks. All but `Angle` keep the lowest value.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    CloseToEnemy,
    FarFromEnemy,
    Best,
    Angle,
    Safe,
    Ambush,
    Monster,
}

/// What an evaluator was told, by the names it has there.
#[derive(Clone, Copy, Debug)]
pub struct Search {
    pub kind: Kind,
    pub start: Vec3,
    /// The enemy, or for a monster the place to be hidden from.
    pub enemy: Vec3,
    pub my_position: Vec3,
    pub min_distance: f32,
    pub max_distance: f32,
    /// From the start to the enemy.
    pub current_distance: f32,
    pub deviation: f32,
    /// For `Angle`: the direction with the most cover.
    pub best_direction: Vec3,
    pub smart_covers_only: bool,
}

/// The cover to rate.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub position: Vec3,
    pub vertex_id: u32,
    /// How safe the NPC's group finds it: 1 is safe.
    pub weight: f32,
    /// Its address is above that of the best one so far, which decides between equals.
    pub after_best: bool,
}

/// `evaluate_cover`: the value of a cover if it is better than the best one so far.
/// `teammates` counts the members of the NPC's group who are already there.
pub fn rate(graph: &LevelGraph, s: &Search, p: &Point, best: f32, teammates: impl FnOnce() -> u32) -> Option<f32> {
    let too_near_or_far = |distance: f32| {
        distance <= s.min_distance && s.current_distance > distance
            || distance >= s.max_distance && s.current_distance < distance
    };
    let least_cover = |yaw: f32| {
        let cover = |high| graph.cover_in_direction(yaw, p.vertex_id, high);
        scalar::min(cover(true), cover(false))
    };
    let to = |place: Vec3| place.sub(p.position);
    match s.kind {
        Kind::CloseToEnemy => {
            let distance = s.enemy.distance_to(p.position);
            let refused = too_near_or_far(distance) || distance >= s.current_distance + s.deviation || distance >= best;
            (!refused).then_some(distance)
        }
        Kind::FarFromEnemy => {
            let distance = s.enemy.distance_to(p.position);
            let refused = too_near_or_far(distance) || distance <= s.current_distance - s.deviation || distance <= -best;
            (!refused).then_some(-distance)
        }
        Kind::Best => {
            if scalar::is_zero(p.weight, EPS_S) || s.smart_covers_only {
                return None;
            }
            if too_near_or_far(s.enemy.distance_to(p.position)) || threat_on_the_way(s, p.position) {
                return None;
            }
            let direction = to(s.enemy);
            let mut value = least_cover(angle::normalize(direction.h()));
            if graph.neighbour_in_direction(direction, p.vertex_id) {
                value += 10.0;
            }
            for _ in 0..teammates() {
                value += 1000.0;
            }
            value /= p.weight;
            let refused = value > best || value == best && p.after_best;
            (!refused).then_some(value)
        }
        Kind::Monster => {
            if scalar::is_zero(p.weight, EPS_S) || too_near_or_far(s.enemy.distance_to(p.position)) {
                return None;
            }
            let direction = to(s.enemy);
            let mut value = least_cover(direction.h());
            if graph.neighbour_in_direction(direction, p.vertex_id) {
                value += 10.0;
            }
            value /= p.weight;
            (!(value >= best)).then_some(value)
        }
        Kind::Angle => {
            if too_near_or_far(s.enemy.distance_to(p.position)) {
                return None;
            }
            let cosine = p.position.sub(s.enemy).normalize_safe().dot(s.best_direction);
            (!(cosine < best)).then_some(cosine)
        }
        Kind::Safe => {
            if s.start.distance_to(p.position) <= s.min_distance {
                return None;
            }
            let value = scalar::min(graph.total_cover(p.vertex_id, true), graph.total_cover(p.vertex_id, false));
            (!(value >= best)).then_some(value)
        }
        Kind::Ambush => {
            if s.my_position.distance_to(p.position) <= s.min_distance {
                return None;
            }
            let from = |place: Vec3| least_cover(angle::normalize(to(place).h()));
            let value = from(s.enemy) / from(s.my_position);
            (!(value >= best)).then_some(value)
        }
    }
}

/// `threat_on_the_way`: would the NPC run towards its enemy?
fn threat_on_the_way(s: &Search, cover: Vec3) -> bool {
    let to_cover = cover.sub(s.start);
    let distance = to_cover.magnitude();
    if distance < EPS_L {
        return false;
    }
    let to_threat = s.enemy.sub(s.start);
    let projection = to_cover.normalize().dot(to_threat);
    let angle = crt::acosf(projection / to_threat.magnitude());
    !(angle >= PI_DIV_6) && !(projection > distance * 1.5)
}

/// `CCoverEvaluatorAngle::initialize`: the direction in which a cell has the most cover.
pub fn most_cover(graph: &LevelGraph, vertex_id: u32) -> f32 {
    let (mut best, mut best_angle) = (-1.0, 0.0);
    let mut angle = 0.0;
    while angle < PI_MUL_2 {
        let square = |high| graph.cover_square(angle, PI_DIV_2, vertex_id, high);
        let value = scalar::max(square(true), square(false));
        if value > best {
            best = value;
            best_angle = angle;
        }
        angle += PI_MUL_2 / 360.0;
    }
    best_angle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_finds_and_forgets() {
        let mut tree = Tree::new(Vec3::ZERO, Vec3::new(64.0, 5.0, 40.0), 0.35);
        let at = |i: usize| Vec3::new((i * 7 % 64) as f32 + 0.3, (i % 5) as f32, (i * 11 % 40) as f32);
        for i in 1..200 {
            tree.insert(i, at(i));
        }
        let position = Vec3::new(30.0, 1.0, 20.0);
        for radius in [0.5, 6.0, 25.0, 90.0] {
            let (mut found, mut near) = (Vec::new(), Vec::new());
            tree.around(position, radius, &mut found);
            tree.candidates(position, radius, &mut near);
            found.sort();
            near.sort();
            let inside = |i: &usize| at(*i).distance_to_xz_sqr(position) <= radius * radius;
            let close = |i: &usize| at(*i).distance_to_sqr(position) <= radius * radius;
            assert_eq!(found, (1..200).filter(inside).collect::<Vec<_>>());
            assert_eq!(near, (1..200).filter(close).collect::<Vec<_>>());
        }
        assert!(!tree.remove(5, at(6)));
        for i in 1..200 {
            assert!(tree.remove(i, at(i)));
        }
        assert_eq!((tree.root, tree.nodes.len()), (0, tree.free_nodes.len()));
    }
}

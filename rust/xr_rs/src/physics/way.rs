//! Following a path: which point of it is nearest, and from there along it and back to it.

use crate::math::scalar::is_zero;
use crate::math::{Vec3, EPS, EPS_S};

/// `DetailPathManager::STravelPathPoint`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub position: Vec3,
    pub vertex: u32,
    pub velocity: u32,
}

/// `Calculate` for a path, up to where the body is told
#[derive(Clone, Copy, Debug)]
pub struct Way {
    pub at: Vec3,
    /// `precesition`: how strongly it is drawn back to the path
    pub back: f32,
    pub foot: f32,
    /// `b_exect_position`: was put exactly on the path
    pub is_exact: bool,
    /// What pushes it from outside
    pub push: Option<Vec3>,

    /// From here on also answers: `vPathPoint`, `_vPathDir`, `m_path_distance`, `m_start_index`
    pub point: Vec3,
    pub along: Vec3,
    pub distance: f32,
    pub start: i32,
    /// `travel_point`
    pub travel: u32,
    pub speed: f32,

    /// Answers
    pub dir: Vec3,
    /// The original stops the game: no part of the path is anywhere near, and it was not passed either.
    pub is_lost: bool,
}

/// The nearest place so far
struct Near<'a> {
    path: &'a [Point],
    at: Vec3,
    way: &'a mut Way,
    index: i32,
    /// Between two points, not at one
    on_line: bool,
}

/// The distance if the path has nothing near: `phInfinity`
const NOWHERE: f32 = f32::INFINITY;

impl Near<'_> {
    fn position(&self, i: i32) -> Vec3 {
        self.path[i as usize].position
    }
    fn last(&self) -> i32 {
        self.path.len() as i32 - 1
    }
    fn take(&mut self, distance: f32, point: Vec3, along: Vec3, index: i32, on_line: bool) {
        self.way.distance = distance;
        self.way.point = point;
        self.way.along = along;
        self.index = index;
        self.on_line = on_line;
    }
    fn take_nearer(&mut self, distance: f32, point: Vec3, along: Vec3, index: i32, on_line: bool) {
        if distance < self.way.distance {
            self.take(distance, point, along, index, on_line);
        }
    }
    /// The whole path is behind: its end.
    fn take_end(&mut self, i: i32, along: Vec3, is_after: bool) {
        self.way.is_lost |= !is_after;
        let point = self.position(i);
        self.take(self.at.sub(point).magnitude(), point, along, i, false);
    }

    /// `PathNearestPoint`: looks at all of it.
    fn anywhere(&mut self) {
        let mut is_after = true;
        let mut dir = Vec3::ZERO;
        for i in 0..self.last() {
            let (first, second) = (self.position(i), self.position(i + 1));
            let from_first = self.at.sub(first);
            dir = second.sub(first).normalize_safe();
            if from_first.dot(dir) < 0.0 {
                if is_after {
                    self.take_nearer(from_first.magnitude(), first, dir, i, false);
                }
                is_after = false;
            } else if self.at.sub(second).dot(dir) < 0.0 {
                let point = dir.mul(dir.dot(from_first)).add(first);
                self.take_nearer(point.sub(self.at).magnitude(), point, dir, i, true);
            } else {
                is_after = true;
            }
        }
        if self.way.distance == NOWHERE {
            self.take_end(self.last(), dir, is_after);
        }
    }

    /// `PathNearestPointFindUp`: from where it was last time, on, as long as the path is within `radius`.
    fn onward(&mut self, radius: f32) {
        let mut is_after = true;
        let mut dir = Vec3::new(0.0, 0.0, 1.0);
        let mut i = self.way.start;
        while i < self.last() {
            let (first, second) = (self.position(i), self.position(i + 1));
            let (from_first, from_second) = (self.at.sub(first), self.at.sub(second));
            dir = second.sub(first).normalize_safe();
            let along = from_first.dot(dir);
            let distance = if along < 0.0 {
                let distance = from_first.magnitude();
                if is_after {
                    self.take_nearer(distance, first, dir, i, false);
                }
                distance
            } else if from_second.dot(dir) < 0.0 {
                let point = dir.mul(along).add(first);
                let distance = point.sub(self.at).magnitude();
                self.take_nearer(distance, point, dir, i, true);
                distance
            } else {
                is_after = true;
                from_second.magnitude()
            };
            if distance > radius {
                break;
            }
            // Only looked at when nothing was near, and then the loop did not end early.
            if along < 0.0 {
                is_after = false;
            }
            i += 1;
        }
        if self.way.distance == NOWHERE && i == self.last() {
            self.take_end(i, dir, is_after);
        }
    }

    /// `PathNearestPointFindDown`: the same, back. The first part of the path is left out.
    fn back(&mut self, radius: f32) {
        let mut is_after = true;
        let mut dir = Vec3::new(0.0, 0.0, 1.0);
        let mut i = self.way.start;
        while i > 1 {
            let (first, second) = (self.position(i - 1), self.position(i));
            let (from_first, from_second) = (self.at.sub(first), self.at.sub(second));
            dir = second.sub(first).normalize_safe();
            let along = from_second.dot(dir);
            let distance = if along > 0.0 {
                let distance = from_second.magnitude();
                if is_after {
                    self.take_nearer(distance, second, dir, i, false);
                }
                distance
            } else if from_first.dot(dir) > 0.0 {
                let point = second.add(dir.mul(along));
                let distance = point.sub(self.at).magnitude();
                self.take_nearer(distance, point, dir, i - 1, true);
                distance
            } else {
                is_after = true;
                from_first.magnitude()
            };
            if distance > radius {
                break;
            }
            if along > 0.0 {
                is_after = false;
            }
            i -= 1;
        }
        if self.way.distance == NOWHERE && i == 1 {
            self.take_end(i, dir, is_after);
        }
    }

    /// `CorrectPathDir`: along the path on the ground. Where it goes straight up or down, as after that.
    fn along_ground(&self) -> Vec3 {
        let (mut along, mut i) = (self.way.along, self.index);
        loop {
            let flat = (along.x * along.x + along.z * along.z).sqrt();
            if !is_zero(flat, 0.1) {
                return along;
            }
            if !is_zero(flat, EPS) {
                along.y = 0.0;
                return along.mul(1.0 / flat);
            }
            if i == self.last() {
                return along;
            }
            along = self.position(i + 1).sub(self.position(i)).normalize_safe();
            i += 1;
        }
    }
    fn pull(&self, distance: f32) -> f32 {
        if distance > self.way.foot {
            self.way.back
        } else {
            distance * self.way.back
        }
    }
    /// `PathDIrLine`: beside the path.
    fn dir_beside_line(&self) -> Vec3 {
        let along = self.along_ground();
        let to_path = self.way.point.sub(self.at);
        let distance = to_path.magnitude();
        if distance < EPS {
            return along;
        }
        along.add(to_path.mul(1.0 / distance).mul(self.pull(distance))).normalize_safe()
    }
    /// `PathDIrPoint`: outside a corner of the path, or at one of its ends. Goes round the corner.
    fn dir_at_point(&self) -> Vec3 {
        let along = self.along_ground();
        let to_path = self.way.point.sub(self.at);
        let distance = to_path.magnitude();
        let is_last = self.index == self.last();
        let mut dir = Vec3::ZERO;
        if distance < EPS {
            if self.index == 0 || is_last {
                return along;
            }
            let before = self.position(self.index).sub(self.position(self.index - 1)).normalize_safe();
            dir = before.add(along).normalize_safe();
        }
        let to_path = to_path.mul(1.0 / distance);
        if is_last {
            return to_path;
        }
        if distance < EPS || is_zero((to_path.x * to_path.x + to_path.z * to_path.z).sqrt(), EPS) {
            return along;
        }
        let round = Vec3::new(0.0, 1.0, 0.0).cross(to_path).normalize();
        let like = if dir.square_magnitude() > EPS { dir } else { along };
        let round = if round.dot(like) < 0.0 { round.neg() } else { round };
        round.add(to_path.mul(self.pull(distance))).normalize_safe()
    }
}

impl Way {
    pub fn decide(&mut self, path: &[Point]) {
        self.is_lost = false;
        let mut dir = self.find(path);
        dir.y = 0.0;
        self.dir = dir.normalize_safe();
        if let Some(push) = self.push {
            let pushed = self.dir.mul(self.speed * 10.0).add(push);
            let speed = pushed.magnitude();
            if !is_zero(speed, EPS_S) {
                self.dir = pushed.mul(1.0 / speed);
            }
            self.speed = speed / 10.0;
        }
    }

    fn find(&mut self, path: &[Point]) -> Vec3 {
        let at = self.at;
        let [_, .., last] = path else {
            self.speed = if self.is_exact && !path.is_empty() { self.speed } else { 0.0 };
            return match path {
                [only] if self.is_exact => self.start_at(only.position.sub(at)),
                [only] => {
                    self.point = only.position;
                    self.along = only.position.sub(at);
                    self.distance = self.along.magnitude();
                    if self.distance > EPS {
                        self.along = self.along.mul(1.0 / self.distance);
                    }
                    Vec3::ZERO
                }
                _ => Vec3::ZERO,
            };
        };
        if self.is_exact {
            return self.start_at(match path.get(self.travel as usize..) {
                Some([from, to, ..]) => to.position.sub(from.position),
                // Past the end the original reads whatever is there.
                _ => last.position.sub(at),
            });
        }

        let radius = at.sub(self.point).magnitude() * 2.0;
        self.distance = NOWHERE;
        let speed = self.speed;
        let mut near = Near { path, at, way: self, index: 0, on_line: true };
        if near.way.start < path.len() as i32 {
            near.onward(radius);
            near.back(radius);
        }
        if near.way.distance > radius {
            near.anywhere();
        }
        let dir = if near.on_line { near.dir_beside_line() } else { near.dir_at_point() };
        let index = near.index;
        self.travel = index as u32;
        self.start = index;
        if is_zero(speed, EPS_S) {
            Vec3::ZERO
        } else {
            dir
        }
    }
    /// It has just been put on the path.
    fn start_at(&mut self, dir: Vec3) -> Vec3 {
        self.start = self.travel as i32;
        self.distance = 0.0;
        self.along = Vec3::new(dir.x, 0.0, dir.z).normalize_safe();
        self.point = self.at;
        self.along
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(at: Vec3, start: i32) -> Way {
        let corner = [Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 4.0)];
        let path = corner.map(|position| Point { position, vertex: 0, velocity: 0 });
        let (zero, speed) = (Vec3::ZERO, 2.0);
        let mut w = Way {
            at,
            back: 1.0,
            foot: 0.3,
            is_exact: false,
            push: None,
            point: at,
            along: zero,
            distance: 0.0,
            start,
            travel: 0,
            speed,
            dir: zero,
            is_lost: false,
        };
        w.decide(&path);
        w
    }

    #[test]
    fn beside_the_path_and_back_to_it() {
        let w = walk(Vec3::new(1.0, 0.0, 1.0), 0);
        assert_eq!((w.travel, w.distance), (0, 1.0));
        assert!(w.dir.x > 0.7 && w.dir.z < -0.7);
    }

    #[test]
    fn on_after_the_corner() {
        let w = walk(Vec3::new(4.0, 0.0, 2.0), 0);
        assert_eq!((w.travel, w.dir.z), (1, 1.0));
    }

    #[test]
    fn nowhere_is_lost() {
        assert!(walk(Vec3::new(-1e30, 0.0, 0.0), 0).is_lost);
    }
}

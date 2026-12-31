//! `pose_extrapolation.cpp`: where an object will be if it goes on as it has since the last time somebody looked.

use crate::math::{Matrix, Quat, Vec3, EPS_S};

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub p: Vec3,
    pub r: Quat,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub pose: Pose,
    pub time: f32,
}

impl Point {
    pub fn new(m: &Matrix, time: f32) -> Point {
        let r = Quat::from_matrix(m).unwrap_or(Quat::new(0.0, 0.0, 0.0, 0.0));
        Point { pose: Pose { p: m.c, r }, time }
    }
}

impl Pose {
    const IDENTITY: Pose = Pose { p: Vec3::ZERO, r: Quat::IDENTITY };

    fn mul(self, v: f32) -> Pose {
        let (axis, angle) = self.r.axis_angle().unwrap_or((Vec3::ZERO, 0.0));
        Pose { p: self.p.mul(v), r: Quat::from_axis_angle(axis, angle * v) }
    }
    fn add(self, o: &Pose) -> Pose {
        Pose { p: self.p.add(o.p), r: self.r.mul(o.r) }
    }
    fn invert(self) -> Pose {
        Pose { p: self.p.neg(), r: self.r.inverse() }
    }
}

/// `points::extrapolate`: a line through two poses. As in C++ it is late by the time between them: it is at `from`
/// at the time of `to`.
fn later(from: &Point, to: &Point, time: f32) -> Matrix {
    let passed = to.time - from.time;
    let speed = if passed > EPS_S { from.pose.invert().add(&to.pose).mul(1.0 / passed) } else { Pose::IDENTITY };
    let start = speed.mul(to.time).invert().add(&from.pose);
    let pose = start.add(&speed.mul(time));
    Matrix::from_quat_pos(pose.r, pose.p)
}

/// `points::update`: a pose is noted every 50 ms.
fn is_due(now: u32, last: u32) -> bool {
    !(now.wrapping_sub(last) < 50)
}

/// `extrapolation::points`: the last two poses
#[derive(Clone, Copy, Debug)]
pub struct Track {
    points: [Point; 2],
    /// The older one
    first: u32,
    last_update: u32,
}

impl Track {
    pub fn new(m: &Matrix, now_ms: u32, now: f32) -> Track {
        Track { points: [Point::new(m, now); 2], first: 0, last_update: now_ms }
    }
    /// `init`
    pub fn start(&mut self, m: &Matrix, now_ms: u32, now: f32) {
        *self = Track::new(m, now_ms, now);
    }
    pub fn update(&mut self, m: &Matrix, now_ms: u32, now: f32) {
        if is_due(now_ms, self.last_update) {
            self.points[self.first as usize] = Point::new(m, now);
            self.first = 1 - self.first;
            self.last_update = now_ms;
        }
    }
    pub fn later(&self, time: f32) -> Matrix {
        let first = self.first as usize;
        later(&self.points[first], &self.points[1 - first], time)
    }
}

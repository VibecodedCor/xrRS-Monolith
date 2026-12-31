// This source code is a part of IKAN.
// Copyright (c) 2000 University of Pennsylvania
// Center for Human Modeling and Simulation
// All Rights Reserved.
//
// IN NO EVENT SHALL THE UNIVERSITY OF PENNSYLVANIA BE LIABLE TO ANY
// PARTY FOR DIRECT, INDIRECT, SPECIAL, INCIDENTAL, OR CONSEQUENTIAL
// DAMAGES, INCLUDING LOST PROFITS, ARISING OUT OF THE USE OF THIS
// SOFTWARE AND ITS DOCUMENTATION, EVEN IF THE UNIVERSITY OF PENNSYLVANIA
// HAVE BEEN ADVISED OF THE POSSIBILITY OF SUCH DAMAGES.
//
// Permission to use, copy, modify and distribute this software and its
// documentation for educational, research and non-profit purposes,
// without fee, and without a written agreement is hereby granted,
// provided that the above copyright notice and the following three
// paragraphs appear in all copies. For for-profit purposes, please
// contact University of Pennsylvania
// (http://hms.upenn.edu/software/ik/ik.html) for the software license
// agreement.
//
//
// THE UNIVERSITY OF PENNSYLVANIA SPECIFICALLY DISCLAIM ANY
// WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
// WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE.  THE SOFTWARE PROVIDED HEREUNDER IS ON AN "AS IS"
// BASIS, AND THE UNIVERSITY OF PENNSYLVANIA HAS NO OBLIGATION
// TO PROVIDE MAINTENANCE, SUPPORT, UPDATES, ENHANCEMENTS, OR
// MODIFICATIONS.
//
// Translated to Rust from `src/xrGame/ik` (until 2026-12-25), with GSC's changes. For non-commercial use only: see THIRD-PARTY/IKAN-LICENSE.txt.

//! `Dof7control.cpp`: G = R2 * S * Ry * T * R1. G is where the foot goes, S and T are the parts of the leg, Ry is the
//! knee, and R1 and R2, the hip and the foot, are asked for.

use crate::math::{crt, Matrix, Vec3};

/// The longest leg: a little shorter than straight.
const STRAIGHT: f32 = 0.9999;
/// `gproj_vector`: where the swivel starts, `gpos_vector`: which way it turns
const START: Vec3 = Vec3::new(0.0, 0.0, 1.0);
const TURNS: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// The way of the knee when hip and foot stay
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Circle {
    pub center: Vec3,
    pub u: Vec3,
    pub v: Vec3,
    /// Of the plane it is in
    pub n: Vec3,
    pub radius: f32,
}

/// `unitize`: a vector without length stays as it is.
fn unitize(v: Vec3) -> Vec3 {
    let square = v.square_magnitude();
    if square != 0.0 {
        v.div(square.sqrt())
    } else {
        v
    }
}

/// `project_plane`
fn on_plane(v: Vec3, n: Vec3) -> Vec3 {
    let n = unitize(n);
    v.sub(n.mul(v.dot(n)))
}

/// `rmatmult`: only the rotation
fn turned(a: &Matrix, b: &Matrix) -> Matrix {
    Matrix::from_axes(b.transform_dir(a.i), b.transform_dir(a.j), b.transform_dir(a.k), Vec3::ZERO)
}

/// `hmatmult`: first `a`, then `b`. C++ adds up the place from the other end.
fn after(a: &Matrix, b: &Matrix) -> Matrix {
    let c = b.c.add(b.k.mul(a.c.z)).add(b.j.mul(a.c.y)).add(b.i.mul(a.c.x));
    Matrix { c, ..turned(a, b) }
}

/// `invertrmatrix`
fn turned_back(m: &Matrix) -> Matrix {
    let (i, j, k) = (m.i, m.j, m.k);
    Matrix::from_axes(Vec3::new(i.x, j.x, k.x), Vec3::new(i.y, j.y, k.y), Vec3::new(i.z, j.z, k.z), Vec3::ZERO)
}

/// `rotation_principal_axis_to_matrix`
pub fn about_y(angle: f32) -> Matrix {
    let (cos, sin) = (crt::cosf(angle), crt::sinf(angle));
    Matrix::from_axes(Vec3::new(cos, 0.0, -sin), Vec3::new(0.0, 1.0, 0.0), Vec3::new(sin, 0.0, cos), Vec3::ZERO)
}

/// `solve_trig1`: a * cos(x) + b * sin(x) = c. The second one may be missing.
fn solve(a: f32, b: f32, c: f32) -> Option<(f32, Option<f32>)> {
    let square = a * a + b * b - c * c;
    if square < 0.0 {
        let off = square / ((a * a).abs() + (b * b).abs() + (c * c).abs());
        return (f64::from(off.abs()) < 1e-6).then(|| (2.0 * crt::atanf(-b / (-a - c)), None));
    }
    let apart = crt::atan2f(square.sqrt(), c);
    let middle = crt::atan2f(b, a);
    if f64::from(apart * apart) < 1e-6 {
        return Some((middle, None));
    }
    Some((middle + apart, Some(middle - apart)))
}

/// `solve_R_angle`: how far the knee is bent. `t` is the place of `upper`.
fn bend(goal: Vec3, s: Vec3, upper: &Matrix) -> Option<f32> {
    let t = upper.c;
    let rest = goal.dot(goal) - s.dot(s) - t.dot(t);
    // C++ starts at 0 and adds.
    let row = |r: Vec3| 0.0 + r.x * t.x + r.y * t.y + r.z * t.z;
    let along = Vec3::new(row(upper.i), row(upper.j), row(upper.k));
    let a = along.x * s.x + along.z * s.z;
    let b = along.x * s.z - along.z * s.x;
    let c = along.y * s.y;
    match solve(a + a, b + b, rest - (c + c))? {
        (one, Some(_)) if one < 0.0 => Some(one),
        (_, Some(two)) => Some(two),
        (one, None) => (!(one < 0.0)).then_some(one),
    }
}

/// `make_frame`: x along `p`, which is 1 / `scale` long, and y towards `q`
fn frame(p: Vec3, scale: f32, q: Vec3) -> Matrix {
    let x = p.mul(scale);
    let y = unitize(q.sub(x.mul(q.dot(x))));
    Matrix::from_axes(x, y, x.cross(y), Vec3::ZERO)
}

impl Circle {
    /// `get_circle_equation`. When the triangle does not close only the radius and the plane are new.
    fn set(&mut self, foot: Vec3, upper: f32, lower: f32) {
        let length = foot.magnitude();
        self.n = unitize(foot);
        self.radius = 0.0;
        // `law_of_cosines`
        let cos = (length * length + upper * upper - lower * lower) / (2.0 * length * upper);
        if cos.abs() > 1.0 {
            return;
        }
        let angle = crt::acosf(cos);
        self.center = self.n.mul(crt::cosf(angle) * upper);
        self.radius = crt::sinf(angle) * upper;
        if self.n.dot(TURNS) < 0.0 {
            self.n = self.n.mul(-1.0);
        }
        self.u = unitize(START.sub(self.n.mul(START.dot(self.n))));
        self.v = self.n.cross(self.u);
    }
    /// `evaluate_circle`
    fn at(&self, angle: f32) -> Vec3 {
        let p = self.center.add(self.u.mul(self.radius * crt::cosf(angle)));
        p.add(self.v.mul(self.radius * crt::sinf(angle)))
    }
    /// `PosToAngle`: where on the circle a knee at `p` is
    pub fn angle_of(&self, p: Vec3) -> f32 {
        let p = on_plane(p.sub(self.center), self.n);
        // `angle_between_vectors`
        let (a, b) = (on_plane(self.u, self.n), on_plane(p, self.n));
        crt::atan2f(self.n.dot(a.cross(b)), a.dot(b))
    }
}

pub struct Swivel {
    /// The goal, within reach
    goal: Matrix,
    /// The knee, without the hip
    knee: Vec3,
    /// `SRT`: the foot, without the hip and itself
    foot: Matrix,
    /// 1 / the length of the upper part
    scale: f32,
    /// The angle of the knee
    pub bend: f32,
}

impl Swivel {
    /// `SetGoal`
    pub fn new(upper: &Matrix, lower: &Matrix, goal: &Matrix, circle: &mut Circle) -> Option<Swivel> {
        let mut goal = *goal;
        let (upper_length, lower_length) = (upper.c.magnitude(), lower.c.magnitude());
        // `scale_goal`
        let (length, most) = (goal.c.magnitude(), (upper_length + lower_length) * STRAIGHT);
        if length > most {
            goal.c = goal.c.mul(most / length);
        }
        circle.set(goal.c, upper_length, lower_length);
        let turn = bend(goal.c, lower.c, upper)?;
        let foot = after(&after(lower, &about_y(turn)), upper);
        Some(Swivel { goal, knee: upper.c, foot, scale: 1.0 / upper_length, bend: -turn })
    }
    /// `SolveR1R2`: of the hip and of the foot, with the knee at an angle on the circle
    pub fn rotations(&self, circle: &Circle, angle: f32) -> (Matrix, Matrix) {
        let knee = circle.at(angle);
        let from = turned_back(&frame(self.knee, self.scale, self.foot.c));
        let hip = turned(&from, &frame(knee, self.scale, self.goal.c));
        let foot = turned(&self.goal, &turned_back(&turned(&self.foot, &hip)));
        (hip, foot)
    }
}

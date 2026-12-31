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

//! IKAN: the angles of the joints of an arm or a leg, for a foot at a given place and a knee on a given side.
//! From `limb.cxx`, `Dof7control.cpp`, `eulersolver.cxx`, `aint.cxx`, `mathTrig.cpp` and `math3d.cpp`.
//!
//! A leg has a joint that turns every way at each end, and a knee between them that turns about y. With both ends in
//! place the knee can still go round in a circle: the swivel. The angle on it that is closest to where the animation
//! has the knee gives everything else.
//!
//! The game asks without limits on the joints: they only choose between the two ways to write a rotation as three
//! angles. The search for swivels within the limits (`AngleIntList`, `eqn.cxx`, `jtlimits.cxx`, `EulerPsiSolver`) was only
//! for a debug picture and is not in here.

// The comparisons are written the way C++ has them: that decides what a NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

mod ffi;
mod swivel;

use crate::math::angle::normalize as angle;
use crate::math::{crt, Matrix, Vec3};
use core::f32::consts::PI;
use swivel::{Circle, Swivel};

const TWO_PI: f32 = 2.0 * PI;
/// `AINT_EPSILON`, `AINT_BIG_EPSILON`
const NEAR: f32 = 1e-5;
const NOTHING: f32 = 0.01;

/// `AngleInt`: how far a joint turns, from `low` counterclockwise to `high`.
#[derive(Clone, Copy)]
struct Range {
    low: f32,
    high: f32,
}

fn is_around(a: f32, b: f32, near: f32) -> bool {
    (a - b).abs() < near
}

impl Range {
    fn new(low: f32, high: f32) -> Range {
        Range { low: angle(low), high: angle(high) }
    }
    fn is_empty(&self, near: f32) -> bool {
        if self.low <= self.high {
            (self.low - self.high).abs() < near
        } else {
            (self.low - TWO_PI).abs() + self.high.abs() < near
        }
    }
    /// `InRange`
    fn has(&self, a: f32) -> bool {
        if self.is_empty(NOTHING) {
            return false;
        }
        let a = angle(a);
        if a.abs() < NEAR || is_around(a, TWO_PI, NEAR) {
            return self.low > self.high || self.low.abs() < NEAR || is_around(self.high, TWO_PI, NEAR);
        }
        let after = self.low < a || is_around(self.low, a, NEAR);
        let before = a < self.high || is_around(a, self.high, NEAR);
        if self.low < self.high {
            after && before
        } else {
            before || after
        }
    }
    /// `Distance`: how far an angle is outside, or below nothing how far it is inside.
    fn distance(&self, v: f32) -> f32 {
        let (low, high) = (self.low, self.high);
        let v = angle(v);
        if self.is_empty(NEAR) {
            return TWO_PI;
        }
        if (high - TWO_PI).abs() < NEAR && low.abs() < NEAR {
            return -PI;
        }
        let (a, b) = if v.abs() < NEAR || is_around(v, TWO_PI, NEAR) {
            if high > low {
                (low, TWO_PI - high)
            } else {
                (low - TWO_PI, -high)
            }
        } else if high > low {
            if v < low {
                (low - v, TWO_PI - high + v)
            } else if v < high {
                (v - high, low - v)
            } else {
                (v - high, TWO_PI - v + low)
            }
        } else if v < high {
            (v - high, low - v - TWO_PI)
        } else if v < low {
            (v - high, low - v)
        } else {
            (low - v, v - TWO_PI - high)
        };
        if a.abs() < b.abs() {
            a
        } else {
            b
        }
    }
}

fn smaller(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

/// `put_angle_in_range`: the angle, or the same one a turn earlier.
fn turned_into(low: f32, high: f32, v: f32) -> f32 {
    let earlier = v - TWO_PI;
    if low <= v && v <= high {
        return v;
    }
    if low <= earlier && earlier <= high {
        return earlier;
    }
    let off = |v: f32| smaller((v - low).abs(), (v - high).abs());
    if off(v) < off(earlier) {
        v
    } else {
        earlier
    }
}

/// `extract_s1`, `extract_s1s2`: a rotation as three angles, about y, x and z. There are two ways, and the one that is
/// less far outside the limits is taken.
fn joint(r: &Matrix, least: &[f32], most: &[f32]) -> [f32; 3] {
    // `euler_extract2` for `ZXY`
    #[allow(clippy::neg_multiply)] // the sign of a NaN
    let sine = -1.0 * r.k.y;
    let sine = if sine.abs() > 1.0 {
        if sine > 0.0 {
            1.0
        } else {
            -1.0
        }
    } else {
        sine
    };
    let one = [angle(crt::atan2f(r.k.x, r.k.z)), angle(crt::asinf(sine)), angle(crt::atan2f(r.i.y, r.j.y))];
    let other = [angle(one[0] + PI), angle(PI - one[1]), angle(one[2] + PI)];

    let outside = |angles: &[f32; 3]| {
        let mut sum = 0.0;
        for (i, &a) in angles.iter().enumerate() {
            let off = Range::new(least[i], most[i]).distance(a);
            if off > 0.0 {
                sum += off;
            }
        }
        sum
    };
    let best = if outside(&one) <= outside(&other) { one } else { other };
    [0, 1, 2].map(|i| turned_into(least[i], most[i], best[i]))
}

/// `SetGoal` and `SolveByPos`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Limb {
    /// From knee to hip, and from foot to knee
    pub upper: Matrix,
    pub lower: Matrix,
    /// Limits of the seven angles
    pub least: [f32; 7],
    pub most: [f32; 7],
    /// Of the foot
    pub goal: Matrix,
    pub knee: Vec3,
    /// Also an answer: a leg that is not long enough to have a circle takes the one before.
    pub circle: Circle,
    /// Answer
    pub is_solved: u32,
    /// Answer: three of the hip, one of the knee, three of the foot
    pub angles: [f32; 7],
}

impl Limb {
    pub const NEW: Limb = Limb {
        upper: Matrix::IDENTITY,
        lower: Matrix::IDENTITY,
        least: [0.0; 7],
        most: [0.0; 7],
        goal: Matrix::IDENTITY,
        knee: Vec3::ZERO,
        circle: Circle { center: Vec3::ZERO, u: Vec3::ZERO, v: Vec3::ZERO, n: Vec3::ZERO, radius: 0.0 },
        is_solved: 0,
        angles: [0.0; 7],
    };

    /// `Length`: how long it is when it is straight
    pub fn length(&self) -> f32 {
        self.upper.c.magnitude() + self.lower.c.magnitude()
    }

    pub fn decide(&mut self) {
        self.is_solved = 0;
        let Some(swivel) = Swivel::new(&self.upper, &self.lower, &self.goal, &mut self.circle) else { return };
        let mut bend = swivel.bend;
        if !Range::new(self.least[3], self.most[3]).has(bend) {
            return;
        }
        if bend < self.least[3] {
            bend += TWO_PI;
        }
        if bend > self.most[3] {
            bend -= TWO_PI;
        }
        // `SolveByPos`, `SolveByAngle`
        let mut at = self.circle.angle_of(self.knee);
        if at < 0.0 {
            at += TWO_PI;
        }
        if at > TWO_PI {
            at -= TWO_PI;
        }
        let (hip, foot) = swivel.rotations(&self.circle, at);
        let hip = joint(&hip, &self.least[..3], &self.most[..3]);
        let foot = joint(&foot, &self.least[4..], &self.most[4..]);
        self.angles = [hip[0], hip[1], hip[2], bend, foot[0], foot[1], foot[2]];
        self.is_solved = 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leg(goal: Matrix) -> Limb {
        let part = Matrix::translate(Vec3::new(0.0, 0.0, 0.5));
        let mut leg = Limb {
            upper: part,
            lower: part,
            least: [0.0; 7],
            most: [TWO_PI; 7],
            goal,
            knee: Vec3::new(0.0, 0.3, 0.4),
            circle: Circle::default(),
            is_solved: 0,
            angles: [0.0; 7],
        };
        leg.decide();
        leg
    }
    fn turn(a: &[f32]) -> Matrix {
        // `EulerEval`, with the angles in the order of the joints
        let about = |axis, a: f32| Matrix::from_axis_angle(axis, a);
        let (x, y, z) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        about(y, a[0]).mul_43(&about(x, a[1])).mul_43(&about(z, a[2]))
    }

    #[test]
    fn the_foot_gets_there() {
        let goal = Matrix { c: Vec3::new(0.1, 0.2, 0.7), ..Matrix::rotate_x(0.3) };
        let leg = leg(goal);
        assert_eq!(leg.is_solved, 1);
        let knee = swivel::about_y(-leg.angles[3]);
        // `ForwardKinematics`
        let all = [turn(&leg.angles[4..]), leg.lower, knee, leg.upper, turn(&leg.angles[..3])];
        let is = all.iter().skip(1).fold(all[0], |m, next| next.mul_43(&m));
        for (a, b) in [(is.c, goal.c), (is.i, goal.i), (is.j, goal.j), (is.k, goal.k)] {
            assert!(a.similar(b, 1e-4), "{is:?}");
        }
    }

    #[test]
    fn too_far_is_as_far_as_the_leg_reaches() {
        let leg = leg(Matrix::translate(Vec3::new(0.0, 0.0, 5.0)));
        assert_eq!(leg.is_solved, 1);
        assert!(leg.angles[3] < 0.05 || leg.angles[3] > TWO_PI - 0.05);
    }

    #[test]
    fn distances_to_a_range() {
        let r = Range::new(5.0, 1.0);
        assert!(r.has(6.0) && r.has(0.5) && !r.has(3.0));
        assert!(r.distance(1.5) == 0.5 && r.distance(0.75) == -0.25);
    }
}

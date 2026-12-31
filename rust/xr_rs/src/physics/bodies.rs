//! Arithmetic about single bodies, shapes, joints and contacts, ported from `src/xrPhysics`. ODE
//! gives the numbers and takes the results.
//!
//! * [`cut_force`]: limits what a body is pushed and turned with (`BodyCutForce`)
//! * [`hit_energy`], [`crash_energy`]: what a collision costs, for damage (`E_NlS`, `E_NLD`)
//! * [`contact_surface`]: how two materials touch (`CollideIntoGroup`)
//! * [`drag`]: the resistance of water, bushes and the like (`CPHContactBodyEffector::Apply`)
//! * [`second_axis`]: for the joint that holds a dragged body (`CPHCapture::PullingUpdate`)
//! * [`extent`], [`largest_side`], [`final_pose`]: size and place of shapes (`Geometry.cpp`)
//! * [`other_way`]: whether the player wants to go somewhere else (`CPHActorCharacter::SetAcceleration`)

#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]

use super::breaking::{to_world, transform, Mass, Matrix3};
use super::maths::accurate_normalize;
use crate::math::scalar::{self, is_zero};
use crate::math::{Vec3, EPS, EPS_S};

/// `BodyCutForce`: the new force and torque, where they change.
///
/// `max_speed` and `max_turn` are what the body may gain in one step of `step` seconds.
pub fn cut_force(
    force: Vec3,
    torque: Vec3,
    mass: &Mass,
    rotation: &Matrix3,
    inverse_inertia: &Matrix3,
    max_speed: f32,
    max_turn: f32,
    step: f32,
) -> (Option<Vec3>, Option<Vec3>) {
    let max_turn = max_turn / step;
    let size = force.magnitude();
    let max_force = max_speed / step * mass.mass;
    let new_force = (size > max_force).then(|| force.div(size).mul(max_force));

    if torque.magnitude() < 0.001 {
        return (new_force, None);
    }
    let inertia = to_world(&mass.inertia, rotation);
    let turn = transform(&to_world(inverse_inertia, rotation), torque);
    let size = turn.magnitude();
    let new_torque = (size > max_turn).then(|| transform(&inertia, turn.mul(max_turn / size)));
    (new_force, new_torque)
}

/// `E_NlS`: energy of a body that hits something fixed. `sign` is 1 if the normal points to the body.
pub fn hit_energy(velocity: Vec3, mass: f32, normal: Vec3, sign: f32) -> f32 {
    let speed = -velocity.dot(normal) * sign;
    let speed = if speed < 0.0 { 0.0 } else { speed };
    mass * speed * speed / 2.0
}

/// `E_NLD`: energy that is lost if two bodies hit and stay together. `normal` points from the second
/// to the first.
pub fn crash_energy(v1: Vec3, m1: f32, v2: Vec3, m2: f32, normal: Vec3) -> f32 {
    let (speed1, speed2) = (v1.dot(normal), v2.dot(normal));
    if speed1 > speed2 {
        return 0.0;
    }
    let both = m1 + m2;
    let speed = v1.mul(m1).add(v2.mul(m2)).div(both).dot(normal);
    let before = speed1 * speed1 * m1 / 2.0 + speed2 * speed2 * m2 / 2.0;
    before - speed * speed * both / 2.0
}

/// The numbers of a material that matter for a contact
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub spring: f32,
    pub damping: f32,
    pub friction: f32,
    pub bounce_from: f32,
    pub bouncing: f32,
    pub bounceable: u32,
}

/// `mu`, `soft_erp`, `soft_cfm`, `bounce` and `bounce_vel` of ODE's `dSurfaceParameters`. Whether it
/// bounces is `bounces`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub mu: f32,
    pub erp: f32,
    pub cfm: f32,
    pub bounce: f32,
    pub bounce_from: f32,
    pub bounces: u32,
}

/// How the first material touches the second. `spring` and `damping` are those of the world.
pub fn contact_surface(m1: &Touch, m2: &Touch, spring: f32, damping: f32, step: f32) -> Surface {
    let spring = m2.spring * m1.spring * spring;
    let damping = m2.damping * m1.damping * damping;
    let hard = step * spring;
    let bounces = m1.bounceable != 0 && m2.bounceable != 0;
    let (bounce, bounce_from) =
        if bounces { (scalar::min(m1.bouncing, m2.bouncing), scalar::max(m1.bounce_from, m2.bounce_from)) } else { (0.01, 1.5) };
    Surface { mu: m2.friction * m1.friction, erp: hard / (hard + damping), cfm: 1.0 / (hard + damping), bounce, bounce_from, bounces: bounces.into() }
}

/// `CPHContactBodyEffector::Apply`: the force against the movement of a body in something. A body on
/// something that is not passable is not pushed towards or away from it: `normal`.
pub fn drag(velocity: Vec3, thickness: f32, mass: f32, step: f32, normal: Option<Vec3>) -> Option<Vec3> {
    let effect = 10000.0 * thickness * thickness;
    let mut air = velocity.magnitude() * effect;
    if air > mass / step {
        air = mass / step; // no more than stops it
    }
    if is_zero(air, EPS_S) {
        return None;
    }
    let force = velocity.neg().mul(air);
    Some(match normal {
        Some(normal) => {
            let normal = accurate_normalize(normal);
            force.sub(normal.mul(force.dot(normal)))
        }
        None => force,
    })
}

/// The third axis for the motor that holds a dragged body. `dir` is the first. Only for directions
/// with positive numbers is it across `dir`, and not of length 1 even then.
pub fn second_axis(dir: Vec3) -> Vec3 {
    let Vec3 { x, y, z } = dir;
    let sqr = |a: f32, b: f32| a * a + b * b;
    match (x > EPS, y > EPS, z > EPS) {
        (true, true, _) => Vec3::new(-y / sqr(x, y), x / sqr(x, y), 0.0),
        (true, false, true) => Vec3::new(-z / sqr(x, z), 0.0, x / sqr(x, z)),
        (true, false, false) => Vec3::new(1.0, 0.0, 0.0),
        (false, true, true) => Vec3::new(0.0, -z / sqr(y, z), y / sqr(y, z)),
        (false, true, false) => Vec3::new(0.0, 1.0, 0.0),
        (false, false, _) => Vec3::new(0.0, 0.0, 1.0),
    }
}

/// A shape of ODE. The numbers are known to the C++ side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Shape {
    /// `size`: its three edges
    Box = 0,
    /// `size`: radius and length. It stands along the second column of the rotation.
    Cylinder = 1,
    /// `size`: radius
    Sphere = 2,
}

/// Column `i` of a matrix of ODE
#[inline]
fn column(m: &Matrix3, i: usize) -> Vec3 {
    Vec3::new(m[i], m[4 + i], m[8 + i])
}

/// `GetBoxExtensions`, `GetCylinderExtensions`, `GetSphereExtensions`: from where to where a shape
/// reaches along an axis, seen from `center`.
pub fn extent(shape: Shape, size: &[f32; 3], pos: Vec3, r: &Matrix3, axis: Vec3, center: f32) -> [f32; 2] {
    let along = |i| axis.dot(column(r, i));
    let half = match shape {
        Shape::Box => (along(0).abs() * size[0] + along(1).abs() * size[1] + along(2).abs() * size[2]) / 2.0,
        Shape::Cylinder => {
            let (x, z) = (along(0), along(2));
            along(1).abs() * (size[1] / 2.0) + (x * x + z * z).sqrt() * size[0]
        }
        Shape::Sphere => size[0],
    };
    let at = pos.dot(axis) - center;
    [-half + at, half + at]
}

/// `CBoxGeom::get_max_area_dir_bt`: the normal of the largest side of a box, turned by `outer` too if
/// the box is inside another shape.
pub fn largest_side(size: &[f32; 3], r: &Matrix3, outer: Option<&Matrix3>) -> Vec3 {
    let [xy, xz, yz] = [size[0] * size[1], size[0] * size[2], size[1] * size[2]];
    let dir = if xy > xz { column(r, if xy > yz { 2 } else { 0 }) } else { column(r, if xz > yz { 1 } else { 0 }) };
    match outer {
        Some(outer) => Vec3::new(dir.dot(row(outer, 0)), dir.dot(row(outer, 1)), dir.dot(row(outer, 2))),
        None => dir,
    }
}

#[inline]
fn row(m: &Matrix3, i: usize) -> Vec3 {
    Vec3::new(m[i * 4], m[i * 4 + 1], m[i * 4 + 2])
}

/// `computeFinalTx`: place and rotation in the world of a shape inside another. The fourth numbers of
/// the rotation are not touched.
pub fn final_pose(pos: Vec3, r: &Matrix3, outer_pos: Vec3, outer: &Matrix3, out: &mut Matrix3) -> Vec3 {
    for i in 0..3 {
        for j in 0..3 {
            out[i * 4 + j] = row(outer, i).dot(column(r, j));
        }
    }
    transform(outer, pos).add(outer_pos)
}

/// Whether what the player wants differs enough from what it wanted before.
pub fn other_way(before: Vec3, now: Vec3) -> bool {
    let unit = |v: Vec3| {
        let size = v.magnitude();
        (if is_zero(size, EPS_S) { v } else { v.mul(1.0 / size) }, size)
    };
    let ((dir0, size0), (dir1, size1)) = (unit(before), unit(now));
    !dir0.similar(dir1, 0.05) || !is_zero(size1 - size0, 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UPRIGHT: Matrix3 = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(size_of::<Touch>(), 24);
        assert_eq!(size_of::<Surface>(), 24);
    }

    #[test]
    fn sizes_of_shapes() {
        let up = Vec3::new(0.0, 1.0, 0.0);
        let at = Vec3::new(0.0, 5.0, 0.0);
        assert_eq!(extent(Shape::Box, &[1.0, 2.0, 3.0], at, &UPRIGHT, up, 0.0), [4.0, 6.0]);
        assert_eq!(extent(Shape::Cylinder, &[1.0, 4.0, 0.0], at, &UPRIGHT, up, 1.0), [2.0, 6.0]);
        assert_eq!(extent(Shape::Sphere, &[1.0, 0.0, 0.0], at, &UPRIGHT, up, 0.0), [4.0, 6.0]);
        assert_eq!(largest_side(&[1.0, 2.0, 3.0], &UPRIGHT, None), Vec3::new(1.0, 0.0, 0.0));
    }
}

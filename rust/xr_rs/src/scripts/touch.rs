//! Whether balls, boxes and cylinders touch: `intersect` of the shapes, see `shapes.rs`.

use crate::math::scalar::{clamp, max};
use crate::math::{Cylinder, Obb, Sphere, Vec3};

/// Axes that are shorter are left out: they are between lines that run the same way.
const NO_AXIS: f32 = 1e-6;

fn balls(a: Vec3, a_radius: f32, b: Vec3, b_radius: f32) -> bool {
    let r = a_radius + b_radius;
    b.sub(a).square_magnitude() <= r * r
}

fn around_cylinder(c: &Cylinder) -> f32 {
    (0.25 * c.height * c.height + c.radius * c.radius).sqrt()
}

pub fn box_and_ball(b: &Obb, s: &Sphere) -> bool {
    if !balls(s.p, s.r, b.translate, b.halfsize.magnitude()) {
        return false;
    }
    let d = s.p.sub(b.translate);
    let beyond = |axis: Vec3, half: f32| {
        let x = d.dot(axis);
        x - clamp(x, -half, half)
    };
    let (h, axes) = (b.halfsize, &b.rotate);
    let out = Vec3::new(beyond(axes.i, h.x), beyond(axes.j, h.y), beyond(axes.k, h.z));
    out.square_magnitude() <= s.r * s.r
}

pub fn cylinder_and_ball(c: &Cylinder, s: &Sphere) -> bool {
    if !balls(c.center, around_cylinder(c), s.p, s.r) {
        return false;
    }
    let axis = c.direction.normalize();
    let half = 0.5 * c.height;

    // its side
    let along = s.p.sub(c.center).dot(axis);
    if !(along < -half || along > half) {
        let nearest = axis.mul(along).add(c.center);
        let r = c.radius + s.r;
        if s.p.sub(nearest).square_magnitude() <= r * r {
            return true;
        }
    }
    // its two ends
    [-half, half].iter().any(|&h| ball_and_disk(s, axis.mul(h).add(c.center), axis, c.radius))
}

fn ball_and_disk(s: &Sphere, middle: Vec3, normal: Vec3, radius: f32) -> bool {
    let d = s.p.sub(middle);
    let height = d.dot(normal);
    if height.abs() > s.r {
        return false;
    }
    let r = radius + max(0.0, s.r * s.r - height * height).sqrt();
    d.mad(normal, -height).square_magnitude() <= r * r
}

/// From where to where a shape reaches along an axis.
type Reach = (f32, f32);

fn reach_of_cylinder(c: &Cylinder, axis: Vec3) -> Reach {
    let up = c.direction.normalize();
    let middle = c.center.dot(axis);
    let r = 0.5 * c.height * up.dot(axis).abs() + c.radius * up.cross(axis).square_magnitude().sqrt();
    (middle - r, middle + r)
}

fn reach_of_box(b: &Obb, axis: Vec3) -> Reach {
    let middle = b.translate.dot(axis);
    let (h, axes) = (b.halfsize, &b.rotate);
    let r = (h.x * axes.i.dot(axis)).abs() + (h.y * axes.j.dot(axis)).abs() + (h.z * axes.k.dot(axis)).abs();
    (middle - r, middle + r)
}

fn overlap(a: Reach, b: Reach) -> bool {
    !(a.1 < b.0 || b.1 < a.0)
}

pub fn cylinders(a: &Cylinder, b: &Cylinder) -> bool {
    if !balls(a.center, around_cylinder(a), b.center, around_cylinder(b)) {
        return false;
    }
    let (a_axis, b_axis) = (a.direction.normalize(), b.direction.normalize());
    let touch = |axis: Vec3| {
        let axis = axis.normalize();
        overlap(reach_of_cylinder(a, axis), reach_of_cylinder(b, axis))
    };
    if !touch(a_axis) || !touch(b_axis) {
        return false;
    }
    let cross = a_axis.cross(b_axis);
    if cross.square_magnitude() > NO_AXIS {
        return touch(cross) && touch(a_axis.cross(cross)) && touch(b_axis.cross(cross));
    }
    // side by side
    let d = b.center.sub(a.center);
    let aside = d.mad(a_axis, -d.dot(a_axis));
    !(aside.square_magnitude() > NO_AXIS) || touch(aside)
}

/// The C++ also looks at the two ends of the cylinder, but says yes whatever it finds there.
pub fn cylinder_and_box(c: &Cylinder, b: &Obb) -> bool {
    if !balls(c.center, around_cylinder(c), b.translate, b.halfsize.magnitude()) {
        return false;
    }
    let touch = |axis: Vec3| {
        let axis = axis.normalize();
        overlap(reach_of_cylinder(c, axis), reach_of_box(b, axis))
    };
    let up = c.direction.normalize();
    let sides = [b.rotate.i, b.rotate.j, b.rotate.k];
    touch(up)
        && sides.iter().all(|&side| touch(side))
        && sides.iter().all(|&side| {
            let axis = up.cross(side);
            !(axis.square_magnitude() > NO_AXIS) || touch(axis)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Matrix33;

    fn cylinder(center: Vec3, direction: Vec3) -> Cylinder {
        Cylinder { center, direction, height: 2.0, radius: 0.5 }
    }

    #[test]
    fn shapes_touch() {
        let v = Vec3::new;
        let up = cylinder(Vec3::ZERO, v(0.0, 1.0, 0.0));
        let ball = |x, y, z| Sphere::new(v(x, y, z), 0.25);
        assert!(cylinder_and_ball(&up, &ball(0.7, 0.0, 0.0)) && !cylinder_and_ball(&up, &ball(0.8, 0.0, 0.0)));
        assert!(cylinder_and_ball(&up, &ball(0.0, 1.2, 0.0)) && !cylinder_and_ball(&up, &ball(0.7, 1.2, 0.0)));
        assert!(cylinders(&up, &cylinder(v(0.9, 0.0, 0.0), v(0.0, 1.0, 0.0))));
        assert!(!cylinders(&up, &cylinder(v(1.1, 0.0, 0.0), v(0.0, 1.0, 0.0))));
        assert!(cylinders(&up, &cylinder(v(1.4, 0.0, 0.0), v(1.0, 0.0, 0.0))));
        let cube = |x, y| Obb {
            rotate: Matrix33 { i: v(1.0, 0.0, 0.0), j: v(0.0, 1.0, 0.0), k: v(0.0, 0.0, 1.0) },
            translate: v(x, y, 0.0),
            halfsize: v(1.0, 1.0, 1.0),
        };
        assert!(cylinder_and_box(&up, &cube(1.4, 0.0)) && !cylinder_and_box(&up, &cube(1.6, 0.0)));
        assert!(box_and_ball(&cube(0.0, 0.0), &ball(1.2, 0.0, 0.0)) && !box_and_ball(&cube(0.0, 0.0), &ball(1.2, 1.2, 0.0)));
    }
}

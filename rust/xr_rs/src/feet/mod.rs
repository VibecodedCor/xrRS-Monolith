//! Feet on the ground: how an animated foot meets what it stands on, how the leg bends for that, and how the
//! body goes down with it. From `src/xrGame`: `IKFoot.cpp`, `ik_foot_collider.cpp`, `ik_anim_state.cpp`,
//! `ik_limb_state.cpp`, `ik/IKLimb.cpp`, `IKLimbsController.cpp`, `ik_object_shift.cpp` and
//! `pose_extrapolation.cpp`.
//!
//! * [`shape`]: the sole of a foot, and a foot put on a plane
//! * [`ground`]: what is under toe, heel and side
//! * [`marks`]: when an animation has the foot on the ground
//! * [`goal`]: where the foot goes from one frame to the next
//! * [`leg`]: the numbers between the model and the joints of a leg
//! * [`shift`]: how far the body goes up or down so that the legs reach
//! * [`guess`]: where the object will be at the next step
//! * [`legs`]: all of it for somebody, and what is kept from one frame to the next
//! * [`made`]: which bones are legs, as the config of a model says
//! * [`world`]: what is asked of the model, its animations and the level
//!
//! The angles of the joints come from IKAN (University of Pennsylvania), which is in [`crate::ikan`].

// The comparisons are written the way C++ has them: that decides what a NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_range_contains)]

mod ffi;
mod goal;
mod ground;
mod guess;
mod leg;
mod legs;
mod made;
mod marks;
mod shape;
mod shift;
pub(crate) mod walker;
mod world;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Matrix, Plane, Vec3};

    const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
    const DOWN: Vec3 = Vec3::new(0.0, -1.0, 0.0);

    fn foot() -> shape::Foot {
        let shape = shape::Shape {
            toe: Vec3::new(0.0, -0.1, 0.2),
            toe_bone: 2,
            heel: Vec3::new(0.0, -0.1, -0.1),
            heel_bone: 2,
            normal: DOWN,
            normal_bone: 2,
            direction: Vec3::new(0.0, 0.0, 1.0),
            direction_bone: 2,
            link: Matrix::IDENTITY,
            width: 0.1,
            bone: 2,
        };
        shape::Foot { shape, foot: Matrix::IDENTITY, toe: Matrix::IDENTITY }
    }

    fn hit(height: f32) -> ground::Hit {
        ground::Hit { point: 0, plane: Plane::new(UP, -height), pick: DOWN, collided: 1 }
    }

    #[test]
    fn a_foot_in_the_air_stays_there_and_one_in_the_ground_comes_out() {
        let at = |height: f32| {
            let anim = Matrix { c: Vec3::new(0.0, height, 0.0), ..Matrix::IDENTITY };
            foot().step(&anim, &hit(0.0), true, false, true)
        };
        let (high, near) = at(0.3);
        assert_eq!((high.m.c.y, high.state, near), (0.3, shape::state::FREE, true));
        let (low, _) = at(0.0);
        assert!((low.m.c.y - 0.1).abs() < 1e-6 && low.state == shape::state::TRANSLATIONAL);
        let (far, near) = at(3.0);
        assert_eq!((far.m.c.y, near), (3.0, false));
    }

    #[test]
    fn of_two_points_as_far_the_first_counts() {
        let at = |x: f32, y: f32| Vec3::new(x, y, 0.0);
        let far = shape::furthest(&Matrix::IDENTITY, UP, &[at(1.0, 1.0), at(2.0, 1.0), at(3.0, 0.5)], Vec3::ZERO);
        assert_eq!(far, at(1.0, 1.0));
    }

    #[test]
    fn three_points_make_the_ground() {
        let places = [Vec3::new(0.0, 0.0, 1.0), Vec3::ZERO, Vec3::new(0.5, 0.0, 0.5)];
        let wall = Plane::new(Vec3::new(1.0, 0.0, 0.0), 7.0);
        let mut c = ground::Choice {
            planes: [Plane::new(UP, 0.0), wall, wall],
            places,
            hit: [1, 1, 1],
            length: 2.0,
            ..Default::default()
        };
        c.decide();
        assert_eq!((c.point, c.collided, c.plane.n.y, c.plane.d), (0, 1, 1.0, 0.0));
        // Too far apart: the highest one counts.
        c.length = 0.1;
        c.places[1].y = 0.4;
        c.decide();
        assert_eq!((c.point, c.plane), (1, wall));
    }

    #[test]
    fn the_body_gets_there_in_time() {
        let mut s = shift::Shift::default();
        s.go(0.05, 1.0, 10.0, 0.03);
        assert!(s.at(10.0) == 0.0 && (s.at(11.0) - 0.05).abs() < 1e-6 && s.at(12.0) == s.at(11.0));
        s.freeze = 1;
        assert_eq!(s.at(11.0), 0.0);
    }

    #[test]
    fn the_guess_goes_on_in_a_line_but_late() {
        let at = |x| Matrix { c: Vec3::new(x, 0.0, 0.0), ..Matrix::IDENTITY };
        let mut track = guess::Track::new(&at(0.0), 0, 0.0);
        track.update(&at(1.0), 1000, 1.0);
        track.update(&at(9.0), 1049, 1.5); // too soon
        track.update(&at(2.0), 2000, 2.0);
        assert!((track.later(4.0).c.x - 3.0).abs() < 1e-5);
    }
}

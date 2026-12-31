//! Small pieces of the engine that have no file of their own: when an object of the level has moved and is
//! updated in every frame, points on its box, and how long particles live.
//! Port of the rules of `src/xrEngine/xr_object.cpp` and `PS_instance.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::boxes::Box3;
use crate::math::{Matrix, Vec3};

// ---- objects ----

/// `CObject::SavedPosition`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    time: u32,
    at: Vec3,
}

/// `PositionStack`: the last places of an object, the newest at the end
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Places {
    list: [Place; 4],
    count: u32,
}

impl Places {
    /// `spatial_update`: true if the object has moved. If not, the newest place gets the time.
    pub(crate) fn update(&mut self, at: Vec3, now: u32, eps: f32) -> bool {
        let count = self.count as usize;
        let here = Place { time: now, at };
        if count > 0 && self.list[count - 1].at.similar(at, eps) {
            self.list[count - 1].time = now;
            return false;
        }
        if count < self.list.len() {
            self.list[count] = here;
            self.count += 1;
        } else {
            self.list.rotate_left(1);
            self.list[count - 1] = here;
        }
        true
    }
}

/// `UpdateCL`: whether an object is updated in every frame, with the squares of the distances. An object that
/// was drawn in the last two frames is, from farther away.
pub(crate) fn stays_awake(distance: f32, drawn: Option<u32>, frame: u32) -> bool {
    const ALWAYS: f32 = 30.0 * 30.0;
    const IF_DRAWN: f32 = 60.0 * 60.0;
    distance < ALWAYS || drawn.is_some_and(|last| last.wrapping_add(2) > frame) && distance < IF_DRAWN
}

/// `get_last_local_point_on_mesh`: a point of a ball, on the ellipsoid in the box of an object
pub(crate) fn point_in_box(object: &Matrix, b: &Box3, point: Vec3) -> Vec3 {
    let center = b.min.add(b.max).mul(0.5);
    let radius = b.max.sub(b.min).mul(0.5);
    object.mul_43(&Matrix::translate(center)).mul_43(&Matrix::scale(radius)).transform_tiny(point)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_four_places() {
        let mut p = Places::default();
        let at = |x| Vec3::new(x, 0.0, 0.0);
        for i in 0..6 {
            assert!(p.update(at(i as f32), i, 0.25));
        }
        assert!(!p.update(at(5.125), 9, 0.25));
        assert_eq!(p.count, 4);
        assert_eq!(p.list.map(|p| (p.time, p.at.x)), [(2, 2.0), (3, 3.0), (4, 4.0), (9, 5.0)]);
    }

    #[test]
    fn awake_when_near_or_drawn() {
        assert!(stays_awake(899.0, None, 10));
        assert!(!stays_awake(901.0, None, 10));
        assert!(stays_awake(901.0, Some(9), 10));
        assert!(!stays_awake(901.0, Some(8), 10));
        assert!(!stays_awake(3601.0, Some(10), 10));
    }

    #[test]
    fn point_lies_in_the_box() {
        let b = Box3 { min: Vec3::ZERO, max: Vec3::new(2.0, 4.0, 6.0) };
        assert_eq!(point_in_box(&Matrix::IDENTITY, &b, Vec3::new(1.0, 0.0, -1.0)), Vec3::new(2.0, 2.0, 0.0));
    }
}

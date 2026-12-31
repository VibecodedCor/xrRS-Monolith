//! How far an NPC sees something, how fast it notices it, and whether it has. Part of
//! `CVisualMemoryManager`.

use super::{About, Object};
use crate::math::scalar::clamp;
use crate::math::{angle, crt, Vec3, EPS_L, PI};

/// An eye and what it looks at.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub eye: Vec3,
    pub direction: Vec3,
    /// The middle of the object.
    pub object: Vec3,
    pub range: f32,
    pub field_of_view: f32,
    /// How much of the range counts at the edge of the view and in its middle.
    pub range_at_edge: f32,
    pub range_in_middle: f32,
    /// Set for this NPC by scripts.
    pub factor: f32,
}

impl Look {
    /// `object_visible_distance`: how far the eye sees in that direction, and how far away the
    /// object is.
    pub fn distances(&self) -> (f32, f32) {
        let object_distance = self.object.distance_to(self.eye);
        let to_object = self.object.sub(self.eye).normalize_safe();
        let half = self.field_of_view * 0.5;
        let cos_alpha = clamp(self.direction.dot(to_object), -0.99999, 0.99999);
        let alpha = clamp(crt::acosf(cos_alpha), 0.0, half);
        let far = self.range * self.range_in_middle;
        let near = self.range * self.range_at_edge;
        (((1.0 - alpha / half) * (far - near) + near) * self.factor, object_distance)
    }
}

/// `object_luminocity`
pub fn brightness(light: f32, factor: f32) -> f32 {
    crt::expf(crt::logf(if light > 0.001 { light } else { 0.001 }) * factor)
}

/// `get_object_velocity`: between two places where an object was at two times.
pub fn speed(from: Vec3, from_time: u32, to: Vec3, to_time: u32) -> f32 {
    to.distance_to(from) / (to_time as f32 / 1000.0 - from_time as f32 / 1000.0)
}

/// `CVisionParameters`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Vision {
    pub min_view_distance: f32,
    pub max_view_distance: f32,
    pub visibility_threshold: f32,
    pub always_visible_distance: f32,
    pub time_quant: f32,
    pub decrease_value: f32,
    pub velocity_factor: f32,
    pub transparency_threshold: f32,
    pub luminosity_factor: f32,
    pub still_visible_time: u32,
}

/// What `get_visible_value` is told about the object.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Impression {
    /// How far the NPC sees, and how far away the object is.
    pub distance: f32,
    pub object_distance: f32,
    pub time: f32,
    pub speed: f32,
    pub brightness: f32,
}

impl Vision {
    /// `get_visible_value`, without what a script may say instead.
    pub fn impression(&self, i: &Impression) -> f32 {
        i.time / self.time_quant
            * i.brightness
            * (1.0 + self.velocity_factor * i.speed)
            * (i.distance - i.object_distance)
            / (i.distance - self.always_visible_distance)
    }

    /// Has the NPC noticed something that adds up to `value`?
    pub fn is_noticed(&self, value: f32) -> bool {
        value >= self.visibility_threshold
    }
}

/// `CNotYetVisibleObject`: something in view that an NPC may be about to notice.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glimpse {
    pub object: Object,
    pub value: f32,
    pub update_time: u32,
    pub previous_time: u32,
}
impl About for Glimpse {
    fn object(&self) -> Object {
        self.object
    }
}

impl Glimpse {
    /// In view, but too far away. The last half of `visible`.
    pub fn lose(&mut self, vision: &Vision, now: u32) {
        self.value -= vision.decrease_value;
        if self.value < 0.0 {
            self.value = 0.0;
        } else {
            self.update_time = now;
        }
    }

    /// In view and in range: `by` is the impression it makes.
    pub fn gain(&mut self, by: f32, vision: &Vision, now: u32, previous_time: u32) {
        self.value = clamp(self.value + by, 0.0, vision.visibility_threshold + EPS_L);
        self.update_time = now;
        self.previous_time = previous_time;
    }
}

/// What was not in view this time makes no impression any more.
pub fn forget(glimpses: &mut [Glimpse], now: u32) {
    for g in glimpses {
        if g.update_time < now {
            g.value = 0.0;
        }
    }
}

/// How visible the actor is to an NPC, for the display.
pub fn exposure(value: f32, threshold: f32) -> f32 {
    clamp(value / threshold, 0.0, 1.0)
}

/// Does somebody who looks to `yaw` have a place in view? `field_of_view` is in degrees.
pub fn is_in_view(from: Vec3, to: Vec3, yaw: f32, field_of_view: f32) -> bool {
    let (y, _) = to.sub(from).normalize_safe().hp();
    angle::difference(yaw, y) <= field_of_view * PI / 180.0 / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_further_ahead() {
        let mut look = Look {
            eye: Vec3::new(0.0, 0.0, 0.0),
            direction: Vec3::new(0.0, 0.0, 1.0),
            object: Vec3::new(0.0, 0.0, 10.0),
            range: 100.0,
            field_of_view: 2.0,
            range_at_edge: 0.5,
            range_in_middle: 1.0,
            factor: 1.0,
        };
        let (ahead, away) = look.distances();
        assert!(ahead > 99.0 && away == 10.0);
        look.object = Vec3::new(10.0, 0.0, 0.0);
        assert_eq!(look.distances(), (50.0, 10.0));
    }
}

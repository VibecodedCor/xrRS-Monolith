//! Numbers of the sun, time and money that scripts set or ask for.

use crate::math::scalar::{deg2rad, lerp, max};
use crate::math::{angle, Vec2, Vec3};

/// `sun_time`: which way the sun shines some minutes after an hour. `now` and `next`: where it is at that
/// hour and the next, in degrees.
pub fn sun(now: Vec2, next: Vec2, minute: i32) -> Vec3 {
    let at = if minute > 0 {
        let part = minute as f32 / 60.0;
        Vec2::new(lerp(now.x, next.x, part), lerp(now.y, next.y, part))
    } else {
        now
    };
    Vec3::from_hp(deg2rad(at.x), deg2rad(at.y))
}

/// `rain_hemi`: the light on the sides of something, but not from below.
pub fn light_from_above(sides: &[f32; 6]) -> f32 {
    [2, 3, 5].iter().fold(max(sides[0], sides[1]), |light, &i| max(light, sides[i]))
}

/// `change_game_time`, in seconds.
pub fn seconds(days: u32, hours: u32, minutes: u32) -> u32 {
    days.wrapping_mul(86400).wrapping_add(hours.wrapping_mul(3600)).wrapping_add(minutes.wrapping_mul(60))
}

/// `GiveMoneySafe`: nobody has less than nothing, or more than fits.
pub fn money(has: u32, more: i32) -> u32 {
    has.saturating_add_signed(more)
}

/// `vertex_in_direction`: how far to go from a place at most.
pub fn end_of_way(from: Vec3, way: Vec3, distance: f32) -> Vec3 {
    from.add(way.normalize_safe().mul(distance))
}

/// `set_sight`: scripts may give a way that is not 1 long.
pub fn unit(way: Vec3) -> Vec3 {
    if (way.magnitude() - 1.0).abs() > 0.01 {
        way.normalize()
    } else {
        way
    }
}

/// `ActorFreelookYawSplit`: how far the eyes are turned away from the body.
pub fn turned_from_body(body: f32, eyes: f32) -> f32 {
    angle::difference_signed(-angle::normalize_signed(body), -angle::normalize_signed(eyes))
}

/// `nearest_object`: the nearest of some places, and how far it is.
pub fn nearest(places: &[Vec3], from: Vec3) -> Option<(usize, f32)> {
    let mut best = None;
    let mut best_distance = f32::MAX;
    for (i, place) in places.iter().enumerate() {
        let distance = place.distance_to_sqr(from);
        if distance < best_distance {
            (best, best_distance) = (Some(i), distance);
        }
    }
    best.map(|i| (i, best_distance.sqrt()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_has_limits() {
        assert_eq!(money(100, -30), 70);
        assert_eq!(money(100, -101), 0);
        assert_eq!(money(100, i32::MIN), 0);
        assert_eq!(money(u32::MAX - 5, 10), u32::MAX);
    }

    #[test]
    fn nearest_of_none() {
        assert_eq!(nearest(&[], Vec3::ZERO), None);
        let v = Vec3::new;
        assert_eq!(nearest(&[v(3.0, 0.0, 4.0), v(0.0, 2.0, 0.0), v(2.0, 0.0, 0.0)], Vec3::ZERO), Some((1, 2.0)));
    }
}

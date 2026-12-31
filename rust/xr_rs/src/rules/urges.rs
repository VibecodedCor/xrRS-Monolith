//! Urges that push a creature about: away from something, after something, back to where it may be, on
//! at random, off walls, and towards and off the others of its group. From `steering_behaviour.cpp`.
//! Each gives an acceleration, and the C++ adds them up. In the game monsters feel only that of their group.

use super::{questions, Game};
use crate::math::{crt, Vec3};

questions! {
    /// What the rules ask of the game.
    pub enum Ask {
        /// Takes a direction at random.
        Turn,
        /// (number; axis) That direction.
        Direction,
        /// Whole, at random.
        Toss,
        ProbeCount,
        /// (number; probe, axis)
        Probe,
        /// (x, y as numbers) First part of the next question.
        Ahead,
        /// (z as a number) Is something there?
        IsBlocked,
        /// (number; axis)
        BlockedAt,
        /// (number; axis) How the thing there is turned.
        Normal,
        FirstNeighbour,
        HasNeighbour,
        /// (number; axis)
        Neighbour,
        NextNeighbour,
    }
}

/// `detail::near_zero`
const NEAR_ZERO: f32 = 0.0001;

fn vec(what: Ask, game: Game<Ask>) -> Vec3 {
    let at = |axis| game.float_of(what, axis, 0);
    Vec3::new(at(0), at(1), at(2))
}

/// How strong an urge is: one part that is always there, one that falls with the distance, and one that falls
/// with its square.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Force {
    pub factor: Vec3,
    /// From here on it does not fall any more.
    pub least_distance: f32,
}

impl Force {
    /// `base::calc_dist_factor`
    fn at(&self, distance: f32) -> f32 {
        let r = if distance < self.least_distance { distance } else { self.least_distance };
        self.factor.x + self.factor.y / r + self.factor.z / (r * r)
    }
}

/// The direction of `v` that is `length` long, or one at random if it is next to nothing.
fn direction(v: Vec3, length: f32, game: Game<Ask>) -> Vec3 {
    if length > NEAR_ZERO {
        return v.mul(1.0 / length);
    }
    game.act(Ask::Turn, 0);
    vec(Ask::Direction, game).normalize()
}

/// `evade::calc_acceleration`: away from `place`, or so it is meant. In the C++ this goes towards `from`, and
/// it always counts as next to it, because its `max` returns the smaller number.
pub fn evade(place: Vec3, from: Vec3, range: f32, force: &Force, game: Game<Ask>) -> Vec3 {
    let offset = from.sub(place);
    let length = offset.magnitude();
    let distance = if length < NEAR_ZERO { length } else { NEAR_ZERO };
    if distance > range {
        return Vec3::ZERO;
    }
    direction(offset, length, game).mul(force.at(distance))
}

/// How something goes after its goal.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pursuit {
    pub speed: f32,
    /// This near, it is there.
    pub arrive_range: f32,
    pub arrive_speed: f32,
    /// From here on it changes its speed.
    pub change_range: f32,
}

/// `pursue::calc_acceleration`
pub fn pursue(place: Vec3, goal: Vec3, how: &Pursuit, force: &Force) -> Vec3 {
    let offset = goal.sub(place);
    let distance = offset.magnitude();
    if distance < how.arrive_range {
        return Vec3::ZERO;
    }
    let ahead = offset.mul(1.0 / distance);
    if distance <= how.change_range {
        let speeds = how.speed + how.arrive_speed;
        if speeds < NEAR_ZERO {
            return Vec3::ZERO;
        }
        let time = 2.0 * distance / speeds;
        return ahead.mul((how.arrive_speed - how.speed) / time);
    }
    ahead.mul(force.at(distance))
}

/// `restrictor::calc_acceleration`: back to `middle` from farther away than `range`.
pub fn restrict(place: Vec3, middle: Vec3, range: f32, force: &Force) -> Vec3 {
    let offset = middle.sub(place);
    let distance = offset.magnitude();
    if distance <= range {
        return Vec3::ZERO;
    }
    offset.mul(1.0 / distance).mul(force.at(distance))
}

/// `wander::params::plane_t`
mod plane {
    pub const XY: u32 = 0;
    pub const YZ: u32 = 2;
}

/// How something strays.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Straying {
    pub plane: u32,
    /// How much it keeps its direction.
    pub steadiness: f32,
    pub angle_change: f32,
    pub force: f32,
}

/// `wander::calc_acceleration`
pub fn wander(angle: &mut f32, dir: Vec3, how: &Straying, game: Game<Ask>) -> Vec3 {
    // Of a number without a sign, like `rand`
    let side = if game.number(Ask::Toss) % 2 != 0 { 1.0 } else { -1.0 };
    *angle += side * how.angle_change;
    let first = if how.plane == plane::YZ { dir.y } else { dir.x };
    let second = if how.plane == plane::XY { dir.y } else { dir.z };
    if Vec3::new(first, second, 0.0).magnitude() < NEAR_ZERO {
        return Vec3::ZERO;
    }
    let (sin, cos) = (crt::sinf(*angle), crt::cosf(*angle));
    let (first, second) = (first * cos - second * sin, first * sin + second * cos);
    let turned = match how.plane {
        plane::XY => Vec3::new(first, second, 0.0),
        plane::YZ => Vec3::new(0.0, first, second),
        _ => Vec3::new(first, 0.0, second),
    };
    turned.normalize().add(dir.mul(how.steadiness)).normalize().mul(how.force)
}

/// `containment::calc_acceleration`: off what its probes hit.
pub fn keep_off_walls(place: Vec3, dir: Vec3, up: Vec3, turn: f32, force: &Force, game: Game<Ask>) -> Vec3 {
    let (dir, up) = (dir.normalize(), up.normalize());
    let right = dir.cross(up).normalize();
    let mut sum = Vec3::ZERO;
    for i in 0..game.number(Ask::ProbeCount) {
        let part = |axis| game.float_of(Ask::Probe, i, axis);
        let probe = Vec3::new(part(0), part(1), part(2));
        let probe = Vec3::new(probe.dot(right), probe.dot(up), probe.dot(dir));
        game.act_on(Ask::Ahead, probe.x.to_bits(), probe.y.to_bits());
        if !game.of(Ask::IsBlocked, probe.z.to_bits()) {
            continue;
        }
        let strength = force.at(vec(Ask::BlockedAt, game).sub(place).magnitude());
        let back = dir.mul(-strength);
        let aside = right.mul(vec(Ask::Normal, game).normalize().dot(right)).mul(turn).mul(strength);
        sum = sum.add(back).add(aside);
    }
    sum
}

/// `grouping::calc_acceleration`: towards the middle of the others, but off those that are nearer than
/// `range`. `apart` and `together`: how strongly.
pub fn stay_together(place: Vec3, range: f32, apart: &Force, together: &Force, game: Game<Ask>) -> Vec3 {
    let (mut sum, mut places, mut count) = (Vec3::ZERO, Vec3::ZERO, 0i32);
    game.act(Ask::FirstNeighbour, 0);
    while game.is(Ask::HasNeighbour) {
        let other = vec(Ask::Neighbour, game);
        let offset = place.sub(other);
        let distance = offset.magnitude();
        if distance < range {
            sum = sum.add(direction(offset, distance, game).mul(apart.at(distance)));
        }
        places = places.add(other);
        count += 1;
        game.act(Ask::NextNeighbour, 0);
    }
    if count == 0 {
        return Vec3::ZERO;
    }
    let offset = places.mul(1.0 / count as f32).sub(place);
    let distance = offset.magnitude();
    if distance > NEAR_ZERO {
        sum = sum.add(offset.normalize().mul(together.at(distance)));
    }
    sum
}

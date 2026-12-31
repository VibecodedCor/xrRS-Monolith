//! How the helicopter flies to a point, how its body leans, and the circles it flies

use crate::math::{angle, scalar, Matrix, Vec2, Vec3, EPS, EPS_S, PI, PI_MUL_2};
use core::mem::size_of;

/// Seconds of a step
pub const STEP: f32 = 0.02;

/// `EHeilMovementState`. Saved games may hold any other number.
pub mod kind {
    pub const NONE: u32 = 0;
    pub const TO_POINT: u32 = 1;
    pub const PATROL: u32 = 2;
    pub const CIRCLE: u32 = 3;
}

/// `SHeliMovementState`: `XrRsHeliMovement`, of which the game reads all but the last three
#[repr(C)]
#[derive(Default)]
pub struct Movement {
    pub kind: u32,
    /// Where a patrol began
    pub first: i32,
    /// The point of the patrol or of the circle it flies to now, -1 before there was one
    pub vertex: i32,
    /// How far above everything else it is safe
    pub safe_height: f32,
    pub max_speed: f32,
    pub speeds_up: f32,
    pub slows_down: f32,
    /// It is at a point as soon as it is that near.
    pub range: f32,
    pub speed_there: f32,
    pub target: Vec3,
    pub speed: f32,
    pub acceleration: f32,
    pub place: Vec3,
    pub heading: f32,
    pub pitch: f32,
    pub center: Vec3,
    pub radius: f32,
    pub is_reversed: bool,
    /// How fast it turns: by how much per m/s, and while it stands
    pub heading_speed: Vec2,
    pub pitch_speed: Vec2,
    /// Another rule for `heading_speed`, by how fast it turns at full speed. 0 for the usual one
    pub other_heading_speed: f32,
}

/// `SHeliBodyState`: `XrRsHeliBody`, of which the game reads all fields
#[repr(C)]
#[derive(Default)]
pub struct Body {
    /// `EHeliBodyState`: 1 as long as it looks at a point
    pub kind: u32,
    /// How far it leans forward and into a turn per m/s
    pub nods: f32,
    pub banks: f32,
    pub bank_speed: f32,
    pub nod_speed: f32,
    /// Heading, pitch and bank
    pub turned: Vec3,
    pub looks_at: Vec3,
    /// Always turns its nose to `looks_at`.
    pub looks: bool,
}

const _: () = assert!(size_of::<Movement>() == 116 && size_of::<Body>() == 48);

/// `GetAngSpeedHeading`
pub fn heading_speed(speed: f32, usual: Vec2, other: f32) -> f32 {
    if other == 0.0 {
        usual.x * speed + usual.y
    } else {
        other / (2.0 * usual.y - other + speed * (usual.y - other) / 2.0)
    }
}

/// `GetCurrAcc`: whether to speed up or to slow down to have the speed `to` after `distance`.
/// `up` is positive, `down` negative.
pub fn acceleration(from: f32, to: f32, distance: f32, up: f32, down: f32) -> f32 {
    let root = (to * to - (down / (down - up)) * (to * to - from * from - 2.0 * up * distance)).sqrt();
    let (a, b) = ((to + root) / down, (to - root) / down);
    let slows_for = if a < 0.0 {
        b
    } else if b < 0.0 {
        a
    } else {
        scalar::min(a, b)
    };
    let speeds_up_for = (to - from - down * slows_for) / up;
    if speeds_up_for < 0.001 {
        down
    } else {
        up
    }
}

impl Movement {
    fn move_on(&mut self, dir: Vec3) {
        let way = self.speed * STEP + (self.acceleration * STEP * STEP) / 2.0;
        self.place = self.place.mad(dir, way);
        self.speed = scalar::clamp(self.speed + self.acceleration * STEP, 0.0, 1000.0);
    }

    fn turns(&self) -> f32 {
        heading_speed(self.speed, self.heading_speed, self.other_heading_speed)
    }

    /// `MoveStep`. `speed_there`: what it is to have at the target. It slows down if it has to turn farther than `sharp_turn`.
    fn step(&mut self, body: &mut Body, speed_there: f32, sharp_turn: f32) {
        let turn = |angle: &mut f32, to: f32, speed: f32| angle::turn(angle, to, speed, STEP);
        let mut wanted = self.heading;
        let mut turns_right = false;
        if self.kind != kind::NONE {
            let distance = self.place.distance_to(self.target);
            let straight = self.target.sub(self.place).normalize_safe();
            let pitch;
            (wanted, pitch) = straight.hp();
            let speed_there = scalar::min(speed_there, self.max_speed);
            self.acceleration = if self.speed > self.max_speed || angle::difference(self.heading, wanted) > sharp_turn {
                -self.slows_down
            } else {
                acceleration(self.speed, speed_there, distance * 0.95, self.speeds_up, -self.slows_down)
            };

            let turns = self.turns();
            turn(&mut self.heading, wanted, turns);
            turn(&mut self.pitch, pitch, self.pitch_speed.x * self.speed + self.pitch_speed.y);
            let dir = Vec3::from_hp(self.heading, self.pitch);
            turns_right = straight.cross(dir).y > 0.0;
            self.move_on(dir);
        } else if !scalar::is_zero(self.speed, EPS_S) {
            self.acceleration = -self.slows_down;
            self.move_on(Vec3::from_hp(self.heading, self.pitch).normalize_safe());
        } else {
            (self.acceleration, self.speed) = (0.0, 0.0);
        }

        let nose = if body.looks { body.looks_at.sub(self.place).normalize_safe().h() } else { self.heading };
        turn(&mut body.turned.x, nose, self.turns());

        let mut nod = -body.nods * self.speed;
        if self.acceleration < 0.0 {
            nod *= -1.0;
        }
        turn(&mut body.turned.y, nod, body.nod_speed);

        let side = if turns_right { 1.0 } else { -1.0 };
        let bank = -angle::difference(self.heading, wanted) * side * body.banks * self.speed;
        turn(&mut body.turned.z, bank, body.bank_speed);
    }

    /// `Fly`: some steps of the same length. `left`: time for the next frame. Where it is now, if there were any steps
    pub fn fly(&mut self, body: &mut Body, left: &mut f32, time: f32, speed_there: f32, sharp_turn: f32) -> Option<Matrix> {
        *left += time;
        if !(*left > STEP) {
            return None;
        }
        while *left > STEP {
            self.step(body, speed_there, sharp_turn);
            *left -= STEP;
        }
        Some(Matrix { c: self.place, ..Matrix::from_hpb(body.turned.x, body.turned.y, body.turned.z) })
    }

    /// `AlreadyOnPoint`: at the target, or it would be farther away after one more step
    pub fn is_there(&self) -> bool {
        let distance = self.target.distance_to(self.place);
        if distance < self.range {
            self.target.distance_to(self.place.mad(Vec3::from_hp(self.heading, 0.0), self.speed * STEP)) > distance
        } else {
            distance <= 0.1
        }
    }

    /// `goByRoundPath`: not if it cannot turn that fast at full speed
    pub fn can_circle(&self, radius: f32) -> bool {
        !(self.max_speed * heading_speed(self.max_speed, self.heading_speed, self.other_heading_speed) > radius)
    }

    /// Where on a circle to begin: at the nearest point at which it is not before it can stop
    pub fn nearest(&self, circle: &[Vec3]) -> usize {
        let time = self.speed / self.slows_down;
        let stops_after = self.speed * time - self.slows_down * time * time / 2.0;
        let (mut nearest, mut least) = (0, f32::MAX);
        for (i, point) in circle.iter().enumerate() {
            let distance = point.distance_to(self.place);
            if distance > stops_after && distance < least {
                (nearest, least) = (i, distance);
            }
        }
        nearest
    }
}

/// `CreateRoundPoints`
pub fn circle(center: Vec3, radius: f32, is_clockwise: bool) -> Vec<Vec3> {
    /// Between two points, in m
    const DISTANCE: f32 = 30.0;
    let part = 2.0 * PI * DISTANCE / (2.0 * PI * radius);
    let mut points = Vec::new();
    let mut heading = 0.0;
    while heading + part < PI_MUL_2 - EPS {
        points.push(Vec3 { y: center.y, ..center.mad(Vec3::from_hp(heading, 0.0), radius) });
        heading += part;
    }
    if is_clockwise && !points.is_empty() {
        points[1..].reverse();
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movement() -> Movement {
        Movement {
            kind: kind::TO_POINT,
            target: Vec3::new(0.0, 50.0, 300.0),
            max_speed: 30.0,
            speeds_up: 8.0,
            slows_down: 10.0,
            range: 5.0,
            heading_speed: Vec2::new(0.01, 0.4),
            pitch_speed: Vec2::new(0.01, 0.4),
            place: Vec3::new(0.0, 50.0, 0.0),
            heading: 1.0,
            ..Default::default()
        }
    }

    #[test]
    fn flies_to_a_point_and_slows_down() {
        let mut m = movement();
        let mut body = Body { nods: 0.01, banks: 0.02, nod_speed: 0.3, bank_speed: 0.3, ..Default::default() };
        let mut left = 0.001;
        let mut fastest: f32 = 0.0;
        let mut frames = 0;
        while !m.is_there() {
            assert!(m.fly(&mut body, &mut left, 0.02, 0.0, 0.5).is_some());
            fastest = fastest.max(m.speed);
            frames += 1;
            assert!(frames < 5000, "{:?}", m.place);
        }
        assert!(fastest > 20.0 && fastest < 31.0, "{fastest}");
        assert!(m.speed < 12.0, "{}", m.speed);
        assert!(m.place.distance_to(m.target) < 5.0);
        m.kind = kind::NONE;
        m.fly(&mut body, &mut left, 4.0, 0.0, 0.5);
        assert_eq!(m.speed, 0.0);
    }

    #[test]
    fn a_circle_is_closed() {
        let points = circle(Vec3::ZERO, 100.0, false);
        assert_eq!(points.len(), 20);
        assert!(points.iter().all(|p| (p.magnitude() - 100.0).abs() < 0.01));
        let back = circle(Vec3::ZERO, 100.0, true);
        assert!(back[0] == points[0] && back[1] == points[19]);
        assert!(circle(Vec3::ZERO, 1.0, true).is_empty());
        assert!(movement().can_circle(100.0) && !movement().can_circle(10.0));
    }
}

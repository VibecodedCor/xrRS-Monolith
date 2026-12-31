//! What is seen of bullets and explosions: how long and wide the trail of a bullet is, how the particles and the
//! mark of a hit are turned, which of a material's sounds and particles it gets, and how the light and the
//! explosive itself go while the blast burns (`CBulletManager`, `CExplosive`).

use crate::math::{Matrix, Random, Vec3};

const EPS_L: f32 = 0.001;
/// Trails nearer to the eye than this get thinner, down to that of `NEAREST_SQR`.
const NEAR_SQR: f32 = 1.0;
const NEAREST_SQR: f32 = 0.09;
/// A trail that would reach the eye ends this far before it.
const BEFORE_EYE: f32 = 0.3;
/// `EFFECTOR_RADIUS`: from how far a blast shakes the actor.
const SHAKES_WITHIN: f32 = 30.0;

/// `CBulletManager::Render`: the trail behind a bullet.
pub struct Trail {
    pub eye: Vec3,
    /// The bullet, and where its trail starts.
    pub at: Vec3,
    pub from: Vec3,
    pub shortest: f32,
    pub longest: f32,
    /// Trails that are too short are drawn with the shortest length.
    pub shows_short: bool,
    /// The width of all trails
    pub width: f32,
}

/// How a [`Trail`] is drawn
#[derive(Clone, Copy, Debug)]
pub struct Drawn {
    pub center: Vec3,
    pub dir: Vec3,
    pub length: f32,
    pub width: f32,
}

/// `SqrDistancePointToSegment`: `dir` is as long as the segment.
pub fn distance_to_segment_sqr(point: Vec3, origin: Vec3, dir: Vec3) -> f32 {
    let mut diff = point.sub(origin);
    let along = diff.dot(dir);
    if !(along <= 0.0) {
        let whole = dir.square_magnitude();
        diff = if along >= whole { diff.sub(dir) } else { diff.sub(dir.mul(along / whole)) };
    }
    diff.square_magnitude()
}

impl Trail {
    pub fn drawn(&self) -> Option<Drawn> {
        let trail = self.at.sub(self.from);
        let mut length = trail.magnitude();
        let dir = if length >= EPS_L { trail.mul(1.0 / length) } else { Vec3::new(0.0, 0.0, 1.0) };
        if length < self.shortest {
            if !self.shows_short {
                return None;
            }
            length = self.shortest;
        }
        if length > self.longest {
            length = self.longest;
        }
        let mut width = self.width;
        let distance = distance_to_segment_sqr(self.eye, self.at, trail);
        if distance < NEAR_SQR {
            let distance = if distance < NEAREST_SQR { NEAREST_SQR } else { distance };
            width *= (distance / NEAR_SQR).sqrt();
        }
        if self.eye.distance_to_sqr(self.at) < length * length {
            length = self.eye.distance_to(self.at) - BEFORE_EYE;
        }
        Some(Drawn { center: self.at.mad(dir, -length * 0.5), dir, length, width })
    }
}

/// `CBulletManager::FireShotmark`: particles that fly along `dir` from `place`.
pub fn facing(dir: Vec3, place: Vec3) -> Matrix {
    let k = dir.normalize();
    let (j, i) = k.orthonormal_basis();
    Matrix { i, j, k, c: place, ..Matrix::IDENTITY }
}

/// `CExplosive::Explode`: a blast that goes up along `dir`, which has to be of length 1.
pub fn blast_place(dir: Vec3, place: Vec3) -> Matrix {
    let (i, k) = dir.orthonormal_basis();
    Matrix { i, j: dir, k, c: place, ..Matrix::IDENTITY }
}

/// One of `count` sounds or particles of a pair of materials, or -1 if there is none. Only then nothing is drawn.
pub fn one_of(count: u32, random: &mut Random) -> i32 {
    if count == 0 {
        return -1;
    }
    random.rand_i_range(0, count as i32)
}

/// `CBulletManager::CommitEvents`: where scripts are told that a bullet has hit. A place with any zero in it counts
/// as none at all.
pub fn told_place(hit: Vec3, bullet: Vec3) -> Vec3 {
    let is_zero = |x: f32| x.abs() < 0.000_000_1;
    if is_zero(hit.x) || is_zero(hit.y) || is_zero(hit.z) {
        bullet
    } else {
        hit
    }
}

/// `CExplosive::UpdateCL`: a blast while it burns.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Burning {
    /// Seconds that are left, and all of them.
    pub left: f32,
    pub whole: f32,
    pub step: f32,
    /// After so many seconds the explosive is gone.
    pub hides_after: f32,
    pub is_hidden: u32,
    /// Things nearby still wait for their hit.
    pub has_waiting: u32,
    /// Seconds the light goes for.
    pub light_time: f32,
    pub is_lit: u32,
    /// Answers
    pub is_over: u32,
    pub hides: u32,
    pub light: u32,
    pub brightness: f32,
}

/// What happens to the light.
pub const LIGHT_STAYS: u32 = 0;
pub const LIGHT_FADES: u32 = 1;
pub const LIGHT_GOES_OUT: u32 = 2;

impl Burning {
    pub fn decide(&mut self) {
        self.is_over = (self.left < 0.0 && self.has_waiting == 0) as u32;
        self.hides = 0;
        self.light = LIGHT_STAYS;
        self.brightness = 0.0;
        if self.is_over != 0 {
            return;
        }
        self.left -= self.step;
        self.hides = (self.is_hidden == 0 && self.hides_after <= self.whole - self.left) as u32;
        if self.is_lit != 0 && self.light_time > 0.0 {
            let dark_from = self.whole - self.light_time;
            if self.left > dark_from {
                self.light = LIGHT_FADES;
                self.brightness = (self.left - dark_from) / self.light_time;
            } else {
                self.light = LIGHT_GOES_OUT;
            }
        }
    }
}

/// How strongly a blast shakes the actor, 0 if it is too far away.
pub fn shake(actor: Vec3, blast: Vec3) -> f32 {
    let distance = actor.distance_to(blast);
    if distance < SHAKES_WITHIN {
        (SHAKES_WITHIN - distance) / SHAKES_WITHIN
    } else {
        0.0
    }
}

/// How hard a bullet hits: those of the actor by a factor of the game's settings.
pub fn power(power: f32, shooter: u32, modifier: f32) -> f32 {
    if shooter == 0 {
        power * modifier
    } else {
        power
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn burning() -> Burning {
        Burning {
            left: 1.0,
            whole: 1.0,
            step: 0.25,
            hides_after: 0.5,
            is_hidden: 0,
            has_waiting: 0,
            light_time: 0.5,
            is_lit: 1,
            is_over: 9,
            hides: 9,
            light: 9,
            brightness: 9.0,
        }
    }

    #[test]
    fn light_fades_and_goes_out() {
        let mut b = burning();
        b.decide();
        assert_eq!((b.is_over, b.hides, b.light, b.brightness), (0, 0, LIGHT_FADES, 0.5));
        b.decide();
        assert_eq!((b.is_over, b.hides, b.light), (0, 1, LIGHT_GOES_OUT));
    }

    #[test]
    fn blast_waits_for_its_victims() {
        let mut b = Burning { left: -0.1, has_waiting: 1, ..burning() };
        b.decide();
        assert_eq!(b.is_over, 0);
        b.has_waiting = 0;
        b.decide();
        assert_eq!(b.is_over, 1);
    }

    #[test]
    fn trail_stops_before_the_eye() {
        let trail = Trail {
            eye: Vec3::new(0.0, 0.0, 10.0),
            at: Vec3::new(0.0, 0.0, 12.0),
            from: Vec3::ZERO,
            shortest: 1.0,
            longest: 5.0,
            shows_short: false,
            width: 1.0,
        };
        assert_eq!(trail.drawn().map(|d| d.length), Some(1.7));
    }

    #[test]
    fn nothing_is_drawn_for_nothing() {
        let mut random = Random::new(5);
        assert_eq!(one_of(0, &mut random), -1);
        assert_eq!(random.state(), 5);
    }
}

//! The weapons of the helicopter: where its gun turns, when it shoots, and where bullets and rockets go

use crate::math::random::Shared;
use crate::math::{angle, crt, scalar, Matrix, Vec2, Vec3, EPS_L, PI};
use crate::math::random::random_dir;

/// The two joints of the gun as they are in the model: for up and down, and for left and right
#[derive(Clone, Copy)]
pub struct Joints {
    pub at: [Vec3; 2],
    /// From the model to each of them
    pub to: [Matrix; 2],
    pub angles: Vec2,
    /// From and to, for both
    pub limits: [Vec2; 2],
}

/// `UpdateMGunDir`: where the gun has to turn
#[derive(Clone, Copy)]
pub struct Aim {
    /// Where bullets start and where they go
    pub from: Vec3,
    pub dir: Vec3,
    pub target: Vec2,
    /// Points at the enemy
    pub is_ready: bool,
}

/// `muzzle`: in the world. `now`: how the gun is turned. `tolerance`: degrees
pub fn aim(joints: &Joints, place: &Matrix, muzzle: &Matrix, enemy: Vec3, now: Vec2, tolerance: f32) -> Aim {
    let from = muzzle.transform_tiny(Vec3::ZERO);
    let dir = enemy.sub(from).normalize_safe();

    let enemy = place.invert().transform_tiny(enemy);
    let seen = |i: usize| joints.to[i].transform_dir(enemy.sub(joints.at[i])).normalize();
    let wanted = Vec2::new(angle::normalize_signed(joints.angles.x - seen(0).p()), angle::normalize_signed(joints.angles.y - seen(1).h()));
    let limit = |angle: f32, limits: Vec2| scalar::clamp(angle, -limits.y, -limits.x);
    let target = Vec2::new(limit(wanted.x, joints.limits[0]), limit(wanted.y, joints.limits[1]));

    let tolerance = scalar::deg2rad(tolerance);
    let is_near = |now, target| !(angle::difference(now, target) > tolerance);
    let is_ready = scalar::similar(wanted.x, target.x, EPS_L)
        && scalar::similar(wanted.y, target.y, EPS_L)
        && is_near(now.x, target.x)
        && is_near(now.y, target.y);
    Aim { from, dir, target, is_ready }
}

/// `UpdateWeapons`: the gun turns half a circle in a second.
pub fn turn(now: &mut Vec2, target: Vec2, time: f32) {
    angle::turn(&mut now.x, target.x, PI, time);
    angle::turn(&mut now.y, target.y, PI, time);
}

/// `MGunUpdateFire`: when the gun shoots, with pauses if the config has them
#[derive(Clone, Copy)]
pub struct Burst {
    /// How long it fires and how long it does not, or -1
    pub fires_for: f32,
    pub waits_for: f32,
    /// Since when it does what it does, less than 0 at the start
    pub since: f32,
    pub fires: bool,
}

impl Burst {
    /// `next`: seconds until the next bullet. The caller adds the time between two bullets.
    pub fn shoots(&mut self, next: &mut f32, works: bool, time: f32, now: f32) -> bool {
        *next -= time;
        if self.since < 0.0 {
            (self.since, self.fires) = (now, false);
        }
        if !works {
            *next = scalar::clamp(*next, 0.0, f32::MAX);
            return false;
        }
        if self.waits_for > 0.0 && self.fires_for > 0.0 {
            if self.fires && now - self.since > self.fires_for {
                (self.since, self.fires) = (now, false);
            }
            if !self.fires && now - self.since > self.waits_for {
                (self.since, self.fires) = (now, true);
            }
            if !self.fires && now - self.since < self.waits_for {
                return false;
            }
        }
        *next <= 0.0
    }
}

/// `MGunFireStart`: how long the line is in which bullets come up to the enemy and go past. It starts no nearer to the
/// helicopter than the gun can point down.
pub fn trail_length(from: Vec3, enemy: Vec3, lowest: f32, longest: f32) -> f32 {
    let height = from.y - enemy.y;
    if height > 0.0 {
        let nearest = height * crt::tanf(lowest);
        let distance = from.distance_to_xz(enemy);
        if distance > nearest {
            return scalar::clamp((distance - nearest) * 2.0, 0.0, longest);
        }
    }
    longest
}

/// `OnShot`: where a bullet in such a line goes. None: the line has ended. `time`: seconds since it began. `speed`: of the
/// helicopter
pub fn bullet_of_trail(random: &Shared, from: Vec3, enemy: Vec3, length: f32, width: f32, time: f32, speed: f32) -> Option<Vec3> {
    let left = length - time * scalar::clamp(15.0, speed, 300.0);
    if left < 0.0 {
        return None;
    }
    let half = length / 2.0;
    let away = enemy.sub(Vec3 { y: enemy.y, ..from }).normalize_safe();
    let middle = if left > half { enemy.mad(away.mul(-1.0), left - half) } else { enemy.mad(away, half - left) };
    let aside = random_dir(random);
    Some(middle.add(aside.mul(random.rand_f_max(width))).sub(from).normalize_safe())
}

/// `startRocket`: its place and its speed
pub fn rocket(from: Vec3, enemy: Vec3, speed: f32) -> (Matrix, Vec3) {
    let dir = enemy.sub(from).normalize_safe();
    let (up, right) = dir.orthonormal_basis();
    (Matrix::from_axes(right, up, dir, from), dir.mul(speed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_have_pauses() {
        let mut b = Burst { fires_for: 1.05, waits_for: 0.55, since: -1.0, fires: false };
        let mut next = 0.0;
        let shots: Vec<bool> = (0..32).map(|i| b.shoots(&mut next, true, 0.1, i as f32 * 0.1)).collect();
        assert_eq!(shots[..6], [false; 6]);
        assert_eq!(shots[6..16], [true; 10]);
        assert_eq!(shots[18..22], [false; 4]);
    }

    #[test]
    fn a_trail_comes_up_to_the_enemy() {
        let random = Shared::new(1);
        let (from, enemy) = (Vec3::new(0.0, 40.0, 0.0), Vec3::new(0.0, 0.0, 100.0));
        assert_eq!(trail_length(from, enemy, 0.8, 40.0), 40.0);
        let bullet = |time| bullet_of_trail(&random, from, enemy, 40.0, 0.0, time, 20.0);
        assert!(bullet(1.9).unwrap().p() > bullet(0.0).unwrap().p());
        assert!(bullet(2.1).is_none());
    }
}

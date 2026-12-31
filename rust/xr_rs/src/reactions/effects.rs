//! Effects on bones: which bone gets one that is asked for another bone, where it is and how long it
//! stays. `CParticlesPlayer` and `CParticlesObject`.

use super::NONE;
use crate::math::{scalar, Matrix, Vec3, EPS_L};

/// `get_nearest_bone_info`: the first bone with effects from a bone up to the root. `used` has a bit
/// for each bone that has some.
pub fn nearest(used: u64, up_to_root: &[u16]) -> u16 {
    up_to_root.iter().copied().find(|&bone| used & 1u64.wrapping_shl(bone as u32) != 0).unwrap_or(NONE)
}

/// An effect that looks along `dir`. How it is turned around that does not matter. It is not turned
/// at all if there is no direction.
pub fn along(dir: Vec3) -> Matrix {
    if dir.dot(dir) <= f32::MIN_POSITIVE {
        return Matrix::IDENTITY;
    }
    let k = dir.normalize();
    let (j, i) = k.orthonormal_basis();
    Matrix::from_axes(i, j, k, Vec3::ZERO)
}

/// How an effect is turned, as it is remembered while it plays.
pub fn angles(turned: &Matrix) -> Vec3 {
    let (h, p, b) = turned.hpb();
    Vec3::new(h, p, b)
}

/// `GetBonePos`: a place on a bone, in the world.
pub fn on_bone(object: &Matrix, bone: &Matrix, offset: Vec3) -> Vec3 {
    object.transform_tiny(bone.transform_tiny(offset))
}

/// No end.
pub const FOREVER: u32 = u32::MAX;

/// `UpdateParticles`: how many milliseconds are left after some, and whether it stops now.
pub fn age(left: u32, time: u32) -> (u32, bool) {
    match left {
        FOREVER => (FOREVER, false),
        left if left > time => (left - time, false),
        _ => (FOREVER, true),
    }
}

/// `CParticlesObject::Init`: how long it plays in milliseconds from the seconds in its file, or 0 if
/// it never ends.
pub fn plays_for(limit: f32) -> i32 {
    if limit > 0.0 {
        scalar::i_floor(limit * 1000.0)
    } else {
        0
    }
}

/// What to tell the lists of what is where.
pub const NOTHING: u32 = 0;
pub const APPEARS: u32 = 1;
pub const MOVES: u32 = 2;

/// `UpdateSpatial`: the ball around an effect in the world, and whether it is worth to tell.
#[derive(Clone, Copy)]
pub struct Ball {
    pub place: Matrix,
    /// In the effect, and then in the world.
    pub center: Vec3,
    pub radius: f32,
    /// What was told the last time, if anything was.
    pub was_told: u32,
    pub old_center: Vec3,
    pub old_radius: f32,
    /// Answer: [`NOTHING`], [`APPEARS`] or [`MOVES`]
    pub what: u32,
}

impl Ball {
    pub fn decide(&mut self) {
        // The particle system sometimes has no good one
        if !self.center.is_valid() || !scalar::is_valid(self.radius) {
            self.what = NOTHING;
            return;
        }
        self.center = self.place.transform_tiny(self.center);
        self.what = if self.was_told == 0 {
            APPEARS
        } else if !self.center.similar(self.old_center, EPS_L * 10.0) || !scalar::similar(self.radius, self.old_radius, 0.15) {
            MOVES
        } else {
            NOTHING
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_up_to_a_bone_with_effects() {
        assert_eq!(nearest(0b1001, &[5, 4, 3, 0]), 3);
        assert_eq!(nearest(0b1000_0000, &[5, 4, 3, 0]), NONE);
        assert_eq!(nearest(1, &[]), NONE);
    }

    #[test]
    fn no_direction() {
        assert!(along(Vec3::ZERO).i.x == 1.0 && along(Vec3::new(0.0, 0.0, 2.0)).k.z == 1.0);
    }

    #[test]
    fn stops_once() {
        assert_eq!(age(100, 30), (70, false));
        assert_eq!(age(30, 30), (FOREVER, true));
        assert_eq!(age(FOREVER, 30), (FOREVER, false));
        assert_eq!((plays_for(1.5), plays_for(0.0), plays_for(-1.0)), (1500, 0, 0));
    }

    #[test]
    fn small_moves_are_not_told() {
        let mut ball = Ball {
            place: Matrix::IDENTITY,
            center: Vec3::new(1.0, 0.0, 0.0),
            radius: 1.0,
            was_told: 0,
            old_center: Vec3::new(1.005, 0.0, 0.0),
            old_radius: 1.1,
            what: 9,
        };
        ball.decide();
        assert_eq!(ball.what, APPEARS);
        ball.was_told = 1;
        ball.decide();
        assert_eq!(ball.what, NOTHING);
        ball.old_radius = 1.2;
        ball.decide();
        assert_eq!(ball.what, MOVES);
        ball.radius = f32::NAN;
        ball.decide();
        assert_eq!(ball.what, NOTHING);
    }
}

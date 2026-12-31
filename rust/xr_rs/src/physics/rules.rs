//! Small sums about objects of many parts.
//!
//! * [`BoxOf`]: the box around something
//! * [`Push`], [`Blast`]: how they are pushed

use crate::math::random::Shared;
use crate::math::scalar::is_zero;
use crate::math::{Vec3, EPS_L, EPS_S, PI, PI_MUL_2};

/// `XrRsPhBox`: what lies between `low` and `high` along three directions
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BoxOf {
    pub axes: [Vec3; 3],
    pub low: [f32; 3],
    pub high: [f32; 3],
    pub size: Vec3,
    pub middle: Vec3,
}

impl BoxOf {
    pub(super) fn decide(&mut self) {
        let [x, y, z] = [0, 1, 2].map(|i| self.high[i] - self.low[i]);
        self.size = Vec3::new(x, y, z);
        self.middle = Vec3::ZERO;
        for i in 0..3 {
            self.middle = self.middle.add(self.axes[i].mul((self.low[i] + self.high[i]) / 2.0));
        }
    }
}

/// A push as direction and size
#[derive(Clone, Copy, Debug)]
pub struct Push {
    pub dir: Vec3,
    pub size: f32,
}

impl Push {
    /// None if it is too small to count
    pub(super) fn of(v: Vec3) -> Option<Push> {
        let size = v.magnitude();
        (!is_zero(size, EPS_S)).then(|| Push { dir: v.mul(1.0 / size), size })
    }
}

/// `ExplosionHit`: an explosion pushes a shape
pub struct Blast {
    pub at: Vec3,
    pub dir: Vec3,
    /// Of the push
    pub size: f32,
    /// Of the part
    pub radius: f32,
}

impl Blast {
    /// Where it pushes and which way
    pub(super) fn draw(&self, random: &Shared) -> (Vec3, Vec3) {
        let [x, y, z] = [(); 3].map(|()| random.rand_fs(self.radius));
        let place = Vec3::new(x, y, z);
        let z = random.rand_f_max(PI);
        let mut way = Vec3::dir_of(z, random.rand_f_max(PI_MUL_2));
        if !is_zero(self.at.magnitude(), EPS_L) {
            way = way.mul(0.5).add(self.dir);
        }
        (place, way.normalize_safe())
    }
}

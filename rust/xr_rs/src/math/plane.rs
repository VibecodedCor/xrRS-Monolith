use super::scalar::{is_valid, is_zero, similar};
use super::{Matrix, Vec2, Vec3, EPS, EPS_S};

/// `Fplane`: the points where `n * p + d` is zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plane {
    pub n: Vec3,
    pub d: f32,
}

/// `Fplane2`: a line in the plane.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plane2 {
    pub n: Vec2,
    pub d: f32,
}

/// What [`Plane`] and [`Plane2`] have in common.
macro_rules! common {
    ($vec:ty) => {
        /// C++ uses [`EPS`] for both if they are not given.
        #[inline]
        pub fn similar(&self, p: &Self, eps_n: f32, eps_d: f32) -> bool {
            self.n.similar(p.n, eps_n) && similar(self.d, p.d, eps_d)
        }
        /// Distance from the plane, positive on the side the normal points to.
        #[inline(always)]
        pub fn classify(&self, v: $vec) -> f32 {
            self.n.dot(v) + self.d
        }
        /// `distance`: without a sign.
        #[inline]
        pub fn distance(&self, v: $vec) -> f32 {
            self.classify(v).abs()
        }
        /// The point of the plane closest to `p`.
        #[inline]
        pub fn project(&self, p: $vec) -> $vec {
            p.mad(self.n, -self.classify(p))
        }
        #[inline]
        pub fn normalize(&self) -> Self {
            let denom = 1.0 / self.n.magnitude();
            Self { n: self.n.mul(denom), d: self.d * denom }
        }
        /// `intersectRayDist`: how far along `dir` the plane is. `None` if it is behind `p` or
        /// `dir` runs along it; in the first case C++ writes the distance all the same.
        #[inline]
        pub fn intersect_ray_dist(&self, p: $vec, dir: $vec) -> Option<f32> {
            let numer = self.classify(p);
            let denom = self.n.dot(dir);
            if denom.abs() < EPS_S {
                return None;
            }
            let dist = -(numer / denom);
            (dist > 0.0 || is_zero(dist, EPS_S)).then_some(dist)
        }
        /// `intersectRayPoint`: the same, but where that is.
        #[inline]
        pub fn intersect_ray_point(&self, p: $vec, dir: $vec) -> Option<$vec> {
            self.intersect_ray_dist(p, dir).map(|dist| p.mad(dir, dist))
        }
        /// `intersect`: where the plane cuts the line from `u` to `v`.
        #[inline]
        pub fn intersect(&self, u: $vec, v: $vec) -> Option<$vec> {
            let t = v.sub(u);
            let denom = self.n.dot(t);
            if denom.abs() < EPS {
                return None;
            }
            let dist = -self.classify(u) / denom;
            if dist < -EPS || dist > 1.0 + EPS {
                return None;
            }
            Some(u.mad(t, dist))
        }
        /// `intersect_2`: as in C++, gives a point if `u` and `v` are on the *same* side, and
        /// `None` if the plane is between them.
        #[inline]
        pub fn intersect_2(&self, u: $vec, v: $vec) -> Option<$vec> {
            let (dist1, dist2) = (self.classify(u), self.classify(v));
            if dist1 * dist2 < 0.0 {
                return None;
            }
            Some(u.mad(v.sub(u), dist1 / (dist1 - dist2).abs()))
        }
        /// `_valid`
        #[inline]
        pub fn is_valid(&self) -> bool {
            self.n.is_valid() && is_valid(self.d)
        }
    };
}

impl Plane {
    #[inline(always)]
    pub const fn new(n: Vec3, d: f32) -> Plane {
        Plane { n, d }
    }
    /// `build(v1, v2, v3)`
    #[inline]
    pub fn from_points(v1: Vec3, v2: Vec3, v3: Vec3) -> Plane {
        Plane::from_point_unit_normal(v1, v1.sub(v2).cross(v1.sub(v3)).normalize())
    }
    /// `build_precise`: good for very small triangles too.
    #[inline]
    pub fn from_points_precise(v1: Vec3, v2: Vec3, v3: Vec3) -> Plane {
        Plane::from_point_unit_normal(v1, v1.sub(v2).cross(v1.sub(v3)).exact_normalize().0)
    }
    /// `build(p, n)`: normalizes `n`.
    #[inline]
    pub fn from_point_normal(p: Vec3, n: Vec3) -> Plane {
        Plane::from_point_unit_normal(p, n.normalize())
    }
    /// `build_unit_normal`
    #[inline]
    pub fn from_point_unit_normal(p: Vec3, n: Vec3) -> Plane {
        Plane { n, d: -n.dot(p) }
    }
    /// `transform`: for matrices that only turn and move.
    #[inline]
    pub fn transform(&self, m: &Matrix) -> Plane {
        let n = m.transform_dir(self.n);
        Plane { n, d: self.d - m.c.dot(n) }
    }
    common!(Vec3);
}

impl Plane2 {
    #[inline(always)]
    pub const fn new(n: Vec2, d: f32) -> Plane2 {
        Plane2 { n, d }
    }
    /// `build(p, n)`: normalizes `n`.
    #[inline]
    pub fn from_point_normal(p: Vec2, n: Vec2) -> Plane2 {
        let n = n.normalize();
        Plane2 { n, d: -n.dot(p) }
    }
    common!(Vec2);
}

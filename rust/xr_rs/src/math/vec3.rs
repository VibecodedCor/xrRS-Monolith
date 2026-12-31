use super::scalar::{clamp, is_valid, is_zero, max, min};
use super::{crt, Random, EPS, EPS_S, PI, PI_DIV_2, PI_MUL_2};
use core::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

/// `Fvector`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3::new(0.0, 0.0, 0.0);

    #[inline(always)]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Vec3 { x, y, z }
    }
    /// With a fourth number, as shaders get it
    #[inline(always)]
    pub const fn with_w(self, w: f32) -> super::Vec4 {
        super::Vec4::new(self.x, self.y, self.z, w)
    }
    /// `cr_fvector3(f)`: all three the same.
    #[inline(always)]
    pub const fn splat(f: f32) -> Self {
        Vec3::new(f, f, f)
    }
    /// `v[i]`
    #[inline(always)]
    pub fn at(self, i: usize) -> f32 {
        [self.x, self.y, self.z][i]
    }
    #[inline(always)]
    fn map(self, f: impl Fn(f32) -> f32) -> Vec3 {
        Vec3::new(f(self.x), f(self.y), f(self.z))
    }
    #[inline(always)]
    fn zip(self, v: Vec3, f: impl Fn(f32, f32) -> f32) -> Vec3 {
        Vec3::new(f(self.x, v.x), f(self.y, v.y), f(self.z, v.z))
    }

    #[inline(always)]
    pub fn add(self, v: Vec3) -> Vec3 {
        self.zip(v, |a, b| a + b)
    }
    #[inline(always)]
    pub fn sub(self, v: Vec3) -> Vec3 {
        self.zip(v, |a, b| a - b)
    }
    /// `add(s)`
    #[inline(always)]
    pub fn add_s(self, s: f32) -> Vec3 {
        self.map(|a| a + s)
    }
    /// `sub(s)`
    #[inline(always)]
    pub fn sub_s(self, s: f32) -> Vec3 {
        self.map(|a| a - s)
    }
    #[inline(always)]
    pub fn mul(self, s: f32) -> Vec3 {
        self.map(|a| a * s)
    }
    /// `mul(v)`: component by component.
    #[inline(always)]
    pub fn mul_v(self, v: Vec3) -> Vec3 {
        self.zip(v, |a, b| a * b)
    }
    /// Three divisions. The operator `/` multiplies by `1 / s` instead.
    #[inline(always)]
    pub fn div(self, s: f32) -> Vec3 {
        self.map(|a| a / s)
    }
    /// `div(v)`: component by component.
    #[inline(always)]
    pub fn div_v(self, v: Vec3) -> Vec3 {
        self.zip(v, |a, b| a / b)
    }
    /// `invert`
    #[inline(always)]
    pub fn neg(self) -> Vec3 {
        self.map(|a| -a)
    }
    #[inline(always)]
    pub fn min(self, v: Vec3) -> Vec3 {
        self.zip(v, min)
    }
    #[inline(always)]
    pub fn max(self, v: Vec3) -> Vec3 {
        self.zip(v, max)
    }
    #[inline(always)]
    pub fn abs(self) -> Vec3 {
        self.map(f32::abs)
    }
    /// C++ uses [`EPS_L`](super::EPS_L) if no `eps` is given.
    #[inline(always)]
    pub fn similar(self, v: Vec3, eps: f32) -> bool {
        (self.x - v.x).abs() < eps && (self.y - v.y).abs() < eps && (self.z - v.z).abs() < eps
    }
    #[inline]
    pub fn set_length(self, l: f32) -> Vec3 {
        self.mul(l / self.magnitude())
    }
    /// Along the X or Z axis, whichever is closer. Never along Y.
    #[inline]
    pub fn align(self) -> Vec3 {
        if self.z.abs() >= self.x.abs() {
            let z = if self.z != 0.0 { self.z } else { 1.0 };
            Vec3::new(0.0, 0.0, self.z / z.abs())
        } else {
            Vec3::new(self.x / self.x.abs(), 0.0, 0.0)
        }
    }
    /// Turns components smaller than `eps` into zero.
    #[inline]
    pub fn squeeze(self, eps: f32) -> Vec3 {
        self.map(|a| if a.abs() < eps { 0.0 } else { a })
    }
    #[inline]
    pub fn clamp(self, low: Vec3, high: Vec3) -> Vec3 {
        Vec3::new(clamp(self.x, low.x, high.x), clamp(self.y, low.y, high.y), clamp(self.z, low.z, high.z))
    }
    /// `clamp(v)`: between `-|v|` and `|v|`.
    #[inline]
    pub fn clamp_abs(self, v: Vec3) -> Vec3 {
        let v = v.abs();
        self.clamp(v.neg(), v)
    }
    /// `v` of self and `1 - v` of `p`.
    #[inline]
    pub fn inertion(self, p: Vec3, v: f32) -> Vec3 {
        let inv = 1.0 - v;
        self.zip(p, |a, b| v * a + inv * b)
    }
    #[inline]
    pub fn average(self, p: Vec3) -> Vec3 {
        self.zip(p, |a, b| (a + b) * 0.5)
    }
    /// `lerp(p1, p2, t)`
    #[inline]
    pub fn lerp(self, p2: Vec3, t: f32) -> Vec3 {
        let invt = 1.0 - t;
        self.zip(p2, |a, b| a * invt + b * t)
    }
    /// `mad(p, d, m)`: `self + d * m`.
    #[inline(always)]
    pub fn mad(self, d: Vec3, m: f32) -> Vec3 {
        self.zip(d, |a, b| a + b * m)
    }
    /// `mad(p, d, s)` with a vector `s`: `self + d * s`.
    #[inline(always)]
    pub fn mad_v(self, d: Vec3, s: Vec3) -> Vec3 {
        self.add(d.mul_v(s))
    }

    #[inline(always)]
    pub fn square_magnitude(self) -> f32 {
        self.dot(self)
    }
    #[inline(always)]
    pub fn magnitude(self) -> f32 {
        self.square_magnitude().sqrt()
    }
    /// The unit vector and the length. Rounds differently from [`normalize`](Vec3::normalize).
    #[inline]
    pub fn normalize_magn(self) -> (Vec3, f32) {
        let len = self.magnitude();
        (self.mul(1.0 / len), len)
    }
    #[inline(always)]
    pub fn normalize(self) -> Vec3 {
        self.mul((1.0 / self.square_magnitude()).sqrt())
    }
    /// Unchanged if it is too short.
    #[inline(always)]
    pub fn normalize_safe(self) -> Vec3 {
        if self.square_magnitude() > f32::MIN_POSITIVE {
            self.normalize()
        } else {
            self
        }
    }
    /// `exact_normalize`: in double precision, works for very short vectors too. A zero vector
    /// gives (0, 1, 0) and false.
    pub fn exact_normalize(self) -> (Vec3, bool) {
        fn rsqrt(v: f64) -> f64 {
            1.0 / v.sqrt()
        }
        let vec = |x: f64, y: f64, z: f64| (Vec3::new(x as f32, y as f32, z as f32), true);
        let sqr = self.square_magnitude() as f64; // summed as f32, as in C++
        let (a0, a1, a2) = (self.x as f64, self.y as f64, self.z as f64);
        if sqr > 1.192_092_896e-05_f32 as f64 {
            let l = rsqrt(sqr);
            return vec(a0 * l, a1 * l, a2 * l);
        }
        let (aa0, aa1, aa2) = (a0.abs(), a1.abs(), a2.abs());
        // Scale by the largest component first.
        if aa1 > aa0 && !(aa2 > aa1) {
            let (a0, a2) = (a0 / aa1, a2 / aa1);
            let l = rsqrt(a0 * a0 + a2 * a2 + 1.0);
            vec(a0 * l, l.copysign(a1), a2 * l)
        } else if aa1 > aa0 || aa2 > aa0 {
            let (a0, a1) = (a0 / aa2, a1 / aa2);
            let l = rsqrt(a0 * a0 + a1 * a1 + 1.0);
            vec(a0 * l, a1 * l, l.copysign(a2))
        } else if aa0 <= 0.0 {
            (Vec3::new(0.0, 1.0, 0.0), false)
        } else {
            let (a1, a2) = (a1 / aa0, a2 / aa0);
            let l = rsqrt(a1 * a1 + a2 * a2 + 1.0);
            vec(l.copysign(a0), a1 * l, a2 * l)
        }
    }

    /// `random_dir(R)`
    pub fn random_dir(r: &mut Random) -> Vec3 {
        let z = r.rand_f_max(PI);
        Vec3::dir_of(z, r.rand_f_max(PI_MUL_2))
    }
    /// What `random_dir` makes of its two numbers: up to `PI`, and up to `PI_MUL_2`
    pub fn dir_of(z: f32, a: f32) -> Vec3 {
        let z = crt::cosf(z);
        let radius = (1.0 - z * z).sqrt();
        let (sa, ca) = (crt::sinf(a), crt::cosf(a));
        Vec3::new(radius * ca, radius * sa, z)
    }
    /// `random_dir(ConeAxis, ConeAngle, R)`
    pub fn random_dir_in_cone(axis: Vec3, angle: f32, r: &mut Random) -> Vec3 {
        let rnd = Vec3::random_dir(r);
        axis.mad(rnd, r.rand_f_max(crt::tanf(angle))).normalize()
    }
    /// `random_point(BoxSize, R)`: `size` is half of the box.
    pub fn random_point_in_box(size: Vec3, r: &mut Random) -> Vec3 {
        let x = r.rand_fs(size.x);
        let y = r.rand_fs(size.y);
        let z = r.rand_fs(size.z);
        Vec3::new(x, y, z)
    }
    /// `random_point(r, R)`
    pub fn random_point_in_sphere(radius: f32, r: &mut Random) -> Vec3 {
        let dir = Vec3::random_dir(r);
        dir.mul(r.rand_f_max(radius))
    }

    /// `dotproduct`
    #[inline(always)]
    pub fn dot(self, v: Vec3) -> f32 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }
    /// `crossproduct(v1, v2)`
    #[inline(always)]
    pub fn cross(self, v: Vec3) -> Vec3 {
        Vec3::new(
            self.y * v.z - self.z * v.y,
            self.z * v.x - self.x * v.z,
            self.x * v.y - self.y * v.x,
        )
    }
    #[inline]
    pub fn distance_to_xz_sqr(self, v: Vec3) -> f32 {
        (self.x - v.x) * (self.x - v.x) + (self.z - v.z) * (self.z - v.z)
    }
    #[inline]
    pub fn distance_to_xz(self, v: Vec3) -> f32 {
        self.distance_to_xz_sqr(v).sqrt()
    }
    #[inline(always)]
    pub fn distance_to_sqr(self, v: Vec3) -> f32 {
        self.sub(v).square_magnitude()
    }
    #[inline(always)]
    pub fn distance_to(self, v: Vec3) -> f32 {
        self.distance_to_sqr(v).sqrt()
    }

    #[inline]
    pub fn from_bary(v1: Vec3, v2: Vec3, v3: Vec3, u: f32, v: f32, w: f32) -> Vec3 {
        v1.mul(u).add(v2.mul(v)).add(v3.mul(w))
    }
    #[inline]
    pub fn from_bary4(p: [Vec3; 4], u: f32, v: f32, w: f32, t: f32) -> Vec3 {
        Vec3::from_bary(p[0], p[1], p[2], u, v, w).add(p[3].mul(t))
    }
    /// `mknormal_non_normalized`
    #[inline]
    pub fn normal_non_normalized(p0: Vec3, p1: Vec3, p2: Vec3) -> Vec3 {
        p1.sub(p0).cross(p2.sub(p1))
    }
    /// `mknormal`
    #[inline]
    pub fn normal_of(p0: Vec3, p1: Vec3, p2: Vec3) -> Vec3 {
        Vec3::normal_non_normalized(p0, p1, p2).normalize_safe()
    }

    /// `setHP`, `cr_vectorHP`: the unit vector with this heading and pitch.
    #[inline]
    pub fn from_hp(h: f32, p: f32) -> Vec3 {
        let (ch, cp, sh, sp) = (crt::cosf(h), crt::cosf(p), crt::sinf(h), crt::sinf(p));
        Vec3::new(-cp * sh, sp, cp * ch)
    }
    /// `getHP`
    #[inline]
    pub fn hp(self) -> (f32, f32) {
        (self.h(), self.p())
    }
    /// `getH`
    #[inline]
    pub fn h(self) -> f32 {
        if is_zero(self.x, EPS_S) && is_zero(self.z, EPS_S) {
            0.0
        } else if is_zero(self.z, EPS_S) {
            if self.x > 0.0 {
                -PI_DIV_2
            } else {
                PI_DIV_2
            }
        } else if self.z < 0.0 {
            -(crt::atanf(self.x / self.z) - PI)
        } else {
            -crt::atanf(self.x / self.z)
        }
    }
    /// `getP`
    #[inline]
    pub fn p(self) -> f32 {
        let straight = if self.y > 0.0 { PI_DIV_2 } else { -PI_DIV_2 };
        if is_zero(self.x, EPS_S) && is_zero(self.z, EPS_S) {
            return if is_zero(self.y, EPS_S) { 0.0 } else { straight };
        }
        let hyp = (self.x * self.x + self.z * self.z).sqrt();
        if is_zero(hyp, EPS_S) {
            straight
        } else {
            crt::atanf(self.y / hyp)
        }
    }

    /// `reflect(dir, norm)`
    #[inline]
    pub fn reflect(self, norm: Vec3) -> Vec3 {
        self.mad(norm, -2.0 * self.dot(norm))
    }
    /// `slide(dir, norm)`: not normalized.
    #[inline]
    pub fn slide(self, norm: Vec3) -> Vec3 {
        self.mad(norm, -self.dot(norm))
    }
    /// `project(v, other)`: the part of `self` along `other`.
    #[inline]
    pub fn project(self, other: Vec3) -> Vec3 {
        other.mul(self.dot(other) / other.square_magnitude())
    }

    /// `generate_orthonormal_basis(dir, up, right)`: returns `(up, right)`.
    #[inline]
    pub fn orthonormal_basis(self) -> (Vec3, Vec3) {
        let dir = self;
        let up = if dir.x.abs() >= dir.y.abs() {
            let inv = 1.0 / (dir.x * dir.x + dir.z * dir.z).sqrt();
            Vec3::new(-dir.z * inv, 0.0, dir.x * inv)
        } else {
            let inv = 1.0 / (dir.y * dir.y + dir.z * dir.z).sqrt();
            Vec3::new(0.0, dir.z * inv, -dir.y * inv)
        };
        (up, up.cross(dir))
    }
    /// `generate_orthonormal_basis_normalized(dir, up, right)`: returns `(dir, up, right)`, with
    /// `dir` normalized.
    #[inline]
    pub fn orthonormal_basis_normalized(self) -> (Vec3, Vec3, Vec3) {
        let dir = self.normalize();
        let (up, right);
        if (dir.y - 1.0).abs() < EPS {
            let inv = 1.0 / (dir.x * dir.x + dir.y * dir.y).sqrt();
            right = Vec3::new(-dir.y * inv, dir.x * inv, 0.0);
            up = Vec3::new(-dir.z * right.y, dir.z * right.x, dir.x * right.y - dir.y * right.x);
        } else {
            let inv = 1.0 / (dir.x * dir.x + dir.z * dir.z).sqrt();
            right = Vec3::new(dir.z * inv, 0.0, -dir.x * inv);
            up = Vec3::new(dir.y * right.z, dir.z * right.x - dir.x * right.z, -dir.y * right.x);
        }
        (dir, up, right)
    }

    /// `ema(target, steps)`: smooths towards `target`. `time_delta` is `Device.dwTimeDelta`.
    #[inline]
    pub fn ema(self, target: Vec3, steps: u32, time_delta: u32) -> Vec3 {
        let alpha = 2.0 / steps.wrapping_add(1) as f32;
        let delta = time_delta as f32;
        if steps <= 1 || (is_zero(self.x, EPS_S) && is_zero(self.y, EPS_S) && is_zero(self.z, EPS_S)) {
            return target;
        }
        let k = min(1.0, alpha * (delta / steps as f32));
        self.zip(target, |a, b| a + k * (b - a))
    }

    /// `angle_between_vectors`
    #[inline]
    pub fn angle_to(self, v: Vec3) -> f32 {
        let (mag1, mag2) = (self.magnitude(), v.magnitude());
        if mag1 < 1e-6 || mag2 < 1e-6 {
            return 0.0;
        }
        crt::acosf(clamp(self.dot(v) / (mag1 * mag2), -1.0, 1.0))
    }
    /// `rotate_point`: around the Y axis. The result has `y` 0.
    #[inline]
    pub fn rotate_xz(self, angle: f32) -> Vec3 {
        let (cos, sin) = (crt::cosf(angle), crt::sinf(angle));
        Vec3::new(self.x * cos - self.z * sin, 0.0, self.x * sin + self.z * cos)
    }
    /// `GetFvectorHash`
    #[inline]
    pub fn hash_bits(self) -> u32 {
        let mut h = self.x.to_bits().wrapping_mul(73_856_093)
            ^ self.y.to_bits().wrapping_mul(19_349_663)
            ^ self.z.to_bits().wrapping_mul(83_492_791);
        h ^= h >> 16;
        h = h.wrapping_mul(0x85eb_ca6b);
        h ^= h >> 13;
        h = h.wrapping_mul(0xc2b2_ae35);
        h ^ (h >> 16)
    }
    /// `_valid`
    #[inline]
    pub fn is_valid(self) -> bool {
        is_valid(self.x) && is_valid(self.y) && is_valid(self.z)
    }
}

impl From<[f32; 3]> for Vec3 {
    #[inline(always)]
    fn from([x, y, z]: [f32; 3]) -> Vec3 {
        Vec3 { x, y, z }
    }
}

impl From<Vec3> for [f32; 3] {
    #[inline(always)]
    fn from(v: Vec3) -> [f32; 3] {
        [v.x, v.y, v.z]
    }
}

// ---- operators, from _vector3d_ext.h -----------------------------------------------------

impl Add for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn add(self, v: Vec3) -> Vec3 {
        Vec3::add(self, v)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn sub(self, v: Vec3) -> Vec3 {
        Vec3::sub(self, v)
    }
}

impl Neg for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn neg(self) -> Vec3 {
        Vec3::neg(self)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn mul(self, s: f32) -> Vec3 {
        Vec3::mul(self, s)
    }
}

impl Mul<Vec3> for f32 {
    type Output = Vec3;
    #[inline(always)]
    fn mul(self, v: Vec3) -> Vec3 {
        Vec3::mul(v, self)
    }
}

/// Multiplies by `1 / s`, as the C++ operator does. [`Vec3::div`] divides.
impl Div<f32> for Vec3 {
    type Output = Vec3;
    #[inline(always)]
    fn div(self, s: f32) -> Vec3 {
        Vec3::mul(self, 1.0 / s)
    }
}

impl AddAssign for Vec3 {
    #[inline(always)]
    fn add_assign(&mut self, v: Vec3) {
        *self = Vec3::add(*self, v);
    }
}

impl SubAssign for Vec3 {
    #[inline(always)]
    fn sub_assign(&mut self, v: Vec3) {
        *self = Vec3::sub(*self, v);
    }
}

impl MulAssign<f32> for Vec3 {
    #[inline(always)]
    fn mul_assign(&mut self, s: f32) {
        *self = Vec3::mul(*self, s);
    }
}

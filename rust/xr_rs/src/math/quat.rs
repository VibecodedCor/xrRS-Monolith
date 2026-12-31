use super::scalar::{apx_acos, is_valid};
use super::{crt, Matrix, Vec3, EPS, EPS_S};

const UNIT_TOLERANCE: f32 = 0.001;
const QZERO_TOLERANCE: f32 = 0.00001;
const TRACE_QZERO_TOLERANCE: f32 = 0.1;

/// `Fquaternion`. `w` is last in memory but first in the arguments of `set`.
///
/// Not here: `ln`, which does not compile in C++ (`_log` is not defined anywhere).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Quat::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Quat = Quat::new(1.0, 0.0, 0.0, 0.0);

    /// `set(W, X, Y, Z)`
    #[inline(always)]
    pub const fn new(w: f32, x: f32, y: f32, z: f32) -> Quat {
        Quat { x, y, z, w }
    }
    #[inline(always)]
    fn zip(self, q: Quat, f: impl Fn(f32, f32) -> f32) -> Quat {
        Quat::new(f(self.w, q.w), f(self.x, q.x), f(self.y, q.y), f(self.z, q.z))
    }
    #[inline(always)]
    fn scaled(self, s: f32) -> Quat {
        self.zip(self, |a, _| a * s)
    }

    /// `set(const Fmatrix&)`: the rotation of a matrix. `None` if the matrix is no rotation at
    /// all; C++ then leaves the quaternion as it was.
    pub fn from_matrix(m: &Matrix) -> Option<Quat> {
        let (i, j, k) = (m.i, m.j, m.k);
        let trace = i.x + j.y + k.z;
        if trace > 0.0 {
            let s = (trace + 1.0).sqrt();
            let w = s * 0.5;
            let s = 0.5 / s;
            return Some(Quat::new(w, (k.y - j.z) * s, (i.z - k.x) * s, (j.x - i.y) * s));
        }
        // Start from the largest number on the diagonal. If the root is too small try the others.
        let about_x = || {
            let s = (i.x - (j.y + k.z) + 1.0).sqrt();
            (s > TRACE_QZERO_TOLERANCE).then(|| {
                let (x, s) = (s * 0.5, 0.5 / s);
                Quat::new((k.y - j.z) * s, x, (i.y + j.x) * s, (i.z + k.x) * s)
            })
        };
        let about_y = || {
            let s = (j.y - (k.z + i.x) + 1.0).sqrt();
            (s > TRACE_QZERO_TOLERANCE).then(|| {
                let (y, s) = (s * 0.5, 0.5 / s);
                Quat::new((i.z - k.x) * s, (j.x + i.y) * s, y, (j.z + k.y) * s)
            })
        };
        let about_z = || {
            let s = (k.z - (i.x + j.y) + 1.0).sqrt();
            (s > TRACE_QZERO_TOLERANCE).then(|| {
                let (z, s) = (s * 0.5, 0.5 / s);
                Quat::new((j.x - i.y) * s, (k.x + i.z) * s, (k.y + j.z) * s, z)
            })
        };
        if k.z > i.x {
            about_z().or_else(about_x).or_else(about_y)
        } else if i.x > j.y {
            about_x().or_else(about_z).or_else(about_y)
        } else {
            about_y().or_else(about_z).or_else(about_x)
        }
    }

    /// `mul(q1, q2)`, where self is q1. Not normalized.
    #[inline]
    pub fn mul(self, q2: Quat) -> Quat {
        let q1 = self;
        Quat::new(
            q1.w * q2.w - q1.x * q2.x - q1.y * q2.y - q1.z * q2.z,
            q1.w * q2.x + q1.x * q2.w + q1.y * q2.z - q1.z * q2.y,
            q1.w * q2.y - q1.x * q2.z + q1.y * q2.w + q1.z * q2.x,
            q1.w * q2.z + q1.x * q2.y - q1.y * q2.x + q1.z * q2.w,
        )
    }
    #[inline]
    pub fn add(self, q: Quat) -> Quat {
        self.zip(q, |a, b| a + b)
    }
    #[inline]
    pub fn sub(self, q: Quat) -> Quat {
        self.zip(q, |a, b| a - b)
    }
    /// `magnitude`, which has no square root in C++ either.
    #[inline]
    pub fn square_magnitude(self) -> f32 {
        self.w * self.w + self.x * self.x + self.y * self.y + self.z * self.z
    }
    /// `isUnit`
    #[inline]
    pub fn is_unit(self) -> bool {
        let m = self.square_magnitude() as f64;
        m < 1.0 + UNIT_TOLERANCE as f64 && m > 1.0 - UNIT_TOLERANCE as f64
    }
    /// Unchanged if it is close to zero.
    #[inline]
    pub fn normalize(self) -> Quat {
        let m = self.square_magnitude().sqrt();
        if m < QZERO_TOLERANCE && m > -QZERO_TOLERANCE {
            return self;
        }
        self.scaled(1.0 / m)
    }
    /// `inverse`
    #[inline]
    pub fn inverse(self) -> Quat {
        Quat::new(self.w, -self.x, -self.y, -self.z)
    }
    /// `inverse_with_w`: all signs changed, which is the same rotation.
    #[inline]
    pub fn inverse_with_w(self) -> Quat {
        Quat::new(-self.w, -self.x, -self.y, -self.z)
    }
    /// `rotationYawPitchRoll`
    pub fn from_yaw_pitch_roll(x: f32, y: f32, z: f32) -> Quat {
        let (sin_yaw, cos_yaw) = (crt::sinf(x * 0.5), crt::cosf(x * 0.5));
        let (sin_pitch, cos_pitch) = (crt::sinf(y * 0.5), crt::cosf(y * 0.5));
        let (sin_roll, cos_roll) = (crt::sinf(z * 0.5), crt::cosf(z * 0.5));
        Quat::new(
            cos_roll * cos_pitch * cos_yaw + sin_roll * sin_pitch * sin_yaw,
            sin_roll * cos_pitch * cos_yaw - cos_roll * sin_pitch * sin_yaw,
            cos_roll * sin_pitch * cos_yaw + sin_roll * cos_pitch * sin_yaw,
            cos_roll * cos_pitch * sin_yaw - sin_roll * sin_pitch * cos_yaw,
        )
    }
    /// `rotation(axis, angle)`
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Quat {
        let w = crt::cosf(angle * 0.5);
        let v = axis.mul(crt::sinf(angle * 0.5));
        Quat::new(w, v.x, v.y, v.z)
    }
    /// `get_axis_angle`: `None` if there is no axis. C++ then sets axis and angle to 0.
    pub fn axis_angle(self) -> Option<(Vec3, f32)> {
        let v = Vec3::new(self.x, self.y, self.z);
        let s = v.magnitude();
        (s > EPS_S).then(|| (v.mul(1.0 / s), 2.0 * crt::atan2f(s, self.w)))
    }
    /// `slerp(Q0, Q1, tm)`: between self (`tm` 0) and `q1` (`tm` 1), the short way.
    pub fn slerp(self, q1: Quat, tm: f32) -> Quat {
        let q0 = self;
        let mut cosom = q0.w * q1.w + q0.x * q1.x + q0.y * q1.y + q0.z * q1.z;
        let mut sign = 1.0;
        if cosom < 0.0 {
            cosom = -cosom;
            sign = -1.0;
        }
        let (scale0, scale1);
        if (1.0 - cosom) > EPS {
            let omega = apx_acos(cosom);
            let i_sinom = 1.0 / crt::sinf(omega);
            let t_omega = tm * omega;
            scale0 = crt::sinf(omega - t_omega) * i_sinom;
            scale1 = crt::sinf(t_omega) * i_sinom;
        } else {
            // Too close for the sine: straight on.
            scale0 = 1.0 - tm;
            scale1 = tm;
        }
        let scale1 = scale1 * sign;
        q0.zip(q1, |a, b| scale0 * a + scale1 * b)
    }
    /// `cmp`: whether they are the same rotation. C++ uses 0.0001 if no `tolerance` is given.
    pub fn similar(self, q: Quat, tolerance: f32) -> bool {
        let small = |d: Quat| {
            d.x.abs() <= tolerance && d.y.abs() <= tolerance && d.z.abs() <= tolerance && d.w.abs() <= tolerance
        };
        small(self.add(q)) || small(self.sub(q))
    }
    /// `exp`
    pub fn exp(self) -> Quat {
        let v = Vec3::new(self.x, self.y, self.z);
        let r = v.magnitude();
        let et = crt::expf(self.w);
        let v = v.mul(if r >= EPS_S { et * crt::sinf(r) / r } else { 0.0 });
        Quat::new(et * crt::cosf(r), v.x, v.y, v.z)
    }
    /// `_valid`
    #[inline]
    pub fn is_valid(self) -> bool {
        is_valid(self.x) && is_valid(self.y) && is_valid(self.z) && is_valid(self.w)
    }
}

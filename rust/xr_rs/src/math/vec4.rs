use super::scalar::{clamp, is_valid};

/// `Fvector4`. Where C++ lets you leave out `w`, it is 1.
///
/// Not here: `clamp(v)` with one argument, which reads a variable nobody set.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Vec4 {
    #[inline(always)]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Vec4 { x, y, z, w }
    }
    /// `v[i]`
    #[inline(always)]
    pub fn at(self, i: usize) -> f32 {
        [self.x, self.y, self.z, self.w][i]
    }
    #[inline(always)]
    fn map(self, f: impl Fn(f32) -> f32) -> Vec4 {
        Vec4::new(f(self.x), f(self.y), f(self.z), f(self.w))
    }
    #[inline(always)]
    fn zip(self, v: Vec4, f: impl Fn(f32, f32) -> f32) -> Vec4 {
        Vec4::new(f(self.x, v.x), f(self.y, v.y), f(self.z, v.z), f(self.w, v.w))
    }

    #[inline(always)]
    pub fn add(self, v: Vec4) -> Vec4 {
        self.zip(v, |a, b| a + b)
    }
    #[inline(always)]
    pub fn sub(self, v: Vec4) -> Vec4 {
        self.zip(v, |a, b| a - b)
    }
    /// `add(s)`
    #[inline(always)]
    pub fn add_s(self, s: f32) -> Vec4 {
        self.map(|a| a + s)
    }
    /// `sub(s)`
    #[inline(always)]
    pub fn sub_s(self, s: f32) -> Vec4 {
        self.map(|a| a - s)
    }
    #[inline(always)]
    pub fn mul(self, s: f32) -> Vec4 {
        self.map(|a| a * s)
    }
    /// `mul(v)`: component by component.
    #[inline(always)]
    pub fn mul_v(self, v: Vec4) -> Vec4 {
        self.zip(v, |a, b| a * b)
    }
    #[inline(always)]
    pub fn div(self, s: f32) -> Vec4 {
        self.map(|a| a / s)
    }
    /// `div(v)`: component by component.
    #[inline(always)]
    pub fn div_v(self, v: Vec4) -> Vec4 {
        self.zip(v, |a, b| a / b)
    }
    #[inline]
    pub fn clamp(self, low: Vec4, high: Vec4) -> Vec4 {
        Vec4::new(
            clamp(self.x, low.x, high.x),
            clamp(self.y, low.y, high.y),
            clamp(self.z, low.z, high.z),
            clamp(self.w, low.w, high.w),
        )
    }
    /// C++ uses [`EPS_L`](super::EPS_L) if no `eps` is given.
    #[inline]
    pub fn similar(self, v: Vec4, eps: f32) -> bool {
        (self.x - v.x).abs() < eps
            && (self.y - v.y).abs() < eps
            && (self.z - v.z).abs() < eps
            && (self.w - v.w).abs() < eps
    }
    /// `magnitude_sqr`
    #[inline]
    pub fn square_magnitude(self) -> f32 {
        self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w
    }
    #[inline]
    pub fn magnitude(self) -> f32 {
        self.square_magnitude().sqrt()
    }
    #[inline]
    pub fn normalize(self) -> Vec4 {
        self.mul(1.0 / self.magnitude())
    }
    /// Makes `x`, `y`, `z` a unit vector and scales `w` with them.
    #[inline]
    pub fn normalize_as_plane(self) -> Vec4 {
        self.mul(1.0 / (self.x * self.x + self.y * self.y + self.z * self.z).sqrt())
    }
    /// `lerp(p1, p2, t)`
    #[inline]
    pub fn lerp(self, p2: Vec4, t: f32) -> Vec4 {
        let invt = 1.0 - t;
        self.zip(p2, |a, b| a * invt + b * t)
    }
    /// `_valid`
    #[inline]
    pub fn is_valid(self) -> bool {
        is_valid(self.x) && is_valid(self.y) && is_valid(self.z) && is_valid(self.w)
    }
}

impl From<[f32; 4]> for Vec4 {
    #[inline(always)]
    fn from([x, y, z, w]: [f32; 4]) -> Vec4 {
        Vec4 { x, y, z, w }
    }
}

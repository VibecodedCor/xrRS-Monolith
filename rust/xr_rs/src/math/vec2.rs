use super::scalar::{is_valid, is_zero, max, min};
use super::{crt, EPS_S, PI, PI_DIV_2};

/// `Fvector2`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2::new(0.0, 0.0);

    #[inline(always)]
    pub const fn new(x: f32, y: f32) -> Self {
        Vec2 { x, y }
    }
    /// `v[i]`
    #[inline(always)]
    pub fn at(self, i: usize) -> f32 {
        [self.x, self.y][i]
    }
    #[inline(always)]
    fn map(self, f: impl Fn(f32) -> f32) -> Vec2 {
        Vec2::new(f(self.x), f(self.y))
    }
    #[inline(always)]
    fn zip(self, v: Vec2, f: impl Fn(f32, f32) -> f32) -> Vec2 {
        Vec2::new(f(self.x, v.x), f(self.y, v.y))
    }

    #[inline(always)]
    pub fn add(self, v: Vec2) -> Vec2 {
        self.zip(v, |a, b| a + b)
    }
    #[inline(always)]
    pub fn sub(self, v: Vec2) -> Vec2 {
        self.zip(v, |a, b| a - b)
    }
    /// `add(s)`
    #[inline(always)]
    pub fn add_s(self, s: f32) -> Vec2 {
        self.map(|a| a + s)
    }
    /// `sub(s)`
    #[inline(always)]
    pub fn sub_s(self, s: f32) -> Vec2 {
        self.map(|a| a - s)
    }
    #[inline(always)]
    pub fn mul(self, s: f32) -> Vec2 {
        self.map(|a| a * s)
    }
    /// `mul(v)`: component by component.
    #[inline(always)]
    pub fn mul_v(self, v: Vec2) -> Vec2 {
        self.zip(v, |a, b| a * b)
    }
    #[inline(always)]
    pub fn div(self, s: f32) -> Vec2 {
        self.map(|a| a / s)
    }
    /// `div(v)`: component by component.
    #[inline(always)]
    pub fn div_v(self, v: Vec2) -> Vec2 {
        self.zip(v, |a, b| a / b)
    }
    #[inline(always)]
    pub fn min(self, v: Vec2) -> Vec2 {
        self.zip(v, min)
    }
    #[inline(always)]
    pub fn max(self, v: Vec2) -> Vec2 {
        self.zip(v, max)
    }
    #[inline(always)]
    pub fn abs(self) -> Vec2 {
        self.map(f32::abs)
    }
    /// `rot90`, `cross(v)` and `Cross()`, which all do the same: `(y, -x)`.
    #[inline(always)]
    pub fn cross(self) -> Vec2 {
        Vec2::new(self.y, -self.x)
    }
    /// `dot`, `dotproduct`
    #[inline(always)]
    pub fn dot(self, v: Vec2) -> f32 {
        self.x * v.x + self.y * v.y
    }
    /// `crossproduct`. The sign is the opposite of the usual one.
    #[inline(always)]
    pub fn cross_z(self, v: Vec2) -> f32 {
        self.y * v.x - self.x * v.y
    }
    #[inline(always)]
    pub fn square_magnitude(self) -> f32 {
        self.dot(self)
    }
    #[inline(always)]
    pub fn magnitude(self) -> f32 {
        self.square_magnitude().sqrt()
    }
    /// `normalize`, `norm`
    #[inline]
    pub fn normalize(self) -> Vec2 {
        self.div(self.magnitude())
    }
    /// `normalize_safe`, `norm_safe`: a zero vector is returned unchanged.
    #[inline]
    pub fn normalize_safe(self) -> Vec2 {
        if self.magnitude() != 0.0 {
            self.normalize()
        } else {
            self
        }
    }
    #[inline]
    pub fn distance_to(self, v: Vec2) -> f32 {
        self.sub(v).magnitude()
    }
    /// `mad(p, d, r)`: `self + d * r`.
    #[inline(always)]
    pub fn mad(self, d: Vec2, r: f32) -> Vec2 {
        self.zip(d, |a, b| a + b * r)
    }
    /// C++ uses [`EPS_L`](super::EPS_L) if no `eps` is given.
    #[inline]
    pub fn similar(self, v: Vec2, eps: f32) -> bool {
        self.similar_uv(v, eps, eps)
    }
    /// `similar(p, eu, ev)`
    #[inline]
    pub fn similar_uv(self, v: Vec2, eu: f32, ev: f32) -> bool {
        (self.x - v.x).abs() < eu && (self.y - v.y).abs() < ev
    }
    /// `averageA`: arithmetic.
    #[inline]
    pub fn average(self, v: Vec2) -> Vec2 {
        self.zip(v, |a, b| (a + b) * 0.5)
    }
    /// `averageG`: geometric.
    #[inline]
    pub fn average_geometric(self, v: Vec2) -> Vec2 {
        self.zip(v, |a, b| (a * b).sqrt())
    }
    /// `getH`
    #[inline]
    pub fn h(self) -> f32 {
        if is_zero(self.y, EPS_S) {
            if is_zero(self.x, EPS_S) {
                0.0
            } else if self.x > 0.0 {
                -PI_DIV_2
            } else {
                PI_DIV_2
            }
        } else if self.y < 0.0 {
            -(crt::atanf(self.x / self.y) - PI)
        } else {
            -crt::atanf(self.x / self.y)
        }
    }
    /// `getH_X`: the angle from the X axis.
    #[inline]
    pub fn h_x(self) -> f32 {
        crt::atan2f(-self.y, self.x)
    }
    /// `_valid`
    #[inline]
    pub fn is_valid(self) -> bool {
        is_valid(self.x) && is_valid(self.y)
    }
}

impl From<[f32; 2]> for Vec2 {
    #[inline(always)]
    fn from([x, y]: [f32; 2]) -> Vec2 {
        Vec2 { x, y }
    }
}

/// `Ivector2`. Too large results wrap around.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct IVec2 {
    pub x: i32,
    pub y: i32,
}

impl IVec2 {
    #[inline(always)]
    pub const fn new(x: i32, y: i32) -> Self {
        IVec2 { x, y }
    }
    #[inline(always)]
    fn zip(self, v: IVec2, f: impl Fn(i32, i32) -> i32) -> IVec2 {
        IVec2::new(f(self.x, v.x), f(self.y, v.y))
    }
    #[inline]
    pub fn add(self, v: IVec2) -> IVec2 {
        self.zip(v, i32::wrapping_add)
    }
    #[inline]
    pub fn sub(self, v: IVec2) -> IVec2 {
        self.zip(v, i32::wrapping_sub)
    }
    #[inline]
    pub fn mul(self, s: i32) -> IVec2 {
        self.mul_v(IVec2::new(s, s))
    }
    /// `mul(v)`: component by component.
    #[inline]
    pub fn mul_v(self, v: IVec2) -> IVec2 {
        self.zip(v, i32::wrapping_mul)
    }
    /// Panics for zero, where C++ stops too.
    #[inline]
    pub fn div(self, s: i32) -> IVec2 {
        self.div_v(IVec2::new(s, s))
    }
    /// `div(v)`: component by component. Panics for zero, where C++ stops too.
    #[inline]
    pub fn div_v(self, v: IVec2) -> IVec2 {
        self.zip(v, i32::wrapping_div)
    }
    #[inline]
    pub fn min(self, v: IVec2) -> IVec2 {
        self.zip(v, Ord::min)
    }
    #[inline]
    pub fn max(self, v: IVec2) -> IVec2 {
        self.zip(v, Ord::max)
    }
}

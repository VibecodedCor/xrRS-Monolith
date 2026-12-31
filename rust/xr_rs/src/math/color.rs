//! Colours, from `_color.h`. A packed colour is a `u32` with alpha in the highest byte, then red,
//! green, blue (`D3DCOLOR`).

use super::scalar::{clamp_i, i_floor, is_valid, trunc};

/// `color_argb`: takes the lowest byte of each.
#[inline]
pub const fn argb(a: u32, r: u32, g: u32, b: u32) -> u32 {
    ((a & 0xff) << 24) | ((r & 0xff) << 16) | ((g & 0xff) << 8) | (b & 0xff)
}
/// `color_rgba`
#[inline]
pub const fn rgba(r: u32, g: u32, b: u32, a: u32) -> u32 {
    argb(a, r, g, b)
}
/// `color_xrgb`: opaque.
#[inline]
pub const fn xrgb(r: u32, g: u32, b: u32) -> u32 {
    argb(0xff, r, g, b)
}
/// `color_argb_f`: from 0..1.
#[inline]
pub fn argb_f(a: f32, r: f32, g: f32, b: f32) -> u32 {
    let byte = |x: f32| clamp_i(i_floor(x * 255.0), 0, 255) as u32;
    argb(byte(a), byte(r), byte(g), byte(b))
}
/// `color_rgba_f`
#[inline]
pub fn rgba_f(r: f32, g: f32, b: f32, a: f32) -> u32 {
    argb_f(a, r, g, b)
}
/// `color_get_R`
#[inline]
pub const fn get_r(c: u32) -> u32 {
    (c >> 16) & 0xff
}
/// `color_get_G`
#[inline]
pub const fn get_g(c: u32) -> u32 {
    (c >> 8) & 0xff
}
/// `color_get_B`
#[inline]
pub const fn get_b(c: u32) -> u32 {
    c & 0xff
}
/// `color_get_A`
#[inline]
pub const fn get_a(c: u32) -> u32 {
    c >> 24
}
/// `subst_red`: another red.
#[inline]
pub const fn subst_red(c: u32, r: u32) -> u32 {
    (c & 0xff00_ffff) | ((r & 0xff) << 16)
}
/// `subst_green`
#[inline]
pub const fn subst_green(c: u32, g: u32) -> u32 {
    (c & 0xffff_00ff) | ((g & 0xff) << 8)
}
/// `subst_blue`
#[inline]
pub const fn subst_blue(c: u32, b: u32) -> u32 {
    (c & 0xffff_ff00) | (b & 0xff)
}
/// `subst_alpha`
#[inline]
pub const fn subst_alpha(c: u32, a: u32) -> u32 {
    (c & 0x00ff_ffff) | ((a & 0xff) << 24)
}
/// `bgr2rgb`, `rgb2bgr`: swaps red and blue. Alpha becomes 0.
#[inline]
pub const fn bgr2rgb(c: u32) -> u32 {
    rgba(get_b(c), get_g(c), get_r(c), 0)
}

/// `Fcolor`: 0..1 each.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    #[inline(always)]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }
    /// `set(dw)`
    #[inline]
    pub fn from_u32(c: u32) -> Color {
        const F: f32 = 1.0 / 255.0;
        let f = |x: u32| F * x as f32;
        Color::new(f(get_r(c)), f(get_g(c)), f(get_b(c)), f(get_a(c)))
    }
    /// `get`
    #[inline]
    pub fn to_u32(self) -> u32 {
        rgba_f(self.r, self.g, self.b, self.a)
    }
    /// `set_windows`: red in the lowest byte.
    #[inline]
    pub fn from_windows(c: u32) -> Color {
        let c = Color::from_u32(c);
        Color::new(c.b, c.g, c.r, c.a)
    }
    /// `get_windows`: red in the lowest byte. Numbers outside 0..1 are not clamped but cut off.
    #[inline]
    pub fn to_windows(self) -> u32 {
        let byte = |x: f32| trunc(x * 255.0) as u32;
        argb(byte(self.a), byte(self.b), byte(self.g), byte(self.r))
    }
    /// Alpha stays.
    #[inline(always)]
    fn rgb(self, f: impl Fn(f32) -> f32) -> Color {
        Color::new(f(self.r), f(self.g), f(self.b), self.a)
    }
    #[inline(always)]
    fn zip(self, c: Color, f: impl Fn(f32, f32) -> f32) -> Color {
        Color::new(f(self.r, c.r), f(self.g, c.g), f(self.b, c.b), f(self.a, c.a))
    }
    /// More than 1 is more contrast. Alpha stays. (With a source colour C++ does not set alpha.)
    #[inline]
    pub fn adjust_contrast(self, f: f32) -> Color {
        self.rgb(|x| 0.5 + f * (x - 0.5))
    }
    /// 0 is grey. Alpha stays. (With a source colour C++ does not set alpha.)
    #[inline]
    pub fn adjust_saturation(self, s: f32) -> Color {
        let grey = self.r * 0.2125 + self.g * 0.7154 + self.b * 0.0721;
        self.rgb(|x| grey + s * (x - grey))
    }
    #[inline]
    pub fn modulate(self, c: Color) -> Color {
        self.zip(c, |a, b| a * b)
    }
    /// Alpha too.
    #[inline]
    pub fn negative(self) -> Color {
        self.zip(self, |x, _| 1.0 - x)
    }
    #[inline]
    pub fn sub_rgb(self, s: f32) -> Color {
        self.rgb(|x| x - s)
    }
    #[inline]
    pub fn add_rgb(self, s: f32) -> Color {
        self.rgb(|x| x + s)
    }
    #[inline]
    pub fn add_rgba(self, s: f32) -> Color {
        self.zip(self, |x, _| x + s)
    }
    #[inline]
    pub fn mul_rgb(self, s: f32) -> Color {
        self.rgb(|x| x * s)
    }
    #[inline]
    pub fn mul_rgba(self, s: f32) -> Color {
        self.zip(self, |x, _| x * s)
    }
    /// `magnitude_sqr_rgb`
    #[inline]
    pub fn square_magnitude_rgb(self) -> f32 {
        self.r * self.r + self.g * self.g + self.b * self.b
    }
    #[inline]
    pub fn magnitude_rgb(self) -> f32 {
        self.square_magnitude_rgb().sqrt()
    }
    #[inline]
    pub fn intensity(self) -> f32 {
        (self.r + self.g + self.b) / 3.0
    }
    #[inline]
    pub fn normalize_rgb(self) -> Color {
        self.mul_rgb(1.0 / self.magnitude_rgb())
    }
    /// `lerp(c1, c2, t)`
    #[inline]
    pub fn lerp(self, c2: Color, t: f32) -> Color {
        let invt = 1.0 - t;
        self.zip(c2, |a, b| a * invt + b * t)
    }
    /// `lerp(c1, c2, c3, t)`: `c2` is at 0.5.
    #[inline]
    pub fn lerp3(c1: Color, c2: Color, c3: Color, t: f32) -> Color {
        if t > 0.5 {
            c2.lerp(c3, t * 2.0 - 1.0)
        } else {
            c1.lerp(c2, t * 2.0)
        }
    }
    /// C++ uses [`EPS_L`](super::EPS_L) if no `eps` is given.
    #[inline]
    pub fn similar_rgb(self, c: Color, eps: f32) -> bool {
        (self.r - c.r).abs() < eps && (self.g - c.g).abs() < eps && (self.b - c.b).abs() < eps
    }
    /// C++ uses [`EPS_L`](super::EPS_L) if no `eps` is given.
    #[inline]
    pub fn similar_rgba(self, c: Color, eps: f32) -> bool {
        self.similar_rgb(c, eps) && (self.a - c.a).abs() < eps
    }
    /// `_valid`
    #[inline]
    pub fn is_valid(self) -> bool {
        is_valid(self.r) && is_valid(self.g) && is_valid(self.b) && is_valid(self.a)
    }
}

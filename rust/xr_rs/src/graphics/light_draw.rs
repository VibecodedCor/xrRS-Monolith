//! The color of the sun as shaders need it, and the way into a shadow map. Ported from the `r4_rendertarget_accum_*.cpp`. How
//! lamps and the sun are drawn is in `lighting`.

use crate::math::scalar::clamp;
use crate::math::{Matrix, Vec3};

/// From what a projection shows to a square of a shadow map: `size` wide, at `x`, `y`, all in parts of
/// the map. `half` is half a pixel.
pub(super) fn into_map(size: f32, x: f32, y: f32, half: f32, range: f32, bias: f32) -> Matrix {
    let middle = size / 2.0;
    Matrix::from_rows([
        [middle, 0.0, 0.0, 0.0],
        [0.0, -size / 2.0, 0.0, 0.0],
        [0.0, 0.0, range, 0.0],
        [middle + x + half, middle + y + half, bias, 1.0],
    ])
}

/// How strongly things shine: `LightGloss`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Gloss {
    /// `ps_ssfx_gloss_method`
    pub(super) method: i32,
    pub(super) min: f32,
    pub(super) factor: f32,
    /// The same for the other method
    pub(super) new_min: f32,
    pub(super) new_max: f32,
    pub(super) new_factor: f32,
}
impl Gloss {
    /// The settings of Screen Space Shaders count.
    pub(super) fn is_new(&self) -> bool {
        self.method != 0
    }
    /// `u_diffuse2s`
    pub(in crate::graphics) fn of(&self, color: Vec3) -> f32 {
        if self.method == 0 {
            let v = (color.x + color.y + color.z) / 3.0;
            self.min + self.factor * if v < 1.0 { crate::math::crt::powf(v, 2.0 / 3.0) } else { v }
        } else {
            self.new_min + clamp(self.new_max - self.new_min, 0.0, 1.0) * self.new_factor
        }
    }
}

/// A light as shaders get it
pub struct Color {
    pub color: Vec3,
    pub gloss: f32,
    /// In front of the camera
    pub position: Vec3,
    pub direction: Vec3,
    /// One by the square of the range
    pub falloff: f32,
}
impl Color {
    pub fn new(view: &Matrix, gloss: &Gloss, color: Vec3, direction: Vec3, position: Vec3, range: f32) -> Self {
        Self {
            color,
            gloss: gloss.of(color),
            position: view.transform_tiny(position),
            direction: view.transform_dir(direction).normalize(),
            falloff: 1.0 / (range * range),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_of_the_map() {
        let m = into_map(0.5, 0.25, 0.5, 0.0, 1.0, 0.0);
        assert!(m.transform(Vec3::ZERO).similar(Vec3::new(0.5, 0.75, 0.0), 1e-6));
    }
}

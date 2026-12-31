//! What shines in the world: lamps ([`hanging`]) and search lights that turn ([`projector`]). Here is what both need of the game.
//!
//! Both are things of [`crate::whole`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on an object of the game, and the game keeps it as long as it is used.

pub mod hanging;
pub mod projector;

use crate::graphics::hands as models;
use crate::handles::{kind, Colors, Light};
use crate::math::color::{self, Color};
use crate::math::Matrix;
use crate::whole::Me;
use core::ffi::CStr;

/// How a light is made
struct Beam<'a> {
    texture: &'a CStr,
    /// One of [`kind`]
    kind: u32,
    range: f32,
    /// Radians
    cone: Option<f32>,
    color: Color,
    casts_shadow: bool,
    has_volume: bool,
}

impl Beam<'_> {
    fn make(&self) -> Light {
        let light = Light::new();
        light.set_kind(self.kind);
        light.set_shadow(self.casts_shadow);
        light.set_volumetric(self.has_volume);
        light.set_range(self.range);
        light.set_color(&self.color);
        if let Some(cone) = self.cone {
            light.set_cone(cone);
        }
        if !self.texture.is_empty() {
            light.set_texture(self.texture);
        }
        light
    }
}

/// Where a bone is in the object, if it is one
unsafe fn bone_of(me: Me, bone: u16) -> Option<Matrix> {
    (bone != NO_BONE).then(|| *models::bone(me.model(), bone))
}

fn colors_named(name: Option<&CStr>) -> Option<Colors> {
    name.and_then(|name| Colors::find(name))
}

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;

/// The color of an animation, where red and blue have changed places
fn animated_color(bgr: u32, brightness: f32) -> Color {
    let c = Color::new(color::get_b(bgr) as f32, color::get_g(bgr) as f32, color::get_r(bgr) as f32, 1.0);
    c.mul_rgb(brightness / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animations_have_blue_first() {
        assert_eq!(animated_color(0x00ff_0000, 0.5), Color::new(0.0, 0.0, 0.5, 1.0));
    }
}

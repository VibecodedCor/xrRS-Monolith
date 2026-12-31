//! What Rust and C++ hand each other for lights. `oracle/common/xr_rs_lights.h` is the other side.

use super::{canvas, Gloss};
use crate::math::{Matrix, Vec4};
use core::ffi::c_void;

/// `XrRsLightNow`: the camera and the settings
#[repr(C)]
pub struct Now<'a> {
    pub(in crate::graphics) view: &'a Matrix,
    pub(in crate::graphics) camera_to_world: &'a Matrix,
    /// From the world to the picture, and back
    pub(in crate::graphics) full: &'a Matrix,
    pub(in crate::graphics) picture_to_world: &'a Matrix,
    pub(in crate::graphics) screen: [u32; 2],
    pub(in crate::graphics) frame: u32,
    /// Of MSAA, or 0
    pub(in crate::graphics) samples: u32,
    /// The card can do all samples with one shader.
    pub(in crate::graphics) samples_at_once: u32,
    /// Screen Space Shaders are installed; and their part for light in the air
    pub(in crate::graphics) sss_24: u32,
    pub(in crate::graphics) sss_beams: u32,
    /// This picture is for a scope.
    pub(in crate::graphics) second: u32,
    /// `ps_ssfx_volumetric`: on, strength, quality
    pub(in crate::graphics) beams: Vec4,
    pub(in crate::graphics) gloss: Gloss,
    /// Of the shadow maps of lamps
    pub(in crate::graphics) map_size: u32,
    pub(in crate::graphics) map_range: f32,
    pub(in crate::graphics) map_bias: f32,
    pub(in crate::graphics) unused: u32,
}
/// `IRender_Light::LT`: what a light is
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Direct,
    Point,
    Spot,
    /// One of the six sides of a lamp that shines everywhere
    Side,
    Reflected,
}
impl Kind {
    pub fn of(number: u32) -> Option<Kind> {
        [Kind::Direct, Kind::Point, Kind::Spot, Kind::Side, Kind::Reflected].get(number as usize).copied()
    }
}
/// `XrRsLightShader`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightShader {
    /// Marks what a light may reach
    Mask,
    Sun,
    Point,
    Spot,
    Mirror,
    SunShafts,
    SunShaftsMinmax,
    LampSlices,
    /// What rain makes wet: how wet, its normal, its color; for a sample each is one element lower.
    Rain,
}
/// `XrRsLightHost`: what C++ does. All of it gets `canvas.to`.
#[repr(C)]
pub struct Host {
    pub canvas: canvas::Host,
    pub world: extern "C-unwind" fn(*mut c_void, *const Matrix, full: &mut Matrix),
    pub element: extern "C-unwind" fn(*mut c_void, LightShader, lamp: *const super::Lamp, sample: i32, element: u32),
    /// Draws the body of a light: a sphere, a cone or a part of a sphere
    pub volume: extern "C-unwind" fn(*mut c_void, Kind),
    pub set_box: extern "C-unwind" fn(*mut c_void, corners: &[Vec4; 8], faces: &[[u16; 3]; 12]),
    pub draw_box: extern "C-unwind" fn(*mut c_void),
    pub draw_slices: extern "C-unwind" fn(*mut c_void, count: u32),
    /// Gives a shader for light in the air the right shadow map
    pub give_map: extern "C-unwind" fn(*mut c_void, LightShader),
}
const _: () = assert!(size_of::<Now>() == 120 && size_of::<Host>() == 192 + 7 * 8);

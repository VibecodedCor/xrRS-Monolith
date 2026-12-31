//! How things are drawn: which shaders, settings, pictures and samplers a material or a screen effect
//! uses, in each of its six ways ("elements"). Ported from the `CBlender_*` classes of `src/Layers`.
//!
//! [`materials`]: what the level's and the models' materials say, read from `shaders.xr`.
//! [`effects`]: the renderer's own, for light, for the sky, for fog in a box and for the whole screen.
//!
//! Both tell a [`recorder`], which puts the passes together. A mod's own ways to draw come from its `.s` files or are
//! [`bus`] passes over the whole screen, and tell the same recorder.

pub mod bus;
pub mod effects;
pub mod materials;
mod names;
pub mod recorder;
#[cfg(test)]
mod tests;

use recorder::Recorder;
use std::ffi::{c_char, CStr, CString};

/// Bits of what the settings of the game ask for
pub mod options {
    /// Screen Space Shaders 24. Older ones use the same targets as the game without them.
    pub const SSFX_24: u32 = 1;
    pub const TERRAIN: u32 = 2;
    pub const GLASS: u32 = 4;
    pub const BRANCHES: u32 = 8;
    /// The target of the light can be blended
    pub const BLEND_LIGHT: u32 = 0x10;
    pub const MSAA: u32 = 0x20;
    /// Holes become samples: `MSAA_ATEST_DX10_0_ATOC`
    pub const COVERAGE: u32 = 0x40;
    pub const TESSELLATION: u32 = 0x80;
    /// The ground is drawn into depth first
    pub const GROUND_FIRST: u32 = 0x100;
    pub const WIREFRAME: u32 = 0x200;
    /// Trunks of trees have holes too
    pub const TRUNK_HOLES: u32 = 0x400;
    /// Branches are seen from behind too
    pub const BRANCH_BACKS: u32 = 0x800;
    /// Something in the player's hands
    pub const HANDS: u32 = 0x1000;
    pub const DETAIL: u32 = 0x2000;
    pub const DETAIL_BUMP: u32 = 0x4000;
    pub const STEEP: u32 = 0x8000;
    /// The player wants bumps of details. If not, those with bumps are drawn as those without.
    pub const DETAIL_BUMPS_ALLOWED: u32 = 0x10000;
}

/// `XrRsBlenderElement`: what the lists of a frame ask of an element
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Element {
    pub(crate) priority: u32,
    /// From back to front
    pub(crate) strict: u32,
    /// Its first pass is depth only
    ground_first: u32,
    ground: u32,
    // Only scripts say these.
    pub(crate) emissive: u32,
    pub(crate) distort: u32,
    pub(crate) wallmark: u32,
    /// Of a scope: 1 behind, 2 depth, 3 the marks
    pub(crate) lens: u32,
    pub(crate) after_upscaling: u32,
}
impl Element {
    /// As a `choice::Element` has them
    pub(super) fn flags(&self) -> u32 {
        use crate::graphics::choice as to;
        let bits = [
            (self.strict, to::STRICT),
            (self.ground_first, to::GROUND_FIRST),
            (self.ground, to::LANDSCAPE),
            (self.emissive, to::EMISSIVE),
            (self.distort, to::DISTORT),
            (self.wallmark, to::WALLMARK),
            (self.after_upscaling, to::AFTER_UPSCALING),
        ];
        let start = self.priority & to::PRIORITY | (self.lens & 3) << to::LENS_SHIFT;
        bits.iter().filter(|(yes, _)| *yes != 0).fold(start, |all, (_, bit)| all | bit)
    }
}
impl Default for Element {
    fn default() -> Element {
        Element { priority: 1, strict: 0, ground_first: 0, ground: 0, emissive: 0, distort: 0, wallmark: 0, lens: 0, after_upscaling: 0 }
    }
}

#[derive(Clone, Copy)]
struct Stages<'a> {
    vertex: &'a CStr,
    geometry: Option<&'a CStr>,
    pixel: &'a CStr,
    /// Hull, domain and what to compile them with
    triangles: Option<(&'a CStr, &'a CStr, u32)>,
}
/// How a pass begins
#[derive(Clone, Copy)]
struct Pass<'a> {
    stages: Stages<'a>,
    fog: bool,
    /// Depth: compared, written
    test: bool,
    write: bool,
    /// Factors for the new and the old color, `D3DBLEND_`
    blend: Option<(u32, u32)>,
    /// Holes where alpha is below this
    holes: Option<u32>,
}
impl<'a> Pass<'a> {
    /// Compares and writes depth
    fn solid(vertex: &'a CStr, pixel: &'a CStr) -> Pass<'a> {
        Pass { stages: Stages { vertex, geometry: None, pixel, triangles: None }, fog: false, test: true, write: true, blend: None, holes: None }
    }
    /// Without depth
    fn flat(vertex: &'a CStr, pixel: &'a CStr) -> Pass<'a> {
        Pass { test: false, write: false, ..Pass::solid(vertex, pixel) }
    }
    /// Only compares depth
    fn seen(vertex: &'a CStr, pixel: &'a CStr) -> Pass<'a> {
        Pass { write: false, ..Pass::solid(vertex, pixel) }
    }
    /// On the whole screen
    fn screen(pixel: &'a CStr) -> Pass<'a> {
        Pass::flat(c"stub_screen_space", pixel)
    }
    fn blend(self, from: u32, to: u32) -> Pass<'a> {
        Pass { blend: Some((from, to)), ..self }
    }
    fn holes(self, alpha: u32) -> Pass<'a> {
        Pass { holes: Some(alpha), ..self }
    }
    fn fog(self) -> Pass<'a> {
        Pass { fog: true, ..self }
    }
}

/// A picture under the name that it has in the shader
type Picture<'a> = (&'a CStr, &'a CStr);

/// `D3DBLEND_`
mod blend {
    pub const ZERO: u32 = 1;
    pub const ONE: u32 = 2;
    pub const COLOR: u32 = 3;
    pub const ALPHA: u32 = 5;
    pub const REST: u32 = 6;
    pub const OLD_COLOR: u32 = 9;
}
/// `D3DRS_`
pub(crate) mod state {
    pub const FILL: u32 = 8;
    pub const DEPTH_WRITE: u32 = 14;
    pub const HOLES: u32 = 15;
    pub const FROM: u32 = 19;
    pub const TO: u32 = 20;
    pub const CULL: u32 = 22;
    pub const DEPTH: u32 = 23;
    pub const ALPHA: u32 = 24;
    pub const MIX: u32 = 27;
    pub const FOG: u32 = 28;
    pub const STENCIL: u32 = 52;
    pub const STENCIL_FAIL: u32 = 53;
    pub const STENCIL_DEPTH_FAIL: u32 = 54;
    pub const STENCIL_PASS: u32 = 55;
    pub const STENCIL_COMPARE: u32 = 56;
    pub const STENCIL_REFERENCE: u32 = 57;
    pub const STENCIL_READ: u32 = 58;
    pub const STENCIL_WRITE: u32 = 59;
    pub const LIGHTING: u32 = 137;
    pub const COLORS: [u32; 4] = [168, 190, 191, 192];
    pub const BLEND: u32 = 171;
    /// The same four for the other side of a triangle
    pub const BACK_FAIL: u32 = 186;
    pub const BACK_DEPTH_FAIL: u32 = 187;
    pub const BACK_PASS: u32 = 188;
    pub const BACK_COMPARE: u32 = 189;
    pub const FROM_ALPHA: u32 = 207;
    pub const TO_ALPHA: u32 = 208;
    pub const BLEND_ALPHA: u32 = 209;
    /// `XRDX10RS_ALPHATOCOVERAGE`
    pub const COVERAGE: u32 = 1024;
}
/// `D3DCMP_`
mod compare {
    pub const EQUAL: u32 = 3;
    pub const UP_TO: u32 = 4;
    pub const GREATER: u32 = 5;
    pub const ALWAYS: u32 = 8;
}
/// `D3DSTENCILOP_`
mod mark {
    pub const KEEP: u32 = 1;
    pub const ZERO: u32 = 2;
    pub const REPLACE: u32 = 3;
}
/// `D3DCULL_`
mod cull {
    pub const NONE: u32 = 1;
    pub const FRONT: u32 = 2;
    pub const BACK: u32 = 3;
}
/// `D3DSAMP_`, `D3DTADDRESS_`, `D3DTEXF_`
mod sampling {
    pub const ADDRESS: [u32; 3] = [1, 2, 3];
    pub const BORDER_COLOR: u32 = 4;
    pub const FAR: u32 = 6;
    pub const LEVEL: u32 = 7;
    pub const NEAR: u32 = 5;
    /// `XRDX10SAMP_ANISOTROPICFILTER`
    pub const ANISOTROPIC: u32 = 256;
    /// `XRDX10SAMP_COMPARISONFILTER`, `XRDX10SAMP_COMPARISONFUNC`
    pub const COMPARING: u32 = 257;
    pub const COMPARE: u32 = 258;
    pub const WRAP: u32 = 1;
    pub const CLAMP: u32 = 3;
    pub const BORDER: u32 = 4;
    pub const NONE: u32 = 0;
    pub const POINT: u32 = 1;
    pub const LINEAR: u32 = 2;
}
/// `r_ColorWriteEnable`: red, green, blue, alpha
const NO_COLOR: u32 = 0;
const RED_GREEN: u32 = 3;
const NO_ALPHA: u32 = 7;

/// A text of C++, or none
///
/// # Safety
/// It ends with a zero and lives as long as `'a`.
unsafe fn text<'a>(s: *const c_char) -> Option<&'a CStr> {
    (!s.is_null()).then(|| CStr::from_ptr(s))
}
/// Puts a name together
fn join(parts: &[&CStr]) -> CString {
    let all: Vec<u8> = parts.iter().flat_map(|p| p.to_bytes()).copied().collect();
    CString::new(all).unwrap_or_default()
}

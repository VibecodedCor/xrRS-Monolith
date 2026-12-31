//! How the sun and the lamps light what is seen: into `rt_Accumulator`, which the picture is put together with later, and how
//! their light is seen in the air. Ported from the `r4_rendertarget_accum_*.cpp` and other files of `CRenderTarget`, which are gone.
//!
//! What a light may reach is marked in the stencil first, with the light's own number, and only that is drawn with the shader
//! that lights it. With MSAA a pixel whose samples differ has the bit 0x80 and is drawn once more, sample by sample or, on
//! cards that can, with a shader that does all of them.

mod beams;
pub(super) mod bodies;
mod host;
mod lamp;
mod numbers;
mod sun;
mod wet;

use crate::math::{Matrix, Vec2, Vec3, Vec4};
pub use beams::{slices as beam_slices, whole as beam};
pub use host::{Host, Kind, LightShader, Now};
pub use super::lamp::{Lamp, Map as LampMap};
pub use lamp::{cone, mirror, point, tint, Mirror};
pub(super) use numbers::mask_rect;
pub use sun::{draw as draw_sun, SunPart};
pub use wet::{draw as draw_wet, Wet};

use super::light_draw::Gloss;
use super::passes::canvas::{self, Corner, Depth, State, Stencil, Target};

/// `XrRsLightKept`: what stays from one light to the next
#[repr(C)]
pub struct Kept {
    /// The number of the next light in the stencil: 5, 7, 9 and so on
    pub(in crate::graphics) marker: u32,
    /// The picture in which the light was cleared last
    pub(in crate::graphics) cleared: u32,
    /// Something is in the pictures for light in the air: in the large one, and in that of Screen Space Shaders
    pub(in crate::graphics) beams: u32,
    pub(in crate::graphics) lamp_beams: u32,
    /// How far the wind has moved the shadows of the clouds
    pub(in crate::graphics) clouds: f32,
}
/// The bit of pixels whose samples differ
const EDGES: u32 = 0x80;

/// Draws lights: `Brush` with what only lights need.
pub struct Painter<'a> {
    host: &'a Host,
    pub now: &'a Now<'a>,
    brush: canvas::Brush<'a>,
}
impl<'a> core::ops::Deref for Painter<'a> {
    type Target = canvas::Brush<'a>;
    fn deref(&self) -> &canvas::Brush<'a> {
        &self.brush
    }
}
impl<'a> Painter<'a> {
    pub fn new(host: &'a Host, now: &'a Now<'a>) -> Self {
        Self { host, now, brush: canvas::Brush::new(&host.canvas) }
    }
    fn msaa(&self) -> bool {
        self.now.samples != 0
    }
    fn into(&self, target: Target) {
        let depth = if self.msaa() { Depth::Msaa } else { Depth::Screen };
        self.targets([target, Target::None, Target::None], depth);
    }
    /// The light of the whole picture. The first one of a picture clears it.
    pub fn accumulate(&self, kept: &mut Kept) {
        self.into(Target::Accumulator);
        if kept.cleared != self.now.frame {
            kept.cleared = self.now.frame;
            kept.marker = FIRST_MARKER;
            if self.msaa() {
                self.only_accumulator();
            }
            self.clear(Target::Accumulator);
            self.stencil(Stencil::only(1, canvas::LESS_EQUAL, 1, 0xFF));
            self.state(State::Cull, canvas::CULL_NONE);
            self.state(State::Colors, canvas::ALL_COLORS);
        }
        self.whole_view();
    }
    /// Every light has its own number. When there are no more, all marks are taken away.
    pub fn next_marker(&self, kept: &mut Kept) {
        kept.marker += 2;
        if kept.marker <= if self.msaa() { 127 } else { 255 } {
            return;
        }
        kept.marker = FIRST_MARKER;
        let [w, h] = self.now.screen.map(|x| x as f32);
        self.vertices(&canvas::corners(|x, y| Corner { p: Vec4::new(x * w - 0.5, y * h - 0.5, 0.0, 1.0), color: canvas::WHITE, uv: Vec2::ZERO }));
        self.brush.element(canvas::Shader::Occlusion, 2);
        self.draw::<Corner>();
    }

    /// The pixels that are alike in all samples, or all without MSAA, then those that are not. `each` sets what every drawing needs
    /// by itself after its shader, and draws; it gets the bit that is added to the number in the stencil.
    /// The numbers for the shader are set by `numbers`: once, because all the shaders share them.
    fn draw_all(&self, shader: LightShader, lamp: Option<&Lamp>, element: u32, numbers: impl FnOnce(), each: impl Fn(u32)) {
        self.element(shader, lamp, -1, element);
        numbers();
        each(0);
        if !self.msaa() {
            return;
        }
        if self.now.samples_at_once != 0 {
            self.element(shader, lamp, 0, element);
            return each(EDGES);
        }
        for sample in 0..self.now.samples {
            self.element(shader, lamp, sample as i32, element);
            self.state(State::Samples, 1 << sample);
            each(EDGES);
        }
        self.state(State::Samples, u32::MAX);
    }

    // ---- What only lights need of C++

    /// Of the shader for the whole pixel or, from 0, of that for a sample. A lamp may have its own shader, for a picture that it throws.
    fn element(&self, shader: LightShader, lamp: Option<&Lamp>, sample: i32, element: u32) {
        (self.host.element)(self.host.canvas.to, shader, lamp.map_or(core::ptr::null(), |l| l), sample, element);
    }
    /// The body of a light, and the camera. Gives the way from a corner to the picture.
    fn world(&self, place: *const Matrix) -> Matrix {
        let mut full = Matrix::IDENTITY;
        (self.host.world)(self.host.canvas.to, place, &mut full);
        full
    }
    pub fn draw_volume(&self, kind: Kind) {
        (self.host.volume)(self.host.canvas.to, kind);
    }
}
const FIRST_MARKER: u32 = 5;

// ---- C interface, declared in oracle/common/xr_rs_lights.h ------------------------------

/// `CRenderTarget::phase_accumulator`
#[no_mangle]
pub extern "C-unwind" fn xr_rs_lighting_accumulate(host: &Host, now: &Now, kept: &mut Kept) {
    Painter::new(host, now).accumulate(kept);
}
/// The sun for the whole picture: its color with how strongly things shine, and where it shines to, as the camera sees it
pub(super) fn sun(now: &Now, sun: Vec3, to: Vec3) -> [Vec4; 2] {
    let to = now.view.transform_dir(to).normalize();
    [Vec4::new(sun.x, sun.y, sun.z, now.gloss.of(sun)), Vec4::new(to.x, to.y, to.z, 0.0)]
}
pub(super) const SLICES: usize = 100;
/// The slices of a beam in a box from 0 to 1. The depths are added up as in the C++, so the last is not quite 1.
pub(super) fn slices(corners: &mut [[Vec3; 4]; SLICES], faces: &mut [[u16; 6]; SLICES]) {
    let mut depth = 0.0;
    for (first, (corners, faces)) in (0..).step_by(4).zip(corners.iter_mut().zip(faces)) {
        *corners = [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)].map(|(x, y)| Vec3::new(x, y, depth));
        *faces = [0, 1, 2, 2, 1, 3].map(|corner| first + corner);
        depth += 1.0 / (SLICES - 1) as f32;
    }
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// For rigs, which draw with C++: 0 a ball, 1 a cone, 2 one of six sides
#[cfg(not(windows))]
#[no_mangle]
extern "C" fn xr_rs_lighting_body(kind: u32, corner_count: &mut u32, faces: &mut *const [u16; 3], face_count: &mut u32) -> *const [f32; 3] {
    let body = [&bodies::BALL, &bodies::CONE, &bodies::SIDE][kind as usize];
    (*corner_count, *faces, *face_count) = (body.corners.len() as u32, body.faces.as_ptr(), body.faces.len() as u32);
    body.corners.as_ptr()
}

/// For rigs
#[cfg(not(windows))]
#[no_mangle]
extern "C" fn xr_rs_lighting_slices(corners: &mut [[Vec3; 4]; SLICES], faces: &mut [[u16; 6]; SLICES]) {
    slices(corners, faces);
}

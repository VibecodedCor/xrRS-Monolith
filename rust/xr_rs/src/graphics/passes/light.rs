//! How bright the picture is, light that spreads around bright things, and shadows in corners.

use super::super::effects::{self, BrightnessInput, Eight, Four};
use super::canvas::*;
use super::Eye;
use crate::math::{crt, scalar, Vec2, Vec4};

/// Of the small picture that has only what is bright, `BLOOM_size_X`
const BLOOM: f32 = 256.0;

/// What is bright, blurred
pub fn bloom(c: &Canvas, eye: &mut Eye) {
    let v = c.view;
    let to = |to: Target| c.targets([to, Target::None, Target::None], Depth::None);
    to(Target::Bloom1);
    c.state(State::DepthTest, 0);
    c.vertices(&effects::bloom_corners(c.w, c.h, BLOOM, BLOOM));
    eye.bloom = 0.9 * eye.bloom + 0.1 * v.bloom_speed * v.time;
    c.element(if v.msaa != 0 { Shader::BloomMsaa } else { Shader::Bloom }, 0);
    let s = v.bloom_threshold;
    c.number(c"b_params", s, s, s, eye.bloom).draw::<Four>();

    luminance(c, eye);
    if v.sss_bloom != 0 {
        return; // it has its own
    }
    if v.fast_bloom != 0 {
        c.vertices(&effects::blur_corners(BLOOM, BLOOM, v.bloom_fast));
        for (target, element) in [(Target::Bloom2, 3), (Target::Bloom1, 4)] {
            to(target);
            c.element(Shader::Bloom, element);
            c.draw::<Four>();
        }
    } else {
        for (target, down) in [(Target::Bloom2, false), (Target::Bloom1, true)] {
            let radius = if down { v.bloom_radius * c.h / c.w } else { v.bloom_radius };
            c.vertices(&effects::blur_filter(Vec2::new(BLOOM, BLOOM), down));
            to(target);
            c.element(Shader::Bloom, 1 + down as u32);
            let [near, far] = effects::weights(radius, v.bloom_scale);
            c.row(c"weight", 0, &near).row(c"weight", 1, &far).draw::<Eight>();
        }
    }
    if v.menu != 0 {
        c.clear(Target::Bloom1);
    }
    c.state(State::DepthTest, 1);
}
/// How bright the picture is on average, and how far the eye is used to it
fn luminance(c: &Canvas, eye: &mut Eye) {
    let v = c.view;
    c.stencil(Stencil::off());
    c.state(State::Cull, CULL_NONE);
    c.state(State::Colors, ALL_COLORS);
    c.state(State::DepthTest, 0);
    c.begin(Target::Lum64, Depth::None, false, &effects::brightness_corners(BLOOM, BLOOM), Shader::Luminance, 0);
    c.draw::<Four>();
    c.begin(Target::Lum8, Depth::None, false, &effects::brightness_filter(8.0, 64.0), Shader::Luminance, 1);
    c.draw::<Eight>();

    let amount = if v.tonemap != 0 { v.tonemap_amount } else { 0.0 };
    let tone = effects::brightness(&BrightnessInput { adapt: eye.brightness, time: v.time, speed: v.tonemap_speed, amount, middle: v.tonemap_middle, low: v.tonemap_low });
    eye.brightness = tone.w;
    c.begin(Target::LumNew, Depth::None, false, &effects::brightness_filter(1.0, 8.0), Shader::Luminance, 2);
    c.vector(c"MiddleGray", &tone).draw::<Eight>();
    c.state(State::DepthTest, 1);
}

// ---- HDR10: two pictures of half the size that are read and written in turns

struct Turns<'a> {
    c: &'a Canvas<'a>,
    /// The one that was written last
    last: usize,
}
impl Turns<'_> {
    const PICTURES: [Target; 2] = [Target::Hdr0, Target::Hdr1];
    fn half(&self) -> [f32; 2] {
        [(self.c.w / 2.0).floor(), (self.c.h / 2.0).floor()]
    }
    /// The first drawing makes the screen half as large.
    fn down(c: &Canvas, shader: Shader, name: &core::ffi::CStr) {
        let turns = Turns { c, last: 1 };
        c.state(State::DepthTest, 0);
        c.vertices(&c.whole(c.w, c.h, BLACK, [1.0; 2]));
        c.element(shader, 0);
        c.number(name, 1.0 / c.w, 1.0 / c.h, 0.0, 0.0);
        let [w, h] = turns.half();
        c.size(w, h);
        turns.draw();
    }
    fn draw(&self) {
        self.c.targets([Self::PICTURES[self.last], Target::None, Target::None], Depth::None);
        self.c.finish();
    }
    fn blur(&mut self, shader: Shader, name: &core::ffi::CStr, passes: i32, scale: f32) {
        let [w, h] = self.half();
        for pass in 0..passes {
            for down in 0..2 {
                self.c.element(shader, self.last as u32);
                self.last ^= 1;
                let by = scale * (pass + 1) as f32;
                self.c.number(name, by / w, by / h, down as f32, 0.0);
                self.draw();
            }
        }
    }
    /// Over the picture
    fn up(&self, shader: Shader) {
        let c = self.c;
        c.element(shader, self.last as u32);
        c.full_size();
        c.targets([Target::Color, Target::None, Target::None], Depth::None);
        c.finish();
        c.state(State::DepthTest, 1);
    }
}
pub fn hdr_bloom(c: &Canvas) {
    let name = c"hdr10_bloom_sparams";
    Turns::down(c, Shader::HdrBloomDown, name);
    let mut turns = Turns { c, last: 1 };
    turns.blur(Shader::HdrBloomBlur, name, c.view.hdr_bloom_passes, c.view.hdr_bloom_scale);
    turns.up(Shader::HdrBloomUp);
}
/// Light that is mirrored in the lens
pub fn hdr_flare(c: &Canvas) {
    let name = c"hdr10_flare_sparams";
    Turns::down(c, Shader::HdrFlareDown, name);
    c.element(Shader::HdrFlareMake, 1);
    c.number(name, 1.0 / c.w, 1.0 / c.h, 0.0, 0.0);
    let mut turns = Turns { c, last: 0 };
    turns.draw();
    turns.blur(Shader::HdrFlareBlur, name, c.view.hdr_flare_passes, c.view.hdr_flare_scale);
    turns.up(Shader::HdrFlareUp);
}

// ---- Shadows in corners

/// Corners for shaders that go from -1 to 1, with the last two numbers of a place from 0 to 1. `far`: of the picture
pub fn between(far: [f32; 2]) -> [Corner; 4] {
    corners(|x, y| Corner { p: Vec4::new(x * 2.0 - 1.0, y * 2.0 - 1.0, x, y), color: 0, uv: Vec2::new(x * far[0], y * far[1]) })
}
/// Pixels of the picture with noise, `TEX_jitter`
const NOISE: f32 = 64.0;
/// How often it lies over a picture of that size
pub fn noise(w: f32, h: f32) -> [f32; 2] {
    [w / NOISE, h / NOISE]
}

/// `phase_downsamp`: depth, or half as large
pub fn half_depth(c: &Canvas) {
    let half = c.view.half_depth != 0;
    c.targets([Target::HalfDepth, Target::None, Target::None], Depth::None);
    c.clear(Target::HalfDepth);
    if half {
        c.size(c.w * 0.5, c.h * 0.5);
    }
    c.stencil(Stencil::off());
    let [w, h] = c.view.screen.map(|pixels| if half { pixels / 2 } else { pixels } as f32);
    c.vertices(&between(noise(w, h)));
    c.element(Shader::Ssao, 1);
    c.matrix(c"m_v2w", WhichMatrix::Camera).finish();
    if half {
        c.full_size();
    }
}
pub fn ssao(c: &Canvas) {
    let (w, h) = (c.w * 0.5, c.h * 0.5);
    c.clear(Target::Ssao);
    c.targets([Target::Ssao, Target::None, Target::None], Depth::None);
    c.stencil(Stencil::off());
    c.size(w, h);
    c.vertices(&between(noise(w, h)));
    c.element(Shader::Ssao, 0);
    let size = effects::ssao(crt::tanf(scalar::deg2rad(67.5)), scalar::deg2rad(c.view.angle));
    c.matrix(c"m_v2w", WhichMatrix::Camera).single(c"ssao_noise_tile_factor", size.x).single(c"ssao_kernel_size", size.y);
    c.number(c"resolution", w, h, 1.0 / w, 1.0 / h).finish();
    c.full_size();
    c.stencil(Stencil::off());
}
pub fn hdao(c: &Canvas) {
    if c.view.ssao == 0 {
        return;
    }
    // Each group does 56 pixels, 12 at each side together with its neighbours.
    let groups = |pixels: u32| (pixels as f32 / 32.0).ceil() as u32;
    let [w, h] = c.view.target;
    c.compute(if c.view.msaa != 0 { Shader::HdaoMsaa } else { Shader::Hdao }, Target::Ssao, groups(w), groups(h));
}

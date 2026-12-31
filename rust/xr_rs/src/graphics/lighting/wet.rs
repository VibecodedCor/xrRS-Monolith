//! Ground that rain makes wet. A shadow map from above says where rain falls; then three drawings over the whole picture:
//! how wet every pixel is, the ripples in its normal, and how that changes its color.

use super::canvas::{self, corners, CornerTwo, State, Stencil, Target};
use super::{LightShader, Painter, EDGES};
use crate::graphics::light_draw::into_map;
use crate::math::{Matrix, Vec2, Vec3, Vec4};

pub struct Wet<'a> {
    /// From the world to the shadow map
    pub combine: &'a Matrix,
    pub camera: Vec3,
    pub camera_direction: Vec3,
    /// Where it falls to
    pub direction: Vec3,
    pub density: f32,
    /// Where wet ground begins to fade, and where it ends
    pub near: f32,
    pub far: f32,
    /// How wide its part of the shadow map is, which begins at the corner
    pub pixels: i32,
}

/// `TEX_jitter`: how wide the picture with noise is.
const NOISE: f32 = 64.0;
/// How far rain is seen where the ground shines by the settings of Screen Space Shaders.
const FAR: f32 = 250.0;

/// What the shaders are told
struct Numbers {
    direction: Vec4,
    /// Two directions of the world, in front of the camera
    x: Vec4,
    z: Vec4,
    shadow: Matrix,
    /// The clouds of the rain stand still, unlike those of the sun.
    clouds: Matrix,
}
impl Numbers {
    fn new(p: &Painter, rain: &Wet) -> Self {
        let now = p.now;
        let seen = |d: Vec3| now.view.transform_dir(d).normalize().with_w(0.0);
        let size = now.map_size as f32;
        let map = into_map(rain.pixels as f32 / size, 0.0, 0.0, 0.5 / size, 1.0, -0.0001);
        let along = Matrix::IDENTITY.transform_dir(Vec3::from_hp(1.0, 0.0)).normalize();
        let clouds = Matrix::scale(Vec3::splat(1.0)).mul(&Matrix::IDENTITY.mul(now.camera_to_world));
        Self {
            direction: seen(rain.direction),
            x: seen(Vec3::new(1.0, 0.0, 0.0)),
            z: seen(Vec3::new(0.0, 0.0, 1.0)),
            shadow: map.mul(rain.combine).mul(now.camera_to_world),
            clouds: Matrix::translate(along.mul(0.0)).mul(&clouds),
        }
    }
    fn wetness(&self, p: &Painter, rain: &Wet) {
        p.vector(c"Ldynamic_dir", &self.direction).vector(c"WorldX", &self.x).vector(c"WorldZ", &self.z);
        self.maps(p);
        p.number(c"RainDensity", rain.density, 0.0, 0.0, 0.0);
    }
    fn maps(&self, p: &Painter) {
        p.set_matrix(c"m_shadow", &self.shadow);
        p.set_matrix(c"m_sunmask", &self.clouds);
    }
}

pub fn draw(p: &Painter, rain: &Wet) {
    let now = p.now;
    let numbers = Numbers::new(p, rain);
    let far = if now.gloss.is_new() { FAR } else { rain.far };
    let z = now.full.transform(rain.camera.mad(rain.camera_direction, far)).z;
    let tiles = now.screen[0] as f32 / NOISE;
    p.vertices(&corners(|x, y| {
        let tile = |far: f32| if far != 0.0 { tiles } else { 0.0 };
        CornerTwo { p: Vec4::new(x * 2.0 - 1.0, 1.0 - y * 2.0, z, 1.0), color: canvas::WHITE, uv: [Vec2::new(x, y), Vec2::new(tile(x), tile(y))] }
    }));

    // In all of them the pixels whose samples differ are drawn with another shader, whose element is one lower.
    for (element, target) in [(1, Target::Accumulator), (2, Target::Position), (3, Target::Color)] {
        p.into(target);
        if element == 1 {
            p.whole_view();
        }
        p.element(LightShader::Rain, None, -1, element);
        if element == 1 {
            numbers.wetness(p, rain);
            p.number(c"RainFallof", rain.near, rain.far, 0.0, 0.0);
        } else {
            p.vector(c"Ldynamic_dir", &numbers.direction);
            numbers.maps(p);
        }
        let all_bits = if p.msaa() { 1 | EDGES } else { 1 };
        p.stencil(Stencil::only(1, canvas::EQUAL, 1, all_bits));
        p.draw::<CornerTwo>();
        if !p.msaa() {
            continue;
        }
        let at_once = now.samples_at_once != 0;
        for sample in 0..if at_once { 1 } else { now.samples } {
            p.element(LightShader::Rain, None, sample as i32, element - 1);
            if element == 1 {
                numbers.wetness(p, rain);
            }
            if element != 3 {
                p.state(State::Cull, canvas::CULL_NONE);
            }
            p.stencil(Stencil::only(1, canvas::EQUAL, 1 | EDGES, 1 | EDGES));
            if !at_once {
                p.state(State::Samples, 1 << sample);
            }
            p.draw::<CornerTwo>();
        }
        if !at_once {
            p.state(State::Samples, u32::MAX);
        }
    }
}

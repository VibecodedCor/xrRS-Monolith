//! The box that the sky is painted on, and the clouds above it

use core::mem::ManuallyDrop;
use super::{packed, View};
use crate::graphics::backend::{State, Transform};
use crate::graphics::painter::{self, Out, Range, ShaderRef, Shape, Stream, TextureRef};
use crate::graphics::shaders::Stage;
use crate::math::color::rgba;
use crate::math::scalar::{i_floor, is_zero};
use crate::math::{Matrix, Vec3, Vec4, EPS_L, PI_DIV_4, PI_DIV_8};
use crate::sky_dome;
use core::ffi::CStr;

/// `SkyPictures`: what the sky of one weather looks like. Each can be missing.
#[repr(C)]
#[derive(Clone, Default)]
pub struct SkyPictures {
    pub(crate) sky: Option<TextureRef>,
    /// Small, for things that reflect it
    pub(crate) reflected: Option<TextureRef>,
    pub(crate) clouds: Option<TextureRef>,
}
impl SkyPictures {
    /// Those without a name stay as they are.
    pub fn load(&mut self, [sky, reflected, clouds]: [&CStr; 3]) {
        // The pass that puts the picture together copies the reflected one and never shows it, so it is not to be unloaded.
        for (name, to, stays) in [(sky, &mut self.sky, false), (reflected, &mut self.reflected, true), (clouds, &mut self.clouds, false)] {
            if !name.is_empty() {
                *to = TextureRef::make(name, stays);
            }
        }
    }
}
/// `SkyMix`: of two weathers
#[repr(C)]
#[derive(Clone, Default)]
pub struct SkyMix {
    pub(crate) from: SkyPictures,
    pub(crate) to: SkyPictures,
}

/// `v_skybox`
#[repr(C)]
struct SkyCorner {
    p: Vec3,
    color: u32,
    uv: [Vec3; 2],
}
const _: () = assert!(size_of::<SkyCorner>() == 40);

/// Corners of the box and where they look into the picture of the sky: below, above, and half way up
#[rustfmt::skip]
const BOX: [[[f32; 3]; 2]; 12] = [
    [[-1.0, -1.0, -1.0], [-1.0, -1.01, -1.0]], [[1.0, -1.0, -1.0], [1.0, -1.01, -1.0]],
    [[-1.0, -1.0, 1.0], [-1.0, -1.01, 1.0]], [[1.0, -1.0, 1.0], [1.0, -1.01, 1.0]],
    [[-1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]], [[1.0, 1.0, -1.0], [1.0, 1.0, -1.0]],
    [[-1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]], [[1.0, 1.0, 1.0], [1.0, 1.0, 1.0]],
    [[-1.0, 0.0, -1.0], [-1.0, -1.0, -1.0]], [[1.0, 0.0, -1.0], [1.0, -1.0, -1.0]],
    [[1.0, 0.0, 1.0], [1.0, -1.0, 1.0]], [[-1.0, 0.0, 1.0], [-1.0, -1.0, 1.0]],
];
#[rustfmt::skip]
const FACES: [[u16; 3]; 20] = [
    [0, 2, 3], [3, 1, 0], [4, 5, 7], [7, 6, 4], [0, 1, 9], [9, 8, 0], [8, 9, 5], [5, 4, 8], [1, 3, 10], [10, 9, 1],
    [9, 10, 7], [7, 5, 9], [3, 2, 11], [11, 10, 3], [10, 11, 6], [6, 7, 10], [2, 0, 8], [8, 11, 2], [11, 8, 4], [4, 6, 11],
];

/// `RenderEffect::Sky`
const EFFECT: u32 = 51;
/// `D3DVERTEXTEXTURESAMPLER0`
const VERTEX_PICTURE: u32 = 257;

pub(super) struct SkyDrawer {
    sky: Option<ShaderRef>,
    clouds: Option<ShaderRef>,
    /// How bright the picture is. Vertex shaders read it.
    brightness: Option<TextureRef>,
    /// The sky of both weathers, for all shaders
    shown: [Option<TextureRef>; 2],
    /// Where the sky was when its motion was drawn last
    before: Matrix,
}
impl Drop for SkyDrawer {
    /// Others may have the two textures for longer.
    fn drop(&mut self) {
        self.shown.iter().flatten().for_each(|it| it.show(None));
    }
}
impl SkyDrawer {
    pub fn new() -> Self {
        let shown = [c"$user$sky0", c"$user$sky1"].map(|name| TextureRef::make(name, false));
        let mut it = SkyDrawer { sky: None, clouds: None, brightness: None, shown, before: Matrix::IDENTITY };
        it.make_shaders();
        it
    }
    pub fn make_shaders(&mut self) {
        self.sky = ShaderRef::effect(EFFECT, c"skybox_2t");
        self.clouds = ShaderRef::make(c"clouds", c"null");
    }
    /// Of what was drawn, for the sky
    pub fn use_brightness(&mut self, on: bool) {
        self.brightness = on.then(|| TextureRef::make(c"$user$tonemap", false)).flatten();
    }
    pub fn show(&self, mix: &SkyMix) {
        for (shown, now) in self.shown.iter().zip([&mix.from.sky, &mix.to.sky]) {
            if let Some(shown) = shown {
                shown.show(now.as_ref());
            }
        }
    }
    fn pictures(&self, from: &Option<TextureRef>, to: &Option<TextureRef>) -> [ManuallyDrop<Stage>; 3] {
        let stage = |place: u32, texture: &Option<TextureRef>| Stage::lent(place, painter::address_of(texture.as_ref()));
        [stage(0, from), stage(1, to), stage(VERTEX_PICTURE, &self.brightness)]
    }

    /// `motion`: only how it moves over the picture is drawn. `sun` draws the sun.
    pub fn draw(&mut self, view: &View, mix: &SkyMix, motion: bool, sun: impl FnOnce()) {
        painter::range(Range::Far);
        let place = Matrix { c: view.eye, ..Matrix::rotate_y(view.look.sky_rotation) };
        let sky = view.look.sky_color;
        let color = packed(Vec4::new(sky.x, sky.y, sky.z, view.weight));
        let (indices, first_index) = painter::indices(60);
        let mut indices: Out<[[u16; 3]; 20]> = Out(indices.0.cast());
        let (mut corners, first) = Stream::Sky.room(12);
        // SAFETY: there is room for what was asked for.
        unsafe {
            indices.put(FACES);
            for [p, look] in BOX {
                let look = Vec3::new(look[0], look[1], look[2]);
                corners.put(SkyCorner { p: Vec3::new(p[0], p[1], p[2]), color, uv: [look; 2] });
            }
        }
        painter::indices_done(60);
        Stream::Sky.done(12);

        let shader = |element: u32| {
            if let Some(shader) = &self.sky {
                shader.set(element);
            }
        };
        let faces = || Stream::Sky.draw(Shape::Triangles, first, 12, first_index, 20);
        painter::world(&place);
        if motion {
            painter::transform(Transform::WorldBefore, &self.before);
            shader(1);
            faces();
            self.before = place;
            painter::transform(Transform::WorldBefore, &Matrix::IDENTITY);
            painter::range(Range::All);
            return;
        }
        shader(0);
        painter::pictures(&self.pictures(&mix.from.sky, &mix.to.sky));
        faces();
        painter::range(Range::All);
        // Whatever was set past the engine, the sun is drawn behind things.
        painter::state(State::DepthTest, 0);
        painter::state(State::DepthTest, 1);
        sun();
        painter::state(State::DepthTest, 0);
    }

    /// Of the two layers of clouds, which go in different directions
    fn wind() -> u32 {
        let [a, b] = [Vec3::from_hp(PI_DIV_4, 0.0), Vec3::from_hp(PI_DIV_4 + PI_DIV_8, 0.0)];
        let byte = |x: f32| i_floor((x * 0.5 + 0.5) * 255.0) as u32;
        rgba(byte(a.x), byte(a.z), byte(b.z), byte(b.x))
    }
    pub fn draw_clouds(&self, view: &View, mix: &SkyMix) {
        let color = view.look.clouds_color;
        if is_zero(color.w, EPS_L) {
            return;
        }
        let (all_corners, all_indices) = (sky_dome::corners(), sky_dome::indices());
        let (corner_count, index_count) = (all_corners.len() as u32, all_indices.len() as u32);
        painter::range(Range::Far);
        let (mut indices, first_index) = painter::indices(index_count);
        // SAFETY: there is room for what was asked for.
        all_indices.iter().for_each(|&i| unsafe { indices.put(i) });
        painter::indices_done(index_count);

        let (wind, color) = (Self::wind(), packed(color));
        let (mut corners, first) = Stream::Clouds.room(corner_count);
        for &[x, y, z] in all_corners {
            // SAFETY: as above
            unsafe { corners.put(CloudCorner { p: Vec3::new(x, y, z), wind, color }) };
        }
        Stream::Clouds.done(corner_count);

        let flat = Matrix::rotate_y(view.look.sky_rotation).mul_43(&Matrix::scale(Vec3::new(10.0, 0.4, 10.0)));
        painter::world(&Matrix { c: view.eye, ..flat });
        if let Some(shader) = &self.clouds {
            shader.set(0);
        }
        painter::pictures(&self.pictures(&mix.from.clouds, &mix.to.clouds));
        Stream::Clouds.draw(Shape::Triangles, first, corner_count, first_index, index_count / 3);
        painter::range(Range::All);
    }
}

/// `v_clouds`
#[repr(C)]
struct CloudCorner {
    p: Vec3,
    wind: u32,
    color: u32,
}
const _: () = assert!(size_of::<CloudCorner>() == 20);

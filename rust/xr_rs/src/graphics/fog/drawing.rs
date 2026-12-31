//! Fog as it is seen: a ray through the volume for each pixel of a small picture, and at edges for each of the screen. Ported
//! from `dx103DFluidRenderer.cpp`.

use super::host::{Host, Mesh, Now, Picture, Shader, Texture};
use super::numbers::{bounds, light, picture_size, spline};
use super::volume::{Volume, BLACK};
use crate::gpu::dx11::card::{Card, Owned};
use crate::gpu::dx11::card_pictures::{xr_rs_card_picture, Kind};
use crate::gpu::dx11::objects::{Contents, Texture1dDesc};
use crate::graphics::blenders::effects::Effect;
use crate::math::half::to_half;
use crate::math::{Matrix, Vec3, Vec4};

/// `D3DFMT_A32B32G32R32F` and `D3DFMT_R32F`
const FOUR: u32 = 116;
const ONE: u32 = 114;

/// Elements of the shaders
mod element {
    /// Of `rays`
    pub const BACK: u32 = 0;
    pub const FRONT: u32 = 1;
    pub const SMALLER: u32 = 2;
    /// Of `draw`. Fire is the next but one.
    pub const EDGES: u32 = 0;
    pub const FOG: u32 = 1;
    pub const COPY: u32 = 2;
}

/// Where the rays begin and how long they are, for each pixel of the screen
struct Pictures {
    rays: Picture,
    size: [u32; 2],
    small_rays: Picture,
    fog: Picture,
    edges: Picture,
}

/// A small picture that never changes, under its name
struct Fixed {
    _texture: Texture,
}
impl Fixed {
    fn new(host: &'static Host, card: &Card, name: &core::ffi::CStr, make: impl FnOnce(&Card, *mut crate::gpu::dx11::context::Object) -> i32) -> Option<Self> {
        let picture = Owned::make(|to| make(card, to))?;
        // Safe: it is a picture of this device.
        let view = Owned::make(|to| unsafe { card.device.CreateShaderResourceView(picture.0, core::ptr::null(), to) })?;
        let texture = Texture::new(host, name);
        texture.show(&picture, &view);
        Some(Self { _texture: texture })
    }
}

pub struct Drawing {
    /// Of the grid's longest side
    largest: f32,
    /// From the cells, 0 to 1, to the box of 1 around 0
    grid: Matrix,
    rays: Shader,
    draw: Shader,
    cube: Mesh,
    screen: Mesh,
    _noise: Fixed,
    _spline: Fixed,
    pictures: Option<Pictures>,
}
impl Drawing {
    /// None if there is no memory for it
    pub fn new(host: &'static Host, card: &Card, cells: [u32; 3]) -> Option<Self> {
        let [w, h, d] = cells.map(|n| n as f32);
        let largest = w.max(h).max(d);
        let scale = Vec3::new(w / largest, h / largest, d / largest);
        let grid = Matrix { c: scale.mul(-0.5), ..Matrix::scale(scale) };

        let corner = |i: u32| Vec3::new((i >> 2) as f32, (i >> 1 & 1) as f32, (i & 1) as f32);
        #[rustfmt::skip]
        let sides = [
            0, 4, 1, 1, 4, 5,
            0, 1, 2, 2, 1, 3,
            4, 6, 5, 6, 7, 5,
            2, 3, 6, 3, 7, 6,
            1, 5, 3, 3, 5, 7,
            0, 2, 4, 2, 6, 4,
        ];
        let screen = [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].map(|(x, y)| Vec3::new(x, y, 0.0));
        Some(Self {
            largest,
            grid,
            rays: Shader::new(host, Effect::FogBack),
            draw: Shader::new(host, Effect::FogDraw),
            cube: Mesh::solid(host, &core::array::from_fn::<_, 8, _>(|i| corner(i as u32)), &sides),
            screen: Mesh::strip(host, &screen),
            _noise: Fixed::new(host, card, c"$user$NVjitterTex", |card, to| make_noise(host, card, to))?,
            _spline: Fixed::new(host, card, c"$user$NVHHGGTex", |card, to| make_spline(card, to))?,
            pictures: None,
        })
    }
    /// `SetScreenSize`
    pub fn set_screen(&mut self, host: &Host, screen: [u32; 2]) {
        self.pictures = None; // so that the names are free
        let size = picture_size(screen, self.largest);
        self.pictures = Some(Pictures {
            rays: Picture::new(host, c"$user$rayDataTex", screen, FOUR),
            size,
            small_rays: Picture::new(host, c"$user$rayDataTexSmall", size, FOUR),
            fog: Picture::new(host, c"$user$rayCastTex", size, FOUR),
            edges: Picture::new(host, c"$user$edgeTex", size, ONE),
        });
    }

    /// `dx103DFluidRenderer::Draw`
    pub fn draw(&self, host: &Host, now: &Now, volume: &Volume) {
        let Some(to) = &self.pictures else { return };
        let place = &volume.place;
        host.no_depth();
        let light = light(now.sky.mul(volume.settings.hemi).add(now.ambient), place, host.lamps(bounds(place)));
        let eye = Eye::new(now, &self.grid, place);
        let kind = if volume.settings.is_fire { 2 } else { 0 };
        let cube = || self.cube.draw(host);
        let screen = || self.screen.draw(host);

        // The first shader sets all of the numbers below for the others.
        self.rays.set(host, element::BACK);
        // Rays: how far the back of the box is, then where they come in and what is left
        now.card.clear(to.rays.target, &BLACK);
        to.rays.draw_into(host, now);
        self.rays.set(host, element::BACK);
        eye.set(host, now, place, now.screen);
        cube();
        to.rays.draw_into(host, now);
        self.rays.set(host, element::FRONT);
        eye.set(host, now, place, now.screen);
        cube();

        to.small_rays.draw_into(host, now);
        self.rays.set(host, element::SMALLER);
        eye.set(host, now, place, to.size);
        screen();
        to.edges.draw_into(host, now);
        self.draw.set(host, element::EDGES);
        eye.set(host, now, place, to.size);
        screen();

        now.card.clear(to.fog.target, &BLACK);
        to.fog.draw_into(host, now);
        host.whole_view();
        self.draw.set(host, element::FOG + kind);
        eye.set(host, now, place, to.size);
        screen();

        // Into the scene. At edges the rays are followed again, for each pixel.
        host.into_scene(now);
        self.draw.set(host, element::COPY + kind);
        host.whole_view();
        eye.set(host, now, place, now.screen);
        host.set_vector(c"DiffuseLight", &Vec4::new(light.x, light.y, light.z, 1.0));
        screen();
    }
}

/// `PrepareCBuffer`: the volume as the camera sees it
struct Eye {
    /// How long a side of the volume is
    scale: f32,
    to_screen: Matrix,
    from_screen: Matrix,
    /// The camera in cells, 0 to 1
    at: Vec4,
}
impl Eye {
    fn new(now: &Now, grid: &Matrix, place: &Matrix) -> Self {
        let seen = now.view.mul(place);
        let scale = (seen.i.x * seen.i.x + seen.i.y * seen.i.y + seen.i.z * seen.i.z).sqrt();
        let seen = seen.mul(grid);
        let to_screen = now.projection.mul(&seen);
        let from_screen = to_screen.invert_all().unwrap_or(Matrix::IDENTITY);
        let m = seen.invert_all().unwrap_or(Matrix::IDENTITY).rows();
        // `D3DXVec3Transform` of 0
        let at = |k: usize| 0.0 * m[0][k] + 0.0 * m[1][k] + 0.0 * m[2][k] + m[3][k];
        Self { scale, to_screen, from_screen, at: Vec4::new(at(0), at(1), at(2), at(3)) }
    }
    /// For a shader that draws a picture of this size
    fn set(&self, host: &Host, now: &Now, place: &Matrix, size: [u32; 2]) {
        host.set_number(c"RTWidth", size[0] as f32);
        host.set_number(c"RTHeight", size[1] as f32);
        host.set_world(place);
        host.set_number(c"ZNear", now.near);
        host.set_number(c"ZFar", now.far);
        host.set_number(c"gridScaleFactor", self.scale);
        host.set_matrix(c"WorldViewProjection", &self.to_screen);
        host.set_matrix(c"InvWorldViewProjection", &self.from_screen);
        host.set_vector(c"eyeOnGrid", &self.at);
    }
}

/// `CreateJitterTexture`: one byte a pixel, so that the steps along the rays are not seen
fn make_noise(host: &Host, card: &Card, to: *mut crate::gpu::dx11::context::Object) -> i32 {
    const SIDE: u32 = 256;
    let data: Vec<u8> = (0..SIDE * SIDE).map(|_| (host.chance() * 256.0) as i32 as u8).collect();
    // Safe: there is a byte for each pixel, and `to` is a place for one object.
    unsafe { xr_rs_card_picture(card.device, Kind::SmokeNoise, SIDE, SIDE, data.as_ptr(), &mut *to, None) }
}
/// `CreateHHGGTexture`
fn make_spline(card: &Card, to: *mut crate::gpu::dx11::context::Object) -> i32 {
    const SAMPLES: usize = 16;
    const HALVES: u32 = 10;
    const FOR_SHADERS: u32 = 8;
    let mut numbers = [[0.0; 4]; SAMPLES];
    spline(&mut numbers);
    let halves = numbers.map(|row: [f32; 4]| row.map(to_half));
    let desc = Texture1dDesc { width: SAMPLES as u32, mips: 1, slices: 1, format: HALVES, bind: FOR_SHADERS, ..Default::default() };
    let data = Contents { data: halves.as_ptr().cast(), row: size_of_val(&halves) as u32, slice: 0 };
    // Safe: the numbers are there until it is made.
    unsafe { card.device.CreateTexture1D(&desc, &data, to) }
}

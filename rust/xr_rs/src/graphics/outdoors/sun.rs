//! The sun, its reflections in the lens and the light around it

use super::{flat, section, Flat, Frame, Game, View};
use crate::configs::Config;
use crate::graphics::painter::{self, ShaderRef, Stream};
use crate::math::{Color, Matrix, EPS_L};
use crate::stop::if_thrown;
use crate::area::RayCache;
use crate::sun_flare::{self, State};
use crate::weather_config::read_flare;
use core::ffi::{c_char, CStr};
use std::ffi::CString;

struct Picture {
    radius: f32,
    opacity: f32,
    shader: Option<ShaderRef>,
}
impl Picture {
    /// Without a texture there is nothing to see.
    /// # Safety
    /// Texts
    unsafe fn new(radius: f32, opacity: f32, shader: *const c_char, texture: &CStr) -> Self {
        let shader = if texture.is_empty() { None } else { ShaderRef::make(CStr::from_ptr(shader), texture) };
        Picture { radius, opacity, shader }
    }
}
/// `CLensFlareDescriptor`: how the sun looks in one kind of weather
struct Kind {
    name: CString,
    /// The sun itself, and whether it is white
    source: Option<(Picture, bool)>,
    /// The light around it
    gradient: Option<Picture>,
    /// Its reflections, and where they are: 0 the middle of the picture, 1 the sun
    flares: Vec<(Picture, f32)>,
    speeds: [f32; 2],
}
impl Kind {
    fn read(config: &Config, name: &CStr) -> Kind {
        let lines = config.lines();
        let f = read_flare(&section(&lines, name));
        // SAFETY: the texts are those of the config.
        unsafe {
            let picture = |radius, opacity, shader, texture| Picture::new(radius, opacity, shader, CStr::from_ptr(texture));
            let gradient = (f.gradient != 0).then(|| picture(f.gradient_radius, f.gradient_opacity, f.gradient_shader, f.gradient_texture));
            let source = (f.sun != 0).then(|| (picture(f.sun_radius, 0.0, f.sun_shader, f.sun_texture), f.sun_ignore_color != 0));
            let flares = (0..f.count).map(|i| {
                let ([radius, opacity, position], texture) = f.part(i);
                (Picture::new(radius, opacity, f.flare_shader, &CString::new(texture).unwrap_or_default()), position)
            });
            Kind { name: name.to_owned(), source, gradient, flares: flares.collect(), speeds: [f.up_speed, f.down_speed] }
        }
    }
}

/// What is drawn of a sun
#[derive(Clone, Copy)]
pub(super) struct Parts {
    sun: bool,
    others: bool,
}
impl Parts {
    pub const SUN: Parts = Parts { sun: true, others: false };
    pub const FLARES_AND_LIGHT: Parts = Parts { sun: false, others: true };
}

/// `MAX_Flares`. All of them together are at most so many.
const MOST: u32 = 24;

/// `CLensFlare`
pub(super) struct Suns {
    config: Config,
    /// `State::current.id` is the place in here, from 1
    kinds: Vec<Kind>,
    now: State,
    /// What hid the sun last
    cache: [RayCache; 5],
    frame: Option<u32>,
}
impl Suns {
    pub fn new(game: &Game) -> Self {
        Suns { config: game.config(c"environment\\suns.ltx"), kinds: Vec::new(), now: State::new(), cache: [RayCache::NONE; 5], frame: None }
    }
    pub fn forget(&mut self) {
        self.now.forget();
    }
    /// Its place in `kinds`, from 1. 0 for no name
    pub fn kind(&mut self, name: &CStr) -> usize {
        if name.is_empty() {
            return 0;
        }
        if let Some(there) = self.kinds.iter().position(|k| *k.name == *name) {
            return there + 1;
        }
        self.kinds.push(Kind::read(&self.config, name));
        self.kinds.len()
    }
    /// # Safety
    /// The frame has all it says.
    pub unsafe fn frame(&mut self, f: &Frame) {
        if self.frame.replace(f.number) == Some(f.number) {
            return;
        }
        let id = self.kind(CStr::from_ptr(f.sun));
        let wanted = id.checked_sub(1).map_or(sun_flare::Flare::default(), |i| {
            let kind = &self.kinds[i];
            sun_flare::Flare {
                id,
                up_speed: kind.speeds[0],
                down_speed: kind.speeds[1],
                gradient: kind.gradient.is_some() as i32,
                gradient_opacity: kind.gradient.as_ref().map_or(0.0, |g| g.opacity),
            }
        });
        let look = &*f.look;
        let view = sun_flare::View {
            full_transform: f.full_transform,
            pos: f.eye,
            right: f.right,
            top: f.top,
            dir: f.dir,
            sun_dir: look.sun_dir,
            sun_color: look.sun_color,
            far_plane: look.far_plane,
            dt: f.dt,
            time_factor: f.time_factor,
            paused: f.paused as i32,
            wanted,
        };
        let cache = &raw mut self.cache;
        self.now.frame(&view, |i| (*cache)[i], |i, dir| {
            let light = (f.game.sun_ray)(f.ctx, &dir, &mut (*cache)[i]);
            if_thrown(light < 0.0);
            light
        });
    }

    fn around(&self, distance: f32, radius: f32, color: Color) -> Flat {
        let size = radius * distance;
        flat(self.now.light, self.now.x.mul(size), self.now.y.mul(size), color.to_u32())
    }
    pub fn draw(&self, view: &View, parts: Parts) {
        let s = &self.now;
        let Some(kind) = s.current.id.checked_sub(1).filter(|_| s.visible != 0).map(|i| &self.kinds[i]) else { return };
        let source = kind.source.as_ref().filter(|_| parts.sun);
        let seen = parts.others && s.blend >= EPS_L;
        let flares = if seen { &kind.flares[..] } else { &[] };
        let gradient = kind.gradient.as_ref().filter(|_| seen && s.gradient >= EPS_L);
        let count = source.is_some() as u32 + flares.len() as u32 + gradient.is_some() as u32;
        let distance = view.look.far_plane * 0.75;

        let (mut corners, first) = Stream::WorldQuads.room(MOST.max(count) * 4);
        let mut shaders = Vec::with_capacity(count as usize);
        let mut put = |shader, picture: Flat| {
            // SAFETY: there is room for `count`, and no more are put.
            unsafe { corners.put(picture) };
            shaders.push(shader);
        };
        if let Some((picture, white)) = source {
            let mut color = if *white { Color::new(1.0, 1.0, 1.0, 1.0) } else { s.color };
            color.a *= s.state_blend;
            put(&picture.shader, self.around(distance, picture.radius, color));
        }
        let x = s.axis.normalize();
        let y = x.cross(s.dir);
        for (picture, position) in flares {
            let size = picture.radius * distance;
            let color = s.color.mul_rgba(picture.opacity * s.blend * s.state_blend);
            put(&picture.shader, flat(s.axis.mul(*position).add(s.center), x.mul(size), y.mul(size), color.to_u32()));
        }
        if let Some(picture) = gradient {
            put(&picture.shader, self.around(distance, picture.radius * s.gradient, s.color.mul_rgba(s.gradient * s.state_blend)));
        }
        Stream::WorldQuads.done(count * 4);

        painter::world(&Matrix::IDENTITY);
        for (i, shader) in shaders.into_iter().enumerate() {
            if let Some(shader) = shader {
                shader.set(0);
                Stream::WorldQuads.quads(first + i as u32 * 4, 1);
            }
        }
    }
}

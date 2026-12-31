//! Drops and splashes, and how the rain sounds

use super::{put, Corner, Flat, Frame, Game, Sound, View};
use crate::frustum::Frustum;
use crate::graphics::backend::State;
use crate::graphics::detail_model::Small;
use crate::graphics::painter::{self, ShaderRef, Shape, Stream};
use crate::graphics::passes::canvas::CULL_CCW;
use crate::graphics::settings::{ps_ssfx_rain_1, ps_ssfx_rain_2, ps_ssfx_rain_3, ps_ssfx_rain_drops_setup, r_rain_exp, r_rain_k};
use crate::math::scalar::{clamp, i_floor, pow};
use crate::math::{color, Matrix, Vec2, Vec3, Vec4, EPS_L};
use crate::rain::{follow, openness, strength, wanted, Drop, Fall, Splash, Splashes};
use crate::stop::if_thrown;
use crate::weather::Curve;
use core::cell::RefCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `max_desired_items`, and the size of a drop and of the area with drops, without Screen Space Shaders
const MOST_DROPS: i32 = 2500;
const DROP_LENGTH: f32 = 5.0;
const DROP_WIDTH: f32 = 0.30;
const RADIUS: f32 = 12.5;
/// `max_particles`: as many splashes there are at most
const MOST_SPLASHES: usize = 1000;
/// `particles_time`: seconds in which a splash shrinks to nothing
const SPLASH_TIME: f32 = 0.3;
/// `particles_cache`: that many are drawn at once.
const SPLASHES_AT_ONCE: u32 = 400;
const LOOK: &core::ffi::CStr = c"ssfx_rain_setup";

/// `CEffect_Rain`
pub(super) struct Rain {
    pub falling: Falling,
    pub sound: Heard,
}
impl Rain {
    pub fn new(game: &'static Game, sss: bool) -> Self {
        let splash = game.model(c"dm\\rain.dm");
        let drop_shader = ShaderRef::make(c"effects\\rain", c"fx\\fx_rain");
        let splash_shader = if sss { ShaderRef::make(c"effects\\rain_splash", c"fx\\fx_rain") } else { None };
        let sound = Heard::new(game);
        let gust = Curve::new(painter::random().rand_i_range(0, 0xFFFF), 2, 0.66666);
        let all = Mutex::new(Things { drops: Vec::new(), splashes: Splashes::new(MOST_SPLASHES), gust: RefCell::new(gust) });
        Rain { falling: Falling { splash, drop_shader, splash_shader, shown: 0.into(), all }, sound }
    }
}

// ---- drops and splashes ----------------------------------------------------------------------

pub(super) struct Falling {
    splash: Small,
    drop_shader: Option<ShaderRef>,
    /// Of Screen Space Shaders, if they have their own rain
    splash_shader: Option<ShaderRef>,
    /// How many drops there should be
    shown: AtomicU32,
    all: Mutex<Things>,
}
struct Things {
    drops: Vec<Drop>,
    splashes: Splashes,
    /// How the wind changes
    gust: RefCell<Curve>,
}
impl Falling {
    fn all(&self) -> MutexGuard<'_, Things> {
        // Also after the game threw out of it
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// `UpdateItems`
    /// # Safety
    /// The frame has all it says.
    pub unsafe fn frame(&self, f: &Frame) {
        let mut all = self.all();
        let Things { drops, splashes, gust } = &mut *all;
        let look = &*f.look;
        if look.rain_density < EPS_L {
            drops.clear();
            self.shown.store(0, Relaxed);
            return;
        }
        let (speed, most, radius) = if f.sss_rain {
            let [count, radius, ..] = ps_ssfx_rain_drops_setup.get();
            (ps_ssfx_rain_1.get()[2], count as i32, radius)
        } else {
            (1.0, MOST_DROPS, RADIUS)
        };
        let count = wanted(look.rain_density, r_rain_exp.get(), r_rain_k.get(), most) as usize;
        let old = drops.len().min(count);
        drops.resize(count, Drop::default());
        let fall = Fall {
            eye: f.eye,
            look: f.dir,
            time: f.time,
            time_delta: f.time_delta,
            dt: f.dt,
            clock: f.clock,
            wind_velocity: look.wind_velocity,
            wind_direction: look.wind_direction,
            radius,
            speed,
            bounds: self.splash.sphere,
            splashes,
            random: painter::random(),
            shown: &self.shown,
            gust,
            rays: &f.game.rays,
            together: f.level,
            ctx: f.ctx,
        };
        fall.update(drops, old);
    }

    /// `CEffect_Rain::Render`
    pub fn draw(&self, view: &View) {
        let all = self.all();
        let density = view.look.rain_density;
        if density < EPS_L {
            return;
        }
        let (length, width, most) = if view.sss_rain {
            let [length, width, ..] = ps_ssfx_rain_1.get();
            (length, width, ps_ssfx_rain_drops_setup.get()[0] as i32)
        } else {
            (DROP_LENGTH, DROP_WIDTH, MOST_DROPS)
        };
        let strength = pow(density, r_rain_exp.get());
        let shown = i_floor(0.01 * (1.0 + strength * r_rain_k.get()) * most as f32) as u32;
        let count = shown.min(all.drops.len() as u32);
        if count == 0 {
            return;
        }
        let before = self.shown.load(Relaxed);
        if before < shown {
            self.shown.fetch_add(shown - before, Relaxed);
        }
        let clearness = strength / 2.0 + 0.5;
        let Vec3 { x, y, z } = view.look.rain_color;
        let color = color::rgba_f(x, y, z, clearness);
        self.draw_drops(&all.drops, count, &Drops { eye: view.eye, length: -length * clearness, width, color }, view.seen);
        if !all.splashes.is_empty() {
            self.draw_splashes(&all.splashes, color, view);
        }
    }

    fn draw_drops(&self, drops: &[Drop], most: u32, look: &Drops, seen: &Frustum) {
        let (mut corners, first) = Stream::WorldQuads.room(most * 4);
        let mut count = 0;
        for drop in drops.iter().filter_map(|d| look.corners(d, seen)).take(most as usize) {
            // SAFETY: there is room for `most`.
            unsafe { corners.put(drop) };
            count += 1;
        }
        Stream::WorldQuads.done(count * 4);
        if count == 0 {
            return;
        }
        painter::world(&Matrix::IDENTITY);
        if let Some(shader) = &self.drop_shader {
            shader.set(0);
        }
        Stream::WorldQuads.quads(first, count);
        painter::state(State::Cull, CULL_CCW);
        // After the drawing: the next picture has it.
        painter::number(LOOK, &four(ps_ssfx_rain_2.get()));
    }

    fn draw_splashes(&self, all: &Splashes, color: u32, view: &View) {
        let model = &self.splash;
        match self.splash_shader.as_ref().filter(|_| view.sss_rain) {
            Some(shader) => shader.set(0),
            None => model.shader(0),
        }
        painter::number(LOOK, &four(ps_ssfx_rain_3.get()));
        let (vertex_count, index_count) = (model.vertices().len() as u32, model.indices().len() as u32);
        let room = || (Stream::Models.room(SPLASHES_AT_ONCE * vertex_count), painter::indices(SPLASHES_AT_ONCE * index_count));
        let finish = |count: u32, first: u32, first_index: u32| {
            let (vertices, indices) = (count * vertex_count, count * index_count);
            Stream::Models.done(vertices);
            painter::indices_done(indices);
            if count != 0 {
                Stream::Models.draw(Shape::Triangles, first, vertices, first_index, indices / 3);
            }
        };
        let ((mut vertices, mut first), (mut indices, mut first_index)) = room();
        let mut count = 0;
        all.retain(|splash| {
            splash.time -= view.step;
            if splash.time < 0.0 {
                return false;
            }
            let Some(place) = splash_place(splash, view.seen) else { return true };
            // SAFETY: there is room for as many as are put before the buffers are drawn.
            unsafe { put(model, &place, color, None, count * vertex_count, &mut vertices, &mut indices) };
            count += 1;
            if count == SPLASHES_AT_ONCE {
                finish(count, first, first_index);
                ((vertices, first), (indices, first_index)) = room();
                count = 0;
            }
            true
        });
        finish(count, first, first_index);
    }
}

fn four([x, y, z, w]: [f32; 4]) -> Vec4 {
    Vec4::new(x, y, z, w)
}

/// How a drop is drawn
struct Drops {
    eye: Vec3,
    /// Against its way
    length: f32,
    width: f32,
    color: u32,
}
impl Drops {
    /// Unless it is out of sight
    fn corners(&self, drop: &Drop, view: &Frustum) -> Option<Flat> {
        const UV: [[[f32; 2]; 4]; 2] = [[[0.0, 1.0], [0.0, 0.0], [1.0, 1.0], [1.0, 0.0]], [[1.0, 0.0], [1.0, 1.0], [0.0, 0.0], [0.0, 1.0]]];
        let head = drop.at;
        let trail = head.mad(drop.dir, self.length);
        let line = head.sub(trail);
        let half = line.mul(0.5);
        let center = half.add(trail);
        if !view.test_sphere_dirty(center, half.magnitude()) {
            return None;
        }
        let side = center.sub(self.eye).normalize().cross(line.normalize());
        let uv = UV[(drop.uv_set != 0) as usize];
        let at = |p: Vec3, w: f32, i: usize| Corner { p: p.mad(side, w), color: self.color, uv: Vec2::new(uv[i][0], uv[i][1]) };
        Some([at(trail, -self.width, 0), at(trail, self.width, 1), at(head, -self.width, 2), at(head, self.width, 3)])
    }
}

/// Where a splash is drawn, or nothing if it is not in view. Its time is not over.
fn splash_place(splash: &Splash, view: &Frustum) -> Option<Matrix> {
    if !view.test_sphere_dirty(splash.bounds.p, splash.bounds.r) {
        return None;
    }
    let scale = splash.time / SPLASH_TIME;
    Some(splash.xform.mul_43(&Matrix::scale(Vec3::splat(scale))))
}

// ---- its sound -------------------------------------------------------------------------------

pub(super) struct Heard {
    game: &'static Game,
    sound: Sound,
    /// It rains enough to be heard
    on: bool,
    volume: f32,
    /// As scripts want it, since it began. 1: as it is
    share: f32,
    /// How open the sky is above the player, and the same as the sound follows it
    open: f32,
    follows: f32,
}
impl Heard {
    fn new(game: &'static Game) -> Self {
        let sound = game.sound(c"ambient\\rain", false);
        Heard { game, sound, on: false, volume: 0.0, share: 1.0, open: 0.0, follows: 0.0 }
    }
    /// The openness of the sky, and the volume
    pub fn now(&self) -> (f32, f32) {
        (self.open, self.volume)
    }
    pub fn stop(&mut self) {
        if core::mem::take(&mut self.on) {
            // SAFETY: it is its own.
            unsafe { (self.game.rain_ends)(self.sound) };
        }
        self.volume = 0.0;
    }
    /// `CEffect_Rain::OnFrame`
    /// # Safety
    /// The frame has all it says.
    pub unsafe fn frame(&mut self, f: &Frame) {
        let look = &*f.look;
        if let Some(light) = f.light.as_ref() {
            self.open = openness(light);
            self.follows = follow(self.follows, self.open, f.dt);
        }
        let strength = strength(look.rain_density, look.wind_velocity);
        let heard = !(strength < EPS_L);
        if !heard {
            if self.on {
                self.stop();
            }
            return;
        }
        if !self.on {
            self.on = true;
            let share = (self.game.rain_begins)(f.ctx, self.sound);
            if_thrown(share.is_nan());
            self.share = share;
        }
        if (self.game.rain_playing)(self.sound) {
            self.volume = clamp(strength * self.follows, 0.1, 1.0);
            (self.game.rain_volume)(self.sound, self.volume * self.share);
        }
    }
}
impl core::ops::Drop for Heard {
    fn drop(&mut self) {
        // SAFETY: it is its own, and gone now.
        unsafe { (self.game.sound_delete)(core::mem::replace(&mut self.sound, null_mut())) };
    }
}

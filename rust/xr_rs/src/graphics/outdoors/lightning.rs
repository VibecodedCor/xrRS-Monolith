//! Lightning: a model of the bolt, and the light around its top and its middle. It lights up the sky.

use super::{flat, put, section, Flat, Frame, Game, Sound, View};
use crate::configs::Config;
use crate::graphics::backend::State;
use crate::graphics::detail_model::Small;
use crate::graphics::painter::{self, ShaderRef, Shape, Stream};
use crate::graphics::passes::canvas::{CULL_CCW, LESS_EQUAL};
use crate::light_anim::{self, Animation};
use crate::math::color::rgba;
use crate::math::scalar::i_floor;
use crate::math::{Matrix, Vec2, Vec3};
use crate::stop::if_thrown;
use crate::thunderbolt::{Colors, Lightning, Settings, Wanted};
use crate::weather::Look;
use crate::weather_config::{read_glow, read_storm, Section};
use core::ffi::CStr;
use std::ffi::CString;

/// `SThunderboltDesc::SFlare`: light around a part of the bolt
struct Glow {
    opacity: f32,
    radius: Vec2,
    shader: Option<ShaderRef>,
}
impl Glow {
    fn read(from: &Section, center: bool) -> Glow {
        let g = read_glow(from, center);
        // SAFETY: the texts are those of the config.
        let (shader, texture) = unsafe { (CStr::from_ptr(g.shader), CStr::from_ptr(g.texture)) };
        Glow { opacity: g.opacity, radius: g.radius, shader: if texture.is_empty() { None } else { ShaderRef::make(shader, texture) } }
    }
}
/// `SThunderboltDesc`: how a bolt looks and sounds
struct Bolt {
    game: &'static Game,
    /// None for one that is only light
    model: Option<Small>,
    /// An empty one if it has no name
    sound: Sound,
    /// Around its top, and around its middle
    top: Glow,
    middle: Glow,
    color: *const Animation,
}
impl Bolt {
    fn read(game: &'static Game, from: &Section) -> Bolt {
        let (top, middle) = (Glow::read(from, false), Glow::read(from, true));
        let text = |key| from.ask_text(key, true).unwrap_or_default();
        // SAFETY: texts, and the animations stay longer than the weather.
        unsafe {
            let color = light_anim::xr_rs_lanims_find(text(c"color_anim").as_ptr());
            if let Some(color) = color.as_ref() {
                // A second long
                light_anim::xr_rs_lanim_set_rate(color, Some(&(light_anim::xr_rs_lanim_frames(color) as f32)));
            }
            let model = from.ask_text(c"lightning_model", false).filter(|name| !name.is_empty()).map(|name| game.model(name));
            Bolt { game, model, sound: game.sound(text(c"sound"), false), top, middle, color }
        }
    }
}
impl Drop for Bolt {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { (self.game.sound_delete)(self.sound) };
    }
}

/// `CEffect_Thunderbolt`
pub(super) struct Storm {
    game: &'static Game,
    settings: crate::weather_config::Storm,
    /// Which bolts a weather has, and what they are like
    collections: Config,
    bolts: Config,
    kinds: Vec<(CString, Vec<Bolt>)>,
    now: Lightning,
    /// The bolt that is seen, in `kinds`
    current: (usize, usize),
    /// What a script wants to see as soon as there is no other bolt, and of which kind
    wanted: Option<(usize, Wanted)>,
}
impl Storm {
    pub fn new(game: &'static Game) -> Self {
        let settings = game.config(c"environment\\environment.ltx");
        Storm {
            game,
            settings: read_storm(&section(&settings.lines(), c"environment")),
            collections: game.config(c"environment\\thunderbolt_collections.ltx"),
            bolts: game.config(c"environment\\thunderbolts.ltx"),
            kinds: Vec::new(),
            now: Lightning::new(),
            current: (0, 0),
            wanted: None,
        }
    }
    /// `RequestBolt`: false if there is no such collection, or another bolt is wanted already
    pub fn want(&mut self, name: &CStr, wanted: &Wanted) -> bool {
        if self.wanted.is_some() {
            return false;
        }
        let is_there = self.collections.section(name.to_bytes()).is_some_and(|all| {
            !all.lines().is_empty() && all.lines().iter().all(|line| self.bolts.section(line.first.text()).is_some())
        });
        if !is_there {
            crate::configs::log(format!("! [weather.thunderbolt] [{}] is not a valid thunderbolt collection", name.to_string_lossy()).as_bytes());
            return false;
        }
        self.wanted = self.kind(name).map(|kind| (kind, *wanted));
        self.wanted.is_some()
    }
    /// The number of a collection, or nothing without a name
    pub fn kind(&mut self, name: &CStr) -> Option<usize> {
        if name.is_empty() {
            return None;
        }
        if let Some(there) = self.kinds.iter().position(|(n, _)| **n == *name) {
            return Some(there);
        }
        let Some(collection) = self.collections.section(name.to_bytes()) else {
            // The game stops: it is not there.
            section(&self.collections.lines(), name).ask_text(c"", true);
            return None;
        };
        let lines = self.bolts.lines();
        let bolts = collection.lines().iter().map(|line| {
            let name = CString::new(line.first.text()).unwrap_or_default();
            Bolt::read(self.game, &section(&lines, &name))
        });
        let bolts = bolts.collect();
        self.kinds.push((name.to_owned(), bolts));
        Some(self.kinds.len() - 1)
    }

    /// # Safety
    /// The frame has all it says.
    pub unsafe fn frame(&mut self, f: &Frame) {
        let look = &mut *f.look;
        let colors = |look: &Look| Colors { sky: look.sky_color, sun: look.sun_color, fog: look.fog_color, sun_dir: look.sun_dir };
        let set = |look: &mut Look, c: Colors| (look.sky_color, look.sun_color, look.fog_color, look.sun_dir) = (c.sky, c.sun, c.fog, c.sun_dir);
        let mut now = colors(look);
        if self.now.begin(f.paused, &mut now) {
            set(look, now);
        }
        let name = CStr::from_ptr(f.storm);
        if self.now.timer.due(f.clock, !name.is_empty(), look.bolt_period, painter::random()) {
            if let Some(kind) = self.kind(name) {
                self.strike(f, look, kind);
            }
        }
        if self.now.timer.working == 0 {
            let Some((kind, wanted)) = self.wanted.take() else { return };
            let bolts = &self.kinds[kind].1;
            self.current = (kind, self.now.strike_at(&wanted, f.eye, self.settings.tilt, bolts.len() as u32, painter::random()) as usize);
            if wanted.is_heard {
                let far = f.eye.distance_to(wanted.point);
                if_thrown((f.game.thunder)(f.ctx, bolts[self.current.1].sound, far, 0.0, &wanted.point) < 0);
            }
        }
        let part = self.now.timer.glow(f.dt);
        let bolt = &self.kinds[self.current.0].1[self.current.1];
        let color = bolt.color.as_ref().map_or(0, |color| light_anim::xr_rs_lanim_color(color, part, 0, &mut 0));
        let s = &self.settings;
        let mut now = colors(look);
        self.now.flash(&mut now, color, [s.sky, s.sun, s.fog], true);
        set(look, now);
    }
    unsafe fn strike(&mut self, f: &Frame, look: &Look, kind: usize) {
        let s = &self.settings;
        let bolts = &self.kinds[kind].1;
        let settings = Settings {
            eye: f.eye,
            sun_dir: look.sun_dir,
            far_plane: look.far_plane,
            time: f.clock,
            period: look.bolt_period,
            duration: look.bolt_duration,
            altitude: s.altitude,
            longitude: s.longitude,
            min_dist: s.min_dist,
            tilt: s.tilt,
            second: s.second,
            kinds: bolts.len() as u32,
        };
        let new = self.now.strike(&settings, painter::random(), |start, dir, range| f.game.rays.ray(f.ctx, start, dir, range));
        self.current = (kind, new.kind as usize);
        if new.heard != 0 {
            if_thrown((f.game.thunder)(f.ctx, bolts[self.current.1].sound, new.distance, new.distance / 300.0, &new.top) < 0);
        }
    }

    pub fn draw(&self, view: &View) {
        let l = &self.now;
        if l.timer.working == 0 {
            return;
        }
        let bolt = &self.kinds[self.current.0].1[self.current.1];
        let phase = l.timer.phase;
        // There are two pictures of bolts, one above the other. In the second half of its life it flickers between them.
        let picture = if phase > 0.5 { painter::random().draw(|r| r.rand_i_max(2)) as f32 * 0.5 } else { phase * 0.5 };
        if let Some(model) = &bolt.model {
            let (vertex_count, index_count) = (model.vertices().len() as u32, model.indices().len() as u32);
            let (mut vertices, first) = Stream::Models.room(vertex_count);
            let (mut indices, first_index) = painter::indices(index_count);
            // SAFETY: there is room for one.
            unsafe { put(model, &l.xform, 0xffff_ffff, Some(Vec2::new(0.0, picture)), 0, &mut vertices, &mut indices) };
            Stream::Models.done(vertex_count);
            painter::indices_done(index_count);
            painter::world(&Matrix::IDENTITY);
            model.shader(0);
            Stream::Models.draw(Shape::Triangles, first, vertex_count, first_index, index_count / 3);
        }
        painter::state(State::Cull, CULL_CCW);

        let light = |at: Vec3, glow: &Glow| {
            let c = i_floor(glow.opacity * phase * l.glow_power * 255.0) as u32;
            flat(at, view.right.mul(glow.radius.x * l.size), view.top.mul(-glow.radius.y * l.size), rgba(c, c, c, c))
        };
        let (mut corners, first) = Stream::WorldQuads.room::<Flat>(8);
        // SAFETY: there is room for two.
        unsafe {
            corners.put(light(l.xform.c, &bolt.top));
            corners.put(light(l.center, &bolt.middle));
        }
        Stream::WorldQuads.done(8);
        for (i, glow) in [&bolt.top, &bolt.middle].into_iter().enumerate() {
            if let Some(shader) = &glow.shader {
                shader.set(0);
            }
            // The shader is that of the sun, which would be behind everything.
            painter::state(State::DepthTest, 1);
            painter::state(State::DepthFunc, LESS_EQUAL);
            Stream::WorldQuads.quads(first + i as u32 * 4, 1);
        }
    }
}

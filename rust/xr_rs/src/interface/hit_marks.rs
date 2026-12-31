//! The marks around the middle of the screen that say where a hit came from, and where a grenade lies. `CHitMarker`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::drawing::Pic;
use super::hud::{camera_heading, heading_from, heading_to, is_mark_active, mark_color};
use super::native::settings;
use super::screen::draw_with;
use crate::graphics::painter::ShaderRef;
use crate::light_anim::{xr_rs_lanim_color, xr_rs_lanim_length, xr_rs_lanims_find, Animation};
use crate::math::{Vec2, Vec3};
use crate::weather_config::Section;
use core::ffi::CStr;

struct Mark {
    picture: Pic,
    /// Since when its animation runs
    since: f32,
    heading: f32,
}
impl Mark {
    fn new(at: Vec2, size: f32, now: f32, heading: f32) -> Self {
        let mut picture = Pic { pos: at, ..Pic::default() };
        picture.set_size(Vec2::new(size, size));
        Mark { picture, since: now, heading }
    }
    unsafe fn draw(&mut self, shader: &Option<ShaderRef>, animation: &Animation, speed: f32, camera: f32, now: f32) {
        let color = xr_rs_lanim_color(animation, speed * (now - self.since), 0, &mut 0);
        self.picture.color = mark_color(self.picture.color, color);
        let heading = camera + self.heading;
        let shader = shader.as_ref().map_or(core::ptr::null_mut(), ShaderRef::address);
        draw_with(shader, |on| self.picture.draw(Some(heading), on));
    }
}

/// One that the player feels
struct Thrown {
    mark: Mark,
    /// When it has gone off, the mark fades.
    is_there: bool,
    id: u16,
}

/// Those of grenades blink twice as fast.
const GRENADE_SPEED: f32 = 2.0;
const GRENADE_SIZE: f32 = 640.0;

/// The oldest first. Only the main thread has it.
pub struct HitMarks {
    /// Of hits, and of grenades
    shaders: [Option<ShaderRef>; 2],
    /// Of all, as soon as there is one
    animation: Option<&'static Animation>,
    hits: Vec<Mark>,
    grenades: Vec<Thrown>,
}

fn animation() -> Option<&'static Animation> {
    // SAFETY: a text, and animations live as long as the engine
    unsafe { xr_rs_lanims_find(c"hud_hit_mark".as_ptr()).as_ref() }
}

impl HitMarks {
    pub fn new() -> Self {
        let lines = settings().lines();
        let section = Section::new(&lines, c"hud_hitmark");
        let shader = |line: &CStr| ShaderRef::make(c"hud\\default", section.ask_text(line, true).unwrap_or_default());
        HitMarks { shaders: [shader(c"hit_mark_texture"), shader(c"grenade_mark_texture")], animation: None, hits: Vec::new(), grenades: Vec::new() }
    }
    /// `dir`: which way the hit flew
    pub fn hit(&mut self, dir: Vec3, now: f32) {
        self.animation = animation();
        self.hits.push(Mark::new(Vec2::new(256.0, 128.0), 512.0, now, heading_from(dir)));
    }
    /// False: it has one.
    pub fn add(&mut self, id: u16, now: f32) -> bool {
        if self.grenades.iter().any(|g| g.is_there && g.id == id) {
            return false;
        }
        self.animation = animation();
        let at = Vec2::new((1024.0 - GRENADE_SIZE) * 0.5, (768.0 - GRENADE_SIZE) * 0.5);
        self.grenades.push(Thrown { mark: Mark::new(at, GRENADE_SIZE, now, 0.0), is_there: true, id });
        true
    }
    /// `look`: where a grenade is. None: it is exploding.
    pub fn see(&mut self, player: Vec3, now: f32, look: impl Fn(u16) -> Option<Vec3>) {
        for i in 0..self.grenades.len() {
            let Thrown { is_there, id, .. } = self.grenades[i];
            if !is_there {
                continue;
            }
            if let Some(at) = look(id) {
                let mark = &mut self.grenades[i].mark;
                (mark.heading, mark.since) = (heading_to(at, player), now);
            } else {
                self.lose(id);
            }
        }
    }
    /// It has exploded or leaves the game.
    pub fn lose(&mut self, id: u16) {
        self.grenades.iter_mut().filter(|g| g.id == id).for_each(|g| g.is_there = false);
    }
    /// Only the oldest of its kind goes, even if others are over.
    fn drop_old(&mut self, now: f32, length: f32) {
        let is_over = |mark: &Mark, speed: f32| !is_mark_active(now - mark.since, speed, length);
        while self.hits.first().is_some_and(|m| is_over(m, 1.0)) {
            self.hits.remove(0);
        }
        while self.grenades.first().is_some_and(|g| is_over(&g.mark, GRENADE_SPEED)) {
            self.grenades.remove(0);
        }
    }
    pub unsafe fn draw(&mut self, camera: Vec3, now: f32) {
        let Some(animation) = self.animation else { return };
        self.drop_old(now, xr_rs_lanim_length(animation));
        let camera = camera_heading(camera);
        let [of_hits, of_grenades] = &self.shaders;
        for mark in &mut self.hits {
            mark.draw(of_hits, animation, 1.0, camera, now);
        }
        for it in &mut self.grenades {
            it.mark.draw(of_grenades, animation, GRENADE_SPEED, camera, now);
        }
    }
}

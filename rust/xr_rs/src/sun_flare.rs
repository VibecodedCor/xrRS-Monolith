//! Sun flares: where the sun is on the screen, how much of it can be seen, and how flares fade when
//! the weather brings others. From `CLensFlare::OnFrame` in `src/xrEngine/xr_efflensflare.cpp`.
//! Drawing stays with the renderer.

use crate::area::RayCache;
use crate::cdb::ray_tri;
use crate::math::color::Color;
use crate::math::scalar::{clamp, similar};
use crate::math::{Matrix, Vec3, EPS, EPS_L, EPS_S};

const RAYS: usize = 5;
/// The rays go to the middle of the sun and a bit to each side.
const RAY_DELTAS: [(f32, f32); RAYS] = [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, -1.0), (0.0, 1.0)];
const RAY_LENGTH: f32 = 1000.0;
const SUN_SIZE: f32 = 0.02;
const BLEND_SPEED: f32 = 4.0;

/// `CLensFlare::LFState`
const BEGIN: i32 = 0;
const IDLE: i32 = 1;
const HIDE: i32 = 2;
const SHOW: i32 = 3;

/// `XrRsFlare`: what the frame needs of a `CLensFlareDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flare {
    /// The descriptor, 0 for none
    pub id: usize,
    pub up_speed: f32,
    pub down_speed: f32,
    pub gradient: i32,
    pub gradient_opacity: f32,
}

/// `XrRsFlareView`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub full_transform: Matrix,
    pub pos: Vec3,
    pub right: Vec3,
    pub top: Vec3,
    pub dir: Vec3,
    pub sun_dir: Vec3,
    pub sun_color: Vec3,
    pub far_plane: f32,
    /// Seconds, and how fast the game's clock runs
    pub dt: f32,
    pub time_factor: f32,
    pub paused: i32,
    /// The flare that the weather wants
    pub wanted: Flare,
}

/// `XrRsFlareState`: all that `CLensFlare` knows of the present flares. C++ only reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub current: Flare,
    /// How much of the sun can be seen
    pub blend: f32,
    pub sun_dir: Vec3,
    pub light: Vec3,
    pub x: Vec3,
    pub y: Vec3,
    pub dir: Vec3,
    pub axis: Vec3,
    pub center: Vec3,
    pub visible: i32,
    pub color: Color,
    pub gradient: f32,
    pub state: i32,
    pub state_blend: f32,
}

impl RayCache {
    pub const NONE: RayCache = RayCache { start: Vec3::ZERO, dir: Vec3::ZERO, range: 0.0, result: 0, verts: [Vec3::ZERO; 3] };
    /// Whether the ray is as good as blocked without asking the level.
    fn blocks(&self, start: Vec3, dir: Vec3) -> bool {
        let same = self.result != 0
            && start.similar(self.start, EPS_L)
            && similar(1.0, self.dir.dot(dir), EPS)
            && similar(RAY_LENGTH, self.range, EPS);
        same || ray_tri(start, dir, [&self.verts[0], &self.verts[1], &self.verts[2]], false)
            .is_some_and(|h| h.range > 0.0 && h.range < RAY_LENGTH)
    }
}

/// `blend_lerp`: towards `target`, by at most `speed * dt`.
pub fn approach(cur: f32, target: f32, speed: f32, dt: f32) -> f32 {
    let diff = target - cur;
    let size = diff.abs();
    if size < EPS_S {
        return cur;
    }
    let mut step = speed * dt;
    if step > size {
        step = size;
    }
    cur + (diff / size) * step
}

impl State {
    pub fn new() -> Self {
        let zero = Vec3::ZERO;
        State {
            current: Flare::default(),
            blend: 0.0,
            sun_dir: zero,
            light: zero,
            x: zero,
            y: zero,
            dir: zero,
            axis: zero,
            center: zero,
            visible: 0,
            color: Color::new(1.0, 1.0, 1.0, 1.0),
            gradient: 0.0,
            state: BEGIN,
            state_blend: 0.0,
        }
    }

    /// The next frame shows the flares of its weather at once, without fading the old ones out.
    pub fn forget(&mut self) {
        self.state = BEGIN;
    }

    /// The state machine: the old flares fade out before others fade in.
    fn fade(&mut self, v: &View) {
        let speed = |x: f32| x * v.dt * v.time_factor;
        let paused = v.paused != 0;
        let none = self.current.id == 0;
        match self.state {
            BEGIN => {
                self.state = SHOW;
                self.current = v.wanted;
            }
            IDLE if v.wanted.id != self.current.id => self.state = HIDE,
            SHOW => {
                self.state_blend = if none { 1.0 + EPS } else { self.state_blend + speed(self.current.up_speed) };
                if self.state_blend >= 1.0 || paused {
                    self.state_blend = 1.0;
                    self.state = IDLE;
                }
            }
            HIDE => {
                self.state_blend = if none { 0.0 - EPS } else { self.state_blend - speed(self.current.down_speed) };
                if self.state_blend <= 0.0 || paused {
                    self.state = SHOW;
                    self.current = v.wanted;
                    self.state_blend = if self.current.id == 0 { 0.0 } else { speed(self.current.up_speed) };
                }
            }
            _ => {}
        }
        self.state_blend = clamp(self.state_blend, 0.0, 1.0);
    }

    /// `OnFrame`. `ray(i, dir)` tells how much light comes through along ray `i`, if the cache does
    /// not know.
    pub fn frame(&mut self, v: &View, cache: impl Fn(usize) -> RayCache, mut ray: impl FnMut(usize, Vec3) -> f32) {
        self.sun_dir = v.sun_dir.mul(-1.0);
        self.color = Color::new(v.sun_color.x, v.sun_color.y, v.sun_color.z, 1.0);
        self.fade(v);
        self.visible = 0;
        if self.current.id == 0 || self.color.magnitude_rgb() == 0.0 {
            return;
        }

        let camera = Matrix::from_axes(v.right, v.top, v.dir, Vec3::ZERO);
        self.dir = camera.transform_dir(Vec3::new(0.0, 0.0, 1.0)).normalize();
        self.light = self.sun_dir.normalize();
        let dot = self.light.dot(self.dir);
        if dot <= 0.01 {
            return;
        }
        self.visible = 1;

        // The middle of the screen and the sun, both on a plane far away
        let distance = v.far_plane * 0.75;
        self.center = self.dir.mul(distance).add(v.pos);
        self.light = self.light.mul(distance / dot).add(v.pos);
        self.axis = self.light.sub(self.center);
        self.x = camera.transform_dir(Vec3::new(1.0, 0.0, 0.0)).normalize();
        self.y = self.x.cross(self.dir);

        let (sx, sy) = (self.x.mul(SUN_SIZE), self.y.mul(SUN_SIZE));
        let mut seen = 0.0;
        for (i, &(dx, dy)) in RAY_DELTAS.iter().enumerate() {
            let dir = self.sun_dir.add(sx.mul(dx)).add(sy.mul(dy));
            seen += if cache(i).blocks(v.pos, dir) { 0.0 } else { ray(i, dir) };
        }
        seen *= 1.0 / RAYS as f32;
        self.blend = clamp(approach(self.blend, seen, BLEND_SPEED, v.dt), 0.0, 1.0);

        if self.current.gradient != 0 {
            self.gradient = self.glare(&v.full_transform);
        }
    }

    /// `fGradientValue`: less towards the edge of the screen, and nothing well beyond it.
    fn glare(&self, full_transform: &Matrix) -> f32 {
        const FULL: f32 = 0.5;
        const NOTHING: f32 = 2.5;
        let at = full_transform.transform(self.light);
        let (x, y) = (at.x.abs(), at.y.abs());
        let k = |a: f32| if a > FULL { (NOTHING - a) / (NOTHING - FULL) } else { 1.0 };
        if x > NOTHING || y > NOTHING {
            return 0.0;
        }
        let opacity = self.state_blend * self.current.gradient_opacity;
        k(x) * k(y) * opacity * self.blend
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Flare>(), size_of::<View>(), size_of::<State>(), size_of::<RayCache>()], [24, 176, 144, 68]);
    }

    #[test]
    fn approaches() {
        assert_eq!(approach(0.0, 1.0, 4.0, 0.125), 0.5);
        assert_eq!(approach(0.75, 1.0, 4.0, 0.125), 1.0);
        assert_eq!(approach(1.0, 0.0, 4.0, 0.125), 0.5);
    }
}

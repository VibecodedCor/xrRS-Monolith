//! Lightning: when it strikes, which kind and where, and how it lights up the sky. From
//! `src/xrEngine/thunderbolt.cpp`, which keeps the kinds of bolts, their sounds and their drawing.

use crate::math::color::{get_b, get_g, get_r};
use crate::math::scalar::clamp;
use crate::math::random::Shared;
use crate::math::{Matrix, Plane, Vec3, EPS_L, PI, PI_MUL_2};

const DOWN: Vec3 = Vec3::new(0.0, -1.0, 0.0);

/// `XrRsBolt`: what a strike depends on.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    pub eye: Vec3,
    pub sun_dir: Vec3,
    pub far_plane: f32,
    /// Seconds
    pub time: f32,
    pub period: f32,
    pub duration: f32,
    /// `p_var_alt` and so on, from environment.ltx
    pub altitude: f32,
    pub longitude: f32,
    pub min_dist: f32,
    pub tilt: f32,
    pub second: f32,
    /// How many kinds there are to choose from
    pub kinds: u32,
}

/// `XrRsBoltResult`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bolt {
    pub xform: Matrix,
    /// From the player to the top of the bolt
    pub direction: Vec3,
    pub top: Vec3,
    pub center: Vec3,
    pub size: f32,
    pub distance: f32,
    pub life_time: f32,
    /// When the next one strikes
    pub next: f32,
    pub kind: u32,
    /// Whether it can be heard. A bolt that is followed by a second one at once is silent.
    pub heard: i32,
}

/// `Bolt`. `ray(start, dir, range)` returns how far away the first thing hit is.
pub fn strike(s: &Settings, r: &Shared, ray: impl FnOnce(Vec3, Vec3, f32) -> Option<f32>) -> Bolt {
    let life_time = s.duration + r.rand_f_range(-s.duration * 0.5, s.duration * 0.5);
    let kind = r.draw(|r| r.rand_i_max(s.kinds as i32)) as u32;

    // Opposite the sun
    let sun = s.sun_dir.hp().0;
    let heading = r.rand_f_range(sun - s.longitude + PI, sun + s.longitude + PI);
    let distance = r.rand_f_range(s.far_plane * s.min_dist, s.far_plane * 0.95);
    let direction = Vec3::from_hp(heading, s.altitude);
    let top = s.eye.mad(direction, distance);
    let x = r.rand_f_range(-s.tilt, s.tilt);
    let y = r.rand_f_range(0.0, PI_MUL_2);
    let z = r.rand_f_range(-s.tilt, s.tilt);
    let mut turn = Matrix::from_xyzi(Vec3::new(x, y, z));

    let down = turn.transform_dir(DOWN);
    let range = s.far_plane * 2.0;
    let size = ray(top, down, range).unwrap_or_else(|| {
        // Down to height 0
        let ground = Plane::from_point_normal(Vec3::ZERO, DOWN);
        ground.intersect_ray_dist(top, down).filter(|&d| d <= range).unwrap_or(range)
    });
    turn.c = top;
    let xform = turn.mul_43(&Matrix::scale(Vec3::splat(size)));

    let heard = !(r.rand_f() < s.second);
    let next = if heard {
        s.time + s.period + r.rand_f_range(-s.period * 0.3, s.period * 0.3)
    } else {
        s.time + s.duration + EPS_L
    };
    Bolt {
        xform,
        direction,
        top,
        center: top.mad(down, size * 0.5),
        size,
        distance,
        life_time,
        next,
        kind,
        heard: heard as i32,
    }
}

/// A bolt that a script wants: `RequestBolt`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wanted {
    /// Where it ends
    pub point: Vec3,
    pub height: f32,
    /// How much it lights up the sky, and how bright the light around it is, 0 to 1
    pub flash: f32,
    pub glow: f32,
    /// Seconds
    pub duration: f32,
    pub is_heard: bool,
}

impl Wanted {
    /// Can there be such a bolt, seen from `eye` as far as `far_plane`?
    pub fn is_possible(&self, eye: Vec3, far_plane: f32) -> bool {
        let numbers = [self.height, self.flash, self.glow, self.duration];
        self.point.is_valid()
            && numbers.iter().all(|x| x.is_finite())
            && self.height > 0.0
            && self.duration > 0.0
            && !(eye.distance_to(self.point) > far_plane * 0.95)
    }
}

/// `XrRsBoltTimer`: when lightning strikes and how far the present bolt has come.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timer {
    /// Whether a bolt is to be seen now
    pub working: i32,
    /// Whether the weather has lightning
    pub enabled: i32,
    pub life_time: f32,
    pub time: f32,
    /// When the next one strikes
    pub next: f32,
    /// How bright the bolt is, 0 to 1
    pub phase: f32,
}

impl Timer {
    /// Whether to strike now. The wait starts anew when the weather with lightning begins or ends.
    pub fn due(&mut self, now: f32, enabled: bool, period: f32, r: &Shared) -> bool {
        if (self.enabled != 0) != enabled {
            self.enabled = enabled as i32;
            self.next = now + period + r.rand_f_range(-period * 0.5, period * 0.5);
            return false;
        }
        enabled && now > self.next && self.working == 0
    }

    /// Goes on by `dt`. Returns how much of the bolt's life is over. Its last frame comes after its
    /// end.
    pub fn glow(&mut self, dt: f32) -> f32 {
        if self.time > self.life_time {
            self.working = 0;
        }
        self.time += dt;
        let part = self.time / self.life_time;
        self.phase = clamp(1.5 * part, 0.0, 1.0);
        part
    }
}

/// `XrRsFlash`: the colours of the weather that a flash changes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Colors {
    pub sky: Vec3,
    pub sun: Vec3,
    pub fog: Vec3,
    pub sun_dir: Vec3,
}

/// `XrRsLightning`: all that `CEffect_Thunderbolt` knows of the present bolt and its flash. C++ only
/// reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Lightning {
    pub xform: Matrix,
    /// From the bolt's top to the player, for the sun
    pub direction: Vec3,
    pub center: Vec3,
    pub size: f32,
    pub timer: Timer,
    /// The weather's colours before the flash and after it
    pub before: Colors,
    pub written: Colors,
    /// Whether the last frame had a flash
    pub applied: i32,
    /// How much of the flash and of the light around the bolt there is, 0 to 1. Less than 1 only if a script wants it
    pub flash_power: f32,
    pub glow_power: f32,
}

impl Lightning {
    pub fn new() -> Self {
        let dark = Colors { sun_dir: DOWN, ..Colors::default() };
        Lightning {
            xform: Matrix::default(),
            direction: Vec3::new(0.0, 1.0, 0.0),
            center: Vec3::ZERO,
            size: 0.0,
            timer: Timer::default(),
            before: dark,
            written: dark,
            applied: 0,
            flash_power: 1.0,
            glow_power: 1.0,
        }
    }

    /// The weather does not write its colours while the game is paused, so the last flash has to be
    /// taken back. Says whether it was.
    pub fn begin(&mut self, paused: bool, now: &mut Colors) -> bool {
        let back = paused && self.applied != 0;
        if back {
            undo(now, &self.written, &self.before);
        }
        self.applied = 0;
        back
    }

    pub fn strike(&mut self, s: &Settings, r: &Shared, ray: impl FnOnce(Vec3, Vec3, f32) -> Option<f32>) -> Bolt {
        self.timer.working = 1;
        self.timer.time = 0.0;
        (self.flash_power, self.glow_power) = (1.0, 1.0);
        let bolt = strike(s, r, ray);
        self.timer.life_time = bolt.life_time;
        self.timer.next = bolt.next;
        self.xform = bolt.xform;
        self.direction = bolt.direction.mul(-1.0);
        self.center = bolt.center;
        self.size = bolt.size;
        bolt
    }

    /// `ScriptBolt`: strikes where a script wants it, of one of `kinds`, which it returns.
    pub fn strike_at(&mut self, w: &Wanted, eye: Vec3, tilt: f32, kinds: u32, r: &Shared) -> u32 {
        let kind = r.draw(|r| r.rand_i_max(kinds as i32)) as u32;
        self.timer.working = 1;
        self.timer.time = 0.0;
        self.timer.life_time = w.duration;
        (self.flash_power, self.glow_power) = (clamp(w.flash, 0.0, 1.0), clamp(w.glow, 0.0, 1.0));

        let x = r.rand_f_range(-tilt, tilt);
        let y = r.rand_f_range(0.0, PI_MUL_2);
        let z = r.rand_f_range(-tilt, tilt);
        let mut turn = Matrix::from_xyzi(Vec3::new(x, y, z));
        let down = turn.transform_dir(DOWN);
        // Though it leans, it ends at the point.
        let top = w.point.mad(down, -w.height);
        turn.c = top;
        self.xform = turn.mul_43(&Matrix::scale(Vec3::splat(w.height)));
        self.size = w.height;
        self.center = top.mad(down, w.height * 0.5);
        // The light never comes from below the horizon.
        let mut to = top.sub(eye);
        to.y = to.y.max(to.magnitude() * 0.1);
        self.direction = to.normalize().mul(-1.0);
        kind
    }

    /// Lights up the weather. `turn` lets the sun shine from the bolt.
    pub fn flash(&mut self, c: &mut Colors, color: u32, [sky, sun, fog]: [f32; 3], turn: bool) {
        self.before = *c;
        // One that is not whole leaves the sun and the fog as they are.
        let is_whole = self.flash_power >= 1.0;
        let [sun, fog] = if is_whole { [sun, fog] } else { [0.0; 2] };
        *c = flash(c, color, sky * self.flash_power, sun, fog);
        if turn && is_whole {
            c.sun_dir = self.direction;
        }
        self.written = *c;
        self.applied = 1;
    }
}

impl Default for Lightning {
    fn default() -> Self {
        Self::new()
    }
}

/// Takes a flash back: each of `now` that is still as the flash has `written` it.
pub fn undo(now: &mut Colors, written: &Colors, before: &Colors) {
    let undo = |now: &mut Vec3, written: Vec3, before: Vec3| {
        if now.x == written.x && now.y == written.y && now.z == written.z {
            *now = before;
        }
    };
    undo(&mut now.sky, written.sky, before.sky);
    undo(&mut now.sun, written.sun, before.sun);
    undo(&mut now.fog, written.fog, before.fog);
    undo(&mut now.sun_dir, written.sun_dir, before.sun_dir);
}

/// Adds the flash: `color` of the bolt's animation, as `0xAARRGGBB`, times how much each part takes.
pub fn flash(c: &Colors, color: u32, sky: f32, sun: f32, fog: f32) -> Colors {
    let part = |x: u32| clamp(x as f32 / 255.0, 0.0, 1.0);
    let add = Vec3::new(part(get_r(color)), part(get_g(color)), part(get_b(color)));
    let s = c.sky.mad(add, sky);
    Colors {
        sky: Vec3::new(clamp(s.x, 0.0, 1.0), clamp(s.y, 0.0, 1.0), clamp(s.z, 0.0, 1.0)),
        sun: c.sun.mad(add, sun),
        fog: c.fog.mad(add, fog),
        sun_dir: c.sun_dir,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Settings>(), size_of::<Bolt>(), size_of::<Colors>(), size_of::<Timer>(), size_of::<Lightning>()], [64, 124, 48, 24, 224]);
    }

    #[test]
    fn flash_comes_and_goes() {
        let before = Colors { sky: Vec3::splat(0.5), sun: Vec3::splat(1.0), ..Colors::default() };
        let written = flash(&before, 0xffffffff, 1.0, 0.5, 0.25);
        assert_eq!((written.sky, written.sun, written.fog), (Vec3::splat(1.0), Vec3::splat(1.5), Vec3::splat(0.25)));
        let mut now = Colors { fog: Vec3::ZERO, ..written };
        undo(&mut now, &written, &before);
        assert_eq!(now, before);
    }

    #[test]
    fn a_wanted_bolt_ends_at_the_point() {
        let wanted = Wanted { point: Vec3::new(10.0, 2.0, 30.0), height: 50.0, flash: 0.5, glow: 2.0, duration: 1.5, is_heard: true };
        assert!(wanted.is_possible(Vec3::ZERO, 100.0) && !wanted.is_possible(Vec3::ZERO, 20.0));
        assert!(!Wanted { height: 0.0, ..wanted }.is_possible(Vec3::ZERO, 100.0));
        assert!(!Wanted { flash: f32::NAN, ..wanted }.is_possible(Vec3::ZERO, 100.0));
        let mut l = Lightning::new();
        assert!(l.strike_at(&wanted, Vec3::ZERO, 0.3, 4, &Shared::new(5)) < 4);
        let end = l.xform.transform_tiny(DOWN);
        assert!(end.distance_to(wanted.point) < 0.001, "{end:?}");
        assert_eq!((l.timer.working, l.timer.life_time, l.glow_power), (1, 1.5, 1.0));
        let mut c = Colors { sun: Vec3::splat(0.5), sun_dir: DOWN, ..Colors::default() };
        l.flash(&mut c, 0xffffffff, [1.0; 3], true);
        assert_eq!((c.sky, c.sun, c.sun_dir), (Vec3::splat(0.5), Vec3::splat(0.5), DOWN));
    }

    #[test]
    fn strikes_the_ground() {
        let s = Settings { eye: Vec3::new(0.0, 5.0, 0.0), sun_dir: DOWN, far_plane: 100.0, altitude: 0.3, min_dist: 0.5, kinds: 3, ..Settings::default() };
        let b = strike(&s, &Shared::new(5), |_, _, _| None);
        assert!((b.size - b.top.y).abs() < 0.001 && b.kind < 3 && b.heard == 1, "{b:?}");
    }
}

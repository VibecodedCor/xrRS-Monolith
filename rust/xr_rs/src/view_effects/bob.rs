//! What moves the player's view by itself: bobbing while walking, the sway of the aim, and the smooth
//! way to a place that a script or death asks for. Was `src/xrGame/EffectorBobbing.cpp` and
//! `EffectorZoomInertion.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::actor_movement::{ANY_MOVE, CROUCH};
use crate::math::{crt, Matrix, Random, Vec3, EPS, EPS_S};
use crate::num;
use super::mutants::View;
use crate::weather_config::Section;
use core::ffi::CStr;

/// Bobbing comes and goes within a fifth of a second.
const REMINDER_SPEED: f32 = 5.0;
const CROUCH_FACTOR: f32 = 0.75;

/// How far and how fast the view bobs in one way of walking
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pace {
    amplitude: f32,
    speed: f32,
}

#[derive(Debug, Default)]
pub struct Bobbing {
    time: f32,
    /// How much of the bobbing there is by now
    share: f32,
    run: Pace,
    walk: Pace,
    limp: Pace,
}

/// How the player walks now
pub struct Gait {
    pub state: u32,
    pub fast: bool,
    pub limps: bool,
    /// `g_head_bob_factor`
    pub factor: f32,
    pub dt: f32,
}

impl Bobbing {
    pub fn read(from: &Section) -> Bobbing {
        let pace = |amplitude, speed| Pace { amplitude: from.float(amplitude), speed: from.float(speed) };
        Bobbing {
            run: pace(c"run_amplitude", c"run_speed"),
            walk: pace(c"walk_amplitude", c"walk_speed"),
            limp: pace(c"limp_amplitude", c"limp_speed"),
            ..Bobbing::default()
        }
    }

    /// `CEffectorBobbing::ProcessCam`
    pub fn update(&mut self, g: &Gait, view: &mut View) {
        let pace = if g.fast {
            self.run
        } else if g.limps {
            self.limp
        } else {
            self.walk
        };
        self.time += g.dt;
        let share = &mut self.share;
        if g.state & ANY_MOVE != 0 {
            *share = if *share < 1.0 { *share + REMINDER_SPEED * g.dt } else { 1.0 };
        } else {
            *share = if *share > 0.0 { *share - REMINDER_SPEED * g.dt } else { 0.0 };
        }
        if share.abs() < EPS {
            return;
        }
        let k = if g.state & CROUCH != 0 { CROUCH_FACTOR } else { 1.0 };
        let amplitude = pace.amplitude * k;
        let at = pace.speed * self.time * k;
        let sin = (crt::sinf(at) * amplitude).abs() * *share * g.factor;
        let cos = crt::cosf(at) * amplitude * *share * g.factor;

        let m = Matrix { i: view.up.cross(view.dir), j: view.up, k: view.dir, c: view.place, ..Matrix::default() };
        let turned = m.mul(&Matrix::from_hpb(cos, sin, cos));
        view.place.y += sin;
        view.dir = turned.k;
        view.up = turned.j;
    }
}

/// `CFPCamEffector::ema`: goes the same way in the same time, whatever the frame rate.
fn smooth(current: Vec3, target: Vec3, steps: u32, dt: u32) -> Vec3 {
    let zero = |v: f32| v.abs() < EPS_S;
    if zero(current.x) && zero(current.y) && zero(current.z) {
        return target;
    }
    let alpha = (2.0 / steps.wrapping_add(1) as f64) as f32;
    let part = alpha * (dt as f32 / steps as f32);
    // std::min: a NaN there is 1
    let part = if part < 1.0 { part } else { 1.0 };
    let go = |a: f32, b: f32| a + part * (b - a);
    Vec3::new(go(current.x, target.x), go(current.y, target.y), go(current.z, target.z))
}

/// How long the camera of a script or of the dead takes to its place
pub struct Smoothing {
    /// That of the script: 1 is at once, 0 if it has none
    pub own: u32,
    /// Else `first_person_death_direction_smoothing` and `_position_smoothing`
    pub direction: u32,
    pub place: u32,
    /// Milliseconds since the last frame
    pub dt: u32,
}

/// `CFPCamEffector::ProcessCam`
pub fn follow(camera: &mut Matrix, hpb: Vec3, at: Vec3, s: &Smoothing) -> View {
    let to = Matrix::from_hpb(hpb.x, hpb.y, hpb.z);
    let (direction, place) = if s.own == 0 { (s.direction, s.place) } else { (s.own, s.own) };
    let go = |from: Vec3, to: Vec3, steps: u32| if s.own == 1 { to } else { smooth(from, to, steps, s.dt) };
    camera.j = go(camera.j, to.j, direction);
    camera.k = go(camera.k, to.k, direction);
    camera.c = go(camera.c, at, place);
    View { place: camera.c, dir: camera.k, up: camera.j }
}

/// `XrRsSway`: the aim goes from one random point to the next.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Sway {
    speed: f32,
    radius: f32,
    epsilon: f32,
    current: Vec3,
    last: Vec3,
    target: Vec3,
    velocity: Vec3,
    old_dir: Vec3,
    passed: u32,
    pub settings: SwaySettings,
    /// Set by scripts
    pub user_factor: f32,
    random: Random,
}

/// From the config
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SwaySettings {
    camera_epsilon: f32,
    min_radius: f32,
    min_speed: f32,
    radius_factor: f32,
    speed_factor: f32,
    /// Milliseconds from one point to the next
    period: u32,
}

impl SwaySettings {
    /// `usual`: `zoom_inertion_effector`; `weapon` can have its own numbers.
    pub fn read(usual: &Section, weapon: Option<&Section>) -> SwaySettings {
        let text = |own: &CStr, key: &CStr| weapon.and_then(|w| w.ask_text(own, false)).map_or_else(|| usual.text(key), CStr::to_bytes);
        let float = |own, key| num::atof(text(own, key)) as f32;
        SwaySettings {
            camera_epsilon: float(c"ezi_camera_move_epsilon", c"camera_move_epsilon"),
            min_radius: float(c"ezi_disp_min", c"disp_min"),
            min_speed: float(c"ezi_speed_min", c"speed_min"),
            radius_factor: float(c"ezi_zoom_aim_disp_k", c"zoom_aim_disp_k"),
            speed_factor: float(c"ezi_zoom_aim_speed_k", c"zoom_aim_speed_k"),
            period: num::atoi(text(c"ezi_delta_time", c"delta_time")) as u32,
        }
    }
}

impl Sway {
    pub fn new(settings: SwaySettings, seed: i32) -> Sway {
        let speed = settings.min_speed;
        let zero = Vec3::ZERO;
        Sway {
            speed,
            radius: settings.min_radius,
            epsilon: 2.0 * speed,
            current: zero,
            last: zero,
            target: zero,
            velocity: zero,
            old_dir: zero,
            passed: 0,
            settings,
            user_factor: 1.0,
            random: Random::new(seed),
        }
    }

    /// `SetParams`: how far the aim sways with this dispersion of the weapon
    pub fn set(&mut self, dispersion: f32) {
        let s = &self.settings;
        let old = self.radius;
        let at_least = |v: f32, min: f32| if v < min { min } else { v };
        self.radius = at_least(dispersion * s.radius_factor * self.user_factor, s.min_radius * self.user_factor);
        self.speed = at_least(dispersion * s.speed_factor * self.user_factor, s.min_speed * self.user_factor);
        let same = (old - self.radius).abs() < EPS; // not with a NaN
        if !same {
            self.epsilon = 2.0 * self.radius;
        }
    }

    /// `SetRndSeed`
    pub fn seed(&mut self, seed: i32) {
        self.random.seed(seed);
    }

    /// `CalcNextPoint`
    fn next_point(&mut self) {
        self.epsilon = 2.0 * self.speed;
        let half = self.radius / 2.0;
        self.target.x = self.random.rand_f_range(-half, half);
        self.target.y = self.random.rand_f_range(-half, half);
        self.velocity = self.target.sub(self.last);
    }

    /// `ProcessCam`: the new direction of the camera. The aim does not sway while the player turns.
    pub fn update(&mut self, dir: &mut Vec3, dt: u32) {
        let period = self.settings.period;
        let moved = !dir.similar(self.old_dir, self.settings.camera_epsilon);
        if self.passed == 0 {
            self.last = self.current;
            self.next_point();
        } else {
            while self.passed > period {
                self.passed -= period;
                self.last = self.target;
                self.next_point();
            }
        }
        self.current = self.last.lerp(self.target, self.passed as f32 / period as f32);
        self.old_dir = *dir;
        if !moved {
            *dir = dir.add(self.current);
        }
        self.passed = self.passed.wrapping_add(dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bobbing_comes_and_goes() {
        let walk = Pace { amplitude: 0.01, speed: 6.0 };
        let mut b = Bobbing { walk, ..Bobbing::default() };
        let mut view = View { place: Vec3::ZERO, dir: Vec3::new(0.0, 0.0, 1.0), up: Vec3::new(0.0, 1.0, 0.0) };
        let mut g = Gait { state: 0, fast: false, limps: false, factor: 1.0, dt: 0.1 };
        b.update(&g, &mut view);
        assert_eq!((b.share, view.place.y), (0.0, 0.0));
        g.state = 1;
        b.update(&g, &mut view);
        assert_eq!(b.share, 0.5);
        assert!(view.place.y > 0.0);
    }

    #[test]
    fn smoothing() {
        let to = Vec3::new(10.0, 0.0, 0.0);
        assert_eq!(smooth(Vec3::ZERO, to, 6, 16), to);
        assert_eq!(smooth(Vec3::new(1.0, 0.0, 0.0), to, 1, 1000), to);
    }
}

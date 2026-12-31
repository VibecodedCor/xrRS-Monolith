//! What shakes and moves the player's view: animated cameras, the pull of a controller, the drop after
//! a fall, a loud explosion, the direction of a hit, and the effects of the picture with their curves. Was
//! `src/xrGame/ActorEffector.cpp`, `EffectorFall.cpp`, `PostprocessAnimator.cpp`, `zone_effector.cpp` and
//! `CActor::HitMark`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::camera::{Camera, Effect};
use crate::main_engine::{evaluate, Envelope};
use crate::materials::is_true;
use crate::math::scalar::{clamp, max};
use crate::math::{angle, crt, Matrix, Quat, Random, Vec3, EPS_S, PI, PI_DIV_4, PI_DIV_8};
use crate::motion::{load_envelope, Format};
use crate::num;
use crate::weather_config::Section;
use core::ffi::{c_char, CStr};
use core::ptr::null;

/// Where the camera is, as a matrix, looking to `dir`
fn axes(c: &Camera, dir: Vec3) -> Matrix {
    Matrix { i: c.up.cross(dir), j: c.up, k: dir, c: c.at, ..Matrix::default() }
}

fn look_along(c: &mut Camera, m: &Matrix) {
    c.dir = m.k;
    c.up = m.j;
    c.at = m.c;
}

// ---- animated cameras ----

/// `CAnimatorCamEffector`: `power` is how much of the animation there is, `absolute` that it tells the
/// place in the level and not one that belongs to the camera, and `fov` the angle of view, if above 0.
pub fn play(c: &mut Camera, animation: &Matrix, power: f32, absolute: bool, fov: f32) {
    let mut m = *animation;
    if power != 1.0 {
        m = m.mul_s(power);
        m.i.x = 1.0;
        m.j.y = 1.0;
        m.k.z = 1.0;
    }
    if !absolute {
        m = axes(c, c.dir).mul_43(&m);
    }
    look_along(c, &m);
    see_wide(c, fov);
}

/// `CAnimatorCamEffectorScriptCB::ProcessIfInvalid`: the end of an animation that tells the place in the level
pub fn stay(c: &mut Camera, animation: &Matrix, fov: f32) {
    look_along(c, animation);
    see_wide(c, fov);
}

fn see_wide(c: &mut Camera, fov: f32) {
    if fov > 0.0 {
        c.fov = fov;
    }
}

/// `CAnimatorCamLerpEffector`: `share` of the way to the animation
pub fn play_share(c: &mut Camera, animation: &Matrix, share: f32, fov: f32) {
    let from = axes(c, c.dir);
    let to = from.mul(animation);
    let share = clamp(share, 0.0, 1.0);
    let turn = |m: &Matrix| Quat::from_matrix(m).unwrap_or(Quat::IDENTITY);
    let m = Matrix::from_quat_pos(turn(&from).slerp(turn(&to), share), c.at.lerp(to.c, share));
    look_along(c, &m);
    see_wide(c, fov);
}

/// `CActorCameraManager::ProcessCameraEffector`: the hands follow what an effect did to the camera, if it
/// `moves` them, and have its angle of view.
pub fn hands_follow(hands: &mut Camera, before: &Camera, after: &Camera, moves: bool) {
    if moves {
        let follow = |h: Vec3, a: Vec3, b: Vec3| h.add(a.sub(b));
        hands.at = follow(hands.at, after.at, before.at);
        hands.dir = follow(hands.dir, after.dir, before.dir);
        hands.up = follow(hands.up, after.up, before.up);
        hands.right = follow(hands.right, after.right, before.right);
    }
    (hands.fov, hands.far, hands.aspect) = (after.fov, after.far, after.aspect);
}

// ---- the pull of a controller ----

pub const SHAKE: f32 = 0.5 * PI / 180.0;
const SHAKE_SPEED: f32 = 1.5;

/// `CControllerPsyHitCamEffector`: the camera flies to the controller and shakes.
pub struct Pull {
    total: f32,
    time: f32,
    shake_target: Vec3,
    shake: Vec3,
    from: Vec3,
    dir: Vec3,
    distance: f32,
    from_fov: f32,
    to_fov: f32,
}

impl Pull {
    /// The camera flies from `from` to `target` in `total` seconds. `shake` is where it turns to first.
    pub fn new(from: Vec3, target: Vec3, total: f32, fov: [f32; 2], shake: Vec3) -> Self {
        let way = target.sub(from);
        Self {
            total,
            time: 0.0,
            shake_target: shake,
            shake: Vec3::default(),
            from,
            dir: way.normalize(),
            distance: way.magnitude(),
            from_fov: fov[0],
            to_fov: fov[1],
        }
    }

    pub fn update(&mut self, c: &mut Camera, dt: f32, r: &mut Random) {
        let mut m = axes(c, self.dir);
        let shake = |now: &mut f32, target: &mut f32, r: &mut Random| {
            if angle::turn(now, *target, SHAKE_SPEED, dt) {
                *target = angle::normalize(r.rand_fs(SHAKE));
            }
        };
        shake(&mut self.shake.x, &mut self.shake_target.x, r);
        shake(&mut self.shake.y, &mut self.shake_target.y, r);
        shake(&mut self.shake.z, &mut self.shake_target.z, r);

        if self.time > self.total {
            self.time = self.total;
        }
        let part = self.time / self.total;
        m.c = self.from.mad(self.dir, self.distance * part);
        c.fov = self.from_fov + (self.to_fov - self.from_fov) * part;
        self.time += dt;

        let turn = if self.time > self.total {
            Matrix::IDENTITY
        } else {
            Matrix::from_hpb(self.shake.x, self.shake.y, self.shake.z)
        };
        look_along(c, &m.mul(&turn));
    }
}

// ---- the drop after a fall ----

const FALL_SPEED: f32 = 3.5;
const FALL_MAX_DISTANCE: f32 = 0.15;

/// `CEffectorFall`
pub struct Fall {
    power: f32,
    phase: f32,
}

impl Fall {
    pub fn new(power: f32) -> Self {
        let power = if power > 1.0 {
            1.0
        } else if power < 0.0 {
            0.0
        } else {
            power * power
        };
        Self { power, phase: 0.0 }
    }

    /// False once it is over.
    pub fn update(&mut self, height: &mut f32, dt: f32) -> bool {
        self.phase += FALL_SPEED * dt;
        let goes_on = self.phase < 1.0;
        if goes_on {
            *height -= FALL_MAX_DISTANCE * self.power * crt::sinf(PI * self.phase + PI);
        }
        goes_on
    }
}

// ---- a loud explosion ----

const QUIET: f32 = 0.1;

/// `SndShockEffector`: sounds are quiet at first and come back in the second half of `length`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shock {
    /// Milliseconds
    pub length: f32,
    pub passed: f32,
    /// From before it, or below 0
    pub volume: f32,
    /// Seconds, of the effect of the picture
    end: f32,
    life: f32,
}

impl Shock {
    pub const NONE: Shock = Shock { length: 0.0, passed: 0.0, volume: -1.0, end: 0.0, life: 0.0 };

    /// The new volume of all sounds
    pub fn start(&mut self, length: f32, power: f32, volume: f32, now: f32) -> f32 {
        let power = clamp(power, 0.1, 1.5);
        self.length = length;
        if self.volume < 0.0 {
            self.volume = volume;
        }
        self.passed = 0.0;
        self.life = power * (6.0 / 1.5);
        self.end = now + self.life;
        self.volume * QUIET
    }

    pub fn update(&mut self, dt: u32, volume: &mut f32) {
        self.passed += dt as f32;
        let back = 2.0 * (self.passed / self.length) - 1.0;
        if back > 0.0 {
            *volume = back * (self.volume - self.volume * QUIET) + self.volume * QUIET;
        }
    }

    /// `GetFactor`: how strong the effect of the picture is
    pub fn strength(&self, now: f32) -> f32 {
        let left = (self.end - now) / self.life;
        clamp(left * self.life / 8.0, 0.0, 1.0)
    }
}

// ---- effects of the picture ----

/// Red, green and blue of the colour the picture is multiplied by, of the one that is added and of the grey,
/// how grey and blurred it is, how far apart it is seen twice across and down, strength, size and speed of the
/// noise, and how much there is of the colour map. This is their order in a file.
const CURVES: usize = 17;
const COLORS: usize = 3;
const NOISE: usize = 13;
/// Files of version 1 have no colour map.
const CURVES_BEFORE_MAPS: usize = 16;

/// `CPostprocessAnimator`: an effect of the picture from a file (`.ppe`), which has a curve over time for every
/// number of [`Effect`]. C++ sees the numbers before `curves`.
#[repr(C)]
pub struct Picture {
    /// How strong it is, which goes towards `target` with `speed`. Once it `ends`, it goes to 0 with it.
    pub factor: f32,
    pub(crate) target: f32,
    pub(crate) speed: f32,
    /// When it began, below 0 before that
    start: f32,
    pub length: f32,
    pub ends: bool,
    pub cyclic: bool,
    curves: [Envelope; CURVES],
}

impl Picture {
    pub fn new(cyclic: bool) -> Self {
        let curves = Default::default();
        Self { factor: 1.0, target: 1.0, speed: 1.0, start: -1.0, length: 0.0, ends: false, cyclic, curves }
    }

    /// Takes the curves of a file. Those that are missing because it ends early are 0 at all times. Returns
    /// the name of the colour map and whether the file is complete.
    pub fn load<'a>(&mut self, file: &'a [u8]) -> (Option<&'a [u8]>, bool) {
        let (version, mut rest) = match file.split_first_chunk() {
            Some((version, rest)) => (u32::from_le_bytes(*version), rest),
            None => (0, &[][..]),
        };
        let mut complete = file.len() >= 4;
        let has_map = version >= 2;
        let count = if has_map { CURVES } else { CURVES_BEFORE_MAPS };
        for (i, curve) in self.curves[..count].iter_mut().enumerate() {
            if i < 3 * COLORS && i % 3 == 0 {
                rest = rest.get(4..).unwrap_or_else(|| {
                    complete = false;
                    &[]
                }); // a number for the editor
            }
            let (loaded, used, whole) = load_envelope(rest, Format::Packed);
            *curve = loaded;
            rest = &rest[used..];
            complete &= whole;
        }
        self.length = self.measure();
        let map = has_map.then(|| rest.split(|&b| b == 0).next().unwrap_or_default());
        (map, complete)
    }

    /// `GetLength`: that of the longest curve
    fn measure(&self) -> f32 {
        let length = |curve: &Envelope| match (curve.keys.first(), curve.keys.last()) {
            (Some(first), Some(last)) => last.time - first.time,
            _ => 0.0,
        };
        let (colors, others) = self.curves.split_at(3 * COLORS);
        let mut longest = 0.0;
        for color in colors.chunks_exact(3) {
            let [r, g, b] = [length(&color[0]), length(&color[1]), length(&color[2])];
            let two = if r > g { r } else { g };
            longest = max(if two > b { two } else { b }, longest);
        }
        others.iter().fold(longest, |longest, curve| max(length(curve), longest))
    }

    pub fn stop(&mut self, speed: f32) {
        if !self.ends {
            self.ends = true;
            self.speed = speed;
        }
    }

    /// Which time of the curves it is
    fn time(&mut self, now: f32) -> f32 {
        if self.start < 0.0 {
            self.start = now;
        }
        if self.cyclic && now - self.start > self.length {
            self.start += self.length;
        }
        now - self.start
    }

    /// `Process`: what the effect is now. `none` is no effect. The first number is whether there is something
    /// left of it, the second whether all curves had an exact value.
    pub fn update(&mut self, e: &mut Effect, none: &Effect, now: f32, dt: f32) -> (bool, bool) {
        let time = self.time(now);
        let mut exact = true;
        let mut curves = self.curves.iter().map(|curve| {
            let (value, fault) = evaluate(&curve.keys[..], curve.behavior, time);
            exact &= fault.is_none();
            value
        });
        let targets = (e.color_base.iter_mut())
            .chain(&mut e.color_add)
            .chain(&mut e.color_gray)
            .chain([&mut e.gray, &mut e.blur])
            .chain(&mut e.duality)
            .chain(&mut e.noise)
            .chain([&mut e.map_influence]);
        targets.zip(&mut curves).for_each(|(target, value)| *target = value);

        if self.ends {
            self.factor -= dt * self.speed;
        } else {
            self.factor += self.speed * dt * (self.target - self.factor);
        }
        self.factor = clamp(self.factor, 0.0001, 1.0);
        for i in 0..3 {
            e.color_base[i] += none.color_base[i];
            e.color_gray[i] += none.color_gray[i];
            e.color_add[i] += none.color_add[i];
            if self.curves[NOISE + i].keys.is_empty() {
                e.noise[i] = none.noise[i];
            } else if i == 2 {
                e.noise[i] *= 100.0;
            }
        }
        (!((self.factor - 0.0001).abs() < EPS_S), exact)
    }
}

/// `CPPEffectorCustomController::load`: an effect that does not change, from a config
pub fn read_effect(from: &Section, e: &mut Effect) {
    e.duality = [from.float(c"duality_h"), from.float(c"duality_v")];
    e.gray = from.float(c"gray");
    e.blur = from.float(c"blur");
    e.noise = [from.float(c"noise_intensity"), from.float(c"noise_grain"), from.float(c"noise_fps")];
    num::scan_floats(from.text(c"color_base"), &mut e.color_base);
    num::scan_floats(from.text(c"color_gray"), &mut e.color_gray);
    num::scan_floats(from.text(c"color_add"), &mut e.color_add);
}

/// What a section of a config says of an effect: a file for the picture, one for the camera, or both. The names
/// are null if there is none.
#[repr(C)]
pub struct Named {
    pub picture: *const c_char,
    pub camera: *const c_char,
    pub picture_cyclic: bool,
    /// Whether it counts together with others
    pub picture_overlaps: bool,
    pub camera_cyclic: bool,
    /// Whether the hands move with the camera: 0 or 1, or -1 as is usual
    pub camera_moves_hands: i8,
}

impl Named {
    pub fn read(from: &Section) -> Self {
        let yes = |key| is_true(from.text(key));
        let name = |key| from.ask_name(key, false).map_or(null(), CStr::as_ptr);
        let mut n = Self {
            picture: name(c"pp_eff_name"),
            camera: name(c"cam_eff_name"),
            picture_cyclic: false,
            picture_overlaps: false,
            camera_cyclic: false,
            camera_moves_hands: -1,
        };
        if !n.picture.is_null() {
            n.picture_cyclic = yes(c"pp_eff_cyclic");
            n.picture_overlaps = yes(c"pp_eff_overlap");
        }
        if !n.camera.is_null() {
            n.camera_cyclic = yes(c"cam_eff_cyclic");
            if let Some(moves) = from.ask_text(c"cam_eff_hud_affect", false) {
                n.camera_moves_hands = is_true(moves.to_bytes()).into();
            }
        }
        n
    }
}

/// `CZoneEffector`: the effect of an anomaly nearby. Both are shares of its radius: where the effect is
/// strongest, and where it begins.
#[repr(C)]
#[derive(Default)]
pub struct Nearby {
    pub near: f32,
    pub far: f32,
    strength: f32,
}

/// What to do with an effect
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    None = 0,
    Begin = 1,
    End = 2,
}

impl Nearby {
    pub fn with_strength(strength: f32) -> Nearby {
        Nearby { strength, ..Nearby::default() }
    }

    /// Where it is, for who shows it
    pub fn strength(&self) -> *const f32 {
        &self.strength
    }

    /// `seen`: the camera is that of the player. `dead`: the one who has the effect.
    pub fn change(&self, distance: f32, radius: f32, shown: bool, seen: bool, dead: bool) -> Change {
        let far = radius * self.far;
        match shown {
            true if distance > far || !seen || dead => Change::End,
            false if distance < far && seen => Change::Begin,
            _ => Change::None,
        }
    }

    /// `protection`: how much less it is because of the outfit
    pub fn update(&mut self, distance: f32, radius: f32, protection: f32) {
        let (near, far) = (radius * self.near, radius * self.far);
        self.strength = clamp((far - distance) / (far - near) - protection, 0.01, 1.0);
    }
}

/// `CActor::HitMark`: which of the eight animations fits the direction of a hit, or -1
pub fn hit_side(view: Vec3, hit: Vec3) -> i32 {
    let (view, hit) = (view.normalize_safe(), hit.normalize_safe());
    let away = angle::difference(view.h(), hit.h());
    let right = view.cross(hit).y > 0.0;
    let mut limit = PI_DIV_8;
    for (to_right, to_left) in [(2, 2), (5, 7), (3, 1), (4, 6)] {
        if away <= limit {
            return if right { to_right } else { to_left };
        }
        limit += PI_DIV_4;
    }
    if away.is_nan() { -1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_of_a_hit() {
        let side = |x: f32, z: f32| hit_side(Vec3::new(0.0, 0.0, 1.0), Vec3::new(x, 0.0, z));
        assert_eq!([side(0.0, 1.0), side(0.0, -1.0)], [2, 0]);
        assert_eq!([side(1.0, 1.0), side(1.0, 0.0), side(1.0, -1.0)], [5, 3, 4]);
        assert_eq!([side(-1.0, 1.0), side(-1.0, 0.0), side(-1.0, -1.0)], [7, 1, 6]);
    }

    #[test]
    fn sounds_come_back() {
        let mut s = Shock::NONE;
        let mut volume = s.start(1000.0, 1.5, 0.8, 10.0);
        assert_eq!((volume, s.life, s.strength(10.0)), (0.8 * QUIET, 6.0, 0.75));
        s.update(500, &mut volume);
        assert_eq!(volume, 0.8 * QUIET);
        s.update(500, &mut volume);
        assert!((volume - 0.8).abs() < 1e-6);
    }

    #[test]
    fn a_fall_ends() {
        let (mut fall, mut height) = (Fall::new(3.0), 0.0);
        assert!(fall.update(&mut height, 0.1));
        assert!(height > 0.0);
        assert!(!fall.update(&mut height, 0.3));
    }

    /// A file whose curves all go from 0 to 0.5 within `length` seconds
    fn file(version: u32, length: f32) -> Vec<u8> {
        let mut f = version.to_le_bytes().to_vec();
        for i in 0..if version < 2 { CURVES_BEFORE_MAPS } else { CURVES } {
            if i < 9 && i % 3 == 0 {
                f.extend([0; 4]);
            }
            f.extend([1, 1, 2, 0]); // constant before and after, two keys
            for (value, time) in [(0.0f32, 0.0f32), (0.5, length)] {
                f.extend(value.to_le_bytes());
                f.extend(time.to_le_bytes());
                f.push(4); // a step
            }
        }
        if version >= 2 {
            f.extend(b"map\0");
        }
        f
    }

    #[test]
    fn curves_of_a_file() {
        let mut p = Picture::new(false);
        assert_eq!(p.load(&file(2, 3.0)), (Some(&b"map"[..]), true));
        assert_eq!((p.length, p.measure()), (3.0, 3.0));
        let mut e = Effect::default();
        assert_eq!(p.update(&mut e, &Effect::default(), 10.0, 0.1), (true, true));
        assert_eq!((e.gray, e.noise[2]), (0.0, 0.0));
        p.update(&mut e, &Effect::default(), 13.5, 0.1);
        assert_eq!((e.gray, e.noise, e.map_influence, e.map_blend), (0.5, [0.5, 0.5, 50.0], 0.5, 0.0));
        assert_eq!(p.load(&file(1, 2.0)), (None, true));
        assert_eq!(p.length, 3.0); // that of the colour map from the file before
    }

    #[test]
    fn a_file_that_ends_early() {
        let whole = file(2, 3.0);
        for size in 0..whole.len() - 4 {
            let mut p = Picture::new(true);
            let (map, complete) = p.load(&whole[..size]);
            assert!(!complete && map.unwrap_or_default().is_empty(), "{size}");
            let (goes_on, exact) = p.update(&mut Effect::default(), &Effect::default(), 1.0, 0.1);
            assert!(goes_on && exact);
        }
    }

    #[test]
    fn near_an_anomaly() {
        let mut n = Nearby { near: 0.5, far: 1.0, strength: 0.1 };
        assert_eq!(n.change(5.0, 10.0, false, true, false), Change::Begin);
        assert_eq!(n.change(5.0, 10.0, false, false, false), Change::None);
        assert_eq!(n.change(5.0, 10.0, true, true, true), Change::End);
        assert_eq!(n.change(11.0, 10.0, true, true, false), Change::End);
        n.update(7.5, 10.0, 0.25);
        assert_eq!(n.strength, 0.25);
    }
}

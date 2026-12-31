//! Things that move along a path: animated objects, the camera of a demo that is played, and the free
//! camera that records one. From `FDemoPlay.cpp` and `FDemoRecord.cpp` in `src/xrEngine`. A motion
//! and the object that moves along it are in [`crate::motion`].

use core::f32::consts::PI;

use crate::camera::Camera;
use crate::engine_commands::{path, write};
use crate::engine_cpp::{is, Ask};
use crate::engine_device::{self, data};
use crate::file_system::game;
use crate::math::boxes::Box3;
use crate::math::crt::{acosf, asinf};
use crate::math::scalar::{clamp, i_floor};
use crate::math::{Matrix, Vec3};
use crate::motion::{chunk_of_motion, Clock, Motion};
use crate::text_and_console::console_ffi::execute;
use crate::text_and_console::settings::say;
use std::time::Instant;

/// Where a motion puts an object: `setXYZi` and `translate_over`. `angles` are pitch, heading, bank.
pub fn place(at: Vec3, angles: Vec3) -> Matrix {
    let mut m = Matrix::from_xyzi(angles);
    m.c = at;
    m
}

// ---- playing a demo of key frames -------------------------------------------------------------

/// How far a demo has got.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playback {
    /// `fStartTime`: seconds since the first key frame
    pub time: f32,
    /// `dwCyclesLeft`
    pub cycles: u32,
}

/// `spline1`: a Catmull-Rom spline, `t` of the way from the second point to the third.
fn spline(t: f32, p: [Vec3; 4]) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    // With the zeros of the C++, which count if t is not a number.
    let weights = [
        0.5 * ((-1.0 * t3) + (2.0 * t2) + (-1.0 * t)),
        0.5 * ((3.0 * t3) + (-5.0 * t2) + (0.0 * t) + 2.0),
        0.5 * ((-3.0 * t3) + (4.0 * t2) + (1.0 * t)),
        0.5 * ((1.0 * t3) + (-1.0 * t2) + (0.0 * t)),
    ];
    let mut sum = Vec3::ZERO;
    for (p, m) in p.into_iter().zip(weights) {
        sum = sum.add(p.mul(m));
    }
    sum
}

impl Playback {
    /// The key frame part of `CDemoPlay::ProcessCam`. `keys` are views, `seconds` is how long each
    /// lasts. Changes the axes and the place of `view`. False if the last cycle is over.
    ///
    /// Where the time has no frame, for example because a frame lasts no time, the C++ reads outside
    /// of the list. Here it is the first frame.
    pub fn step(&mut self, keys: &[Matrix], seconds: f32, dt: f32, view: &mut Matrix) -> bool {
        self.time += dt;
        let p = self.time / seconds;
        // modff
        let whole = p.trunc();
        let t = if p.is_infinite() { 0.0_f32.copysign(p) } else { (p - whole).copysign(p) };
        let frame = i_floor(whole);
        let count = keys.len() as i32;
        if frame >= count {
            self.cycles = self.cycles.wrapping_sub(1);
            if self.cycles == 0 {
                return false;
            }
            self.time = 0.0;
        }
        let first = frame.max(0) % count;
        let k: [&Matrix; 4] = core::array::from_fn(|i| &keys[((first as i64 + i as i64) % count as i64) as usize]);
        view.i = spline(t, k.map(|m| m.i));
        view.j = spline(t, k.map(|m| m.j));
        view.k = spline(t, k.map(|m| m.k));
        view.c = spline(t, k.map(|m| m.c));
        true
    }
}

/// Pictures per second of a demo
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub average: f32,
    pub min: f32,
    pub max: f32,
    pub middle: f32,
}

/// (u32) of a float as x64 processors do it: numbers that do not fit even 64 bits become 0.
fn to_u32(v: f32) -> u32 {
    if v >= -9.223_372e18 && v < 9.223_372e18 {
        v as i64 as u32
    } else {
        0
    }
}

/// `stat_Stop`: `times` are the seconds each frame took, `frames` were drawn in `total` seconds. Long
/// demos are smoothed over half a second.
pub fn rates(times: &[f32], frames: u32, total: f32) -> Rates {
    let average = frames as f32 / total;
    let mut r = Rates { average, min: f32::MAX, max: f32::MIN, middle: 0.0 };
    let window = (to_u32(average).max(10) / 2).max(16);
    let mut count = |fps: f32| {
        if fps < r.min {
            r.min = fps;
        }
        if fps > r.max {
            r.max = fps;
        }
        r.middle += fps;
    };
    let n = times.len();
    if n > window.wrapping_mul(4) as usize {
        let window = window as usize;
        for run in times.windows(window).skip(2) {
            count(window as f32 / run.iter().fold(0.0, |a, b| a + b));
        }
        r.middle /= (n - 1 - window + 1) as f32;
    } else {
        times.iter().skip(1).for_each(|t| count(1.0 / t));
        r.middle /= n.wrapping_sub(1) as f32;
    }
    r
}

/// What a demo plays
#[derive(Debug, Default)]
enum Path {
    /// The file could not be read.
    #[default]
    Nothing,
    Motion(Motion, Clock),
    /// Views, one after the other
    Keys(Vec<Matrix>, Playback),
}

/// What became of a frame of a demo
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Over = 0,
    GoesOn = 1,
    /// The motion starts again.
    Again = 2,
    /// There is nothing to play.
    Nothing = 3,
}

/// The camera: `p`, `d` and `n` of `SCamEffectorInfo`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub at: Vec3,
    pub direction: Vec3,
    pub up: Vec3,
}

impl Look {
    fn new(m: &Matrix) -> Look {
        Look { at: m.c, direction: m.k, up: m.j }
    }
}

/// A demo that is played (`CDemoPlay`)
#[derive(Debug, Default)]
pub struct Demo {
    path: Path,
    /// How long each view lasts
    seconds: f32,
    cycles: u32,
    /// How long each frame took
    times: Vec<f32>,
}

impl Demo {
    pub fn new(seconds: f32, cycles: u32) -> Demo {
        Demo { seconds, cycles: cycles.max(1), ..Default::default() }
    }

    /// Plays the motion of an `.anm` file. A file that cannot be read rests at the origin.
    pub fn load_motion(&mut self, data: &[u8]) -> u32 {
        let loaded = Motion::load(data);
        let mut clock = Clock::default();
        loaded.motion.start_clock(&mut clock);
        clock.play();
        self.path = Path::Motion(loaded.motion, clock);
        loaded.faults
    }

    /// Plays the views of a file, and returns their number. None if it holds something else.
    pub fn load_keys(&mut self, data: &[u8]) -> Option<usize> {
        let (views, rest) = data.as_chunks::<64>();
        if !rest.is_empty() {
            return None;
        }
        // SAFETY: a matrix is 16 floats, and any bits are one.
        let keys: Vec<Matrix> = views.iter().map(|v| unsafe { core::ptr::read_unaligned(v.as_ptr().cast()) }).collect();
        let count = keys.len();
        if count > 0 {
            self.path = Path::Keys(keys, Playback { time: 0.0, cycles: self.cycles });
        }
        Some(count)
    }

    /// `ProcessCam`. A demo of views changes `view`, a motion does not.
    pub fn step(&mut self, dt: f32, view: &mut Matrix, look: &mut Look, faults: &mut u32) -> Step {
        match &mut self.path {
            Path::Nothing => Step::Nothing,
            Path::Motion(motion, clock) => {
                let (at, angles) = motion.at(clock.current, faults);
                clock.update(dt, 1.0, true);
                *look = Look::new(&place(at, angles));
                if clock.wrapped != 0 {
                    Step::Again
                } else {
                    Step::GoesOn
                }
            }
            Path::Keys(keys, playback) => {
                if !playback.step(keys, self.seconds, dt, view) {
                    return Step::Over;
                }
                *look = Look::new(&view.invert());
                Step::GoesOn
            }
        }
    }
}

// ---- the free camera that records a demo --------------------------------------------------------

/// What a script or a console command wants the camera to be at next: `force_position` and
/// `force_direction`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Forced {
    pub set: u32,
    pub to: Vec3,
}

/// `XrRsFreeCamera`: the numbers of `CDemoRecord`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FreeCamera {
    pub camera: Matrix,
    /// Heading, pitch, bank
    pub angles: Vec3,
    pub at: Vec3,
    /// Where the player stands
    pub actor: Vec3,
    /// The height below which the camera may not go
    pub ground: f32,
    /// `m_vT` and `m_vR`: what the keys and the mouse want
    pub push: Vec3,
    pub turn: Vec3,
    pub velocity: Vec3,
    pub spin: Vec3,
}

impl FreeCamera {
    /// The constructor. Starts from the view of the player, or 3 m behind it.
    pub fn new(view: &Matrix, behind: bool) -> Self {
        let mut camera = view.invert();
        let yaw = Vec3::new(camera.k.x, 0.0, camera.k.z).normalize_safe();
        // Rounding can leave a part of a direction a little over 1.
        let one = |part: f32| clamp(part, -1.0, 1.0);
        let heading = if yaw.x < 0.0 { acosf(one(yaw.z)) } else { 2.0 * PI - acosf(one(yaw.z)) };
        camera.k = camera.k.normalize_safe();
        let actor = camera.c;
        if behind {
            camera.c = actor.add(camera.k.mul(-3.0));
        }
        FreeCamera {
            camera,
            angles: Vec3::new(heading, asinf(one(camera.k.y)), 0.0),
            at: camera.c,
            actor,
            ground: actor.y - 1.0,
            ..Default::default()
        }
    }

    /// The last part of `ProcessCam`. `boundary` is how far from the player the camera may go. The
    /// direction that scripts read is the place, as in the C++.
    pub fn fly(
        &mut self,
        dt: f32,
        speed: f32,
        turn_speed: f32,
        boundary: Option<f32>,
        place: &mut Forced,
        direction: &mut Forced,
    ) {
        let before = self.at;
        self.velocity = self.velocity.lerp(self.push, 0.3);
        self.spin = self.spin.lerp(self.turn, 0.3);
        let push = self.velocity.mul(dt * speed);
        let turn = self.spin.mul(dt * turn_speed);
        self.angles.x -= turn.y;
        self.angles.y -= turn.x;
        self.angles.z += turn.z;
        if place.set != 0 {
            self.at = place.to;
            place.set = 0;
        } else {
            place.to = self.at;
        }
        if direction.set != 0 {
            self.angles = direction.to;
            direction.set = 0;
        } else {
            direction.to = self.at;
        }

        for (axis, by) in [(self.camera.k, push.z), (self.camera.i, push.x), (self.camera.j, push.y)] {
            self.at = self.at.add(axis.normalize_safe().mul(by));
        }
        if let Some(limit) = boundary {
            let off = self.at.sub(self.actor).abs();
            let below = self.at.y < self.ground;
            if off.x > limit {
                self.at.x = before.x;
            }
            if off.y > limit || below {
                self.at.y = before.y;
            }
            if off.z > limit {
                self.at.z = before.z;
            }
        }

        self.camera = Matrix::from_hpb(self.angles.x, self.angles.y, self.angles.z);
        self.camera.c = self.at;
        self.push = Vec3::ZERO;
        self.turn = Vec3::ZERO;
    }
}

/// `IR_OnKeyboardHold`: which way a key pushes and turns the camera, by its DirectInput number.
pub fn key(dik: i32) -> (Vec3, Vec3) {
    const O: Vec3 = Vec3::ZERO;
    let push = |x, y| (Vec3::new(x, y, 0.0), O);
    let turn = |x, y, z| (O, Vec3::new(x, y, z));
    match dik {
        0x1e | 0x4f | 0xcb => push(-1.0, 0.0),     // A, 1, left
        0x20 | 0x51 | 0xcd => push(1.0, 0.0),      // D, 3, right
        0x1f => push(0.0, -1.0),                   // S
        0x11 => push(0.0, 1.0),                    // W
        0x50 => turn(-1.0, 0.0, 0.0),              // 2
        0x48 => turn(1.0, 0.0, 0.0),               // 8
        0x12 | 0x4d => turn(0.0, 1.0, 0.0),        // E, 6
        0x10 | 0x4b => turn(0.0, -1.0, 0.0),       // Q, 4
        0x2e | 0x49 => turn(0.0, 0.0, -2.0),       // C, 9
        0x2c | 0x47 => turn(0.0, 0.0, 2.0),        // Z, 7
        _ => (O, O),
    }
}

/// `IR_OnMouseMove`
pub fn mouse(dx: i32, dy: i32, inverted: bool) -> Vec3 {
    if dx == 0 && dy == 0 {
        return Vec3::ZERO;
    }
    let sign = if inverted { -1.0 } else { 1.0 };
    Vec3::new(0.0 + sign * dy as f32 * 0.5 * (3.0 / 4.0), 0.0 + dx as f32 * 0.5, 0.0)
}

/// `IR_OnMouseHold`: the left button goes forward, the right one back.
pub fn button(which: i32) -> Vec3 {
    let z = match which {
        0 => 1.0,
        1 => -1.0,
        _ => 0.0,
    };
    Vec3::new(0.0, 0.0, z)
}

// ---- pictures of the level from above -----------------------------------------------------------

/// `GetLM_BBox`: a quarter of the level, or all of it.
pub fn quarter(b: &Box3, part: i32) -> Box3 {
    let mut b = *b;
    let half_x = b.min.x + (b.max.x - b.min.x) / 2.0;
    let half_z = b.min.z + (b.max.z - b.min.z) / 2.0;
    if (0..4).contains(&part) {
        *(if part & 1 == 0 { &mut b.max.x } else { &mut b.min.x }) = half_x;
        *(if part < 2 { &mut b.min.z } else { &mut b.max.z }) = half_z;
    }
    b
}

/// `setup_lm_screenshot_matrices`: the place of the camera, the view and the projection.
pub fn from_above(b: &Box3) -> (Vec3, Matrix, Matrix) {
    let at = b.center();
    let view = Matrix::camera_dir(at, Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
    let b = b.xform(&view);
    (at, view, Matrix::projection_ortho(b.max.x - b.min.x, b.max.y - b.min.y, b.min.z, b.max.z))
}

// ---- a demo in the game --------------------------------------------------------------------------

/// `CDemoPlay` with its clocks
pub struct Play {
    demo: Demo,
    /// When frames began to be counted, and the number of the first
    since: Option<(Instant, u32)>,
    last: Instant,
}

/// The views in this file, or if its name has no ending, a motion of the level or the game. Returns the faults of the motion.
fn load(demo: &mut Demo, name: &[u8]) -> Option<u32> {
    let files = game::files();
    // As the C++ had it: only a name without an ending can be that of a motion.
    let motion = if name.contains(&b'.') { b".anm" } else { name };
    if let Some(path) = files.find(&[c"$level$", c"$game_anims$"], motion) {
        let file = files.open(&path)?;
        return Some(demo.load_motion(chunk_of_motion(&file)?));
    }
    let count = files.open(name).and_then(|file| demo.load_keys(&file))?;
    say(format!("~ Total key-frames: {count}"));
    Some(0)
}

impl Play {
    /// `cycles`: how often it is shown
    pub(crate) fn new(name: &[u8], cycles: u32) -> Box<Self> {
        say([b"*** Playing demo: ", name].concat());
        execute("hud_weapon 0");
        if is(Ask::IsBenchmark) {
            execute("hud_draw 0");
        }
        let mut demo = Demo::new(1.0, cycles);
        if let Some(faults) = load(&mut demo, name) {
            crate::motion::say_faults(faults);
            // SAFETY: this is the main thread.
            unsafe { engine_device::hide(50, true, false) };
        }
        Box::new(Play { demo, since: None, last: Instant::now() })
    }

    /// `ProcessCam`. `None`: it is over. False: the pictures that nobody sees are not over yet.
    pub(crate) fn frame(&mut self, dt: f32, c: &mut Camera) -> Option<bool> {
        // SAFETY: the device stays, and this is the main thread.
        let (hidden, view) = unsafe { ((*data()).hidden_left, &mut *(&raw mut (*data()).numbers.view)) };
        if hidden != 0 {
            return Some(false);
        }
        if self.since.is_none() {
            self.count_from_now();
        }
        self.demo.times.push(self.last.elapsed().as_secs_f32());
        self.last = Instant::now();

        let (mut look, mut faults) = (Look::default(), 0);
        let step = self.demo.step(dt, view, &mut look, &mut faults);
        crate::motion::say_faults(faults);
        match step {
            Step::Nothing | Step::Over => return None,
            Step::Again => {
                self.tell_rates();
                self.count_from_now();
            }
            Step::GoesOn => {}
        }
        (c.at, c.dir, c.up) = (look.at, look.direction, look.up);
        Some(true)
    }

    /// `stat_Start`
    fn count_from_now(&mut self) {
        std::thread::sleep(std::time::Duration::from_millis(1));
        self.last = Instant::now();
        self.since = Some((self.last, frame()));
        self.demo.times.clear();
    }

    /// `stat_Stop`
    fn tell_rates(&mut self) {
        let Some((since, first)) = self.since.take() else { return };
        let r = rates(&self.demo.times, frame().wrapping_sub(first), since.elapsed().as_secs_f32());
        say(format!("* [DEMO] FPS: average[{:.6}], min[{:.6}], max[{:.6}], middle[{:.6}]", r.average, r.min, r.max, r.middle));
        if is(Ask::IsBenchmark) {
            let name = crate::benchmark::name();
            let name = [if name.is_empty() { b"benchmark" } else { &name[..] }, b".result"].concat();
            write(&path(c"$app_data_root$", &name), result(&r, &self.demo.times).as_bytes());
            execute("quit");
        }
    }
}
/// The file with the result of a benchmark
fn result(r: &Rates, times: &[f32]) -> String {
    let mut text = String::from("[general]\r\n");
    for (name, v) in [("average", r.average), ("max", r.max), ("middle", r.middle), ("min", r.min), ("renderer", 9.0)] {
        text += &format!("        {name:<32} = {v:.6}\r\n");
    }
    text += "\r\n[per_frame_stats]\r\n";
    for (i, time) in times.iter().enumerate().skip(1) {
        text += &format!("        {:<32} = {:.6}\r\n", format!("{i:07}"), 1.0 / time);
    }
    text
}
fn frame() -> u32 {
    // SAFETY: the device stays.
    unsafe { (*data()).frame }
}
impl Drop for Play {
    fn drop(&mut self) {
        self.tell_rates();
        execute("hud_weapon 1");
        if is(Ask::IsBenchmark) {
            execute("hud_draw 1");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Forced>(), size_of::<FreeCamera>(), size_of::<Playback>(), size_of::<Rates>()], [16, 152, 8, 16]);
    }

    #[test]
    fn plays_the_key_frames_and_starts_again() {
        let keys: Vec<Matrix> = (0..3).map(|i| Matrix { c: Vec3::new(i as f32, 0.0, 0.0), ..Matrix::IDENTITY }).collect();
        let mut p = Playback { time: 0.0, cycles: 2 };
        let mut view = Matrix::IDENTITY;
        assert!(p.step(&keys, 1.0, 0.0, &mut view));
        assert_eq!(view.c.x, 1.0); // the curve starts at the second key
        assert!(p.step(&keys, 1.0, 3.5, &mut view));
        assert_eq!((p.time, p.cycles), (0.0, 1));
        assert!(!p.step(&keys, 1.0, 3.5, &mut view));
        // A frame that lasts no time
        assert!(!Playback { time: 0.0, cycles: 1 }.step(&keys, 0.0, -1.0, &mut view) || view.c.is_valid());
    }

    #[test]
    fn frame_rates() {
        let r = rates(&[9.0, 0.5, 0.25], 3, 1.0);
        assert_eq!(r, Rates { average: 3.0, min: 2.0, max: 4.0, middle: 3.0 });
        assert_eq!(rates(&[0.5; 100], 100, 50.0).min, 2.0);
        rates(&[], 0, 0.0);
    }

    #[test]
    fn stays_near_the_player() {
        let mut c = FreeCamera::new(&Matrix::IDENTITY, false);
        let (mut a, mut b) = (Forced::default(), Forced::default());
        c.push = Vec3::new(0.0, 0.0, 1.0);
        c.fly(1.0, 100.0, 1.0, None, &mut a, &mut b);
        assert_eq!((c.at.z, c.push), (30.000002, Vec3::ZERO));
        c.push = Vec3::new(0.0, 0.0, 1.0);
        c.fly(1.0, 100.0, 1.0, Some(40.0), &mut a, &mut b);
        assert_eq!(c.at.z, 30.000002);
    }
}

//! The numbers of `rs_stats`: how long each part of a frame took, smoothed over some frames, and the page that shows
//! them. Port of `src/xrEngine/Stats.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::core_math::shown_time;
use crate::engine_cpp::{self as cpp, now, the};
use crate::engine_device::data;
use crate::engine_settings::{flags, psDeviceFlags};
use crate::graphics::renderer;
use crate::math::{Vec2, EPS_S};
use crate::sound::engine::sounds::Stats as Sounds;
use crate::text_and_console::game_font::GameFont;
use crate::text_and_console::settings::Setting;
use crate::weather_config::Section;
use core::ffi::{c_char, c_void, CStr};
use std::fmt::Arguments;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `XrRsStats`: smoothed over some frames
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    fps: f32,
    /// If only the renderer counted
    render_fps: f32,
    /// Millions of triangles in a second
    triangles: f32,
    /// Calls of the memory manager in a frame
    memory: f32,
}

impl Stats {
    /// `seconds`: from the picture before this one, if there was one in the last frame. `render_ms` is how long the renderer took.
    fn frame(&mut self, seconds: Option<f64>, render_ms: f32, triangles: u32, memory_calls: f32) {
        const NEW: f32 = 0.3;
        const OLD: f32 = 1.0 - NEW;
        if let Some(seconds) = seconds {
            self.fps = (1.0 / seconds) as f32;
        }
        if render_ms > EPS_S {
            self.triangles = OLD * self.triangles + NEW * triangles as f32 / (render_ms * 1000.0);
            self.render_fps = OLD * self.render_fps + NEW * 1000.0 / render_ms;
        }
        self.memory = if memory_calls > self.memory { memory_calls } else { 0.9 * self.memory + 0.1 * memory_calls };
    }
}

/// `CStatTimer` (`src/xrCore/FTimer.h`): how long something took in a frame, and how often it was done
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timer {
    began: u64,
    ticks: u64,
    ms: f32,
    count: u32,
}

/// `CStats` (`src/xrEngine/Stats.h`): all that is counted. C++ and Rust write to it where the work is done, each part in one thread.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Counted {
    pub engine: Timer,
    pub scheduler: Timer,
    pub clients: Timer,
    pub physics: Timer,
    pub collision: Timer,
    pub solver: Timer,
    pub think: Timer,
    pub path: Timer,
    pub vision: Timer,
    pub vision_query: Timer,
    pub vision_rays: Timer,
    pub render: Timer,
    pub occlusion: Timer,
    pub details_seen: Timer,
    pub details_drawn: Timer,
    pub wallmarks: Timer,
    pub sound: Timer,
    pub input: Timer,
    pub net_received: Timer,
    pub net_sent: Timer,
    pub net_server: Timer,
    pub test_0: Timer,
    pub test_1: Timer,
    pub scheduler_load: f32,
    pub crows: u32,
    pub active: u32,
    pub objects: u32,
    pub wallmarks_static: u32,
    pub wallmarks_dynamic: u32,
    pub wallmark_triangles: u32,
}
const TIMERS: usize = 23;
const _: () = assert!(size_of::<Counted>() == TIMERS * size_of::<Timer>() + 7 * 4 + 4);

#[no_mangle]
#[allow(non_upper_case_globals)]
// SAFETY: all zeros are times and numbers.
pub static xr_rs_counted: Setting<Counted> = Setting::new(unsafe { core::mem::zeroed() });

/// What is counted. Who counts beside others only loses a bit of time.
pub(crate) fn counted() -> *mut Counted {
    xr_rs_counted.as_ptr()
}
/// All of the times
fn timers() -> &'static mut [Timer] {
    // SAFETY: they are the first of it. Who counts beside this only loses a bit of time.
    unsafe { core::slice::from_raw_parts_mut(xr_rs_counted.as_ptr().cast(), TIMERS) }
}

/// Something that is timed until [`Timing::end`]
pub(crate) struct Timing(&'static mut Timer);
pub(crate) fn begin(which: impl FnOnce(&'static mut Counted) -> &'static mut Timer) -> Timing {
    // SAFETY: as in `timers`
    let timer = which(unsafe { &mut *xr_rs_counted.as_ptr() });
    timer.start();
    Timing(timer)
}
impl Timing {
    pub fn end(self) {
        self.0.stop();
    }
}
/// The whole of a frame before its picture, and the picture
pub(crate) fn engine() -> &'static mut Timer {
    // SAFETY: as in `timers`
    unsafe { &mut (*xr_rs_counted.as_ptr()).engine }
}
pub(crate) fn render() -> &'static mut Timer {
    // SAFETY: as in `timers`
    unsafe { &mut (*xr_rs_counted.as_ptr()).render }
}

fn is_counting() -> bool {
    // SAFETY: it stays.
    unsafe { *the().gathers != 0 }
}
impl Timer {
    pub fn start(&mut self) {
        if is_counting() {
            self.count += 1;
            self.began = now();
        }
    }
    pub fn stop(&mut self) {
        if is_counting() {
            self.ticks += now().wrapping_sub(self.began).wrapping_sub(the().counter().overhead);
        }
    }
    pub fn begin_anew(&mut self) {
        self.ticks = 0;
    }
}

struct Lines<'a>(&'a mut GameFont);
impl Lines<'_> {
    fn say(&mut self, text: Arguments) {
        self.0.write(text.to_string().as_bytes());
    }
    fn space(&mut self) {
        self.0.skip(1.0);
    }
    fn renderer(&mut self, part: u32) {
        unsafe extern "C-unwind" fn line(font: *mut c_void, text: *const c_char) {
            (*font.cast::<GameFont>()).write(CStr::from_ptr(text).to_bytes());
        }
        // SAFETY: the font is used only here.
        unsafe { crate::graphics::backend::xr_rs_drawn_stats(part, (&raw mut *self.0).cast(), line) }
    }
}

/// `CStats::Show`, the part for `rs_stats`
fn page(s: &Stats, t: &Counted, sounds: &Sounds, clock_reads: u32, font: &mut GameFont) {
    let mut p = Lines(font);
    macro_rules! say {
        ($($a:tt)*) => { p.say(format_args!($($a)*)) };
    }

    say!("FPS/RFPS:    {:5.1}/{:5.1}", s.fps, s.render_fps);
    say!("TPS:         {:2.2} M", s.triangles);
    p.renderer(1);
    p.renderer(3);
    p.space();

    let of_engine = |ms: f32| if t.engine.ms > 0.0 { 100.0 * ms / t.engine.ms } else { 0.0 };
    say!("*** ENGINE:  {:2.2}ms", t.engine.ms);
    say!("Memory:      {:2.2}a", s.memory);
    say!("uClients:    {:2.2}ms, {:2.1}%", t.clients.ms, of_engine(t.clients.ms));
    say!("  Objects:   crow[{}] active[{}] total[{}]", t.crows, t.active, t.objects);
    say!("uSheduler:   {:2.2}ms, {:2.1}%", t.scheduler.ms, of_engine(t.scheduler.ms));
    say!("uSheduler_L: {:2.2}ms", t.scheduler_load);
    say!("Physics:     {:2.2}ms, {:2.1}%", t.physics.ms, of_engine(t.physics.ms));
    say!("  collider:  {:2.2}ms", t.collision.ms);
    say!("  solver:    {:2.2}ms, {}", t.solver.ms, t.solver.count);
    say!("aiThink:     {:2.2}ms, {}", t.think.ms, t.think.count);
    say!("  aiPath:    {:2.2}ms, {}", t.path.ms, t.path.count);
    say!("aiVision:    {:2.2}ms, {}", t.vision.ms, t.vision.count);
    say!("  Query:     {:2.2}ms", t.vision_query.ms);
    say!("  RayCast:   {:2.2}ms", t.vision_rays.ms);
    p.space();

    say!("*** RENDER:  {:2.2}ms", t.render.ms);
    say!("  HOM:       {:2.2}ms, {}", t.occlusion.ms, t.occlusion.count);
    say!("  DT_Vis:    {:2.2}ms", t.details_seen.ms);
    say!("  DT_Render: {:2.2}ms", t.details_drawn.ms);
    say!("  Wallmarks: {:2.2}ms, {}/{} - {}", t.wallmarks.ms, t.wallmarks_static, t.wallmarks_dynamic, t.wallmark_triangles);
    p.space();
    say!("*** SOUND:   {:2.2}ms", t.sound.ms);
    say!("  TGT/SIM/E: {}/{}/{}", sounds.rendered, sounds.sounds, sounds.events);
    say!("  HIT/MISS:  {}/{}", sounds.cache_hits, sounds.cache_misses);
    p.space();
    say!("Input:       {:2.2}ms", t.input.ms);
    p.space();
    say!("netClientRecv:   {:2.2}ms, {}", t.net_received.ms, t.net_received.count);
    say!("netClientSend:   {:2.2}ms, {}", t.net_sent.ms, t.net_sent.count);
    say!("netServer:   {:2.2}ms, {}", t.net_server.ms, t.net_server.count);
    p.space();
    p.space();
    for (number, test) in [&t.test_0, &t.test_1].into_iter().enumerate() {
        say!("TEST {number}:      {:2.2}ms, {}", test.ms, test.count);
    }
    p.space();
    say!("qpc[{:3}]", clock_reads);
    p.space();
    p.renderer(4);
}

/// What the page keeps from frame to frame
struct Shown {
    font: Option<GameFont>,
    stats: Stats,
    /// What `system.ltx` wants to be told for 1000 of 2000 frames
    evaluation: Vec<Vec<u8>>,
    /// The last frame that was counted, and when, in ticks
    last: u32,
    last_time: u64,
}
static SHOWN: Mutex<Shown> =
    Mutex::new(Shown { font: None, stats: Stats { fps: 30.0, render_fps: 30.0, triangles: 0.0, memory: 0.0 }, evaluation: vec![], last: u32::MAX, last_time: 0 });

fn shown() -> MutexGuard<'static, Shown> {
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `CStats::OnDeviceCreate`: there is a picture to write on.
pub(crate) fn picture_comes() {
    // SAFETY: the settings are there before the picture and stay longer.
    let settings = unsafe { &*cpp::settings() };
    let font = GameFont::of_section(settings, c"stat_font", true, false);
    let lines = settings.lines();
    let evaluation = Section::new(&lines, c"evaluation");
    let evaluation = [c"line1", c"line2", c"line3"].map(|line| {
        let text = evaluation.ask_text(line, true).unwrap_or_default().to_bytes();
        text.strip_prefix(b"\"").and_then(|t| t.strip_suffix(b"\"")).unwrap_or(text).to_vec()
    });
    let mut shown = shown();
    (shown.font, shown.evaluation) = (Some(font), evaluation.to_vec());
}
pub(crate) fn picture_goes() {
    shown().font = None;
}

/// `CStats::Show`: once in a frame, at the end of its picture. Counting starts anew.
/// # Safety
/// Only the thread that draws, between the begin and the end of a picture
pub(crate) unsafe fn show() {
    let d = data();
    let number = (*d).frame;
    let mut all = shown();
    let shown = &mut *all;
    let before = core::mem::replace(&mut shown.last, number);
    if before == number {
        return;
    }
    let per_second = the().counter().per_second;
    // By the real clock: that of the game can be paused, and a frame of it has a longest length.
    let time = now();
    let last_time = core::mem::replace(&mut shown.last_time, time);
    let seconds = (number == before.wrapping_add(1) && last_time != 0 && time > last_time).then(|| (time - last_time) as f64 / per_second as f64);
    timers().iter_mut().for_each(|t| t.ms = shown_time(t.ms, t.ticks, per_second));

    let counted = xr_rs_counted.get();
    let reads = cpp::reads();
    let sounds = crate::sound::engine::game::counts();
    let triangles = if counted.render.ms > EPS_S { crate::graphics::backend::Renderer::game().triangles_drawn() } else { 0 };
    shown.stats.frame(seconds, counted.render.ms, triangles, reads[0] as f32);

    let is_active = (*d).is_active != 0;
    if let Some(font) = &mut shown.font {
        let height = (*d).size[1] as f32;
        let small = 0.01 * height;
        if (*d).frame % 2000 < 1000 {
            font.pen.color = 0xffff_ffff;
            font.pen.at = Vec2::new(0.0, 0.0);
            if is_active {
                shown.evaluation.iter().for_each(|line| font.write(line));
            }
            font.draw();
        }
        let flags = psDeviceFlags.get();
        if flags & flags::rsStatistic != 0 {
            (font.pen.height, font.pen.color, font.pen.at) = (small, 0xffff_ffff, Vec2::new(0.0, 0.0));
            if is_active {
                page(&shown.stats, &counted, &sounds, reads[1], font);
                // Beside as many letters as the longest line has
                font.pen.at = Vec2::new(64.0 * font.font().byte_width(b'0'), 0.0);
                renderer::show_lamps(|line: String| font.write(line.as_bytes()));
            }
            font.draw();
        }
        if flags & flags::rsCameraPos != 0 {
            let p = (*d).numbers.position;
            (font.pen.height, font.pen.color, font.pen.at) = (0.02 * height, 0xffff_ffff, Vec2::new(10.0, 600.0));
            if is_active {
                font.write(format!("CAMERA POSITION:  [{:3.2},{:3.2},{:3.2}]", p.x, p.y, p.z).as_bytes());
            }
            font.draw();
            font.pen.height = small;
        }
    }
    timers().iter_mut().for_each(|t| (t.ticks, t.count) = (0, 0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothed_numbers() {
        let mut s = Stats { fps: 0.0, render_fps: 0.0, triangles: 0.0, memory: 10.0 };
        s.frame(None, 0.0, 1, 0.0);
        assert_eq!((s.fps, s.memory), (0.0, 9.0));
        s.frame(Some(0.5), 0.0, 1, 20.0);
        assert_eq!((s.fps, s.triangles, s.memory), (2.0, 0.0, 20.0));
    }
}

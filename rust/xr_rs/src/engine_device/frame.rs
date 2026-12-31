//! What a frame does, step by step, and the time around all frames.

use super::*;
use crate::the_level;
use crate::engine_settings::{flags, ps_framelimiter, psCamAttachedFOV, psDeviceFlags, psHUD_FOV};
use crate::frame_calls;
use crate::frame_numbers::{xr_rs_frame_matrices, Asked};
use crate::frame_order::{self, Step};
use crate::frame_time::{frame_length, long_enough, xr_rs_time_step, xr_rs_time_step_constant};
use crate::game_settings::{mt_calc_bones, psCAM_ATTACHED_FOV, psLua_ParallelGC, psLua_ParallelGC_debug};
use crate::game_window::{self, xr_rs_window_time_of_picture};
use crate::graphics::settings::ps_ssfx_grass_interactive;
use crate::monitor_list;
use crate::reactions::shown;
use core::sync::atomic::AtomicU64;
use core::time::Duration;
use std::sync::Mutex;
use std::time::Instant;

/// `R_VIEWPORT_NEAR`
const NEAR: f32 = 0.005;
// `XrRsLatencyMark`
const DRAWING_BEGINS: u32 = 2;
const DRAWING_ENDS: u32 = 3;

/// Nothing is drawn in this frame.
static IS_SKIPPED: AtomicBool = AtomicBool::new(false);

/// One frame. It can start another one inside, as the loading screen does.
pub(super) unsafe fn go() {
    let list = |job| the().list(if job == frame_order::Job::CallRender { List::Render } else { List::Frame });
    // Whether the page that shows how long a frame takes wants to know it of this one
    let mut records = false;
    frame_order::go(&mut |step| take(step, &mut records), &list, &beside::TASKS);
}

/// Does a step and answers its question.
unsafe fn take(step: Step, records: &mut bool) -> bool {
    let (h, d) = (the(), data());
    let record = h.record;
    match step {
        Step::NewFrame => {
            card::latency_frame();
            ALIVE.store(now(), Relaxed);
            return (*d).is_ready != 0;
        }
        Step::NotReady => std::thread::sleep(Duration::from_millis(100)),
        Step::Count => {
            crate::engine_core::profiler::end_frame();
            *h.gathers = (psDeviceFlags.get() & flags::rsStatistic != 0) as i32;
            return the_level::is_loading();
        }
        Step::Loading => {
            // The page leaves out frames in which something is loaded.
            *h.records = false;
            during(During::Loading, || the_level::load_step());
            during(During::LoadingPicture, || loading_screen::draw());
        }
        Step::DeferredModels => card::delete_models(),
        Step::BeforeRender => during(During::BeforePicture, || {
            crate::attached::life::delete_going();
            crate::object_lists::before_picture();
            card::before_picture()
        }),
        Step::World => {
            // From here to the next one it stays as it is: the page changes it in one of the calls that follow.
            if *h.records {
                (*record).start = now();
            }
            during(During::World, || world_begins());
        }
        Step::WorldDone => {
            crate::shader_bus_ffi::latch_late();
            *h.was_loaded = 1;
            stats::engine().stop();
            *records = *h.records;
            return crate::persistent::is_there();
        }
        Step::Particles => during(During::Particles, || shown::xr_rs_shown_frame()),
        Step::Matrices => {
            if (*d).hidden_left != 0 {
                *h.records = false;
            }
            during(During::Matrices, || matrices());
        }
        Step::StartParallelRender => return mt_calc_bones.get() != 0,
        Step::Latency => {
            *h.is_drawing = true;
            *h.script_steps = 0;
            if card::latency_is_on() {
                card::latency_sleep();
            }
        }
        Step::AllStarted => {
            if *records {
                (*record).cap[0] = now();
            }
            return ps_framelimiter.get() != 0 || is(Ask::IsPaused) || is(Ask::InMenu);
        }
        Step::Limiter => during(During::Limiter, || wait_for_length()),
        Step::OpenPicture => {
            if *records {
                (*record).cap[1] = now();
            }
            card::latency_mark(DRAWING_BEGINS);
            stats::render().start();
            IS_SKIPPED.store(true, Relaxed);
            return (*d).is_active != 0;
        }
        Step::BeginPicture => {
            if is_hidden() {
                std::thread::sleep(Duration::from_millis(33));
                return false;
            }
            let draws = begin();
            IS_SKIPPED.store(!draws, Relaxed);
            return draws;
        }
        // Only the tasks or the objects of its list
        Step::StartPreRender | Step::StartBones | Step::Bones | Step::StartGame | Step::Draw => {}
        Step::Drawn => return psDeviceFlags.get() & (flags::rsCameraPos | flags::rsStatistic) != 0,
        Step::ShowNumbers => during(During::Numbers, || during(During::Statistics, || stats::show())),
        Step::EndPicture => end(),
        Step::ClosePicture => {
            // It was shown in the middle of this.
            stats::render().begin_anew();
            stats::render().stop();
            card::latency_mark(DRAWING_ENDS);
            *h.is_drawing = false;
        }
        Step::Wait => {
            if *records {
                (*record).join[0] = now();
            }
        }
        Step::AfterWait => {
            // `OnFrameSkipped`: the game wrote texts meanwhile, which only a picture takes away.
            if IS_SKIPPED.load(Relaxed) {
                crate::interface::screen::forget_texts();
            }
            if *records {
                (*record).join[1] = now();
                (*record).frame = (*d).frame;
            }
            if psLua_ParallelGC_debug.get() != 0 && psLua_ParallelGC.get() != 0 {
                beside::say_script_memory(*h.script_steps);
            }
            return (*d).is_active != 0;
        }
        Step::Rest => std::thread::sleep(Duration::from_millis(1)),
    }
    false
}

/// Before the objects that do something in each frame are called
unsafe fn world_begins() {
    let (h, d) = (the(), data());
    if game_window::monitors_changed() {
        monitor_list::refresh();
    }
    (*d).frame = (*d).frame.wrapping_add(1);
    *h.frame_of_core = (*d).frame;
    crate::gpu::renderdoc::xr_rs_renderdoc_look();
    (*d).time_continual = cpp::time(Which::Real).wrapping_sub(game_window::time_away());

    if psDeviceFlags.get() & flags::rsConstantFPS != 0 {
        xr_rs_time_step_constant(&mut (*d).time);
    } else {
        // When the clocks are read
        let last = clock_of(Which::Frame);
        let mut at = [now(), 0, 0];
        (*device()).clocks.frame.start();
        at[1] = now();
        at[2] = now();
        xr_rs_time_step(&mut (*d).time, &last, &clock_of(Which::Game), &at, is(Ask::IsPaused) as i32, &h.counter());
    }
    stats::engine().start();
    crate::shader_bus_ffi::latch();
}

/// Matrices, and in a picture that nobody sees the camera, which turns once round
unsafe fn matrices() {
    let (h, d) = (the(), data());
    let n = &raw mut (*d).numbers;
    let (far, _, wind) = crate::environment::seen_from_afar().unwrap_or_default();
    let asked = Asked {
        precache_left: (*d).hidden_left,
        precache_total: *h.hidden_total,
        fov_hud: psHUD_FOV.get() * 83.0,
        fov_cam: psCamAttachedFOV.get() * psCAM_ATTACHED_FOV.get(),
        near: NEAR,
        far,
        wind,
    };
    xr_rs_frame_matrices(n, &asked);
    card::camera(&(*n).view, &(*n).project, false);
    card::camera(&(*n).view_prev, &(*n).project_prev, true);

    // Where the grass was bent in the last picture. Place 0 is the camera's.
    let bent = crate::grass::game();
    let (grass, places, directions) = (&(*bent).drawn, &mut (*bent).places_before, &mut (*bent).directions_before);
    let eye = (*n).position;
    places[0] = Vec4::new(eye.x, eye.y, eye.z, -1.0);
    directions[0] = Vec4::new(0.0, -99.0, 0.0, 1.0);
    let used = ps_ssfx_grass_interactive.get()[1] + 1.0;
    for i in (1..16).take_while(|&i| (i as f32) < used) {
        let (at, to) = (grass.at[i].0, grass.direction[i].0);
        places[i] = Vec4::new(at.x, at.y, at.z, grass.radius_now[i]);
        directions[i] = Vec4::new(to.x, to.y, to.z, grass.strength[i]);
    }
    // `CaptureGrassBenders`: before the game goes on beside the drawing
    (*bent).drawn = (*bent).now;
    crate::math::matrix::xr_rs_matrix_inverse(&mut *h.seen_to_world, &(*n).full);
}

/// The frame gets the shortest length that the player wants, or that of a picture of the monitor.
unsafe fn wait_for_length() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let of_monitor = the().time_of_picture;
    if *of_monitor == 0.0 {
        *of_monitor = xr_rs_window_time_of_picture();
    }
    let shortest = frame_length(ps_framelimiter.get(), *of_monitor);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(last) = *last {
        while !long_enough(last.elapsed().as_nanos() as i64, shortest) {
            core::hint::spin_loop();
        }
    }
    *last = Some(Instant::now());
}

/// When the last frame began, in ticks
static ALIVE: AtomicU64 = AtomicU64::new(0);

/// If no frame begins for long, the log is written to its file, for whoever ends the game.
fn watch_for_freeze() {
    let per_second = the().counter().per_second;
    let look = move || loop {
        let most = if the_level::is_loading() { 25 } else { 5 };
        let is_frozen = now().saturating_sub(ALIVE.load(Relaxed)) > per_second * most;
        if is_frozen {
            crate::engine_core::say::flush();
        }
        std::thread::sleep(Duration::from_millis(if is_frozen { 5000 } else { 500 }));
    };
    // Without it the game goes on as well.
    let _ = std::thread::Builder::new().name("Freeze detecting thread".into()).spawn(look);
}

/// From the start of the game to its end
pub(super) unsafe fn run() {
    let (h, d) = (the(), data());
    *h.was_loaded = 0;
    say("Starting engine...");
    (*d).time.global_ms = 0;
    (*d).ahead = 0;
    let first = api::timeGetTime();
    while api::timeGetTime() == first {} // the begin of a tick
    let system = api::timeGetTime();
    (*d).ahead = system.wrapping_sub(cpp::time(Which::Game));

    ALIVE.store(now(), Relaxed);
    watch_for_freeze();
    crate::engine_core::threads::name_thread(c"X-RAY Primary thread");
    crate::discord::watch();
    during(During::Start, || tell(List::Start));
    crate::core_math::ffi::keep_shader_files(false);

    api::SetForegroundWindow(*h.window);
    game_window::run();

    tell(List::End);
    frame_calls::wait();
    // Before the places of all lamps go
    light(false);
}

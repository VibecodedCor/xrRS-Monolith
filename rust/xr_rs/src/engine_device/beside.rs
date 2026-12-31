//! What is done beside a frame while the main thread draws: `XRay::Engine::...Thread` of `src/xrEngine/EngineThreading.cpp`. The
//! frame waits for all of it at its end.

use super::*;
use crate::callback_lists::xr_rs_callbacks_call_all;
use crate::engine_cpp::tell_one;
use crate::engine_settings::{flags, psDeviceFlags};
use crate::frame_calls::{self, Work};
use crate::frustum::Frustum;
use crate::game_settings::{mt_Scheduler, mt_SchedulerRT, psLua_ParallelGC, psLua_ParallelGC_CallAmount};
use crate::math::Vec3;
use crate::reactions::shown;
use crate::interface::overlay;
use crate::{area, scheduler, work_lists};
use crate::script_memory::{Calls, Rounds};
use crate::things::xr_rs_players;
use core::ffi::{c_int, c_void};
use std::sync::{Mutex, PoisonError};

/// The numbers of `CRenderDevice::FrameRecord`
#[derive(Clone, Copy)]
enum Task {
    PreRender,
    ParallelRender,
    Bones,
    Game,
}
/// In the order in which a frame starts them
pub(super) const TASKS: [Work; 4] = [pre_render, parallel_render, bones, game];

/// Notes when it began and ended, if the page about the time of a frame wants to know.
unsafe fn task(which: Task, name: During, work: impl FnMut()) {
    let p = the();
    let record = *p.records;
    let note = |end: usize| {
        if record {
            (*p.record).task[which as usize][end] = now();
        }
    };
    note(0);
    during(name, work);
    note(1);
}

unsafe extern "C-unwind" fn pre_render(_: *mut c_void) {
    task(Task::PreRender, During::PreRender, || {
        if crate::persistent::is_there() {
            crate::environment::rain_falls();
            shown::xr_rs_shown_work();
        }
    });
}

unsafe extern "C-unwind" fn parallel_render(_: *mut c_void) {
    task(Task::ParallelRender, During::ParallelRender, || unsafe { card::parallel_render() });
}

/// Bones of those that can be seen, or that are so near that they may soon be, the nearest first
unsafe extern "C-unwind" fn bones(_: *mut c_void) {
    /// Metres, squared
    const NEAR: f32 = 62500.0;
    /// `STYPE_RENDERABLE`, `STYPE_RENDERABLESHADOW`, `STYPE_PARTICLE`, `STYPE_LIGHTSOURCE`
    const DRAWN: u32 = 1 | 1 << 9 | 1 << 10 | 1 << 1;
    /// Left, right, top, bottom and far
    const SIDES: u32 = 0b10_1111;
    task(Task::Bones, During::Bones, || {
        if is(Ask::IsPaused) || psDeviceFlags.get() & flags::rsDrawDynamic == 0 || !crate::the_level::is_ready() {
            return;
        }
        let n = &raw const (*data()).numbers;
        let from = (*n).position_saved;
        let mut view = Frustum::default();
        view.create_from_matrix(&(*n).full_saved, SIDES);
        // They stay until all is done.
        let mut found = vec![];
        let (Some(things), Some((_, fog, _))) = (area::things(), crate::environment::seen_from_afar()) else { return };
        if xr_rs_players[0].load(Relaxed).is_null() {
            return;
        }
        things.in_box(DRAWN, from, Vec3::splat(fog), &mut found);
        let mut all: Vec<_> = found
            .iter()
            .filter_map(|it| {
                let ball = it.body().sphere;
                let distance = from.distance_to_sqr(ball.p);
                let is_wanted = distance <= NEAR || view.test_sphere_dirty(ball.p, ball.r);
                is_wanted.then(|| card::bones_of(it)).flatten().map(|bones| (distance, bones))
            })
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, bones) in all {
            card::move_bones(bones);
        }
    });
}

/// What the game leaves for the time in which the main thread draws
unsafe extern "C-unwind" fn game(_: *mut c_void) {
    task(Task::Game, During::Game, || {
        if overlay::xr_rs_overlay_is_there() {
            during(During::Overlay, || overlay::beside_frame());
        }
        if crate::the_level::is_ready() {
            crate::level_heard::tell();
        }
        if !is(Ask::IsPaused) && mt_Scheduler.get() != 0 {
            if mt_SchedulerRT.get() != 0 { scheduler::update() } else { scheduler::update_planned() }
        }
        during(During::Later, || work_lists::do_later());
        // Before the scripts' memory is cleaned up: what physics tells of can run scripts.
        xr_rs_callbacks_call_all(the().list(List::FrameBeside), tell_one);
    });
    if psLua_ParallelGC.get() != 0 {
        frame_calls::start_work(script_memory, null_mut());
    }
}

/// Fills in all but [`Calls::drawing`] and [`Calls::steps`], for each frame anew: the scripts may be started anew, and the player may
/// change the numbers. Null: no level has scripts now
type Fill = unsafe extern "C-unwind" fn(to: *mut Calls);
static SCRIPTS: Mutex<Option<Fill>> = Mutex::new(None);

unsafe extern "C-unwind" fn is_drawing(_: *mut c_void) -> c_int {
    the().is_drawing.read_volatile() as c_int
}
unsafe fn calls() -> Option<Calls> {
    unsafe extern "C-unwind" fn none(_: *mut c_void) -> c_int {
        0
    }
    unsafe extern "C-unwind" fn no_step(_: *mut c_void, _: c_int) -> c_int {
        1
    }
    unsafe extern "C-unwind" fn no_limit(_: *mut c_void, _: c_int) {}
    let fill = (*SCRIPTS.lock().unwrap_or_else(PoisonError::into_inner))?;
    let mut calls = Calls { vm: null_mut(), used: none, step: no_step, leave_alone: no_limit, drawing: is_drawing, step_kb: 0, steps: 0 };
    fill(&mut calls);
    calls.drawing = is_drawing;
    calls.steps = psLua_ParallelGC_CallAmount.get();
    Some(calls)
}

unsafe extern "C-unwind" fn script_memory(_: *mut c_void) {
    static ROUNDS: Mutex<Option<Rounds>> = Mutex::new(None);
    during(During::ScriptMemory, || {
        let Some(calls) = calls() else { return };
        // Only one of these runs at a time. What a script throws must not leave it locked.
        let mut rounds = ROUNDS.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_default();
        let steps = rounds.frame(&calls);
        *the().script_steps += steps;
        *ROUNDS.lock().unwrap_or_else(PoisonError::into_inner) = Some(rounds);
    });
}
/// For who looks for mistakes
pub(super) unsafe fn say_script_memory(steps: i32) {
    if let Some(calls) = calls() {
        say(format!("[Lua] CLevel::LuaGCDebug mem_kb {}, times performed {steps}", (calls.used)(calls.vm)));
    }
}

/// A level has scripts from now on, or, with null, none any more.
pub(crate) fn xr_rs_script_memory_from(fill: Option<Fill>) {
    *SCRIPTS.lock().unwrap_or_else(PoisonError::into_inner) = fill;
}
pub(crate) fn xr_rs_script_memory_is_bound() -> bool {
    SCRIPTS.lock().unwrap_or_else(PoisonError::into_inner).is_some()
}

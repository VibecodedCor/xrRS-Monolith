//! `CRenderDevice`: the window's picture from its start to its end, the frames in between, their clocks, pauses, and the pictures
//! that nobody sees while a level loads. Ported from `src/xrEngine/device.cpp`, `Device_create.cpp` and `Device_destroy.cpp`.
//!
//! What a frame does one after the other is in [`frame`], in the order that [`crate::frame_order`] gives; how the picture starts,
//! changes and ends in [`picture`]; what the threads beside the frame do in [`beside`]. The object that C++ reads is in [`device`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub(crate) mod beside;
pub(crate) mod card;
pub(crate) mod device;
mod frame;
mod picture;
pub(crate) mod reshade;
pub(crate) mod spaces;

pub(crate) use crate::engine_cpp::List;
use crate::the_level;
use crate::engine_cpp::{self as cpp, clock_of, during, is, now, say, tell, the, Ask, During, Which};
use crate::frame_numbers::FrameNumbers;
use crate::engine_core::clocks;
use crate::frame_time::FrameTime;
use crate::sound::engine::game as sound;
use crate::{callback_lists, loading_screen};
use crate::math::{Matrix, Vec2, Vec4};
use crate::windows_api::{self as api, Handle};
use crate::stats;
use core::ffi::c_void;
pub(crate) use device::device;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

/// The begin of `CRenderDeviceData`
#[repr(C)]
pub struct Data {
    /// Of what is drawn now, wide and high
    pub size: [u32; 2],
    /// Of the inside of the window
    pub inside: [u32; 2],
    /// What is shown, and what is drawn before it is made larger
    pub target: [u32; 2],
    pub real: [u32; 2],
    pub scale: f32,
    /// Pictures left that nobody sees
    pub hidden_left: u32,
    pub is_ready: i32,
    /// The window is in front.
    pub is_active: i32,
    pub frame: u32,
    pub time: FrameTime,
    /// Milliseconds in which the game was in front
    pub time_continual: u32,
    pub jitter: [Vec2; 72],
    pub numbers: FrameNumbers,
    /// What `timeGetTime` was ahead of the clock of the game at the start
    pub ahead: u32,
}

/// A sight shows one, or no longer. Shaders know it too.
pub(crate) unsafe fn show_second_picture(on: bool) {
    (*device::device()).second.is_on = on;
    if let Some(shaders) = crate::persistent::for_shaders() {
        shaders.mode[2] = on.into();
    }
}
pub(crate) unsafe fn shows_second_picture() -> bool {
    (*device::device()).second.is_on
}
/// `IsSVPFrame`: this frame is that picture.
pub(crate) unsafe fn draws_second_picture() -> bool {
    (*device::device()).second.is_drawn_in((*data()).frame)
}

pub(crate) fn data() -> *mut Data {
    the().data
}

pub(crate) fn window() -> Handle {
    // SAFETY: it stays.
    unsafe { *the().window }
}
pub(crate) fn is_paused() -> bool {
    is(Ask::IsPaused)
}
pub(crate) fn has_level() -> bool {
    the_level::is_there()
}
pub(crate) fn is_level_ready() -> bool {
    the_level::is_ready()
}
/// `g_appLoaded`: the game runs and can be used.
pub(crate) fn is_loaded() -> bool {
    // SAFETY: as above
    unsafe { *the().is_loaded != 0 }
}
/// `bShowPauseString`
pub(crate) fn shows_pause_text() -> bool {
    // SAFETY: the engine keeps it, and only the main thread asks
    unsafe { *the().shows_pause != 0 }
}
pub(crate) fn show_pause_text(shown: bool) {
    // SAFETY: as above
    unsafe { *the().shows_pause = shown.into() }
}
/// `who` is told too from now on: an object with a virtual function, which is called. It stays until [`tell_no_more`].
pub(crate) unsafe fn tell_too(list: List, who: *const c_void, priority: i32) {
    callback_lists::xr_rs_callbacks_add(&mut *the().lists[list as usize], who as usize, priority, 0);
}
pub(crate) unsafe fn tell_no_more(list: List, who: *const c_void) {
    callback_lists::xr_rs_callbacks_remove(&mut *the().lists[list as usize], who as usize);
}

/// Starts a picture. False: the graphics card is lost, or there is nothing to draw on.
pub(crate) unsafe fn begin() -> bool {
    let mut can = true;
    during(During::Begin, || {
        match card::state() {
            1 => {
                // Until it is back
                std::thread::sleep(core::time::Duration::from_millis(33));
                can = false;
                return;
            }
            2 => picture::reset(true),
            _ => {}
        }
        card::begin();
        (*the().is_rendering).store(true, Relaxed);
    });
    can
}

/// `isFrameHidden`: the last picture that was drawn was for a scope, and not shown.
static WAS_FOR_SCOPE: AtomicBool = AtomicBool::new(false);
pub(crate) fn was_for_scope() -> bool {
    WAS_FOR_SCOPE.load(Relaxed)
}
/// Nobody sees a minimised window, so nothing is drawn into it. Pictures while a level loads, pictures for files and an open editor are.
pub(crate) unsafe fn is_hidden() -> bool {
    (*data()).hidden_left == 0 && api::IsIconic(window()) != 0 && !crate::editor::is_shown() && !card::wants_picture()
}

/// Shows it.
pub(crate) unsafe fn end() {
    during(During::End, || {
        let left = &raw mut (*data()).hidden_left;
        if *left != 0 {
            sound::set_volume(0.0);
            *left -= 1;
            if *left == 0 {
                card::show_colors();
                light(false);
                sound::set_volume(1.0);
                card::drop_necessary();
                say("* [x-ray]: Handled Necessary Textures Destruction");
            }
        }
        (*the().is_rendering).store(false, Relaxed);
        WAS_FOR_SCOPE.store(draws_second_picture() || (*device::device()).second.knows_camera, Relaxed);
        card::end();
    });
}

/// There is a light where the camera is.
static HAS_LIGHT: AtomicBool = AtomicBool::new(false);
fn light(on: bool) {
    if HAS_LIGHT.swap(on, Relaxed) != on {
        // SAFETY: between pictures, on the thread that draws
        unsafe { card::first_light(on) };
    }
}

/// The next pictures are not seen: the camera turns once round, so that all is there that the graphics card needs.
pub(crate) unsafe fn hide(count: u32, with_screen: bool, waits_for_key: bool) {
    (*data()).hidden_left = count;
    *the().hidden_total = count;
    if count == 0 {
        return;
    }
    if !HAS_LIGHT.load(Relaxed) && the_level::is_there() && !the_level::is_loading() {
        light(true);
    }
    if with_screen {
        loading_screen::show_itself(waits_for_key);
    }
}

/// The clocks and the sounds of the game stop or go on.
pub(crate) unsafe fn set_paused(on: bool) {
    during(During::Pause, || pause(on, true, true));
}

/// What `Pause` was told
pub(crate) unsafe fn pause(on: bool, clocks: bool, sounds: bool) {
    /// Sounds that were stopped, less than 0: never
    static STOPPED: AtomicI32 = AtomicI32::new(-1);
    if is(Ask::IsBenchmark) {
        return;
    }
    if on {
        if !is(Ask::IsPaused) {
            *the().shows_pause = 1;
        }
        if clocks && (!crate::persistent::is_there() || crate::persistent::kind() == crate::persistent::SINGLE) {
            pause_clocks(true);
        }
        if let Some(count) = Some(true).filter(|_| sounds).and_then(sound::pause_all) {
            STOPPED.store(count, Relaxed);
        }
    } else {
        if clocks && is(Ask::IsPaused) {
            const EPS_S: f32 = 0.000_000_1;
            (*data()).time.delta = EPS_S + EPS_S;
            pause_clocks(false);
        }
        if sounds && STOPPED.load(Relaxed) > 0 {
            STOPPED.store(sound::pause_all(false).unwrap_or(0), Relaxed);
        }
    }
}

/// Those of the game, and the one between two frames
unsafe fn pause_clocks(on: bool) {
    let all = &mut (*device()).clocks;
    clocks::pause(on, &mut [&mut all.frame, &mut all.game]);
}

/// `Pause`
pub(crate) unsafe fn pause_now(on: bool, clocks: bool, sounds: bool) {
    during(During::Pause, || pause(on, clocks, sounds));
}

/// Before the graphics card is there
pub(crate) unsafe fn create() {
    during(During::Create, || picture::create());
}
pub(crate) unsafe fn destroy() {
    picture::destroy();
}
/// With the gamma of now
pub(crate) unsafe fn show_colors() {
    card::show_colors();
}
/// As the player has set it now. Another thread leaves it to the main one, which may be drawing.
pub(crate) unsafe fn reset() {
    if is_main_thread() {
        picture::reset(true);
    } else {
        for_main_thread(b"vid_restart");
    }
}
/// The main thread carries out this line of the console at the begin of its next frame.
pub(crate) fn for_main_thread(line: &[u8]) {
    crate::events::defer(c"KERNEL:console", crate::engine_core::memory::text(line) as u64, 0);
}
static MAIN: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();
/// Before the first frame there is no other.
pub(crate) fn is_main_thread() -> bool {
    MAIN.get().is_none_or(|main| *main == std::thread::current().id())
}
/// To another monitor. False: it cannot go there now.
pub(crate) unsafe fn switch(monitor: Handle) -> bool {
    picture::switch(monitor)
}
/// From the start of the game to its end
pub(crate) unsafe fn run() {
    MAIN.get_or_init(|| std::thread::current().id());
    frame::run();
}
/// One frame, whenever Windows has no message
pub(crate) unsafe fn one_frame() {
    during(During::Frame, || frame::go());
}

/// Of the two clocks that can be paused. 1: as time goes
pub(crate) unsafe fn set_speed(speed: f32) {
    let all = &mut (*device::device()).clocks;
    all.frame.set_speed(speed);
    all.game.set_speed(speed);
}

// ---- C interface, declared in src/xrEngine/device.h ---------------------------------
//
// SAFETY of all: only the main thread calls them. The game is called meanwhile.
#[allow(clippy::missing_safety_doc)]
mod ffi {
    use super::*;

    #[no_mangle]
    unsafe extern "C-unwind" fn xr_rs_engine_device_begin() -> bool {
        begin()
    }
    #[no_mangle]
    unsafe extern "C-unwind" fn xr_rs_engine_device_end() {
        end();
    }
    #[no_mangle]
    unsafe extern "C-unwind" fn xr_rs_engine_device_reset(hides: bool) {
        picture::reset(hides);
    }
    /// Of the two clocks that can be paused. 1: as time goes
    #[no_mangle]
    unsafe extern "C" fn xr_rs_engine_device_speed(speed: f32) {
        super::set_speed(speed);
    }
    /// A sight shows one, or no longer. Shaders know it too.
    #[no_mangle]
    unsafe extern "C-unwind" fn xr_rs_engine_device_second_picture(on: bool) {
        super::show_second_picture(on);
    }
}

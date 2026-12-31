//! The window gets a picture, another one, one on another monitor, and loses it.

use super::*;
use crate::engine_settings::{g_screenmode, psCurrentVidMode};
use crate::file_system::game;
use crate::callback_lists::xr_rs_callbacks_clear;
use crate::engine_cpp::LISTS;
use crate::game_window::{keep_mouse, monitor as monitor_of_game, screen};
use crate::math::Vec3;

const STYLE: i32 = -16; // GWL_STYLE
const POPUP: u32 = 0x8000_0000;
const VISIBLE: u32 = 0x1000_0000;
/// `WS_OVERLAPPEDWINDOW`
const FRAMED: u32 = 0x00CF_0000;
const FRAME_CHANGED: u32 = 0x20;
/// Pictures after a change that nobody sees
const HIDDEN: u32 = 20;

fn window() -> Handle {
    // SAFETY: it stays.
    unsafe { *the().window }
}
/// Where the monitor is and how large
unsafe fn monitor() -> ([i32; 2], [i32; 2]) {
    let r = screen(true);
    let place = screen(false);
    ([place.left, place.top], [r.right - r.left, r.bottom - r.top])
}
unsafe fn put(style: u32, place: [i32; 2], size: [i32; 2]) {
    api::SetWindowLongPtrA(window(), STYLE, style as i32 as isize);
    api::SetWindowPos(window(), null_mut(), place[0], place[1], size[0], size[1], FRAME_CHANGED);
}
/// The camera of a picture before anybody has set one
unsafe fn first_camera() {
    let n = &raw mut (*data()).numbers;
    (*n).view = Matrix::IDENTITY;
    (*n).project = Matrix::IDENTITY;
    (*n).full = Matrix::IDENTITY;
    (*n).position = Vec3::ZERO;
    (*n).direction = Vec3::new(0.0, 0.0, 1.0);
    (*n).top = Vec3::new(0.0, 1.0, 0.0);
    (*n).right = Vec3::new(1.0, 0.0, 0.0);
    card::samplers();
}

pub(super) unsafe fn create() {
    let d = data();
    if (*d).is_ready != 0 {
        return;
    }
    let (place, mut size) = monitor();
    if psCurrentVidMode.get().contains(&0) {
        psCurrentVidMode.set(size.map(|side| side as u32));
    }
    let style = if g_screenmode.get() == 0 {
        size = psCurrentVidMode.get().map(|side| side as i32);
        FRAMED
    } else {
        POPUP
    };
    put(style, place, size);
    say("Starting RENDER device...");

    (*d).numbers.fov = 90.0;
    (*d).numbers.aspect = 1.0;
    card::open(window());
    (*d).target = (*d).size;
    card::calculate_size();
    api::DisableProcessWindowsGhosting();
    keep_mouse();
    api::SetActiveWindow(window());

    let shaders = std::ffi::CString::new(game::files().path_in(c"$game_data$", b"shaders.xr")).unwrap_or_default();
    (*d).is_ready = 1;
    first_camera();
    card::ready(shaders.as_ptr());
    stats::picture_comes();
    crate::editor::card(true);
    (*d).frame = 0;
    hide(0, false, false);
}

pub(super) unsafe fn destroy() {
    let d = data();
    if (*d).is_ready == 0 {
        return;
    }
    card::streamline_stop();
    say("Destroying Direct3D...");
    api::ShowCursor(1);
    api::ClipCursor(null_mut());

    (*d).is_ready = 0;
    stats::picture_goes();
    crate::editor::card(false);
    card::renderer_ends();
    card::gone();

    card::close();
    for list in the().lists.iter().take(LISTS).enumerate().filter(|(i, _)| *i != List::NewSize as usize) {
        xr_rs_callbacks_clear(&mut **list.1);
    }
    card::forget_work();
    crate::work_lists::forget();
}

/// Before the picture changes: others that draw in it let go. The size of the old one
unsafe fn leave() -> [u32; 2] {
    reshade::end();
    crate::editor::card_reset(false);
    let size = (*data()).size;
    api::ShowCursor(1);
    size
}
/// The new one is there.
unsafe fn arrive() {
    crate::editor::card_reset(true);
    reshade::begin();
}
unsafe fn change(hides: bool) {
    card::reset(window());
    if crate::persistent::is_there() {
        crate::environment::renew_shaders();
    }
    first_camera();
    if hides {
        hide(HIDDEN, true, false);
    }
}
unsafe fn tell_all(before: [u32; 2]) {
    tell(List::Reset);
    if (*data()).size != before {
        tell(List::NewSize);
    }
}
/// `TimerAsync`
fn milliseconds() -> u32 {
    cpp::time(Which::Game)
}

/// The picture starts anew with the settings of now.
pub(super) unsafe fn reset(hides: bool) {
    during(During::Reset, || {
        let before = leave();
        let start = milliseconds();
        change(hides);
        say(format!("*** RESET [{} ms]", milliseconds().wrapping_sub(start) as i32));
        tell_all(before);
        if g_screenmode.get() == 1 {
            let (place, size) = monitor();
            put(VISIBLE | POPUP, place, size);
        }
        api::ShowCursor(0);
        keep_mouse();
        arrive();
        card::upscalers_resize();
    });
}

/// The picture goes to another monitor while the game runs. False: not now, the settings are for the next start.
pub(super) unsafe fn switch(to: Handle) -> bool {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if (*data()).is_ready == 0 || BUSY.load(Relaxed) {
        return false;
    }
    if api::IsIconic(window()) != 0 {
        say("* vid_monitor: window is minimised, deferring monitor switch to restart");
        return false;
    }
    if to == monitor_of_game() {
        say("* vid_monitor: already on target monitor, no-op");
        return true;
    }
    BUSY.store(true, Relaxed);
    let before = leave();
    let switched = card::switch(to, window());
    if switched {
        change(true);
        tell_all(before);
        api::ShowCursor(0);
        keep_mouse();
        arrive();
        say("* vid_monitor: live switch succeeded");
    } else {
        crate::editor::card_reset(true);
        api::ShowCursor(0);
        reshade::begin();
    }
    BUSY.store(false, Relaxed);
    switched
}

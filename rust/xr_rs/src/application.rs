//! `CApplication` (`src/xrEngine/x_ray.cpp`): what the whole program does when it is told to start or end a game, and in each frame.
//! The loading screen is in [`crate::loading_screen`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::callback_lists::{xr_rs_callbacks_add, xr_rs_callbacks_remove};
use crate::engine_cpp::{self as cpp, during, is, the, Ask, During, List, OnIt, Told, Which};
use crate::engine_settings::{flags, psDeviceFlags};
use crate::events::{self, Event, OnEvent};
use crate::text_and_console::{console_ffi::execute, console_window};
use crate::windows_api::PostQuitMessage;
use crate::sound::engine::game::sound_frame;
use crate::{game_turns, loading_screen, program_order, stats};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{
    AtomicBool, AtomicPtr,
    Ordering::Relaxed,
};

/// `REG_PRIORITY_HIGH`, `REG_PRIORITY_NORMAL`
const HIGH: i32 = 0x3333_3333;
const NORMAL: i32 = 0x2222_2222;

static IS_THERE: AtomicBool = AtomicBool::new(false);
/// `KERNEL:quit`, `KERNEL:start`, `KERNEL:disconnect` and `KERNEL:console`
static EVENTS: [AtomicPtr<Event>; 4] = [const { AtomicPtr::new(null_mut()) }; 4];

static RECEIVER: Told<OnEvent> = Told::new(&(on_event as OnEvent));
static FRAME: Told<OnIt> = Told::new(&(on_frame as OnIt));
static SOUND: Told<OnIt> = Told::new(&(on_sound as OnIt));

unsafe extern "C-unwind" fn on_event(_: *mut c_void, event: *mut Event, a: u64, b: u64) {
    match EVENTS.iter().position(|e| e.load(Relaxed) == event) {
        Some(0) => PostQuitMessage(0),
        Some(1) => {
            let (server, client) = (a as *mut c_char, b as *mut c_char);
            during(During::GameBegins, || game_turns::begins(server, client));
            cpp::free(server);
            cpp::free(client);
        }
        Some(2) => game_turns::ends(),
        Some(3) => {
            let command = a as *mut c_char;
            execute(CStr::from_ptr(command).to_bytes());
            cpp::free(command);
        }
        _ => {}
    }
}

unsafe extern "C-unwind" fn on_frame(_: *mut c_void) {
    if crate::persistent::is_there() {
        // `TimerAsync_MMT`
        let now = || cpp::time(Which::Real).wrapping_add((*the().data).ahead);
        program_order::frame(crate::the_level::is_there(), is(Ask::InMenu), now);
    }
    events::frame();
}
unsafe extern "C-unwind" fn on_sound(_: *mut c_void) {
    let n = &raw const (*the().data).numbers;
    let timing = stats::begin(|c| &mut c.sound);
    sound_frame(&raw const (*n).position, &raw const (*n).direction, &raw const (*n).top);
    timing.end();
}

/// Whether it has begun and not ended. Any thread
pub(crate) fn is_there() -> bool {
    IS_THERE.load(Relaxed)
}

/// # Safety
/// For the main thread, once there is a picture
pub(crate) unsafe fn begin() {
    IS_THERE.store(true, Relaxed);
    for (to, name) in EVENTS.iter().zip([c"KERNEL:quit", c"KERNEL:start", c"KERNEL:disconnect", c"KERNEL:console"]) {
        to.store(events::attach(name, RECEIVER.object() as *mut c_void), Relaxed);
    }
    loading_screen::open();
    xr_rs_callbacks_add(&mut *the().list(List::Frame), FRAME.object(), HIGH + 1000, 0);
    let list = if psDeviceFlags.get() & flags::mtSound != 0 { List::FrameBeside } else { List::Frame };
    xr_rs_callbacks_add(&mut *the().list(list), SOUND.object(), NORMAL, 0);
    console_window::show();
}
/// # Safety
/// For the main thread, after [`begin`]
pub(crate) unsafe fn end() {
    IS_THERE.store(false, Relaxed);
    console_window::hide();
    loading_screen::close_font();
    xr_rs_callbacks_remove(&mut *the().list(List::FrameBeside), SOUND.object());
    xr_rs_callbacks_remove(&mut *the().list(List::Frame), SOUND.object());
    xr_rs_callbacks_remove(&mut *the().list(List::Frame), FRAME.object());
    for event in EVENTS.iter().rev() {
        events::detach(event.swap(null_mut(), Relaxed), RECEIVER.object() as *mut c_void);
    }
    loading_screen::close();
}

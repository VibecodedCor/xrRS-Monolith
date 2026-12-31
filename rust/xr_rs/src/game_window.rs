//! The game's window: making it, its messages, what happens when it comes to the front or goes from
//! there, the loop around the whole game, and on which monitor it is. Port of
//! `Device_wndproc.cpp`, `Device_Initialize.cpp` and parts of `device.cpp` of `src/xrEngine`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
//!
//! Nothing here is borrowed or waits to be cleaned up while the game or Windows is called: what is
//! thrown there goes through, and Windows may call the window's
//! procedure from inside of any of its functions.

use crate::engine_cpp::{self as cpp, say, tell, the, List, Which};
use crate::engine_settings::g_screenmode;
use crate::events;
use crate::game_settings::flags::rsAlwaysActive;
use crate::graphics::settings::psDeviceFlags2;
use crate::input::owner;
use crate::monitor_list;
use crate::windows_api::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::Relaxed};

const WM_ACTIVATE: u32 = 0x6;
const WM_CLOSE: u32 = 0x10;
const WM_QUIT: u32 = 0x12;
const WM_SETCURSOR: u32 = 0x20;
const WM_INPUTLANGCHANGE: u32 = 0x51;
const WM_DISPLAYCHANGE: u32 = 0x7e;
const WM_CHAR: u32 = 0x102;
const WM_SYSKEYDOWN: u32 = 0x104;
const WM_SYSCHAR: u32 = 0x106;
const WM_SYSCOMMAND: u32 = 0x112;
const WM_HOTKEY: u32 = 0x312;

const SC_SIZE: usize = 0xf000;
const SC_MOVE: usize = 0xf010;
const SC_MAXIMIZE: usize = 0xf030;
const SC_MONITORPOWER: usize = 0xf170;

const REMOVE: u32 = 1;
const ARROW: usize = 32512;
const BLACK: i32 = 4;
const ON_TOP: u32 = 8;
const BORDER_AND_FRAME: u32 = 0x00c0_0000;
const ANYWHERE: i32 = i32::MIN;
const OR_PRIMARY: u32 = 1;
const CURRENT: u32 = u32::MAX;
const FULL_SCREEN: u32 = 2;

/// The monitor on which the game starts
static MONITOR: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
/// How long the game was not in front, and since when, in milliseconds
static TIME_AWAY: AtomicU32 = AtomicU32::new(0);
static AWAY_SINCE: AtomicU32 = AtomicU32::new(0);
/// Whether the window had the mouse for itself the last time, for a game that goes on behind other windows
static HAS_MOUSE: AtomicBool = AtomicBool::new(false);
static MONITORS_CHANGED: AtomicBool = AtomicBool::new(false);

/// What a message is answered with. `None`: Windows does what it always does.
unsafe fn answer(what: u32, w: usize) -> Option<isize> {
    match what {
        WM_SYSKEYDOWN => Some(0),
        WM_ACTIVATE => {
            unsafe { activate(w) };
            None
        }
        WM_SETCURSOR => Some(1),
        // No moving, no sizing and no switching off the monitor
        WM_SYSCOMMAND => matches!(w, SC_MOVE | SC_SIZE | SC_MAXIMIZE | SC_MONITORPOWER).then_some(1),
        WM_CLOSE => {
            events::defer(c"KERNEL:disconnect", 0, 0);
            events::defer(c"KERNEL:quit", 0, 0);
            Some(0)
        }
        // Windows would beep at keys together with Alt.
        WM_HOTKEY | WM_SYSCHAR => Some(0),
        WM_CHAR => {
            unsafe { crate::editor::typed(w) };
            None
        }
        WM_INPUTLANGCHANGE => {
            unsafe { crate::editor::language_changes() };
            None
        }
        WM_DISPLAYCHANGE => {
            MONITORS_CHANGED.store(true, Relaxed);
            None
        }
        _ => None,
    }
}

/// `OnWM_Activate`: the window comes to the front or goes from there.
unsafe fn activate(w: usize) {
    let minimized = w >> 16 & 0xffff != 0;
    let active = w & 0xffff != 0 && !minimized;
    let is_active = &raw mut (*the().data).is_active;
    if psDeviceFlags2.get() & rsAlwaysActive != 0 && g_screenmode.get() != FULL_SCREEN {
        *is_active = 1;
        if HAS_MOUSE.swap(active, Relaxed) != active {
            cursor(active);
            // Only keyboard and mouse
            if active { owner::comes() } else { owner::goes(true) }
        }
    } else if (*is_active != 0) != active {
        *is_active = active as i32;
        if active {
            tell(List::Activate);
            TIME_AWAY.fetch_add(cpp::time(Which::Real).wrapping_sub(AWAY_SINCE.load(Relaxed)), Relaxed);
        } else {
            AWAY_SINCE.store(cpp::time(Which::Real), Relaxed);
            tell(List::Deactivate);
        }
        cursor(active);
    }
}

/// While the game is in front it has the mouse for itself.
unsafe fn cursor(active: bool) {
    ShowCursor(!active as i32);
    let window = *the().window;
    if !active {
        ClipCursor(null());
    } else if !window.is_null() {
        confine(window);
    }
}

/// Keeps the mouse inside of the window. Returns the size of its inside.
pub(crate) unsafe fn confine(window: Handle) -> (i32, i32) {
    let mut inside = Rect::default();
    unsafe {
        GetClientRect(window, &mut inside);
        let size = (inside.right, inside.bottom);
        MapWindowPoints(window, null_mut(), (&raw mut inside).cast(), 2);
        ClipCursor(&inside);
        size
    }
}

unsafe extern "system-unwind" fn procedure(window: Handle, what: u32, w: usize, l: isize) -> isize {
    unsafe {
        match answer(what, w) {
            Some(answer) => answer,
            None => DefWindowProcA(window, what, w, l),
        }
    }
}

/// Makes the window. `icon` is the number of the icon in the program.
pub(crate) unsafe fn create(icon: usize) -> Handle {
    const CLASS: *const u8 = c"_XRAY_1.5".as_ptr().cast();
    const NAME: *const u8 = c"S.T.A.L.K.E.R.: Anomaly".as_ptr().cast();
    unsafe {
        let module = GetModuleHandleA(null());
        let class = WindowClass {
            style: 0,
            procedure,
            class_extra: 0,
            window_extra: 0,
            module,
            // A small number stands for a name.
            icon: LoadIconA(module, icon as *const u8),
            cursor: LoadCursorA(null_mut(), ARROW as *const u8),
            background: GetStockObject(BLACK),
            menu: null(),
            name: CLASS,
        };
        RegisterClassA(&class);
        let mut rect = Rect { left: 0, top: 0, right: 640, bottom: 480 };
        AdjustWindowRect(&mut rect, BORDER_AND_FRAME, 0);
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        CreateWindowExA(ON_TOP, CLASS, NAME, BORDER_AND_FRAME, ANYWHERE, ANYWHERE, width, height, null_mut(), null_mut(), module, null_mut())
    }
}

/// `message_loop`: the whole game. A frame whenever no message waits, until one says that it is over.
pub(crate) unsafe fn run() {
    let mut message = Message { window: null_mut(), what: 0, w: 0, l: 0, time: 0, place: Point::default(), private: 0 };
    unsafe {
        PeekMessageA(&mut message, null_mut(), 0, 0, 0);
        while message.what != WM_QUIT {
            if PeekMessageA(&mut message, null_mut(), 0, 0, REMOVE) != 0 {
                TranslateMessage(&message);
                #[cfg(windows)]
                crate::graphics::upscaler::xr_rs_latency_message(message.what);
                DispatchMessageA(&message);
            } else {
                crate::engine_device::one_frame();
            }
        }
    }
}

// ---- monitors ----

fn about(monitor: Handle) -> Option<Rect> {
    let mut info = MonitorInfo { size: size_of::<MonitorInfo>() as u32, ..Default::default() };
    (unsafe { GetMonitorInfoA(monitor, &mut info) } != 0).then_some(info.monitor)
}

/// The monitor of the settings, else the one with the mouse
pub(crate) unsafe fn monitor() -> Handle {
    let mut monitor = MONITOR.load(Relaxed);
    if monitor.is_null() {
        monitor = monitor_list::wanted();
        if !monitor.is_null() && about(monitor).is_none() {
            say("! vid_monitor: resolved handle is invalid, using Auto");
            monitor = null_mut();
        }
        if monitor.is_null() {
            let mut mouse = Point::default();
            unsafe { GetCursorPos(&mut mouse) };
            monitor = unsafe { MonitorFromPoint(mouse, OR_PRIMARY) };
        }
        MONITOR.store(monitor, Relaxed);
    }
    monitor
}

/// Where the monitor is. If Windows does not know it any more: the desktop if the `size` is wanted, else 0, 0
pub(crate) unsafe fn screen(size: bool) -> Rect {
    about(unsafe { monitor() }).unwrap_or_else(|| {
        let mut desktop = Rect::default();
        if size {
            unsafe { GetWindowRect(GetDesktopWindow(), &mut desktop) };
        }
        desktop
    })
}

/// How long the main monitor shows a picture, in seconds
fn time_of_picture() -> f32 {
    let mut mode = DisplayMode { name: [0; 32], versions: [0; 2], size: size_of::<DisplayMode>() as u16, extra: 0, others: [0; 20], frequency: 0, rest: [0; 8] };
    let known = unsafe { EnumDisplaySettingsA(null(), CURRENT, &mut mode) } != 0;
    1.0 / if known { mode.frequency as f32 } else { 60.0 }
}

/// Keeps the mouse in the window and notes the size of its inside.
pub(crate) unsafe fn keep_mouse() {
    let (w, h) = confine(*the().window);
    (*the().data).inside = [w as u32, h as u32];
}
/// The monitor is to be chosen again.
pub(crate) fn choose_monitor_again() {
    MONITOR.store(null_mut(), Relaxed);
}
/// In milliseconds, until the window came to the front the last time
pub(crate) fn time_away() -> u32 {
    TIME_AWAY.load(Relaxed)
}
/// Since the last question
pub(crate) fn monitors_changed() -> bool {
    MONITORS_CHANGED.swap(false, Relaxed)
}

// ---- C interface --------------------------------------------------------------------------------

/// # Safety
/// There is a window.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_window_confine() {
    keep_mouse();
}
/// Null: to be chosen again
#[no_mangle]
pub extern "C" fn xr_rs_window_set_monitor(monitor: Handle) {
    MONITOR.store(monitor, Relaxed);
}
/// Where the monitor of the game is, and how large
#[no_mangle]
pub(crate) extern "C-unwind" fn xr_rs_window_screen(to: &mut Rect) {
    *to = unsafe { screen(true) };
}
#[no_mangle]
pub extern "C-unwind" fn xr_rs_window_time_of_picture() -> f32 {
    time_of_picture()
}

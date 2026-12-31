//! The graphics card of the game (`HW` of C++), and what the renderer asks of the engine for it: the window, the monitor, the times of
//! a frame, the libraries of others that draw.

use super::Stays;
use crate::engine_device::reshade;
use crate::crash;
use crate::engine_core::{memory, program, say::say};
use crate::engine_cpp::{now, the, List, OnIt, Told};
use crate::engine_device::{data, is_paused, tell_no_more, tell_too, window};
use crate::engine_settings::{flags, ps_framelimiter, psCurrentVidMode, psDeviceFlags};
use crate::gpu::dx11::bound::Bound;
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Answer, Any, Id};
use crate::gpu::dx11::record::{xr_rs_gpu_forget, xr_rs_gpu_report, xr_rs_gpu_watch};
use crate::gpu::dx11::screen::calls::xr_rs_screen_activate;
use crate::gpu::dx11::screen::{Host, Screen};
use crate::gpu::renderdoc::xr_rs_renderdoc_window;
use crate::gpu::timeline::{self, xr_rs_timeline_draw, xr_rs_timeline_engine, Editor, Look, Monitor, Record};
use crate::graphics::backend::Renderer;
use crate::graphics::settings::ps_r__gpu_timeline;
use crate::interface::main_menu::xr_rs_main_menu_is_active;
use crate::text_and_console::settings::Choice;
use crate::windows_api::{EnumDisplaySettingsA, GetMonitorInfoA, GetProcAddress, LoadLibraryA, MonitorFromWindow, DisplayMode, NamedMonitorInfo, Rect};
use crate::{editor, game_window};
use core::ffi::{c_char, c_void, CStr};
use core::mem::{transmute, zeroed};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::sync::OnceLock;

// SAFETY: of all in it, zeros are none.
static SCREEN: Stays<Screen> = Stays::new(unsafe { zeroed() });
/// `HW`. Only the thread that draws changes it.
pub(super) fn screen() -> *mut Screen {
    SCREEN.at()
}
// SAFETY: all zeros: nothing is known.
static BOUND: Stays<Bound> = Stays::new(unsafe { zeroed() });
/// The samplers that are bound, and how the sides of triangles are drawn
pub(super) fn bound() -> *mut Bound {
    BOUND.at()
}

variables_for_cpp! {
    /// The sizes that the monitor can show, up to one without a name. Null until they are known
    "?vid_mode_token@@3PEAUxr_token@@EA" MODES: *mut Choice = null_mut();
}

fn modes() -> &'static [Choice] {
    // SAFETY: only the thread of the window changes them, and it asks here.
    unsafe {
        if MODES.is_null() {
            return &[];
        }
        let count = (0..).take_while(|&i| !(*MODES.add(i)).name.is_null()).count();
        core::slice::from_raw_parts(MODES, count)
    }
}
/// Their names, `1920x1080`
pub(crate) fn sizes_of_the_monitor() -> impl Iterator<Item = &'static core::ffi::CStr> {
    // SAFETY: as above. All that are counted have a name.
    modes().iter().map(|mode| unsafe { core::ffi::CStr::from_ptr(mode.name) })
}
unsafe fn forget_modes() {
    if !MODES.is_null() {
        for mode in modes() {
            memory::free(mode.name.cast_mut().cast());
        }
        memory::free(MODES.cast());
        MODES = null_mut();
    }
}

unsafe extern "C" fn have_sizes() -> i32 {
    i32::from(!MODES.is_null())
}
/// Null: they are forgotten.
unsafe extern "C" fn set_sizes(sizes: *const [u32; 2], count: u32) {
    forget_modes();
    if sizes.is_null() {
        return;
    }
    let sizes = core::slice::from_raw_parts(sizes, count as usize);
    let all = memory::alloc((sizes.len() + 1) * size_of::<Choice>()).cast::<Choice>();
    for (i, [width, height]) in sizes.iter().enumerate() {
        all.add(i).write(Choice { name: memory::text(format!("{width}x{height}").as_bytes()), id: i as i32 });
    }
    all.add(sizes.len()).write(Choice { name: null(), id: -1 });
    MODES = all;
}
unsafe extern "C" fn known_size() {
    let [width, height] = psCurrentVidMode.get();
    let size = format!("{width}x{height}");
    let modes = modes();
    if modes.iter().any(|mode| CStr::from_ptr(mode.name).to_bytes().eq_ignore_ascii_case(size.as_bytes())) {
        return;
    }
    if let Some(first) = modes.first() {
        crate::text_and_console::console_ffi::execute([b"vid_mode ", CStr::from_ptr(first.name).to_bytes()].concat());
    }
}

/// A function that makes the device or its factory. Streamline has both under the same names, and the game takes them from there, for DLSS
/// only works with objects that Streamline knows. The system's own library is asked where Streamline does not have the name.
unsafe fn of_library(library: &CStr, name: &CStr) -> *mut c_void {
    for library in [c"sl.interposer.dll", library] {
        let module = LoadLibraryA(library.as_ptr().cast());
        let found = if module.is_null() { null_mut() } else { GetProcAddress(module, name.as_ptr().cast()) };
        if !found.is_null() {
            return found;
        }
    }
    crash::fatal([b"This computer has no ", name.to_bytes(), b" in ", library.to_bytes()].concat());
}
unsafe extern "system" fn create_factory(flags: u32, id: *const Id, to: *mut Object) -> Answer {
    type Create = unsafe extern "system" fn(u32, *const Id, *mut Object) -> Answer;
    static IT: OnceLock<Create> = OnceLock::new();
    IT.get_or_init(|| transmute::<*mut c_void, Create>(of_library(c"dxgi.dll", c"CreateDXGIFactory2")))(flags, id, to)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn create_device(
    adapter: Object, kind: u32, software: *mut c_void, flags: u32, levels: *const u32, count: u32, version: u32, device: *mut Any, level: *mut u32, context: *mut Any,
) -> Answer {
    type Create = unsafe extern "system" fn(Object, u32, *mut c_void, u32, *const u32, u32, u32, *mut Any, *mut u32, *mut Any) -> Answer;
    static IT: OnceLock<Create> = OnceLock::new();
    let create = IT.get_or_init(|| transmute::<*mut c_void, Create>(of_library(c"d3d11.dll", c"D3D11CreateDevice")));
    create(adapter, kind, software, flags, levels, count, version, device, level, context)
}

pub(super) unsafe extern "C" fn log(text: *const c_char) {
    say(CStr::from_ptr(text).to_bytes());
}
unsafe extern "C" fn failed(answer: Answer, what: *const c_char) {
    crash::fatal(format!("{}: {}", CStr::from_ptr(what).to_string_lossy(), std::io::Error::from_raw_os_error(answer)));
}
unsafe extern "C" fn monitor(to: *mut [i32; 4]) {
    let mut of = Rect::default();
    game_window::xr_rs_window_screen(&mut of);
    *to = [of.left, of.top, of.right - of.left, of.bottom - of.top];
}
unsafe extern "C" fn made() {
    watch();
    let s = &*screen();
    xr_rs_renderdoc_window(s.device.0, s.window);
}
unsafe extern "C" fn device_window() -> *mut c_void {
    window()
}
pub(super) fn host() -> &'static Host {
    static ALL: OnceLock<Shared<Host>> = OnceLock::new();
    &ALL.get_or_init(|| {
        Shared(Host { create_factory, create_device, log, failed, monitor, have_sizes, set_sizes, known_size, made, device_window, refresh: the().time_of_picture })
    })
    .0
}
/// Pointers to what stays
pub(in crate::graphics) struct Shared<T>(pub T);
// SAFETY: as it says; and who writes there is the thread that draws.
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

// ---- Alt+Tab ----

unsafe extern "C-unwind" fn to_front(_: *mut c_void) {
    if in_full_screen() {
        xr_rs_screen_activate(screen(), true, host());
        if reshade::is_there() {
            reshade::enter();
        }
    }
}
unsafe extern "C-unwind" fn away(_: *mut c_void) {
    if in_full_screen() {
        if reshade::is_there() {
            reshade::leave();
        }
        xr_rs_screen_activate(screen(), false, host());
    }
}
unsafe fn in_full_screen() -> bool {
    !(*screen()).swap_chain.is_none() && (*screen()).fullscreen.windowed == 0
}
static TO_FRONT: Told<OnIt> = Told::new(&(to_front as OnIt));
static AWAY: Told<OnIt> = Told::new(&(away as OnIt));
/// `REG_PRIORITY_NORMAL`
const NORMAL: i32 = 0x2222_2222;
/// Before there is a graphics card
pub(super) unsafe fn begin() {
    tell_too(List::Activate, TO_FRONT.object() as _, NORMAL);
    tell_too(List::Deactivate, AWAY.object() as _, NORMAL);
}

// ---- the recorder of calls, `-xr_rs_gpu_check` ----

/// The real context, while there is a recorder in front of it
static REAL: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
unsafe fn watch() {
    const OPTION: &[u8] = b"-xr_rs_gpu_check";
    if !the().params().to_bytes().windows(OPTION.len()).any(|part| part == OPTION) {
        return;
    }
    unsafe extern "C-unwind" fn report() {
        unsafe extern "C" fn line(_: *mut c_void, text: *const c_char) {
            log(text);
        }
        xr_rs_gpu_report(line, null_mut());
    }
    if REAL.load(Relaxed).is_null() {
        program::add_exit_report(report);
    }
    let context = (*screen()).context.0;
    REAL.store(context, Relaxed);
    (*screen()).context = Any(xr_rs_gpu_watch(context));
    say("* xr_rs: calls to the graphics card are recorded and compared (-xr_rs_gpu_check)");
}
fn is_watched() -> bool {
    !REAL.load(Relaxed).is_null()
}
/// Somebody else had the graphics card and may have bound anything.
pub(super) unsafe fn forget_bound() {
    (*bound()).forget(!0);
    if is_watched() {
        xr_rs_gpu_forget(false);
    }
}
pub(super) fn calls_end() {
    if is_watched() {
        xr_rs_gpu_forget(true);
    }
}
/// While a library works that keeps the context or hands it to the driver, everybody has the real one.
pub(in crate::graphics) struct Foreign(Any);
impl Foreign {
    pub(in crate::graphics) unsafe fn begin() -> Self {
        let before = (*screen()).context;
        if is_watched() {
            (*screen()).context = Any(REAL.load(Relaxed));
        }
        Self(before)
    }
}
impl Drop for Foreign {
    fn drop(&mut self) {
        // SAFETY: only the thread that draws has one.
        unsafe {
            (*screen()).context = self.0;
            forget_bound();
        }
    }
}

// ---- the times of a frame, for the page that shows them ----

unsafe extern "C" fn look(to: *mut Look) {
    let (s, d) = (&*screen(), data());
    let [draws, polys, verts] = Renderer::game().drawn();
    to.write(Look {
        device: s.device.0,
        context: s.context.0,
        adapter: s.adapter.0,
        ticks_per_second: *the().per_second,
        frame: (*d).frame,
        width: (*d).size[0],
        height: (*d).size[1],
        draws,
        polys,
        verts,
        cap: ps_framelimiter.get(),
        is_recording: ps_r__gpu_timeline.get() != 0,
        vsync: psDeviceFlags.get() & flags::rsVSync != 0,
        menu_cap: is_paused() || xr_rs_main_menu_is_active(),
        is_windowed: s.fullscreen.windowed != 0,
    });
}
unsafe extern "C" fn time_now() -> u64 {
    now()
}
unsafe extern "C" fn thread() -> u32 {
    crate::windows_api::this_thread()
}
unsafe extern "C" fn record(is_on: bool) {
    ps_r__gpu_timeline.set(is_on.into());
}
unsafe extern "C" fn record_frames(is_on: bool) -> bool {
    the().records.replace(is_on)
}
unsafe extern "C" fn frame() -> *const Record {
    the().record
}
unsafe extern "C" fn refreshes(to: &mut Monitor) {
    const NEAREST: u32 = 2;
    const CURRENT: u32 = u32::MAX;
    let known = *the().time_of_picture;
    to.period = if known > 0.0 { known } else { game_window::xr_rs_window_time_of_picture() };
    let mut info = NamedMonitorInfo::default();
    info.info.size = size_of::<NamedMonitorInfo>() as u32;
    let mut mode = core::mem::zeroed::<DisplayMode>();
    mode.size = size_of::<DisplayMode>() as u16;
    if GetMonitorInfoA(MonitorFromWindow((*screen()).window, NEAREST), (&raw mut info).cast()) != 0
        && EnumDisplaySettingsA(info.name.as_ptr(), CURRENT, &mut mode) != 0
        && mode.frequency > 1
    {
        to.of_window = mode.frequency as f32;
    }
}
unsafe extern "C" fn is_editor_shown() -> bool {
    editor::xr_rs_editor_is_shown()
}
unsafe extern "C" fn has_editor_input() -> bool {
    editor::xr_rs_editor_has_input()
}
unsafe extern "C" fn change_editor(what: Editor) {
    match what {
        Editor::Hide => editor::xr_rs_editor_show(false),
        Editor::Show => editor::xr_rs_editor_show(true),
        Editor::ReleaseInput => editor::xr_rs_editor_take_input(false),
        Editor::TakeInput => editor::xr_rs_editor_take_input(true),
        Editor::WindowOff => tell_no_more(List::Frame, PAGE.object() as _),
        Editor::WindowOn => tell_too(List::Frame, PAGE.object() as _, LOW),
    }
}
/// `REG_PRIORITY_LOW`
const LOW: i32 = 0x1111_1111;
unsafe extern "C-unwind" fn draw_page(_: *mut c_void) {
    xr_rs_timeline_draw();
}
static PAGE: Told<OnIt> = Told::new(&(draw_page as OnIt));
static TIMELINE: timeline::Host =
    timeline::Host { look, now: time_now, thread, log, record, record_frames, frame, monitor: refreshes, is_editor_shown, has_editor_input, editor: change_editor };
/// With the graphics card
pub(super) fn tell_timeline() {
    xr_rs_timeline_engine(&TIMELINE);
}

/// What the record of a frame says of the picture
pub(super) unsafe fn presents(change: impl FnOnce(&mut Record)) {
    if *the().records {
        change(&mut *the().record);
    }
}

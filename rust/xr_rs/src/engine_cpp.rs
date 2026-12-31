//! What the pieces of the main engine share: where the variables are that C++ reads, what happens in the program and in a frame
//! beyond the piece that asks, and what C++ is still called for: the level and the game itself. For each of the latter
//! `src/xrEngine/xr_rs_face.cpp` has a function `xr_cpp_...`; keep in step. Any of them may throw.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::app_shell::{Info, Strings};
use crate::callback_lists::CallbackList;
use crate::configs::Config;
use crate::engine_core::{clocks, configs, profiler};
use crate::engine_device::{device::{self, device}, Data};
use crate::frame_time::{Clock, Counter};
use crate::gpu::timeline::{self, Record};
use crate::graphics::settings::ps_r__gpu_timeline;
use crate::math::Matrix;
use crate::windows_api::Handle;
use core::ffi::{c_char, c_void};
use core::sync::atomic::AtomicBool;

/// Functions of C++. Elsewhere than on Windows each is looked up when it is called, see [`crate::windows_api`].
macro_rules! imports {
    ($prefix:literal; $($(#[$doc:meta])* fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)?;)*) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        /// What it uses is there.
        #[allow(clippy::too_many_arguments, non_snake_case, private_interfaces)]
        pub(crate) unsafe fn $name($($arg: $type),*) $(-> $result)? {
            #[cfg(windows)]
            {
                extern "C-unwind" {
                    #[link_name = concat!($prefix, stringify!($name))]
                    fn call($($arg: $type),*) $(-> $result)?;
                }
                call($($arg),*)
            }
            #[cfg(not(windows))]
            {
                let f: unsafe extern "C-unwind" fn($($type),*) $(-> $result)? =
                    core::mem::transmute($crate::windows_api::stand_in(concat!($prefix, stringify!($name), "\0")));
                f($($arg),*)
            }
        }
    )*};
}
pub(crate) use imports;

/// What is asked from many places
#[derive(Clone, Copy, Debug)]
pub enum Ask {
    IsPaused,
    InMenu,
    IsBenchmark,
}
/// The clocks of `Device`
#[derive(Clone, Copy, Debug)]
pub enum Which {
    /// Since the last frame
    Frame,
    Game,
    /// Never paused, and never faster
    Real,
}
/// What the profiler shows, by these names
#[derive(Clone, Copy, Debug)]
pub enum During {
    Begin,
    End,
    Create,
    Reset,
    Pause,
    Loading,
    LoadingPicture,
    BeforePicture,
    Particles,
    Matrices,
    Limiter,
    Numbers,
    World,
    Start,
    GameBegins,
    Discord,
    ScriptMemory,
    RainFalls,
    Overlay,
    Later,
    Textures,
    WaitBeside,
    // These are on the page about the graphics card too.
    LoadingScreen,
    Statistics,
    Console,
    Frame,
    // Tasks, each with the name of its thread
    PreRender,
    ParallelRender,
    Bones,
    Game,
}

/// `XrRsList`: who is told what
#[derive(Clone, Copy)]
pub enum List {
    Frame,
    FrameBeside,
    Render,
    Reset,
    NewSize,
    Start,
    End,
    Activate,
    Deactivate,
}
pub const LISTS: usize = 9;

/// What other C++ of the engine and the game reads and writes. All of it stays.
pub struct Places {
    pub data: *mut Data,
    pub window: *mut Handle,
    pub hidden_total: *mut u32,
    pub seen_to_world: *mut Matrix,
    /// `Core.dwFrame`
    pub frame_of_core: *mut u32,
    /// The command line, there once the core is
    pub params: *const *const c_char,
    /// Times for the page that shows how long a frame takes, and whether it wants them
    pub record: *mut Record,
    pub records: *mut bool,
    /// The picture is being drawn.
    pub is_drawing: *mut bool,
    /// How often the memory of the scripts was cleaned up in this frame
    pub script_steps: *mut i32,
    /// `g_bRendering`, `g_bLoaded`, `bShowPauseString`, `refresh_rate`, `g_bEnableStatGather`
    pub is_rendering: *const AtomicBool,
    pub was_loaded: *mut i32,
    pub shows_pause: *mut i32,
    pub time_of_picture: *mut f32,
    pub gathers: *mut i32,
    /// `CPU::qpc_freq` and `CPU::qpc_overhead`, right once the core is there
    pub per_second: *const u64,
    pub overhead: *const u64,
    pub lists: [*mut CallbackList; LISTS],
    /// `g_appLoaded` and `g_bootComplete`
    pub is_loaded: *mut i32,
    pub is_complete: *mut i32,
    /// `load_screen_renderer.b_need_user_input`
    pub needs_key: *mut bool,
    pub discord: *mut Info,
    pub discord_texts: *const Strings,
}

pub fn the() -> &'static Places {
    &device::PLACES
}

impl Places {
    pub fn counter(&self) -> Counter {
        // SAFETY: right once the core is there, and then they stay.
        unsafe { Counter { per_second: *self.per_second, overhead: *self.overhead } }
    }
    /// The command line, in small letters
    pub fn params(&self) -> &core::ffi::CStr {
        // SAFETY: the core is there.
        unsafe { core::ffi::CStr::from_ptr(*self.params) }
    }
    pub fn list(&self, list: List) -> *mut CallbackList {
        self.lists[list as usize]
    }
}

pub fn say(text: impl AsRef<[u8]>) {
    crate::engine_core::say::say(text);
}
pub fn is(what: Ask) -> bool {
    match what {
        Ask::IsPaused => clocks::is_paused(),
        Ask::InMenu => crate::interface::main_menu::is_active(),
        Ask::IsBenchmark => crate::benchmark::is_on(),
    }
}
/// Ticks of `CPU::QPC`
pub fn now() -> u64 {
    let mut to = 0;
    unsafe { crate::windows_api::QueryPerformanceCounter(&mut to) };
    to
}
pub fn clock_of(which: Which) -> Clock {
    // SAFETY: the main thread changes them, and whoever reads them meanwhile gets a time that was or is.
    unsafe {
        let all = &raw const (*device()).clocks;
        match which {
            Which::Frame => (&raw const (*all).frame).read_volatile(),
            Which::Game => (&raw const (*all).game).read_volatile(),
            Which::Real => (&raw const (*all).real).read_volatile(),
        }
    }
    .state()
}
/// Milliseconds of a clock
pub fn time(which: Which) -> u32 {
    clock_of(which).ms(now(), &the().counter())
}
/// Profilers show the work under this name.
pub fn during(what: During, mut work: impl FnMut()) {
    let scope = match what {
        During::LoadingScreen => const { &wide(b"load_screen") },
        During::Statistics => const { &wide(b"stats\0\0\0\0\0\0") },
        During::Console => const { &wide(b"console\0\0\0\0") },
        _ => return profiler::watch(what, &mut work),
    };
    /// On the page about the graphics card, until this goes
    struct Scope(u32);
    impl Drop for Scope {
        fn drop(&mut self) {
            if self.0 != timeline::NO_SCOPE {
                unsafe { timeline::xr_rs_timeline_scope_end(self.0) }
            }
        }
    }
    // SAFETY: the name stays.
    let _scope = Scope(if ps_r__gpu_timeline.get() != 0 { unsafe { timeline::xr_rs_timeline_scope_begin(scope.as_ptr()) } } else { timeline::NO_SCOPE });
    profiler::watch(what, &mut work)
}
const fn wide(name: &[u8; 11]) -> [u16; 12] {
    let mut to = [0; 12];
    let mut i = 0;
    while i < name.len() {
        to[i] = name[i] as u16;
        i += 1;
    }
    to
}

// ---- for all of the engine ----

/// `system.ltx`, once it is read
pub fn settings() -> *const Config {
    core::ptr::from_ref(configs::settings())
}
/// A text for C++ or an event, for [`free`]
pub fn copy(text: &core::ffi::CStr) -> *mut c_char {
    crate::engine_core::memory::text(text.to_bytes())
}
pub unsafe fn free(text: *mut c_char) {
    crate::engine_core::memory::free(text.cast());
}
/// How often memory was asked for and a clock was read. Both begin anew.
pub fn reads() -> [u32; 2] {
    // SAFETY: who counts beside this loses one.
    [unsafe { crate::engine_core::memory::take_calls() }, clocks::ASKED.swap(0, core::sync::atomic::Ordering::Relaxed)]
}
/// An object of Rust in a list of those who are told something, or among the receivers of events. Their classes in C++ have a
/// table with this one function.
#[repr(C)]
pub struct Told<F: 'static> {
    table: *const F,
}
// SAFETY: it only points to a table that stays.
unsafe impl<F> Sync for Told<F> {}
impl<F> Told<F> {
    pub const fn new(table: &'static F) -> Self {
        Told { table }
    }
    pub fn object(&'static self) -> usize {
        core::ptr::from_ref(self) as usize
    }
}
/// The function that the objects of all lists have
pub type OnIt = unsafe extern "C-unwind" fn(me: *mut c_void);

/// One that has only this to do
pub(crate) type Hears = Told<OnIt>;
/// An object for a list, and what it does when it is told
macro_rules! told {
    ($name:ident, $work:expr) => {
        static $name: $crate::engine_cpp::Hears = {
            unsafe extern "C-unwind" fn on_it(_: *mut core::ffi::c_void) {
                $work
            }
            $crate::engine_cpp::Told::new(&(on_it as $crate::engine_cpp::OnIt))
        };
    };
}
pub(crate) use told;

/// Tells one object of a list.
///
/// # Safety
/// `object` is one of a list of [`Places`].
pub unsafe extern "C-unwind" fn tell_one(object: *mut c_void) {
    let on_it: OnIt = **object.cast::<*const OnIt>();
    on_it(object)
}
/// Everybody on the list is told.
pub fn tell(list: List) {
    unsafe { crate::callback_lists::xr_rs_callbacks_call_all(the().list(list), tell_one) }
}


//! The whole program from its first line to its last: what is started in which order, what the command line
//! changes about it, and what ends in which order. Port of `WinMain_impl` and `Startup` of
//! `src/xrEngine/x_ray.cpp`. What it takes from Windows is in `program.rs`, what the steps
//! are that C++ does in `engine_cpp.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::{game_commands::xr_rs_game_settings, key_bindings::xr_rs_keys_begin, text_and_console::string_table::xr_rs_texts_start};
use crate::configs::xr_rs_config_float;
use crate::engine_core::{configs::{self, settings}, program as core_program, say::flush};
use crate::core_math::{ffi::keep_shader_files, start::is_given};
use crate::engine_cpp::{self as cpp, is, say, the, Ask};
use crate::engine_device::{device::device, reshade};
use crate::engine_settings::{flags, psDeviceFlags};
use crate::gpu::renderdoc::begin_with_options;
use crate::input::owner;
use crate::monitor_list::{self, Token};
use crate::program::{heap_for_small_blocks, monitor_name, only_instance, show_picture, word_after, Helpers, Monitor};
use crate::text_and_console::console_window::{self};
use crate::text_and_console::settings::execute;
use crate::windows_api::*;
use crate::engine_commands::xr_rs_console_load;
use crate::sound::engine::game as sound;
use crate::{application, benchmark, crash, discord, engine_device::{self, card}, events, game_window, light_anim, scheduler};
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, Once};

/// The numbers of `resource.h`: the picture at the start and its window, and the icon of the game
const DIALOG: usize = 106;
const PICTURE: i32 = 1007;
const ICON: usize = 111;

/// The picture at the start, until the game has its own window
static LOGO: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// What stands in the command line from there on, past the minus: `start server(...)` is a command itself
fn command<'a>(line: &'a CStr, option: &[u8]) -> Option<&'a CStr> {
    let at = line.to_bytes().windows(option.len()).position(|w| w == option)?;
    CStr::from_bytes_with_nul(&line.to_bytes_with_nul()[at + 1..]).ok()
}

/// What `-start` asks for, until the main menu has been up for so long. For measuring how a save is loaded from the
/// menu, as a player does it.
struct Waiting {
    command: CString,
    ms: u32,
    menu_since: Option<u32>,
}

static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);

fn waiting() -> MutexGuard<'static, Option<Waiting>> {
    WAITING.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// `-menu_first`: for so long the main menu is up before the game starts. At most an hour
fn menu_first(line: &[u8]) -> Option<u32> {
    const NAME: &[u8] = b"-menu_first ";
    let at = line.windows(NAME.len()).position(|w| w == NAME)?;
    let text = line[at + NAME.len()..].trim_ascii_start();
    let digits = text.strip_prefix(b"+").unwrap_or(text).iter().take_while(|c| c.is_ascii_digit());
    let seconds = digits.fold(0u32, |n, c| (n * 10 + (c - b'0') as u32).min(3600));
    (seconds > 0).then_some(seconds * 1000)
}

/// The word after an option, no longer than the C++ had room for
fn word(line: &CStr, option: &[u8], room: usize) -> CString {
    let word = word_after(line.to_bytes(), option).unwrap_or_default();
    CString::new(&word[..word.len().min(room - 1)]).unwrap_or_default()
}

/// The list of folders when the command line names none: the first line of a file beside the program that has the
/// program's name and ends with `.fsltx`. So a start without its options can't write into another setup's saves.
/// Without such a file nothing changes.
fn own_folders(room: usize) -> CString {
    let named = std::env::current_exe().ok().and_then(|program| std::fs::read(program.with_extension("fsltx")).ok());
    let named = named.as_deref().map(first_line).unwrap_or_default();
    CString::new(if named.len() < room { named } else { &[] }).unwrap_or_default()
}

fn first_line(text: &[u8]) -> &[u8] {
    text.split(|&c| c == b'\n').next().unwrap_or_default().trim_ascii()
}

/// From the player's settings to the main loop and back to nothing. A benchmark does it several times.
unsafe fn play() {
    let is_benchmark = || is(Ask::IsBenchmark);
    monitor_list::fill();
    sound::sound_create(0);
    console_window::player_settings();
    sound::sound_create(1);
    choose_monitor();
    game_window::choose_monitor_again();
    commands();

    // Until the game is there: the end of it is in `engine_device`
    keep_shader_files(true);
    engine_device::create();
    if light_anim::xr_rs_lanims_load() == 0 {
        panic!("lanims.xr is damaged");
    }
    application::begin();
    crate::persistent::begin();
    crate::level_space::begin();
    DestroyWindow(LOGO.swap(null_mut(), Relaxed));
    discord::begin();
    say(match reshade::begin() {
        false => "[ReShade]: ReShade not installed or version too old - didn't load compatibility addon",
        true => "[ReShade]: Loaded compatibility addon",
    });

    say("* [x-ray]: Starting Main Loop");
    engine_device::run();

    discord::clear();
    reshade::end();
    crate::level_space::end();
    crate::persistent::end();
    application::end();
    events::dump();
    owner::end();
    // A benchmark goes on with the same settings and console
    if !is_benchmark() {
        configs::forget_settings();
    }
    light_anim::xr_rs_lanims_clear();
    if !is_benchmark() {
        execute(b"cfg_save");
        console_window::close();
        console_window::end();
    } else {
        console_window::close();
    }
    sound::sound_destroy();
    monitor_list::forget();

    engine_device::destroy();
    // This should prevent empty log file in some cases
    flush();
    scheduler::end();
    events::dump();
}

fn choose_monitor() {
    match monitor_name(the().params().to_bytes()) {
        Monitor::NotAsked => {}
        Monitor::Named(name) => {
            monitor_list::choose(&CString::new(name).unwrap_or_default());
            say([b"* vid_monitor: CLI override -> '", name, b"'"].concat());
        }
        Monitor::TooLongOrEmpty => say("! vid_monitor: CLI flag ignored (malformed value)"),
        Monitor::NoName => say("! vid_monitor: CLI flag ignored (no value)"),
    }
}

/// `-start` and `-load`
fn commands() {
    *waiting() = None;
    let params = the().params();
    if let Some(start) = command(params, b"-start ").filter(|_| is_given("start")) {
        match menu_first(params.to_bytes()) {
            Some(ms) => *waiting() = Some(Waiting { command: start.into(), ms, menu_since: None }),
            None => execute(start.to_bytes()),
        }
    }
    // Without a word after it the C++ read from address 1.
    if let Some(load) = command(params, b"-load ").filter(|_| is_given("load")) {
        execute(load.to_bytes());
    }
}

/// `start_after_menu`, in each frame. `now` goes on while the menu pauses the game.
pub(crate) fn frame(has_level: bool, menu_is_up: bool, now: impl FnOnce() -> u32) {
    let mut waiting = waiting();
    let Some(start) = &mut *waiting else { return };
    if has_level {
        *waiting = None; // somebody was faster
        return;
    }
    if !menu_is_up {
        return;
    }
    let now = now();
    let Some(since) = start.menu_since else {
        start.menu_since = Some(now);
        let text = format!("* -menu_first: the main menu is up, the game starts in {} ms", start.ms);
        drop(waiting);
        return say(text);
    };
    if now.wrapping_sub(since) >= start.ms {
        let start = waiting.take();
        drop(waiting);
        say("* -menu_first: the game starts now");
        execute(start.map(|start| start.command).unwrap_or_default().to_bytes());
    }
}

/// In the log: files in the gamedata folder, without those from .db? archives
#[cfg(windows)]
fn loose_files() {
    const MOST: usize = 100;
    let Some(files) = crate::file_system::system::of_the_game() else { return };
    let mut count = 0;
    let total = files.loose_files(b"$game_data$", MOST, |name| {
        count += 1;
        say([b"gamedata: '", name.to_bytes(), b"'"].concat());
    }) as usize;
    if count == MOST && total > MOST {
        say(format!("gamedata: ... {} more ...", total - MOST));
    }
}

#[cfg(not(windows))]
fn loose_files() {}

/// `CRenderDevice::Initialize`: the clocks, and the window with nothing in it
unsafe fn engine() {
    let clocks = &mut (*device()).clocks;
    clocks.game.start();
    clocks.real.start();
    scheduler::begin();
    say("Initializing Engine...");
    let window = the().window;
    if (*window).is_null() {
        *window = game_window::create(ICON);
    }
    crate::editor::begin();
}

/// The file with the player's settings
fn settings_file(params: &CStr) -> CString {
    let named = if is_given("ltx") { word(params, b"-ltx ", 64) } else { CString::default() };
    if named.is_empty() { c"user.ltx".into() } else { named }
}

unsafe fn renderer_and_game() {
    psDeviceFlags.set(psDeviceFlags.get() & !(flags::rsR2 | flags::rsR3));
    say("Loading DLL: xrRender_R4.dll");
    card::renderer_begins();
    say("Loading DLL: xrGame.dll");
    xr_rs_game_settings();
    xr_rs_keys_begin();
    xr_rs_texts_start();
}

/// `WinMain_impl`
unsafe fn program(line: &CStr) {
    crash::begin();
    heap_for_small_blocks();
    // A second instance from the same folder ends at once.
    let Ok(mutex) = only_instance() else { return };
    LOGO.store(show_picture(&game_window::screen(true), DIALOG, PICTURE), Relaxed);
    let mut folders = word(line, b"-fsltx ", 520);
    if folders.is_empty() {
        folders = own_folders(520);
    }
    core_program::begin(b"xray", (!folders.is_empty()).then(|| folders.to_bytes()));
    begin_with_options();
    configs::read_settings();
    crate::the_game::new_games_go_at(xr_rs_config_float(settings(), c"alife".as_ptr(), c"time_factor".as_ptr()));
    say("X-Ray Monolith v1.5.3");
    loose_files();
    if settings().section(b"string_table").is_some_and(|all| all.line(b"no_native_input").is_some()) {
        core_program::CORE.hide_names();
    }

    let mut helpers = Helpers::off();
    if game(line) && !mutex.is_null() {
        CloseHandle(mutex);
    }
    helpers.back();
}

/// The game itself, or benchmarks instead of it. Whether it was the game
unsafe fn game(line: &CStr) -> bool {
    engine();
    owner::begin();
    let settings = settings_file(the().params());
    console_window::begin(&settings);
    renderers();
    const BENCHMARK: &[u8] = b"-batch_benchmark ";
    if has(line, BENCHMARK) {
        let file = word(the().params(), BENCHMARK, 64);
        for number in 0.. {
            if !benchmark::take(&file, number) {
                break;
            }
            if number > 0 {
                owner::begin();
                engine();
            }
            renderer_and_game();
            play();
        }
        return false;
    }
    crash::IGNORES_CHECKS = !is_given("dbgdev");
    say([b"command line ", the().params().to_bytes()].concat());
    if is_given("r2a") {
        execute(b"renderer renderer_r2a");
    } else if is_given("r2") {
        execute(b"renderer renderer_r2");
    } else {
        // Which one the player's settings name
        xr_rs_console_load(settings.as_ptr(), c"renderer ".as_ptr());
    }
    renderer_and_game();
    execute(b"stat_memory_async");
    play();
    core_program::core_destroy(&raw mut core_program::CORE);
    true
}

/// `vid_quality_token`: the renderers for the options. There is only one, and its name is what user.ltx has.
struct Renderers([Token; 2]);
// SAFETY: its texts stay.
unsafe impl Sync for Renderers {}
static RENDERERS: Renderers = Renderers([Token { name: c"renderer_r4".as_ptr(), id: 0 }, Token { name: null(), id: -1 }]);

fn renderers() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if !is_given("perfhud_hack") {
            say("Loading DLL: xrRender_R4.dll");
            // SAFETY: it only looks for the libraries.
            if !unsafe { card::has_direct3d() } {
                panic!("No valid renderer found, please use a render system that's supported by your PC");
            }
        }
        say("Available render modes[1]:");
        say("[renderer_r4]");
    });
}
pub(crate) fn renderer_names() -> *const Token {
    renderers();
    RENDERERS.0.as_ptr()
}

fn has(line: &CStr, option: &[u8]) -> bool {
    line.to_bytes().windows(option.len()).any(|w| w == option)
}

variables_for_cpp! {
    /// How much faster than ours the time of a new game goes
    "?g_fTimeFactor@@3MA" TIME_FACTOR: f32 = 10.0;
}
cpp::imports! { "";
    fn XR_EARLY_INIT();
}

/// The graphics card for games, on laptops that have two: the drivers look for these two names among the exports of the program, which the
/// linker is told in xrEngine.vcxproj and rust/engine/build.rs.
#[cfg(windows)]
#[no_mangle]
#[used]
#[allow(non_upper_case_globals)]
pub static NvOptimusEnablement: u32 = 1;
#[cfg(windows)]
#[no_mangle]
#[used]
#[allow(non_upper_case_globals)]
pub static AmdPowerXpressRequestHighPerformance: u32 = 1;

/// The first line of the program. The part of the low addresses that the scripts need is taken before anything else can take it.
///
/// # Safety
/// Only Windows calls it.
#[cfg_attr(windows, no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn WinMain(_: Handle, _: Handle, line: *const core::ffi::c_char, _: i32) -> i32 {
    XR_EARLY_INIT();
    crate::program::see_real_pixels();
    CoInitializeEx(null_mut(), 0); // for many threads
    program(CStr::from_ptr(line));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_folders_beside_the_program() {
        assert_eq!(first_line(b"fsgame_rust.ltx\r\nsecond"), b"fsgame_rust.ltx");
        assert_eq!(first_line(b"  my.ltx "), b"my.ltx");
        assert_eq!(first_line(b""), b"");
        assert!(own_folders(520).is_empty());
    }

    #[test]
    fn commands_of_the_line() {
        assert_eq!(command(c"-x -start server(a/single) client", b"-start "), Some(c"start server(a/single) client"));
        assert_eq!(command(c"-x -start", b"-start "), None);
        assert_eq!(menu_first(b"-menu_first  12 -x"), Some(12000));
        assert_eq!(menu_first(b"-menu_first 99999999999"), Some(3_600_000));
        assert_eq!(menu_first(b"-menu_first -5"), None);
        assert_eq!(menu_first(b"-menu_first x"), None);
        assert_eq!(word(c"-b abcdef", b"-b ", 4).as_c_str(), c"abc");
    }
}

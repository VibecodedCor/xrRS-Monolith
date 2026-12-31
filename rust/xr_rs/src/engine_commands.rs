//! The main engine's console commands that do more than setting a value: which game to start, the size of the picture,
//! screens and sound devices, files of settings, the list of all commands. Port of the classes in
//! `src/xrEngine/xr_ioc_cmd.cpp`, which are gone. The other commands and all values are in
//! [`crate::engine_settings`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_cpp::self as cpp;
use crate::engine_device::card;
use crate::engine_device::{self, data};
use crate::engine_settings::{self, flags::*, *};
use crate::file_system::game::files;
use crate::game_window::{xr_rs_window_confine, xr_rs_window_set_monitor};
use crate::core_math::start::is_given;
use crate::gpu::dx11::screen_colors::xr_rs_screen_set_colors;
use crate::gpu::renderdoc;
use crate::num::{atoi, scan_size};
use crate::text_and_console::console::{self, Tell};
use crate::text_and_console::{console_ffi, console_window};
use crate::environment;
use crate::sound::engine::game as sound;
use crate::windows_api as api;
use crate::{events, monitor_list, program_order};
use crate::text_and_console::settings::{self, Choice, Command, Takes, choices, execute, say};
use std::ffi::{CStr, CString, c_char};
use std::ptr::{null, null_mut};

/// The commands of the main engine
/// # Safety
/// The main thread, once the program knows its options
pub(crate) unsafe fn begin() {
    console_ffi::add(engine_settings::COMMANDS.iter().chain(MORE).chain(COMMANDS).chain([&MEASURE]));
    if is_given("dbgdev") {
        console_ffi::add([&FREELOOK]);
    }
}

fn is_ready() -> bool {
    // SAFETY: as above
    unsafe { (*data()).is_ready != 0 }
}
/// The game stops, with this next event of the engine.
fn disconnect() {
    events::defer(c"KERNEL:disconnect", 0, 0);
}
/// The next events: a game that runs ends, and this one starts.
fn start_game(server: Option<&CStr>, client: &CStr) {
    if crate::the_level::is_there() {
        disconnect();
    }
    let copy = |text: &CStr| cpp::copy(text) as u64;
    events::defer(c"KERNEL:start", server.map_or(0, copy), copy(client));
}
/// False: the picture cannot go there now.
fn set_monitor(name: &CStr) -> bool {
    monitor_list::choose(name);
    if !is_ready() {
        xr_rs_window_set_monitor(null_mut());
        return true;
    }
    let mut to = monitor_list::wanted();
    unsafe {
        if to.is_null() {
            const NEAREST_TO_FIRST: u32 = 1;
            let mut at = api::Point::default();
            api::GetCursorPos(&mut at);
            to = api::MonitorFromPoint(at, NEAREST_TO_FIRST);
        }
        engine_device::switch(to)
    }
}

static MEASURE: Command = Command::does(c"prof_capture", measure).not_alone().about("frame count, records that many frames to logs\\profile.json");
static FREELOOK: Command = g_freelook_z_offset.float(c"g_freelook_z_offset_factor", -3.0, 3.0);

static COMMANDS: &[Command] = &[
    // General
    Command::does(c"help", |_, _| help()),
    Command::does(c"quit", |_, _| {
        settings::hide();
        disconnect();
        events::defer(c"KERNEL:quit", 0, 0);
    }),
    Command::does(c"start", start_command).not_alone().as_typed(),
    Command::does(c"disconnect", |_, _| disconnect()),
    Command::does(c"cfg_save", |_, args| cfg_save(args)),
    Command::does(c"cfg_load", |_, args| cfg_load(args, b"")).not_alone(),
    Command::does(c"dump_cvar", |_, _| dump()),
    Command::does(c"rdoc_capture", |c, args| match number(args, 1, 1, 60) {
        Some(frames) => unsafe { renderdoc::xr_rs_renderdoc_capture(frames as u32) },
        None => c.refuse(),
    })
    .about("frame count in range [1,60], 1 when omitted"),
    Command::does(c"rdoc_open", |_, _| unsafe { renderdoc::xr_rs_renderdoc_open() }),
    Command::does(c"rdoc_overlay", renderdoc_overlay).about("0 hides, 1 shows, empty prints the state"),
    Command::does(c"hide", |_, _| settings::hide()).about("hide console"),
    Command::does(c"rs_editor", |_, _| unsafe { crate::editor::show(true) }),
    Command::does(c"env_mods_reload", |_, _| match Some(()).filter(|()| crate::the_level::is_there()).and_then(|()| unsafe { environment::reload_modifiers() }) {
        None => say("! env_mods_reload: no level loaded"),
        Some(count) => say(format!("* env_mods_reload: {count} modifier(s) active")),
    }),
    // The picture
    g_screenmode.choice(c"rs_screenmode", &SCREEN_MODES).runs(screen_mode),
    ps_gamma.float(c"rs_c_gamma", 0.5, 1.5).runs(gamma),
    ps_brightness.float(c"rs_c_brightness", 0.5, 1.5).runs(gamma),
    ps_contrast.float(c"rs_c_contrast", 0.5, 1.5).runs(gamma),
    found(c"vid_mode", || unsafe { card::sizes() }).runs(video_mode).text(video_mode_text).about("change screen resolution WxH"),
    found(c"vid_monitor", || monitor_list::tokens().cast())
        .runs(|_, args| with(args, |name| {
            if !engine_device::is_main_thread() {
                return engine_device::for_main_thread(&[b"vid_monitor ", args].concat());
            }
            if !set_monitor(name) {
                say([b"! vid_monitor: live switch unavailable; restart to apply '", args, b"'"].concat());
            }
        }))
        .as_typed()
        .text(monitor)
        .saved(|| console::save_line(b"vid_monitor", &monitor())),
    Command::new(c"renderer", renderer_value.as_ptr().cast(), Takes::Found(renderers)).runs(renderer).saved(|| {
        // (always there: the list has only this one)
        if is_given("r2") { vec![] } else { console::save_line(b"renderer", b"renderer_r4") }
    }),
    Command::does(c"vid_restart", |_, _| restart_picture()),
    Command::does(c"part_export", |_, _| {
        say("Exporting particles...");
        unsafe { card::export_particles() }
    }),
    Command::does(c"part_import", |_, _| {
        say("Importing particles...");
        unsafe { card::import_particles() }
    }),
    scope_scrollpower.float(c"scope_factor", 0.01, 1.0).runs(|c, args| {
        c.set(args);
        crate::items::gun::scroll_power_changed()
    }),
    // Sound
    Command::does(c"snd_restart", |_, _| unsafe { sound::sound_restart() }),
    snd_doppler_smoothing.int(c"snd_doppler_smoothing", 1, 100).runs(|c, args| {
        c.set(args);
        snd_doppler_alpha.set(doppler_alpha(snd_doppler_smoothing.get()));
    }),
    found(c"snd_device", || sound::devices().cast())
        .runs(|_, args| {
            if !sound::devices().is_null() && !args.eq_ignore_ascii_case(&sound_device()) {
                with(args, |name| unsafe { sound::choose_device(name) });
            }
        })
        .as_typed()
        .text(sound_device)
        .saved(|| console::save_line(b"snd_device", &sound_device())),
];

static SCREEN_MODES: [Choice; 4] = choices([(c"fullscreen", 2), (c"borderless", 1), (c"windowed", 0)]);

fn renderers() -> *const Choice {
    program_order::renderer_names().cast()
}

/// One whose value is not a number but the name of something that was found
const fn found(name: &'static CStr, list: fn() -> *const Choice) -> Command {
    Command::new(name, std::ptr::null_mut(), Takes::Found(list))
}

/// Hands over a text that ends with a zero.
fn with<R>(text: &[u8], to: impl FnOnce(&CStr) -> R) -> R {
    to(&CString::new(text).unwrap_or_default())
}
/// One that C++ has
fn text_of(text: *const c_char) -> Vec<u8> {
    if text.is_null() { vec![] } else { unsafe { CStr::from_ptr(text) }.to_bytes().to_vec() }
}

// ---- The picture and the sound ----

fn restart_picture() {
    if is_ready() {
        unsafe { engine_device::reset() };
    }
}

fn screen_mode(c: &'static Command, args: &[u8]) {
    let before = g_screenmode.get();
    c.set(args);
    if is_ready() {
        if before != g_screenmode.get() {
            restart_picture();
        }
        unsafe { xr_rs_window_confine() };
    }
}

fn gamma(c: &'static Command, args: &[u8]) {
    c.set(args);
    xr_rs_screen_set_colors(ps_gamma.get(), ps_brightness.get(), ps_contrast.get());
    unsafe { engine_device::show_colors() };
}

fn video_mode(_: &'static Command, args: &[u8]) {
    let Some((width, height)) = scan_size(args) else { return say([b"! Wrong video mode [", args, b"]"].concat()) };
    let new = [width as u32, height as u32];
    if new != psCurrentVidMode.get() {
        psCurrentVidMode.set(new);
        restart_picture();
    }
}
fn video_mode_text() -> Vec<u8> {
    let [width, height] = psCurrentVidMode.get().map(|v| v as i32);
    format!("{width}x{height}").into()
}

fn monitor() -> Vec<u8> {
    text_of(monitor_list::chosen_name())
}
fn sound_device() -> Vec<u8> {
    text_of(unsafe { sound::chosen_device() })
}

/// There is only one left.
fn renderer(c: &'static Command, args: &[u8]) {
    // From a user.ltx or a shortcut of a game that still had them
    let is_gone = [&b"renderer_r1"[..], b"renderer_r2a", b"renderer_r2", b"renderer_r2.5", b"renderer_r3"].contains(&args);
    if is_gone {
        say([b"* '", args, b"' is no longer in this game, it draws with DirectX 11"].concat());
    }
    c.set(if is_gone { b"renderer_r4" } else { args });
    psDeviceFlags.set(psDeviceFlags.get() & !(rsR2 | rsR3) | rsR4);
    r2_sun_static.set(0);
    r2_advanced_pp.set(1);
}

// ---- Looking for mistakes ----

fn measure(c: &'static Command, args: &[u8]) {
    let frames = atoi(args);
    if frames <= 0 {
        return c.refuse();
    }
    let left = crate::engine_core::profiler::record_frames(frames);
    if left > 0 {
        say(format!("! profiler capture already running, {left} frames left"));
    }
}

fn renderdoc_overlay(c: &'static Command, args: &[u8]) {
    if args.is_empty() {
        let shown = unsafe { renderdoc::xr_rs_renderdoc_is_shown() };
        return say(format!("* [RDC] overlay {}", if shown { "on" } else { "off" }));
    }
    match number(args, 0, 0, 1) {
        Some(shown) => unsafe { renderdoc::xr_rs_renderdoc_show(shown != 0) },
        None => c.refuse(),
    }
}

/// `usual` if there is none, None if it is not within the limits
fn number(args: &[u8], usual: i32, least: i32, most: i32) -> Option<i32> {
    let number = if args.is_empty() { usual } else { atoi(args) };
    (least..=most).contains(&number).then_some(number)
}

const KEYS: [&str; 16] = [
    "Key: Ctrl + A         === Select all ",
    "Key: Ctrl + C         === Copy to clipboard ",
    "Key: Ctrl + V         === Paste from clipboard ",
    "Key: Ctrl + X         === Cut to clipboard ",
    "Key: Ctrl + Z         === Undo ",
    "Key: Ctrl + Insert    === Copy to clipboard ",
    "Key: Shift + Insert   === Paste from clipboard ",
    "Key: Shift + Delete   === Cut to clipboard ",
    "Key: Insert           === Toggle mode <Insert> ",
    "Key: Back / Delete          === Delete symbol left / right ",
    "Key: Up   / Down            === Prev / Next command in tips list ",
    "Key: Ctrl + Up / Ctrl + Down === Prev / Next executing command ",
    "Key: Left, Right, Home, End {+Shift/+Ctrl}       === Navigation in text ",
    "Key: PageUp / PageDown      === Scrolling history ",
    "Key: Tab  / Shift + Tab     === Next / Prev possible command from list",
    "Key: Enter  / NumEnter      === Execute current command ",
];

fn help() {
    /// With blanks behind it up to this width
    fn wide(mut text: Vec<u8>, width: usize) -> Vec<u8> {
        text.resize(text.len().max(width), b' ');
        text
    }
    say("- --- Command listing: start ---");
    for command in console_ffi::all() {
        let name = wide(command.name.to_bytes().to_vec(), 20);
        let mut about = command.tell(Tell::Range);
        about.truncate(511);
        say([&name[..], b" (", &wide(console_ffi::status(command), 10), b") --- ", &about].concat());
    }
    KEYS.iter().for_each(|&line| say(line));
    say("- --- Command listing: end ----");
}

fn dump() {
    say("- --- Console variables: start ---");
    for command in console_ffi::all() {
        let value = console_ffi::status(command);
        if !value.is_empty() {
            say([command.name.to_bytes(), b" ", &value].concat());
        }
    }
    say("- --- Console variables: end ---");
}

// ---- Files of settings ----

/// A name in one of the game's folders
pub fn path(folder: &CStr, name: &[u8]) -> Vec<u8> {
    files().path_in(folder, name)
}

/// "c:\\...", which the game does not look for in its own folders
fn has_drive(path: &[u8]) -> bool {
    matches!(path, [_, b':', _, ..])
}

/// Also over a file that is only to be read. False: it cannot be written.
pub(crate) fn write(path: &[u8], text: &[u8]) -> bool {
    let path = String::from_utf8_lossy(path);
    if let Ok(there) = std::fs::metadata(&*path) {
        let mut may = there.permissions();
        if may.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            may.set_readonly(false);
            let _ = std::fs::set_permissions(&*path, may);
        }
    }
    let is_written = std::fs::write(&*path, text).is_ok();
    #[cfg(windows)]
    if is_written {
        // The list has every name in small letters.
        let _ = CString::new(path.to_ascii_lowercase()).map(crate::engine_core::files::list);
    }
    is_written
}

fn cfg_save(args: &[u8]) {
    let name = if args.is_empty() { console_window::file().to_bytes().to_vec() } else { args.to_vec() };
    let file = console::config_name(&if has_drive(&name) { name } else { path(c"$app_data_root$", &name) });
    let mut text = vec![];
    for command in console_ffi::all() {
        text.extend(match command.saved {
            Some(saved) => saved(),
            None => match console_ffi::status(command) {
                value if value.is_empty() => vec![],
                value => console::save_line(command.name.to_bytes(), &value),
            },
        });
    }
    say(if write(&file, &text) {
        [b"Config-file [", &file[..], b"] saved successfully"].concat()
    } else {
        [b"!Cannot store config file [", &file[..], b"]"].concat()
    });
}

/// Runs the lines of a file, those that begin so.
fn cfg_load(args: &[u8], begin: &[u8]) {
    say([b"Executing config-script \"", args, b"\"..."].concat());
    let name = console::config_name(args);
    let in_folders = [c"$app_data_root$", c"$fs_root$"].into_iter().map(|folder| path(folder, &name));
    let file = in_folders.into_iter().find(|file| files().exists(None, file)).unwrap_or(name);
    let Some(text) = files().open(&file) else { return say([b"! Cannot open script file [", &file[..], b"]"].concat()) };
    for line in text.split(|c| b"\r\n".contains(c)) {
        let line = line.split(|&c| c == 0).next().unwrap_or(line);
        if !line.starts_with(begin) {
            continue;
        }
        execute(line);
    }
    say([b"[", &file[..], b"] successfully loaded."].concat());
}

/// `cfg_load`, but only for the lines that begin so
///
/// # Safety
/// Both end with a zero.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_console_load(file: *const c_char, begin: *const c_char) {
    cfg_load(&text_of(file), &text_of(begin));
}

// ---- Which game to start ----

fn start_command(_: &'static Command, args: &[u8]) {
    match start(args) {
        Start::Nothing => say([b"! Can't start game without client. Arguments: '%s'. ", args].concat()),
        Start::Demo(demo) => say([b"! Recordings of games of several players cannot be played any more: ", &demo[..]].concat()),
        Start::Game { server, client } => with(&client, |client| {
            if server.is_empty() {
                start_game(None, client)
            } else {
                with(&server, |server| start_game(Some(server), client))
            }
        }),
    }
}

/// The room for each of its texts
const ROOM: usize = 4096;

#[derive(Debug, PartialEq)]
enum Start {
    /// There is no client.
    Nothing,
    Game { server: Vec<u8>, client: Vec<u8> },
    Demo(Vec<u8>),
}

fn find(text: &[u8], word: &[u8]) -> Option<usize> {
    text.windows(word.len()).position(|w| w == word)
}

/// What is in the brackets behind the first `name`. The closing one may be missing.
fn in_brackets<'a>(args: &'a [u8], name: &[u8]) -> &'a [u8] {
    let behind = find(args, name).map_or(&b""[..], |at| &args[at + name.len()..]);
    let Some(text) = behind.strip_prefix(b"(") else { return b"" };
    let end = text.iter().position(|&c| c == b')').unwrap_or(text.len());
    &text[..end.min(ROOM - 1)]
}

/// Everything in small letters but what follows `name=`, up to the next `/`
fn lower_but_name(text: &[u8]) -> Vec<u8> {
    let mut lower = text.to_ascii_lowercase();
    if let Some(at) = find(&lower, b"name=") {
        let begin = at + 5;
        let end = lower[at..].iter().position(|&c| c == b'/').map_or(lower.len(), |n| at + n);
        if begin < end {
            lower[begin..end].copy_from_slice(&text[begin..end]);
        }
    }
    lower
}

fn start(args: &[u8]) -> Start {
    let server = in_brackets(args, b"server").to_ascii_lowercase();
    let mut client = lower_but_name(in_brackets(args, b"client"));
    let demo = in_brackets(args, b"demo");
    if client.is_empty() && find(&server, b"single").is_some() {
        client = b"localhost".to_vec();
    }
    if !demo.is_empty() {
        Start::Demo(demo.into())
    } else if client.is_empty() {
        Start::Nothing
    } else {
        Start::Game { server, client }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games() {
        let game = |server: &str, client: &str| Start::Game { server: server.into(), client: client.into() };
        assert_eq!(start(b"server(All/Single/alife/new) client(localhost)"), game("all/single/alife/new", "localhost"));
        assert_eq!(start(b"server(Save/SINGLE"), game("save/single", "localhost"));
        assert_eq!(start(b"client(HOST/Name=Cor/PSW=A)"), game("", "host/name=Cor/psw=a"));
        assert_eq!(start(b"server(x)"), Start::Nothing);
        assert_eq!(start(b"demo(My.demo)"), Start::Demo(b"My.demo".to_vec()));
        assert_eq!(start(b"client (a)"), Start::Nothing);
    }

    #[test]
    fn words() {
        assert_eq!(number(b"61", 1, 1, 60), None);
        assert_eq!(number(b"", 1, 1, 60), Some(1));
        assert!(has_drive(b"c:\\a") && !has_drive(b"c:"));
    }
}

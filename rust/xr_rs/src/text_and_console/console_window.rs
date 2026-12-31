//! `CConsole` (`src/xrEngine/XR_IOConsole.h`): the window of the console over the picture, who tells it of keys and frames, and
//! what the rest of the game asks of the console.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::console_ffi::{self as ffi, command, execute, the_console, Console};
use super::console_view::View;
use super::game_font::GameFont;
use super::values::Value;
use crate::engine_cpp::{self as cpp, during, is, the, Ask, During, List, OnIt, Told};
use crate::engine_device::data;
use crate::engine_settings::{flags, psDeviceFlags, psSoundOcclusionScale};
use crate::graphics::picture_list;
use crate::graphics::painter::ShaderRef;
use crate::input::owner;
use crate::input::receivers::{Own, Receiver, Table};
use crate::weather_config::Section;
use crate::{callback_lists, engine_commands, stats};
use core::cell::RefCell;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::ffi::CString;
use std::sync::{Mutex, OnceLock, PoisonError};

/// Priorities of the lists of those who are told
const NORMAL: i32 = 0x2222_2222;
const OVER_THE_PICTURE: i32 = 1;

static IS_OPEN: AtomicBool = AtomicBool::new(false);
/// The name of the file with the player's settings
static FILE: OnceLock<CString> = OnceLock::new();

/// Only for the thread that draws
struct Looks {
    /// The second one for what is marked in the typed line
    fonts: Option<[GameFont; 2]>,
    back: Option<ShaderRef>,
}
static LOOKS: Mutex<Looks> = Mutex::new(Looks { fonts: None, back: None });

static KEYS: Table = Table { wheel, key_press, key_release, key_hold, ..Table::USUAL };
static RECEIVER: Own = Own::new(&KEYS);
static FRAME: Told<OnIt> = Told::new(&(on_frame as OnIt));
static DRAW: Told<OnIt> = Told::new(&(on_draw as OnIt));
static NEW_SIZE: Told<OnIt> = Told::new(&(on_new_size as OnIt));

// ---- its life ----

/// The console and the commands of the engine are there. `file`: the name of the file with the player's settings
/// # Safety
/// The main thread, once the settings of the game are there
pub(crate) unsafe fn begin(file: &CStr) {
    let _ = FILE.set(file.into());
    if the_console().is_none() {
        ffi::begin();
        tell(List::NewSize, &NEW_SIZE, NORMAL);
    }
    let lines = (*cpp::settings()).lines();
    psSoundOcclusionScale.set(Section::new(&lines, c"sound").float(c"occlusion_scale").clamp(0.1, 0.5));
    engine_commands::begin();
}
/// The commands go. In a benchmark the console stays for the next one.
pub(crate) fn close() {
    LOOKS.lock().unwrap_or_else(PoisonError::into_inner).fonts = None;
    ffi::clear();
}
/// # Safety
/// The main thread, after [`close`]
pub(crate) unsafe fn end() {
    ffi::save();
    LOOKS.lock().unwrap_or_else(PoisonError::into_inner).back = None;
    tell_no_more(List::NewSize, &NEW_SIZE);
    ffi::end();
}
/// What the player set in earlier games
pub(crate) fn player_settings() {
    execute(b"default_controls");
    execute([b"cfg_load ", file().to_bytes()].concat());
    if value(c"dump_cvar_enable").is_some_and(|v| is_on(&v)) {
        execute(b"dump_cvar");
    }
}
pub fn file() -> &'static CStr {
    FILE.get().map_or(c"user.ltx", |name| name)
}

unsafe fn tell(list: List, who: &'static Told<OnIt>, priority: i32) {
    callback_lists::xr_rs_callbacks_add(&mut *the().list(list), who.object(), priority, 0);
}
unsafe fn tell_no_more(list: List, who: &'static Told<OnIt>) {
    callback_lists::xr_rs_callbacks_remove(&mut *the().list(list), who.object());
}

// ---- open and closed ----

pub fn is_open() -> bool {
    IS_OPEN.load(Relaxed)
}
/// Only the main thread opens and closes it.
pub fn show() {
    let Some(c) = the_console().filter(|_| !IS_OPEN.swap(true, Relaxed)) else { return };
    ffi::opens(c);
    owner::capture(RECEIVER.address());
    // SAFETY: the main thread, and they stay.
    unsafe {
        tell(List::Render, &DRAW, OVER_THE_PICTURE);
        tell(List::Frame, &FRAME, NORMAL);
    }
}
pub fn hide() {
    let Some(c) = the_console().filter(|_| IS_OPEN.swap(false, Relaxed)) else { return };
    ffi::closes(c);
    // SAFETY: as in `show`
    unsafe {
        tell_no_more(List::Frame, &FRAME);
        tell_no_more(List::Render, &DRAW);
    }
    owner::release(RECEIVER.address());
}

unsafe extern "C-unwind" fn on_frame(_: *mut c_void) {
    if let Some(c) = the_console() {
        ffi::frame(c, (*data()).time_continual, (*data()).frame);
    }
}
unsafe extern "C-unwind" fn on_new_size(_: *mut c_void) {
    LOOKS.lock().unwrap_or_else(PoisonError::into_inner).fonts = None;
}
fn on_key(what: fn(&Console, i32, u32), key: i32) {
    if let Some(c) = the_console() {
        what(c, key, unsafe { (*data()).frame });
    }
}
unsafe extern "C-unwind" fn key_press(_: Receiver, key: i32) {
    on_key(ffi::press, key);
}
unsafe extern "C-unwind" fn key_hold(_: Receiver, key: i32) {
    on_key(ffi::hold, key);
}
unsafe extern "C-unwind" fn key_release(_: Receiver, _: i32) {
    if let Some(c) = the_console() {
        ffi::release(c, (*data()).frame);
    }
}
unsafe extern "C-unwind" fn wheel(_: Receiver, direction: i32) {
    if let Some(c) = the_console().filter(|_| is_open()) {
        ffi::wheel(c, direction > 0);
    }
}

// ---- its picture ----

unsafe extern "C-unwind" fn on_draw(_: *mut c_void) {
    if let Some(c) = the_console().filter(|_| is_open()) {
        during(During::Console, || draw(c));
    }
}
unsafe fn draw(c: &Console) {
    if psDeviceFlags.get() & (flags::rsCameraPos | flags::rsStatistic) != 0 {
        during(During::Statistics, || stats::show());
    }
    let mut looks = LOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    let Looks { fonts, back } = &mut *looks;
    if back.is_none() {
        *back = ShaderRef::make(c"hud\\default", c"ui\\ui_console");
    }
    let size = (*data()).size;
    let fonts = fonts.get_or_insert_with(|| {
        [c"hud_font_di", c"hud_font_di2"].map(|section| {
            let mut font = GameFont::of_section(&*cpp::settings(), section, true, false);
            font.pen.height = 0.025 * size[1] as f32;
            font
        })
    });
    let (boxes, texts) = ffi::view(c, |line, tips, log| {
        let view = View {
            font: fonts[0].font(),
            marked_font: fonts[1].font(),
            font_height: fonts[0].pen.height,
            size: size.into(),
            half_width: size[0] as f32 * 0.5,
            over_game: crate::the_level::is_ready() || is(Ask::InMenu),
            cursor: line.shows_cursor(),
            before_cursor: line.before_cursor().to_bytes(),
            parts: line.parts_by_mark().map(CStr::to_bytes),
        };
        (view.rects(tips), view.texts(tips, log))
    });
    picture_list::choose(back.as_ref().map_or(null_mut(), ShaderRef::address));
    picture_list::boxes(&boxes);
    for t in &texts {
        let font = &mut fonts[usize::from(t.marked)];
        font.pen.color = t.color;
        font.go_to(t.x, t.y);
        font.write(&t.text);
    }
    fonts.iter_mut().for_each(|font| font.draw());
}

// ---- which script runs a command ----

thread_local! {
    /// The script and its line, or nothing
    static CALLER: RefCell<Option<CString>> = const { RefCell::new(None) };
}

/// Runs a command of this script. It may throw, or call other scripts that run commands.
pub fn execute_for(caller: &CStr, line: &[u8]) {
    struct Back(Option<CString>);
    impl Drop for Back {
        fn drop(&mut self) {
            CALLER.replace(self.0.take());
        }
    }
    let _back = Back(CALLER.replace((!caller.is_empty()).then(|| caller.into())));
    execute(line);
}

// ---- C interface, declared in src/xrEngine/XR_IOConsole.h ----
//
// SAFETY of all: texts end with a zero. Commands are for the main thread.

fn is_on(v: &Value) -> bool {
    // SAFETY: a command and its value stay.
    unsafe { v.switch().or_else(|| v.int().map(|[now, ..]| now != 0)).unwrap_or(false) }
}
fn value(name: &CStr) -> Option<Value> {
    Value::shown(command(name.to_bytes())?)
}

/// Whose command runs now: the script and its line, or else the file of the player's settings before there is a picture
#[no_mangle]
pub(crate) unsafe extern "C" fn xr_rs_console_caller(to: &mut [u8; 256]) {
    let of_script = CALLER.with_borrow(Clone::clone);
    let usual = || if (*data()).is_ready != 0 { c"console" } else { file() };
    let text = of_script.as_deref().unwrap_or_else(usual).to_bytes();
    let len = text.len().min(to.len() - 1);
    to[..len].copy_from_slice(&text[..len]);
    to[len] = 0;
}
/// The game cannot go on: the log gets all settings, if the player wants that.
pub(crate) unsafe extern "C-unwind" fn crash() {
    if value(c"dump_cvar_enable").is_some_and(|v| is_on(&v)) {
        execute(b"dump_cvar");
    }
}

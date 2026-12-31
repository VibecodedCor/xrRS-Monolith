//! `xr_imgui::ide` (`src/xrEngine/imgui_base.cpp`): the editor over the picture. Its windows are made by scripts and by the
//! timeline, with [Dear ImGui](crate::dear_imgui).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
//!
//! Two fonts are part of the program, both packed with `binary_to_compressed_c.cpp` of Dear ImGui:
//! - `editor/hack-regular.packed`: Hack work is (c) 2018 Source Foundry Authors, MIT License, see
//!   <https://github.com/source-foundry/Hack/blob/master/LICENSE.md>. Bitstream Vera Sans Mono (c) 2003 Bitstream, Inc. (with
//!   Reserved Font Names Bitstream and Vera), Bitstream Vera License. The font binaries are released under a license that permits
//!   unlimited print, desktop, web, and software embedding use for commercial and non-commercial applications.
//! - `editor/fa-solid-900.packed`: Font Awesome Free is free, open source, and GPL friendly. License:
//!   <https://fontawesome.com/license/free>, more at <https://github.com/FortAwesome/Font-Awesome>.

use crate::callback_lists;
use crate::configs::Config;
use crate::dear_imgui::{self as ui, Font};
use crate::engine_cpp::{self as cpp, the, List, OnIt, Told};
use crate::engine_device::{data, window};
use crate::engine_settings::{flags, psDeviceFlags};
use crate::file_system::game::files;
use crate::input::owner;
use crate::input::receivers::{Own, Receiver, Table};
use crate::interface::screen;
use crate::key_bindings;
use crate::math::Vec2;
use crate::text_and_console::console_ffi as console;
use crate::weather_config::Section;
use crate::windows_api::{self as api, Point};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64,
    Ordering::Relaxed,
};
use std::ffi::CString;
use std::sync::{Mutex, Once, OnceLock, PoisonError};

/// Who draws it
#[cfg(windows)]
use crate::graphics::game::windows as picture;
/// The rigs of this have no graphics card.
#[cfg(not(windows))]
#[allow(clippy::missing_safety_doc)]
mod picture {
    pub unsafe fn card(_on: bool) {}
    pub unsafe fn card_reset(_is_over: bool) {}
    pub unsafe fn frame(seconds: f32) {
        super::ui::frame(seconds);
    }
    pub unsafe fn draw() {
        super::ui::draw();
    }
}
const HACK: &[u8] = include_bytes!("editor/hack-regular.packed");
const ICONS: &[u8] = include_bytes!("editor/fa-solid-900.packed");
const HEIGHT: f32 = 16.0;

static IS_SHOWN: AtomicBool = AtomicBool::new(false);
static HAS_INPUT: AtomicBool = AtomicBool::new(false);
/// Whether the cursor of the game was there before the editor took the mouse
static HAD_CURSOR: AtomicBool = AtomicBool::new(true);
static SHOWS_DEMO: AtomicBool = AtomicBool::new(false);
static SHOWS_METRICS: AtomicBool = AtomicBool::new(false);
static DREW: AtomicBool = AtomicBool::new(false);
/// What the letters of the keyboard are written in. 0: what Windows uses
static LETTERS: AtomicU32 = AtomicU32::new(0);
static LAST_FRAME: AtomicU64 = AtomicU64::new(0);
/// `ImFont`, by the names of their files. Dear ImGui keeps them until the end.
static FONTS: Mutex<Vec<(Vec<u8>, usize)>> = Mutex::new(Vec::new());

static INPUT: Table = Table { capture, release, button_press, button_release, wheel, moves, key_press, key_release, ..Table::USUAL };
static RECEIVER: Own = Own::new(&INPUT);
static FRAME: Told<OnIt> = Told::new(&(on_frame as OnIt));
static DRAW: Told<OnIt> = Told::new(&(on_draw as OnIt));
static NEW_SIZE: Told<OnIt> = Told::new(&(on_new_size as OnIt));
static START: Told<OnIt> = Told::new(&(on_start as OnIt));
static END: Told<OnIt> = Told::new(&(on_end as OnIt));

/// Priorities: `REG_PRIORITY_NORMAL`, and after nearly everybody
const NORMAL: i32 = 0x2222_2222;
const LATE: i32 = -5;

unsafe fn tell(list: List, who: &'static Told<OnIt>, priority: i32) {
    callback_lists::xr_rs_callbacks_add(&mut *the().list(list), who.object(), priority, 0);
}
unsafe fn tell_no_more(list: List, who: &'static Told<OnIt>) {
    callback_lists::xr_rs_callbacks_remove(&mut *the().list(list), who.object());
}

// ---- its life. SAFETY of all: only the main thread comes here, and Dear ImGui is there after `begin`. ----

/// Before the window has a picture
pub(crate) unsafe fn begin() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| ui::begin());
    tell(List::NewSize, &NEW_SIZE, NORMAL);
    tell(List::Start, &START, NORMAL);
    tell(List::End, &END, NORMAL);
}
/// The graphics card is there, or goes.
pub(crate) unsafe fn card(on: bool) {
    picture::card(on);
}
/// The picture is about to change, or has.
pub(crate) unsafe fn card_reset(is_over: bool) {
    picture::card_reset(is_over);
}

unsafe extern "C-unwind" fn on_start(_: *mut c_void) {
    static NAMES: OnceLock<[CString; 2]> = OnceLock::new();
    let [windows, log] = NAMES.get_or_init(|| {
        [(c"$app_data_root$", &b"imgui.ini"[..]), (c"$logs$", b"imgui_log.txt")].map(|(folder, name)| c_text(files().path_in(folder, name)))
    });
    ui::files(windows.as_ptr(), log.as_ptr());

    let folder = files().path_in(c"$game_textures$", b"fonts\\");
    let look = Look::of(&[&folder[..], b"$default.ltx"].concat());
    add_font(b"$default", HACK, true, &look);
    let icons = Font { is_snapped: true, are_icons: true, narrowest: HEIGHT * 2.0 / 3.0, ..Look::usual().font(b"", ICONS, true) };
    ui::font(&icons);

    let mut names = [&b"*.ttf"[..], b"*.otf"].map(|mask| files().list(&folder, mask)).concat();
    names.sort();
    for name in names {
        let path = [&folder[..], &name].concat();
        let Some(file) = files().open(&path) else { continue };
        let without_end = |of: &[u8]| of[..of.iter().rposition(|&b| b == b'.').unwrap_or(of.len())].to_vec();
        let look = Look::of(&[&without_end(&path)[..], b".ltx"].concat());
        add_font(&without_end(&name), Vec::leak(file.to_vec()), false, &look);
    }
    tell(List::Frame, &FRAME, LATE);
    tell(List::Render, &DRAW, LATE);
}
unsafe extern "C-unwind" fn on_end(_: *mut c_void) {
    ui::files(null(), null());
    tell_no_more(List::Frame, &FRAME);
    tell_no_more(List::Render, &DRAW);
}
unsafe extern "C-unwind" fn on_new_size(_: *mut c_void) {
    let [width, height] = (*data()).inside;
    ui::screen(width as f32, height as f32);
}

// ---- fonts ----

fn c_text(text: impl Into<Vec<u8>>) -> CString {
    CString::new(text).unwrap_or_default()
}

/// How a font is made: section `font` of the file beside it
#[derive(Clone, Debug, PartialEq)]
struct Look {
    over: [i32; 2],
    is_snapped: bool,
    spacing: [f32; 2],
    offset: [f32; 2],
    ellipsis: u16,
    height: f32,
    narrowest: f32,
    widest: f32,
    brighter: f32,
    density: f32,
}
impl Look {
    fn usual() -> Self {
        Look {
            over: [2, 0], // 0: Dear ImGui chooses
            is_snapped: false,
            spacing: [0.0; 2],
            offset: [0.0; 2],
            ellipsis: 0,
            height: HEIGHT,
            narrowest: 0.0,
            widest: f32::MAX,
            brighter: 1.0,
            density: 1.0,
        }
    }
    fn of(file: &[u8]) -> Self {
        let mut look = Look::usual();
        if !files().exists(None, file) {
            return look;
        }
        let config = Config::of_file(file);
        let lines = config.lines();
        let from = Section::new(&lines, c"font");
        let float = |key: &CStr, usual| from.float_if(key).unwrap_or(usual);
        let whole = |key: &CStr, usual: i32| from.float_if(key).map_or(usual, |x| x as i32);
        let two = |key: &CStr| from.vec2_if(key).map_or([0.0; 2], |v| [v.x, v.y]);
        look.over = [whole(c"oversampleh", 2), whole(c"oversamplev", 1)];
        look.is_snapped = from.ask_text(c"pixelsnaph", false).is_some() && from.yes(c"pixelsnaph");
        look.spacing = two(c"glyphextraspacing");
        look.offset = two(c"glyphoffset");
        look.ellipsis = whole(c"ellipsischar", 0) as u16;
        look.height = float(c"sizepixels", HEIGHT);
        look.narrowest = float(c"glyphminadvancex", 0.0);
        look.widest = float(c"glyphmaxadvancex", f32::MAX);
        look.brighter = float(c"rasterizermultiply", 1.0);
        look.density = float(c"rasterizerdensity", 1.0);
        look
    }
    fn font(&self, name: &[u8], data: &'static [u8], is_packed: bool) -> Font {
        let Look { over, is_snapped, spacing, offset, ellipsis, height, narrowest, widest, brighter, density } = *self;
        Font { name: name.to_vec(), data, is_packed, is_snapped, are_icons: false, over, height, spacing, offset, narrowest, widest, brighter, density, ellipsis }
    }
}
unsafe fn add_font(name: &[u8], data: &'static [u8], is_packed: bool, look: &Look) {
    let font = ui::font(&look.font(name, data, is_packed));
    if font.is_null() {
        crate::configs::stop(&[b"The font cannot be read: ", name].concat());
    }
    let mut all = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    if !all.iter().any(|(other, _)| other == name) {
        all.push((name.to_vec(), font as usize));
    }
}

// ---- a frame ----

unsafe extern "C-unwind" fn on_frame(me: *mut c_void) {
    if (*data()).is_active == 0 {
        return;
    }
    let now = cpp::now();
    let before = LAST_FRAME.swap(now, Relaxed);
    picture::frame((now.saturating_sub(before) as f64 / the().counter().per_second as f64) as f32);
    if !DREW.load(Relaxed) {
        on_new_size(me);
        ui::windows();
    }
    if is_shown() {
        menus();
        for (is_open, is_demo) in [(&SHOWS_DEMO, true), (&SHOWS_METRICS, false)] {
            let mut open = is_open.load(Relaxed);
            if open {
                if is_demo { ui::raw::ShowDemoWindow(&mut open) } else { ui::raw::ShowMetricsWindow(&mut open) }
                is_open.store(open, Relaxed);
            }
        }
    }
    let now = ui::now();
    if now.wants_mouse_moved {
        let mut at = Point { x: now.mouse[0] as i32, y: now.mouse[1] as i32 };
        api::ClientToScreen(window(), &mut at);
        api::SetCursorPos(at.x, at.y);
    }
    // Beside all windows: the player wants to go on.
    if ui::is_double_click_beside() {
        take_input(false);
    }
}
unsafe extern "C-unwind" fn on_draw(_: *mut c_void) {
    picture::draw();
    // The first picture is made in `on_frame`, and with it the second.
    if DREW.swap(true, Relaxed) {
        ui::windows();
    }
}

unsafe fn menus() {
    if ui::menu_bar() {
        if ui::menu(c"File") {
            if ui::item(c"Stats", psDeviceFlags.get() & flags::rsStatistic != 0) {
                psDeviceFlags.set(psDeviceFlags.get() ^ flags::rsStatistic);
            }
            if ui::item(c"Performance", false) {
                console::execute(b"gpu_timeline");
            }
            crate::game_around::editor_drawn(c"MenuFile");
            if ui::item(c"Close", false) {
                show(false);
            }
            ui::raw::EndMenu();
        }
        crate::game_around::editor_drawn(c"MenuBar");
        if ui::menu(c"About") {
            for (name, is_open) in [(c"Demo", &SHOWS_DEMO), (c"Metrics", &SHOWS_METRICS)] {
                if ui::item(name, is_open.load(Relaxed)) {
                    is_open.fetch_xor(true, Relaxed);
                }
            }
            ui::raw::EndMenu();
        }
        ui::raw::EndMainMenuBar();
        crate::game_around::editor_drawn(c"Main");
    }
    ui::dock();
}

// ---- shown, and who has the keys ----

pub fn is_shown() -> bool {
    IS_SHOWN.load(Relaxed)
}
pub fn has_input() -> bool {
    HAS_INPUT.load(Relaxed)
}
/// # Safety
/// The main thread, after [`begin`]. Here and below
pub unsafe fn show(on: bool) {
    if IS_SHOWN.swap(on, Relaxed) != on {
        take_input(on);
        crate::game_around::editor_shown(on);
    }
}
#[allow(clippy::missing_safety_doc)]
pub unsafe fn take_input(on: bool) {
    if HAS_INPUT.swap(on, Relaxed) == on {
        return;
    }
    if on {
        owner::capture(RECEIVER.address());
        ui::cursor(true);
        let at = mouse();
        ui::mouse(at.x as f32, at.y as f32, true);
        HAD_CURSOR.store(screen::xr_rs_cursor_is_shown(), Relaxed);
        screen::xr_rs_cursor_show(false);
    } else {
        owner::release(RECEIVER.address());
        ui::cursor(false);
        let now = ui::now();
        let [width, height] = (*data()).inside;
        screen::xr_rs_cursor_place(&place_of_cursor(now.mouse, [width as f32, height as f32]));
        if HAD_CURSOR.load(Relaxed) {
            screen::xr_rs_cursor_show(true);
        }
    }
}
/// Where the cursor of the game is on its page of 1024 to 768
fn place_of_cursor(at: [f32; 2], inside: [f32; 2]) -> Vec2 {
    Vec2::new((at[0] * (1024.0 / inside[0])).floor(), (at[1] * (768.0 / inside[1])).floor())
}
/// In the window
unsafe fn mouse() -> Point {
    let mut at = Point { x: 0, y: 0 };
    api::GetCursorPos(&mut at);
    api::ScreenToClient(window(), &mut at);
    at
}

// ---- keys and the mouse ----

/// `kQUIT` and `kEDITOR`
const QUIT: u32 = 45;
const EDITOR: u32 = 95;
const RIGHT_CONTROL: i32 = 0x9d;
/// Numbers of DirectInput, left and right, and what Dear ImGui calls either of them
const BOTH: [([i32; 2], i32); 4] = [([0x1d, RIGHT_CONTROL], 1 << 12), ([0x2a, 0x36], 1 << 13), ([0x38, 0xb8], 1 << 14), ([0xdb, 0xdc], 1 << 15)];
/// Numbers of DirectInput, and `ImGuiKey`
#[rustfmt::skip]
const KEYS: &[(u8, u16)] = &[
    (0x1e, 546), (0x30, 547), (0x2e, 548), (0x20, 549), (0x12, 550), (0x21, 551), (0x22, 552), (0x23, 553), (0x17, 554),
    (0x24, 555), (0x25, 556), (0x26, 557), (0x32, 558), (0x31, 559), (0x18, 560), (0x19, 561), (0x10, 562), (0x13, 563),
    (0x1f, 564), (0x14, 565), (0x16, 566), (0x2f, 567), (0x11, 568), (0x2d, 569), (0x15, 570), (0x2c, 571), (0x02, 537),
    (0x03, 538), (0x04, 539), (0x05, 540), (0x06, 541), (0x07, 542), (0x08, 543), (0x09, 544), (0x0a, 545), (0x0b, 536),
    (0x1c, 525), (0x01, 526), (0x0e, 523), (0x0f, 512), (0x39, 524), (0x0c, 598), (0x0d, 602), (0x1a, 603), (0x1b, 605),
    (0x2b, 604), (0x27, 601), (0x28, 596), (0x29, 606), (0x33, 597), (0x34, 599), (0x35, 600), (0x3a, 607), (0x3b, 572),
    (0x3c, 573), (0x3d, 574), (0x3e, 575), (0x3f, 576), (0x40, 577), (0x41, 578), (0x42, 579), (0x43, 580), (0x44, 581),
    (0x57, 582), (0x58, 583), (0x46, 608), (0xc5, 611), (0xd2, 521), (0xc7, 519), (0xc9, 517), (0xd3, 522), (0xcf, 520),
    (0xd1, 518), (0xcd, 514), (0xcb, 513), (0xd0, 516), (0xc8, 515), (0x45, 609), (0xb5, 623), (0x37, 624), (0x4a, 625),
    (0x4e, 626), (0x9c, 627), (0x4f, 613), (0x50, 614), (0x51, 615), (0x4b, 616), (0x4c, 617), (0x4d, 618), (0x47, 619),
    (0x48, 620), (0x49, 621), (0x52, 612), (0x53, 622), (0xdd, 535), (0x8d, 628), (0x1d, 527), (0x2a, 528), (0x38, 529),
    (0xdb, 530), (0x9d, 531), (0x36, 532), (0xb8, 533), (0xdc, 534),
];

unsafe extern "C-unwind" fn capture(_: Receiver) {
    take_input(true);
}
unsafe extern "C-unwind" fn release(_: Receiver) {
    take_input(false);
}
unsafe extern "C-unwind" fn button_press(_: Receiver, button: i32) {
    ui::button(button, true);
}
unsafe extern "C-unwind" fn button_release(_: Receiver, button: i32) {
    ui::button(button, false);
}
unsafe extern "C-unwind" fn wheel(_: Receiver, direction: i32) {
    ui::wheel(direction as f32);
}
unsafe extern "C-unwind" fn moves(_: Receiver, _: i32, _: i32) {
    let at = mouse();
    ui::mouse(at.x as f32, at.y as f32, false);
}
unsafe fn key(number: i32, down: bool) {
    if let Some(&(_, key)) = KEYS.iter().find(|(of, _)| i32::from(*of) == number) {
        ui::key(key.into(), down);
    }
}
unsafe extern "C-unwind" fn key_press(_: Receiver, number: i32) {
    let now = ui::now();
    match key_bindings::xr_rs_keys_action_of(number) {
        QUIT if !now.wants_text => return show(false),
        EDITOR if owner::held(RIGHT_CONTROL) => return take_input(false),
        EDITOR => return show(false),
        _ => {}
    }
    if let Some((_, either)) = BOTH.iter().find(|(both, _)| both.contains(&number)) {
        ui::key(*either, true);
    }
    key(number, true);
}
unsafe extern "C-unwind" fn key_release(_: Receiver, number: i32) {
    if let Some(([left, right], either)) = BOTH.iter().find(|(both, _)| both.contains(&number)) {
        if !owner::held(if number == *left { *right } else { *left }) {
            ui::key(*either, false);
        }
    }
    key(number, false);
}
/// `WM_CHAR`
pub(crate) unsafe fn typed(character: usize) {
    let now = ui::now();
    if now.wants_text {
        const COMPOSED: u32 = 1; // MB_PRECOMPOSED
        let mut letter = 0;
        api::MultiByteToWideChar(LETTERS.load(Relaxed), COMPOSED, &(character as u8), 1, &mut letter, 1);
        ui::letter(letter.into());
    }
}
/// `WM_INPUTLANGCHANGE`
pub(crate) unsafe fn language_changes() {
    const CODE_PAGE: u32 = 0x2000_0000 | 0x1004; // LOCALE_RETURN_NUMBER | LOCALE_IDEFAULTANSICODEPAGE
    let language = (api::GetKeyboardLayout(0) as usize >> 16) as u16;
    let mut page = 0u32;
    if api::GetLocaleInfoA(language.into(), CODE_PAGE, (&raw mut page).cast(), 4) == 0 {
        page = 0;
    }
    LETTERS.store(page, Relaxed);
}

// ---- C interface ----

#[no_mangle]
pub extern "C" fn xr_rs_editor_is_shown() -> bool {
    is_shown()
}
#[no_mangle]
pub extern "C" fn xr_rs_editor_has_input() -> bool {
    has_input()
}
#[no_mangle]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C-unwind" fn xr_rs_editor_show(on: bool) {
    show(on);
}
#[no_mangle]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C-unwind" fn xr_rs_editor_take_input(on: bool) {
    take_input(on);
}
/// # Safety
/// `name` is a text or null.
pub(crate) unsafe fn font_of_name(name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return null_mut();
    }
    let name = CStr::from_ptr(name).to_bytes().to_ascii_lowercase();
    let all = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    all.iter().find(|(of, _)| *of == name).map_or(null_mut(), |(_, font)| *font as *mut c_void)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_there_once() {
        let mut keys: Vec<_> = KEYS.iter().map(|k| k.0).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), KEYS.len());
        assert!(KEYS.contains(&(0x1e, 546)), "A");
        assert!(BOTH.iter().flat_map(|b| b.0).all(|key| keys.contains(&(key as u8))));
    }
    #[test]
    fn the_cursor_goes_where_the_mouse_was() {
        let at = place_of_cursor([960.0, 541.0], [1920.0, 1080.0]);
        assert_eq!([at.x, at.y], [512.0, 384.0]);
    }
}

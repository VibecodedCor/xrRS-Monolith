//! The screen as the interface sees it: how its measures of 1024 by 768 become pixels, where pictures are cut off, the fonts, and
//! the cursor. From `ui_base.cpp`, `UICursor.cpp`, `UIStaticItem.cpp` and `CFontManager` in `src/xrGame`.
//!
//! Only the thread that draws changes what is here, except for the cursor. Others only look at single numbers.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)]

use super::drawing::{Canvas, Clip};
use super::native;
use super::page::{Control, Font, Kind, Owned};
use super::window::{aspect, scissor, scissor_pixels, screen_mode, SCREEN};
use super::window_tree::Face;
use super::{hints, screens};
use crate::configs::Config;
use crate::engine_device::{self as device, List};
use crate::file_system::game::files;
use crate::game_settings::ui_cursor_scale;
use crate::graphics::fill::Align;
use crate::graphics::picture_list::{self as list, Points};
use crate::graphics::shaders::Shader;
use crate::math::scalar::i_floor;
use crate::math::{IVec2, Rect, Vec2};
use crate::text_and_console::game_font::{self, GameFont};
use crate::text_and_console::text_block::{Calls as TextCalls, Screen as TextScreen, TextFont};
use crate::weather_config::Section;
use crate::windows_api as api;
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::Relaxed};

/// Two numbers that others may read while they change
struct Pair([AtomicU32; 2]);
impl Pair {
    const fn new(at: f32) -> Self {
        Pair([AtomicU32::new(at.to_bits()), AtomicU32::new(at.to_bits())])
    }
    fn get(&self) -> Vec2 {
        let [x, y] = &self.0;
        Vec2::new(f32::from_bits(x.load(Relaxed)), f32::from_bits(y.load(Relaxed)))
    }
    fn set(&self, to: Vec2) {
        self.0[0].store(to.x.to_bits(), Relaxed);
        self.0[1].store(to.y.to_bits(), Relaxed);
    }
}

/// Pixels for each measure of the interface, of what is drawn on now
static SCALE: Pair = Pair::new(1.0);
/// `XrRsScreenPoints`: whether something in the world is drawn on. C++ changes it.
#[no_mangle]
static xr_rs_screen_in_world: AtomicU32 = AtomicU32::new(0);
/// What `draw` draws is on something in the world.
pub fn in_world(draw: impl FnOnce()) {
    let before = xr_rs_screen_in_world.swap(1, Relaxed);
    draw();
    xr_rs_screen_in_world.store(before, Relaxed);
}
/// A map is drawn that must not be narrower on a wide screen.
static IS_SQUARE: AtomicBool = AtomicBool::new(false);

/// Only for the thread that draws
struct Cuts {
    /// Of the window, and of the layer with effects while it is drawn
    screen: Clip,
    layer: Option<Clip>,
    /// The screen of a device in the hands
    world: Clip,
    custom: Vec<*const Clip>,
    parts: Vec<Rect>,
}
struct OfTheThreadThatDraws(UnsafeCell<Option<Box<Cuts>>>);
// SAFETY: see its name.
unsafe impl Sync for OfTheThreadThatDraws {}
static CUTS: OfTheThreadThatDraws = OfTheThreadThatDraws(UnsafeCell::new(None));

/// Nobody keeps it over a call.
#[allow(clippy::mut_from_ref)]
unsafe fn cuts() -> &'static mut Cuts {
    (*CUTS.0.get()).get_or_insert_with(|| {
        let none = Clip::default;
        Box::new(Cuts { screen: none(), layer: None, world: none(), custom: Vec::new(), parts: Vec::new() })
    })
}

fn points() -> Points {
    if xr_rs_screen_in_world.load(Relaxed) != 0 { Points::InWorld } else { Points::OnScreen }
}
fn is_in_world() -> bool {
    points() == Points::InWorld
}
fn whole(size: [u32; 2]) -> Rect {
    Rect::new(0.0, 0.0, size[0] as f32, size[1] as f32)
}
fn scale_of(size: [u32; 2]) -> Vec2 {
    Vec2::new(size[0] as f32 / SCREEN.x2, size[1] as f32 / SCREEN.y2)
}
/// How many pixels the screen has for one unit of the interface
pub fn pixels() -> Vec2 {
    scale_of(window_size())
}
fn window_size() -> [u32; 2] {
    // SAFETY: the device lives as long as the engine
    unsafe { (*device::data()).size }
}

/// `ClientToScreenScaled`
pub fn to_screen(at: Vec2) -> Vec2 {
    if is_in_world() { at } else { at.mul_v(SCALE.get()) }
}
/// `ClientToScreenScaledWidth` and `...Height`
pub fn from_screen(size: Vec2) -> Vec2 {
    let scale = SCALE.get();
    if is_in_world() { size } else { Vec2::new(size.x / scale.x, size.y / scale.y) }
}
/// `get_current_kx`. The world and a map that is made for it do not know the shape of the screen.
pub fn narrow() -> f32 {
    if is_in_world() || IS_SQUARE.load(Relaxed) {
        return 1.0;
    }
    let [w, h] = window_size();
    aspect(w as f32, h as f32)
}
/// 0 is 4:3, 1 is 16:9 and 2 is 21:9.
fn mode() -> u8 {
    let [w, h] = window_size();
    screen_mode(w as f32, h as f32)
}
pub fn is_wide() -> bool {
    mode() != 0
}

// ---- cutting off ----

/// Draws only what is inside.
pub unsafe fn clipped(to: &Rect, draw: impl FnOnce()) {
    begin_part(to);
    draw();
    end_part();
}
/// `PushScissor`
pub unsafe fn begin_part(to: &Rect) {
    if is_in_world() {
        return;
    }
    let part = scissor(to, cuts().parts.last().unwrap_or(&SCREEN));
    cuts().parts.push(part);
    let p = scissor_pixels(&part, SCALE.get(), false);
    list::xr_rs_pictures_rectangle(Some(&[p.x1, p.y1, p.x2, p.y2]));
}
/// `PopScissor`
pub unsafe fn end_part() {
    if is_in_world() {
        return;
    }
    cuts().parts.pop();
    let before = cuts().parts.last().map(|part| scissor_pixels(part, SCALE.get(), true));
    list::xr_rs_pictures_rectangle(before.map(|p| [p.x1, p.y1, p.x2, p.y2]).as_ref());
}
/// Pictures are cut off by this shape meanwhile.
pub unsafe fn cut(by: &Clip, draw: impl FnOnce()) {
    cuts().custom.push(by);
    draw();
    cuts().custom.pop();
}
/// The shape of all that is drawn on
pub unsafe fn shape() -> Clip {
    let all = cuts();
    all.layer.as_ref().unwrap_or(&all.screen).clone()
}

// ---- drawing ----

/// One picture, frame or line
pub unsafe fn draw_with(shader: *mut Shader, draw: impl FnOnce(&Canvas)) {
    list::choose(shader);
    let mut texture_size = Vec2::ZERO;
    list::xr_rs_pictures_size_now(&mut texture_size);
    let all = cuts();
    draw(&Canvas {
        scale: to_screen(Vec2::new(1.0, 1.0)),
        texture_size,
        kx: narrow(),
        points: points(),
        screen: all.layer.as_ref().unwrap_or(&all.screen),
        world: &all.world,
        custom: all.custom.last().map(|&clip| &*clip),
    });
    list::xr_rs_pictures_finish();
}
/// A corner of something that is no picture
#[derive(Clone, Copy)]
pub struct Point {
    pub at: Vec2,
    pub uv: Vec2,
    pub color: u32,
}
/// `kind`: of [`list::kind`]
pub unsafe fn draw_points(shader: *mut Shader, kind: u32, corners: impl ExactSizeIterator<Item = Point>) {
    list::xr_rs_pictures_start(corners.len() as u32, kind, points());
    for p in corners {
        list::xr_rs_pictures_point(p.at.x, p.at.y, 0.0, p.color, p.uv.x, p.uv.y);
    }
    list::choose(shader);
    list::xr_rs_pictures_finish();
}
/// Rectangles in pixels, of which only what is in `part` is seen. That stays so until [`end_part`].
pub unsafe fn draw_quads(shader: *mut Shader, quads: &[[f32; 8]], color: u32, part: &Rect) {
    list::xr_rs_pictures_start(quads.len() as u32 * 6, list::kind::TRIANGLES, points());
    list::xr_rs_pictures_quads(quads.as_ptr().cast(), quads.len() as u32, color);
    begin_part(part);
    list::choose(shader);
    list::xr_rs_pictures_finish();
}

// ---- the layer that goes through effects ----

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_screen_layer(begins: bool) {
    let mut fonts = Vec2::new(1.0, 1.0);
    if begins {
        let size = crate::graphics::renderer::size();
        cuts().layer.insert(Clip::default()).set_rect(whole(size));
        SCALE.set(scale_of(size));
        let target = (*device::data()).target;
        fonts = Vec2::new(size[0] as f32 / target[0] as f32, size[1] as f32 / target[1] as f32);
    } else {
        cuts().layer = None;
        SCALE.set(scale_of(window_size()));
    }
    game_font::set_scale(fonts);
}

// ---- fonts ----

/// `XrRsFonts`, by the numbers of [`super::xml::font`], which start at 1
#[repr(u32)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // some only for layout files
pub enum Which {
    None,
    Graffiti19,
    Graffiti22,
    Graffiti32,
    Graffiti50,
    Arial14,
    Medium,
    Small,
    Letterica16,
    Letterica18,
    Letterica25,
    Shaded,
}
const COUNT: usize = 12;
/// The sections of the settings, in this order
const SECTIONS: [&CStr; COUNT] = [
    c"",
    c"ui_font_graffiti19_russian",
    c"ui_font_graffiti22_russian",
    c"ui_font_graff_32",
    c"ui_font_graff_50",
    c"ui_font_arial_14",
    c"hud_font_medium",
    c"stat_font",
    c"ui_font_letterica16_russian",
    c"ui_font_letterica18_russian",
    c"ui_font_letter_25",
    c"hud_font_di",
];
/// In the order in which the engine opened and draws them
const ORDER: [Which; COUNT - 1] = {
    use Which::*;
    [Medium, Shaded, Arial14, Graffiti19, Graffiti22, Letterica16, Letterica18, Graffiti32, Graffiti50, Letterica25, Small]
};

/// Each is a `CGameFont` for C++ and scripts, which has nothing else in it.
static FONTS: [AtomicPtr<GameFont>; COUNT] = [const { AtomicPtr::new(null_mut()) }; COUNT];

pub fn font(which: Which) -> Font {
    font_number(which as i32)
}
/// Null for 0
pub fn font_number(number: i32) -> Font {
    if number > 0 { (&raw const FONTS[number as usize]).cast_mut().cast() } else { null_mut() }
}
/// What is behind a `CGameFont`
pub unsafe fn known<'a>(font: Font) -> &'a GameFont {
    &**font.cast::<*const GameFont>()
}
/// Only for the thread that draws, and nobody keeps it.
pub unsafe fn letters<'a>(font: Font) -> &'a mut GameFont {
    &mut **font.cast::<*mut GameFont>()
}

unsafe fn open_fonts(settings: &Config) {
    let lines = settings.lines();
    for which in ORDER {
        let section = SECTIONS[which as usize];
        let cell = &FONTS[which as usize];
        if cell.load(Relaxed).is_null() {
            cell.store(Box::into_raw(Box::new(GameFont::new(matches!(which, Which::Shaded)))), Relaxed);
        }
        let font = &mut *cell.load(Relaxed);
        let picture = game_font::picture_for(settings, section, window_size()[1]);
        let shader = Section::new(&lines, section).ask_text(c"shader", true).unwrap_or_default();
        font.open(settings, shader, picture);
        if matches!(which, Which::Small) {
            font.pen.interval = Vec2::new(0.75, 1.0);
        }
    }
}
/// What the game wrote with the pen of the numbers on things is not drawn.
pub(crate) unsafe fn forget_texts() {
    if let Some(font) = FONTS[Which::Shaded as usize].load(Relaxed).as_mut() {
        font.clear();
    }
}
/// Draws what was written with any of them.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_screen_draw_texts() {
    for which in ORDER {
        letters(font(which)).draw();
    }
}

// What lines of text ask of a font
unsafe extern "C" fn color(name: *const c_char, len: usize, to: *mut u32) -> i32 {
    super::layout::xr_rs_layout_color(name.cast(), len, &mut *to) as i32
}
unsafe extern "C" fn align(font: *mut c_void, align: u32) {
    letters(font).pen.align = match align {
        0 => Align::Left,
        1 => Align::Right,
        _ => Align::Center,
    };
}
unsafe extern "C" fn paint(font: *mut c_void, color: u32) {
    letters(font).pen.color = color;
}
unsafe extern "C" fn out(font: *mut c_void, x: f32, y: f32, text: *const c_char) {
    write(font, Vec2::new(x, y), CStr::from_ptr(text));
}
pub static TEXT_CALLS: TextCalls = TextCalls { color, align, paint, out };

pub unsafe fn text_font(font: Font) -> TextFont {
    let it = known(font);
    TextFont::new(&it.font(), it.pen.height, it.pen.height * it.pen.interval.y, font)
}
pub fn text_screen() -> TextScreen {
    TextScreen { scale: SCALE.get(), in_world: is_in_world() as u32 }
}
/// At a place on the screen: `CGameFont::Out`
pub unsafe fn write(font: Font, at: Vec2, text: &CStr) {
    if (*device::data()).is_active != 0 {
        letters(font).write_at(text.to_bytes(), at);
    }
}
/// `SizeOf_`: as wide as this on the screen
pub unsafe fn font_width(font: Font, text: &CStr) -> f32 {
    if text.is_empty() { 0.0 } else { known(font).font().width(text.to_bytes()) }
}
/// How many bytes of a text fit into this width of a window
pub unsafe fn fitting(font: Font, text: &CStr, width: f32) -> usize {
    let (font, text) = (known(font).font(), text.to_bytes());
    if font.wide {
        return font.cut(width, text) as usize;
    }
    let is_too_wide = |n: usize| from_screen(Vec2::new(font.width(&text[..n]), 0.0)).x > width;
    (1..=text.len()).rev().find(|&n| !is_too_wide(n)).unwrap_or(0)
}

/// The word that the game is paused, in the middle of the screen
pub unsafe fn draw_pause() {
    let font = font(Which::Graffiti50);
    paint(font, 0x80ff_0000);
    let text = super::page::translated(c"st_game_paused");
    let at = to_screen(Vec2::new(SCREEN.x2 / 2.0, SCREEN.y2 / 2.0));
    align(font, Align::Center as u32);
    write(font, at, text);
    letters(font).draw();
}

// ---- the cursor ----

static IS_SHOWN: AtomicBool = AtomicBool::new(false);
static PLACE: Pair = Pair::new(0.0);
static PLACE_BEFORE: Pair = Pair::new(0.0);
/// The window is not larger than the screen, so the cursor of Windows says where this one is.
static FOLLOWS_WINDOWS: AtomicBool = AtomicBool::new(false);
/// Its picture
static ARROW: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static DRAWN_IN: AtomicU32 = AtomicU32::new(0);
/// Units of the interface
const ARROW_SIZE: f32 = 40.0;
/// Which part of its picture it shows is known. That takes the size of the picture, which only one who draws can ask for.
static KNOWS_PICTURE: AtomicBool = AtomicBool::new(false);

/// How much of a picture of this size the cursor is. The game's own has 64 x 64 texels, of which the cursor takes 40 x 40.
fn cursor_part(size: Vec2) -> Vec2 {
    if (size.x, size.y) == (64.0, 64.0) { Vec2::new(40.0, 40.0) } else { size }
}

pub fn cursor() -> Vec2 {
    PLACE.get()
}
/// Since the last time that the mouse was moved
pub fn cursor_moved() -> Vec2 {
    PLACE.get().sub(PLACE_BEFORE.get())
}
#[no_mangle]
pub extern "C" fn xr_rs_cursor_is_shown() -> bool {
    IS_SHOWN.load(Relaxed)
}
#[no_mangle]
pub extern "C" fn xr_rs_cursor_show(shown: bool) {
    IS_SHOWN.store(shown, Relaxed);
}
/// `SetUICursorPosition`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cursor_place(at: &Vec2) {
    PLACE.set(*at);
    let IVec2 { x, y } = screens::cursor_pixel(*at, (*device::data()).inside);
    let mut p = api::Point { x, y };
    if FOLLOWS_WINDOWS.load(Relaxed) {
        api::ClientToScreen(device::window(), &mut p);
    }
    api::SetCursorPos(p.x, p.y);
}
/// `UpdateCursorPosition`: the mouse was moved so far.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_cursor_move(dx: i32, dy: i32) {
    let before = PLACE.get();
    PLACE_BEFORE.set(before);
    PLACE.set(if FOLLOWS_WINDOWS.load(Relaxed) {
        let mut p = api::Point { x: 0, y: 0 };
        api::GetCursorPos(&mut p);
        api::ScreenToClient(device::window(), &mut p);
        screens::cursor_in_window(IVec2 { x: p.x, y: p.y }, (*device::data()).inside)
    } else {
        screens::cursor_moved(before, dx, dy)
    });
}

unsafe fn arrow() -> Option<Control> {
    let face = ARROW.load(Relaxed);
    (!face.is_null()).then(|| Control::of(Kind::Static, Face::at(face)))
}
unsafe fn drop_arrow() {
    drop(arrow().map(Owned));
    ARROW.store(null_mut(), Relaxed);
}
unsafe fn make_arrow() {
    drop_arrow();
    let it = Control::alone(Kind::Static);
    native::load_picture(it.face(), c"ui\\ui_ani_cursor", c"hud\\cursor");
    it.picture_part(Rect::new(0.0, 0.0, ARROW_SIZE, ARROW_SIZE));
    it.stretch_picture(true);
    KNOWS_PICTURE.store(false, Relaxed);
    ARROW.store(it.face().as_ptr(), Relaxed);
    const WIDTH: i32 = 0;
    const HEIGHT: i32 = 1;
    let [w, h] = window_size();
    let is_inside = api::GetSystemMetrics(HEIGHT) as u32 >= h && api::GetSystemMetrics(WIDTH) as u32 >= w;
    FOLLOWS_WINDOWS.store(is_inside, Relaxed);
}
/// Once in a frame, with the hints next to it
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_cursor_draw() {
    hints::xr_rs_hints_draw();
    let frame = (*device::data()).frame;
    if !xr_rs_cursor_is_shown() || frame == DRAWN_IN.load(Relaxed) {
        return;
    }
    if let Some(it) = arrow() {
        if !KNOWS_PICTURE.load(Relaxed) {
            let mut size = Vec2::ZERO;
            draw_with(native::shader_of(it.face()).cast(), |on| size = on.texture_size);
            if size.x > 0.0 && size.y > 0.0 {
                let shown = cursor_part(size);
                it.picture_part(Rect::new(0.0, 0.0, shown.x, shown.y));
                KNOWS_PICTURE.store(true, Relaxed);
            }
        }
        let size = ARROW_SIZE * ui_cursor_scale.get();
        it.resize(Vec2::new(size * narrow(), size));
        it.place(PLACE.get());
        it.update();
        it.draw();
    }
    DRAWN_IN.store(frame, Relaxed);
}

// ---- who the engine tells of frames and of another screen ----

pub type Deed = unsafe extern "C-unwind" fn(*mut Told);
/// What the lists of the engine call: an object of C++ with one virtual function. Before that there is nothing about its class.
#[repr(C)]
pub struct Told {
    table: *const Deed,
    /// What it is about
    window: *mut c_void,
}
// SAFETY: it is only read
unsafe impl Sync for Told {}
impl Told {
    /// One that is about no window
    pub const fn new(table: *const Deed) -> Told {
        Told { table, window: null_mut() }
    }
    /// One that is about something else: [`about`](Self::about) gives it back
    pub const fn of(table: *const Deed, about: *mut c_void) -> Told {
        Told { table, window: about }
    }
    pub fn about(&self) -> *mut c_void {
        self.window
    }
}
#[repr(C)]
pub struct Table(pub Option<Deed>, pub Deed);
macro_rules! table {
    ($deed:expr) => {{
        static TABLE: $crate::interface::screen::Table = $crate::interface::screen::Table(None, $deed);
        &raw const TABLE.1
    }};
}

pub(super) use table;

pub const LOW: i32 = 0x1111_1111;
pub const NORMAL: i32 = 0x2222_2222;
pub const HIGH: i32 = 0x3333_3333;

/// Those that are always there
static ALWAYS: [Told; 4] = [
    Told { table: table!(new_fonts), window: null_mut() },
    Told { table: table!(new_size), window: null_mut() },
    Told { table: table!(draw_cursor), window: null_mut() },
    Told { table: table!(new_arrow), window: null_mut() },
];
const WHEN: [(List, i32); 4] = [(List::Reset, HIGH), (List::Reset, NORMAL), (List::Render, -3), (List::NewSize, NORMAL)];

unsafe extern "C-unwind" fn new_fonts(_: *mut Told) {
    open_fonts(native::settings());
}
/// `OnDeviceReset`
unsafe extern "C-unwind" fn new_size(_: *mut Told) {
    let size = window_size();
    // The layer with effects does not last over it.
    SCALE.set(scale_of(size));
    cuts().screen.set_rect(whole(size));
    native::screen_changed();
}
unsafe extern "C-unwind" fn draw_cursor(_: *mut Told) {
    xr_rs_cursor_draw();
}
unsafe extern "C-unwind" fn new_arrow(_: *mut Told) {
    make_arrow();
}

/// With the first windows, and after the last ones. The main menu comes in between.
pub(crate) unsafe fn start() {
    for (told, (list, priority)) in ALWAYS.iter().zip(WHEN) {
        device::tell_too(list, core::ptr::from_ref(told).cast(), priority);
    }
    make_arrow();
    open_fonts(native::settings());
    new_size(null_mut());
}
pub(crate) unsafe fn end() {
    for (told, (list, _)) in ALWAYS.iter().zip(WHEN) {
        device::tell_no_more(list, core::ptr::from_ref(told).cast());
    }
    for which in ORDER {
        let font = FONTS[which as usize].swap(null_mut(), Relaxed);
        if !font.is_null() {
            drop(Box::from_raw(font));
        }
    }
    drop_arrow();
}

/// A window that has a turn after all others: something that is dragged, which is also updated by itself, or the open list of a
/// combo box
pub struct OnTop([(List, Box<Told>); 2]);
impl OnTop {
    pub unsafe fn new(window: *mut c_void, is_dragged: bool) -> OnTop {
        unsafe extern "C-unwind" fn draw(it: *mut Told) {
            native::draw_above(Face::at((*it).window));
        }
        unsafe extern "C-unwind" fn update(it: *mut Told) {
            native::update(Face::at((*it).window));
        }
        let all = [(List::Render, table!(draw)), (List::Frame, table!(update))].map(|(list, table)| (list, Box::new(Told { table, window })));
        let priority = if is_dragged { LOW - 5000 } else { 3 };
        for (list, told) in all.iter().take(1 + is_dragged as usize) {
            device::tell_too(*list, core::ptr::from_ref(&**told).cast(), priority);
        }
        OnTop(all)
    }
}
impl Drop for OnTop {
    fn drop(&mut self) {
        for (list, told) in &self.0 {
            // SAFETY: one that is not on the list is no harm.
            unsafe { device::tell_no_more(*list, core::ptr::from_ref(&**told).cast()) }
        }
    }
}

// ---- layout files, which are other ones for wide screens ----

/// `get_xml_name`: the name with `_16` or `_21`, if there is such a file
fn layout_name(name: &[u8], mode: u8, is_there: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    let end = name.iter().rposition(|&c| c == b'.');
    let stem = &name[..end.unwrap_or(name.len())];
    let own = if end.is_some() { name.to_vec() } else { [name, b".xml"].concat() };
    if mode == 0 {
        return own;
    }
    // Without an ending it is looked for without one, too.
    let ending: &[u8] = if end.is_some() { b".xml" } else { b"" };
    let first = [stem, if mode == 1 { b"_16" } else { b"_21" }, ending].concat();
    if is_there(&first) {
        return first;
    }
    if mode == 2 {
        let second = [stem, b"_16.xml"].concat();
        if is_there(&second) {
            return second;
        }
    }
    own
}
/// The file for a layout: there may be another one for wide screens. `name` is without the folder.
pub fn layout_file(name: &[u8]) -> Vec<u8> {
    layout_name(name, mode(), |file| files().exists(Some(c"$game_config$"), &[b"ui\\", file].concat()))
}

// ---- for what is still in C++, declared in src/xrGame/xr_rs_screen.h ----

#[no_mangle]
pub(crate) extern "C" fn xr_rs_screen_is_wide() -> bool {
    is_wide()
}
/// Widths are not made narrower for wide screens.
pub fn set_square(on: bool) {
    IS_SQUARE.store(on, Relaxed);
}
/// Only what is inside of this part of the screen of a device in the hands is drawn from now on. None: everything
pub(super) unsafe fn show_inside(to: Option<&Rect>) {
    match to {
        Some(to) => cuts().world.set_rect(*to),
        None => cuts().world.clear(),
    }
}

/// From -1 to 1, to pixels of what is drawn on: `CGameFont::OutSetI`
pub fn from_middle(at: Vec2) -> Vec2 {
    let [w, h] = crate::graphics::renderer::size();
    Vec2::new(i_floor((at.x + 1.0) * w as f32 * 0.5) as f32, i_floor((at.y + 1.0) * h as f32 * 0.5) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_layout_files() {
        let there = |all: &'static [&'static str]| move |f: &[u8]| all.iter().any(|n| n.as_bytes() == f);
        let name = |n: &str, mode, all| String::from_utf8(layout_name(n.as_bytes(), mode, there(all))).unwrap();
        assert_eq!(name("a", 0, &["a_16"]), "a.xml");
        assert_eq!(name("a.xml", 0, &[]), "a.xml");
        assert_eq!(name("a.xml", 1, &["a_16.xml"]), "a_16.xml");
        assert_eq!(name("a", 1, &["a_16.xml"]), "a.xml");
        assert_eq!(name("a.xml", 2, &["a_16.xml"]), "a_16.xml");
        assert_eq!(name("a.xml", 2, &["a_16.xml", "a_21.xml"]), "a_21.xml");
        assert_eq!(name("a", 2, &["a_16.xml"]), "a_16.xml");
    }
}

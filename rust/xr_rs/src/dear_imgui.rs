//! Dear ImGui and ImPlot, libraries that stay C++, as far as the engine's own windows need them: the editor ([`crate::editor`]) and the times
//! of the graphics card ([`crate::gpu::timeline`]). Rust calls them by the names that Visual Studio gives their functions, and reads a few
//! places in their structs. `oracle/compile_check/names.py` compares both with their headers.
//!
//! Only the main thread may come here, after [`begin`].

use crate::graphics::editor_windows::Data;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub type Point = [f32; 2];
/// Red, green, blue, and how opaque it is
pub type Color = [f32; 4];

pub(crate) mod raw;
use raw::*;

// ---- places in their structs: `PLACES` of names.py has them too ----

/// `T` at so many bytes of a struct
unsafe fn at<T>(of: *mut c_void, bytes: usize) -> *mut T {
    of.byte_add(bytes).cast()
}
/// `ImGuiIO`
mod io {
    pub const CONFIG_FLAGS: usize = 0;
    pub const BACKEND_FLAGS: usize = 4;
    pub const DISPLAY_SIZE: usize = 8;
    pub const DELTA_TIME: usize = 16;
    pub const INI_FILENAME: usize = 24;
    pub const LOG_FILENAME: usize = 32;
    pub const FONTS: usize = 48;
    pub const MOUSE_DRAW_CURSOR: usize = 95;
    pub const BACKEND_PLATFORM_NAME: usize = 144;
    pub const BACKEND_RENDERER_NAME: usize = 152;
    pub const WANT_TEXT_INPUT: usize = 186;
    pub const WANT_SET_MOUSE_POS: usize = 187;
    pub const MOUSE_POS: usize = 232;
}
/// `ImGuiPlatformIO::Platform_OpenInShellFn`
const OPEN_IN_SHELL: usize = 24;
/// `ImFontAtlas::TexID`
const ATLAS_PICTURE: usize = 8;
/// `ImGuiStyle`
const FRAME_PADDING: usize = 60;
const ITEM_SPACING: usize = 76;

/// `ImGuiViewport`, the begin of it
#[repr(C)]
pub(crate) struct View {
    id: u32,
    flags: i32,
    at: Point,
    size: Point,
    work_at: Point,
    work_size: Point,
}
/// `ImGuiTableSortSpecs`
#[repr(C)]
pub(crate) struct Sorted {
    first: *const SortedBy,
    count: i32,
    is_new: bool,
}
/// `ImGuiTableColumnSortSpecs`
#[repr(C)]
pub(crate) struct SortedBy {
    column: u32,
    number: i16,
    order: i16,
    direction: u8,
}
/// `ImFontConfig`
#[repr(C)]
pub(crate) struct FontConfig {
    data: *const c_void,
    size: i32,
    /// The library frees the data.
    is_its_own: bool,
    merges: bool,
    is_snapped: bool,
    number: i32,
    over: [i32; 2],
    height: f32,
    spacing: Point,
    offset: Point,
    letters: *const u16,
    narrowest: f32,
    widest: f32,
    builder_flags: u32,
    brighter: f32,
    density: f32,
    ellipsis: u16,
    name: [u8; 40],
    font: *mut c_void,
}
const _: () = assert!(size_of::<View>() == 40 && size_of::<Sorted>() == 16 && size_of::<SortedBy>() == 12 && size_of::<FontConfig>() == 128);

// ---- the library as a whole ----

unsafe extern "C-unwind" fn memory(size: usize, _: *mut c_void) -> *mut c_void {
    crate::engine_core::memory::alloc_raw(size).cast()
}
unsafe extern "C-unwind" fn memory_free(what: *mut c_void, _: *mut c_void) {
    crate::engine_core::memory::free(what.cast());
}
/// It opens nothing.
unsafe extern "C-unwind" fn open_nothing(_: *mut c_void, _: *const c_char) -> bool {
    true
}
pub(crate) unsafe fn begin() {
    SetAllocatorFunctions(memory, memory_free, null_mut());
    CreateContext(null_mut());
    plot_context();
    const KEYS_MOVE_AROUND: i32 = 1; // ImGuiConfigFlags_NavEnableKeyboard
    const WINDOWS_DOCK: i32 = 1 << 7; // ImGuiConfigFlags_DockingEnable
    *at::<i32>(GetIO(), io::CONFIG_FLAGS) |= KEYS_MOVE_AROUND | WINDOWS_DOCK;
    at::<*const c_char>(GetIO(), io::BACKEND_PLATFORM_NAME).write(c"imgui_impl_xray".as_ptr());
    *at::<i32>(GetIO(), io::BACKEND_FLAGS) |= 1 << 2; // ImGuiBackendFlags_HasSetMousePos
    at::<unsafe extern "C-unwind" fn(*mut c_void, *const c_char) -> bool>(GetPlatformIO(), OPEN_IN_SHELL).write(open_nothing);
    SetColorEditOptions(1 << 24 | 1 << 20 | 1 << 27 | 1 << 25); // Float, DisplayRGB, InputRGB, PickerHueBar
}
/// The names of the files it writes. They must stay; null: it writes none any more
pub(crate) unsafe fn files(windows: *const c_char, log: *const c_char) {
    at::<*const c_char>(GetIO(), io::INI_FILENAME).write(windows);
    at::<*const c_char>(GetIO(), io::LOG_FILENAME).write(log);
}

/// How a font is made of a file
pub(crate) struct Font {
    pub name: Vec<u8>,
    pub data: &'static [u8],
    pub is_packed: bool,
    pub is_snapped: bool,
    /// They go into the font before.
    pub are_icons: bool,
    pub over: [i32; 2],
    pub height: f32,
    pub spacing: Point,
    pub offset: Point,
    pub narrowest: f32,
    pub widest: f32,
    pub brighter: f32,
    pub density: f32,
    pub ellipsis: u16,
}
/// `ImFont`, or null
pub(crate) unsafe fn font(of: &Font) -> *mut c_void {
    /// `ICON_MIN_FA` to `ICON_MAX_16_FA`
    static ICONS: [u16; 3] = [0xe005, 0xf8ff, 0];
    let all = *at::<*mut c_void>(GetIO(), io::FONTS);
    let mut to = core::mem::MaybeUninit::uninit();
    font_config(to.as_mut_ptr());
    let mut to: FontConfig = to.assume_init();
    let length = of.name.len().min(to.name.len() - 1);
    to.name[..length].copy_from_slice(&of.name[..length]);
    to.name[length] = 0;
    (to.over, to.is_snapped, to.height, to.spacing, to.offset) = (of.over, of.is_snapped, of.height, of.spacing, of.offset);
    (to.narrowest, to.widest, to.brighter, to.density) = (of.narrowest, of.widest, of.brighter, of.density);
    (to.ellipsis, to.merges) = (of.ellipsis, of.are_icons);
    let letters = if of.are_icons { ICONS.as_ptr() } else { cyrillic(all) };
    let (data, size) = (of.data.as_ptr().cast(), of.data.len() as c_int);
    if of.is_packed {
        return add_packed_font(all, data, size, of.height, &to, letters);
    }
    to.is_its_own = false;
    add_font(all, data.cast_mut(), size, of.height, &to, letters)
}

// ---- who draws it: graphics/game/windows.rs ----

pub(crate) unsafe fn has_card(on: bool) {
    const MANY_CORNERS: i32 = 1 << 3; // ImGuiBackendFlags_RendererHasVtxOffset
    at::<*const c_char>(GetIO(), io::BACKEND_RENDERER_NAME).write(if on { c"xr_rs".as_ptr() } else { null() });
    let flags = at::<i32>(GetIO(), io::BACKEND_FLAGS);
    *flags = if on { *flags | MANY_CORNERS } else { *flags & !MANY_CORNERS };
}
/// The picture with all letters, 4 bytes for each pixel
pub(crate) unsafe fn letters(size: &mut [u32; 2]) -> *const u8 {
    let (mut pixels, mut width, mut height) = (null_mut(), 0, 0);
    letters_picture(*at(GetIO(), io::FONTS), &mut pixels, &mut width, &mut height, null_mut());
    *size = [width as u32, height as u32];
    pixels
}
/// What draws this picture, null: it is gone
pub(crate) unsafe fn picture(name: *mut c_void) {
    at::<u64>(*at(GetIO(), io::FONTS), ATLAS_PICTURE).write(name as u64);
}

/// Whether the windows of a picture are being made: `WithinFrameScope`
static IS_MAKING: AtomicBool = AtomicBool::new(false);

pub(crate) unsafe fn frame(seconds: f32) {
    at::<f32>(GetIO(), io::DELTA_TIME).write(seconds);
}
pub(crate) unsafe fn screen(width: f32, height: f32) {
    at::<Point>(GetIO(), io::DISPLAY_SIZE).write([width, height]);
}
/// A new picture of the windows begins.
pub(crate) unsafe fn windows() {
    NewFrame();
    IS_MAKING.store(true, Relaxed);
}
/// The picture is done. What is to be drawn
pub(crate) unsafe fn draw() -> *const Data {
    IS_MAKING.store(false, Relaxed);
    Render();
    GetDrawData()
}

pub(crate) fn is_making() -> bool {
    IS_MAKING.load(Relaxed)
}
/// Between the edge of a button and its text, and between two things
pub(crate) unsafe fn padding_and_gap() -> [f32; 2] {
    [FRAME_PADDING, ITEM_SPACING].map(|place| *at(GetStyle(), place))
}
/// Number of the column that a table is sorted by, and whether the smallest comes first
pub(crate) unsafe fn sorted_by() -> Option<(u32, bool)> {
    let sort = TableGetSortSpecs().as_ref()?;
    // ImGuiSortDirection_Ascending
    (sort.count != 0).then(|| ((*sort.first).column, (*sort.first).direction == 1))
}

// ---- keys and the mouse ----

/// What the library knows of them
pub(crate) struct Now {
    pub mouse: Point,
    pub wants_text: bool,
    pub wants_mouse_moved: bool,
}
pub(crate) unsafe fn now() -> Now {
    Now { mouse: *at(GetIO(), io::MOUSE_POS), wants_text: *at(GetIO(), io::WANT_TEXT_INPUT), wants_mouse_moved: *at(GetIO(), io::WANT_SET_MOUSE_POS) }
}
/// The user clicked twice, beside all windows. Only between [`windows`] and [`draw`]
pub(crate) unsafe fn is_double_click_beside() -> bool {
    const ANY_WINDOW: i32 = 1 << 2; // ImGuiFocusedFlags_AnyWindow
    IsMouseDoubleClicked(0) && !IsWindowFocused(ANY_WINDOW)
}
pub(crate) unsafe fn cursor(shown: bool) {
    at::<bool>(GetIO(), io::MOUSE_DRAW_CURSOR).write(shown);
}
pub(crate) unsafe fn mouse(x: f32, y: f32, jumps: bool) {
    if jumps { TeleportMousePos(&[x, y]) } else { mouse_moves(GetIO(), x, y) }
}
pub(crate) unsafe fn button(button: i32, down: bool) {
    mouse_button(GetIO(), button, down);
}
pub(crate) unsafe fn wheel(by: f32) {
    mouse_wheel(GetIO(), 0.0, by);
}
pub(crate) unsafe fn key(key: i32, down: bool) {
    add_key(GetIO(), key, down);
}
pub(crate) unsafe fn letter(letter: u32) {
    add_letter(GetIO(), letter);
}

// ---- menus ----

// These two are ended only if they gave true.
pub(crate) unsafe fn menu_bar() -> bool {
    BeginMainMenuBar()
}
pub(crate) unsafe fn menu(name: &CStr) -> bool {
    BeginMenu(name.as_ptr(), true)
}
pub(crate) unsafe fn item(name: &CStr, is_on: bool) -> bool {
    MenuItem(name.as_ptr(), null(), is_on, true)
}
/// The whole picture is a place where windows can be docked.
pub(crate) unsafe fn dock() {
    // ImGuiStyleVar_
    const PADDING: i32 = 2;
    const ROUNDING: i32 = 3;
    const BORDER: i32 = 4;
    // ImGuiWindowFlags_: NoTitleBar, NoResize, NoMove, NoCollapse, NoNavFocus, NoDocking
    const ONLY_A_PLACE: i32 = 1 | 1 << 1 | 1 << 2 | 1 << 5 | 1 << 17 | 1 << 19;
    let view = GetMainViewport();
    SetNextWindowPos(&(*view).work_at, 0, &[0.0; 2]);
    SetNextWindowSize(&(*view).work_size, 0);
    SetNextWindowViewport((*view).id);
    SetNextWindowBgAlpha(0.0);
    style_number(ROUNDING, 0.0);
    style_number(BORDER, 0.0);
    style_two(PADDING, &[0.0; 2]);
    if Begin(c"DockSpaceViewport_Main".as_ptr(), null_mut(), ONLY_A_PLACE) {
        const SEE_THROUGH: i32 = 1 << 3; // ImGuiDockNodeFlags_PassthruCentralNode
        DockSpace(GetID(c"DockSpace".as_ptr()), &[0.0; 2], SEE_THROUGH, null());
    }
    End();
    PopStyleVar(3);
}

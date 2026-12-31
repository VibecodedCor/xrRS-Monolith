//! What the window is made of, with [Dear ImGui](crate::dear_imgui)

pub use crate::dear_imgui::{Color, Point};
use crate::dear_imgui::{self as imgui, raw::*};
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};

/// `IM_COL32`
pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_le_bytes([r, g, b, a])
}
/// `ColorConvertU32ToFloat4`
pub fn to_color(packed: u32) -> Color {
    packed.to_le_bytes().map(|c| f32::from(c) * (1.0 / 255.0))
}
/// `ColorConvertFloat4ToU32`
pub fn to_packed(color: Color) -> u32 {
    u32::from_le_bytes(color.map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
}

/// Where the next thing goes, and sizes
#[derive(Clone, Default)]
pub struct UiLook {
    /// On the screen
    pub at: Point,
    /// In the window
    pub x: f32,
    /// What is left of the window
    pub room: Point,
    pub gap: f32,
    pub padding: f32,
    pub letters: f32,
    pub line: f32,
    /// Of a button or field
    pub field: f32,
    pub mouse: Point,
    pub is_mouse_over: bool,
}
#[derive(Clone, Copy)]
pub enum End {
    Window,
    Tabs,
    Tab,
    Table,
    Tooltip,
    Wrap,
    WindowClip,
    Clip,
}

// ImGuiTableFlags_
pub const RESIZABLE: i32 = 1 << 0;
pub const HIDEABLE: i32 = 1 << 2;
pub const SORTABLE: i32 = 1 << 3;
pub const STRIPES: i32 = 1 << 6;
pub const BORDERS_OUTER: i32 = 1 << 8 | 1 << 10;
pub const BORDERS_V: i32 = 1 << 9 | 1 << 10;
pub const BY_CONTENT: i32 = 3 << 13;
pub const ALL_THE_SAME: i32 = 4 << 13;
pub const SCROLLS: i32 = 1 << 25;
// ImGuiTableColumnFlags_
pub const SORTED_FIRST: i32 = 1 << 2;
pub const STRETCHES: i32 = 1 << 3;
pub const LARGEST_FIRST: i32 = 1 << 15;

/// Only while the window is drawn
#[derive(Clone, Copy)]
pub struct Ui(());

impl Ui {
    /// # Safety
    /// ImGui must be there, on this thread, as long as this is used.
    pub unsafe fn new() -> Self {
        Self(())
    }
}

/// First letter and end of a text
fn ends(text: &str) -> [*const c_char; 2] {
    let range = text.as_bytes().as_ptr_range();
    [range.start.cast(), range.end.cast()]
}
/// What the functions of the library give back as a value
unsafe fn point(of: impl FnOnce(*mut Point) -> *mut Point) -> Point {
    let mut to = [0.0; 2];
    of(&mut to);
    to
}

// SAFETY of all: see `Ui::new`. The texts live until ImGui returns.
impl Ui {
    pub fn look(self) -> UiLook {
        unsafe {
            let [padding, gap] = imgui::padding_and_gap();
            UiLook {
                at: point(|to| GetCursorScreenPos(to)), x: GetCursorPosX(), room: point(|to| GetContentRegionAvail(to)), gap, padding, letters: GetFontSize(),
                line: GetTextLineHeightWithSpacing(), field: GetFrameHeight(), mouse: imgui::now().mouse, is_mouse_over: IsWindowHovered(0),
            }
        }
    }
    /// Of pictures so far. None if none is being made
    pub fn frame(self) -> Option<i32> {
        imgui::is_making().then(|| unsafe { GetFrameCount() })
    }
    pub fn time(self) -> f64 {
        unsafe { GetTime() }
    }
    pub fn dim(self) -> Color {
        const TEXT_DISABLED: i32 = 1; // ImGuiCol_TextDisabled
        unsafe { *GetStyleColorVec4(TEXT_DISABLED) }
    }
    pub fn is_mouse_in(self, from: Point, to: Point) -> bool {
        unsafe { IsMouseHoveringRect(&from, &to, true) }
    }
    pub fn is_mouse_on_last(self) -> bool {
        unsafe { IsItemHovered(0) }
    }
    pub fn width(self, text: &str) -> f32 {
        let [from, end] = ends(text);
        unsafe { point(|to| CalcTextSize(to, from, end, false, -1.0))[0] }
    }

    /// Place and size for the first time. False if nothing of it is seen, but it must be ended.
    pub fn window(self, name: &CStr, at: Point, size: Point, is_open: &mut bool) -> bool {
        const FIRST_TIME: i32 = 1 << 2; // ImGuiCond_FirstUseEver
        unsafe {
            SetNextWindowPos(&at, FIRST_TIME, &[0.0; 2]);
            SetNextWindowSize(&size, FIRST_TIME);
            Begin(name.as_ptr(), is_open, 0)
        }
    }
    // These three are ended only if they gave true.
    pub fn tabs(self, name: &CStr) -> bool {
        unsafe { BeginTabBar(name.as_ptr(), 0) }
    }
    pub fn tab(self, name: &CStr, is_picked: bool) -> bool {
        // ImGuiTabItemFlags_SetSelected
        unsafe { BeginTabItem(name.as_ptr(), null_mut(), i32::from(is_picked) << 1) }
    }
    pub fn table(self, name: &CStr, columns: usize, flags: i32, size: Point) -> bool {
        unsafe { BeginTable(name.as_ptr(), columns as i32, flags, &size, 0.0) }
    }
    pub fn end(self, what: End) {
        unsafe {
            match what {
                End::Window => imgui::raw::End(),
                End::Tabs => EndTabBar(),
                End::Tab => EndTabItem(),
                End::Table => EndTable(),
                End::Tooltip => EndTooltip(),
                End::Wrap => PopTextWrapPos(),
                End::WindowClip => PopClipRect(),
                End::Clip => list_clip_end(GetWindowDrawList()),
            }
        }
    }

    pub fn column(self, name: &CStr, flags: i32, weight: f32, number: u32) {
        unsafe { TableSetupColumn(name.as_ptr(), flags, weight, number) }
    }
    /// Keeps it in sight if the table is moved up
    pub fn headers(self, is_kept: bool) {
        unsafe {
            if is_kept {
                TableSetupScrollFreeze(0, 1);
            }
            TableHeadersRow();
        }
    }
    pub fn row(self) {
        unsafe { TableNextRow(0, 0.0) }
    }
    pub fn cell(self) {
        unsafe { TableNextColumn() };
    }
    /// Number of the column, and whether the smallest comes first. None if the user did not choose any
    pub fn sorted_by(self) -> Option<(u32, bool)> {
        unsafe { imgui::sorted_by() }
    }

    pub fn text(self, text: &str) {
        let [from, end] = ends(text);
        unsafe { TextUnformatted(from, end) }
    }
    pub fn colored(self, color: Color, text: &str) {
        const TEXT: i32 = 0; // ImGuiCol_Text
        unsafe { PushStyleColor(TEXT, &color) };
        self.text(text);
        unsafe { PopStyleColor(1) }
    }
    pub fn dimmed(self, text: &str) {
        self.colored(self.dim(), text);
    }
    /// The next thing comes right behind the last one.
    pub fn same_line(self) {
        self.same_line_at(0.0);
    }
    pub fn same_line_at(self, x: f32) {
        unsafe { SameLine(x, -1.0) }
    }
    pub fn separator(self, name: &CStr) {
        unsafe { SeparatorText(name.as_ptr()) }
    }
    pub fn space(self, size: Point) {
        unsafe { Dummy(&size) }
    }
    pub fn button(self, name: &CStr, width: f32) -> bool {
        unsafe { Button(name.as_ptr(), &[width, 0.0]) }
    }
    /// True if the user changed the text
    pub fn input(self, name: &CStr, hint: &CStr, text: &mut [u8], width: f32) -> bool {
        unsafe {
            SetNextItemWidth(width);
            InputTextWithHint(name.as_ptr(), hint.as_ptr(), text.as_mut_ptr().cast(), text.len(), 0, null(), null_mut())
        }
    }
    pub fn tooltip(self) {
        unsafe { BeginTooltip() };
    }
    /// Lines up to so wide
    pub fn wrap(self, width: f32) {
        unsafe { PushTextWrapPos(width) }
    }
    /// Of the window, or only of what is drawn
    pub fn clip(self, from: Point, to: Point, is_window: bool) {
        unsafe {
            if is_window {
                PushClipRect(&from, &to, true);
            } else {
                list_clip(GetWindowDrawList(), &from, &to, true);
            }
        }
    }

    pub fn fill(self, from: Point, to: Point, color: u32) {
        unsafe { add_filled(GetWindowDrawList(), &from, &to, color, 0.0, 0) }
    }
    pub fn frame_around(self, from: Point, to: Point, color: u32) {
        unsafe { add_frame(GetWindowDrawList(), &from, &to, color, 0.0, 0, 1.0) }
    }
    pub fn line(self, from: Point, to: Point, color: u32) {
        unsafe { add_line(GetWindowDrawList(), &from, &to, color, 1.0) }
    }
    pub fn letters(self, at: Point, color: u32, text: &str) {
        let [from, end] = ends(text);
        unsafe { add_text(GetWindowDrawList(), &at, color, from, end) }
    }
}

/// `ImGuiTextFilter`: parts of names with commas between them, and with a minus in front those that are not wanted
pub struct Filter {
    /// Changed by [`Ui::input`]
    pub text: [u8; 256],
    parts: Vec<(bool, String)>,
}
impl Default for Filter {
    fn default() -> Self {
        Self { text: [0; 256], parts: vec![] }
    }
}
impl Filter {
    /// After `text` was changed
    pub fn build(&mut self) {
        let text = CStr::from_bytes_until_nul(&self.text).unwrap_or_default().to_string_lossy();
        let parts = text.split(',').map(|p| p.trim_matches([' ', '\t']).to_ascii_lowercase());
        self.parts = parts.map(|p| p.strip_prefix('-').map_or_else(|| (true, p.clone()), |rest| (false, rest.into()))).collect();
        // A comma at the end begins nothing
        if text.is_empty() || text.ends_with(',') {
            self.parts.pop();
        }
    }
    pub fn is_active(&self) -> bool {
        !self.parts.is_empty()
    }
    pub fn lets_through(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let mut parts = self.parts.iter().filter(|(_, part)| !part.is_empty());
        match parts.find(|(_, part)| name.contains(part.as_str())) {
            Some(&(is_wanted, _)) => is_wanted,
            // Only what is not wanted was named
            None => !self.parts.iter().any(|(is_wanted, part)| *is_wanted && !part.is_empty()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters() {
        let check = |text: &str, name| {
            let mut filter = Filter::default();
            filter.text[..text.len()].copy_from_slice(text.as_bytes());
            filter.build();
            (filter.is_active(), filter.lets_through(name))
        };
        assert_eq!(check("", "render_sun"), (false, true));
        assert_eq!(check(",", "render_sun"), (true, true));
        assert_eq!(check(" SUN , water", "render_sun"), (true, true));
        assert_eq!(check("rain,", "render_sun"), (true, false));
        assert_eq!(check("-sun, render", "render_sun"), (true, false));
        assert_eq!(check("-", "render_sun"), (true, true));
    }
    #[test]
    fn colors() {
        assert_eq!(to_packed(to_color(rgba(1, 128, 254, 7))), rgba(1, 128, 254, 7));
    }
}

//! The text of a window, `CUILines` in `src/xrGame/ui`: how it is shown, its lines once it is broken,
//! and drawing it. The text itself is a shared string of the engine and comes with each call. Fonts
//! collect what is drawn and are C++.
#![allow(clippy::missing_safety_doc)]

use super::ui_text::{colored, lay_out, shorten, Font, Lines, Window};
use super::ui_text_ffi::CFont;
use crate::math::Vec2;
use core::ffi::{c_char, c_void, CStr};

/// What the engine knows of a font, for one text.
#[repr(C)]
pub struct TextFont {
    pub(crate) letters: CFont,
    height: f32,
    /// With the interval between lines.
    line_height: f32,
    /// The `CGameFont`, for [`Calls`].
    font: *mut c_void,
}

/// From the numbers of the interface to pixels.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Screen {
    pub(crate) scale: Vec2,
    /// Drawn on something in the world, not on the screen.
    pub(crate) in_world: u32,
}

impl TextFont {
    pub fn new(letters: &Font, height: f32, line_height: f32, font: *mut c_void) -> Self {
        TextFont { letters: CFont::new(letters), height, line_height, font }
    }
}

impl Screen {
    /// What pixels are divided by to get the numbers of the interface.
    fn pixels(&self) -> Vec2 {
        if self.in_world != 0 {
            Vec2::new(1.0, 1.0)
        } else {
            self.scale
        }
    }
}

/// `XrRsTextCalls`
#[repr(C)]
pub struct Calls {
    /// 0: there is no color with this name.
    pub(crate) color: unsafe extern "C" fn(name: *const c_char, len: usize, to: *mut u32) -> i32,
    pub(crate) align: unsafe extern "C" fn(font: *mut c_void, align: u32),
    pub(crate) paint: unsafe extern "C" fn(font: *mut c_void, color: u32),
    /// The text ends with a zero.
    pub(crate) out: unsafe extern "C" fn(font: *mut c_void, x: f32, y: f32, text: *const c_char),
}

impl Calls {
    fn named(&self, name: &[u8]) -> Option<u32> {
        let mut color = 0;
        let found = unsafe { (self.color)(name.as_ptr().cast(), name.len(), &mut color) };
        (found != 0).then_some(color)
    }
}

/// A piece of a line in one color.
#[derive(Clone, Copy)]
struct Part {
    /// Where its text starts in [`Broken::text`]. It goes on to the zero before the next part.
    from: u32,
    to: u32,
    color: u32,
}

/// A text in lines.
#[derive(Default)]
pub struct Broken {
    /// Of all parts, each with a zero at its end.
    text: Vec<u8>,
    parts: Vec<Part>,
    /// The number of parts up to the end of each line.
    lines: Vec<u32>,
}

impl Lines for Broken {
    fn part(&mut self, text: &[u8], color: u32) {
        let from = self.text.len() as u32;
        self.text.extend_from_slice(text);
        let to = self.text.len() as u32;
        self.text.push(0);
        self.parts.push(Part { from, to, color });
    }
    fn end(&mut self) {
        self.lines.push(self.parts.len() as u32);
    }
}

impl Broken {
    fn clear(&mut self) {
        self.text.clear();
        self.parts.clear();
        self.lines.clear();
    }
    fn part_text(&self, p: Part) -> &[u8] {
        &self.text[p.from as usize..p.to as usize]
    }
    fn line(&self, i: usize) -> &[Part] {
        let from = if i == 0 { 0 } else { self.lines[i - 1] };
        &self.parts[from as usize..self.lines[i] as usize]
    }
}

// The bits of `flags`
const CHANGED: u8 = 1 << 0;
/// In lines and with colors, not as it is.
const COMPLEX: u8 = 1 << 1;
const PASSWORD: u8 = 1 << 2;
const TAGS: u8 = 1 << 3;
/// Nothing asks for it.
const CUT_WORDS: u8 = 1 << 4;
const NEW_LINES: u8 = 1 << 5;
const DOTS: u8 = 1 << 6;
const WORD_WRAP: u8 = 1 << 7;

// CGameFont::EAligment, EVTextAlignment
const RIGHT: u32 = 1;
const CENTER: u32 = 2;
const MIDDLE: u32 = 1;
const BOTTOM: u32 = 2;

/// `XrRsText`. C++ reads and writes all but `broken`.
#[repr(C)]
pub struct Text {
    pub offset: Vec2,
    pub(crate) size: Vec2,
    pub(crate) pos: Vec2,
    pub color: u32,
    pub align: u32,
    pub align_vertically: u32,
    flags: u8,
    broken: *mut Broken,
}

impl Text {
    fn broken(&self) -> &Broken {
        // SAFETY: made in `new`, and only this text has it.
        unsafe { &*self.broken }
    }
    fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
    fn set(&mut self, flag: u8, on: bool) {
        self.flags = if on { self.flags | flag } else { self.flags & !flag };
    }
    pub fn paint(&mut self, color: u32) {
        if color != self.color {
            self.color = color;
            self.set(CHANGED, true);
        }
    }
    /// Its lines are no longer right.
    pub(crate) fn change(&mut self) {
        self.set(CHANGED, true);
    }
    pub(crate) fn is_secret(&self) -> bool {
        self.is(PASSWORD)
    }
    pub(crate) fn hide_letters(&mut self) {
        self.set(PASSWORD, true);
        self.set(COMPLEX, false);
    }
    pub(crate) fn wrap(&mut self, on: bool) {
        self.set(WORD_WRAP, on);
    }
    /// As a field to type in has it
    pub(crate) fn be_typed(&mut self) {
        self.be_complex(false);
        self.set(TAGS, false);
        self.set(CUT_WORDS, true);
        self.set(NEW_LINES, false);
    }
    /// What is too long ends with three dots.
    pub fn end_with_dots(&mut self, on: bool) {
        self.set(DOTS, on);
    }
    /// Several lines, and colors within the text
    pub fn be_complex(&mut self, on: bool) {
        self.set(COMPLEX, on);
        if on {
            self.set(PASSWORD, false);
        }
    }

    /// `ParseText`
    fn lay_out(&mut self, text: &[u8], font: &Font, screen: Screen, force: bool, calls: &Calls) {
        if !force && !(self.is(COMPLEX) && self.is(CHANGED)) {
            return;
        }
        let window = Window { color: self.color, width: self.size.x, scale: screen.pixels().x, tags: self.is(TAGS), new_lines: self.is(NEW_LINES) };
        // SAFETY: as in `broken`.
        let broken = unsafe { &mut *self.broken };
        broken.clear();
        lay_out(text, font, &window, |name| calls.named(name), broken);
        self.flags &= !CHANGED;
    }

    /// `GetVisibleHeight`
    fn height(&mut self, text: &[u8], font: &TextFont, letters: &Font, screen: Screen, calls: &Calls) -> f32 {
        let pixels = screen.pixels().y;
        if !self.is(COMPLEX) {
            return font.height / pixels;
        }
        self.lay_out(text, letters, screen, false, calls);
        font.line_height / pixels * self.broken().lines.len() as f32
    }

    fn indent(&self) -> f32 {
        match self.align {
            CENTER => self.size.x / 2.0,
            RIGHT => self.size.x,
            _ => 0.0,
        }
    }
    fn indent_down(&mut self, text: &[u8], font: &TextFont, letters: &Font, screen: Screen, calls: &Calls) -> f32 {
        match self.align_vertically {
            MIDDLE => (self.size.y - self.height(text, font, letters, screen, calls)) / 2.0,
            BOTTOM => self.size.y - self.height(text, font, letters, screen, calls),
            _ => 0.0,
        }
    }

    fn draw(&mut self, text: &CStr, font: &TextFont, letters: &Font, at: Vec2, screen: Screen, calls: &Calls) {
        let bytes = text.to_bytes();
        let at = at.add(self.offset);
        // SAFETY: the font is the one of this text, and each text given to it ends with a zero.
        let out = |x, y, s: *const c_char| unsafe { (calls.out)(font.font, x, y, s) };
        let paint = |color| unsafe { (calls.paint)(font.font, color) };
        let align = |align| unsafe { (calls.align)(font.font, align) };

        paint(self.color);
        let indent = at.x + self.indent();
        let mut y = at.y + self.indent_down(bytes, font, letters, screen, calls);
        if !self.is(COMPLEX) {
            let (x, y) = if screen.in_world != 0 { (indent, y) } else { (indent * screen.scale.x, y * screen.scale.y) };
            align(self.align);
            if self.is(PASSWORD) {
                let mut stars = vec![b'*'; bytes.len()];
                stars.push(0);
                return out(x, y, stars.as_ptr().cast());
            }
            let short = if self.is(DOTS) { shorten(bytes, letters, self.size.x, screen.pixels().x) } else { None };
            return match short {
                Some(mut s) => {
                    s.push(0);
                    out(x, y, s.as_ptr().cast());
                }
                None => out(x, y, text.as_ptr()),
            };
        }

        self.lay_out(bytes, letters, screen, false, calls);
        let height = font.line_height / screen.pixels().y;
        align(self.align);
        let broken = self.broken();
        for i in 0..broken.lines.len() {
            let mut length = 0.0;
            let parts = broken.line(i);
            for (n, &p) in parts.iter().enumerate() {
                let s = broken.part_text(p);
                paint(p.color);
                out((indent + length) * screen.scale.x, y * screen.scale.y, s.as_ptr().cast());
                if n + 1 < parts.len() {
                    length += letters.width(s) / screen.pixels().x;
                }
            }
            y += height;
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_textblock_new(to: *mut Text) {
    to.write(Text {
        offset: Vec2::ZERO,
        size: Vec2::ZERO,
        pos: Vec2::ZERO,
        color: 0xFFFF_FFFF,
        align: 0,
        align_vertically: 0,
        flags: TAGS | NEW_LINES | WORD_WRAP,
        broken: Box::into_raw(Box::default()),
    });
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_textblock_drop(t: &mut Text) {
    drop(Box::from_raw(t.broken));
}

/// Forgets the lines.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_textblock_clear(t: &mut Text) {
    (*t.broken).clear();
}

#[no_mangle]
pub extern "C" fn xr_rs_textblock_lines(t: &Text) -> u32 {
    t.broken().lines.len() as u32
}

/// Breaks the text into lines if it has changed, or if `force`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_textblock_lay_out(t: &mut Text, text: *const c_char, font: &TextFont, screen: &Screen, force: i32, calls: &Calls) {
    t.lay_out(CStr::from_ptr(text).to_bytes(), &font.letters.font(), *screen, force != 0, calls);
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_textblock_height(t: &mut Text, text: *const c_char, font: &TextFont, screen: &Screen, calls: &Calls) -> f32 {
    t.height(CStr::from_ptr(text).to_bytes(), font, &font.letters.font(), *screen, calls)
}

#[no_mangle]
pub extern "C" fn xr_rs_textblock_indent(t: &Text) -> f32 {
    t.indent()
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_textblock_indent_down(t: &mut Text, text: *const c_char, font: &TextFont, screen: &Screen, calls: &Calls) -> f32 {
    t.indent_down(CStr::from_ptr(text).to_bytes(), font, &font.letters.font(), *screen, calls)
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_textblock_draw(t: &mut Text, text: *const c_char, font: &TextFont, x: f32, y: f32, screen: &Screen, calls: &Calls) {
    t.draw(CStr::from_ptr(text), font, &font.letters.font(), Vec2::new(x, y), *screen, calls);
}

pub fn plain_width(text: &CStr, font: &Font) -> f32 {
    let parts = colored(text.to_bytes(), 0, |_| None);
    let plain: Vec<u8> = parts.iter().flat_map(|p| p.text).copied().collect();
    font.width(&plain)
}

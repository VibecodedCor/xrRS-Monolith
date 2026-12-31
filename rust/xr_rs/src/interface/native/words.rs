//! The text of a window: `CUILines`. How it is shown and its lines are a [`Text`](super::text_block::Text), here are the letters and the font.

use super::*;
use crate::text_and_console::text_block::{self as block, Screen, Text, TextFont};
use core::mem::MaybeUninit;
use core::sync::atomic::AtomicU32;

// `CGameFont::EAligment`, `EVTextAlignment`
pub const LEFT: u32 = 0;
pub const CENTER: u32 = 2;
pub const MIDDLE: u32 = 1;

/// The screen is another one since: all lines have to be made again.
static SCREENS: AtomicU32 = AtomicU32::new(0);

pub fn screen_changed() {
    SCREENS.fetch_add(1, Ordering::Relaxed);
}

pub struct Words {
    text: CString,
    font: Font,
    screens: u32,
    pub block: Text,
}

impl Default for Words {
    fn default() -> Self {
        let mut to = MaybeUninit::uninit();
        // SAFETY: it fills all of it
        let block = unsafe {
            block::xr_rs_textblock_new(to.as_mut_ptr());
            to.assume_init()
        };
        Words { text: CString::default(), font: null_mut(), screens: SCREENS.load(Ordering::Relaxed), block }
    }
}
impl Drop for Words {
    fn drop(&mut self) {
        // SAFETY: made above, and this is the last
        unsafe { block::xr_rs_textblock_drop(&mut self.block) }
    }
}

/// What the lines of a text depend on. Only with a font
struct At {
    font: TextFont,
    screen: Screen,
}

impl Words {
    pub fn text(&self) -> &CStr {
        &self.text
    }
    pub fn font(&self) -> Font {
        self.font
    }
    pub fn set_font(&mut self, font: Font) {
        if font != self.font {
            self.font = font;
            self.block.change();
        }
    }
    pub fn set(&mut self, text: &CStr) {
        if self.font.is_null() {
            self.font = page::small_font();
        }
        if text.is_empty() {
            self.text = CString::default();
            self.forget_lines();
        } else if *self.text != *text {
            self.text = text.to_owned();
            self.block.change();
        }
    }
    pub fn forget_lines(&mut self) {
        // SAFETY: it lives
        unsafe { block::xr_rs_textblock_clear(&mut self.block) }
    }
    fn at(&mut self) -> At {
        let now = SCREENS.load(Ordering::Relaxed);
        if now != self.screens {
            self.screens = now;
            self.block.change();
        }
        assert!(!self.font.is_null(), "a text without a font");
        // SAFETY: the game has its fonts as long as windows
        At { font: unsafe { screen::text_font(self.font) }, screen: screen::text_screen() }
    }
    /// `ParseText`
    pub fn lay_out(&mut self, force: bool) {
        if !self.font.is_null() {
            let at = self.at();
            // SAFETY: the text lives, and only fonts are asked
            unsafe { block::xr_rs_textblock_lay_out(&mut self.block, self.text.as_ptr(), &at.font, &at.screen, force as i32, &screen::TEXT_CALLS) }
        }
    }
    /// `GetVisibleHeight`
    pub fn height(&mut self) -> f32 {
        let at = self.at();
        // SAFETY: as above
        unsafe { block::xr_rs_textblock_height(&mut self.block, self.text.as_ptr(), &at.font, &at.screen, &screen::TEXT_CALLS) }
    }
    fn draw(&mut self, to: Vec2) {
        if self.text.is_empty() {
            return;
        }
        let at = self.at();
        // SAFETY: as above
        unsafe {
            block::xr_rs_textblock_draw(&mut self.block, self.text.as_ptr(), &at.font, to.x, to.y, &at.screen, &screen::TEXT_CALLS);
            page::flush(self.font);
        }
    }
    /// How far its lines are away from the corner of the window
    pub fn starts(&mut self) -> Vec2 {
        let across = block::xr_rs_textblock_indent(&self.block);
        let at = self.at();
        // SAFETY: as above
        let down = unsafe { block::xr_rs_textblock_indent_down(&mut self.block, self.text.as_ptr(), &at.font, &at.screen, &screen::TEXT_CALLS) };
        Vec2::new(across, down)
    }
    /// All of it in one line, in the measures of windows
    fn length(&self) -> f32 {
        // SAFETY: it only looks
        unsafe { page::from_screen(screen::font_width(self.font, &self.text)) }
    }
    fn lines(&self) -> f32 {
        block::xr_rs_textblock_lines(&self.block) as f32
    }
    /// `GetTextWidth`
    pub fn width(&self, per_line: bool) -> f32 {
        let length = self.length();
        if per_line && length != 0.0 { length / self.lines() } else { length }
    }
    /// `GetTextHeight`
    pub fn all_height(&mut self, per_line: bool) -> f32 {
        let lines = if per_line { self.lines() } else { 1.0 };
        self.height() * lines
    }
}

/// The text of a window. A `Static` gets one when it is asked for.
pub unsafe fn of<'a>(w: Face) -> &'a mut Words {
    let body = &mut *body(w);
    assert!(body.picture.is_some() || body.words.is_some(), "a control without a text was asked for it");
    body.words.get_or_insert_default()
}
unsafe fn known<'a>(w: Face) -> Option<&'a mut Words> {
    (*body(w)).words.as_deref_mut()
}

pub unsafe fn set(w: Face, text: &CStr) {
    of(w).set(text);
}

unsafe fn draw_in(w: Face, words: &mut Words) {
    use crate::math::{scalar::similar, EPS};
    let (size, old) = (w.size(), words.block.size);
    if !similar(old.x, size.x, EPS) || !similar(old.y, size.y, EPS) {
        words.block.size = size;
        words.lay_out(true);
    }
    words.draw(w.on_screen().lt());
}
/// Of a `Text`
pub unsafe fn draw(w: Face) {
    draw_in(w, of(w));
}
/// Of a `Static`
pub unsafe fn draw_text(w: Face) {
    if let Some(words) = known(w) {
        draw_in(w, words);
    }
    hints::xr_rs_hint_seen(Whose::Picture, w);
    if is(kind(w), Kind::PlainButton) {
        hints::xr_rs_hint_seen(Whose::Button, w);
    }
}

/// `AdjustHeightToText`
pub unsafe fn grow(w: Face) {
    use crate::math::{scalar::similar, EPS};
    let words = of(w);
    if !similar(words.block.size.x, w.size().x, EPS) {
        words.block.size.x = w.size().x;
        words.lay_out(true);
    }
    let height = words.height();
    here::stretch(w, true, height);
}
/// `AdjustWidthToText`
pub unsafe fn fit_width(w: Face) {
    if let Some(words) = known(w) {
        let length = words.length();
        here::stretch(w, false, length);
    }
}

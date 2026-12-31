//! A font as [`super::ui_text`] measures with it, for others to keep.
#![allow(clippy::missing_safety_doc)]

use super::ui_text::Font;
use core::slice::from_raw_parts;

#[repr(C)]
pub struct CFont {
    letters: *const [f32; 3],
    count: u32,
    wide: u32,
    space: f32,
    scale: f32,
    interval: f32,
}

impl CFont {
    /// To be used no longer than the font
    pub(super) fn new(font: &Font) -> Self {
        let Font { letters, space, scale, interval, wide } = *font;
        CFont { letters: letters.as_ptr(), count: letters.len() as u32, wide: wide.into(), space, scale, interval }
    }
    pub(super) unsafe fn font(&self) -> Font<'_> {
        let letters = if self.letters.is_null() { &[] } else { from_raw_parts(self.letters, self.count as usize) };
        Font { letters, space: self.space, scale: self.scale, interval: self.interval, wide: self.wide != 0 }
    }
}

//! What is written into the buffers of the graphics card for text. Ported from `dxFontRender.cpp`. Rain, the sun and lightning
//! are in `outdoors`, grass in `detail`.
//!
//! The buffers are memory that is slow to read: they are only written, from the front to the back.

use crate::math::color::{get_a, get_b, get_g, get_r, rgba};
use crate::math::scalar::{i_floor, is_zero};
use crate::math::{Vec2, Vec4, EPS_S};
use crate::text_and_console::ui_text::{needs_space, Font, Letters};

/// A buffer that is filled from the front. Its owner makes sure that everything fits.
struct Out<T>(*mut T);
impl<T> Out<T> {
    /// How many were put since `start`
    fn since(&self, start: *mut T) -> u32 {
        ((self.0 as usize - start as usize) / size_of::<T>()) as u32
    }
}

// ---- Text --------------------------------------------------------------------------------------------

/// `FVF::TL`
#[repr(C)]
pub struct TextCorner {
    p: Vec4,
    color: u32,
    uv: Vec2,
}
/// A text on the screen
pub struct Line<'a> {
    pub text: &'a [u8],
    pub x: f32,
    pub y: f32,
    pub height: f32,
    pub color: u32,
    pub align: Align,
}
/// `CGameFont::EAligment`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)] // C++ makes them
pub enum Align {
    Left,
    Right,
    Center,
}
/// What the texts of a font are written with
pub struct FontStyle<'a> {
    pub font: Font<'a>,
    /// Of the letters in the texture
    pub height: f32,
    pub height_uv: f32,
    /// How high they are now
    pub current_height: f32,
    pub texture: [f32; 2],
    /// `g_current_font_scale`
    pub scale: Vec2,
    /// Darker at the bottom
    pub shaded: bool,
}
impl FontStyle<'_> {
    /// How many letters a line has at most
    pub fn count_letters(&self, line: &Line) -> u32 {
        (if self.font.wide { Letters::new(line.text).count() } else { line.text.len() }) as u32
    }
    /// Returns how many corners were written.
    ///
    /// # Safety
    /// There is room for four corners for each letter. Nothing there is read.
    pub unsafe fn fill(&self, lines: &[Line], out: *mut [TextCorner; 4]) -> u32 {
        let start = out;
        let mut out = Out(out);
        for line in lines {
            self.put(line, &mut out);
        }
        out.since(start) * 4
    }
    /// # Safety
    /// There is room for every letter of the line.
    unsafe fn put(&self, line: &Line, out: &mut Out<[TextCorner; 4]>) {
        let text = line.text;
        if self.font.wide {
            self.put_letters(line, text, Letters::new(text), out);
        } else {
            self.put_letters(line, text, text.iter().map(|&c| c as u16), out);
        }
    }
    #[inline(always)]
    unsafe fn put_letters(&self, line: &Line, text: &[u8], letters: impl Iterator<Item = u16>, out: &mut Out<[TextCorner; 4]>) {
        if text.is_empty() {
            return;
        }
        let font = &self.font;
        let zero = |x: f32| is_zero(x, EPS_S);
        let mut x = i_floor(line.x) as f32;
        let top = i_floor(line.y) as f32;
        let bottom = top + line.height * self.scale.y;
        let grown = if zero(self.height) { 1.0 } else { line.height / self.height };
        if line.align != Align::Left {
            let mut width = font.width(text);
            if !zero(self.current_height) {
                width *= line.height / self.current_height;
            }
            x -= if line.align == Align::Center { i_floor(width * 0.5) as f32 * self.scale.x } else { i_floor(width) as f32 };
        }
        let color = line.color;
        let below = if self.shaded { rgba(get_r(color) / 2, get_g(color) / 2, get_b(color) / 2, get_a(color)) } else { color };
        // The vertex shader takes away the half pixel that DirectX 9 needed.
        x -= 0.5;
        let (top, bottom) = (top - 0.5, bottom - 0.5);
        let size = self.texture;
        // A copy can stay in a register.
        let mut corner = out.0.cast::<TextCorner>();
        for c in letters {
            let &[u, v, w] = font.letters.get(c as usize).unwrap_or(&[0.0; 3]);
            let wide = w * grown * self.scale.x;
            if !zero(w) {
                let (u, v, du) = (u / size[0], v / size[1], w / size[0]);
                let at = |x: f32, y: f32, color: u32, u: f32, v: f32| TextCorner { p: Vec4::new(x, y, 0.0001, 0.9999), color, uv: Vec2::new(u, v) };
                corner.write_unaligned(at(x, bottom, below, u, v + self.height_uv));
                corner.add(1).write_unaligned(at(x, top, color, u, v));
                corner.add(2).write_unaligned(at(x + wide, bottom, below, u + du, v + self.height_uv));
                corner.add(3).write_unaligned(at(x + wide, top, color, u + du, v));
                corner = corner.add(4);
            }
            x += wide * self.font.interval;
            if font.wide {
                x -= 2.0;
                if needs_space(c) {
                    x += self.font.space;
                }
            }
        }
        out.0 = corner.cast();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_of_a_line() {
        let letters = [[0.0, 0.0, 8.0]; 256];
        let style = FontStyle {
            font: Font { letters: &letters, space: 0.0, scale: 1.0, interval: 1.0, wide: false },
            height: 10.0,
            height_uv: 0.1,
            current_height: 10.0,
            texture: [64.0; 2],
            scale: Vec2::new(1.0, 1.0),
            shaded: true,
        };
        let line = Line { text: b"abc", x: 100.0, y: 5.5, height: 10.0, color: 0xFF804020, align: Align::Center };
        let mut out: Vec<[TextCorner; 4]> = Vec::with_capacity(3);
        unsafe {
            assert_eq!(style.fill(core::slice::from_ref(&line), out.as_mut_ptr()), 12);
            out.set_len(3);
        }
        assert_eq!((out[0][1].p.x, out[0][1].p.y, out[2][3].p.x), (87.5, 4.5, 111.5));
        assert_eq!((out[0][0].color, out[0][1].color), (0xFF402010, 0xFF804020));
    }
}

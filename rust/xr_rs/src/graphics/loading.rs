//! The loading screen (`dxApplicationRender.cpp`): its picture with the bar, the tip, and the picture of the level. Where they are
//! is in [`super::made_pictures`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::made_pictures::{loading_bar, loading_screen, Face, BAR_PARTS};
use super::painter::{self, OnScreen, Range, Shape, Stream};
use super::shaders::Shader;
use crate::graphics::fill::Align;
use crate::math::color::rgba;
use crate::math::{Vec2, Vec4};
use crate::text_and_console::game_font::GameFont;
use core::ffi::{c_char, CStr};

/// `XrRsLoading`
#[repr(C)]
pub struct Loading {
    pub width: u32,
    pub height: u32,
    pub stage: i32,
    pub stages: i32,
    /// The big picture with the bar, and those on its left and right on wide screens. Null: nothing is drawn yet
    pub screen: *mut Shader,
    pub sides: *mut Shader,
    /// Of the level, or null
    pub level: *mut Shader,
    pub font: *mut GameFont,
    pub title: *const c_char,
    pub tip_number: *const c_char,
    pub tip: *const c_char,
}

unsafe fn face(shader: *mut Shader, face: &Face) {
    let (at, uv) = (&face.place, &face.picture);
    let corner = |x: f32, y: f32, u: f32, v: f32| OnScreen { p: Vec4::new(x, y, 0.0001, 0.9999), color: 0xffff_ffff, uv: Vec2::new(u, v) };
    let (mut corners, first) = Stream::ScreenQuads.room(4);
    corners.put([
        corner(at.x1, at.y2, uv.x1, uv.y2),
        corner(at.x1, at.y1, uv.x1, uv.y1),
        corner(at.x2, at.y2, uv.x2, uv.y2),
        corner(at.x2, at.y1, uv.x2, uv.y1),
    ]);
    Stream::ScreenQuads.done(4);
    painter::shader(shader);
    Stream::ScreenQuads.quads(first, 1);
}

// ---- called by loading_screen, and by rigs ----

/// The window is black, and drawn to.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_loading_clear() {
    painter::range(Range::All);
    painter::window(true);
    painter::clear();
}
/// `with_texts`: only while the player is in the game's window
/// # Safety
/// Only the thread that draws. The shaders and the font live, and the texts are there.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_loading_draw(l: &Loading, with_texts: bool) {
    if l.screen.is_null() {
        return;
    }
    let (w, h) = (l.width as f32, l.height as f32);
    let places = loading_screen(w, h);

    let count = 2 * (BAR_PARTS as u32 + 1);
    let (mut corners, first) = Stream::Screen.room(count);
    loading_bar(w, h, l.stage, l.stages, |v| corners.put(v));
    Stream::Screen.done(count);
    painter::shader(l.screen);
    Stream::Screen.draw(Shape::TriangleStrip, first, count, 0, count - 2);

    face(l.screen, &places.background);
    if places.wide != 0.0 {
        places.sides.iter().for_each(|side| face(l.sides, side));
    }

    let font = &mut *l.font;
    font.clear();
    font.pen.color = rgba(103, 103, 103, 255);
    font.pen.align = Align::Center;
    font.pen.at = places.title;
    if with_texts {
        font.write(CStr::from_ptr(l.title).to_bytes());
        font.write(b"");
        font.write(CStr::from_ptr(l.tip_number).to_bytes());
        font.write_lines(places.text_width, CStr::from_ptr(l.tip).to_bytes());
    }
    font.draw();

    if !l.level.is_null() {
        face(l.level, &places.logo);
    }
}

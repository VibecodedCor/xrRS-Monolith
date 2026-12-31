//! The pictures and texts of the interface: their corners, and what is drawn in one call. While the interface is
//! drawn they are collected and then drawn together; in the engine every picture was a call of its own, and the
//! buffer of the graphics card was opened and closed for each. At other times each is drawn at once.
//!
//! The game calls it through `IUIRender` in `src/Include/xrRender/UIRender.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::backend::{State, Transform};
use super::fill::{FontStyle, Line};
use super::painter::{self, Shape, ShaderRef, Stream};
use super::shaders::Shader as Whole;
use super::textures::{self, Texture};
use crate::file_system::game;
use crate::math::{Matrix, Vec2};
use core::cell::UnsafeCell;
use core::ffi::{c_char, CStr};
use core::mem::{size_of, take};
use core::ptr::null_mut;
use core::slice::from_raw_parts;

/// `IUIRender::ePrimitiveType`, and letters
pub mod kind {
    pub const TRIANGLES: u32 = 0;
    pub const TRIANGLE_STRIP: u32 = 1;
    pub const LINE_STRIP: u32 = 2;
    pub const LINES: u32 = 3;
    /// Four corners each, of which a list of indices makes two triangles
    pub const LETTERS: u32 = 4;
}

/// Those that wait are held in [`Pictures::held`].
type Shader = *mut Whole;

/// What was drawn between `StartPrimitive` and `FlushPrimitive`
#[derive(Clone, Copy)]
struct Part {
    /// Null: with what is set already. Only at the front.
    shader: Shader,
    kind: u32,
    /// Of corners. They follow those of the part before.
    count: u32,
}
impl Part {
    fn primitives(&self) -> u32 {
        match self.kind {
            kind::TRIANGLES => self.count / 3,
            kind::TRIANGLE_STRIP => self.count.saturating_sub(2),
            kind::LINE_STRIP => self.count.saturating_sub(1),
            kind::LINES => self.count / 2,
            kind::LETTERS => self.count / 4 * 2,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy)]
struct Call {
    shader: Shader,
    kind: u32,
    first: u32,
    primitives: u32,
}
impl Call {
    /// Triangles are drawn in the order in which they are in the buffer, so with the same shader it makes
    /// no difference to the picture whether it is one call or two.
    fn goes_on_with(&self, part: &Part, first: u32) -> bool {
        let corners = match self.kind {
            kind::TRIANGLES => 3,
            kind::LETTERS => 2, // two triangles have four
            _ => return false,
        };
        self.kind == part.kind && self.shader == part.shader && self.first + self.primitives * corners == first
    }
}

/// Hands on the calls that draw the parts. A part that has nothing to show gets none.
fn calls(parts: &[Part], mut put: impl FnMut(Call)) {
    let mut first = 0;
    let mut open: Option<Call> = None;
    for part in parts {
        let primitives = part.primitives();
        if primitives != 0 {
            match &mut open {
                Some(call) if call.goes_on_with(part, first) => call.primitives += primitives,
                _ => {
                    let next = Call { shader: part.shader, kind: part.kind, first, primitives };
                    if let Some(done) = open.replace(next) {
                        put(done);
                    }
                }
            }
        }
        first += part.count;
    }
    if let Some(done) = open {
        put(done);
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Corner {
    at: Vec2,
    uv: Vec2,
}
/// Two corners of an upright rectangle, on the screen and in the texture. The start of `XrRsQuad`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Quad {
    left_top: Vec2,
    right_bottom: Vec2,
    uv_left_top: Vec2,
    uv_right_bottom: Vec2,
}
impl Quad {
    /// As two triangles
    #[inline(always)]
    fn corners(&self) -> [Corner; 6] {
        let corner = |x: Vec2, y: Vec2, u: Vec2, v: Vec2| Corner { at: Vec2 { x: x.x, y: y.y }, uv: Vec2 { x: u.x, y: v.y } };
        let (a, b, ta, tb) = (self.left_top, self.right_bottom, self.uv_left_top, self.uv_right_bottom);
        let (left_top, right_bottom) = (corner(a, a, ta, ta), corner(b, b, tb, tb));
        [left_top, right_bottom, corner(a, b, ta, tb), left_top, corner(b, a, tb, ta), right_bottom]
    }
}

/// `FVF::TL`, on the screen
#[repr(C)]
struct OnScreen {
    p: [f32; 4],
    color: u32,
    uv: Vec2,
}
/// `FVF::LIT`, in the world
#[repr(C)]
struct InWorld {
    p: [f32; 3],
    color: u32,
    uv: Vec2,
}

/// `FVF::TL` or `FVF::LIT`
trait Format {
    fn new(at: Corner, color: u32) -> Self;
}
impl Format for OnScreen {
    #[inline(always)]
    fn new(c: Corner, color: u32) -> Self {
        OnScreen { p: [c.at.x, c.at.y, 0.0001, 0.9999], color, uv: c.uv }
    }
}
impl Format for InWorld {
    #[inline(always)]
    fn new(c: Corner, color: u32) -> Self {
        InWorld { p: [c.at.x, c.at.y, 0.0], color, uv: c.uv }
    }
}

/// # Safety
/// `corners` has three or more, and there is room at `out` for three times two less than that.
#[inline(always)]
unsafe fn fan<T: Format>(corners: &[Corner], color: u32, mut out: *mut T) {
    let first = corners[0];
    for side in corners[1..].windows(2) {
        out.write_unaligned(T::new(first, color));
        out.add(1).write_unaligned(T::new(side[0], color));
        out.add(2).write_unaligned(T::new(side[1], color));
        out = out.add(3);
    }
}
/// # Safety
/// There is room at `out` for six corners of each quad.
#[inline(always)]
unsafe fn quads<T: Format>(quads: &[Quad], color: u32, mut out: *mut T) {
    for quad in quads {
        for (i, corner) in quad.corners().into_iter().enumerate() {
            out.add(i).write_unaligned(T::new(corner, color));
        }
        out = out.add(6);
    }
}

// ---- collecting ----

/// `IUIRender::ePointType`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
#[allow(dead_code)] // C++ makes them
pub enum Points {
    OnScreen,
    InWorld,
}
impl Points {
    fn size(self) -> usize {
        match self {
            Points::OnScreen => size_of::<OnScreen>(),
            Points::InWorld => size_of::<InWorld>(),
        }
    }
}

/// Where the corners of a part go
fn stream(kind: u32, points: Points) -> Stream {
    match (kind, points) {
        (kind::LETTERS, _) => Stream::ScreenQuads,
        (_, Points::OnScreen) => Stream::Screen,
        (_, Points::InWorld) => Stream::World,
    }
}
fn draw(kind: u32, points: Points, first: u32, primitives: u32) {
    let (shape, corners) = match kind {
        kind::TRIANGLES => (Shape::Triangles, primitives * 3),
        kind::TRIANGLE_STRIP => (Shape::TriangleStrip, primitives + 2),
        kind::LINE_STRIP => (Shape::LineStrip, primitives + 1),
        kind::LINES => (Shape::Lines, primitives * 2),
        _ => (Shape::Triangles, primitives * 2),
    };
    stream(kind, points).draw(shape, first, corners, 0, primitives);
}

/// What is being made
struct Open {
    kind: u32,
    points: Points,
    made: u32,
    /// In the buffer of the graphics card, where its first corner has this number. Otherwise behind those that wait.
    locked: Option<(*mut u8, u32)>,
}

/// More corners than this are drawn before more are collected.
const MOST: u32 = 8192;

/// `dxUIRender`
pub struct Pictures {
    collecting: bool,
    /// Of all that wait
    points: Points,
    /// The shader that was chosen last, or null if it is set
    wanted: Shader,
    /// All shaders that wait
    held: Vec<ShaderRef>,
    parts: Vec<Part>,
    /// [`OnScreen`] or [`InWorld`], of the parts and then of what is being made
    corners: Vec<u32>,
    /// How many belong to parts
    used: u32,
    open: Option<Open>,
}
impl Pictures {
    const fn new() -> Self {
        Pictures {
            collecting: false,
            points: Points::OnScreen,
            wanted: null_mut(),
            held: Vec::new(),
            parts: Vec::new(),
            corners: Vec::new(),
            used: 0,
            open: None,
        }
    }
    /// Only if a script threw while the last picture was drawn is there something left from before.
    unsafe fn begin(&mut self) {
        self.collecting = true;
        self.parts.clear();
        self.used = 0;
        self.wanted = null_mut();
        self.held.clear();
    }
    /// Leaves the renderer as if every picture had been drawn when it came.
    unsafe fn draw_waiting(&mut self) {
        if !self.collecting {
            return;
        }
        let mut is_set = null_mut();
        if !self.parts.is_empty() {
            let mut parts = take(&mut self.parts);
            let (used, points, size) = (take(&mut self.used), self.points, self.points.size());
            let from = self.corners.as_mut_ptr().cast::<u8>();
            let mut start = None;
            calls(&parts, |call| {
                let start = *start.get_or_insert_with(|| {
                    let stream = stream(kind::TRIANGLES, points);
                    let (to, first) = stream.room::<u8>(used);
                    to.0.copy_from_nonoverlapping(from, used as usize * size);
                    stream.done(used);
                    first
                });
                if !call.shader.is_null() && call.shader != is_set {
                    is_set = call.shader;
                    painter::shader(is_set);
                }
                draw(call.kind, points, start + call.first, call.primitives);
            });
            parts.clear();
            self.parts = parts;
            if let Some(open @ Open { locked: None, .. }) = &self.open {
                from.copy_from(from.add(used as usize * size), open.made as usize * size); // it moves to the front
            }
        }
        if !self.wanted.is_null() && self.wanted != is_set {
            painter::shader(self.wanted);
        }
        self.wanted = null_mut();
        self.held.clear();
    }
    /// The shader for what comes. It is set later if that makes no difference. Null changes nothing.
    unsafe fn choose(&mut self, shader: Shader) {
        if self.collecting {
            if shader == self.wanted {
                return;
            }
            if let Some(held) = ShaderRef::hold(shader).filter(ShaderRef::can_wait) {
                self.held.push(held);
                self.wanted = shader;
                return;
            }
            self.draw_waiting();
        }
        painter::shader(shader);
    }
    /// The texture that the shader has first
    unsafe fn picture_now(&self) -> *mut Texture {
        let of_wanted = if self.wanted.is_null() { null_mut() } else { painter::first_picture(self.wanted) };
        if of_wanted.is_null() { painter::picture_now() } else { of_wanted }
    }
    /// `StartPrimitive`. When nothing is collected, there is only room for so many corners.
    unsafe fn start(&mut self, room: u32, kind: u32, points: Points) {
        let mut locked = None;
        if self.collecting {
            if self.points != points || self.used + room > MOST {
                if !self.parts.is_empty() {
                    self.open = None;
                    self.draw_waiting();
                }
                self.points = points;
            }
        } else {
            let (to, first) = stream(kind, points).room::<u8>(room);
            locked = Some((to.0, first));
        }
        self.open = Some(Open { kind, points, made: 0, locked });
        if locked.is_none() {
            self.reserve(0, room);
        }
    }
    /// Room for so many corners behind those that were made
    #[inline(always)]
    fn reserve(&mut self, made: u32, count: u32) {
        let need = (self.used + made + count) as usize * self.points.size() / 4;
        if need > self.corners.len() {
            self.grow(need);
        }
    }
    #[cold]
    fn grow(&mut self, need: usize) {
        self.corners.resize(need.max(self.corners.len() * 2).max(8192), 0);
    }
    /// `make` writes so many corners to what is being made, in the format that it is told.
    #[inline(always)]
    unsafe fn push(&mut self, count: u32, make: impl FnOnce(Points, *mut u8)) {
        let Some(Open { points, made, locked, .. }) = self.open else { return };
        let to = match locked {
            Some((to, _)) => to,
            None => {
                self.reserve(made, count);
                self.corners.as_mut_ptr().cast::<u8>().add(self.used as usize * points.size())
            }
        };
        make(points, to.add(made as usize * points.size()));
        if let Some(open) = &mut self.open {
            open.made += count;
        }
    }
    /// `FlushPrimitive`
    unsafe fn finish(&mut self) {
        let Some(Open { kind, points, made, locked }) = self.open.take() else { return };
        let part = Part { shader: self.wanted, kind, count: made };
        let Some((_, first)) = locked else {
            self.parts.push(part);
            self.used += made;
            return;
        };
        stream(kind, points).done(made);
        if part.primitives() != 0 {
            draw(kind, points, first, part.primitives());
        }
    }
    /// With the shader that was chosen
    unsafe fn texts(&mut self, font: &FontStyle, mut lines: &[Line]) {
        /// `MAX_MB_CHARS`
        const MOST_LETTERS: u32 = 4096;
        while !lines.is_empty() {
            let mut letters = 0;
            let mut count = 0;
            for line in lines {
                let more = font.count_letters(line);
                if count != 0 && letters + more >= MOST_LETTERS {
                    break;
                }
                letters += more;
                count += 1;
            }
            let (now, rest) = lines.split_at(count);
            lines = rest;
            if letters == 0 {
                continue;
            }
            self.start(letters * 4, kind::LETTERS, Points::OnScreen);
            // Letters that are empty in the texture are left out.
            let mut made = 0;
            self.push(0, |_, to| made = font.fill(now, to.cast()));
            if let Some(open) = &mut self.open {
                open.made = made;
            }
            self.finish();
        }
    }
}

// ---- for the rest of the renderer and for fonts ----
//
// SAFETY of all: only the thread that draws

struct OfTheThreadThatDraws(UnsafeCell<Pictures>);
// SAFETY: see its name.
unsafe impl Sync for OfTheThreadThatDraws {}
static PICTURES: OfTheThreadThatDraws = OfTheThreadThatDraws(UnsafeCell::new(Pictures::new()));

#[allow(clippy::mut_from_ref)] // Nothing that it calls comes back here.
fn pictures() -> &'static mut Pictures {
    unsafe { &mut *PICTURES.0.get() }
}
/// The shader for the texts and pictures that come. Null changes nothing.
/// # Safety
/// A living one or null
pub unsafe fn choose(shader: *mut Whole) {
    pictures().choose(shader);
}
/// Draws those that wait. Whoever changes what is drawn with, or draws past this list, has to call this first.
pub fn draw_waiting() {
    unsafe { pictures().draw_waiting() };
}
/// With the shader that was chosen last
pub fn texts(font: &FontStyle, lines: &[Line]) {
    unsafe { pictures().texts(font, lines) };
}

/// Boxes over the picture, each with left, top, right and bottom and its colour
pub unsafe fn boxes(all: &[([f32; 4], u32)]) {
    xr_rs_pictures_start(all.len() as u32 * 6, kind::TRIANGLES, Points::OnScreen);
    for &([x1, y1, x2, y2], color) in all {
        let [uv_left_top, uv_right_bottom] = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)];
        let quad = Quad { left_top: Vec2::new(x1, y1), right_bottom: Vec2::new(x2, y2), uv_left_top, uv_right_bottom };
        xr_rs_pictures_quads(&quad, 1, color);
    }
    xr_rs_pictures_finish();
}

// ---- C interface, declared in src/Include/xrRender/UIRender.h ----
//
// Only for the thread that draws.

/// From here to the end they are collected.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pictures_begin() {
    pictures().begin();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pictures_end() {
    let p = pictures();
    p.draw_waiting();
    p.collecting = false;
}
#[no_mangle]
pub extern "C" fn xr_rs_pictures_collects() -> bool {
    pictures().collecting
}
/// Draws those that wait.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_pictures_draw() {
    draw_waiting();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pictures_shader(shader: *mut Whole) {
    choose(shader);
}
/// Only what is in here is seen of what comes: left, top, right, bottom. Null: all
#[no_mangle]
pub extern "C-unwind" fn xr_rs_pictures_rectangle(to: Option<&[i32; 4]>) {
    draw_waiting();
    painter::rectangle(to);
}
#[no_mangle]
pub extern "C-unwind" fn xr_rs_pictures_world(m: &Matrix) {
    draw_waiting();
    painter::transform(Transform::World, m);
}
/// `D3DCULL_NONE` and `D3DCULL_CCW`
pub const EVERY_SIDE: u32 = 1;
pub const USUAL_SIDE: u32 = 3;
/// `D3DCULL`
#[no_mangle]
pub extern "C-unwind" fn xr_rs_pictures_cull(mode: u32) {
    draw_waiting();
    painter::state(State::Cull, mode);
}
/// The size of the texture that is drawn with now
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pictures_size_now(size: &mut Vec2) {
    let [w, h] = painter::size(pictures().picture_now());
    *size = Vec2::new(w as f32, h as f32);
}
/// The size of a texture that is loaded. Says whether there is one.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pictures_size_of(name: *const c_char, size: &mut Vec2) -> bool {
    let there = textures::xr_rs_texture_known(name).as_mut().filter(|t| t.loaded());
    let [w, h] = there.map_or([0; 2], |t| painter::size(t));
    let is_there = w != 0 && h != 0;
    *size = if is_there { Vec2::new(w as f32, h as f32) } else { Vec2::new(0.0, 0.0) };
    is_there
}
/// Whether this texture is a film
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pictures_is_film(name: *const c_char) -> bool {
    game::files().exists(Some(c"$game_textures$"), &[CStr::from_ptr(name).to_bytes(), b".ogm"].concat())
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pictures_start(room: u32, kind: u32, points: Points) {
    pictures().start(room, kind, points);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pictures_finish() {
    pictures().finish();
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pictures_point(x: f32, y: f32, z: f32, color: u32, u: f32, v: f32) {
    let corner = Corner { at: Vec2 { x, y }, uv: Vec2 { x: u, y: v } };
    pictures().push(1, |points, to| match points {
        Points::OnScreen => to.cast::<OnScreen>().write_unaligned(OnScreen::new(corner, color)),
        Points::InWorld => to.cast::<InWorld>().write_unaligned(InWorld { p: [x, y, z], color, uv: corner.uv }),
    });
}
/// A polygon without dents, as triangles around its first corner
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pictures_fan(corners: *const Corner, count: u32, color: u32) {
    if count < 3 {
        return;
    }
    let corners = from_raw_parts(corners, count as usize);
    pictures().push((count - 2) * 3, |points, to| match points {
        Points::OnScreen => fan::<OnScreen>(corners, color, to.cast()),
        Points::InWorld => fan::<InWorld>(corners, color, to.cast()),
    });
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pictures_quads(from: *const Quad, count: u32, color: u32) {
    if count == 0 {
        return;
    }
    let from = from_raw_parts(from, count as usize);
    pictures().push(count * 6, |points, to| match points {
        Points::OnScreen => quads::<OnScreen>(from, color, to.cast()),
        Points::InWorld => quads::<InWorld>(from, color, to.cast()),
    });
}

/// The film that is drawn with now. It belongs to the renderer.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ui_film_now() -> *mut Texture {
    draw_waiting();
    painter::picture_now()
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ui_film_plays(film: &Texture) -> bool {
    textures::xr_rs_texture_plays(film)
}
/// Shows it as it is at this time.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ui_film_sync(film: &mut Texture, time: u32) {
    film.show_at(time);
}
/// Once, from this time on
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ui_film_play(film: &mut Texture, time: u32) {
    textures::xr_rs_texture_play(painter::texture_host(), film, false, time);
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ui_film_stop(film: &mut Texture) {
    textures::xr_rs_texture_stop(film);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(parts: &[(usize, u32, u32)]) -> Vec<(usize, u32, u32)> {
        let parts: Vec<_> = parts.iter().map(|&(shader, kind, count)| Part { shader: shader as Shader, kind, count }).collect();
        let mut found = Vec::new();
        calls(&parts, |c| found.push((c.shader as usize, c.first, c.primitives)));
        found
    }

    #[test]
    fn neighbours_with_the_same_shader_are_one_call() {
        assert_eq!(all(&[(1, 0, 6), (1, 0, 6), (2, 0, 6), (1, 0, 9)]), [(1, 0, 4), (2, 12, 2), (1, 18, 3)]);
    }

    #[test]
    fn a_hidden_picture_between_two_is_no_call() {
        assert_eq!(all(&[(1, 0, 6), (2, 0, 0), (1, 0, 6)]), [(1, 0, 4)]);
        assert_eq!(all(&[(1, 0, 0), (1, 1, 2)]), []);
    }

    #[test]
    fn strips_and_lines_stay_calls_of_their_own() {
        assert_eq!(all(&[(1, 1, 4), (1, 1, 4), (1, 3, 8), (1, 2, 5)]), [(1, 0, 2), (1, 4, 2), (1, 8, 4), (1, 16, 4)]);
    }

    #[test]
    fn texts_are_one_call_but_not_with_pictures() {
        assert_eq!(all(&[(1, 4, 8), (1, 4, 12), (1, 0, 12), (1, 4, 4)]), [(1, 0, 10), (1, 20, 4), (1, 32, 2)]);
    }

    #[test]
    fn a_corner_too_many_ends_the_call() {
        assert_eq!(all(&[(1, 0, 7), (1, 0, 6)]), [(1, 0, 2), (1, 7, 2)]);
    }
}

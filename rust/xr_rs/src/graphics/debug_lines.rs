//! Lines that scripts and the engine show for a look behind the scenes (`dxDebugRender::add_lines`): boxes, balls and
//! cylinders in the world or before the hands. They are kept by colour until the end of the frame.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::backend::Transform;
use super::painter::{self, Range, ShaderRef, Shape, Stream};
use super::picture_list;
use crate::math::color::{get_a, get_b, get_g, get_r};
use crate::math::{Matrix, Vec3, Vec4};
use core::mem::{replace, take};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `FVF::L`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Corner {
    at: Vec3,
    color: u32,
}

/// All lines of one colour
struct Lines {
    color: u32,
    corners: Vec<Corner>,
    pairs: Vec<u16>,
}

struct Kept {
    world: Vec<Lines>,
    hands: Vec<Lines>,
}
impl Kept {
    /// Whether all of them, with so many more, still have numbers of 16 bits
    fn has_room(&self, corners: usize, pairs: usize) -> bool {
        let sum = |count: fn(&Lines) -> usize| self.world.iter().chain(&self.hands).map(count).sum::<usize>();
        const MOST: usize = u16::MAX as usize;
        sum(|l| l.corners.len()) + corners < MOST && sum(|l| l.pairs.len()) + 2 * pairs < MOST
    }
    fn of(&mut self, hands: bool) -> &mut Vec<Lines> {
        if hands { &mut self.hands } else { &mut self.world }
    }
    fn add(&mut self, corners: &[Vec3], pairs: &[u16], color: u32, hands: bool) {
        let all = self.of(hands);
        let i = all.iter().position(|l| l.color == color).unwrap_or_else(|| {
            all.push(Lines { color, corners: Vec::new(), pairs: Vec::new() });
            all.len() - 1
        });
        let lines = &mut all[i];
        let first = lines.corners.len() as u16;
        lines.pairs.extend(pairs.iter().map(|&p| first.wrapping_add(p)));
        lines.corners.extend(corners.iter().map(|&at| Corner { at, color }));
    }
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { world: Vec::new(), hands: Vec::new() });
fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shader that all have. It is there while the device is.
static WIRE: Mutex<Option<ShaderRef>> = Mutex::new(None);

impl Lines {
    fn draw(&self, shader: Option<&ShaderRef>) {
        if let Some(shader) = shader {
            shader.set(0);
        }
        let [r, g, b, a] = [get_r, get_g, get_b, get_a].map(|part| part(self.color) as f32 / 255.0);
        painter::number(c"tfactor", &Vec4::new(r, g, b, a));
        let (corner_count, index_count) = (self.corners.len() as u32, self.pairs.len() as u32);
        let (corners, first) = Stream::Lines.room::<Corner>(corner_count);
        // SAFETY: there is room for all.
        unsafe { corners.0.copy_from_nonoverlapping(self.corners.as_ptr(), self.corners.len()) };
        Stream::Lines.done(corner_count);
        let (indices, first_index) = painter::indices(index_count);
        // SAFETY: as above
        unsafe { indices.0.copy_from_nonoverlapping(self.pairs.as_ptr(), self.pairs.len()) };
        painter::indices_done(index_count);
        painter::window(false);
        painter::range(Range::All);
        painter::no_stencil();
        Stream::Lines.draw(Shape::Lines, first, corner_count, first_index, index_count / 2);
    }
}

// ---- C interface, declared in src/Include/xrRender/DebugRender.h ----

/// `XrRsDebugView`: from where the world and the hands are seen
#[repr(C)]
pub struct View {
    /// `Device.mFullTransform`, which others read while the hands are drawn
    pub now: *mut Matrix,
    pub of_hands: *const Matrix,
    pub project: *const Matrix,
    pub project_hands: *const Matrix,
}

pub(crate) fn add(corners: &[Vec3], pairs: &[u16], color: u32, hands: bool) {
    kept().add(corners, pairs, color, hands);
}

/// Whether so many more still fit. Otherwise those that are there have to be drawn first.
#[no_mangle]
pub extern "C" fn xr_rs_debug_lines_room(corners: u32, pairs: u32) -> bool {
    kept().has_room(corners as usize, pairs as usize)
}
/// The device is there (`with_shader`: and lines will be drawn), or it goes.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_debug_lines_shader(with_shader: bool) {
    let shader = with_shader.then(|| ShaderRef::make_with(c"editor\\wire", None)).flatten();
    *WIRE.lock().unwrap_or_else(PoisonError::into_inner) = shader;
}
/// Draws all, and they are gone.
/// # Safety
/// Only the thread that draws. All of the view is there.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_debug_lines_draw(view: &View) {
    picture_list::draw_waiting();
    painter::world(&Matrix::IDENTITY);
    let Kept { world, hands } = {
        let mut kept = kept();
        Kept { world: take(&mut kept.world), hands: take(&mut kept.hands) }
    };
    let shader = WIRE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if !hands.is_empty() {
        let before = replace(&mut *view.now, *view.of_hands);
        painter::transform(Transform::Project, &*view.project_hands);
        painter::range(Range::Near);
        hands.iter().for_each(|lines| lines.draw(shader.as_ref()));
        painter::range(Range::All);
        *view.now = before;
        painter::transform(Transform::Project, &*view.project);
    }
    world.iter().for_each(|lines| lines.draw(shader.as_ref()));
}

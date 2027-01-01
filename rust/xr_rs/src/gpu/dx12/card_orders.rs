//! The orders that a picture gives the graphics card for whole targets: clear, copy, the samples of MSAA to one, smaller sizes,
//! and which part is drawn to.

use super::line::{line, Line, COMPUTE};
use super::objects::Object;
use super::thing::{self, Held};
use crate::math::Vec4;
use core::ptr::null_mut;

#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Orders(Object);

/// `DXGI_FORMAT_R8G8B8A8_UNORM`
const PLAIN: u32 = 28;
const PIXEL: usize = 0;

/// What is drawn to, taken off for a while
pub struct Off {
    colours: [Held; 8],
    depth: Held,
}

/// All of them: the objects must be living ones.
#[allow(clippy::missing_safety_doc)]
impl Orders {
    pub fn new(context: Object) -> Orders {
        Orders(context)
    }
    unsafe fn line(self) -> &'static mut Line {
        line(self.0)
    }
    pub unsafe fn clear_colours(self, view: Object, colour: [f32; 4]) {
        self.line().clear_colours(view, &colour);
    }
    /// Nothing is bound.
    pub unsafe fn clear_state(self) {
        self.line().clear_state();
    }
    /// To the farthest; the stencil, if it goes too, to 0
    pub unsafe fn clear_depth(self, view: Object, stencil: bool) {
        self.line().clear_depth(view, 1.0, stencil);
    }
    /// To another depth than the farthest, and no stencil
    pub unsafe fn clear_depth_to(self, view: Object, depth: f32) {
        self.line().clear_depth(view, depth, false);
    }
    pub unsafe fn copy(self, to: Object, from: Object) {
        self.line().copy(to, from);
    }
    /// Only the largest size, to the largest size of the other
    pub unsafe fn copy_first(self, to: Object, from: Object) {
        self.line().copy_part(to, from, None);
    }
    /// Left, top, front, right, bottom, back, to the begin of the other
    pub unsafe fn copy_part(self, to: Object, from: Object, part: &[u32; 6]) {
        self.line().copy_part(to, from, Some(part));
    }
    /// From the picture that a view shows
    pub unsafe fn copy_seen(self, to: Object, from: Object) {
        if let Some(view) = thing::view(from) {
            self.copy(to, view.of.get());
        }
    }
    /// Of a picture with 8 bits for each colour
    pub unsafe fn resolve(self, to: Object, from: Object) {
        self.line().resolve(to, from, PLAIN);
    }
    /// `seen`: the picture as shaders see it
    pub unsafe fn make_mips(self, seen: Object) {
        if let Some(view) = thing::view(seen) {
            self.line().make_mips(view.of.get());
        }
    }
    /// Zeros in what compute shaders write to
    pub unsafe fn clear_written(self, unordered: Object) {
        self.line().clear_written(unordered);
    }
    /// Writes the first rows of a buffer.
    pub unsafe fn write_first(self, buffer: Object, rows: &[Vec4]) {
        self.line().write_first(buffer, core::slice::from_raw_parts(rows.as_ptr().cast(), size_of_val(rows)));
    }
    /// Where a compute shader writes to. What it counts there stays.
    pub unsafe fn set_written(self, place: u32, unordered: Object) {
        self.line().written(place as usize, unordered);
    }
    /// Left, top, width, height, and the range of depths. None at all if nothing was set
    pub unsafe fn viewport(self) -> (u32, [f32; 6]) {
        self.line().viewport_now().map_or((0, [0.0; 6]), |v| (1, v))
    }
    /// Draws only to this part
    pub unsafe fn part(self, [x, y, w, h]: [f32; 4]) {
        self.line().viewport(Some([x, y, w, h, 0.0, 1.0]));
    }
    /// Draws to all of a picture of this size, between these two depths
    pub unsafe fn depths(self, [w, h]: [u32; 2], near: f32, far: f32) {
        self.line().viewport(Some([0.0, 0.0, w as f32, h as f32, near, far]));
    }
    /// A pixel shader reads its first picture as another one.
    pub unsafe fn first_sampler_from(self, place: u32) {
        self.line().first_sampler_from(PIXEL, place as usize);
    }
    /// Draws to this alone, without depth. What draws does not know of it.
    pub unsafe fn draw_only_to(self, view: Object) {
        self.line().targets(&[view], null_mut());
    }

    /// What a compute shader reads must not be drawn to at the same time.
    pub unsafe fn take_off(self) -> Off {
        let (colours, depth) = self.line().targets_now();
        let off = Off { colours: colours.map(|c| Held::new(c)), depth: Held::new(depth) };
        self.line().targets(&[], null_mut());
        off
    }
    pub unsafe fn put_back(self, off: Off) {
        self.line().targets(&off.colours.each_ref().map(|c| c.get()), off.depth.get());
    }
    /// Where a compute shader writes to; null for nowhere, and then it reads nothing any more either
    pub unsafe fn compute_into(self, unordered: Object) {
        self.line().written(0, unordered);
        if unordered.is_null() {
            (0..16).for_each(|place| self.line().view(COMPUTE, place, null_mut()));
        }
    }
}

//! The orders that a picture gives the graphics card for whole targets: clear, copy, the samples of MSAA to one, smaller sizes,
//! and which part is drawn to. This is all that `graphics::passes` knows of Direct3D 11, so another one can stand beside it.

use super::context::{Functions, Object};
use super::objects::{Any, TargetView};
use crate::math::Vec4;
use core::ptr::{null, null_mut};

/// `ID3D11DeviceContext`
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Orders(Object);

/// `D3D11_CLEAR_DEPTH` and `D3D11_CLEAR_STENCIL`
const DEPTH: u32 = 1;
const STENCIL: u32 = 2;
/// `DXGI_FORMAT_R8G8B8A8_UNORM`
const PLAIN: u32 = 28;
/// `D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT`
const TARGETS: usize = 8;

/// What is drawn to, taken off for a while
pub struct Off {
    colours: [Object; TARGETS],
    depth: Object,
}

/// All of them: the objects must be living ones of the same graphics card.
#[allow(clippy::missing_safety_doc)]
impl Orders {
    pub fn new(context: Object) -> Orders {
        Orders(context)
    }
    unsafe fn call(&self) -> &Functions {
        &**self.0.cast::<*const Functions>()
    }
    pub unsafe fn clear_colours(self, view: Object, colour: [f32; 4]) {
        (self.call().ClearRenderTargetView)(self.0, view, &colour.map(f32::to_bits));
    }
    /// Nothing is bound.
    pub unsafe fn clear_state(self) {
        (self.call().ClearState)(self.0);
    }
    /// To the farthest; the stencil, if it goes too, to 0
    pub unsafe fn clear_depth(self, view: Object, stencil: bool) {
        (self.call().ClearDepthStencilView)(self.0, view, if stencil { DEPTH | STENCIL } else { DEPTH }, 1.0, 0);
    }
    /// To another depth than the farthest, and no stencil
    pub unsafe fn clear_depth_to(self, view: Object, depth: f32) {
        (self.call().ClearDepthStencilView)(self.0, view, DEPTH, depth, 0);
    }
    pub unsafe fn copy(self, to: Object, from: Object) {
        (self.call().CopyResource)(self.0, to, from);
    }
    /// Only the largest size, to the largest size of the other
    pub unsafe fn copy_first(self, to: Object, from: Object) {
        (self.call().CopySubresourceRegion)(self.0, to, 0, 0, 0, 0, from, 0, null());
    }
    /// Left, top, front, right, bottom, back, to the begin of the other
    pub unsafe fn copy_part(self, to: Object, from: Object, part: &[u32; 6]) {
        (self.call().CopySubresourceRegion)(self.0, to, 0, 0, 0, 0, from, 0, part);
    }
    /// From the picture that a view shows
    pub unsafe fn copy_seen(self, to: Object, from: Object) {
        let mut picture = null_mut();
        TargetView(from).GetResource(&mut picture);
        self.copy(to, picture);
        Any(picture).Release();
    }
    /// Of a picture with 8 bits for each colour
    pub unsafe fn resolve(self, to: Object, from: Object) {
        (self.call().ResolveSubresource)(self.0, to, 0, from, 0, PLAIN);
    }
    /// `seen`: the picture as shaders see it
    pub unsafe fn make_mips(self, seen: Object) {
        (self.call().GenerateMips)(self.0, seen);
    }
    /// Zeros in what compute shaders write to
    pub unsafe fn clear_written(self, unordered: Object) {
        (self.call().ClearUnorderedAccessViewUint)(self.0, unordered, &[0; 4]);
    }
    /// Writes the first rows of a buffer.
    pub unsafe fn write_first(self, buffer: Object, rows: &[Vec4]) {
        let part = [0, 0, 0, size_of_val(rows) as u32, 1, 1];
        (self.call().UpdateSubresource)(self.0, buffer, 0, &part, rows.as_ptr().cast(), 0, 0);
    }
    /// Where a compute shader writes to. What it counts there stays.
    pub unsafe fn set_written(self, place: u32, unordered: Object) {
        (self.call().CSSetUnorderedAccessViews)(self.0, place, 1, &unordered, null());
    }
    /// Left, top, width, height, and the range of depths. None at all if nothing was set
    pub unsafe fn viewport(self) -> (u32, [f32; 6]) {
        let (mut count, mut v) = (1u32, [0.0f32; 6]);
        (self.call().RSGetViewports)(self.0, (&raw mut count).cast(), (&raw mut v).cast());
        (count, v)
    }
    /// Draws only to this part
    pub unsafe fn part(self, [x, y, w, h]: [f32; 4]) {
        (self.call().RSSetViewports)(self.0, 1, &[x, y, w, h, 0.0, 1.0].map(f32::to_bits));
    }
    /// Draws to all of a picture of this size, between these two depths
    pub unsafe fn depths(self, [w, h]: [u32; 2], near: f32, far: f32) {
        (self.call().RSSetViewports)(self.0, 1, &[0.0, 0.0, w as f32, h as f32, near, far].map(f32::to_bits));
    }
    /// A pixel shader reads its first picture as another one.
    pub unsafe fn first_sampler_from(self, place: u32) {
        let mut sampler = null_mut();
        (self.call().PSGetSamplers)(self.0, place, 1, &mut sampler);
        (self.call().PSSetSamplers)(self.0, 0, 1, &sampler);
        if !sampler.is_null() {
            Any(sampler).Release();
        }
    }
    /// Draws to this alone, without depth. What draws does not know of it.
    pub unsafe fn draw_only_to(self, view: Object) {
        (self.call().OMSetRenderTargets)(self.0, 1, &view, null_mut());
    }

    /// What a compute shader reads must not be drawn to at the same time.
    pub unsafe fn take_off(self) -> Off {
        let mut off = Off { colours: [null_mut(); TARGETS], depth: null_mut() };
        (self.call().OMGetRenderTargets)(self.0, TARGETS as u32, off.colours.as_mut_ptr(), &mut off.depth);
        (self.call().OMSetRenderTargets)(self.0, TARGETS as u32, [null_mut(); TARGETS].as_ptr(), null_mut());
        off
    }
    pub unsafe fn put_back(self, off: Off) {
        (self.call().OMSetRenderTargets)(self.0, TARGETS as u32, off.colours.as_ptr(), off.depth);
        for object in off.colours.into_iter().chain([off.depth]) {
            if !object.is_null() {
                Any(object).Release();
            }
        }
    }
    /// Where a compute shader writes to; null for nowhere, and then it reads nothing any more either
    pub unsafe fn compute_into(self, unordered: Object) {
        (self.call().CSSetUnorderedAccessViews)(self.0, 0, 1, &unordered, &1);
        if unordered.is_null() {
            (self.call().CSSetShaderResources)(self.0, 0, 16, [null_mut(); 16].as_ptr());
        }
    }
}

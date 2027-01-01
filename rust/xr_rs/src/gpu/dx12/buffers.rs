//! Buffers of the graphics card: making them, the two that are filled anew each frame, and the numbers for shaders.
//! Where the next vertices go is decided as in `dx11/buffers.rs`.

use super::line::line;
use super::memory::Buffer;
use super::objects::{Answer, Device1, Object};
use super::picture::lying;
use super::thing::{self, Body};
use core::ptr::{copy_nonoverlapping, null_mut};
use core::slice;
use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAG_NONE;

/// `E_INVALIDARG`
const WRONG: Answer = 0x8007_0057_u32 as i32;

/// What a buffer is for
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Vertices,
    Indices,
    /// For shaders
    Numbers,
    /// Written by the processor all the time
    FrameVertices,
    FrameIndices,
}

/// `XrRsStream`: a buffer that is filled from front to back, and then again. The begin of `_VertexStream` and `_IndexStream`.
#[repr(C)]
#[derive(Clone, Debug)]
pub struct Stream {
    pub buffer: Object,
    /// In bytes
    pub size: u32,
    /// Vertices: in bytes. Indices: in indices.
    pub position: u32,
    /// How often it began at the front
    pub discards: u32,
}

/// Where `count` vertices of `stride` bytes go: whether the buffer is full, so that they go to the front, and their number there.
/// `stride` is 0 for indices of two bytes.
fn place(s: &Stream, count: u32, stride: u32) -> (bool, u32) {
    if stride == 0 {
        let is_full = count.wrapping_add(s.position).wrapping_mul(2) >= s.size;
        return (is_full, if is_full { 0 } else { s.position });
    }
    let next = s.position / stride + 1;
    let is_full = count.wrapping_add(next) >= s.size / stride;
    (is_full, if is_full { 0 } else { next })
}

/// All of a buffer for writing. What was there is gone.
/// # Safety
/// For all of these: the objects are living ones from here.
pub unsafe fn map_anew(_context: Object, buffer: Object) -> Result<*mut u8, Answer> {
    thing::buffer(buffer).ok_or(WRONG)?.write(true).map_err(|e| e.code().0)
}
/// All of a flat picture for writing, and how many bytes a row has. What was there is gone.
/// # Safety
/// See [`map_anew`]
pub unsafe fn map_picture(_context: Object, picture: Object) -> Result<(*mut u8, u32), Answer> {
    let p = thing::picture(picture).ok_or(WRONG)?;
    let lies = lying(&p.resource().GetDesc(), 1);
    let piece = super::gpu::gpu().pieces.take(lies.size.max(512)).map_err(|e| e.code().0)?;
    let to = piece.to;
    p.writes.set(Some(piece));
    Ok((to, lies.places[0].Footprint.RowPitch))
}
/// # Safety
/// After one of those two
pub unsafe fn unmap(context: Object, object: Object) {
    line(context).take_written(object); // nothing for a buffer
}

/// # Safety
/// `data` must be null or `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_buffers_make(_device: Device1, kind: Kind, size: u32, data: *const u8, to: &mut Object) -> Answer {
    /// Copying larger ones twice costs more than a piece of memory for each.
    const LARGEST_SMALL: u32 = 16384;
    let fill = |new: &Buffer| {
        if let (false, Ok(at)) = (data.is_null(), new.write(false)) {
            copy_nonoverlapping(data, at, size as usize);
        }
    };
    let made = match kind {
        Kind::Vertices | Kind::Indices => Buffer::own(size, (!data.is_null()).then_some(data), D3D12_RESOURCE_FLAG_NONE),
        Kind::Numbers if size <= LARGEST_SMALL => Ok(Buffer::small(size)).inspect(fill),
        _ => Buffer::moving(size, 0).inspect(fill),
    };
    match made {
        Ok(new) => {
            *to = thing::new(Body::Buffer(new));
            0
        }
        Err(e) => e.code().0,
    }
}

/// Two triangles for every four vertices, and that eight times over all vertices a number of 16 bits can name
fn quads() -> Vec<u16> {
    (0..4 * 4096 * 8u32).flat_map(|quad| [0, 1, 2, 3, 2, 1].map(|corner| (quad * 4 + corner) as u16)).collect()
}
/// # Safety
/// The graphics card is there.
pub unsafe fn make_quads(device: Device1, to: &mut Object) -> Answer {
    let quads = quads();
    xr_rs_buffers_make(device, Kind::Indices, size_of_val(&*quads) as u32, quads.as_ptr().cast(), to)
}

/// Room for `count` vertices or indices. The caller writes there and calls [`unlock`]. Null if there is no such buffer.
/// # Safety
/// See [`map_anew`]
pub unsafe fn lock(stream: &mut Stream, _context: Object, count: u32, stride: u32, offset: &mut u32) -> *mut u8 {
    let (is_full, at) = place(stream, count, stride);
    stream.position = at.wrapping_mul(stride.max(1));
    stream.discards = stream.discards.wrapping_add(is_full as u32);
    *offset = at;
    let to = thing::buffer(stream.buffer).map_or(null_mut(), |b| {
        b.write(is_full).unwrap_or_else(|e| super::events::stop(&format!("DirectX 12 has no memory for what is drawn: {e} {}", super::gpu::gpu().lost().unwrap_or_default())))
    });
    if to.is_null() { to } else { to.wrapping_add(at as usize * if stride == 0 { 2 } else { stride as usize }) }
}
/// `count`: as many as were written, which may be fewer.
/// # Safety
/// After [`lock`]
pub unsafe fn unlock(stream: &mut Stream, _context: Object, count: u32, stride: u32) {
    stream.position = stream.position.wrapping_add(if stride == 0 { count } else { count.wrapping_mul(stride) });
}

/// Larger buffers hold bones and the like, which are new each time.
const MOST_KEPT: u32 = 1024;
/// Sends `size` bytes of numbers to the graphics card, if they are not those of the last time, which are behind them.
/// `is_kept` says whether these are there.
///
/// # Safety
/// `data` must have twice `size` bytes, and `buffer` be of that size.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_buffers_send(context: Object, buffer: Object, data: *mut u8, size: u32, is_kept: &mut bool) -> Answer {
    let n = size as usize;
    if *is_kept && size <= MOST_KEPT && slice::from_raw_parts(data, n) == slice::from_raw_parts(data.add(n), n) {
        return 0;
    }
    *is_kept = false;
    match map_anew(context, buffer) {
        Ok(to) => copy_nonoverlapping(data, to, n),
        Err(answer) => return answer,
    }
    if size <= MOST_KEPT {
        *is_kept = true;
        copy_nonoverlapping(data, data.add(n), n);
    }
    0
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_as_in_dx11() {
        let mut s = Stream { buffer: null_mut(), size: 1000, position: 280, discards: 3 };
        assert_eq!((place(&s, 4, 28), place(&s, 24, 28), place(&s, 219, 0)), ((false, 11), (true, 0), (false, 280)));
        s.position = s.size;
        assert_eq!((place(&s, 1, 0), place(&s, 1, 28)), ((true, 0), (true, 0)));
    }
}

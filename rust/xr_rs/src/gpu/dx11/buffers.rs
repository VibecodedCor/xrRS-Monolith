//! Buffers of the graphics card: making them, the two that are filled anew each frame, and the numbers for shaders.
//!
//! X-Ray had this in `dx10BufferUtils.cpp`, `R_DStreams.cpp` and `dx10ConstantBuffer.cpp`.

use super::context::{Functions, Object};
use super::objects::{Answer, BufferDesc, Contents, Device1};
use core::ptr::{copy_nonoverlapping, null, null_mut};
use core::slice;

/// `D3D11_MAP_WRITE_DISCARD`: what was in it is not needed any more
const FRESH: u32 = 4;
/// `D3D11_MAP_WRITE_NO_OVERWRITE`: only parts are written that nothing drawn before needs
const ADD: u32 = 5;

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

pub fn describe(kind: Kind, size: u32) -> BufferDesc {
    let bind = match kind {
        Kind::Vertices | Kind::FrameVertices => 1, // D3D11_BIND_VERTEX_BUFFER
        Kind::Indices | Kind::FrameIndices => 2,   // D3D11_BIND_INDEX_BUFFER
        Kind::Numbers => 4,                        // D3D11_BIND_CONSTANT_BUFFER
    };
    let (usage, cpu_access) = match kind {
        Kind::Vertices | Kind::Indices => (0, 0), // D3D11_USAGE_DEFAULT
        _ => (2, 0x10000),                        // D3D11_USAGE_DYNAMIC, D3D11_CPU_ACCESS_WRITE
    };
    BufferDesc { size, usage, bind, cpu_access, misc: 0, stride: 0 }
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

/// What locking a [`Stream`] does
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Plan {
    /// How it is mapped
    pub map: u32,
    /// For the caller, in vertices or indices
    pub offset: u32,
    /// Where to write, in bytes
    pub at: u32,
    pub position: u32,
    pub discards: u32,
}

/// Where `count` vertices of `stride` bytes go in a buffer of `size` bytes, used up to `position`: whether it is full, so
/// that they go to the front, their number there, and the same in bytes
fn vertices(size: u32, position: u32, count: u32, stride: u32) -> (bool, u32, u32) {
    let vertices = |bytes: u32| bytes.checked_div(stride).unwrap_or(0);
    let next = vertices(position).wrapping_add(1);
    let is_full = count.wrapping_add(next) >= vertices(size);
    let offset = if is_full { 0 } else { next };
    (is_full, offset, offset.wrapping_mul(stride))
}

/// The same for indices of two bytes. `position` is in indices.
fn indices(size: u32, position: u32, count: u32) -> (bool, u32, u32) {
    let is_full = count.wrapping_add(position).wrapping_mul(2) >= size;
    let position = if is_full { 0 } else { position };
    (is_full, position, position)
}

impl Stream {
    /// `stride`: bytes of a vertex, 0 for indices
    pub fn plan(&self, count: u32, stride: u32) -> Plan {
        let (is_full, offset, position) =
            if stride == 0 { indices(self.size, self.position, count) } else { vertices(self.size, self.position, count, stride) };
        Plan {
            map: if is_full { FRESH } else { ADD },
            offset,
            at: offset.wrapping_mul(if stride == 0 { 2 } else { stride }),
            position,
            discards: self.discards.wrapping_add(is_full as u32),
        }
    }
}

pub unsafe fn functions<'a>(context: Object) -> &'a Functions {
    &**context.cast::<*const Functions>()
}

/// All of a buffer for writing. What was there is gone.
///
/// # Safety
/// The buffer must be one of `context`'s device, and not locked.
pub unsafe fn map_anew(context: Object, buffer: Object) -> Result<*mut u8, Answer> {
    map(context, buffer, FRESH)
}
/// All of a flat picture for writing, and how many bytes a row has. What was there is gone.
///
/// # Safety
/// The picture must be one of `context`'s device that can be written to, and not locked.
pub unsafe fn map_picture(context: Object, picture: Object) -> Result<(*mut u8, u32), Answer> {
    let mut mapped = Contents { data: null(), row: 0, slice: 0 };
    let answer = (functions(context).Map)(context, picture, 0, FRESH, 0, (&raw mut mapped).cast());
    if answer < 0 { Err(answer) } else { Ok((mapped.data.cast_mut().cast(), mapped.row)) }
}
/// # Safety
/// After [`map_picture`]
pub unsafe fn unmap(context: Object, picture: Object) {
    (functions(context).Unmap)(context, picture, 0);
}
/// Null if Direct3D refuses
unsafe fn map(context: Object, buffer: Object, how: u32) -> Result<*mut u8, Answer> {
    let mut mapped = Contents { data: null(), row: 0, slice: 0 };
    let answer = (functions(context).Map)(context, buffer, 0, how, 0, (&raw mut mapped).cast());
    if answer < 0 { Err(answer) } else { Ok(mapped.data.cast_mut().cast()) }
}

/// # Safety
/// `device` must be one of Direct3D 11, and `data` null or `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_buffers_make(device: Device1, kind: Kind, size: u32, data: *const u8, to: &mut Object) -> Answer {
    let contents = Contents { data: data.cast(), row: 0, slice: 0 };
    device.CreateBuffer(&describe(kind, size), if data.is_null() { null() } else { &contents }, to)
}

/// Two triangles for every four vertices, and that eight times over all vertices a number of 16 bits can name
fn quads() -> Vec<u16> {
    (0..4 * 4096 * 8u32).flat_map(|quad| [0, 1, 2, 3, 2, 1].map(|corner| (quad * 4 + corner) as u16)).collect()
}

/// # Safety
/// `device` must be one of Direct3D 11.
pub unsafe fn make_quads(device: Device1, to: &mut Object) -> Answer {
    let quads = quads();
    xr_rs_buffers_make(device, Kind::Indices, size_of_val(&*quads) as u32, quads.as_ptr().cast(), to)
}

/// Room for `count` vertices or indices. The caller writes there and calls [`unlock`]. Null if Direct3D
/// refuses.
///
/// # Safety
/// The buffer must be one of `context`'s device, and not locked.
pub unsafe fn lock(stream: &mut Stream, context: Object, count: u32, stride: u32, offset: &mut u32) -> *mut u8 {
    let plan = stream.plan(count, stride);
    stream.position = plan.position;
    stream.discards = plan.discards;
    *offset = plan.offset;
    map(context, stream.buffer, plan.map).map_or(null_mut(), |p| p.wrapping_add(plan.at as usize))
}

/// `count`: as many as were written, which may be fewer.
///
/// # Safety
/// After [`lock`]
pub unsafe fn unlock(stream: &mut Stream, context: Object, count: u32, stride: u32) {
    stream.position = stream.position.wrapping_add(if stride == 0 { count } else { count.wrapping_mul(stride) });
    (functions(context).Unmap)(context, stream.buffer, 0);
}

/// Larger buffers hold bones and the like, which are new each time.
const MOST_KEPT: u32 = 1024;

/// What was sent last, behind the numbers themselves. For each thing some numbers are written that the next step puts
/// back, so it is worth to look.
unsafe fn is_sent(data: *const u8, size: u32, is_kept: bool) -> bool {
    let n = size as usize;
    is_kept && size <= MOST_KEPT && slice::from_raw_parts(data, n) == slice::from_raw_parts(data.add(n), n)
}

/// `dx10ConstantBuffer::Flush`: sends `size` bytes of numbers to the graphics card, if they are not those of the last time.
/// `is_kept` says whether these are there. Gives what Direct3D says.
///
/// # Safety
/// `data` must have twice `size` bytes, and `buffer` be of that size.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_buffers_send(context: Object, buffer: Object, data: *mut u8, size: u32, is_kept: &mut bool) -> Answer {
    if is_sent(data, size, *is_kept) {
        return 0;
    }
    let n = size as usize;
    let to = match map(context, buffer, FRESH) {
        Ok(to) => to,
        Err(answer) => {
            *is_kept = false;
            return answer;
        }
    };
    copy_nonoverlapping(data, to, n);
    (functions(context).Unmap)(context, buffer, 0);
    *is_kept = size <= MOST_KEPT;
    if *is_kept {
        copy_nonoverlapping(data, data.add(n), n);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quads_as_in_the_engine() {
        const TRIANGLES: usize = 4 * (4096 * 8);
        let (mut indices, mut count) = (Vec::new(), 0);
        for _ in 0..TRIANGLES {
            indices.extend([0, 1, 2, 3, 2, 1].map(|i| (count + i) as u16));
            count += 4;
        }
        let ours = quads();
        assert_eq!((ours.len(), ours[6 * 16383..6 * 16385].to_vec()), (786_432, vec![65532, 65533, 65534, 65535, 65534, 65533, 0, 1, 2, 3, 2, 1]));
        assert!(ours == indices);
    }

    #[test]
    fn layouts_and_places() {
        assert_eq!((size_of::<BufferDesc>(), size_of::<Stream>()), (24, 24));
        assert_eq!(describe(Kind::FrameIndices, 9), BufferDesc { size: 9, usage: 2, bind: 2, cpu_access: 0x10000, misc: 0, stride: 0 });
        let mut s = Stream { buffer: null_mut(), size: 1000, position: 280, discards: 3 };
        assert_eq!(s.plan(4, 28), Plan { map: ADD, offset: 11, at: 308, position: 308, discards: 3 });
        assert_eq!(s.plan(24, 28), Plan { map: FRESH, offset: 0, at: 0, position: 0, discards: 4 });
        assert_eq!(s.plan(219, 0), Plan { map: ADD, offset: 280, at: 560, position: 280, discards: 3 });
        s.position = s.size; // Flush()
        assert_eq!((s.plan(1, 0).map, s.plan(1, 28).map), (FRESH, FRESH));
    }

    #[test]
    fn numbers_that_were_sent() {
        let mut data = [1, 2, 3, 4, 1, 2, 3, 4];
        unsafe {
            assert!(is_sent(data.as_ptr(), 4, true) && !is_sent(data.as_ptr(), 4, false));
            data[3] = 5;
            assert!(!is_sent(data.as_ptr(), 4, true));
        }
    }
}

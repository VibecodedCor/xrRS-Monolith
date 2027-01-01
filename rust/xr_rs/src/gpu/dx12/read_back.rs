//! Copies in the computer's memory of what the graphics card made.

use super::card::Owned;
use super::card_memory::pixel_bytes;
use super::gpu::gpu;
use super::line;
use super::memory::{Buffer, Place};
use super::objects::{Answer, Device1, Object};
use super::thing::{self, Body};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

/// `E_INVALIDARG`
const WRONG: Answer = 0x8007_0057_u32 as i32;

/// What is there: its begin, and the bytes of a row
#[derive(Clone, Copy)]
pub struct Memory {
    pub data: *const u8,
    pub row: u32,
}
/// What reading a copy gives
pub enum Read {
    NotYet,
    Lost,
    There(Memory),
}
/// What a flat picture is like
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub size: [u32; 2],
    /// `DXGI_FORMAT`
    pub format: u32,
    /// Of MSAA
    pub samples: u32,
}
/// # Safety
/// For all of these: the objects are living ones, and of the kind that it says.
pub unsafe fn look(picture: Object) -> Look {
    thing::picture(picture).map_or(Look { size: [0; 2], format: 0, samples: 1 }, |p| Look { size: [p.form.size[0], p.form.size[1]], format: p.form.format, samples: p.form.samples })
}

/// Direct3D 12 wants each row at a multiple of 256.
fn row(width: u32, format: u32) -> u32 {
    (width * pixel_bytes(format)).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT)
}
/// How a flat picture with one size lies in the memory for it
pub fn place([width, height]: [u32; 2], format: u32) -> D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
    let footprint = D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT(format as i32), Width: width, Height: height, Depth: 1, RowPitch: row(width, format) };
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: footprint }
}

/// Room for a copy of so many bytes of a buffer
/// # Safety
/// See [`look`]
pub unsafe fn for_bytes(_device: Device1, size: u32) -> Option<Owned> {
    Some(Owned(thing::new(Body::Buffer(Buffer::back(size).ok()?))))
}
/// Room for a copy of a part of a picture. Its rows are as long as those of a part of this width.
/// # Safety
/// See [`look`]
pub unsafe fn for_pixels(_device: Device1, [width, height]: [u32; 2], format: u32) -> Option<Owned> {
    let row = row(width, format);
    if row == 0 {
        return None;
    }
    let mut buffer = Buffer::back(row * height).ok()?;
    buffer.stride = row;
    Some(Owned(thing::new(Body::Buffer(buffer))))
}
/// Room for a copy of all of this picture
/// # Safety
/// See [`look`]
pub unsafe fn for_picture(device: Device1, picture: Object) -> Result<Owned, Answer> {
    let look = look(picture);
    for_pixels(device, look.size, look.format).ok_or(WRONG)
}

unsafe fn there(copy: Object) -> Option<(Memory, u64)> {
    let buffer = thing::buffer(copy)?;
    let Place::Back(_, data, batch) = &buffer.place else { return None };
    Some((Memory { data: *data, row: buffer.stride }, batch.get()))
}
/// What is in a copy. Waits until the graphics card is done with it.
/// # Safety
/// See [`look`]. [`end`] follows when it has been read.
pub unsafe fn wait(context: Object, copy: Object) -> Result<Memory, Answer> {
    let (memory, batch) = there(copy).ok_or(WRONG)?;
    if batch >= gpu().draws.now() {
        line::line(context).finish();
    }
    gpu().draws.wait(batch).map_err(|e| e.code().0)?;
    Ok(memory)
}
/// The same, but never waits
/// # Safety
/// See [`wait`]
pub unsafe fn ask(_context: Object, copy: Object) -> Read {
    match there(copy) {
        Some((memory, batch)) if gpu().draws.done() >= batch => Read::There(memory),
        Some(_) => Read::NotYet,
        None => Read::Lost,
    }
}
/// # Safety
/// After [`wait`] or [`ask`]
pub unsafe fn end(_context: Object, _copy: Object) {}

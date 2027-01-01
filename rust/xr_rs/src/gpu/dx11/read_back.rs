//! Copies in the computer's memory of what the graphics card made.

use super::buffers::functions;
use super::card::Owned;
use super::objects::{Answer, BufferDesc, Contents, Device1, Object, Texture2d, Texture2dDesc};
use core::ptr::null;

const STAGING: u32 = 3; // D3D11_USAGE_STAGING
const CPU_READ: u32 = 0x2_0000; // D3D11_CPU_ACCESS_READ
const MAP_READ: u32 = 1; // D3D11_MAP_READ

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

unsafe fn describe(picture: Object) -> Texture2dDesc {
    let mut desc = Texture2dDesc::default();
    Texture2d(picture).GetDesc(&mut desc);
    desc
}
/// # Safety
/// For all of these: the objects are living ones of one graphics card, and of the kind that it says.
pub unsafe fn look(picture: Object) -> Look {
    let desc = describe(picture);
    Look { size: [desc.width, desc.height], format: desc.format, samples: desc.samples[0] }
}

/// Room for a copy of so many bytes of a buffer
/// # Safety
/// See [`look`]
pub unsafe fn for_bytes(device: Device1, size: u32) -> Option<Owned> {
    let desc = BufferDesc { size, usage: STAGING, cpu_access: CPU_READ, ..Default::default() };
    Owned::make(|to| device.CreateBuffer(&desc, null(), to))
}
/// Room for a copy of a part of a picture
/// # Safety
/// See [`look`]
pub unsafe fn for_pixels(device: Device1, [width, height]: [u32; 2], format: u32) -> Option<Owned> {
    let desc = Texture2dDesc { width, height, mips: 1, slices: 1, format, samples: [1, 0], usage: STAGING, cpu_access: CPU_READ, ..Default::default() };
    Owned::make(|to| device.CreateTexture2D(&desc, null(), to))
}
/// Room for a copy of all of this picture
/// # Safety
/// See [`look`]
pub unsafe fn for_picture(device: Device1, picture: Object) -> Result<Owned, Answer> {
    let desc = Texture2dDesc { usage: STAGING, bind: 0, cpu_access: CPU_READ, misc: 0, ..describe(picture) };
    let mut copy = core::ptr::null_mut();
    let answer = device.CreateTexture2D(&desc, null(), &mut copy);
    if answer < 0 { Err(answer) } else { Ok(Owned(copy)) }
}

unsafe fn map(context: Object, copy: Object, flags: u32) -> Result<Memory, Answer> {
    let mut to = Contents { data: null(), row: 0, slice: 0 };
    let answer = (functions(context).Map)(context, copy, 0, MAP_READ, flags, (&raw mut to).cast());
    if answer < 0 { Err(answer) } else { Ok(Memory { data: to.data.cast(), row: to.row }) }
}
/// What is in a copy. Waits until the graphics card is done with it.
/// # Safety
/// See [`look`]. [`end`] follows when it has been read.
pub unsafe fn wait(context: Object, copy: Object) -> Result<Memory, Answer> {
    map(context, copy, 0)
}
/// The same, but never waits
/// # Safety
/// See [`wait`]
pub unsafe fn ask(context: Object, copy: Object) -> Read {
    const DO_NOT_WAIT: u32 = 0x10_0000; // D3D11_MAP_FLAG_DO_NOT_WAIT
    const STILL_DRAWING: Answer = 0x887A_000A_u32 as i32; // DXGI_ERROR_WAS_STILL_DRAWING
    match map(context, copy, DO_NOT_WAIT) {
        Ok(memory) => Read::There(memory),
        Err(STILL_DRAWING) => Read::NotYet,
        Err(_) => Read::Lost,
    }
}
/// # Safety
/// After [`wait`] or [`ask`]
pub unsafe fn end(context: Object, copy: Object) {
    (functions(context).Unmap)(context, copy, 0);
}

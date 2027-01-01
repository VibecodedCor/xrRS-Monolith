//! Buffers that shaders read row by row.

use super::card::{Card, Owned};
use super::objects::{BufferDesc, Device1, UnorderedViewDesc, ViewDesc};
use core::ptr::null;

const FOR_SHADERS: u32 = 8; // D3D11_BIND_SHADER_RESOURCE
const BUFFER: u32 = 1; // both of D3D11_SRV_DIMENSION and D3D11_UAV_DIMENSION

/// What [`Rows`] are to be
#[derive(Clone, Copy)]
pub struct Form {
    pub rows: u32,
    /// Whole numbers
    pub whole: bool,
    /// By compute shaders
    pub written: bool,
    /// Compute shaders take their count from it.
    pub counts: bool,
}
/// Rows of four numbers: the buffer, how shaders see it, and how compute shaders write to it: as rows, and a buffer of whole numbers
/// also one by one
pub struct Rows {
    // In the order in which they go
    pub written: Option<Owned>,
    pub each: Option<Owned>,
    pub view: Owned,
    pub buffer: Owned,
}
impl Rows {
    /// None if Direct3D refuses
    pub fn new(card: &Card, form: &Form) -> Option<Self> {
        const ROW: u32 = 16;
        const UNORDERED_ACCESS: u32 = 128;
        const DRAW_INDIRECT: u32 = 16;
        const RGBA32_FLOAT: u32 = 2;
        const RGBA32_UINT: u32 = 3;
        const R32_UINT: u32 = 42;

        let format = if form.whole { RGBA32_UINT } else { RGBA32_FLOAT };
        let device = card.device;
        let desc = BufferDesc {
            size: form.rows * ROW,
            bind: FOR_SHADERS | if form.written { UNORDERED_ACCESS } else { 0 },
            misc: if form.counts { DRAW_INDIRECT } else { 0 },
            ..Default::default()
        };
        // Safe: the card is alive, and the views have the form of the buffer.
        let buffer = Owned::make(|to| unsafe { device.CreateBuffer(&desc, null(), to) })?;
        let desc = ViewDesc { format, dimension: BUFFER, place: [0, form.rows, 0, 0] };
        let view = Owned::make(|to| unsafe { device.CreateShaderResourceView(buffer.0, &desc, to) })?;
        let written_as = |format, count| {
            let desc = UnorderedViewDesc { format, dimension: BUFFER, place: [0, count, 0] };
            Owned::make(|to| unsafe { device.CreateUnorderedAccessView(buffer.0, &desc, to) })
        };
        let written = if form.written { Some(written_as(format, form.rows)?) } else { None };
        let each = if form.written && form.whole { Some(written_as(R32_UINT, form.rows * 4)?) } else { None };
        Some(Self { written, each, view, buffer })
    }
}

/// So many things of any size in a row, written anew by the processor all the time
pub struct Things {
    // In the order in which they go
    pub view: Owned,
    pub buffer: Owned,
}
impl Things {
    /// None if Direct3D refuses
    /// # Safety
    /// The device is there.
    pub unsafe fn new(device: Device1, count: u32, size: u32) -> Option<Self> {
        // D3D11_USAGE_DYNAMIC, _CPU_ACCESS_WRITE and _RESOURCE_MISC_BUFFER_STRUCTURED
        let desc = BufferDesc { size: count * size, usage: 2, bind: FOR_SHADERS, cpu_access: 0x1_0000, misc: 0x40, stride: size };
        let buffer = Owned::make(|to| device.CreateBuffer(&desc, null(), to))?;
        // From the first one on
        let desc = ViewDesc { format: 0, dimension: BUFFER, place: [0, count, 0, 0] };
        let view = Owned::make(|to| device.CreateShaderResourceView(buffer.0, &desc, to))?;
        Some(Self { view, buffer })
    }
}

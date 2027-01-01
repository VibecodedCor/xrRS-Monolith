//! Buffers that shaders read row by row.

use super::card::{Card, Owned};
use super::gpu::gpu;
use super::heaps;
use super::memory::Buffer;
use super::objects::{Device1, Object};
use super::picture::{View, Way};
use super::thing::{self, Body, Held};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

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
    pub fn new(_card: &Card, form: &Form) -> Option<Self> {
        const ROW: u32 = 16;
        let format = if form.whole { DXGI_FORMAT_R32G32B32A32_UINT } else { DXGI_FORMAT_R32G32B32A32_FLOAT };
        let flags = if form.written { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE };
        // SAFETY: the graphics card is there, and the views have the form of the buffer.
        unsafe {
            let buffer = Buffer::own(form.rows * ROW, None, flags).ok()?;
            let (resource, _) = buffer.resource();
            let buffer = Owned(thing::new(Body::Buffer(buffer)));
            let view_of = |object: Object, way, format: DXGI_FORMAT| Owned(thing::new(Body::View(View { of: Held::new(object), way, mips: 0..1, format: format.0 as u32 })));
            let slot = heaps::view();
            let mut desc = D3D12_SHADER_RESOURCE_VIEW_DESC { Format: format, ViewDimension: D3D12_SRV_DIMENSION_BUFFER, Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, ..Default::default() };
            desc.Anonymous.Buffer = D3D12_BUFFER_SRV { NumElements: form.rows, ..Default::default() };
            gpu().device.CreateShaderResourceView(&resource, Some(&desc), slot.at);
            let view = view_of(buffer.0, Way::Seen(slot), format);
            let written_as = |format, count| {
                let slot = heaps::view();
                let mut desc = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: format, ViewDimension: D3D12_UAV_DIMENSION_BUFFER, ..Default::default() };
                desc.Anonymous.Buffer = D3D12_BUFFER_UAV { NumElements: count, ..Default::default() };
                gpu().device.CreateUnorderedAccessView(&resource, None, Some(&desc), slot.at);
                view_of(buffer.0, Way::Written(slot), format)
            };
            let written = form.written.then(|| written_as(format, form.rows));
            let each = (form.written && form.whole).then(|| written_as(DXGI_FORMAT_R32_UINT, form.rows * 4));
            Some(Self { written, each, view, buffer })
        }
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
    pub unsafe fn new(_device: Device1, count: u32, size: u32) -> Option<Self> {
        let buffer = Owned(thing::new(Body::Buffer(Buffer::moving(count * size, size).ok()?)));
        let view = View { of: Held::new(buffer.0), way: Way::SeenMoving { count, size }, mips: 0..1, format: 0 };
        Some(Self { view: Owned(thing::new(Body::View(view))), buffer })
    }
}

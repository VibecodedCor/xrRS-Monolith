//! Buffers that shaders read row by row.

use super::card::{Card, Owned};
use super::gpu::gpu;
use super::heaps;
use super::memory::Buffer;
use super::objects::Device1;
use super::picture::{LookAtRows, View, Way};
use super::thing::{self, Body, Held};
use ash::vk;
use core::sync::atomic::AtomicU64;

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
    /// None if Vulkan refuses
    pub fn new(_card: &Card, form: &Form) -> Option<Self> {
        const ROW: u32 = 16;
        let format = if form.whole { vk::Format::R32G32B32A32_UINT } else { vk::Format::R32G32B32A32_SFLOAT };
        // SAFETY: the graphics card is there, and the views have the form of the buffer.
        unsafe {
            let buffer = Buffer::own(form.rows * ROW, None, true).ok()?;
            let (resource, _) = buffer.resource();
            let buffer = Owned(thing::new(Body::Buffer(buffer)));
            let look = |format, is_written| {
                let info = vk::BufferViewCreateInfo::default().buffer(resource).format(format).range(vk::WHOLE_SIZE);
                let look = LookAtRows(gpu().device.create_buffer_view(&info, None).ok()?);
                let slot = heaps::rows(look.0, is_written);
                let way = if is_written { Way::WrittenRows { slot, _look: look } } else { Way::SeenRows { slot, _look: look } };
                Some(Owned(thing::new(Body::View(View { of: Held::new(buffer.0), way, mips: 0..1, format: 0, read_by: AtomicU64::new(0) }))))
            };
            let view = look(format, false)?;
            let written = if form.written { Some(look(format, true)?) } else { None };
            let each = if form.written && form.whole { Some(look(vk::Format::R32_UINT, true)?) } else { None };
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
    /// None if Vulkan refuses
    /// # Safety
    /// The device is there.
    pub unsafe fn new(_device: Device1, count: u32, size: u32) -> Option<Self> {
        let buffer = Owned(thing::new(Body::Buffer(Buffer::moving(count * size, size).ok()?)));
        let view = View { of: Held::new(buffer.0), way: Way::SeenMoving, mips: 0..1, format: 0, read_by: AtomicU64::new(0) };
        Some(Self { view: Owned(thing::new(Body::View(view))), buffer })
    }
}

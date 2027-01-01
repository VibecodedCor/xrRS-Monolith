//! Pictures on the graphics card, what each of their sizes is used for now, and the ways to look at them.

use super::formats;
use super::gpu::{gpu, Result};
use super::heaps::{self, Slot};
use super::line::State;
use super::memory::{bytes, Gone, Piece, Room, Who};
use super::objects::Object;
use super::thing::{self, Held};
use ash::vk;
use core::cell::{Cell, UnsafeCell};
use core::sync::atomic::AtomicU64;
use vk::ImageViewType as Kind;

/// What a picture is asked to be
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Form {
    /// The last one is 1 if it is not deep
    pub size: [u32; 3],
    /// A row of pixels
    pub is_row: bool,
    pub is_deep: bool,
    /// Six for each cube
    pub slices: u32,
    pub is_cube: bool,
    /// 0: all
    pub mips: u32,
    /// `DXGI_FORMAT`
    pub format: u32,
    pub samples: u32,
    pub is_target: bool,
    pub is_depth: bool,
    pub is_written: bool,
    /// Shaders look at it.
    pub is_seen: bool,
}
impl Form {
    pub const FLAT: Self =
        Self { size: [1; 3], is_row: false, is_deep: false, slices: 1, is_cube: false, mips: 1, format: 28, samples: 1, is_target: false, is_depth: false, is_written: false, is_seen: true };
    pub fn all_mips(&self) -> u32 {
        32 - self.size.iter().max().unwrap().leading_zeros()
    }
    /// Without the smaller sizes
    pub fn layers(&self) -> u32 {
        if self.is_deep { 1 } else { self.slices }
    }
    pub fn size_of(&self, mip: u32) -> vk::Extent3D {
        let [width, height, depth] = self.size.map(|side| (side >> mip).max(1));
        vk::Extent3D { width, height, depth }
    }
    /// How a size of it lies in memory without gaps: the bytes of a row, the rows, the slices
    pub fn rows(&self, mip: u32) -> [usize; 3] {
        let ((side, bytes), size) = (formats::block(self.format), self.size_of(mip));
        [(size.width.div_ceil(side) * bytes) as usize, size.height.div_ceil(side) as usize, size.depth as usize]
    }
}
/// Pixels in the memory of the processor: from one row, and from one slice, to the next
#[derive(Clone, Copy)]
pub struct Pixels {
    pub data: *const u8,
    pub row: usize,
    pub slice: usize,
}

pub struct Picture {
    pub image: vk::Image,
    room: Cell<Option<Room>>,
    pub form: Form,
    pub format: vk::Format,
    pub aspect: vk::ImageAspectFlags,
    /// Of each size. Only the thread that draws looks here.
    states: UnsafeCell<Vec<State>>,
    /// Shaders can read all of them now. Most pictures of a level always are so.
    is_all_seen: Cell<bool>,
    /// Where the processor writes now
    pub writes: Cell<Option<Piece>>,
}

impl Picture {
    /// `data`: for each slice all its mips, or nothing, and then it is all zeros
    pub unsafe fn new(mut form: Form, data: &[Pixels]) -> Result<Self> {
        use vk::ImageUsageFlags as Use;
        if form.mips == 0 {
            form.mips = form.all_mips();
        }
        let format = formats::of(form.format, gpu().has.depth_24);
        let mut what = Use::TRANSFER_SRC | Use::TRANSFER_DST;
        for (is, flag) in [(form.is_seen, Use::SAMPLED), (form.is_target, Use::COLOR_ATTACHMENT), (form.is_depth, Use::DEPTH_STENCIL_ATTACHMENT), (form.is_written, Use::STORAGE)] {
            if is {
                what |= flag;
            }
        }
        let mut flags = vk::ImageCreateFlags::empty();
        if form.is_cube {
            flags |= vk::ImageCreateFlags::CUBE_COMPATIBLE;
        }
        if form.is_deep && form.is_target {
            flags |= vk::ImageCreateFlags::TYPE_2D_ARRAY_COMPATIBLE; // all of its slices are drawn to at once
        }
        let info = vk::ImageCreateInfo::default()
            .flags(flags)
            .image_type(if form.is_row { vk::ImageType::TYPE_1D } else if form.is_deep { vk::ImageType::TYPE_3D } else { vk::ImageType::TYPE_2D })
            .format(format)
            .extent(form.size_of(0))
            .mip_levels(form.mips)
            .array_layers(form.layers())
            .samples(vk::SampleCountFlags::from_raw(form.samples.max(1)))
            .usage(what);
        // The checks would say so too, but without them a wrong one may take the driver down.
        gpu().instance.get_physical_device_image_format_properties(gpu().physical, format, info.image_type, info.tiling, what, flags)?;
        let device = &gpu().device;
        let image = device.create_image(&info, None)?;
        let mut alone = vk::MemoryDedicatedRequirements::default();
        let mut need = vk::MemoryRequirements2::default().push_next(&mut alone);
        device.get_image_memory_requirements2(&vk::ImageMemoryRequirementsInfo2::default().image(image), &mut need);
        let need = need.memory_requirements;
        // Only some: Windows gives no more than about 4000 pieces of memory, and a level has many textures.
        let is_alone = alone.requires_dedicated_allocation != 0 || alone.prefers_dedicated_allocation != 0 && need.size > 1 << 20 && (form.is_target || form.is_depth || form.is_written);
        let room = match gpu().memory.take(&need, Who::Card, true, is_alone.then(|| vk::MemoryDedicatedAllocateInfo::default().image(image))) {
            Ok(room) => room,
            Err(e) => {
                device.destroy_image(image, None);
                return Err(e);
            }
        };
        device.bind_image_memory(image, room.memory, room.offset)?;
        let states = UnsafeCell::new(vec![State::SEEN; form.mips as usize]);
        let new = Self { image, room: Cell::new(Some(room)), form, format, aspect: formats::aspect(format), states, is_all_seen: Cell::new(true), writes: Cell::new(None) };
        if data.is_empty() { new.fill_zeros()? } else { new.load(data)? }
        Ok(new)
    }
    pub fn whole(&self) -> vk::ImageSubresourceRange {
        vk::ImageSubresourceRange { aspect_mask: self.aspect, base_mip_level: 0, level_count: vk::REMAINING_MIP_LEVELS, base_array_layer: 0, layer_count: vk::REMAINING_ARRAY_LAYERS }
    }
    pub fn layers_of(&self, mip: u32) -> vk::ImageSubresourceLayers {
        vk::ImageSubresourceLayers { aspect_mask: self.aspect, mip_level: mip, base_array_layer: 0, layer_count: self.form.layers() }
    }
    /// The memory has what somebody else left there, and Direct3D 11 never shows that.
    unsafe fn fill_zeros(&self) -> Result<()> {
        let (image, whole) = (self.image, self.whole());
        let can_clear = formats::block(self.form.format).0 == 1 && self.form.format != 67;
        gpu().upload(0, None, |device, list| {
            if can_clear {
                barriers(device, list, &[changes(image, whole, State::NEW, State::TO)]);
                if self.aspect == vk::ImageAspectFlags::COLOR {
                    device.cmd_clear_color_image(list, image, State::TO.layout, &vk::ClearColorValue::default(), &[whole]);
                } else {
                    device.cmd_clear_depth_stencil_image(list, image, State::TO.layout, &vk::ClearDepthStencilValue::default(), &[whole]);
                }
            }
            barriers(device, list, &[changes(image, whole, if can_clear { State::TO } else { State::NEW }, State::SEEN)]);
        })
    }
    unsafe fn load(&self, data: &[Pixels]) -> Result<()> {
        let (form, mut size) = (&self.form, 0u64);
        let places: Vec<u64> = (0..data.len())
            .map(|i| {
                let at = size.next_multiple_of(16);
                size = at + form.rows(i as u32 % form.mips).iter().product::<usize>() as u64;
                at
            })
            .collect();
        let piece = gpu().pieces.take(size)?;
        for (i, (from, at)) in data.iter().zip(&places).enumerate() {
            let [row, rows, slices] = form.rows(i as u32 % form.mips);
            for z in 0..slices {
                for y in 0..rows {
                    core::ptr::copy_nonoverlapping(from.data.add(z * from.slice + y * from.row), piece.to.add(*at as usize + (z * rows + y) * row), row);
                }
            }
        }
        let (of, first) = (piece.of, piece.offset);
        let parts: Vec<_> = (places.iter().enumerate())
            .map(|(i, at)| {
                let (mip, slice) = (i as u32 % form.mips, i as u32 / form.mips);
                let to = vk::ImageSubresourceLayers { aspect_mask: self.aspect, mip_level: mip, base_array_layer: slice, layer_count: 1 };
                vk::BufferImageCopy { buffer_offset: first + at, image_subresource: to, image_extent: form.size_of(mip), ..Default::default() }
            })
            .collect();
        let (image, whole) = (self.image, self.whole());
        gpu().upload(size, Some(piece), |device, list| {
            barriers(device, list, &[changes(image, whole, State::NEW, State::TO)]);
            device.cmd_copy_buffer_to_image(list, of, image, State::TO.layout, &parts);
            barriers(device, list, &[changes(image, whole, State::TO, State::SEEN)]);
        })
    }
    /// These mips are to be in this state. Only the thread that draws
    pub unsafe fn want(&self, mips: core::ops::Range<u32>, state: State, to: &mut Vec<vk::ImageMemoryBarrier2<'static>>) {
        if state == State::SEEN && self.is_all_seen.get() {
            return;
        }
        let states = &mut *self.states.get();
        let mut mip = mips.start;
        let end = mips.end.min(self.form.mips);
        while mip < end {
            let before = states[mip as usize];
            let first = mip;
            while mip < end && states[mip as usize] == before {
                states[mip as usize] = state;
                mip += 1;
            }
            if before != state {
                let part = vk::ImageSubresourceRange { base_mip_level: first, level_count: mip - first, ..self.whole() };
                to.push(changes(self.image, part, before, state));
            }
        }
        self.is_all_seen.set(states.iter().all(|s| *s == State::SEEN));
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        gpu().retire(Gone::Picture(self.image, self.room.take().unwrap()));
        if let Some(piece) = self.writes.take() {
            gpu().retire(piece);
        }
    }
}

pub fn changes(image: vk::Image, part: vk::ImageSubresourceRange, from: State, to: State) -> vk::ImageMemoryBarrier2<'static> {
    vk::ImageMemoryBarrier2::default()
        .image(image)
        .subresource_range(part)
        .old_layout(from.layout)
        .new_layout(to.layout)
        .src_stage_mask(from.stages)
        .src_access_mask(from.access & State::WRITES)
        .dst_stage_mask(to.stages)
        .dst_access_mask(to.access)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
}
pub unsafe fn barriers(device: &ash::Device, list: vk::CommandBuffer, all: &[vk::ImageMemoryBarrier2]) {
    device.cmd_pipeline_barrier2(list, &vk::DependencyInfo::default().image_memory_barriers(all));
}

// ---- looking at them ----

/// Goes when the graphics card is done with it.
pub struct Look(pub vk::ImageView);
impl Drop for Look {
    fn drop(&mut self) {
        gpu().retire(Gone::Look(self.0));
    }
}
pub struct LookAtRows(pub vk::BufferView);
impl Drop for LookAtRows {
    fn drop(&mut self) {
        gpu().retire(Gone::Rows(self.0));
    }
}
pub enum Way {
    /// By shaders: its place, and the kind of picture that they have to take it for, as [`Word::Seen`](super::translate::Word) says it
    Seen { slot: Slot, dimension: u8, _look: Look },
    SeenRows { slot: Slot, _look: LookAtRows },
    /// By shaders, things in a buffer that moves
    SeenMoving,
    /// Drawn to, and how many slices at once
    Target(Look, u32),
    Depth(Look),
    Written { slot: Slot, _look: Look },
    WrittenRows { slot: Slot, _look: LookAtRows },
}
pub struct View {
    /// The picture or buffer
    pub of: Held,
    pub way: Way,
    /// Which of its sizes
    pub mips: core::ops::Range<u32>,
    /// `DXGI_FORMAT`
    pub format: u32,
    /// The last list that said it reads this, so that it says so once
    pub read_by: AtomicU64,
}

unsafe fn look(image: vk::Image, kind: Kind, format: vk::Format, parts: vk::ComponentMapping, part: vk::ImageSubresourceRange, what: vk::ImageUsageFlags) -> Result<Look> {
    let mut what = vk::ImageViewUsageCreateInfo::default().usage(what);
    let info = vk::ImageViewCreateInfo::default().image(image).view_type(kind).format(format).components(parts).subresource_range(part).push_next(&mut what);
    Ok(Look(gpu().device.create_image_view(&info, None)?))
}
/// How shaders see all of a picture. None if they can't
pub unsafe fn seen(object: Object) -> Option<View> {
    let p = thing::picture(object)?;
    let f = &p.form;
    if !f.is_seen {
        return None;
    }
    let (kind, dimension) = if f.is_row {
        (Kind::TYPE_1D, 2)
    } else if f.is_deep {
        (Kind::TYPE_3D, 5)
    } else if f.is_cube {
        (Kind::CUBE, 6)
    } else if f.samples > 1 {
        (Kind::TYPE_2D, 4)
    } else if f.slices > 1 {
        (Kind::TYPE_2D_ARRAY, 8)
    } else {
        (Kind::TYPE_2D, 3)
    };
    let aspect = if p.aspect == vk::ImageAspectFlags::COLOR { p.aspect } else { vk::ImageAspectFlags::DEPTH };
    let layer_count = if f.is_cube { 6 } else { f.layers() };
    let part = vk::ImageSubresourceRange { aspect_mask: aspect, layer_count, ..p.whole() };
    let view = look(p.image, kind, p.format, formats::parts(f.format), part, vk::ImageUsageFlags::SAMPLED).ok()?;
    Some(View { of: Held::new(object), way: Way::Seen { slot: heaps::picture(view.0, false), dimension, _look: view }, mips: 0..f.mips, format: f.format, read_by: AtomicU64::new(0) })
}
unsafe fn largest(p: &Picture, layers: u32, what: vk::ImageUsageFlags) -> Option<Look> {
    let part = vk::ImageSubresourceRange { level_count: 1, layer_count: layers, ..p.whole() };
    look(p.image, if layers > 1 { Kind::TYPE_2D_ARRAY } else { Kind::TYPE_2D }, p.format, Default::default(), part, what).ok()
}
/// Its largest size, to draw to
pub unsafe fn target(object: Object) -> Option<View> {
    let p = thing::picture(object)?;
    let layers = if p.form.is_deep { p.form.size[2] } else { p.form.slices };
    Some(View { of: Held::new(object), way: Way::Target(largest(p, layers, vk::ImageUsageFlags::COLOR_ATTACHMENT)?, layers), mips: 0..1, format: p.form.format, read_by: AtomicU64::new(0) })
}
pub unsafe fn depth(object: Object) -> Option<View> {
    let p = thing::picture(object)?;
    Some(View { of: Held::new(object), way: Way::Depth(largest(p, 1, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT)?), mips: 0..1, format: p.form.format, read_by: AtomicU64::new(0) })
}
/// Its largest size, for compute shaders to write to
pub unsafe fn written(object: Object) -> Option<View> {
    let p = thing::picture(object)?;
    let view = largest(p, 1, vk::ImageUsageFlags::STORAGE)?;
    Some(View { of: Held::new(object), way: Way::Written { slot: heaps::picture(view.0, true), _look: view }, mips: 0..1, format: p.form.format, read_by: AtomicU64::new(0) })
}

/// What shaders read where nothing is bound: zeros. By the kind of picture as machine code names it, for a shader wants the right kind of nothing
pub struct Nothing {
    seen: [Slot; 11],
    pub written: Slot,
    pub written_rows: Slot,
    pub sampler: Slot,
    /// Zeros, and their address
    pub buffer: vk::Buffer,
    pub address: u64,
    // They are never let go.
    _pictures: Vec<Picture>,
    _looks: Vec<Look>,
}
impl Nothing {
    /// Zeros for numbers of shaders
    pub const SIZE: u64 = 65536;

    pub unsafe fn new() -> Result<Self> {
        use vk::{BufferUsageFlags as Use, ImageUsageFlags as For};
        let flat = Form { slices: 6, is_cube: true, ..Form::FLAT };
        let forms = [flat, Form { is_row: true, ..Form::FLAT }, Form { is_deep: true, ..Form::FLAT }, Form { samples: 4, is_target: true, ..Form::FLAT }, Form { is_written: true, is_seen: false, ..Form::FLAT }];
        let mut pictures = vec![];
        for form in forms {
            pictures.push(Picture::new(form, &[])?);
        }
        let mut looks = vec![];
        let mut see = |of: usize, kind: Kind, layers: u32, what: For| -> Result<Slot> {
            let p: &Picture = &pictures[of];
            let new = look(p.image, kind, p.format, Default::default(), vk::ImageSubresourceRange { level_count: 1, layer_count: layers, ..p.whole() }, what)?;
            let slot = heaps::picture(new.0, what == For::STORAGE);
            looks.push(new);
            Ok(slot)
        };
        let (buffer, _room, address) = bytes(Self::SIZE, Who::Card, Use::UNIFORM_BUFFER | Use::VERTEX_BUFFER | Use::UNIFORM_TEXEL_BUFFER | Use::STORAGE_TEXEL_BUFFER)?;
        gpu().upload(0, None, |device, list| device.cmd_fill_buffer(list, buffer, 0, vk::WHOLE_SIZE, 0))?;
        let rows = |is_written| -> Result<Slot> {
            let info = vk::BufferViewCreateInfo::default().buffer(buffer).format(if is_written { vk::Format::R32_UINT } else { vk::Format::R32_SFLOAT }).range(4);
            Ok(heaps::rows(gpu().device.create_buffer_view(&info, None)?, is_written))
        };
        let s = For::SAMPLED;
        let seen = [
            see(0, Kind::TYPE_2D, 1, s)?,
            rows(false)?,
            see(1, Kind::TYPE_1D, 1, s)?,
            see(0, Kind::TYPE_2D, 1, s)?,
            see(3, Kind::TYPE_2D, 1, s)?,
            see(2, Kind::TYPE_3D, 1, s)?,
            see(0, Kind::CUBE, 6, s)?,
            see(1, Kind::TYPE_1D_ARRAY, 1, s)?,
            see(0, Kind::TYPE_2D_ARRAY, 1, s)?,
            see(3, Kind::TYPE_2D_ARRAY, 1, s)?,
            see(0, Kind::CUBE_ARRAY, 6, s)?,
        ];
        let written = see(4, Kind::TYPE_2D, 1, For::STORAGE)?;
        // As Direct3D 11 has it where nothing is bound
        let sampler = super::making::sampler(&crate::graphics::states::Sampler { filter: 0x15, address: [3; 3], mip_bias: 0.0, max_anisotropy: 1, comparison: 1, border: [0.0; 4], min_lod: 0.0, max_lod: f32::MAX });
        Ok(Self { seen, written, written_rows: rows(true)?, sampler, buffer, address, _pictures: pictures, _looks: looks })
    }
    pub fn seen(&self, dimension: u8) -> u32 {
        self.seen.get(dimension as usize).unwrap_or(&self.seen[0]).number
    }
}
// SAFETY: nobody changes it.
unsafe impl Send for Nothing {}
unsafe impl Sync for Nothing {}

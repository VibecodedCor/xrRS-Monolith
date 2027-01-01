//! Pictures on the graphics card, what state each part of one is in, and the ways to look at them.

use super::gpu::gpu;
use super::heaps::{self, Slot};
use super::memory::{committed, Piece};
use super::objects::Object;
use super::thing::{self, Held};
use core::cell::{Cell, UnsafeCell};
use windows::core::Result;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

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
    /// Depth and stencil are two planes.
    fn planes(&self) -> u32 {
        if matches!(self.format, 19..=22 | 44..=47) { 2 } else { 1 }
    }
    fn desc(&self) -> D3D12_RESOURCE_DESC {
        let mut flags = D3D12_RESOURCE_FLAG_NONE;
        if self.is_target {
            flags |= D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
        }
        if self.is_depth {
            flags |= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
            if !self.is_seen {
                flags |= D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE;
            }
        }
        if self.is_written {
            flags |= D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        }
        D3D12_RESOURCE_DESC {
            Dimension: if self.is_row {
                D3D12_RESOURCE_DIMENSION_TEXTURE1D
            } else if self.is_deep {
                D3D12_RESOURCE_DIMENSION_TEXTURE3D
            } else {
                D3D12_RESOURCE_DIMENSION_TEXTURE2D
            },
            Width: self.size[0].into(),
            Height: self.size[1],
            DepthOrArraySize: if self.is_deep { self.size[2] } else { self.slices } as u16,
            MipLevels: self.mips as u16,
            Format: DXGI_FORMAT(self.format as i32),
            SampleDesc: DXGI_SAMPLE_DESC { Count: self.samples, Quality: 0 },
            Flags: flags,
            ..Default::default()
        }
    }
}
/// Pixels in the memory of the processor: from one row, and from one slice, to the next
#[derive(Clone, Copy)]
pub struct Pixels {
    pub data: *const u8,
    pub row: usize,
    pub slice: usize,
}

pub type State = D3D12_RESOURCE_STATES;
pub const SEEN: State = D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0 | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0);

pub struct Picture {
    /// Of the window: one for each picture that the monitor gets in turn. Of all others just one
    all: UnsafeCell<Vec<ID3D12Resource>>,
    now: Cell<usize>,
    pub form: Form,
    /// Of each part (mips, slices, planes). Only the thread that draws looks here, and a window's pictures have the same one in turn.
    states: UnsafeCell<Vec<State>>,
    /// It was filled when it was made, and shaders read it: no line has to look after it, and other threads may draw with it.
    pub stays: bool,
    /// Where the processor writes now
    pub writes: Cell<Option<Piece>>,
}

impl Picture {
    /// `data`: for each slice all its mips, or nothing
    pub unsafe fn new(mut form: Form, data: &[Pixels]) -> Result<Self> {
        if form.mips == 0 {
            form.mips = form.all_mips();
        }
        let desc = form.desc();
        let first = if !data.is_empty() {
            D3D12_RESOURCE_STATE_COPY_DEST
        } else if form.is_depth {
            D3D12_RESOURCE_STATE_DEPTH_WRITE
        } else if form.is_target {
            D3D12_RESOURCE_STATE_RENDER_TARGET
        } else {
            SEEN
        };
        // What all of our targets are cleared to
        let clear = form.is_depth.then(|| D3D12_CLEAR_VALUE {
            Format: DXGI_FORMAT(written_format(form.format) as i32),
            Anonymous: D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: 1.0, Stencil: 0 } },
        });
        let resource = committed(&gpu().device, D3D12_HEAP_TYPE_DEFAULT, &desc, first, clear.as_ref())?;
        let state = if data.is_empty() { first } else { SEEN };
        if !data.is_empty() {
            upload(&resource, &desc, data)?;
        }
        let mut new = Self::of(vec![resource], form, state);
        new.stays = !data.is_empty() && !form.is_target && !form.is_depth && !form.is_written;
        Ok(new)
    }
    pub fn of(all: Vec<ID3D12Resource>, form: Form, state: State) -> Self {
        let slices = if form.is_deep { 1 } else { form.slices };
        let states = vec![state; (form.mips * slices * form.planes()) as usize];
        Self { all: UnsafeCell::new(all), now: Cell::new(0), form, states: UnsafeCell::new(states), stays: false, writes: Cell::new(None) }
    }
    pub fn resource(&self) -> &ID3D12Resource {
        // SAFETY: changed only between two pictures, by the thread that draws
        unsafe { &(&*self.all.get())[self.now.get()] }
    }
    pub fn now(&self) -> usize {
        self.now.get()
    }
    /// The monitor has got the last one.
    pub fn show(&self, number: usize) {
        self.now.set(number);
    }
    /// The size of the window changes: nobody may hold its pictures then.
    pub unsafe fn let_go(&self) {
        (*self.all.get()).clear();
    }
    fn parts(&self, mips: core::ops::Range<u32>) -> impl Iterator<Item = u32> + '_ {
        let (all, each) = (self.part_count() as u32, self.form.mips);
        (0..all).filter(move |part| mips.contains(&(part % each)))
    }
    pub fn part_count(&self) -> usize {
        // SAFETY: as in `want`
        unsafe { (*self.states.get()).len() }
    }
    /// These mips are to be in this state. Only the thread that draws
    pub unsafe fn want(&self, mips: core::ops::Range<u32>, state: State, to: &mut Vec<D3D12_RESOURCE_BARRIER>) {
        let states = &mut *self.states.get();
        let is_all = mips.start == 0 && mips.end >= self.form.mips;
        let first = states[0];
        if is_all && states.iter().all(|s| *s == first) {
            if first != state {
                to.push(changes(self.resource(), D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, first, state));
                states.fill(state);
            }
            return;
        }
        for part in self.parts(mips) {
            let now = &mut states[part as usize];
            if *now != state {
                to.push(changes(self.resource(), part, *now, state));
                *now = state;
            }
        }
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        for resource in self.all.get_mut().drain(..) {
            gpu().retire(resource);
        }
        if let Some(piece) = self.writes.take() {
            gpu().retire(piece);
        }
    }
}

/// It borrows the resource: whoever gives the order holds it meanwhile.
pub fn changes(resource: &ID3D12Resource, part: u32, from: State, to: State) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: core::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER { pResource: lent(resource), Subresource: part, StateBefore: from, StateAfter: to }),
        },
    }
}
/// The same object, not counted
pub fn lent(resource: &ID3D12Resource) -> core::mem::ManuallyDrop<Option<ID3D12Resource>> {
    // SAFETY: it is never released, for nobody drops it.
    unsafe { core::mem::transmute_copy(resource) }
}
pub fn part_of(resource: &ID3D12Resource, part: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION { pResource: lent(resource), Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: part } }
}
pub fn placed(resource: &ID3D12Resource, place: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION { pResource: lent(resource), Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place } }
}

/// How the parts of a picture lie in a buffer
pub struct Lying {
    pub places: Vec<D3D12_PLACED_SUBRESOURCE_FOOTPRINT>,
    pub rows: Vec<u32>,
    pub row_bytes: Vec<u64>,
    pub size: u64,
}
pub unsafe fn lying(desc: &D3D12_RESOURCE_DESC, count: usize) -> Lying {
    let mut to = Lying { places: vec![Default::default(); count], rows: vec![0; count], row_bytes: vec![0; count], size: 0 };
    gpu().device.GetCopyableFootprints(desc, 0, count as u32, 0, Some(to.places.as_mut_ptr()), Some(to.rows.as_mut_ptr()), Some(to.row_bytes.as_mut_ptr()), Some(&mut to.size));
    to
}
unsafe fn upload(resource: &ID3D12Resource, desc: &D3D12_RESOURCE_DESC, data: &[Pixels]) -> Result<()> {
    /// `D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT`, which pieces of a smaller size do not have
    const BEGIN: u64 = 512;
    let lies = lying(desc, data.len());
    let piece = gpu().pieces.take(lies.size.max(BEGIN))?;
    for (i, from) in data.iter().enumerate() {
        let place = &lies.places[i];
        let row = place.Footprint.RowPitch as usize;
        for z in 0..place.Footprint.Depth as usize {
            for y in 0..lies.rows[i] as usize {
                let to = piece.to.add(place.Offset as usize + (z * lies.rows[i] as usize + y) * row);
                core::ptr::copy_nonoverlapping(from.data.add(z * from.slice + y * from.row), to, lies.row_bytes[i] as usize);
            }
        }
    }
    let (of, at) = (piece.of.clone(), piece.offset);
    gpu().upload(lies.size, piece, |list| {
        for (i, place) in lies.places.iter().enumerate() {
            let place = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: place.Offset + at, ..*place };
            list.CopyTextureRegion(&part_of(resource, i as u32), 0, 0, 0, &placed(&of, place), None);
        }
        list.ResourceBarrier(&[changes(resource, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_STATE_COPY_DEST, SEEN)]);
    })
}

// ---- looking at them ----

/// What depth is called for who writes it
pub fn written_format(format: u32) -> u32 {
    match format {
        19 => 20, // R32G8X24
        39 => 40, // R32
        44 => 45, // R24G8
        53 => 55, // R16
        other => other,
    }
}
/// And for shaders
fn seen_format(format: u32) -> u32 {
    match format {
        19 => 21,
        39 | 40 => 41,
        44 | 45 => 46,
        53 | 55 => 56,
        other => other,
    }
}

pub enum Way {
    /// By shaders
    Seen(Slot),
    /// By shaders, things in a buffer that moves: so many, each so large
    SeenMoving { count: u32, size: u32 },
    /// Drawn to: one for each picture of a window
    Target(Vec<Slot>),
    Depth(Slot),
    Written(Slot),
}
pub struct View {
    /// The picture or buffer
    pub of: Held,
    pub way: Way,
    /// Which of its sizes
    pub mips: core::ops::Range<u32>,
    pub format: u32,
}

/// How shaders see all of a picture. None if they can't
pub unsafe fn seen(object: Object) -> Option<View> {
    let p = thing::picture(object)?;
    let f = &p.form;
    if !f.is_seen {
        return None;
    }
    let slot = heaps::view();
    write_seen(p, 0, f.mips, &slot);
    Some(View { of: Held::new(object), way: Way::Seen(slot), mips: 0..f.mips, format: f.format })
}
pub unsafe fn write_seen(p: &Picture, first: u32, count: u32, slot: &Slot) {
    let f = &p.form;
    let mut desc = D3D12_SHADER_RESOURCE_VIEW_DESC { Format: DXGI_FORMAT(seen_format(f.format) as i32), Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, ..Default::default() };
    (desc.ViewDimension, desc.Anonymous) = if f.is_row {
        (D3D12_SRV_DIMENSION_TEXTURE1D, D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture1D: D3D12_TEX1D_SRV { MostDetailedMip: first, MipLevels: count, ..Default::default() } })
    } else if f.is_deep {
        (D3D12_SRV_DIMENSION_TEXTURE3D, D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture3D: D3D12_TEX3D_SRV { MostDetailedMip: first, MipLevels: count, ..Default::default() } })
    } else if f.is_cube {
        (D3D12_SRV_DIMENSION_TEXTURECUBE, D3D12_SHADER_RESOURCE_VIEW_DESC_0 { TextureCube: D3D12_TEXCUBE_SRV { MostDetailedMip: first, MipLevels: count, ..Default::default() } })
    } else if f.samples > 1 {
        (D3D12_SRV_DIMENSION_TEXTURE2DMS, Default::default())
    } else if f.slices > 1 {
        let all = D3D12_TEX2D_ARRAY_SRV { MostDetailedMip: first, MipLevels: count, ArraySize: f.slices, ..Default::default() };
        (D3D12_SRV_DIMENSION_TEXTURE2DARRAY, D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2DArray: all })
    } else {
        (D3D12_SRV_DIMENSION_TEXTURE2D, D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: first, MipLevels: count, ..Default::default() } })
    };
    gpu().device.CreateShaderResourceView(p.resource(), Some(&desc), slot.at);
}
/// Its largest size, to draw to
pub unsafe fn target(object: Object) -> Option<View> {
    let p = thing::picture(object)?;
    let slots = (*p.all.get()).iter().map(|resource| {
        let slot = heaps::target();
        gpu().device.CreateRenderTargetView(resource, None, slot.at);
        slot
    });
    Some(View { of: Held::new(object), way: Way::Target(slots.collect()), mips: 0..1, format: p.form.format })
}
/// One size alone, to draw to
pub unsafe fn write_target(p: &Picture, mip: u32, slot: &Slot) {
    let mut desc = D3D12_RENDER_TARGET_VIEW_DESC { Format: DXGI_FORMAT(p.form.format as i32), ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D, ..Default::default() };
    desc.Anonymous.Texture2D = D3D12_TEX2D_RTV { MipSlice: mip, PlaneSlice: 0 };
    gpu().device.CreateRenderTargetView(p.resource(), Some(&desc), slot.at);
}
pub unsafe fn depth(object: Object) -> Option<View> {
    let p = thing::picture(object)?;
    let format = written_format(p.form.format);
    let dimension = if p.form.samples > 1 { D3D12_DSV_DIMENSION_TEXTURE2DMS } else { D3D12_DSV_DIMENSION_TEXTURE2D };
    let desc = D3D12_DEPTH_STENCIL_VIEW_DESC { Format: DXGI_FORMAT(format as i32), ViewDimension: dimension, ..Default::default() };
    let slot = heaps::depth();
    gpu().device.CreateDepthStencilView(p.resource(), Some(&desc), slot.at);
    Some(View { of: Held::new(object), way: Way::Depth(slot), mips: 0..1, format })
}
/// Its largest size, for compute shaders to write to
pub unsafe fn written(object: Object) -> Option<View> {
    let p = thing::picture(object)?;
    let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: DXGI_FORMAT(p.form.format as i32), ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D, ..Default::default() };
    let slot = heaps::view();
    gpu().device.CreateUnorderedAccessView(p.resource(), None, Some(&desc), slot.at);
    Some(View { of: Held::new(object), way: Way::Written(slot), mips: 0..1, format: p.form.format })
}

/// What shaders read where nothing is bound: zeros. By `D3D_SRV_DIMENSION`, for a shader wants the right kind of nothing
pub struct Nothing {
    seen: [Slot; 11],
    pub written: Slot,
    pub sampler: Slot,
    /// As many zeros as a shader can read as numbers
    pub zeros: Piece,
}
// SAFETY: nobody writes there any more.
unsafe impl Sync for Nothing {}
impl Nothing {
    pub fn new() -> Self {
        // SAFETY: plain calls of Direct3D
        unsafe {
            let seen = core::array::from_fn(|i| {
                let slot = heaps::view();
                let dimension = if i == 0 { D3D12_SRV_DIMENSION_TEXTURE2D } else { D3D12_SRV_DIMENSION(i as i32) };
                let format = if i == 1 { DXGI_FORMAT_R32_FLOAT } else { DXGI_FORMAT_R8G8B8A8_UNORM };
                let mut desc = D3D12_SHADER_RESOURCE_VIEW_DESC { Format: format, ViewDimension: dimension, Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, ..Default::default() };
                match i {
                    1 => desc.Anonymous.Buffer = D3D12_BUFFER_SRV { NumElements: 1, ..Default::default() },
                    2 => desc.Anonymous.Texture1D.MipLevels = 1,
                    3 => desc.Anonymous.Texture1DArray = D3D12_TEX1D_ARRAY_SRV { MipLevels: 1, ArraySize: 1, ..Default::default() },
                    5 => desc.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_SRV { MipLevels: 1, ArraySize: 1, ..Default::default() },
                    6 => {}
                    7 => desc.Anonymous.Texture2DMSArray = D3D12_TEX2DMS_ARRAY_SRV { ArraySize: 1, ..Default::default() },
                    8 => desc.Anonymous.Texture3D.MipLevels = 1,
                    9 => desc.Anonymous.TextureCube.MipLevels = 1,
                    10 => desc.Anonymous.TextureCubeArray = D3D12_TEXCUBE_ARRAY_SRV { MipLevels: 1, NumCubes: 1, ..Default::default() },
                    _ => desc.Anonymous.Texture2D.MipLevels = 1,
                }
                gpu().device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), slot.at);
                slot
            });
            let written = heaps::view();
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D, ..Default::default() };
            gpu().device.CreateUnorderedAccessView(None::<&ID3D12Resource>, None, Some(&desc), written.at);
            // As Direct3D 11 has it where nothing is bound
            let sampler = heaps::sampler();
            let desc = D3D12_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            gpu().device.CreateSampler(&desc, sampler.at);
            const MOST: usize = 65536;
            let zeros = gpu().pieces.take(MOST as u64).expect("room for zeros");
            zeros.to.write_bytes(0, MOST);
            Self { seen, written, sampler, zeros }
        }
    }
    pub fn seen(&self, dimension: u8) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        self.seen.get(dimension as usize).unwrap_or(&self.seen[0]).at
    }
}

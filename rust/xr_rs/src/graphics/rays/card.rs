//! Rays on the graphics card: Direct3D 12 beside the Direct3D 11 of the game. Both have the same pictures: Direct3D 11 writes
//! normals and distances into one, and reads from another how much sun and sky each pixel gets. Mirrors have three more.
//!
//! Knows nothing of the engine, so that `rt_probe` can run it too.

use super::pictures::Small;
use super::shapes::{Bone, Corner, Level, Mesh, Moving, View};
use crate::gpu::dx12::*;
use core::ffi::{c_void, CStr};
use core::mem::{size_of, size_of_val, transmute, zeroed};
use core::ptr::{null, null_mut};
use std::collections::HashMap;
use std::sync::Arc;

pub type Done<T = ()> = Result<T, String>;
fn check(answer: Answer, what: &str) -> Done {
    if answer < 0 { Err(format!("{what} failed: {:#010x}", answer as u32)) } else { Ok(()) }
}

/// Pictures that the processor may be ahead
const AHEAD: usize = 3;
// D3D12_RESOURCE_STATE_
const COMMON: u32 = 0;
const UNORDERED: u32 = 8;
const READ: u32 = 0x40;
const COPIED_TO: u32 = 0x400;
const TREE: u32 = 0x40_0000;
const UPLOADED: u32 = 0xAC3;
const RGBA16_FLOAT: u32 = 10;
// D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_
const QUICK_TO_TRACE: u32 = 4;
const QUICK_TO_BUILD: u32 = 8;
/// Where such a tree may begin
const TREE_STEP: u64 = 256;
/// The number of all things with bones in `rays.hlsl`
const MOVES: u32 = 0xFF_FFFF;
/// Pictures in the table: `all` in `rays.hlsl`, and after them `mirrors`
const ALL: usize = 8;
const MIRRORS: usize = 6;
const OWN: usize = ALL + MIRRORS;
/// How many kinds of light the engine asks the mods' shaders for: `STEPS` there
pub const TONES: u32 = 64;
const SURFACE: usize = 0;
const LIGHT: usize = 1;
const WORK: u32 = 6;
/// A mesh that was not seen for so many pictures is forgotten.
const FORGET: u64 = 600;
const LONGEST: f32 = 40.0;

static TRACE: &[u8] = include_bytes!("trace.dxil");
static GATHER: &[u8] = include_bytes!("gather.dxil");
static SMOOTH: &[u8] = include_bytes!("smooth.dxil");
static MOVE: &[u8] = include_bytes!("move.dxil");
static MIRROR: &[u8] = include_bytes!("mirror.dxil");
static SETTLE: &[u8] = include_bytes!("settle.dxil");

/// An object of Direct3D that is released with this
struct Own(Raw);
impl Own {
    /// `get`: writes the object, and answers
    fn new(what: &str, get: impl FnOnce(*mut Raw) -> Answer) -> Done<Self> {
        let mut to = Own(null_mut());
        check(get(&mut to.0), what)?;
        if to.0.is_null() { Err(format!("{what} gave nothing")) } else { Ok(to) }
    }
}
impl Drop for Own {
    fn drop(&mut self) {
        // SAFETY: it is a living one, counted for this, or null.
        unsafe { Resource12(self.0).Release() }
    }
}

struct Memory {
    at: Own,
    gpu: u64,
    cpu: *mut u8,
    size: u64,
}
#[derive(Clone, Copy)]
struct Card(Device12);
/// Which memory: `D3D12_HEAP_TYPE_`
#[derive(Clone, Copy, PartialEq)]
enum Where {
    Card = 1,
    Written = 2,
    ReadBack = 3,
}
unsafe fn bytes<T>(of: &[T]) -> &[u8] {
    core::slice::from_raw_parts(of.as_ptr().cast(), size_of_val(of))
}
const fn heap(kind: Where) -> HeapKind12 {
    HeapKind12 { kind: kind as u32, page: 0, pool: 0, made: 0, seen: 0 }
}

impl Card {
    unsafe fn memory(self, size: u64, kind: Where, state: u32) -> Done<Memory> {
        let size = size.max(TREE_STEP).next_multiple_of(TREE_STEP);
        let flags = if kind == Where::Card { 4 } else { 0 }; // D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        let desc = ResourceDesc12 { dimension: 1, alignment: 0, width: size, height: 1, depth: 1, mips: 1, format: 0, samples: [1, 0], layout: 1, flags };
        let at = Own::new("CreateCommittedResource for a buffer", |to| self.0.CreateCommittedResource(&heap(kind), 0, &desc, state, null(), &id::RESOURCE12, to))?;
        let mut cpu = null_mut();
        if kind != Where::Card {
            check(Resource12(at.0).Map(0, null(), &mut cpu), "Map")?;
        }
        let gpu = Resource12(at.0).GetGPUVirtualAddress();
        Ok(Memory { at, gpu, cpu: cpu.cast(), size })
    }
    unsafe fn written<T>(self, with: &[T]) -> Done<Memory> {
        let m = self.memory(size_of_val(with) as u64, Where::Written, UPLOADED)?;
        m.cpu.copy_from_nonoverlapping(with.as_ptr().cast(), size_of_val(with));
        Ok(m)
    }
    unsafe fn picture(self, size: [u32; 2], state: u32) -> Done<Own> {
        let desc = ResourceDesc12 { dimension: 3, alignment: 0, width: size[0].into(), height: size[1], depth: 1, mips: 1, format: RGBA16_FLOAT, samples: [1, 0], layout: 0, flags: 4 };
        Own::new("CreateCommittedResource for a picture", |to| self.0.CreateCommittedResource(&heap(Where::Card), 0, &desc, state, null(), &id::RESOURCE12, to))
    }
    unsafe fn sizes(self, inputs: &TreeInputs12) -> TreeSizes12 {
        let mut s: TreeSizes12 = zeroed();
        self.0.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut s);
        s
    }
}

fn barrier(resource: Raw, before: u32, after: u32) -> Barrier12 {
    Barrier12 { kind: 0, flags: 0, resource, part: u32::MAX, before, after }
}
/// All that was written before is seen by what follows.
const WRITTEN: Barrier12 = Barrier12 { kind: 2, flags: 0, resource: null_mut(), part: 0, before: 0, after: 0 };

/// Orders for the card, and the memory they are in
struct Orders {
    memory: Own,
    list: Own,
}
impl Orders {
    unsafe fn new(card: Card) -> Done<Self> {
        let memory = Own::new("CreateCommandAllocator", |to| card.0.CreateCommandAllocator(0, &id::ALLOCATOR12, to))?;
        let list = Own::new("CreateCommandList", |to| card.0.CreateCommandList(0, 0, memory.0, null_mut(), &id::LIST12_4, to))?;
        check(List12(list.0).Close(), "Close")?;
        Ok(Self { memory, list })
    }
    unsafe fn begin(&self) -> Done<List12> {
        check(Allocator12(self.memory.0).Reset(), "Reset of the memory of orders")?;
        let list = List12(self.list.0);
        check(list.Reset(self.memory.0, null_mut()), "Reset of orders")?;
        Ok(list)
    }
}

/// A picture that both have
struct Shared {
    ours: Own,
    theirs: Own,
}
struct Pictures {
    size: [u32; 2],
    shared: [Shared; 2],
    own: [Own; ALL - 2],
    mirrors: Option<Mirrors>,
}
struct Mirrors {
    /// The screen, what is seen in mirrors, and the tones
    shared: [Shared; 3],
    /// Of this and the last picture, and what rays have found
    own: [Own; 3],
}

/// The level on the card
struct Ground {
    indices: Memory,
    places: Memory,
    parts: Memory,
    corners: Memory,
    /// The trees of all shapes
    _trees: Memory,
    things: Vec<Thing12>,
    _pictures: Vec<Own>,
    _room: Option<Own>,
    table: Own,
}
/// A mesh of something with bones
struct Known {
    _mesh: Arc<Mesh>,
    corners: Memory,
    indices: Memory,
    /// Of one that does not bend
    tree: Option<Memory>,
    used: u64,
}
struct Frame {
    orders: Orders,
    /// Mirrors are asked for later in the picture.
    late: Orders,
    /// Numbers, bones, things
    written: Memory,
    /// It is done when the fence is there.
    until: u64,
}
/// Memory that is as large as the largest picture needed
#[derive(Default)]
struct Rooms {
    moved: Option<Memory>,
    trees: Option<Memory>,
    all: Option<Memory>,
    scratch: Option<Memory>,
}

/// What a picture took, in milliseconds on the card
#[derive(Clone, Copy, Default, Debug)]
pub struct Times {
    pub build: f64,
    pub trace: f64,
    pub clean: f64,
    pub mirrors: f64,
}
const TIMES: u32 = 6;
/// Those of what is asked for first
const LATE: u32 = 4;

/// The side of Direct3D 11
struct Eleven {
    device: Own,
    context: Own,
    /// Ours, as it sees it
    fence: Own,
}
impl Eleven {
    fn device(&self) -> Device11 {
        Device11(self.device.0)
    }
    fn context(&self) -> Context11 {
        Context11(self.context.0)
    }
}

pub struct Rays {
    /// None: nobody else is there, for tests
    eleven: Option<Eleven>,
    _card: Own,
    card: Card,
    queue: Own,
    fence: Own,
    value: u64,
    root: Own,
    pipelines: [Own; 6],
    frames: Vec<Frame>,
    rooms: Rooms,
    queries: Own,
    times: Memory,
    ticks: u64,
    ground: Option<Ground>,
    known: HashMap<usize, Known>,
    pictures: Option<Pictures>,
    before: Option<[f32; 16]>,
    /// What was wanted then: sun or sky
    had_light: bool,
    /// The last picture that had mirrors
    had_mirrors: u64,
    number: u64,
}
// SAFETY: Direct3D 12 may be used by any thread, and the context of Direct3D 11 is only used by the one that draws.
unsafe impl Send for Rays {}

#[repr(C)]
struct Now {
    eye: [f32; 3],
    frame: u32,
    right: [f32; 3],
    flags: u32,
    up: [f32; 3],
    sky_rays: u32,
    forward: [f32; 3],
    reach: f32,
    lens: [f32; 4],
    sun: [f32; 3],
    sun_size: f32,
    sun_color: [f32; 3],
    sky_light: f32,
    size: [u32; 2],
    bounce: f32,
    longest: f32,
    before: [f32; 16],
    lens_hands: [f32; 4],
    sky_color: [f32; 3],
    fog_start: f32,
    fog_color: [f32; 3],
    fog_grows: f32,
    sun_light: [f32; 3],
    wet: f32,
}
const _: () = assert!(size_of::<Now>() == 256 && size_of::<Thing12>() == 64);
/// `Part` in `rays.hlsl`
#[repr(C)]
struct PartOnCard {
    first_index: u32,
    picture: u32,
    step: f32,
    /// Leaves, fences: 1
    holes: u32,
}

/// Tier 1.1 of ray tracing: what `rays.hlsl` needs
unsafe fn can_trace(d: Device12) -> Done {
    let mut options = [0u32; 3]; // D3D12_FEATURE_D3D12_OPTIONS5
    let mut model = 0x65u32; // D3D12_FEATURE_SHADER_MODEL
    let known = d.CheckFeatureSupport(27, options.as_mut_ptr().cast(), 12) >= 0 && d.CheckFeatureSupport(7, (&raw mut model).cast(), 4) >= 0;
    if known && options[2] >= 11 && model >= 0x65 {
        return Ok(());
    }
    // The first two numbers are those of what is there: 10 is 1.0, 0x60 is 6.0
    Err(format!("the graphics card or its driver can't trace rays (DirectX Raytracing {}, shaders {model:#x}; 11 and 0x65 are needed)", options[2]))
}
unsafe fn function_of(library: &CStr, function: &CStr) -> Done<*const c_void> {
    let handle = LoadLibraryA(library.as_ptr().cast());
    if handle.is_null() {
        return Err(format!("{} is missing", library.to_string_lossy()));
    }
    let found = GetProcAddress(handle, function.as_ptr().cast());
    if found.is_null() { Err(format!("{} is too old", library.to_string_lossy())) } else { Ok(found) }
}

impl Rays {
    /// # Safety
    /// The adapter, the device and the context of Direct3D 11 are living ones. Only the thread that draws may use this.
    pub unsafe fn new(adapter: Raw, device: Raw, context: Raw) -> Done<Self> {
        let device = Own::new("Windows 10 of 2017 or newer is needed: ID3D11Device5", |to| Device11(device).QueryInterface(&id::DEVICE11_5, to))?;
        let context = Own::new("ID3D11DeviceContext4", |to| Context11(context).QueryInterface(&id::CONTEXT11_4, to))?;
        let mut rays = Self::alone(adapter)?;
        let mut handle = null_mut();
        check(rays.card.0.CreateSharedHandle(rays.fence.0, null(), 0x1000_0000, null(), &mut handle), "CreateSharedHandle of a fence")?;
        let fence = Own::new("OpenSharedFence", |to| Device11(device.0).OpenSharedFence(handle, &id::FENCE11, to));
        CloseHandle(handle);
        rays.eleven = Some(Eleven { device, context, fence: fence? });
        Ok(rays)
    }
    /// Without Direct3D 11. Then the pictures are those of Direct3D 12.
    /// # Safety
    /// The adapter is a living one, or null for the first.
    pub unsafe fn alone(adapter: Raw) -> Done<Self> {
        type Create = unsafe extern "system" fn(Raw, u32, *const Id, *mut Raw) -> Answer;
        let create: Create = transmute(function_of(c"d3d12.dll", c"D3D12CreateDevice")?);
        let own_card = Own::new("D3D12CreateDevice", |to| create(adapter, 0xb000, &id::DEVICE12_5, to))?;
        let d = Device12(own_card.0);
        can_trace(d)?;
        let card = Card(d);
        let queue = Own::new("CreateCommandQueue", |to| d.CreateCommandQueue(&QueueDesc12 { kind: 0, priority: 0, flags: 0, mask: 0 }, &id::QUEUE12, to))?;
        let mut ticks = 0;
        check(Queue12(queue.0).GetTimestampFrequency(&mut ticks), "GetTimestampFrequency")?;

        let fence = Own::new("CreateFence", |to| d.CreateFence(0, 1, &id::FENCE12, to))?;
        let root = Own::new("CreateRootSignature", |to| d.CreateRootSignature(0, TRACE.as_ptr().cast(), TRACE.len(), &id::ROOT12, to))?;
        let pipeline = |code: &[u8]| {
            let desc = ComputeDesc12 { root: root.0, code: code.as_ptr().cast(), code_size: code.len(), mask: 0, cached: null(), cached_size: 0, flags: 0 };
            Own::new("CreateComputePipelineState", |to| d.CreateComputePipelineState(&desc, &id::PIPELINE12, to))
        };
        let pipelines = [pipeline(TRACE)?, pipeline(GATHER)?, pipeline(SMOOTH)?, pipeline(MOVE)?, pipeline(MIRROR)?, pipeline(SETTLE)?];
        // D3D12_QUERY_HEAP_TYPE_TIMESTAMP
        let queries = Own::new("CreateQueryHeap", |to| d.CreateQueryHeap(&QueryDesc12 { kind: 1, count: TIMES * AHEAD as u32, mask: 0 }, &id::QUERIES12, to))?;
        let times = card.memory(8 * u64::from(TIMES) * AHEAD as u64, Where::ReadBack, COPIED_TO)?;
        times.cpu.write_bytes(0, times.size as usize);
        let mut frames = Vec::new();
        for _ in 0..AHEAD {
            frames.push(Frame { orders: Orders::new(card)?, late: Orders::new(card)?, written: card.memory(1 << 20, Where::Written, UPLOADED)?, until: 0 });
        }
        Ok(Self {
            eleven: None,
            _card: own_card,
            card,
            queue,
            fence,
            value: 0,
            root,
            pipelines,
            frames,
            rooms: Rooms::default(),
            queries,
            times,
            ticks,
            ground: None,
            known: HashMap::new(),
            pictures: None,
            before: None,
            had_light: false,
            had_mirrors: 0,
            number: 0,
        })
    }

    unsafe fn wait(&self, value: u64) -> Done {
        let fence = Fence12(self.fence.0);
        if fence.GetCompletedValue() < value {
            let event = CreateEventA(null(), 0, 0, null());
            let answer = fence.SetEventOnCompletion(value, event);
            let waited = if answer >= 0 { WaitForSingleObject(event, 10_000) } else { 0 };
            CloseHandle(event);
            check(answer, "SetEventOnCompletion")?;
            if waited != 0 {
                return Err("the graphics card did not answer for 10 seconds".into());
            }
        }
        // All bits are set when the card is lost.
        if fence.GetCompletedValue() == u64::MAX {
            return Err(format!("the graphics card was lost: {:#010x}", self.card.0.GetDeviceRemovedReason() as u32));
        }
        Ok(())
    }
    /// Until the card has done all that Direct3D 12 was asked for
    unsafe fn finish(&mut self) -> Done {
        // Direct3D 12 may wait for something that Direct3D 11 has not sent yet.
        if let Some(eleven) = &self.eleven {
            eleven.context().Flush();
        }
        self.value += 1;
        check(Queue12(self.queue.0).Signal(self.fence.0, self.value), "Signal")?;
        self.wait(self.value)
    }
    unsafe fn run(&self, list: List12) -> Done {
        check(list.Close(), "Close")?;
        Queue12(self.queue.0).ExecuteCommandLists(1, &list.0);
        Ok(())
    }

    pub fn has_level(&self) -> bool {
        self.ground.is_some()
    }
    /// # Safety
    /// Only the thread that draws
    pub unsafe fn forget_level(&mut self) -> Done {
        self.before = None;
        let done = self.finish();
        self.ground = None;
        self.known.clear();
        done
    }
    /// `pictures`: for each material. One without is solid and gray. Gives the bytes on the card.
    /// # Safety
    /// Only the thread that draws. The numbers in `level` must be those of things that are there.
    pub unsafe fn set_level(&mut self, level: &Level, pictures: &[Option<Small>]) -> Done<u64> {
        self.forget_level()?;
        if level.places.is_empty() {
            return Err("there is nothing in the level".into());
        }
        let card = self.card;
        let orders = Orders::new(card)?;
        let list = orders.begin()?;
        let mut staging = Vec::new();
        let mut copied = Vec::new();
        let mut upload = |bytes: &[u8]| -> Done<Memory> {
            let from = card.written(bytes)?;
            let to = card.memory(bytes.len() as u64, Where::Card, COMMON)?;
            list.CopyBufferRegion(to.at.0, 0, from.at.0, 0, bytes.len() as u64);
            copied.push(barrier(to.at.0, COPIED_TO, READ));
            staging.push(from);
            Ok(to)
        };
        let parts: Vec<PartOnCard> = level
            .parts
            .iter()
            .map(|p| {
                let has = pictures.get(p.material as usize).is_some_and(Option::is_some);
                PartOnCard { first_index: p.first_index, picture: if has { p.material + 1 } else { 0 }, step: 1.0 / p.steps, holes: u32::from(p.holes) }
            })
            .collect();
        let corners = upload(bytes(&level.corners))?;
        let indices = upload(bytes(&level.indices))?;
        let places = upload(bytes(&level.uvs))?;
        let parts_on_card = upload(bytes(&parts))?;

        let table = Own::new("CreateDescriptorHeap", |to| card.0.CreateDescriptorHeap(&HeapDesc12 { kind: 0, count: (OWN + 1 + pictures.len()) as u32, flags: 1, mask: 0 }, &id::HEAP12, to))?;
        let gray = Small { format: 28, size: [1, 1], mips: vec![[4, 1]], bytes: vec![128, 128, 128, 255] };
        let all: Vec<&Small> = core::iter::once(&gray).chain(pictures.iter().map(|p| p.as_ref().unwrap_or(&gray))).collect();
        let (room, on_card, from) = self.small_pictures(list, &all, &mut copied)?;
        staging.push(from);
        let (mut start, step) = (0, card.0.GetDescriptorHandleIncrementSize(0) as usize);
        Heap12(table.0).GetCPUDescriptorHandleForHeapStart(&mut start);
        for (i, picture) in on_card.iter().enumerate() {
            card.0.CreateShaderResourceView(picture.0, null(), start + (OWN + i) * step);
        }
        list.ResourceBarrier(copied.len() as u32, copied.as_ptr());

        // The shapes, one behind the other in one buffer
        let geometry: Vec<Triangles12> = level
            .parts
            .iter()
            .zip(&parts)
            .map(|(p, on_card)| Triangles12 {
                kind: 0,
                // D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE, or _NO_DUPLICATE_ANYHIT_INVOCATION
                flags: if p.holes && on_card.picture != 0 { 2 } else { 1 },
                transform: 0,
                index_format: 42,
                vertex_format: 6,
                index_count: p.indices,
                vertex_count: level.corners.len() as u32,
                indices: indices.gpu + 4 * u64::from(p.first_index),
                vertices: corners.gpu,
                stride: 12,
            })
            .collect();
        let mut size = 0;
        let mut builds = Vec::new();
        for shape in &level.shapes {
            let of = (&raw const geometry[shape.first_part as usize]) as u64;
            let inputs = TreeInputs12 { kind: 1, flags: QUICK_TO_TRACE, count: shape.parts, layout: 0, of };
            let needs = card.sizes(&inputs);
            builds.push((inputs, needs.scratch.next_multiple_of(TREE_STEP), size));
            size += needs.result.next_multiple_of(TREE_STEP);
        }
        let trees = card.memory(size, Where::Card, TREE)?;
        let scratch = card.memory(builds.iter().map(|b| b.1).max().unwrap_or(0).max(32 << 20), Where::Card, COMMON)?;
        let mut used = 0;
        for (inputs, needs, at) in &builds {
            if used + needs > scratch.size {
                list.ResourceBarrier(1, &WRITTEN);
                used = 0;
            }
            list.BuildRaytracingAccelerationStructure(&TreeDesc12 { to: trees.gpu + at, inputs: *inputs, from: 0, scratch: scratch.gpu + used }, 0, null());
            used += needs;
        }
        list.ResourceBarrier(1, &WRITTEN);
        let things = level
            .places
            .iter()
            .map(|p| {
                let shape = p.shape as usize;
                Thing12 { transform: p.transform, id_and_mask: 1 << 24 | level.shapes[shape].first_part, hit_and_flags: 0, tree: trees.gpu + builds[shape].2 }
            })
            .collect();
        let total = trees.size + corners.size + indices.size + places.size;
        self.run(list)?;
        // What was copied from must stay until then.
        self.finish()?;
        self.ground = Some(Ground { indices, places, parts: parts_on_card, corners, _trees: trees, things, _pictures: on_card, _room: Some(room), table });
        self.describe_pictures();
        Ok(total)
    }

    /// All of them in one piece of memory, since each by itself would take 64 KB. Gives that, the pictures, and what they are copied from.
    unsafe fn small_pictures(&self, list: List12, all: &[&Small], copied: &mut Vec<Barrier12>) -> Done<(Own, Vec<Own>, Memory)> {
        const ROW: u32 = 256; // D3D12_TEXTURE_DATA_PITCH_ALIGNMENT
        const START: u64 = 512; // D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT
        let d = self.card.0;
        let mut size = 0;
        let mut plans = Vec::new();
        for p in all {
            let mut desc = ResourceDesc12 {
                dimension: 3,
                alignment: 4096, // D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT
                width: p.size[0].into(),
                height: p.size[1],
                depth: 1,
                mips: p.mips.len() as u16,
                format: p.format,
                samples: [1, 0],
                layout: 0,
                flags: 0,
            };
            let mut needs = Room12 { size: 0, alignment: 0 };
            d.GetResourceAllocationInfo(&mut needs, 0, 1, &desc);
            if needs.size == u64::MAX || needs.alignment > 4096 {
                desc.alignment = 0;
                d.GetResourceAllocationInfo(&mut needs, 0, 1, &desc);
            }
            if needs.size == u64::MAX {
                return Err(format!("a small picture of {:?} and format {} can't be made", p.size, p.format));
            }
            let at = u64::next_multiple_of(size, needs.alignment);
            size = at + needs.size;
            plans.push((desc, at));
        }
        // D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES
        let room = Own::new("CreateHeap", |to| d.CreateHeap(&MemoryDesc12 { size: size.next_multiple_of(65536), heap: heap(Where::Card), alignment: 0, flags: 0x44 }, &id::MEMORY12, to))?;

        let rows = |p: &Small| p.mips.iter().map(|&[row, rows]| u64::from(row.next_multiple_of(ROW) * rows).next_multiple_of(START)).sum::<u64>();
        let from = self.card.memory(all.iter().map(|p| rows(p)).sum(), Where::Written, UPLOADED)?;
        let (mut pictures, mut at) = (Vec::new(), 0u64);
        for (p, (desc, place)) in all.iter().zip(&plans) {
            let picture = Own::new("CreatePlacedResource", |to| d.CreatePlacedResource(room.0, *place, desc, COPIED_TO, null(), &id::RESOURCE12, to))?;
            let mut read = 0;
            for (i, &[row, rows]) in p.mips.iter().enumerate() {
                let wide = row.next_multiple_of(ROW);
                for y in 0..rows as usize {
                    from.cpu.add(at as usize + y * wide as usize).copy_from_nonoverlapping(p.bytes[read..read + row as usize].as_ptr(), row as usize);
                    read += row as usize;
                }
                let [mut width, mut height] = p.size.map(|n| (n >> i).max(1));
                // Rows of blocks have the size of whole ones.
                if row != 4 * width {
                    [width, height] = [width, height].map(|n| n.next_multiple_of(4));
                }
                let source = Copy12 { resource: from.at.0, of_rows: 1, offset: at, format: p.format, width, height, depth: 1, row: wide };
                let to = Copy12 { resource: picture.0, of_rows: 0, offset: i as u64, format: 0, width: 0, height: 0, depth: 0, row: 0 };
                list.CopyTextureRegion(&to, 0, 0, 0, &source, null());
                at += u64::from(wide * rows).next_multiple_of(START);
            }
            copied.push(barrier(picture.0, COPIED_TO, READ));
            pictures.push(picture);
        }
        Ok((room, pictures, from))
    }

    /// The two pictures for Direct3D 11, both of `D3DFMT_A16B16G16R16F`: where normals (as the camera sees them) and distances go, and
    /// where the answer is
    /// # Safety
    /// Only the thread that draws
    pub unsafe fn pictures(&mut self, size: [u32; 2]) -> Done<[Raw; 2]> {
        if self.pictures.as_ref().is_none_or(|p| p.size != size) {
            self.finish()?;
            self.before = None;
            self.pictures = None;
            let own = || self.card.picture(size, UNORDERED);
            self.pictures = Some(Pictures { size, shared: [self.shared(size)?, self.shared(size)?], own: [own()?, own()?, own()?, own()?, own()?, own()?], mirrors: None });
            self.describe_pictures();
        }
        let shared = &self.pictures.as_ref().ok_or("no pictures")?.shared;
        let mine = self.eleven.is_none();
        Ok([SURFACE, LIGHT].map(|i| if mine { shared[i].ours.0 } else { shared[i].theirs.0 }))
    }
    /// A picture for both
    unsafe fn shared(&self, size: [u32; 2]) -> Done<Shared> {
        let Some(eleven) = &self.eleven else {
            let ours = self.card.picture(size, COMMON)?;
            return Ok(Shared { ours, theirs: Own(null_mut()) });
        };
        // Seen by shaders, drawn into, written by compute shaders; D3D11_RESOURCE_MISC_SHARED and _SHARED_NTHANDLE
        let desc = TextureDesc11 { width: size[0], height: size[1], mips: 1, slices: 1, format: RGBA16_FLOAT, samples: [1, 0], usage: 0, bind: 0xA8, cpu: 0, misc: 0x802 };
        let theirs = Own::new("CreateTexture2D for both", |to| eleven.device().CreateTexture2D(&desc, null(), to))?;
        let face = Own::new("IDXGIResource1", |to| Device11(theirs.0).QueryInterface(&id::RESOURCE1, to))?;
        let mut handle = null_mut();
        check(SharedPicture(face.0).CreateSharedHandle(null(), 0x8000_0001, null(), &mut handle), "CreateSharedHandle of a picture")?;
        let ours = Own::new("OpenSharedHandle", |to| self.card.0.OpenSharedHandle(handle, &id::RESOURCE12, to));
        CloseHandle(handle);
        Ok(Shared { ours: ours?, theirs })
    }
    /// The three pictures for mirrors, after [`pictures`](Self::pictures): what is on the screen and how much of a mirror each pixel is;
    /// what is seen in them, times how much of that was found, and that; and one row of [`TONES`], what the screen shows for some light.
    /// # Safety
    /// Only the thread that draws
    pub unsafe fn mirrors(&mut self) -> Done<[Raw; 3]> {
        let size = self.pictures.as_ref().ok_or("no pictures")?.size;
        if self.pictures.as_ref().is_some_and(|p| p.mirrors.is_none()) {
            self.finish()?;
            let own = || self.card.picture(size, UNORDERED);
            let made = Mirrors { shared: [self.shared(size)?, self.shared(size)?, self.shared([TONES, 1])?], own: [own()?, own()?, own()?] };
            if let Some(p) = &mut self.pictures {
                p.mirrors = Some(made);
            }
            self.had_mirrors = 0;
            self.describe_pictures();
        }
        let mine = self.eleven.is_none();
        let mirrors = self.pictures.as_ref().and_then(|p| p.mirrors.as_ref()).ok_or("no pictures")?;
        Ok([0, 1, 2].map(|i| if mine { mirrors.shared[i].ours.0 } else { mirrors.shared[i].theirs.0 }))
    }
    /// Nobody wants mirrors now
    /// # Safety
    /// Only the thread that draws
    pub unsafe fn forget_mirrors(&mut self) -> Done {
        if self.pictures.as_ref().is_some_and(|p| p.mirrors.is_some()) {
            self.finish()?;
            if let Some(p) = &mut self.pictures {
                p.mirrors = None;
            }
            self.describe_pictures();
        }
        Ok(())
    }
    /// Puts them into the table, while the card does nothing.
    unsafe fn describe_pictures(&self) {
        let (Some(p), Some(ground)) = (&self.pictures, &self.ground) else { return };
        let (mut start, step) = (0, self.card.0.GetDescriptorHandleIncrementSize(0) as usize);
        Heap12(ground.table.0).GetCPUDescriptorHandleForHeapStart(&mut start);
        for (i, picture) in p.shared.iter().map(|s| &s.ours).chain(&p.own).enumerate() {
            self.card.0.CreateUnorderedAccessView(picture.0, null_mut(), null(), start + i * step);
        }
        // Nothing, but all of a table must be something: D3D12_UNORDERED_ACCESS_VIEW_DESC of a D3D12_UAV_DIMENSION_TEXTURE2D
        let nothing = [u64::from(RGBA16_FLOAT) | 4 << 32, 0, 0, 0, 0];
        for i in 0..MIRRORS {
            let picture = p.mirrors.as_ref().map(|m| match i {
                0 | 1 => m.shared[i].ours.0,
                2..=4 => m.own[i - 2].0,
                _ => m.shared[2].ours.0,
            });
            let desc = if picture.is_some() { null() } else { nothing.as_ptr().cast() };
            self.card.0.CreateUnorderedAccessView(picture.unwrap_or(null_mut()), null_mut(), desc, start + (ALL + i) * step);
        }
    }

    /// Room for so much. What was there is kept until the card is done with it.
    unsafe fn room(&mut self, which: fn(&mut Rooms) -> &mut Option<Memory>, size: u64, state: u32) -> Done<u64> {
        if which(&mut self.rooms).as_ref().is_none_or(|m| m.size < size) {
            self.finish()?;
            *which(&mut self.rooms) = None;
            *which(&mut self.rooms) = Some(self.card.memory(size + size / 2, Where::Card, state)?);
        }
        Ok(which(&mut self.rooms).as_ref().map_or(0, |m| m.gpu))
    }
    unsafe fn know(&mut self, mesh: &Arc<Mesh>) -> Done<usize> {
        let key = Arc::as_ptr(mesh) as usize;
        if !self.known.contains_key(&key) {
            let (corners, indices) = (self.card.written(&mesh.corners)?, self.card.written(&mesh.indices)?);
            self.known.insert(key, Known { _mesh: mesh.clone(), corners, indices, tree: None, used: 0 });
        }
        if let Some(known) = self.known.get_mut(&key) {
            known.used = self.number;
        }
        Ok(key)
    }

    /// Between the copy into the first of the [`pictures`](Self::pictures) and that from the second. False: there is nothing yet
    /// # Safety
    /// Only the thread that draws. The numbers in `moving` must be those of `bones`.
    pub unsafe fn draw(&mut self, view: &View, moving: &[Moving], bones: &[Bone]) -> Done<bool> {
        let Some(size) = self.pictures.as_ref().map(|p| p.size).filter(|_| self.ground.is_some()) else { return Ok(false) };
        // What was not asked for says nothing about the past.
        let wants_light = view.want_sun || view.want_sky;
        if wants_light && !self.had_light {
            self.before = None;
        }
        self.had_light = wants_light;
        self.number += 1;
        let slot = (self.number % AHEAD as u64) as usize;
        self.wait(self.frames[slot].until)?;
        let number = self.number;
        if number.is_multiple_of(FORGET) {
            // Some that an older picture has may still be in use.
            self.finish()?;
            self.known.retain(|_, k| k.used + FORGET > number);
        }

        // What has bones: new places of the vertices, and a tree for each
        struct Build {
            key: usize,
            inputs: Triangles12,
            first_vertex: u32,
            bones: Option<u32>,
            at: u64,
            scratch: u64,
            result: u64,
        }
        let (mut vertices, mut tree_size, mut scratch_size) = (0u32, 0u64, 0u64);
        let mut builds: Vec<Build> = Vec::new();
        let mut keys = Vec::with_capacity(moving.len());
        for m in moving {
            let key = self.know(&m.mesh)?;
            keys.push(key);
            let known = &self.known[&key];
            let count = m.mesh.corners.len() as u32;
            let is_new = known.tree.is_none() && !builds.iter().any(|b| b.key == key && b.bones.is_none());
            if m.bones.is_none() && !is_new {
                continue;
            }
            let mut inputs = Triangles12 {
                kind: 0,
                flags: 1,
                transform: 0,
                index_format: 57, // DXGI_FORMAT_R16_UINT
                vertex_format: 6,
                index_count: m.mesh.indices.len() as u32,
                vertex_count: count,
                indices: known.indices.gpu,
                vertices: known.corners.gpu,
                stride: size_of::<Corner>() as u64,
            };
            if m.bones.is_some() {
                inputs.stride = 12;
            }
            let flags = if m.bones.is_some() { QUICK_TO_BUILD } else { QUICK_TO_TRACE };
            let needs = self.card.sizes(&TreeInputs12 { kind: 1, flags, count: 1, layout: 0, of: (&raw const inputs) as u64 });
            let [scratch, result] = [needs.scratch, needs.result].map(|n| n.next_multiple_of(TREE_STEP));
            builds.push(Build { key, inputs, first_vertex: vertices, bones: m.bones.map(|b| b[0]), at: tree_size, scratch: scratch_size, result });
            scratch_size += scratch;
            if m.bones.is_some() {
                vertices += count;
                tree_size += result;
            } else {
                let tree = self.card.memory(result, Where::Card, TREE)?;
                if let Some(known) = self.known.get_mut(&key) {
                    known.tree = Some(tree);
                }
            }
        }
        let count = self.ground.as_ref().map_or(0, |g| g.things.len()) + moving.len();
        let mut all = TreeInputs12 { kind: 0, flags: QUICK_TO_TRACE, count: count as u32, layout: 0, of: 0 };
        let all_needs = self.card.sizes(&all);
        let moved = self.room(|r| &mut r.moved, 12 * u64::from(vertices).max(1), UNORDERED)?;
        let trees = self.room(|r| &mut r.trees, tree_size.max(TREE_STEP), TREE)?;
        let top = self.room(|r| &mut r.all, all_needs.result, TREE)?;
        let scratch = self.room(|r| &mut r.scratch, scratch_size.max(all_needs.scratch), UNORDERED)?;

        // What the processor writes: numbers, bones, things
        let bones_at = size_of::<Now>().next_multiple_of(256);
        let things_at = (bones_at + size_of_val(bones)).next_multiple_of(256);
        let needs = (things_at + count * size_of::<Thing12>()) as u64;
        if self.frames[slot].written.size < needs {
            // This picture's old one is done.
            self.frames[slot].written = self.card.memory(needs + needs / 2, Where::Written, UPLOADED)?;
        }
        let (Some(ground), Some(p)) = (&self.ground, &self.pictures) else { return Ok(false) };
        let f = &self.frames[slot];
        let (to, gpu) = (f.written.cpu, f.written.gpu);
        let now = Now {
            eye: view.eye,
            frame: number as u32,
            right: view.right,
            flags: u32::from(view.want_sun) | u32::from(view.want_sky) << 1 | u32::from(self.before.is_some()) << 2 | u32::from(view.want_sky && view.sky_rays == 0) << 3 | u32::from(view.alone) << 4 | u32::from(view.sky_rays == 0) << 5,
            up: view.up,
            sky_rays: view.sky_rays.max(1),
            forward: view.forward,
            reach: 120.0,
            lens: view.lens,
            sun: view.sun,
            sun_size: 0.0047,
            sun_color: view.sun_color,
            sky_light: view.sky_light,
            size,
            bounce: view.bounce,
            longest: LONGEST,
            before: self.before.unwrap_or([0.0; 16]),
            lens_hands: view.lens_hands,
            sky_color: view.sky_color,
            fog_start: view.fog[0],
            fog_color: view.fog_color,
            fog_grows: view.fog[1],
            sun_light: view.sun_light,
            wet: if view.alone { view.wet } else { 0.0 },
        };
        to.cast::<Now>().write(now);
        to.add(bones_at).copy_from_nonoverlapping(bones.as_ptr().cast(), size_of_val(bones));
        let things = to.add(things_at).cast::<Thing12>();
        things.copy_from_nonoverlapping(ground.things.as_ptr(), ground.things.len());
        let mut bent = builds.iter().filter(|b| b.bones.is_some());
        for (i, (m, key)) in moving.iter().zip(&keys).enumerate() {
            let tree = match m.bones {
                Some(_) => bent.next().map(|b| trees + b.at),
                None => self.known[key].tree.as_ref().map(|t| t.gpu),
            };
            let mask = if m.is_player { 2 } else { 1 };
            things.add(ground.things.len() + i).write(Thing12 { transform: m.transform, id_and_mask: mask << 24 | MOVES, hit_and_flags: 0, tree: tree.unwrap_or(0) });
        }

        let l = f.orders.begin()?;
        let first = slot as u32 * TIMES;
        let time = |i| l.EndQuery(self.queries.0, 2, first + i); // D3D12_QUERY_TYPE_TIMESTAMP
        time(0);
        l.SetDescriptorHeaps(1, &ground.table.0);
        l.SetComputeRootSignature(self.root.0);
        l.SetComputeRootConstantBufferView(0, gpu);
        let job = |numbers: [u32; 4]| l.SetComputeRoot32BitConstants(1, 4, numbers.as_ptr().cast(), 0);
        if vertices > 0 {
            l.SetPipelineState(self.pipelines[3].0);
            l.SetComputeRootShaderResourceView(6, gpu + bones_at as u64);
            l.SetComputeRootUnorderedAccessView(7, moved);
            for b in &builds {
                let Some(bone) = b.bones else { continue };
                l.SetComputeRootShaderResourceView(3, b.inputs.vertices);
                job([bone, b.first_vertex, b.inputs.vertex_count, 0]);
                l.Dispatch(b.inputs.vertex_count.div_ceil(64), 1, 1);
            }
            let after = [barrier(self.rooms.moved.as_ref().map_or(null_mut(), |m| m.at.0), UNORDERED, READ), WRITTEN];
            l.ResourceBarrier(1, after.as_ptr());
        }
        for b in &mut builds {
            let to = match b.bones {
                Some(_) => {
                    b.inputs.vertices = moved + 12 * u64::from(b.first_vertex);
                    trees + b.at
                }
                None => self.known[&b.key].tree.as_ref().map_or(0, |t| t.gpu),
            };
            let flags = if b.bones.is_some() { QUICK_TO_BUILD } else { QUICK_TO_TRACE };
            let inputs = TreeInputs12 { kind: 1, flags, count: 1, layout: 0, of: (&raw const b.inputs) as u64 };
            debug_assert!(b.result > 0);
            l.BuildRaytracingAccelerationStructure(&TreeDesc12 { to, inputs, from: 0, scratch: scratch + b.scratch }, 0, null());
        }
        l.ResourceBarrier(1, &WRITTEN);
        all.of = gpu + things_at as u64;
        l.BuildRaytracingAccelerationStructure(&TreeDesc12 { to: top, inputs: all, from: 0, scratch }, 0, null());
        l.ResourceBarrier(1, &WRITTEN);
        time(1);

        let shared = |before, after| [&p.shared[0], &p.shared[1]].map(|s| barrier(s.ours.0, before, after));
        l.ResourceBarrier(2, shared(COMMON, UNORDERED).as_ptr());
        self.show(l, ground, top);
        let turn = (number & 1) as u32;
        let pass = |pipeline: usize, numbers| {
            l.SetPipelineState(self.pipelines[pipeline].0);
            job(numbers);
            l.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            l.ResourceBarrier(1, &WRITTEN);
        };
        pass(0, [turn, 0, 0, 0]);
        time(2);
        if wants_light {
            pass(1, [turn, 0, 0, 0]);
        }
        for (from, to, step) in [(WORK + 1, WORK, 1), (WORK, WORK + 1, 2), (WORK + 1, WORK, 4), (WORK, LIGHT as u32, 8)].into_iter().filter(|_| wants_light) {
            pass(2, [turn, from, to, step]);
        }
        let mut last = shared(UNORDERED, COMMON).to_vec();
        if vertices > 0 {
            last.push(barrier(self.rooms.moved.as_ref().map_or(null_mut(), |m| m.at.0), READ, UNORDERED));
        }
        l.ResourceBarrier(last.len() as u32, last.as_ptr());
        time(3);
        l.ResolveQueryData(self.queries.0, 2, first, LATE, self.times.at.0, u64::from(first) * 8);

        self.send(l)?;
        self.frames[slot].until = self.value;
        self.before = Some(view.full);
        Ok(true)
    }
    /// What all rays need
    unsafe fn show(&self, l: List12, ground: &Ground, top: u64) {
        let mut table = 0;
        Heap12(ground.table.0).GetGPUDescriptorHandleForHeapStart(&mut table);
        for (at, address) in [(2, top), (3, ground.indices.gpu), (4, ground.places.gpu), (5, ground.parts.gpu), (6, ground.corners.gpu)] {
            l.SetComputeRootShaderResourceView(at, address);
        }
        l.SetComputeRootDescriptorTable(8, table);
        l.SetComputeRootDescriptorTable(9, table + (OWN as u64) * u64::from(self.card.0.GetDescriptorHandleIncrementSize(0)));
    }
    unsafe fn send(&mut self, l: List12) -> Done {
        // Each waits for the other on the card, not here.
        let queue = Queue12(self.queue.0);
        if let Some(eleven) = &self.eleven {
            check(eleven.context().Signal(eleven.fence.0, self.value + 1), "Signal of Direct3D 11")?;
            eleven.context().Flush();
            check(queue.Wait(self.fence.0, self.value + 1), "Wait")?;
        }
        self.run(l)?;
        check(queue.Signal(self.fence.0, self.value + 2), "Signal")?;
        if let Some(eleven) = &self.eleven {
            check(eleven.context().Wait(eleven.fence.0, self.value + 2), "Wait of Direct3D 11")?;
        }
        self.value += 2;
        Ok(())
    }
    /// After [`draw`](Self::draw) in the same picture, between the copies into the first and the last of [`mirrors`](Self::mirrors), and that
    /// from the second. False: there is nothing yet
    /// # Safety
    /// Only the thread that draws
    pub unsafe fn draw_mirrors(&mut self) -> Done<bool> {
        let (Some(ground), Some(p), Some(top)) = (&self.ground, &self.pictures, &self.rooms.all) else { return Ok(false) };
        let Some(m) = p.mirrors.as_ref().filter(|_| self.number > 0) else { return Ok(false) };
        let slot = (self.number % AHEAD as u64) as usize;
        let f = &self.frames[slot];
        let l = f.late.begin()?;
        let first = slot as u32 * TIMES + LATE;
        l.EndQuery(self.queries.0, 2, first);
        l.SetDescriptorHeaps(1, &ground.table.0);
        l.SetComputeRootSignature(self.root.0);
        l.SetComputeRootConstantBufferView(0, f.written.gpu);
        self.show(l, ground, top.gpu);
        let shared = |before, after| [&p.shared[0], &m.shared[0], &m.shared[1], &m.shared[2]].map(|s| barrier(s.ours.0, before, after));
        l.ResourceBarrier(4, shared(COMMON, UNORDERED).as_ptr());
        let had = u32::from(self.had_mirrors + 1 == self.number);
        for pipeline in [4, 5] {
            l.SetPipelineState(self.pipelines[pipeline].0);
            l.SetComputeRoot32BitConstants(1, 4, [(self.number & 1) as u32, had, 0, 0].as_ptr().cast(), 0);
            l.Dispatch(p.size[0].div_ceil(8), p.size[1].div_ceil(8), 1);
            l.ResourceBarrier(1, &WRITTEN);
        }
        l.ResourceBarrier(4, shared(UNORDERED, COMMON).as_ptr());
        l.EndQuery(self.queries.0, 2, first + 1);
        l.ResolveQueryData(self.queries.0, 2, first, TIMES - LATE, self.times.at.0, u64::from(first) * 8);
        self.send(l)?;
        self.frames[slot].until = self.value;
        self.had_mirrors = self.number;
        Ok(true)
    }
    /// For tests without Direct3D 11: copies one of the [`pictures`](Self::pictures) from rows of four halves, or into them, and waits.
    /// # Safety
    /// `picture` is one of them, and `rows` has its size.
    #[allow(dead_code)]
    pub unsafe fn copy(&mut self, picture: Raw, rows: &mut [[u16; 4]], size: [u32; 2], into_picture: bool) -> Done {
        let [width, height] = size;
        let row = (width * 8).next_multiple_of(256);
        let (kind, state) = if into_picture { (Where::Written, UPLOADED) } else { (Where::ReadBack, COPIED_TO) };
        let buffer = self.card.memory(u64::from(row * height), kind, state)?;
        let lines = |at: u32| buffer.cpu.add((at * row) as usize).cast::<[u16; 4]>();
        if into_picture {
            (0..height).zip(rows.chunks(width as usize)).for_each(|(y, line)| lines(y).copy_from_nonoverlapping(line.as_ptr(), line.len()));
        }
        let orders = Orders::new(self.card)?;
        let list = orders.begin()?;
        let place = Copy12 { resource: buffer.at.0, of_rows: 1, offset: 0, format: RGBA16_FLOAT, width, height, depth: 1, row };
        let there = Copy12 { resource: picture, of_rows: 0, offset: 0, format: 0, width: 0, height: 0, depth: 0, row: 0 };
        let (to, from) = if into_picture { (&there, &place) } else { (&place, &there) };
        let state = if into_picture { COPIED_TO } else { 0x800 };
        list.ResourceBarrier(1, &barrier(picture, COMMON, state));
        list.CopyTextureRegion(to, 0, 0, 0, from, null());
        list.ResourceBarrier(1, &barrier(picture, state, COMMON));
        self.run(list)?;
        self.finish()?;
        if !into_picture {
            (0..height).zip(rows.chunks_mut(width as usize)).for_each(|(y, line)| line.as_mut_ptr().copy_from_nonoverlapping(lines(y), line.len()));
        }
        Ok(())
    }
    /// The next picture is not like the last one.
    pub fn start_anew(&mut self) {
        self.before = None;
    }
    /// Of the picture before the last ones
    pub fn times(&self) -> Times {
        let slot = ((self.number + 1) % AHEAD as u64) as usize;
        // SAFETY: there are so many, and nobody but the card writes them.
        let t = unsafe { self.times.cpu.cast::<[u64; TIMES as usize]>().add(slot).read_volatile() };
        let [build, trace, clean, mirrors] = [0, 1, 2, 4].map(|i| t[i + 1].saturating_sub(t[i]) as f64 * 1000.0 / self.ticks as f64);
        Times { build, trace, clean, mirrors }
    }
}
impl Drop for Rays {
    fn drop(&mut self) {
        // SAFETY: as for all of these. Lost or not, nothing else can be done now.
        unsafe {
            let _ = self.finish();
        }
    }
}

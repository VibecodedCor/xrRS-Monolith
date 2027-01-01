//! Writes down orders for the graphics card. The engine binds things one by one; here they are kept, and turned into a pipeline,
//! tables of descriptors and barriers right before something is drawn. Only what changed is looked at again.

use super::gpu::{gpu, Orders};
use super::heaps::{key_of, Chunks, QuickMap, Row};
use super::memory::{Buffer, Gone, Pages, Place};
use super::objects::Object;
use super::picture::{self, lying, part_of, placed, State, View, Way, SEEN};
use super::pipelines::{self, first_address, kind_of, Key, Parts, BY_ADDRESS, DRAWS, FIRST};
use super::times::{self, Of, Report, Times};
use super::thing::{self, Held};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{OnceLock, PoisonError};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub const KINDS: usize = 6;
pub const COMPUTE: usize = 5;
const MOST_VIEWS: usize = 128;
const MOST_NUMBERS: usize = 14;
const MOST_SAMPLERS: usize = 16;
const MOST_WRITTEN: usize = 8;
const MOST_TARGETS: usize = 8;
/// So many batches wait for the graphics card at most.
const AHEAD: u64 = 2;

/// What a kind of shader has bound
struct Stage {
    shader: Held,
    views: [Held; MOST_VIEWS],
    numbers: [Held; MOST_NUMBERS],
    /// The addresses in the table of now
    numbers_sent: [u64; MOST_NUMBERS],
    samplers: [Held; MOST_SAMPLERS],
    /// One of the views is of things that move, which have another address each time.
    moves: bool,
    /// The key of the views in the table of now
    views_sent: u128,
    /// Has to be looked at before the next draw, a bit each: 1 << [`pipelines::VIEWS`] and so on
    changed: u32,
}
impl Stage {
    fn new() -> Self {
        Self {
            shader: Held::NONE,
            views: [const { Held::NONE }; MOST_VIEWS],
            numbers: [const { Held::NONE }; MOST_NUMBERS],
            numbers_sent: [0; MOST_NUMBERS],
            samplers: [const { Held::NONE }; MOST_SAMPLERS],
            moves: false,
            views_sent: 0,
            changed: !0,
        }
    }
}

pub struct Line {
    orders: Orders,
    /// Another thread writes down orders with it, see [`line_new`]. It changes no states, and never waits.
    is_other: bool,
    /// What an other one wants to be in a state before its orders
    wants: Vec<(Held, core::ops::Range<u32>, State)>,
    /// There was no room for something: the orders are worth nothing.
    failed: bool,
    /// What its rows and pages are for now. No other line has the same number, and this one only until the next batch.
    mark: u64,
    chunks: Chunks,
    pages: Pages,
    /// Rows of views that are there already in this batch, by [`key_of`] their things
    known_views: QuickMap<u128, Row>,
    /// The heap of samplers, its number, and the rows of it that this one has asked for
    samplers: (ID3D12DescriptorHeap, u64),
    known_samplers: QuickMap<u128, Row>,
    known_pipelines: QuickMap<Key, Option<ID3D12PipelineState>>,
    /// Questions that have begun
    open: Vec<Held>,
    times: Times,
    report: Report,
    barriers: Vec<D3D12_RESOURCE_BARRIER>,

    stages: [Stage; KINDS],
    targets: [Held; MOST_TARGETS],
    depth: Held,
    written: [Held; MOST_WRITTEN],
    topology: u32,
    layout: Held,
    vertices: (Held, u32),
    indices: Held,
    sides: Held,
    depth_state: (Held, u32),
    blend: (Held, [f32; 4], u32),
    viewport: Option<[f32; 6]>,
    rectangle: Option<[i32; 4]>,

    /// What the list has: nothing at the begin of a batch
    targets_changed: bool,
    pipeline_changed: bool,
    parts_changed: bool,
    written_changed: bool,
    has_signatures: [bool; 2],
    pipeline: Option<(Key, Option<ID3D12PipelineState>)>,
    topology_sent: u32,
    vertices_sent: [u64; 2],
    indices_sent: u64,
}

/// What was bound, see [`Line::bound`]: the first view and sampler of pixel shaders, the first numbers of vertex shaders, and the rest
pub struct Before {
    shaders: [Held; DRAWS],
    view: Held,
    numbers: Held,
    sampler: Held,
    topology: u32,
    layout: Held,
    vertices: (Held, u32),
    indices: Held,
    sides: Held,
    depth_state: (Held, u32),
    blend: (Held, [f32; 4], u32),
    viewport: Option<[f32; 6]>,
    rectangle: Option<[i32; 4]>,
}

/// The line of another thread
pub struct Own(UnsafeCell<Line>);
struct Only(UnsafeCell<Line>);
// SAFETY: only the thread that draws comes here.
unsafe impl Send for Only {}
unsafe impl Sync for Only {}
static LINE: OnceLock<Only> = OnceLock::new();

/// That of a context: of another thread, or of the one that draws
/// # Safety
/// Only the thread that has it, and nothing of it is kept across a call to somebody else.
#[inline]
pub unsafe fn line(context: Object) -> &'static mut Line {
    match thing::of(context) {
        Some(thing::Thing { body: thing::Body::Line(Some(own)), .. }) => &mut *own.0.get(),
        _ => now(),
    }
}
pub unsafe fn now() -> &'static mut Line {
    &mut *LINE.get_or_init(|| Only(UnsafeCell::new(Line::new(gpu().orders().expect("room for orders"), false)))).0.get()
}

fn whole() -> RECT {
    RECT { left: 0, top: 0, right: 16384, bottom: 16384 }
}

impl Line {
    unsafe fn new(orders: Orders, is_other: bool) -> Self {
        let samplers = {
            let all = gpu().samplers.lock().unwrap_or_else(PoisonError::into_inner);
            (all.seen.heap.clone(), all.number)
        };
        let mut new = Self {
            orders,
            is_other,
            wants: Vec::new(),
            failed: false,
            mark: 0,
            chunks: Chunks::default(),
            pages: Pages::default(),
            known_views: Default::default(),
            samplers,
            known_samplers: Default::default(),
            known_pipelines: Default::default(),
            open: Vec::new(),
            times: Times::default(),
            report: Report::default(),
            barriers: Vec::new(),
            stages: core::array::from_fn(|_| Stage::new()),
            targets: [const { Held::NONE }; MOST_TARGETS],
            depth: Held::NONE,
            written: [const { Held::NONE }; MOST_WRITTEN],
            topology: 0,
            layout: Held::NONE,
            vertices: (Held::NONE, 0),
            indices: Held::NONE,
            sides: Held::NONE,
            depth_state: (Held::NONE, 0),
            blend: (Held::NONE, [1.0; 4], u32::MAX),
            viewport: None,
            rectangle: None,
            targets_changed: true,
            pipeline_changed: true,
            parts_changed: true,
            written_changed: true,
            has_signatures: [false; 2],
            pipeline: None,
            topology_sent: 0,
            vertices_sent: [0; 2],
            indices_sent: 0,
        };
        new.begin();
        new
    }
    pub fn list(&self) -> &ID3D12GraphicsCommandList {
        &self.orders.list
    }
    /// A new batch
    unsafe fn begin(&mut self) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.mark = NEXT.fetch_add(1, Relaxed);
        self.known_views.clear();
        self.begin_list();
    }
    /// The list knows nothing yet.
    unsafe fn begin_list(&mut self) {
        {
            let all = gpu().samplers.lock().unwrap_or_else(PoisonError::into_inner);
            if all.number != self.samplers.1 {
                self.samplers = (all.seen.heap.clone(), all.number);
                self.known_samplers.clear();
            }
        }
        self.list().SetDescriptorHeaps(&[Some(gpu().seen.heap.clone()), Some(self.samplers.0.clone())]);
        self.forget();
    }
    /// What is bound is told again, as the list may have something else.
    fn forget(&mut self) {
        for s in &mut self.stages {
            (s.changed, s.views_sent, s.numbers_sent) = (!0, 0, [0; MOST_NUMBERS]);
        }
        (self.targets_changed, self.pipeline_changed, self.parts_changed, self.written_changed) = (true, true, true, true);
        self.has_signatures = [false; 2];
        self.pipeline = None;
        (self.topology_sent, self.vertices_sent, self.indices_sent) = (0, [0; 2], 0);
    }

    // ---- what is bound ----

    /// As at the begin
    pub unsafe fn clear_state(&mut self) {
        for s in &mut self.stages {
            *s = Stage::new();
        }
        self.targets = [const { Held::NONE }; MOST_TARGETS];
        self.written = [const { Held::NONE }; MOST_WRITTEN];
        (self.depth, self.topology, self.layout) = (Held::NONE, 0, Held::NONE);
        (self.vertices, self.indices, self.sides) = ((Held::NONE, 0), Held::NONE, Held::NONE);
        (self.depth_state, self.blend) = ((Held::NONE, 0), (Held::NONE, [1.0; 4], u32::MAX));
        (self.viewport, self.rectangle) = (None, None);
        self.forget();
    }
    pub fn topology(&mut self, to: u32) {
        self.topology = to;
        self.pipeline_changed = true;
    }
    pub unsafe fn layout(&mut self, to: Object) {
        self.pipeline_changed |= self.layout.set(to);
    }
    pub unsafe fn shader(&mut self, kind: usize, to: Object) {
        if self.stages[kind].shader.set(to) {
            self.stages[kind].changed = !0; // it may want more places than the last one
            self.pipeline_changed = true;
        }
    }
    pub unsafe fn view(&mut self, kind: usize, place: usize, to: Object) {
        if self.stages[kind].views[place].set(to) {
            self.stages[kind].moves |= thing::view(to).is_some_and(|v| matches!(v.way, Way::SeenMoving { .. }));
            self.stages[kind].changed |= 1 << pipelines::VIEWS;
        }
    }
    pub unsafe fn numbers(&mut self, kind: usize, place: usize, to: Object) {
        if self.stages[kind].numbers[place].set(to) {
            self.stages[kind].changed |= 1 << pipelines::NUMBERS;
        }
    }
    pub unsafe fn sampler(&mut self, kind: usize, place: usize, to: Object) {
        if self.stages[kind].samplers[place].set(to) {
            self.stages[kind].changed |= 1 << pipelines::SAMPLERS;
        }
    }
    pub unsafe fn first_sampler_from(&mut self, kind: usize, place: usize) {
        let from = self.stages[kind].samplers[place].get();
        self.sampler(kind, 0, from);
    }
    pub unsafe fn targets(&mut self, to: &[Object], depth: Object) {
        for (i, now) in self.targets.iter_mut().enumerate() {
            self.targets_changed |= now.set(to.get(i).copied().unwrap_or(core::ptr::null_mut()));
        }
        self.targets_changed |= self.depth.set(depth);
        self.pipeline_changed |= self.targets_changed;
        if self.targets_changed {
            // What is drawn to can't be read, and what no longer is can be.
            self.stages.iter_mut().for_each(|s| s.changed |= 1 << pipelines::VIEWS);
        }
    }
    pub fn targets_now(&self) -> ([Object; MOST_TARGETS], Object) {
        (core::array::from_fn(|i| self.targets[i].get()), self.depth.get())
    }
    pub unsafe fn written(&mut self, place: usize, to: Object) {
        if self.written[place].set(to) {
            self.written_changed = true;
            self.stages[COMPUTE].changed |= 1 << pipelines::VIEWS;
        }
    }
    pub unsafe fn vertices(&mut self, buffer: Object, stride: u32) {
        self.vertices.0.set(buffer);
        self.vertices.1 = stride;
    }
    pub unsafe fn indices(&mut self, buffer: Object) {
        self.indices.set(buffer);
    }
    pub unsafe fn sides(&mut self, to: Object) {
        self.pipeline_changed |= self.sides.set(to);
        self.parts_changed = true;
    }
    pub unsafe fn depth_state(&mut self, to: Object, reference: u32) {
        self.pipeline_changed |= self.depth_state.0.set(to);
        self.depth_state.1 = reference;
        self.parts_changed = true;
    }
    pub unsafe fn blending(&mut self, to: Object, factor: &[f32; 4], mask: u32) {
        self.pipeline_changed |= self.blend.0.set(to) | (self.blend.2 != mask);
        (self.blend.1, self.blend.2) = (*factor, mask);
        self.parts_changed = true;
    }
    pub fn viewport(&mut self, to: Option<[f32; 6]>) {
        self.viewport = to;
        self.parts_changed = true;
    }
    pub fn viewport_now(&self) -> Option<[f32; 6]> {
        self.viewport
    }
    pub fn rectangle(&mut self, to: Option<[i32; 4]>) {
        self.rectangle = to;
        self.parts_changed = true;
    }

    /// Everything that [`bind`](Self::bind) can put back, for who draws between two draws of the engine
    pub unsafe fn bound(&self) -> Before {
        let hold = |h: &Held| Held::new(h.get());
        let s = &self.stages;
        Before {
            shaders: core::array::from_fn(|kind| hold(&s[kind].shader)),
            view: hold(&s[0].views[0]),
            numbers: hold(&s[1].numbers[0]),
            sampler: hold(&s[0].samplers[0]),
            topology: self.topology,
            layout: hold(&self.layout),
            vertices: (hold(&self.vertices.0), self.vertices.1),
            indices: hold(&self.indices),
            sides: hold(&self.sides),
            depth_state: (hold(&self.depth_state.0), self.depth_state.1),
            blend: (hold(&self.blend.0), self.blend.1, self.blend.2),
            viewport: self.viewport,
            rectangle: self.rectangle,
        }
    }
    pub unsafe fn bind(&mut self, b: Before) {
        for (kind, shader) in b.shaders.iter().enumerate() {
            self.shader(kind, shader.get());
        }
        self.view(0, 0, b.view.get());
        self.numbers(1, 0, b.numbers.get());
        self.sampler(0, 0, b.sampler.get());
        self.topology(b.topology);
        self.layout(b.layout.get());
        self.vertices(b.vertices.0.get(), b.vertices.1);
        self.indices(b.indices.get());
        self.sides(b.sides.get());
        self.depth_state(b.depth_state.0.get(), b.depth_state.1);
        self.blending(b.blend.0.get(), &b.blend.1, b.blend.2);
        self.viewport(b.viewport);
        self.rectangle(b.rectangle);
    }

    // ---- barriers ----

    fn send_barriers(&mut self) {
        if !self.barriers.is_empty() {
            // SAFETY: what they name is held by who named it
            unsafe { self.orders.list.ResourceBarrier(&self.barriers) };
            self.barriers.clear();
        }
    }
    unsafe fn want(&mut self, object: Object, mips: core::ops::Range<u32>, state: State) {
        if let Some(p) = thing::picture(object) {
            if p.stays && state == SEEN {
                return;
            }
            if !self.is_other {
                return p.want(mips, state, &mut self.barriers);
            }
        } else if let Some(b) = thing::buffer(object) {
            if !self.is_other || b.stays.load(Relaxed) {
                return self.want_buffer(b, state);
            }
        }
        // The one that draws sees to the states once, before the whole list: nothing in it can be read and written to by turns.
        const WRITES: i32 = D3D12_RESOURCE_STATE_RENDER_TARGET.0
            | D3D12_RESOURCE_STATE_DEPTH_WRITE.0
            | D3D12_RESOURCE_STATE_UNORDERED_ACCESS.0
            | D3D12_RESOURCE_STATE_COPY_DEST.0;
        let mut is_there = false;
        for (of, known, before) in &mut self.wants {
            let overlap = known.is_empty() && mips.is_empty() || known.start < mips.end && mips.start < known.end;
            if of.get() != object || !overlap {
                continue;
            }
            if *before != state && ((before.0 | state.0) & WRITES != 0 || *known != mips) {
                static SAID: AtomicBool = AtomicBool::new(false);
                if !SAID.swap(true, Relaxed) {
                    super::events::say("* GPU: another thread reads and writes one picture, so its part is drawn by the one that draws");
                }
                self.failed = true;
                return;
            }
            if *known == mips {
                *before |= state;
                is_there = true;
            }
        }
        if !is_there {
            self.wants.push((Held::new(object), mips, state));
        }
    }
    /// Whoever reads a picture that stays does not ask for its state.
    unsafe fn put_back(&mut self, object: Object) {
        if let Some(p) = thing::picture(object).filter(|p| p.stays) {
            p.want(0..u32::MAX, SEEN, &mut self.barriers);
            self.send_barriers();
        }
    }
    /// A buffer begins each batch without any state, and may go from there to the first one that is wanted without a word.
    unsafe fn want_buffer(&mut self, b: &Buffer, state: State) {
        let Place::Own(resource, now, batch) = &b.place else { return };
        const WRITES: i32 = D3D12_RESOURCE_STATE_UNORDERED_ACCESS.0 | D3D12_RESOURCE_STATE_COPY_DEST.0;
        if b.stays.load(Relaxed) {
            if state.0 & WRITES == 0 {
                return;
            }
            // From now on it is looked after. In a new batch it has no state.
            b.stays.store(false, Relaxed);
            self.send();
        }
        let is_first = batch.replace(gpu().draws.now()) != gpu().draws.now();
        let before = if is_first { D3D12_RESOURCE_STATE_COMMON } else { now.get() };
        if before.0 & state.0 == state.0 && before.0 != 0 {
            return;
        }
        if before.0 & WRITES == 0 && state.0 & WRITES == 0 {
            now.set(before | state); // one more who reads
            return;
        }
        let to = if state.0 & WRITES != 0 { state } else { D3D12_RESOURCE_STATE_GENERIC_READ };
        if before.0 != 0 {
            self.barriers.push(picture::changes(resource, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, before, to));
        }
        now.set(if before.0 != 0 { to } else { state });
    }

    // ---- right before a draw ----

    unsafe fn take_views(&mut self, count: usize) -> Row {
        if let Some(row) = self.chunks.take(&gpu().seen, count) {
            return row;
        }
        if self.is_other {
            self.failed = true;
            return Row::NONE;
        }
        // All are in use: what there is so far has to be done first.
        self.finish();
        gpu().clean_up();
        self.chunks.take(&gpu().seen, count).expect("room for descriptors")
    }
    /// What the targets are of, if it can't be read meanwhile
    fn is_drawn_to(&self, view: &View) -> bool {
        // SAFETY: held
        let same = |other: &Held| unsafe { thing::view(other.get()) }.is_some_and(|o| o.of.get() == view.of.get() && o.mips.start < view.mips.end && view.mips.start < o.mips.end);
        self.targets.iter().any(same) || same(&self.depth)
    }
    fn is_written_to(&self, view: &View) -> bool {
        // SAFETY: held
        self.written.iter().any(|w| unsafe { thing::view(w.get()) }.is_some_and(|o| o.of.get() == view.of.get()))
    }
    /// Tells the list which pictures, numbers and samplers a kind of shader has
    unsafe fn tables(&mut self, kind: usize) {
        let Some(code) = thing::code(self.stages[kind].shader.get()) else { return };
        let (needs, device) = (&code.needs, &gpu().device);
        let (is_compute, first) = (kind == COMPUTE, FIRST[kind]);
        let set = |me: &Self, table: u32, row: &Row| {
            if is_compute { me.list().SetComputeRootDescriptorTable(first + table, row.gpu) } else { me.list().SetGraphicsRootDescriptorTable(first + table, row.gpu) }
        };
        let changed = core::mem::take(&mut self.stages[kind].changed);

        let count = needs.views.len().min(MOST_VIEWS);
        let moves = self.stages[kind].moves;
        if count != 0 && (changed & 1 << pipelines::VIEWS != 0 || moves) {
            let nothing = gpu().nothing.get().unwrap();
            let (mut from, mut ids) = ([D3D12_CPU_DESCRIPTOR_HANDLE::default(); MOST_VIEWS], [0u64; MOST_VIEWS]);
            for (i, &dimension) in needs.views[..count].iter().enumerate() {
                (from[i], ids[i]) = (nothing.seen(dimension), !u64::from(dimension));
                let object = self.stages[kind].views[i].get();
                if let Some(view) = thing::view(object).filter(|_| dimension != 0) {
                    let Way::Seen(slot) = &view.way else { continue };
                    let stays = thing::picture(view.of.get()).is_some_and(|p| p.stays);
                    if !stays && if is_compute { self.is_written_to(view) } else { self.is_drawn_to(view) } {
                        continue;
                    }
                    if !stays {
                        self.want(view.of.get(), view.mips.clone(), SEEN);
                    }
                    (from[i], ids[i]) = (slot.at, thing::id(object));
                }
            }
            let key = key_of(&ids[..count]);
            if moves {
                let row = self.take_views(count);
                gpu().seen.fill(device, &row, &from[..count]);
                let mut still = false;
                for i in 0..MOST_VIEWS {
                    let Some(View { of, way: Way::SeenMoving { count: things, size }, .. }) = thing::view(self.stages[kind].views[i].get()) else { continue };
                    still = true;
                    let Some(buffer) = thing::buffer(of.get()).filter(|_| i < count) else { continue };
                    let (resource, offset) = buffer.resource();
                    write_things(&resource, offset, *things, *size, row.at(i));
                }
                self.stages[kind].moves = still;
                self.stages[kind].views_sent = 0;
                set(self, pipelines::VIEWS, &row);
            } else if self.stages[kind].views_sent != key {
                let row = match self.known_views.get(&key) {
                    Some(row) => *row,
                    None => {
                        let row = self.take_views(count);
                        gpu().seen.fill(device, &row, &from[..count]);
                        self.known_views.insert(key, row);
                        row
                    }
                };
                self.stages[kind].views_sent = key;
                set(self, pipelines::VIEWS, &row);
            }
        }

        let count = (needs.numbers as usize).min(MOST_NUMBERS);
        if count != 0 {
            let (direct, zeros) = (BY_ADDRESS[kind] as usize, gpu().nothing.get().unwrap().zeros.address);
            let mut rest_changed = false;
            for i in 0..count {
                let buffer = thing::buffer(self.stages[kind].numbers[i].get());
                let address = buffer.map_or(zeros, |b| self.pages.address(b, self.mark));
                if address == self.stages[kind].numbers_sent[i] {
                    continue;
                }
                self.stages[kind].numbers_sent[i] = address;
                if i >= direct {
                    rest_changed = true;
                } else {
                    let place = first + first_address(kind) + i as u32;
                    if is_compute { self.list().SetComputeRootConstantBufferView(place, address) } else { self.list().SetGraphicsRootConstantBufferView(place, address) }
                }
            }
            if rest_changed {
                let row = self.take_views(count - direct);
                for i in direct..count {
                    let size = thing::buffer(self.stages[kind].numbers[i].get()).map_or(65536, |b| b.size.next_multiple_of(256).min(65536));
                    let desc = D3D12_CONSTANT_BUFFER_VIEW_DESC { BufferLocation: self.stages[kind].numbers_sent[i], SizeInBytes: size };
                    device.CreateConstantBufferView(Some(&desc), row.at(i - direct));
                }
                set(self, pipelines::NUMBERS, &row);
            }
        }

        let count = (needs.samplers as usize).min(MOST_SAMPLERS);
        if count != 0 && changed & 1 << pipelines::SAMPLERS != 0 {
            let none = gpu().nothing.get().unwrap().sampler.at;
            let (mut from, mut ids) = ([none; MOST_SAMPLERS], [0u64; MOST_SAMPLERS]);
            for i in 0..count {
                let object = self.stages[kind].samplers[i].get();
                if let Some(slot) = thing::sampler(object) {
                    (from[i], ids[i]) = (slot.at, thing::id(object));
                }
            }
            let row = self.row_of_samplers(key_of(&ids[..count]), &from[..count]);
            set(self, pipelines::SAMPLERS, &row);
        }
    }
    unsafe fn row_of_samplers(&mut self, key: u128, from: &[D3D12_CPU_DESCRIPTOR_HANDLE]) -> Row {
        if let Some(row) = self.known_samplers.get(&key) {
            return *row;
        }
        for _ in 0..2 {
            let mut all = gpu().samplers.lock().unwrap_or_else(PoisonError::into_inner);
            let row = if all.number == self.samplers.1 { all.row(&gpu().device, key, from) } else { None };
            if let Some(row) = row {
                self.known_samplers.insert(key, row);
                return row;
            }
            if self.is_other {
                break;
            }
            // Full: all anew. Who still draws with the old heap holds it.
            let next = super::heaps::Samplers::new(&gpu().device, all.number + 1).expect("room for samplers");
            drop(all);
            self.finish();
            *gpu().samplers.lock().unwrap_or_else(PoisonError::into_inner) = next;
            self.begin_list();
        }
        self.failed = true;
        Row::NONE
    }

    unsafe fn send_targets(&mut self) {
        let mut slots = Vec::with_capacity(MOST_TARGETS);
        let count = self.targets.iter().rposition(|t| !t.get().is_null()).map_or(0, |last| last + 1);
        for i in 0..count {
            let object = self.targets[i].get();
            slots.push(D3D12_CPU_DESCRIPTOR_HANDLE::default());
            let Some(view) = thing::view(object) else {
                // A hole between them: any target that writes nothing. There is none, so the first one of a format that is not there
                slots[i] = no_target();
                continue;
            };
            if let Way::Target(all) = &view.way {
                slots[i] = target_slot(view, all);
                self.want(view.of.get(), view.mips.clone(), D3D12_RESOURCE_STATE_RENDER_TARGET);
            }
        }
        let depth = thing::view(self.depth.get()).and_then(|view| {
            self.want(view.of.get(), view.mips.clone(), D3D12_RESOURCE_STATE_DEPTH_WRITE);
            if let Way::Depth(slot) = &view.way { Some(slot.at) } else { None }
        });
        self.list().OMSetRenderTargets(count as u32, Some(slots.as_ptr()).filter(|_| count != 0), false, depth.as_ref().map(|d| d as *const _));
        self.targets_changed = false;
    }
    /// False: there is nothing to draw with
    unsafe fn send_pipeline(&mut self) -> bool {
        if !self.pipeline_changed {
            return matches!(self.pipeline, Some((_, Some(_))));
        }
        self.pipeline_changed = false;
        let mut formats = [0; 8];
        let (mut count, mut samples) = (0, 1);
        for (i, target) in self.targets.iter().enumerate() {
            if let Some(view) = thing::view(target.get()) {
                (formats[i], count) = (view.format, i as u32 + 1);
                samples = thing::picture(view.of.get()).map_or(1, |p| p.form.samples);
            }
        }
        let mut depth_format = 0;
        if let Some(view) = thing::view(self.depth.get()) {
            depth_format = view.format;
            samples = thing::picture(view.of.get()).map_or(1, |p| p.form.samples);
        }
        let parts = Parts {
            shaders: core::array::from_fn(|kind| self.stages[kind].shader.get()),
            layout: self.layout.get(),
            sides: self.sides.get(),
            depth: self.depth_state.0.get(),
            blend: self.blend.0.get(),
        };
        let key = Key {
            shaders: parts.shaders.map(|s| thing::id(s)),
            layout: thing::id(parts.layout),
            sides: thing::id(parts.sides),
            depth: thing::id(parts.depth),
            blend: thing::id(parts.blend),
            sample_mask: self.blend.2,
            topology: kind_of(self.topology),
            formats,
            target_count: count,
            depth_format,
            samples,
        };
        if self.pipeline.as_ref().is_some_and(|(now, _)| *now == key) {
            return matches!(self.pipeline, Some((_, Some(_))));
        }
        let start = times::start();
        let made = match self.known_pipelines.get(&key) {
            _ if parts.shaders[1].is_null() => None,
            Some(known) => known.clone(),
            None => {
                let made = gpu().pipelines.draw(&key, &parts);
                self.known_pipelines.insert(key, made.clone());
                made
            }
        };
        self.times.end(Of::Pipeline, start);
        if let Some(pipeline) = &made {
            self.list().SetPipelineState(pipeline);
        }
        let is_there = made.is_some();
        self.pipeline = Some((key, made));
        is_there
    }
    unsafe fn send_parts(&mut self) {
        self.parts_changed = false;
        let list = self.list();
        if let Some([x, y, w, h, near, far]) = self.viewport {
            list.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: x, TopLeftY: y, Width: w, Height: h, MinDepth: near, MaxDepth: far }]);
        }
        let only_part = thing::sides(self.sides.get()).is_some_and(|s| s.scissor != 0);
        let rectangle = match self.rectangle {
            _ if !only_part => whole(),
            Some([left, top, right, bottom]) => RECT { left, top, right, bottom },
            None => RECT::default(),
        };
        list.RSSetScissorRects(&[rectangle]);
        list.OMSetStencilRef(self.depth_state.1);
        list.OMSetBlendFactor(Some(&self.blend.1));
    }
    /// All that is bound goes to the list. False: nothing can be drawn
    unsafe fn ready(&mut self) -> bool {
        if !self.send_pipeline() {
            return false;
        }
        if !self.has_signatures[0] {
            self.has_signatures[0] = true;
            self.list().SetGraphicsRootSignature(&gpu().pipelines.draws);
        }
        let start = times::start();
        for kind in 0..DRAWS {
            self.tables(kind);
        }
        self.times.end(Of::Tables, start);
        // Room for descriptors may have been made with a new batch, which knows nothing of the above.
        if self.pipeline.is_none() {
            return self.ready();
        }
        if self.targets_changed {
            self.send_targets();
        }
        if self.parts_changed {
            self.send_parts();
        }
        if self.topology_sent != self.topology {
            self.topology_sent = self.topology;
            self.list().IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(self.topology as i32));
        }
        if let Some(b) = thing::buffer(self.vertices.0.get()) {
            if !b.stays.load(Relaxed) {
                self.want(self.vertices.0.get(), 0..0, D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER);
            }
            let (address, stride) = (b.address(), self.vertices.1);
            if self.vertices_sent != [address, stride.into()] {
                self.vertices_sent = [address, stride.into()];
                self.list().IASetVertexBuffers(0, Some(&[D3D12_VERTEX_BUFFER_VIEW { BufferLocation: address, SizeInBytes: b.size, StrideInBytes: stride }]));
            }
        }
        if let Some(b) = thing::buffer(self.indices.get()) {
            if !b.stays.load(Relaxed) {
                self.want(self.indices.get(), 0..0, D3D12_RESOURCE_STATE_INDEX_BUFFER);
            }
            let address = b.address();
            if self.indices_sent != address {
                self.indices_sent = address;
                self.list().IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW { BufferLocation: address, SizeInBytes: b.size, Format: DXGI_FORMAT_R16_UINT }));
            }
        }
        self.send_barriers();
        true
    }
    pub unsafe fn draw(&mut self, vertices: u32, first: u32) {
        let start = times::start();
        if self.ready() {
            self.list().DrawInstanced(vertices, 1, first, 0);
        }
        self.times.end(Of::Draw, start);
    }
    pub unsafe fn draw_indexed(&mut self, indices: u32, instances: u32, first: u32, base: i32, first_instance: u32) {
        let start = times::start();
        if self.ready() {
            self.list().DrawIndexedInstanced(indices, instances, first, base, first_instance);
        }
        self.times.end(Of::Draw, start);
    }
    unsafe fn ready_to_compute(&mut self) -> bool {
        let object = self.stages[COMPUTE].shader.get();
        let Some(code) = thing::code(object) else { return false };
        let Some(pipeline) = gpu().pipelines.compute(thing::id(object), code) else { return false };
        let batch = gpu().draws.now();
        if !self.has_signatures[1] {
            self.has_signatures[1] = true;
            self.list().SetComputeRootSignature(&gpu().pipelines.compute);
        }
        self.tables(COMPUTE);
        let count = (code.needs.written as usize).min(MOST_WRITTEN);
        if count != 0 && self.written_changed {
            let none = gpu().nothing.get().unwrap().written.at;
            let row = self.take_views(count);
            let mut from = Vec::with_capacity(count);
            for i in 0..count {
                let mut at = none;
                if let Some(view) = thing::view(self.written[i].get()) {
                    if let Way::Written(slot) = &view.way {
                        at = slot.at;
                    }
                }
                from.push(at);
            }
            gpu().seen.fill(&gpu().device, &row, &from);
            self.list().SetComputeRootDescriptorTable(pipelines::WRITTEN, row.gpu);
            self.written_changed = false;
        }
        if batch != gpu().draws.now() {
            return self.ready_to_compute(); // see `ready`
        }
        for i in 0..count {
            if let Some(view) = thing::view(self.written[i].get()) {
                self.want(view.of.get(), view.mips.clone(), D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            }
        }
        self.send_barriers();
        // The other kind of pipeline is gone with this.
        self.list().SetPipelineState(&pipeline);
        (self.pipeline, self.pipeline_changed) = (None, true);
        true
    }
    /// What follows sees what the shader wrote.
    unsafe fn computed(&mut self) {
        self.barriers.push(D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() });
        self.drawn_to_changed();
    }
    /// States of pictures may be others than the tables were made for.
    fn drawn_to_changed(&mut self) {
        self.targets_changed = true;
        self.stages.iter_mut().for_each(|s| s.changed |= 1 << pipelines::VIEWS);
    }
    pub unsafe fn compute(&mut self, groups: [u32; 3]) {
        if self.ready_to_compute() {
            self.list().Dispatch(groups[0], groups[1], groups[2]);
            self.computed();
        }
    }
    /// As many groups as a buffer says
    pub unsafe fn compute_from(&mut self, buffer: Object, offset: u32) {
        static SIGNATURE: OnceLock<Option<ID3D12CommandSignature>> = OnceLock::new();
        let signature = SIGNATURE.get_or_init(|| {
            let part = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
            let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &part, NodeMask: 0 };
            let mut to = None;
            gpu().device.CreateCommandSignature(&desc, None::<&ID3D12RootSignature>, &mut to).ok();
            to
        });
        let (Some(signature), Some(b)) = (signature, thing::buffer(buffer)) else { return };
        if !self.ready_to_compute() {
            return;
        }
        self.want_buffer(b, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT);
        self.send_barriers();
        let (resource, at) = b.resource();
        self.list().ExecuteIndirect(signature, 1, &resource, at + u64::from(offset), None::<&ID3D12Resource>, 0);
        self.computed();
    }

    // ---- whole pictures ----

    pub unsafe fn clear_colours(&mut self, target: Object, colour: &[f32; 4]) {
        let Some(View { of, way: Way::Target(all), mips, .. }) = thing::view(target) else { return };
        self.want(of.get(), mips.clone(), D3D12_RESOURCE_STATE_RENDER_TARGET);
        self.send_barriers();
        self.list().ClearRenderTargetView(target_slot(thing::view(target).unwrap(), all), colour, None);
        self.drawn_to_changed();
    }
    pub unsafe fn clear_depth(&mut self, target: Object, depth: f32, stencil: bool) {
        let Some(View { of, way: Way::Depth(slot), mips, format }) = thing::view(target) else { return };
        self.want(of.get(), mips.clone(), D3D12_RESOURCE_STATE_DEPTH_WRITE);
        self.send_barriers();
        let has_stencil = matches!(format, 20 | 45);
        let what = if stencil && has_stencil { D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL } else { D3D12_CLEAR_FLAG_DEPTH };
        self.list().ClearDepthStencilView(slot.at, what, depth, 0, None);
        self.drawn_to_changed();
    }
    /// Zeros in what compute shaders write to
    pub unsafe fn clear_written(&mut self, target: Object) {
        let Some(View { of, way: Way::Written(slot), mips, .. }) = thing::view(target) else { return };
        let row = self.take_views(1);
        gpu().seen.fill(&gpu().device, &row, &[slot.at]);
        self.want(of.get(), mips.clone(), D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        self.send_barriers();
        let resource = match (thing::picture(of.get()), thing::buffer(of.get())) {
            (Some(p), _) => p.resource().clone(),
            (_, Some(b)) => b.resource().0,
            _ => return,
        };
        self.list().ClearUnorderedAccessViewUint(row.gpu, slot.at, &resource, &[0; 4], &[]);
        self.computed();
    }
    /// All of a picture or buffer. What it goes to may be memory that the processor reads, or what it comes from memory that it writes.
    pub unsafe fn copy(&mut self, to: Object, from: Object) {
        match (thing::picture(to), thing::picture(from)) {
            (Some(a), Some(b)) => {
                a.want(0..u32::MAX, D3D12_RESOURCE_STATE_COPY_DEST, &mut self.barriers);
                b.want(0..u32::MAX, D3D12_RESOURCE_STATE_COPY_SOURCE, &mut self.barriers);
                self.send_barriers();
                self.list().CopyResource(a.resource(), b.resource());
            }
            _ => self.copy_part(to, from, None),
        }
        self.put_back(to);
        self.put_back(from);
        self.drawn_to_changed();
    }
    /// Of the largest size, to the begin of the other. Left, top, front, right, bottom, back
    pub unsafe fn copy_part(&mut self, to: Object, from: Object, part: Option<&[u32; 6]>) {
        let part = part.map(|&[left, top, front, right, bottom, back]| D3D12_BOX { left, top, front, right, bottom, back });
        let part = part.as_ref().map(|p| p as *const _);
        match (thing::picture(to), thing::picture(from), thing::buffer(to), thing::buffer(from)) {
            (Some(a), Some(b), ..) => {
                a.want(0..1, D3D12_RESOURCE_STATE_COPY_DEST, &mut self.barriers);
                b.want(0..1, D3D12_RESOURCE_STATE_COPY_SOURCE, &mut self.barriers);
                self.send_barriers();
                self.list().CopyTextureRegion(&part_of(a.resource(), 0), 0, 0, 0, &part_of(b.resource(), 0), part);
            }
            // For the processor: `read_back` has made room in which a picture lies like this.
            (None, Some(b), Some(a), _) => {
                b.want(0..1, D3D12_RESOURCE_STATE_COPY_SOURCE, &mut self.barriers);
                self.send_barriers();
                let (resource, _) = a.resource();
                let size = part.map_or([b.form.size[0], b.form.size[1]], |p| [(*p).right - (*p).left, (*p).bottom - (*p).top]);
                let place = super::read_back::place(size, b.form.format);
                self.list().CopyTextureRegion(&placed(&resource, place), 0, 0, 0, &part_of(b.resource(), 0), part);
                wrote_back(a);
            }
            (None, None, Some(a), Some(b)) => {
                self.want_buffer(a, D3D12_RESOURCE_STATE_COPY_DEST);
                self.want_buffer(b, D3D12_RESOURCE_STATE_COPY_SOURCE);
                self.send_barriers();
                let (first, size) = part.map_or((0, a.size.min(b.size)), |p| ((*p).left, (*p).right - (*p).left));
                let ((to, at), (from, from_at)) = (a.resource(), b.resource());
                self.list().CopyBufferRegion(&to, at, &from, from_at + u64::from(first), size.into());
                wrote_back(a);
            }
            _ => {}
        }
        self.put_back(to);
        self.put_back(from);
        self.drawn_to_changed();
    }
    pub unsafe fn resolve(&mut self, to: Object, from: Object, format: u32) {
        let (Some(a), Some(b)) = (thing::picture(to), thing::picture(from)) else { return };
        a.want(0..1, D3D12_RESOURCE_STATE_RESOLVE_DEST, &mut self.barriers);
        b.want(0..1, D3D12_RESOURCE_STATE_RESOLVE_SOURCE, &mut self.barriers);
        self.send_barriers();
        self.list().ResolveSubresource(a.resource(), 0, b.resource(), 0, DXGI_FORMAT(format as i32));
        self.drawn_to_changed();
    }
    /// Writes the first bytes of a buffer.
    pub unsafe fn write_first(&mut self, to: Object, data: &[u8]) {
        let (Some(b), Ok(piece)) = (thing::buffer(to), gpu().pieces.take(data.len() as u64)) else { return };
        core::ptr::copy_nonoverlapping(data.as_ptr(), piece.to, data.len());
        self.want_buffer(b, D3D12_RESOURCE_STATE_COPY_DEST);
        self.send_barriers();
        let (resource, at) = b.resource();
        self.list().CopyBufferRegion(&resource, at, &piece.of, piece.offset, data.len() as u64);
        gpu().retire(piece);
        self.drawn_to_changed();
    }
    /// All sizes of a picture out of its largest one
    pub unsafe fn make_mips(&mut self, object: Object) {
        let Some(p) = thing::picture(object).filter(|p| p.form.mips > 1 && p.form.is_target) else { return };
        let Some(pipeline) = gpu().pipelines.smaller(p.form.format) else { return };
        let none = gpu().nothing.get().unwrap().sampler.at;
        let samplers = self.row_of_samplers(key_of(&[0]), &[none]);
        for mip in 1..p.form.mips {
            let (seen, target) = (super::heaps::view(), super::heaps::target());
            picture::write_seen(p, mip - 1, 1, &seen);
            picture::write_target(p, mip, &target);
            let row = self.take_views(1);
            gpu().seen.fill(&gpu().device, &row, &[seen.at]);
            p.want(mip - 1..mip, SEEN, &mut self.barriers);
            p.want(mip..mip + 1, D3D12_RESOURCE_STATE_RENDER_TARGET, &mut self.barriers);
            self.send_barriers();
            let list = self.list();
            list.SetGraphicsRootSignature(&gpu().pipelines.draws);
            list.SetPipelineState(&pipeline);
            list.SetGraphicsRootDescriptorTable(pipelines::VIEWS, row.gpu);
            list.SetGraphicsRootDescriptorTable(pipelines::SAMPLERS, samplers.gpu);
            list.OMSetRenderTargets(1, Some(&target.at), false, None);
            let [w, h] = [p.form.size[0], p.form.size[1]].map(|side| (side >> mip).max(1) as f32);
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[whole()]);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(4));
            list.DrawInstanced(3, 1, 0, 0);
        }
        self.forget();
    }
    /// Pixels that the processor wrote into a piece of memory become the picture.
    pub unsafe fn take_written(&mut self, object: Object) {
        let Some(p) = thing::picture(object) else { return };
        let Some(piece) = p.writes.take() else { return };
        let lies = lying(&p.resource().GetDesc(), 1);
        let place = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: piece.offset, ..lies.places[0] };
        p.want(0..1, D3D12_RESOURCE_STATE_COPY_DEST, &mut self.barriers);
        self.send_barriers();
        self.list().CopyTextureRegion(&part_of(p.resource(), 0), 0, 0, 0, &placed(&piece.of, place), None);
        gpu().retire(piece);
        self.drawn_to_changed();
    }

    // ---- batches ----

    /// The graphics card gets all orders so far.
    pub unsafe fn send(&mut self) -> u64 {
        let start = times::start();
        self.send_barriers();
        self.end_questions();
        // They belong to the batch that ends here.
        self.chunks.all.drain(..).for_each(|chunk| gpu().retire(Gone::Chunk(chunk)));
        self.pages.all.drain(..).for_each(|page| gpu().retire(page));
        match gpu().send(&mut self.orders) {
            Ok(number) => {
                self.begin();
                self.times.end(Of::Send, start);
                number
            }
            Err(e) => cant_go_on(&e),
        }
    }
    /// A question can't go on in another list: it is answered with what was drawn so far.
    unsafe fn end_questions(&mut self) {
        for question in core::mem::take(&mut self.open) {
            super::questions::end_in(self.list(), question.get());
        }
    }
    pub unsafe fn begin_question(&mut self, question: Object) {
        self.open.push(Held::new(question));
    }
    /// False: it has ended already
    pub fn end_question(&mut self, question: Object) -> bool {
        let at = self.open.iter().position(|q| q.get() == question);
        at.map(|i| self.open.swap_remove(i)).is_some()
    }
    /// And is done with them when this returns.
    pub unsafe fn finish(&mut self) {
        let number = self.send();
        let _ = gpu().draws.wait(number);
    }
    /// The picture of the window goes to the monitor with the orders so far. Waits if the graphics card is too far behind.
    pub unsafe fn end_picture(&mut self, window: Object) {
        self.want(window, 0..1, D3D12_RESOURCE_STATE_PRESENT);
        let number = self.send();
        let start = times::start();
        let _ = gpu().draws.wait(number.saturating_sub(AHEAD));
        self.times.end(Of::Wait, start);
    }
    /// The picture is on its way to the monitor since `start`.
    pub fn shown(&mut self, start: u64) {
        self.times.end(Of::Show, start);
        self.report.frame(&mut self.times);
    }
}

// ---- other threads ----

/// What an other line has written down, and all that it is made of
pub struct Listed {
    list: ID3D12GraphicsCommandList,
    memory: Option<ID3D12CommandAllocator>,
    wants: Vec<(Held, core::ops::Range<u32>, State)>,
    chunks: Vec<u32>,
    pages: Vec<super::memory::Piece>,
    samplers: Option<ID3D12DescriptorHeap>,
    times: Times,
}
impl Drop for Listed {
    fn drop(&mut self) {
        // If it was replayed, then in a batch that is not after the one of now.
        let gpu = gpu();
        self.chunks.drain(..).for_each(|chunk| gpu.retire(Gone::Chunk(chunk)));
        self.pages.drain(..).for_each(|page| gpu.retire(page));
        if let (Some(memory), Some(samplers)) = (self.memory.take(), self.samplers.take()) {
            gpu.retire(Gone::Listed(self.list.clone(), memory));
            gpu.retire(Gone::Heap(samplers));
        }
    }
}
/// The line of another thread. None if there can be none
pub unsafe fn line_new() -> Option<Object> {
    let line = Line::new(Orders::other(gpu().list().ok()?), true);
    Some(thing::new(thing::Body::Line(Some(Box::new(Own(UnsafeCell::new(line)))))))
}
/// All orders since the last time. None: they can't be used
pub unsafe fn line_finish(context: Object) -> Option<Object> {
    let line = line(context);
    if !line.is_other {
        return None;
    }
    let next = gpu().list().ok()?;
    let is_closed = line.list().Close().is_ok();
    let (list, memory) = line.orders.exchange(next);
    let listed = Listed {
        list,
        memory: Some(memory),
        wants: core::mem::take(&mut line.wants),
        chunks: core::mem::take(&mut line.chunks.all),
        pages: core::mem::take(&mut line.pages.all),
        samplers: Some(line.samplers.0.clone()),
        times: core::mem::take(&mut line.times),
    };
    let failed = core::mem::take(&mut line.failed);
    line.begin();
    line.clear_state();
    (is_closed && !failed).then(|| thing::new(thing::Body::Listed(listed)))
}
/// What was written down goes behind the orders so far. What is bound stays bound.
pub unsafe fn line_replay(context: Object, list: Object) {
    let (line, Some(listed)) = (line(context), thing::listed(list)) else { return };
    let start = times::start();
    for (object, mips, state) in &listed.wants {
        line.want(object.get(), mips.clone(), *state);
    }
    line.send_barriers();
    line.end_questions();
    if let Err(e) = line.orders.insert(gpu(), &listed.list) {
        cant_go_on(&e);
    }
    line.begin_list();
    line.times.add_beside(&listed.times);
    line.times.end(Of::Replay, start);
}
unsafe fn cant_go_on(e: &windows::core::Error) -> ! {
    let why = gpu().lost().unwrap_or_default();
    super::events::stop(&format!("DirectX 12 can't go on: {e} {why}"))
}

fn wrote_back(to: &Buffer) {
    if let Place::Back(_, _, batch) = &to.place {
        batch.set(gpu().draws.now());
    }
}
unsafe fn target_slot(view: &View, all: &[super::heaps::Slot]) -> D3D12_CPU_DESCRIPTOR_HANDLE {
    all[thing::picture(view.of.get()).map_or(0, |p| p.now()).min(all.len() - 1)].at
}
/// For a hole in the row of targets
unsafe fn no_target() -> D3D12_CPU_DESCRIPTOR_HANDLE {
    static NONE: OnceLock<super::heaps::Slot> = OnceLock::new();
    NONE.get_or_init(|| {
        let slot = super::heaps::target();
        let desc = D3D12_RENDER_TARGET_VIEW_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D, ..Default::default() };
        gpu().device.CreateRenderTargetView(None::<&ID3D12Resource>, Some(&desc), slot.at);
        slot
    })
    .at
}
/// How shaders see things in a row
pub unsafe fn write_things(resource: &ID3D12Resource, offset: u64, count: u32, size: u32, to: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let mut desc = D3D12_SHADER_RESOURCE_VIEW_DESC { ViewDimension: D3D12_SRV_DIMENSION_BUFFER, Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, ..Default::default() };
    desc.Anonymous.Buffer = D3D12_BUFFER_SRV { FirstElement: offset / u64::from(size), NumElements: count, StructureByteStride: size, ..Default::default() };
    gpu().device.CreateShaderResourceView(resource, Some(&desc), to);
}

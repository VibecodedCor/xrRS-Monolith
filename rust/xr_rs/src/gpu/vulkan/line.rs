//! Writes down orders for the graphics card. The engine binds things one by one; here they are kept, and told to it right before
//! something is drawn: a pipeline, the places of pictures and samplers, where numbers are, and barriers. Only what changed is looked at
//! again.

use super::code::Made;
use super::formats;
use super::gpu::{gpu, Orders, Pool, Result, Shown};
use super::memory::{Buffer, Piece, Place, Put, Who};
use super::objects::Object;
use super::picture::{Nothing, Picture, View, Way};
use super::pipelines::{self, Key, Parts, Pipeline, DRAWS};
use super::thing::{self, Body, Held};
use super::times::{self, Of, Report, Times};
use super::translate::{Word, NUMBERS, WORDS};
use crate::graphics::states::{DepthStencil, Face, Rasterizer};
use ash::vk::{self, AccessFlags2 as A, ImageLayout as L, PipelineStageFlags2 as S};
use core::cell::{Cell, UnsafeCell};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::OnceLock;

pub const KINDS: usize = 6;
pub const COMPUTE: usize = 5;
const MOST_VIEWS: usize = 128;
const MOST_NUMBERS: usize = 14;
const MOST_SAMPLERS: usize = 16;
const MOST_WRITTEN: usize = 8;
const MOST_TARGETS: usize = 8;
/// So many batches wait for the graphics card at most.
const AHEAD: u64 = 2;

/// What a picture or a buffer is used for now: how its pixels lie, and who reads or writes it
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct State {
    pub layout: L,
    pub stages: S,
    pub access: A,
}
impl State {
    const SHADERS: S = S::from_raw(S::VERTEX_SHADER.as_raw() | S::GEOMETRY_SHADER.as_raw() | S::FRAGMENT_SHADER.as_raw() | S::COMPUTE_SHADER.as_raw());
    /// Of all that one can do, what changes something
    pub const WRITES: A = A::from_raw(A::SHADER_STORAGE_WRITE.as_raw() | A::COLOR_ATTACHMENT_WRITE.as_raw() | A::DEPTH_STENCIL_ATTACHMENT_WRITE.as_raw() | A::TRANSFER_WRITE.as_raw());

    pub const NEW: Self = Self { layout: L::UNDEFINED, stages: S::NONE, access: A::NONE };
    pub const SEEN: Self = Self { layout: L::READ_ONLY_OPTIMAL, stages: Self::SHADERS, access: A::SHADER_SAMPLED_READ };
    pub const COLOUR: Self = Self { layout: L::COLOR_ATTACHMENT_OPTIMAL, stages: S::COLOR_ATTACHMENT_OUTPUT, access: A::from_raw(A::COLOR_ATTACHMENT_READ.as_raw() | A::COLOR_ATTACHMENT_WRITE.as_raw()) };
    pub const DEPTH: Self = Self {
        layout: L::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
        stages: S::from_raw(S::EARLY_FRAGMENT_TESTS.as_raw() | S::LATE_FRAGMENT_TESTS.as_raw()),
        access: A::from_raw(A::DEPTH_STENCIL_ATTACHMENT_READ.as_raw() | A::DEPTH_STENCIL_ATTACHMENT_WRITE.as_raw()),
    };
    pub const WRITTEN: Self = Self { layout: L::GENERAL, stages: S::COMPUTE_SHADER, access: A::from_raw(A::SHADER_STORAGE_READ.as_raw() | A::SHADER_STORAGE_WRITE.as_raw()) };
    pub const FROM: Self = Self { layout: L::TRANSFER_SRC_OPTIMAL, stages: S::ALL_TRANSFER, access: A::TRANSFER_READ };
    pub const TO: Self = Self { layout: L::TRANSFER_DST_OPTIMAL, stages: S::ALL_TRANSFER, access: A::TRANSFER_WRITE };
    /// Of the window, for the monitor, which waits for all orders
    pub const SHOWN: Self = Self { layout: L::PRESENT_SRC_KHR, stages: S::ALL_COMMANDS, access: A::NONE };
    /// Buffers: by anybody
    pub const READ: Self = Self { layout: L::UNDEFINED, stages: S::ALL_COMMANDS, access: A::MEMORY_READ };

    fn is_written(self) -> bool {
        self.access.intersects(Self::WRITES)
    }
}

/// What a kind of shader has bound
struct Stage {
    shader: Held,
    views: [Held; MOST_VIEWS],
    numbers: [Held; MOST_NUMBERS],
    samplers: [Held; MOST_SAMPLERS],
    /// Views, samplers or the shader are others than `words` was made for.
    changed: bool,
    words: [u32; pipelines::WORDS],
    word_count: usize,
    /// A view is of things that move, and these are somewhere else each time.
    moves: bool,
}
impl Stage {
    fn new() -> Self {
        Self {
            shader: Held::NONE,
            views: [const { Held::NONE }; MOST_VIEWS],
            numbers: [const { Held::NONE }; MOST_NUMBERS],
            samplers: [const { Held::NONE }; MOST_SAMPLERS],
            changed: true,
            words: [0; pipelines::WORDS],
            word_count: 0,
            moves: false,
        }
    }
}
type Numbers = (vk::Buffer, u64, u64);

/// For keys of pipelines: most of the numbers in them are small, and nobody chooses them to do harm.
#[derive(Default)]
struct Quick(u64);
impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            let mut eight = [0; 8];
            eight[..part.len()].copy_from_slice(part);
            self.write_u64(u64::from_le_bytes(eight));
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n.into());
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517C_C1B7_2722_0A95);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// Numbers for shaders go into pages of this size.
const PAGE: u64 = 1 << 20;
/// Where such numbers have to begin: no graphics card wants more.
const EACH: u64 = 256;

/// What only a line of another thread has: it can't know in which state things will be, so it says what it reads and draws to, and
/// [`line_replay`] sees to that before the graphics card gets the list.
#[derive(Default)]
struct Notes {
    /// Views and buffers
    read: Vec<Held>,
    drawn: Vec<Held>,
}
/// What another thread has written down
#[derive(Default)]
pub struct Listed(Cell<Option<Written>>);
struct Written {
    list: vk::CommandBuffer,
    pool: Pool,
    notes: Notes,
    pages: Vec<Piece>,
    times: Times,
}
impl Drop for Listed {
    fn drop(&mut self) {
        // Nobody wanted it, so the graphics card has never seen it.
        if let Some(it) = self.0.take() {
            gpu().give_back(it.pool);
            it.pages.into_iter().for_each(|page| gpu().pieces.give_back(page));
        }
    }
}

pub struct Line {
    orders: Orders,
    /// Of another thread
    notes: Option<Notes>,
    /// Another one for each batch, and for each list of another thread
    number: u64,
    pages: Vec<Piece>,
    /// So much of the last page is used: all of it if that is none of this line's own.
    used: u64,
    /// The question that is open now. Vulkan wants its end in the same list.
    pub question: Option<vk::QueryPool>,
    pub times: Times,
    report: Report,
    barriers: Vec<vk::ImageMemoryBarrier2<'static>>,
    /// What is waited for besides pictures
    waits: Option<vk::MemoryBarrier2<'static>>,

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
    is_drawing: bool,
    targets_changed: bool,
    /// What the targets are of, and which sizes
    drawn_to: [(Object, u32, u32); MOST_TARGETS + 1],
    drawn_count: usize,
    /// For what is bound now
    key: Key,
    known: HashMap<Key, Option<&'static Pipeline>, BuildHasherDefault<Quick>>,
    pipeline_changed: bool,
    sides_changed: bool,
    depth_changed: bool,
    factor_changed: bool,
    parts_changed: bool,
    has_sets: [bool; 2],
    /// The one that the list has
    pipeline: Option<&'static Pipeline>,
    /// Of the targets together
    size: [u32; 2],
    topology_sent: u32,
    words_sent: Option<[u32; pipelines::WORDS]>,
    numbers_sent: [[Numbers; 32]; 2],
    vertices_sent: (vk::Buffer, u64, u32),
    indices_sent: (vk::Buffer, u64),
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

pub struct Own(UnsafeCell<Line>);
// SAFETY: only the thread whose line it is comes here.
unsafe impl Send for Own {}
unsafe impl Sync for Own {}
static LINE: OnceLock<Own> = OnceLock::new();

/// That of the thread that draws, or of another one that has a context of its own
/// # Safety
/// Only the thread whose context it is, and nothing of it is kept across a call to somebody else.
pub unsafe fn line(context: Object) -> &'static mut Line {
    match thing::of(context) {
        Some(thing::Thing { body: Body::Line(Some(own)), .. }) => &mut *own.0.get(),
        _ => now(),
    }
}
/// That of the thread that draws
pub unsafe fn now() -> &'static mut Line {
    &mut *LINE.get_or_init(|| Own(UnsafeCell::new(Line::new(false).expect("room for orders")))).0.get()
}

// ---- for `lists`: what other threads write down ----

/// A context with a line of its own
pub unsafe fn line_new() -> Option<Object> {
    let line = Line::new(true).ok()?;
    Some(thing::new(Body::Line(Some(Box::new(Own(UnsafeCell::new(line)))))))
}
/// All orders since the last time. Nothing is bound there afterwards.
pub unsafe fn line_finish(context: Object) -> Option<Object> {
    let line = line(context);
    line.stop_drawing();
    let taken = line.orders.take();
    let (notes, pages, times) = (core::mem::take(&mut line.notes), core::mem::take(&mut line.pages), core::mem::take(&mut line.times));
    line.notes = Some(Notes::default());
    line.used = PAGE;
    line.number = another();
    line.clear_state();
    let (list, pool) = taken.ok()?;
    let notes = notes?;
    // A picture can't be read and drawn to in one list. Then the thread that draws does it, which can have it both ways in turns.
    let same = |a: &Held, b: &Held| match (thing::view(a.get()), thing::view(b.get())) {
        (Some(a), Some(b)) => a.of.get() == b.of.get() && a.mips.start < b.mips.end && b.mips.start < a.mips.end,
        _ => false,
    };
    if notes.drawn.iter().any(|d| notes.read.iter().any(|r| same(r, d))) {
        drop(Listed(Cell::new(Some(Written { list, pool, notes, pages, times }))));
        return None;
    }
    Some(thing::new(Body::Listed(Listed(Cell::new(Some(Written { list, pool, notes, pages, times }))))))
}
/// Has the graphics card do them, once. Everything is bound afterwards as it was.
pub unsafe fn line_replay(context: Object, list: Object) {
    if let Some(it) = thing::listed(list).and_then(|l| l.0.take()) {
        line(context).insert(it);
    }
}
fn another() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

impl Line {
    unsafe fn new(is_beside: bool) -> Result<Self> {
        Ok(Self {
            orders: gpu().orders()?,
            notes: is_beside.then(Notes::default),
            number: another(),
            pages: vec![],
            used: PAGE,
            question: None,
            times: Times::default(),
            report: Report::default(),
            barriers: Vec::new(),
            waits: None,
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
            is_drawing: false,
            targets_changed: true,
            drawn_to: [(null_mut(), 0, 0); MOST_TARGETS + 1],
            drawn_count: 0,
            key: Key::NONE,
            known: HashMap::default(),
            pipeline_changed: true,
            sides_changed: true,
            depth_changed: true,
            factor_changed: true,
            parts_changed: true,
            has_sets: [false; 2],
            pipeline: None,
            size: [0; 2],
            topology_sent: 0,
            words_sent: None,
            numbers_sent: Default::default(),
            vertices_sent: Default::default(),
            indices_sent: Default::default(),
        })
    }
    pub fn list(&self) -> vk::CommandBuffer {
        self.orders.list
    }
    /// What is bound is told again, as the list may have something else.
    fn forget(&mut self) {
        self.stages.iter_mut().for_each(|s| s.changed = true);
        (self.targets_changed, self.pipeline_changed, self.parts_changed) = (true, true, true);
        (self.sides_changed, self.depth_changed, self.factor_changed) = (true, true, true);
        self.has_sets = [false; 2];
        self.pipeline = None;
        (self.topology_sent, self.words_sent, self.numbers_sent) = (0, None, Default::default());
        (self.vertices_sent, self.indices_sent) = Default::default();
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
        (self.key, self.drawn_count) = (Key::NONE, 0);
        self.forget();
    }
    pub fn topology(&mut self, to: u32) {
        self.pipeline_changed |= self.topology != to;
        self.topology = to;
        self.key.class = pipelines::class(pipelines::topology(to));
    }
    pub unsafe fn layout(&mut self, to: Object) {
        if self.layout.set(to) {
            (self.pipeline_changed, self.key.layout) = (true, thing::id(to));
        }
    }
    pub unsafe fn shader(&mut self, kind: usize, to: Object) {
        if self.stages[kind].shader.set(to) {
            self.stages[kind].changed = true;
            if let Some(key) = self.key.shaders.get_mut(kind) {
                (self.pipeline_changed, *key) = (true, thing::id(to));
            }
        }
    }
    pub unsafe fn view(&mut self, kind: usize, place: usize, to: Object) {
        self.stages[kind].changed |= self.stages[kind].views[place].set(to);
    }
    pub unsafe fn numbers(&mut self, kind: usize, place: usize, to: Object) {
        self.stages[kind].numbers[place].set(to);
    }
    pub unsafe fn sampler(&mut self, kind: usize, place: usize, to: Object) {
        self.stages[kind].changed |= self.stages[kind].samplers[place].set(to);
    }
    pub unsafe fn first_sampler_from(&mut self, kind: usize, place: usize) {
        let from = self.stages[kind].samplers[place].get();
        self.sampler(kind, 0, from);
    }
    pub unsafe fn targets(&mut self, to: &[Object], depth: Object) {
        for (i, now) in self.targets.iter_mut().enumerate() {
            self.targets_changed |= now.set(to.get(i).copied().unwrap_or(null_mut()));
        }
        self.targets_changed |= self.depth.set(depth);
        if self.targets_changed {
            self.pipeline_changed = true;
            self.know_targets();
            self.look_again();
        }
    }
    unsafe fn know_targets(&mut self) {
        let key = &mut self.key;
        (key.formats, key.target_count, key.depth_format, key.samples) = (Key::NONE.formats, 0, vk::Format::UNDEFINED, 1);
        self.drawn_count = 0;
        for (i, target) in self.targets.iter().chain([&self.depth]).enumerate() {
            let Some(view) = thing::view(target.get()) else { continue };
            self.drawn_to[self.drawn_count] = (view.of.get(), view.mips.start, view.mips.end);
            self.drawn_count += 1;
            let Some(p) = thing::picture(view.of.get()) else { continue };
            key.samples = p.form.samples.max(1);
            if i == MOST_TARGETS {
                key.depth_format = p.format;
            } else {
                (key.formats[i], key.target_count) = (p.format, i as u32 + 1);
            }
        }
    }
    /// What is drawn to can't be read, and what no longer is can be.
    fn look_again(&mut self) {
        self.stages.iter_mut().for_each(|s| s.changed = true);
    }
    pub fn targets_now(&self) -> ([Object; MOST_TARGETS], Object) {
        (core::array::from_fn(|i| self.targets[i].get()), self.depth.get())
    }
    pub unsafe fn written(&mut self, place: usize, to: Object) {
        self.stages[COMPUTE].changed |= self.written[place].set(to);
    }
    pub unsafe fn vertices(&mut self, buffer: Object, stride: u32) {
        self.vertices.0.set(buffer);
        self.vertices.1 = stride;
    }
    pub unsafe fn indices(&mut self, buffer: Object) {
        self.indices.set(buffer);
    }
    pub unsafe fn sides(&mut self, to: Object) {
        if self.sides.set(to) {
            (self.sides_changed, self.parts_changed) = (true, true);
            let (is_wired, cuts_depth) = thing::sides(to).map_or((false, true), |s| (s.fill == 2, s.depth_clip != 0));
            self.pipeline_changed |= (self.key.is_wired, self.key.cuts_depth) != (is_wired, cuts_depth);
            (self.key.is_wired, self.key.cuts_depth) = (is_wired, cuts_depth);
        }
    }
    pub unsafe fn depth_state(&mut self, to: Object, reference: u32) {
        self.depth_changed |= self.depth_state.0.set(to) | (self.depth_state.1 != reference);
        self.depth_state.1 = reference;
    }
    pub unsafe fn blending(&mut self, to: Object, factor: &[f32; 4], mask: u32) {
        self.pipeline_changed |= self.blend.0.set(to) | (self.blend.2 != mask);
        self.factor_changed |= self.blend.1 != *factor;
        (self.blend.1, self.blend.2) = (*factor, mask);
        (self.key.blend, self.key.sample_mask) = (thing::id(to), mask);
    }
    pub fn viewport(&mut self, to: Option<[f32; 6]>) {
        self.parts_changed |= self.viewport != to;
        self.viewport = to;
    }
    pub fn viewport_now(&self) -> Option<[f32; 6]> {
        self.viewport
    }
    pub fn rectangle(&mut self, to: Option<[i32; 4]>) {
        self.parts_changed |= self.rectangle != to;
        self.rectangle = to;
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

    /// Barriers, copies and questions can't stand between draws to the same targets.
    pub unsafe fn stop_drawing(&mut self) {
        if core::mem::take(&mut self.is_drawing) {
            gpu().device.cmd_end_rendering(self.list());
        }
    }
    unsafe fn send_barriers(&mut self) {
        self.stop_drawing();
        if self.barriers.is_empty() && self.waits.is_none() {
            return;
        }
        let all: Vec<_> = self.waits.take().into_iter().collect();
        gpu().device.cmd_pipeline_barrier2(self.list(), &vk::DependencyInfo::default().memory_barriers(&all).image_memory_barriers(&self.barriers));
        self.barriers.clear();
    }
    /// What comes next waits for this, besides what it waits for already.
    fn wait_for(&mut self, before: State, after: State) {
        let w = self.waits.get_or_insert_default();
        w.src_stage_mask |= before.stages;
        w.src_access_mask |= before.access & State::WRITES;
        w.dst_stage_mask |= after.stages;
        w.dst_access_mask |= after.access;
    }
    unsafe fn want(&mut self, object: Object, mips: core::ops::Range<u32>, state: State) {
        if self.notes.is_some() {
            return; // what it draws to: see `begin_drawing`
        }
        if let Some(p) = thing::picture(object) {
            p.want(mips, state, &mut self.barriers);
        } else if let Some(b) = thing::buffer(object) {
            self.want_buffer(b, state);
        }
    }
    /// A shader reads what this view is of.
    #[inline]
    unsafe fn read(&mut self, object: Object, view: &View) {
        if let Some(notes) = &mut self.notes {
            // Another thread may say so at the same time. Then it is noted twice, which does no harm.
            if view.read_by.load(Relaxed) != self.number {
                view.read_by.store(self.number, Relaxed);
                notes.read.push(Held::new(object));
            }
        } else if let Some(p) = thing::picture(view.of.get()) {
            p.want(view.mips.clone(), State::SEEN, &mut self.barriers);
        } else if let Some(b) = thing::buffer(view.of.get()) {
            self.want_buffer(b, State::READ);
        }
    }
    /// Vertices or indices
    #[inline]
    unsafe fn read_buffer(&mut self, object: Object) {
        let Some(b) = thing::buffer(object) else { return };
        let Some(notes) = &mut self.notes else { return self.want_buffer(b, State::READ) };
        if let Place::Own(own) = &b.place {
            if own.read_by.load(Relaxed) != self.number {
                own.read_by.store(self.number, Relaxed);
                notes.read.push(Held::new(object));
            }
        }
    }
    /// Those that the processor writes have another piece each time and need nothing.
    fn want_buffer(&mut self, b: &Buffer, state: State) {
        let (Place::Own(own) | Place::Back(own, _)) = &b.place else { return };
        let before = own.state.get();
        if before.is_written() {
            self.wait_for(before, if state.is_written() { state } else { State::READ });
        } else if state.is_written() {
            self.wait_for(before, state);
        } else {
            return; // one more who reads
        }
        own.state.set(if state.is_written() { state } else { State::READ });
    }

    // ---- right before a draw ----

    /// What the targets are of, if it can't be read meanwhile
    fn is_drawn_to(&self, view: &View) -> bool {
        self.drawn_to[..self.drawn_count].iter().any(|&(of, start, end)| of == view.of.get() && start < view.mips.end && view.mips.start < end)
    }
    fn is_written_to(&self, view: &View) -> bool {
        // SAFETY: held
        self.written.iter().any(|w| unsafe { thing::view(w.get()) }.is_some_and(|o| o.of.get() == view.of.get()))
    }
    /// The words that tell a shader where its pictures and samplers are
    unsafe fn look(&mut self, kind: usize, words: &[Word]) {
        if !self.stages[kind].changed && !self.stages[kind].moves {
            return;
        }
        let nothing = gpu().nothing.get().unwrap();
        let (mut to, mut count, mut moves) = ([0; pipelines::WORDS], 0, false);
        let mut add = |word: u32| {
            to[count] = word;
            count += 1;
        };
        for &word in words {
            match word {
                Word::Seen { place, dimension } => {
                    let mut number = nothing.seen(dimension);
                    if let Some((object, view)) = self.free_view(kind, place) {
                        match &view.way {
                            Way::Seen { slot, dimension: d, .. } if *d == dimension => {
                                self.read(object, view);
                                number = slot.number;
                            }
                            Way::SeenRows { slot, .. } if dimension == 1 => {
                                self.read(object, view);
                                number = slot.number;
                            }
                            _ => {}
                        }
                    }
                    add(number);
                }
                Word::Samplers(a, b) => {
                    let number = |place: u8| thing::sampler(self.stages[kind].samplers.get(usize::from(place)).map_or(null_mut(), Held::get)).map_or(nothing.sampler.number, |s| s.number);
                    add(number(a) | b.map_or(0, number) << 16);
                }
                Word::Rows(place) => {
                    let (mut address, mut size) = (nothing.address, 4);
                    if let Some((object, view)) = self.free_view(kind, place) {
                        moves |= matches!(view.way, Way::SeenMoving);
                        if let Some(b) = thing::buffer(view.of.get()) {
                            self.read(object, view);
                            (address, size) = (b.address(), b.size);
                        }
                    }
                    [address as u32, (address >> 32) as u32, size].into_iter().for_each(&mut add);
                }
                Word::Written { place, is_buffer } => {
                    let mut number = if is_buffer { nothing.written_rows.number } else { nothing.written.number };
                    if let Some(view) = thing::view(self.written.get(usize::from(place)).map_or(null_mut(), Held::get)) {
                        match &view.way {
                            Way::Written { slot, .. } if !is_buffer => number = slot.number,
                            Way::WrittenRows { slot, .. } if is_buffer => number = slot.number,
                            _ => {}
                        }
                    }
                    add(number);
                }
                Word::WrittenRows(place) => {
                    let (mut address, mut size) = (nothing.address, 4);
                    if let Some(b) = thing::view(self.written.get(usize::from(place)).map_or(null_mut(), Held::get)).and_then(|v| thing::buffer(v.of.get())) {
                        (address, size) = (b.address(), b.size);
                    }
                    [address as u32, (address >> 32) as u32, size].into_iter().for_each(&mut add);
                }
            }
        }
        let s = &mut self.stages[kind];
        (s.words, s.word_count, s.moves, s.changed) = (to, count, moves, false);
    }
    /// What is bound there, if nobody writes it meanwhile
    unsafe fn free_view<'a>(&self, kind: usize, place: u8) -> Option<(Object, &'a View)> {
        let object = self.stages[kind].views.get(usize::from(place))?.get();
        let view = thing::view(object)?;
        let is_taken = if kind == COMPUTE { self.is_written_to(view) } else { self.is_drawn_to(view) };
        (!is_taken).then_some((object, view))
    }
    /// Tells the list the words of a kind of shader, as far as it does not know them.
    unsafe fn send_words(&mut self, kind: usize) {
        let first = WORDS[kind].0 as usize;
        let s = &self.stages[kind];
        let words = &s.words[..s.word_count];
        let is_new = self.words_sent.is_none();
        let sent = self.words_sent.get_or_insert([0; pipelines::WORDS]);
        if !words.is_empty() && (is_new || sent[first..first + words.len()] != *words) {
            sent[first..first + words.len()].copy_from_slice(words);
            // A list that begins has no words at all, so these are all it knows.
            let (from, all) = if is_new { (0, &sent[..]) } else { (first, words) };
            let bytes = core::slice::from_raw_parts(all.as_ptr().cast::<u8>(), all.len() * 4);
            gpu().device.cmd_push_constants(self.orders.list, gpu().pipelines.layout, vk::ShaderStageFlags::ALL, from as u32 * 4, bytes);
        } else if is_new {
            self.words_sent = None;
        }
    }
    /// Where they are for the graphics card
    unsafe fn place_of(&mut self, b: &Buffer) -> Numbers {
        let Place::Small(s) = &b.place else {
            let (buffer, at) = b.resource();
            return (buffer, at, u64::from(b.size).min(65536));
        };
        let size = u64::from(b.size);
        let mut put = s.put.get();
        if (put.list, put.version) != (self.number, s.version()) {
            if self.used + size > PAGE {
                match gpu().pieces.take_for(Who::Moving, PAGE) {
                    Ok(page) => self.pages.push(page),
                    Err(e) => super::events::stop(&format!("Vulkan has no memory for what is drawn: {e} {}", gpu().lost().unwrap_or_default())),
                }
                self.used = 0;
            }
            let page = self.pages.last().unwrap();
            core::ptr::copy_nonoverlapping(s.data(), page.to.add(self.used as usize), b.size as usize);
            put = Put { list: self.number, version: s.version(), of: page.of, offset: page.offset + self.used };
            s.put.set(put);
            self.used = (self.used + size).next_multiple_of(EACH);
        }
        (put.of, put.offset, size)
    }
    /// Tells the list where the numbers of these kinds of shaders are, as far as it does not know it.
    unsafe fn send_numbers<'a>(&mut self, kinds: impl Iterator<Item = (usize, &'a Made)>, point: vk::PipelineBindPoint) {
        let nothing = gpu().nothing.get().unwrap();
        let is_compute = point == vk::PipelineBindPoint::COMPUTE;
        let mut infos = [vk::DescriptorBufferInfo::default(); 32];
        let mut writes = [vk::WriteDescriptorSet::default(); 32];
        let mut count = 0;
        for (kind, made) in kinds {
            let (first, mut left) = (NUMBERS[kind].0, made.numbers);
            while left != 0 {
                let place = left.trailing_zeros();
                left &= left - 1;
                let now = match thing::buffer(self.stages[kind].numbers[place as usize].get()) {
                    Some(b) => self.place_of(b),
                    None => (nothing.buffer, 0, Nothing::SIZE),
                };
                let sent = &mut self.numbers_sent[is_compute as usize][(first + place) as usize];
                if *sent != now {
                    *sent = now;
                    infos[count] = vk::DescriptorBufferInfo { buffer: now.0, offset: now.1, range: now.2 };
                    writes[count] = vk::WriteDescriptorSet::default().dst_binding(first + place).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER);
                    writes[count].descriptor_count = 1;
                    count += 1;
                }
            }
        }
        if count != 0 {
            for (write, info) in writes.iter_mut().zip(&infos).take(count) {
                write.p_buffer_info = info;
            }
            gpu().push.cmd_push_descriptor_set(self.orders.list, point, gpu().pipelines.layout, 1, &writes[..count]);
        }
    }

    /// None: there is nothing to draw with
    unsafe fn find_pipeline(&mut self) -> Option<&'static Pipeline> {
        if !core::mem::take(&mut self.pipeline_changed) {
            return self.pipeline;
        }
        let start = times::start();
        let found = match self.known.get(&self.key) {
            Some(known) => *known,
            None => {
                let parts = Parts { shaders: core::array::from_fn(|kind| self.stages[kind].shader.get()), layout: self.layout.get(), blend: self.blend.0.get() };
                let made = gpu().pipelines.draw(&self.key, &parts);
                self.known.insert(self.key, made);
                made
            }
        };
        if let Some(new) = found.filter(|new| !self.pipeline.is_some_and(|now| core::ptr::eq(now, *new))) {
            gpu().device.cmd_bind_pipeline(self.orders.list, vk::PipelineBindPoint::GRAPHICS, new.pipeline);
        }
        self.pipeline = found;
        self.times.end(Of::Pipeline, start);
        found
    }
    unsafe fn note_drawn(&mut self, target: Object) {
        if let Some(notes) = self.notes.as_mut().filter(|n| n.drawn.iter().all(|t| t.get() != target)) {
            notes.drawn.push(Held::new(target));
        }
    }
    /// Begins to draw to the targets.
    unsafe fn begin_drawing(&mut self) -> bool {
        let mut colours = [vk::RenderingAttachmentInfo::default(); MOST_TARGETS];
        let (mut count, mut size, mut layers) = (0, [u32::MAX; 2], u32::MAX);
        let mut fits = |p: &Picture, slices: u32| {
            size = [size[0].min(p.form.size[0]), size[1].min(p.form.size[1])];
            layers = layers.min(slices);
        };
        for i in 0..MOST_TARGETS {
            let Some(view) = thing::view(self.targets[i].get()) else { continue };
            if let (Way::Target(look, slices), Some(p)) = (&view.way, thing::picture(view.of.get())) {
                fits(p, *slices);
                colours[i] = vk::RenderingAttachmentInfo::default().image_view(look.0).image_layout(State::COLOUR.layout).load_op(vk::AttachmentLoadOp::LOAD).store_op(vk::AttachmentStoreOp::STORE);
                count = i + 1;
                self.want(view.of.get(), view.mips.clone(), State::COLOUR);
                self.note_drawn(self.targets[i].get());
            }
        }
        let mut depth = None;
        if let Some(view) = thing::view(self.depth.get()) {
            if let (Way::Depth(look), Some(p)) = (&view.way, thing::picture(view.of.get())) {
                fits(p, 1);
                let to = vk::RenderingAttachmentInfo::default().image_view(look.0).image_layout(State::DEPTH.layout).load_op(vk::AttachmentLoadOp::LOAD).store_op(vk::AttachmentStoreOp::STORE);
                depth = Some((to, formats::has_stencil(p.format)));
                self.want(view.of.get(), view.mips.clone(), State::DEPTH);
                self.note_drawn(self.depth.get());
            }
        }
        if count == 0 && depth.is_none() {
            self.send_barriers(); // no picture may have two in one call later
            return false;
        }
        // What was drawn to them before is there when it goes on.
        self.wait_for(State::COLOUR, State::COLOUR);
        self.wait_for(State::DEPTH, State::DEPTH);
        self.send_barriers();
        let mut info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: Default::default(), extent: vk::Extent2D { width: size[0], height: size[1] } }).layer_count(layers).color_attachments(&colours[..count]);
        if let Some((depth, has_stencil)) = &depth {
            info = info.depth_attachment(depth);
            if *has_stencil {
                info = info.stencil_attachment(depth);
            }
        }
        gpu().device.cmd_begin_rendering(self.list(), &info);
        self.parts_changed |= self.size != size;
        (self.size, self.is_drawing, self.targets_changed) = (size, true, false);
        true
    }
    unsafe fn send_sides(&mut self) {
        self.sides_changed = false;
        let usual = Rasterizer::usual(false);
        let d = thing::sides(self.sides.get()).unwrap_or(&usual);
        let (device, list) = (&gpu().device, self.list());
        device.cmd_set_cull_mode(list, [vk::CullModeFlags::NONE, vk::CullModeFlags::FRONT, vk::CullModeFlags::BACK][d.cull.clamp(1, 3) as usize - 1]);
        device.cmd_set_front_face(list, if d.front_counter_clockwise != 0 { vk::FrontFace::COUNTER_CLOCKWISE } else { vk::FrontFace::CLOCKWISE });
        device.cmd_set_rasterizer_discard_enable(list, false);
        device.cmd_set_depth_bias_enable(list, d.depth_bias != 0 || d.slope_scaled_depth_bias != 0.0);
        device.cmd_set_depth_bias(list, d.depth_bias as f32, d.depth_bias_clamp, d.slope_scaled_depth_bias);
    }
    unsafe fn send_depth(&mut self) {
        self.depth_changed = false;
        let mut usual = DepthStencil::usual(false);
        usual.stencil = 0;
        let d = thing::depth(self.depth_state.0.get()).unwrap_or(&usual);
        let (device, list) = (&gpu().device, self.list());
        device.cmd_set_depth_test_enable(list, d.depth != 0);
        device.cmd_set_depth_write_enable(list, d.depth != 0 && d.depth_write != 0);
        device.cmd_set_depth_compare_op(list, pipelines::comparison(d.depth_func));
        device.cmd_set_stencil_test_enable(list, d.stencil != 0);
        let all = vk::StencilFaceFlags::FRONT_AND_BACK;
        device.cmd_set_stencil_compare_mask(list, all, d.read_mask.into());
        device.cmd_set_stencil_write_mask(list, all, d.write_mask.into());
        device.cmd_set_stencil_reference(list, all, self.depth_state.1);
        for (side, f) in [(vk::StencilFaceFlags::FRONT, &d.front), (vk::StencilFaceFlags::BACK, &d.back)] {
            let op = |op: u32| {
                use vk::StencilOp as O;
                [O::KEEP, O::ZERO, O::REPLACE, O::INCREMENT_AND_CLAMP, O::DECREMENT_AND_CLAMP, O::INVERT, O::INCREMENT_AND_WRAP, O::DECREMENT_AND_WRAP][op.clamp(1, 8) as usize - 1]
            };
            let Face { fail, depth_fail, pass, func } = *f;
            device.cmd_set_stencil_op(list, side, op(fail), op(pass), op(depth_fail), pipelines::comparison(func));
        }
    }
    unsafe fn send_parts(&mut self, [x, y, w, h, near, far]: [f32; 6]) {
        self.parts_changed = false;
        let [width, height] = self.size;
        let (device, list) = (&gpu().device, self.list());
        // Up is down in Vulkan, and a height below zero turns that around.
        let depths = [near, far].map(|z| z.clamp(0.0, 1.0));
        device.cmd_set_viewport(list, 0, &[vk::Viewport { x, y: y + h, width: w.max(f32::MIN_POSITIVE), height: -h, min_depth: depths[0], max_depth: depths[1] }]);
        let only_part = thing::sides(self.sides.get()).is_some_and(|s| s.scissor != 0);
        let [left, top, right, bottom] = match self.rectangle {
            _ if !only_part => [0, 0, width as i32, height as i32],
            Some(part) => part,
            None => [0; 4],
        };
        let along = |from: i32, to: i32, all: u32| {
            let (from, to) = (from.clamp(0, all as i32), to.clamp(0, all as i32));
            (from, (to - from).max(0) as u32)
        };
        let ((x, width), (y, height)) = (along(left, right, width), along(top, bottom, height));
        device.cmd_set_scissor(list, 0, &[vk::Rect2D { offset: vk::Offset2D { x, y }, extent: vk::Extent2D { width, height } }]);
    }
    /// All that is bound goes to the list. False: nothing can be drawn
    unsafe fn ready(&mut self) -> bool {
        // Direct3D draws nothing either if nobody said where.
        let Some(viewport) = self.viewport.filter(|v| v[2] > 0.0 && v[3] > 0.0) else { return false };
        if self.topology == 0 {
            return false;
        }
        let Some(pipeline) = self.find_pipeline() else { return false };
        for (kind, made) in pipeline.shaders.iter().enumerate() {
            if let Some(made) = made {
                self.look(kind, &made.words);
            }
        }
        let vertices = thing::buffer(self.vertices.0.get());
        self.read_buffer(self.vertices.0.get());
        self.read_buffer(self.indices.get());
        if !self.barriers.is_empty() || self.waits.is_some() || self.targets_changed {
            self.stop_drawing();
        }
        if !self.is_drawing {
            let start = times::start();
            if !self.begin_drawing() {
                return false;
            }
            self.times.end(Of::Begin, start);
        }
        let (device, list) = (&gpu().device, self.list());
        if !self.has_sets[0] {
            self.has_sets[0] = true;
            device.cmd_bind_descriptor_sets(list, vk::PipelineBindPoint::GRAPHICS, gpu().pipelines.layout, 0, &[gpu().slots.set], &[]);
            // For what a shader wants of a vertex that does not have it
            device.cmd_bind_vertex_buffers2(list, 1, &[gpu().nothing.get().unwrap().buffer], &[0], Some(&[Nothing::SIZE]), Some(&[0]));
        }
        let kinds = || pipeline.shaders.iter().enumerate().filter_map(|(kind, made)| Some((kind, &**made.as_ref()?)));
        kinds().for_each(|(kind, _)| self.send_words(kind));
        self.send_numbers(kinds(), vk::PipelineBindPoint::GRAPHICS);
        if self.sides_changed {
            self.send_sides();
        }
        if self.depth_changed {
            self.send_depth();
        }
        if core::mem::take(&mut self.factor_changed) {
            device.cmd_set_blend_constants(list, &self.blend.1);
        }
        if self.parts_changed {
            self.send_parts(viewport);
        }
        if self.topology_sent != self.topology {
            self.topology_sent = self.topology;
            let topology = pipelines::topology(self.topology);
            device.cmd_set_primitive_topology(list, topology);
            device.cmd_set_primitive_restart_enable(list, pipelines::is_strip(topology));
        }
        let (buffer, at, size, stride) = vertices.map_or((gpu().nothing.get().unwrap().buffer, 0, Nothing::SIZE, 0), |b| {
            let (buffer, at) = b.resource();
            (buffer, at, b.size.into(), self.vertices.1)
        });
        if self.vertices_sent != (buffer, at, stride) {
            self.vertices_sent = (buffer, at, stride);
            device.cmd_bind_vertex_buffers2(list, 0, &[buffer], &[at], Some(&[size]), Some(&[stride.into()]));
        }
        true
    }
    pub unsafe fn draw(&mut self, vertices: u32, first: u32) {
        let start = times::start();
        if self.ready() {
            gpu().device.cmd_draw(self.list(), vertices, 1, first, 0);
        }
        self.times.end(Of::Draw, start);
    }
    pub unsafe fn draw_indexed(&mut self, indices: u32, instances: u32, first: u32, base: i32, first_instance: u32) {
        let Some(b) = thing::buffer(self.indices.get()) else { return };
        let start = times::start();
        if self.ready() {
            let (buffer, at) = b.resource();
            if self.indices_sent != (buffer, at) {
                self.indices_sent = (buffer, at);
                gpu().device.cmd_bind_index_buffer(self.list(), buffer, at, vk::IndexType::UINT16);
            }
            gpu().device.cmd_draw_indexed(self.list(), indices, instances, first, base, first_instance);
        }
        self.times.end(Of::Draw, start);
    }
    unsafe fn ready_to_compute(&mut self) -> bool {
        let object = self.stages[COMPUTE].shader.get();
        let Some(code) = thing::code(object) else { return false };
        let Some((pipeline, made)) = gpu().pipelines.compute(thing::id(object), code) else { return false };
        self.look(COMPUTE, &made.words);
        for i in 0..MOST_WRITTEN {
            if let Some(view) = thing::view(self.written[i].get()) {
                self.want(view.of.get(), view.mips.clone(), State::WRITTEN);
            }
        }
        self.send_barriers();
        let device = &gpu().device;
        if !self.has_sets[1] {
            self.has_sets[1] = true;
            device.cmd_bind_descriptor_sets(self.list(), vk::PipelineBindPoint::COMPUTE, gpu().pipelines.layout, 0, &[gpu().slots.set], &[]);
        }
        self.send_words(COMPUTE);
        self.send_numbers([(COMPUTE, &*made)].into_iter(), vk::PipelineBindPoint::COMPUTE);
        device.cmd_bind_pipeline(self.list(), vk::PipelineBindPoint::COMPUTE, pipeline);
        true
    }
    /// What follows sees what the shader wrote.
    fn computed(&mut self) {
        self.wait_for(State::WRITTEN, State { access: A::MEMORY_READ | A::MEMORY_WRITE, ..State::READ });
        self.look_again();
    }
    pub unsafe fn compute(&mut self, groups: [u32; 3]) {
        if self.ready_to_compute() {
            gpu().device.cmd_dispatch(self.list(), groups[0], groups[1], groups[2]);
            self.computed();
        }
    }
    /// As many groups as a buffer says
    pub unsafe fn compute_from(&mut self, buffer: Object, offset: u32) {
        let Some(b) = thing::buffer(buffer) else { return };
        self.want_buffer(b, State::READ);
        if self.ready_to_compute() {
            let (buffer, at) = b.resource();
            gpu().device.cmd_dispatch_indirect(self.list(), buffer, at + u64::from(offset));
            self.computed();
        }
    }

    // ---- whole pictures ----

    /// Draws nothing but the colour or the depth of the begin, which graphics cards do fastest.
    unsafe fn clear(&mut self, view: &View, value: vk::ClearValue, stencil: bool) {
        let Some(p) = thing::picture(view.of.get()) else { return };
        let (look, layers, state) = match &view.way {
            Way::Target(look, layers) => (look.0, *layers, State::COLOUR),
            Way::Depth(look) => (look.0, 1, State::DEPTH),
            _ => return,
        };
        self.want(view.of.get(), view.mips.clone(), state);
        self.wait_for(state, state);
        self.send_barriers();
        let to = vk::RenderingAttachmentInfo::default().image_view(look).image_layout(state.layout).load_op(vk::AttachmentLoadOp::CLEAR).store_op(vk::AttachmentStoreOp::STORE).clear_value(value);
        let (colour, kept) = ([to], vk::RenderingAttachmentInfo { load_op: if stencil { vk::AttachmentLoadOp::CLEAR } else { vk::AttachmentLoadOp::LOAD }, ..to });
        let area = vk::Rect2D { offset: Default::default(), extent: vk::Extent2D { width: p.form.size[0], height: p.form.size[1] } };
        let mut info = vk::RenderingInfo::default().render_area(area).layer_count(layers);
        if state == State::COLOUR {
            info = info.color_attachments(&colour);
        } else {
            info = info.depth_attachment(&to);
            if formats::has_stencil(p.format) {
                info = info.stencil_attachment(&kept);
            }
        }
        gpu().device.cmd_begin_rendering(self.list(), &info);
        gpu().device.cmd_end_rendering(self.list());
        self.look_again();
    }
    pub unsafe fn clear_colours(&mut self, target: Object, colour: &[f32; 4]) {
        if let Some(view) = thing::view(target) {
            self.clear(view, vk::ClearValue { color: vk::ClearColorValue { float32: *colour } }, false);
        }
    }
    pub unsafe fn clear_depth(&mut self, target: Object, depth: f32, stencil: bool) {
        if let Some(view) = thing::view(target) {
            self.clear(view, vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth, stencil: 0 } }, stencil);
        }
    }
    /// Zeros in what compute shaders write to
    pub unsafe fn clear_written(&mut self, target: Object) {
        let Some(View { of, mips, .. }) = thing::view(target) else { return };
        self.want(of.get(), mips.clone(), State::TO);
        self.send_barriers();
        if let Some(p) = thing::picture(of.get()) {
            let part = vk::ImageSubresourceRange { base_mip_level: mips.start, level_count: mips.end - mips.start, ..p.whole() };
            gpu().device.cmd_clear_color_image(self.list(), p.image, State::TO.layout, &vk::ClearColorValue::default(), &[part]);
        } else if let Some(b) = thing::buffer(of.get()) {
            let (buffer, at) = b.resource();
            gpu().device.cmd_fill_buffer(self.list(), buffer, at, u64::from(b.size) & !3, 0);
        }
        self.look_again();
    }
    /// All of a picture or buffer. What it goes to may be memory that the processor reads, or what it comes from memory that it writes.
    pub unsafe fn copy(&mut self, to: Object, from: Object) {
        match (thing::picture(to), thing::picture(from)) {
            (Some(a), Some(b)) => self.copy_pictures(a, b, 0..a.form.mips.min(b.form.mips), None),
            _ => self.copy_part(to, from, None),
        }
    }
    unsafe fn copy_pictures(&mut self, a: &Picture, b: &Picture, mips: core::ops::Range<u32>, part: Option<&[u32; 6]>) {
        if a.aspect != b.aspect || a.image == b.image {
            return pipelines::refused("a copy of colours to depth, or to itself");
        }
        a.want(mips.clone(), State::TO, &mut self.barriers);
        b.want(mips.clone(), State::FROM, &mut self.barriers);
        self.wait_for(State::TO, State::TO); // the same one may have been copied to before
        self.send_barriers();
        let parts: Vec<_> = mips
            .map(|mip| {
                let (size, other) = (b.form.size_of(mip), a.form.size_of(mip));
                let mut to = vk::ImageCopy { src_subresource: b.layers_of(mip), dst_subresource: a.layers_of(mip), ..Default::default() };
                to.extent = vk::Extent3D { width: size.width.min(other.width), height: size.height.min(other.height), depth: size.depth.min(other.depth) };
                let layers = a.form.layers().min(b.form.layers());
                (to.src_subresource.layer_count, to.dst_subresource.layer_count) = (layers, layers);
                if let Some(&[left, top, front, right, bottom, back]) = part {
                    to.src_offset = vk::Offset3D { x: left as i32, y: top as i32, z: front as i32 };
                    to.extent = vk::Extent3D { width: (right - left).min(other.width), height: (bottom - top).min(other.height), depth: (back - front).min(other.depth) };
                }
                to
            })
            .collect();
        gpu().device.cmd_copy_image(self.list(), b.image, State::FROM.layout, a.image, State::TO.layout, &parts);
        self.look_again();
    }
    /// Of the largest size, to the begin of the other. Left, top, front, right, bottom, back
    pub unsafe fn copy_part(&mut self, to: Object, from: Object, part: Option<&[u32; 6]>) {
        match (thing::picture(to), thing::picture(from), thing::buffer(to), thing::buffer(from)) {
            (Some(a), Some(b), ..) => self.copy_pictures(a, b, 0..1, part),
            // For the processor: `read_back` has made room in which a picture lies like this.
            (None, Some(b), Some(a), _) => {
                b.want(0..1, State::FROM, &mut self.barriers);
                self.want_buffer(a, State::TO);
                self.send_barriers();
                let (buffer, at) = a.resource();
                let mut all = vk::BufferImageCopy { buffer_offset: at, image_subresource: b.layers_of(0), image_extent: b.form.size_of(0), ..Default::default() };
                all.image_subresource.layer_count = 1;
                if b.aspect != vk::ImageAspectFlags::COLOR {
                    all.image_subresource.aspect_mask = vk::ImageAspectFlags::DEPTH;
                }
                if let Some(&[left, top, front, right, bottom, _]) = part {
                    all.image_offset = vk::Offset3D { x: left as i32, y: top as i32, z: front as i32 };
                    all.image_extent = vk::Extent3D { width: right - left, height: bottom - top, depth: 1 };
                }
                let (_, bytes) = formats::block(b.form.format);
                all.buffer_row_length = a.stride / bytes.max(1);
                gpu().device.cmd_copy_image_to_buffer(self.list(), b.image, State::FROM.layout, buffer, &[all]);
                self.wrote_back(a);
                self.look_again();
            }
            (None, None, Some(a), Some(b)) => {
                self.want_buffer(a, State::TO);
                self.want_buffer(b, State::READ);
                self.send_barriers();
                let (first, size) = part.map_or((0, a.size.min(b.size)), |p| (p[0], p[3] - p[0]));
                let ((to, at), (from, from_at)) = (a.resource(), b.resource());
                gpu().device.cmd_copy_buffer(self.list(), from, to, &[vk::BufferCopy { src_offset: from_at + u64::from(first), dst_offset: at, size: size.into() }]);
                self.wrote_back(a);
                self.look_again();
            }
            _ => {}
        }
    }
    /// The processor will read it, if it is for that.
    fn wrote_back(&mut self, to: &Buffer) {
        if let Place::Back(own, batch) = &to.place {
            batch.set(gpu().draws.now());
            self.wait_for(State::TO, State { stages: S::HOST, access: A::HOST_READ, ..State::READ });
            own.state.set(State::READ);
        }
    }
    pub unsafe fn resolve(&mut self, to: Object, from: Object, _format: u32) {
        let (Some(a), Some(b)) = (thing::picture(to), thing::picture(from)) else { return };
        if b.form.samples <= 1 {
            return self.copy_pictures(a, b, 0..1, None);
        }
        a.want(0..1, State::TO, &mut self.barriers);
        b.want(0..1, State::FROM, &mut self.barriers);
        self.send_barriers();
        let all = vk::ImageResolve { src_subresource: b.layers_of(0), dst_subresource: a.layers_of(0), extent: b.form.size_of(0), ..Default::default() };
        gpu().device.cmd_resolve_image(self.list(), b.image, State::FROM.layout, a.image, State::TO.layout, &[all]);
        self.look_again();
    }
    /// Writes the first bytes of a buffer.
    pub unsafe fn write_first(&mut self, to: Object, data: &[u8]) {
        let (Some(b), Ok(piece)) = (thing::buffer(to), gpu().pieces.take(data.len() as u64)) else { return };
        core::ptr::copy_nonoverlapping(data.as_ptr(), piece.to, data.len());
        self.want_buffer(b, State::TO);
        self.send_barriers();
        let (buffer, at) = b.resource();
        gpu().device.cmd_copy_buffer(self.list(), piece.of, buffer, &[vk::BufferCopy { src_offset: piece.offset, dst_offset: at, size: data.len() as u64 }]);
        gpu().retire(piece);
        self.look_again();
    }
    /// All sizes of a picture out of its largest one
    pub unsafe fn make_mips(&mut self, object: Object) {
        let Some(p) = thing::picture(object).filter(|p| p.form.mips > 1 && formats::block(p.form.format).0 == 1) else { return };
        let corner = |size: vk::Extent3D| vk::Offset3D { x: size.width as i32, y: size.height as i32, z: size.depth as i32 };
        for mip in 1..p.form.mips {
            p.want(mip - 1..mip, State::FROM, &mut self.barriers);
            p.want(mip..mip + 1, State::TO, &mut self.barriers);
            self.send_barriers();
            let [from, to] = [mip - 1, mip].map(|mip| [Default::default(), corner(p.form.size_of(mip))]);
            let all = vk::ImageBlit { src_subresource: p.layers_of(mip - 1), src_offsets: from, dst_subresource: p.layers_of(mip), dst_offsets: to };
            gpu().device.cmd_blit_image(self.list(), p.image, State::FROM.layout, p.image, State::TO.layout, &[all], vk::Filter::LINEAR);
        }
        self.look_again();
    }
    /// Pixels that the processor wrote into a piece of memory become the picture.
    pub unsafe fn take_written(&mut self, object: Object) {
        let Some(p) = thing::picture(object) else { return };
        let Some(piece) = p.writes.take() else { return };
        p.want(0..1, State::TO, &mut self.barriers);
        self.send_barriers();
        let all = vk::BufferImageCopy { buffer_offset: piece.offset, image_subresource: p.layers_of(0), image_extent: p.form.size_of(0), ..Default::default() };
        gpu().device.cmd_copy_buffer_to_image(self.list(), piece.of, p.image, State::TO.layout, &[all]);
        gpu().retire(piece);
        self.look_again();
    }
    /// A copy for the picture that the monitor shows next, as large as that one
    pub unsafe fn copy_to_window(&mut self, from: Object, to: vk::Image, size: [u32; 2], is_same: bool) {
        let Some(p) = thing::picture(from) else { return };
        let part = vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, level_count: 1, layer_count: 1, ..Default::default() };
        p.want(0..1, State::FROM, &mut self.barriers);
        // It is ours from this step on.
        self.barriers.push(super::picture::changes(to, part, State { stages: S::ALL_TRANSFER, ..State::NEW }, State::TO));
        self.send_barriers();
        let (device, list, layers) = (&gpu().device, self.list(), p.layers_of(0));
        if is_same && p.form.size[..2] == size {
            let all = vk::ImageCopy { src_subresource: layers, dst_subresource: layers, extent: p.form.size_of(0), ..Default::default() };
            device.cmd_copy_image(list, p.image, State::FROM.layout, to, State::TO.layout, &[all]);
        } else {
            let corner = |w: u32, h: u32| vk::Offset3D { x: w as i32, y: h as i32, z: 1 };
            let [from, whole] = [[Default::default(), corner(p.form.size[0], p.form.size[1])], [Default::default(), corner(size[0], size[1])]];
            let all = vk::ImageBlit { src_subresource: layers, src_offsets: from, dst_subresource: layers, dst_offsets: whole };
            device.cmd_blit_image(list, p.image, State::FROM.layout, to, State::TO.layout, &[all], vk::Filter::LINEAR);
        }
        self.barriers.push(super::picture::changes(to, part, State::TO, State::SHOWN));
        self.look_again();
    }

    // ---- what other threads wrote ----

    unsafe fn insert(&mut self, it: Written) {
        let start = times::start();
        if let Some(pool) = self.question.take() {
            // The answer is only about what came before.
            self.stop_drawing();
            gpu().device.cmd_end_query(self.list(), pool, 0);
        }
        for object in &it.notes.read {
            match thing::view(object.get()) {
                Some(view) => self.read(object.get(), view),
                None => self.read_buffer(object.get()),
            }
        }
        self.send_barriers();
        for object in &it.notes.drawn {
            if let Some(view) = thing::view(object.get()) {
                let state = if matches!(view.way, Way::Depth(_)) { State::DEPTH } else { State::COLOUR };
                self.want(view.of.get(), view.mips.clone(), state);
                self.wait_for(state, state);
            }
        }
        self.send_barriers();
        if let Err(e) = self.orders.insert(it.list, it.pool) {
            super::events::stop(&format!("Vulkan can't go on: {e} {}", gpu().lost().unwrap_or_default()));
        }
        // Before the one that is used now, whose place is the last. If there is none, `used` keeps this line from writing into these.
        self.pages.splice(0..0, it.pages);
        self.times.add_beside(&it.times);
        self.forget();
        self.times.end(Of::Replay, start);
    }

    // ---- batches ----

    /// The graphics card gets all orders so far.
    pub unsafe fn send(&mut self) -> u64 {
        self.send_with(None)
    }
    pub unsafe fn send_with(&mut self, shown: Option<Shown>) -> u64 {
        let start = times::start();
        self.send_barriers();
        self.pages.drain(..).for_each(|page| gpu().retire(page));
        self.used = PAGE;
        self.number = another();
        match gpu().send(&mut self.orders, shown) {
            Ok(number) => {
                self.forget();
                self.times.end(Of::Send, start);
                number
            }
            Err(e) => super::events::stop(&format!("Vulkan can't go on: {e} {}", gpu().lost().unwrap_or_default())),
        }
    }
    /// And is done with them when this returns.
    pub unsafe fn finish(&mut self) {
        let number = self.send();
        let _ = gpu().draws.wait(number);
    }
    /// The picture of a frame is done: waits if the graphics card is too far behind.
    pub unsafe fn end_picture(&mut self, number: u64) {
        let start = times::start();
        let _ = gpu().draws.wait(number.saturating_sub(AHEAD));
        self.times.end(Of::Wait, start);
        self.report.frame(&mut self.times);
    }
}

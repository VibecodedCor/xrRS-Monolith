//! The lanes of the shader bus: values that scripts and the engine write and that shaders read, each under a name
//! with an owner. Port of the lanes of `src/xrEngine/shader_bus.cpp`: who may take and write one, values for single
//! objects, and the update of a frame, when what was written becomes what is drawn with.
//!
//! The renderer keeps pointers to lanes and reads them while it draws, so a lane is never freed or moved, and is laid
//! out as C++ has it.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char};
use std::mem::replace;
use std::ops::{Deref, DerefMut};
use std::ptr::null;

use crate::cpp_list::List;
use crate::math::Vec3;
use crate::shader_bus::{self as rules, BITS_END, FIRST_BIT, PASS_REASONS};
use crate::shader_bus_specs::{PassSpec, TargetSpec};
use crate::shader_bus_state::{Bus, Object, Value, text};

/// A value as its bits, since it can be one of floats or of unsigned numbers
pub(crate) type Raw = [u32; 4];

pub(crate) fn raw(value: &Value) -> Raw {
    value.map(f32::to_bits)
}

// ---- texts ----

/// `ShaderBus::text`: a text that is there once and stays, so that equal ones are the same pointer. Null is no text,
/// which is another than an empty one.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Word(*const c_char);

impl Word {
    const NONE: Self = Self(null());

    pub(crate) fn as_ptr(self) -> *const c_char {
        self.0
    }

    pub(crate) fn text(self) -> &'static CStr {
        // SAFETY: null or of `Words`, which never frees one while the bus is there.
        unsafe { text(self.0) }
    }

    pub(crate) fn is_empty(self) -> bool {
        self.text().is_empty()
    }
}

#[derive(Default)]
pub struct Words(HashSet<CString>);

impl Words {
    fn find(&self, text: &CStr) -> Option<Word> {
        self.0.get(text).map(|t| Word(t.as_ptr()))
    }

    pub(crate) fn keep(&mut self, text: &CStr) -> Word {
        self.find(text).unwrap_or_else(|| {
            let kept = CString::from(text);
            let word = Word(kept.as_ptr());
            self.0.insert(kept);
            word
        })
    }
}

// ---- lanes ----

const FLOATS: u8 = 0;
pub(crate) const UINTS: u8 = 1;

/// `ShaderBus::lane_role`
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    None,
    Target,
    History,
    Pass,
    Mask,
}

/// `ShaderBus::readback_source`
const OFF: u8 = 0;
const TARGET: u8 = 4;
const HISTORY: u8 = 5;
const BUFFER: u8 = 6;
/// `ShaderBus::readback_state`
const NOTHING: u8 = 0;
const OK: u8 = 1;
const LOST: u8 = 3;

/// `ShaderBus::readback_request`: what a lane reads back from the graphics card
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Request {
    /// The lane of a target or a buffer; for the target of the last frame that of the target
    pub(crate) source_id: Word,
    pub(crate) x: f32,
    pub(crate) y: f32,
    /// Rows of a buffer
    pub(crate) first: u32,
    pub(crate) count: u16,
    pub(crate) source: u8,
    pub(crate) reduce: u8,
    pub(crate) w: u8,
    pub(crate) h: u8,
}

/// `ShaderBus::lane_readback`
#[repr(C)]
pub struct Readback {
    pub(crate) pending: Request,
    /// Since the last frame
    pub(crate) now: Request,
    pub(crate) landed: List<Raw>,
    pub(crate) result: List<Raw>,
    /// Goes up with every other request, so that nothing of an older one is taken
    pub(crate) generation: u32,
    pub(crate) landed_frame: u32,
    pub(crate) result_frame: u32,
    pub(crate) landed_state: u8,
    pub(crate) landed_in_flight: u8,
    pub(crate) landed_new: bool,
    pub(crate) state: u8,
    pub(crate) in_flight: u8,
}

/// `ShaderBus::lane`
#[repr(C)]
pub struct Lane {
    pub(crate) id: Word,
    pub(crate) hlsl: Word,
    pub(crate) owner: Word,
    pub(crate) source: Word,
    pub(crate) description: Word,
    pub(crate) pending: Raw,
    pub(crate) bound: Raw,
    pub(crate) forced: Raw,
    pub(crate) texture_pending: Word,
    pub(crate) texture_bound: Word,
    /// Empty until there is more than one row
    pub(crate) rows_pending: List<Raw>,
    pub(crate) rows_bound: List<Raw>,
    pub(crate) readback: *mut Readback,
    pub(crate) refusal: *const c_char,
    pub(crate) rows_declared: u32,
    /// How many have a value or the bit of their own
    pub(crate) objects: u32,
    pub(crate) changes: u32,
    pub(crate) writes: u32,
    pub(crate) refusals: u32,
    pub(crate) last_change_frame: u32,
    /// The renderer writes it.
    pub(crate) bound_frame: u32,
    pub(crate) buffer_rows: u32,
    pub(crate) buffer_bound: u32,
    pub(crate) index: u16,
    pub(crate) nonce: u16,
    pub(crate) kind: u8,
    pub(crate) declared_kinds: u8,
    pub(crate) role: Role,
    pub(crate) buffer_kind: u8,
    pub(crate) shared: bool,
    pub(crate) registered: bool,
    pub(crate) is_forced: bool,
    pub(crate) bound_forced: bool,
    pub(crate) warned: bool,
    pub(crate) rows_dirty: bool,
    /// A compute pass writes the buffer
    pub(crate) buffer_gpu: bool,
    /// A compute pass takes its size from the buffer
    pub(crate) buffer_args: bool,
    /// Is updated again behind the scripts of a frame
    pub(crate) late: bool,
}

const ZERO: Raw = [0; 4];

impl Lane {
    fn new(id: Word, index: u16) -> Self {
        Self {
            id,
            hlsl: Word::NONE,
            owner: Word::NONE,
            source: Word::NONE,
            description: Word::NONE,
            pending: ZERO,
            bound: ZERO,
            forced: ZERO,
            texture_pending: Word::NONE,
            texture_bound: Word::NONE,
            rows_pending: List::default(),
            rows_bound: List::default(),
            readback: std::ptr::null_mut(),
            refusal: null(),
            rows_declared: 0,
            objects: 0,
            changes: 0,
            writes: 0,
            refusals: 0,
            last_change_frame: 0,
            bound_frame: 0,
            buffer_rows: 0,
            buffer_bound: 0,
            index,
            nonce: 0,
            kind: FLOATS,
            declared_kinds: 0,
            role: Role::None,
            buffer_kind: 0,
            shared: false,
            registered: false,
            is_forced: false,
            bound_forced: false,
            warned: false,
            rows_dirty: false,
            buffer_gpu: false,
            buffer_args: false,
            late: false,
        }
    }

    pub(crate) fn kind(&self) -> u8 {
        self.kind
    }

    pub(crate) fn token(&self) -> u32 {
        (self.nonce as u32) << 16 | self.index as u32
    }

    fn readback(&self) -> Option<&'static mut Readback> {
        // SAFETY: null or made by `readback_request`, and never freed while the bus is there.
        unsafe { self.readback.as_mut() }
    }

    fn write(&mut self, value: Raw, kind: u8) {
        self.pending = value;
        if !self.rows_pending.is_empty() {
            self.rows_pending.with(|rows| rows[0] = value);
        }
        self.kind = kind;
        self.writes += 1;
    }

    /// At least as many rows, the first of them the value
    fn grow(&mut self, rows: usize) {
        let first = self.pending;
        self.rows_pending.with(|list| {
            if list.is_empty() {
                list.push(first);
            }
            if list.len() < rows {
                list.resize(rows, ZERO);
            }
        });
    }

    /// What is pending counts from now on. True if the texture is another one.
    fn latch(&mut self, frame: u32) -> bool {
        let value = if self.is_forced { self.forced } else { self.pending };
        let mut moved = value != self.bound;
        self.bound = value;
        if self.rows_dirty {
            let (pending, bound) = (&*self.rows_pending, &*self.rows_bound);
            moved |= pending.len() != bound.len() || pending.len() > 1 && pending[1..] != bound[1..];
            self.rows_bound.with(|rows| {
                rows.clear();
                rows.extend_from_slice(pending);
            });
            self.rows_dirty = false;
        }
        // the first row is always the value, so that a forced one is seen there too
        if !self.rows_bound.is_empty() {
            self.rows_bound.with(|rows| rows[0] = value);
        }
        self.bound_forced = self.is_forced;
        let other_texture = self.texture_pending != self.texture_bound;
        if other_texture {
            self.texture_bound = self.texture_pending;
        }
        if moved || other_texture {
            self.changes += 1;
            self.last_change_frame = frame;
        }
        other_texture
    }

    /// `get_row`: None behind the rows that there are
    pub(crate) fn row(&self, row: u32) -> Option<Raw> {
        (row < self.rows_declared.max(self.buffer_rows).max(1)).then(|| match row {
            0 => self.bound,
            _ => self.rows_bound.get(row as usize).copied().unwrap_or(ZERO),
        })
    }

    /// `get_readback`
    pub(crate) fn landed(&self, at: usize) -> Option<(Raw, u32)> {
        let r = self.readback().filter(|r| r.state == OK)?;
        Some((*r.result.get(at)?, r.result_frame))
    }
}

impl Readback {
    /// Another request counts from now on, or else what came for the one there is
    fn latch(&mut self, again: bool) {
        if again || self.now != self.pending {
            self.now = self.pending;
            self.generation = self.generation.wrapping_add(1);
            self.result.clear();
            self.state = NOTHING;
            self.landed_new = false;
        } else if self.landed_new {
            if self.landed_state == OK {
                let landed = &*self.landed;
                self.result.with(|result| {
                    result.clear();
                    result.extend_from_slice(landed);
                });
                self.result_frame = self.landed_frame;
            } else if self.landed_state != LOST {
                self.result.clear(); // a lost one keeps the last result
            }
            self.state = self.landed_state;
            self.landed_new = false;
        }
        self.in_flight = self.landed_in_flight;
    }

    /// The renderer read something.
    pub(crate) fn land(&mut self, state: u8, frame: u32, values: &[Raw]) {
        self.landed.with(|landed| {
            landed.clear();
            landed.extend_from_slice(values);
        });
        (self.landed_state, self.landed_frame, self.landed_new) = (state, frame, true);
    }
}

/// A lane that stays where it is
struct Held(*mut Lane);

impl Deref for Held {
    type Target = Lane;
    fn deref(&self) -> &Lane {
        unsafe { &*self.0 }
    }
}
impl DerefMut for Held {
    fn deref_mut(&mut self) -> &mut Lane {
        unsafe { &mut *self.0 }
    }
}
/// Only a rig ever ends a bus.
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: made of boxes. The lists are not freed by themselves.
        let mut lane = unsafe { Box::from_raw(self.0) };
        lane.rows_pending.free();
        lane.rows_bound.free();
        if !lane.readback.is_null() {
            let mut readback = unsafe { Box::from_raw(lane.readback) };
            readback.landed.free();
            readback.result.free();
        }
    }
}

// ---- objects ----

/// `ShaderBus::object_value`
#[repr(C)]
pub struct ObjectValue {
    lane: u32,
    value: Raw,
}
/// `ShaderBus::object_values`: what an object has of its own. Draws read it.
#[repr(C)]
#[derive(Default)]
pub struct ObjectValues {
    values: List<ObjectValue>,
}

impl ObjectValues {
    pub(crate) fn all(&self) -> &[ObjectValue] {
        &self.values
    }
}
impl ObjectValue {
    /// If it is one for this lane
    pub(crate) fn on(&self, lane: &Lane) -> Option<[f32; 4]> {
        (self.lane == lane.index.into()).then(|| self.value.map(f32::from_bits))
    }
}
impl Lane {
    pub(crate) fn bound_row(&self) -> [f32; 4] {
        self.bound.map(f32::from_bits)
    }
}

/// `XrRsBusObject`: where an object keeps its bits and values
#[repr(C)]
pub struct Parts {
    pub(crate) mask: *mut u32,
    pub(crate) values: *mut *mut ObjectValues,
    pub(crate) place: *const Vec3,
}

/// Something for one object that waits for the next frame
struct ObjectWrite {
    object: Object,
    lane: u16,
    clear: bool,
    /// The engine copies the bits of another object
    engine: bool,
    value: Raw,
}

// ---- what C++ gives ----

/// `XrRsConsoleValue`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ConsoleValue {
    pub(crate) kind: u32,
    pub(crate) count: u32,
    value: *const c_char,
    min: *const c_char,
    max: *const c_char,
    mask: u64,
    tokens: *const c_char,
}

impl ConsoleValue {
    const SWITCH: u32 = 0;
    const SWITCH_64: u32 = 1;
    pub(crate) const FLOATS: u32 = 3;
    const INTS: u32 = 4;
    const TOGGLE: u32 = 6;

    /// Can a lane show it?
    fn fits(&self) -> bool {
        match self.kind {
            Self::SWITCH | Self::TOGGLE => true,
            Self::INTS => matches!(self.count, 1 | 4),
            Self::FLOATS => matches!(self.count, 1 | 3 | 4),
            _ => false,
        }
    }

    /// # Safety
    /// The value is still there.
    unsafe fn read(&self) -> Raw {
        let mut all = ZERO;
        let numbers = all.iter_mut().take(self.count as usize).enumerate();
        unsafe {
            match self.kind {
                Self::INTS => numbers.for_each(|(i, to)| *to = (*self.value.cast::<i32>().add(i) as f32).to_bits()),
                Self::FLOATS => numbers.for_each(|(i, to)| *to = *self.value.cast::<u32>().add(i)),
                _ => {
                    let bits = if self.kind == Self::SWITCH_64 { *self.value.cast() } else { *self.value.cast::<u32>() as u64 };
                    all[0] = if bits & self.mask != 0 { 1f32 } else { 0.0 }.to_bits();
                }
            }
        }
        all
    }
}

/// `XrRsBusHost`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
    pub(crate) say: unsafe extern "C" fn(*const c_char),
    /// 0: there is no such command, 1: it has no value
    pub(crate) console: unsafe extern "C" fn(name: *const c_char, value: *mut ConsoleValue) -> u32,
    object: unsafe extern "C" fn(Object, *mut Parts),
    /// `renderable_Root`: who holds it, null for nobody
    holder: unsafe extern "C" fn(Object) -> Object,
}

impl Host {
    pub(crate) fn new(
        say: unsafe extern "C" fn(*const c_char),
        console: unsafe extern "C" fn(*const c_char, *mut ConsoleValue) -> u32,
        object: unsafe extern "C" fn(Object, *mut Parts),
        holder: unsafe extern "C" fn(Object) -> Object,
    ) -> Self {
        Host { say, console, object, holder }
    }
    fn parts(&self, object: Object) -> Parts {
        let mut parts = Parts { mask: std::ptr::null_mut(), values: std::ptr::null_mut(), place: null() };
        unsafe { (self.object)(object, &mut parts) };
        parts
    }
    /// The bits of an object
    pub(crate) fn mask(&self, object: Object) -> &'static mut u32 {
        // SAFETY: objects tell the bus before they go.
        unsafe { &mut *self.parts(object).mask }
    }
}

// ---- all of them ----

/// What the update of a frame leaves for the renderer, which reads it on the same thread. `XrRsBusFrame`
#[repr(C)]
pub struct Frame {
    pub(crate) readbacks: List<*mut Lane>,
    pub(crate) buffers: List<*mut Lane>,
    /// Those who hold something on the layer
    pub(crate) layer_roots: List<Object>,
    pub(crate) hotness: *mut Lane,
    pub(crate) tint: *mut Lane,
    /// Goes up when a lane shows another texture
    pub(crate) texture_serial: u32,
    /// Levels that were loaded
    pub(crate) level_epoch: u32,
}

pub struct Lanes {
    pub(crate) words: Words,
    all: Vec<Held>,
    by_id: HashMap<Word, usize>,
    writes: Vec<ObjectWrite>,
    /// Lanes that show a value of the console
    console: Vec<(usize, ConsoleValue)>,
    /// `obj_hotness` and `obj_tint`, which every mod writes, so they are shared from the start
    hotness: Option<usize>,
    tint: Option<usize>,
    pub(crate) random: u32,
    pub(crate) gpu_lanes: bool,
    pub(crate) pass_slots: u32,
    pub(crate) buffer_lanes: bool,
    pub(crate) mask: bool,
    pub(crate) mask_msaa: bool,
    pub(crate) targets_on: bool,
    /// Objects with bits, and those that the engine gave copied bits, which no list for scripts shows
    pub(crate) holders: Vec<Object>,
    copies: Vec<Object>,
    /// The lane that lists the holders, and how many it did last
    mask_objects: Option<usize>,
    mask_objects_count: usize,
    mask_objects_live: bool,
    pub(crate) level_epoch: u32,
    buffer_bytes: u32,
    late: Vec<usize>,
    pub(crate) particle_lane: u32,
    told_full: bool,
    pub(crate) frame: Frame,
}

impl Default for Lanes {
    fn default() -> Self {
        let frame = Frame {
            readbacks: List::default(),
            buffers: List::default(),
            layer_roots: List::default(),
            hotness: std::ptr::null_mut(),
            tint: std::ptr::null_mut(),
            texture_serial: 0,
            level_epoch: 0,
        };
        Self {
            words: Words::default(),
            all: Vec::new(),
            by_id: HashMap::new(),
            writes: Vec::new(),
            console: Vec::new(),
            hotness: None,
            tint: None,
            random: 1,
            gpu_lanes: false,
            pass_slots: 0,
            buffer_lanes: false,
            mask: false,
            mask_msaa: false,
            targets_on: false,
            holders: Vec::new(),
            copies: Vec::new(),
            mask_objects: None,
            mask_objects_count: 0,
            mask_objects_live: false,
            level_epoch: 0,
            buffer_bytes: 0,
            late: Vec::new(),
            particle_lane: 0,
            told_full: false,
            frame,
        }
    }
}

const MOST_LANES: usize = 0xffff; // a token has 16 bits for it
const MOST_ROWS: u32 = 4096;
const MOST_BUFFER_ROWS: usize = 65536;
const MOST_READBACKS: usize = 16;
const HISTORY_SUFFIX: &[u8] = b"_prev";

/// How a lane is taken
#[derive(Clone, Copy)]
pub struct By<'a> {
    pub(crate) owner: &'a CStr,
    pub(crate) description: &'a CStr,
    /// The script
    pub(crate) source: &'a CStr,
}

#[derive(Clone, Copy, PartialEq)]
pub enum How {
    /// Tells nothing if somebody else has it
    Quiet,
    Alone,
    Share,
}

/// The texts of a refused write that every lane of the kind gets
struct Unfit {
    mask: &'static CStr,
    gpu: Option<&'static CStr>,
    shared: Option<&'static CStr>,
}

fn drop_from(list: &mut Vec<Object>, object: Object) {
    if let Some(at) = list.iter().position(|&o| o == object) {
        list.swap_remove(at);
    }
}

fn number(n: impl ToString) -> Vec<u8> {
    n.to_string().into_bytes()
}


impl Bus {
    fn say(&mut self, parts: &[&[u8]]) {
        self.lines.extend(CString::new([b"[SHADER-BUS] ", &*parts.concat()].concat()));
    }

    /// With a mark in front that gives the line a color
    fn warn(&mut self, mark: &str, parts: &[&[u8]]) {
        self.lines.extend(CString::new([mark.as_bytes(), b" [SHADER-BUS] ", &parts.concat()].concat()));
    }

    pub(crate) fn find(&self, id: &CStr) -> Option<usize> {
        self.lanes.by_id.get(&self.lanes.words.find(id)?).copied()
    }

    pub(crate) fn lane(&self, id: &CStr) -> Option<&Lane> {
        self.find(id).map(|at| &*self.lanes.all[at])
    }

    pub(crate) fn lane_mut(&mut self, id: &CStr) -> Option<&mut Lane> {
        self.find(id).map(|at| &mut *self.lanes.all[at])
    }

    pub(crate) fn count(&self) -> usize {
        self.lanes.all.len()
    }

    /// Null behind the last
    pub(crate) fn at(&self, at: usize) -> *mut Lane {
        self.lanes.all.get(at).map_or(std::ptr::null_mut(), |held| held.0)
    }

    fn find_or_add(&mut self, id: &CStr) -> Option<usize> {
        if let Some(at) = self.find(id) {
            return Some(at);
        }
        let at = self.count();
        if at >= MOST_LANES {
            self.refused(id, c"the bus is full".as_ptr());
            if !replace(&mut self.lanes.told_full, true) {
                self.warn("!", &[b"lane '", id.to_bytes(), b"' refused, the bus is full at ", &number(at), b" lanes"]);
            }
            return None;
        }
        let word = self.lanes.words.keep(id);
        let mut lane = Lane::new(word, at as u16);
        match id.to_bytes() {
            b"obj_hotness" => self.lanes.hotness = Some(at),
            b"obj_tint" => self.lanes.tint = Some(at),
            _ => {}
        }
        lane.shared = self.for_all(Some(at));
        self.lanes.all.push(Held(Box::into_raw(Box::new(lane))));
        self.lanes.by_id.insert(word, at);
        Some(at)
    }

    /// `obj_hotness` and `obj_tint` take everybody.
    fn for_all(&self, at: Option<usize>) -> bool {
        at.is_some() && (at == self.lanes.hotness || at == self.lanes.tint)
    }

    // ---- taking a lane ----

    /// A token for everybody who shares a lane, the same again for the same owner
    fn join_lane(&mut self, at: usize, by: By) -> u32 {
        let id = self.lanes.all[at].id.text();
        let mut random = self.lanes.random;
        let joined = self.join(at as u16, by.owner, &mut random);
        self.lanes.random = random;
        let Some((nonce, new)) = joined else {
            self.refused(id, c"all tokens of the shared lane are taken".as_ptr());
            let count = number(self.writers(at as u16).len());
            self.warn("!", &[b"shared lane '", id.to_bytes(), b"' refused '", by.owner.to_bytes(), b"', it has ", &count, b" tokens"]);
            return 0;
        };
        if new {
            // the first one is who `owner_of` and `describe` tell about
            if !self.lanes.all[at].registered {
                self.register(at, by, nonce);
            }
            self.say(&[b"shared lane ", id.to_bytes(), b" joined by '", by.owner.to_bytes(), b"' from '", by.source.to_bytes(), b"'"]);
        }
        (nonce as u32) << 16 | at as u32
    }

    fn register(&mut self, at: usize, by: By, nonce: u16) {
        let words = &mut self.lanes.words;
        let [owner, description, source] = [by.owner, by.description, by.source].map(|t| words.keep(t));
        let lane = &mut *self.lanes.all[at];
        (lane.owner, lane.description, lane.source, lane.nonce, lane.registered) = (owner, description, source, nonce, true);
    }

    pub(crate) fn refuse_name(&mut self, name: &CStr, reason: &CStr) {
        if self.first_time(name) {
            self.warn("!", &[b"shader constant ", name.to_bytes(), b" ", reason.to_bytes()]);
        }
    }

    /// A shader reads a lane. None if the bus does not have it.
    pub(crate) fn declare(&mut self, host: &Host, name: &CStr, rows: u32, kind: u8) -> Option<usize> {
        let id = name.to_bytes_with_nul().strip_prefix(b"bus_")?;
        let id = CStr::from_bytes_with_nul(id).ok()?;
        if !rules::valid_id(id.to_bytes()) {
            self.refuse_name(name, c"is not a valid lane name");
            return None;
        }
        let at = self.find_or_add(id)?;
        if !self.lanes.all[at].registered && id.to_bytes().starts_with(b"cvar_") {
            self.show_console(host, at, name);
        }
        // only once a shader reads it, so that a start without one logs nothing
        if !self.lanes.all[at].registered && id == c"engine_mask_particles" {
            let description = c"x is 1 while the particle target holds this frame's particle tags, else 0";
            self.lanes.particle_lane = self.take_checked(id, By { owner: c"engine", description, source: c"engine" }, How::Quiet);
        }
        let hlsl = self.lanes.words.keep(name);
        let is_list = self.lanes.mask_objects == Some(at);
        let lane = &mut *self.lanes.all[at];
        lane.hlsl = hlsl;
        lane.rows_declared = lane.rows_declared.max(rows);
        lane.declared_kinds |= 1 << kind;
        if lane.writes == 0 && !is_list {
            lane.kind = kind;
        }
        Some(at)
    }

    /// `bus_bind_cvar`: a lane `cvar_x` shows the command `x`.
    fn show_console(&mut self, host: &Host, at: usize, hlsl: &CStr) {
        let id = self.lanes.all[at].id.text();
        let command = &id[5..];
        let mut value = ConsoleValue { kind: 0, count: 0, value: null(), min: null(), max: null(), mask: 0, tokens: null() };
        let found = unsafe { (host.console)(command.as_ptr(), &mut value) };
        if found == 0 {
            return self.refuse_name(hlsl, c"has no console command and reads 0");
        }
        if found == 1 || !value.fits() {
            return self.refuse_name(hlsl, c"has a console command with no number value and reads 0");
        }
        let description = CString::new([b"console value ", command.to_bytes()].concat()).unwrap_or_default();
        if self.take(id, By { owner: c"engine", description: &description, source: c"console" }, How::Quiet) != 0 {
            self.lanes.console.push((at, value));
        }
    }

    fn arguments(&mut self, id: &CStr, by: &By) -> bool {
        let (owner, description) = (by.owner.to_bytes(), by.description.to_bytes());
        let (reason, told): (_, &[u8]) = if !rules::valid_id(id.to_bytes()) {
            self.refused(id, c"a lane id the bus rejects".as_ptr());
            self.warn("!", &[b"rejected lane id '", id.to_bytes(), b"'"]);
            return false;
        } else if owner.is_empty() {
            (c"no owner", b"' needs an owner")
        } else if owner.len() > 64 {
            (c"an owner longer than 64 characters", b"' owner is longer than 64 characters")
        } else if description.len() > 256 {
            (c"a description longer than 256 characters", b"' description is longer than 256 characters")
        } else {
            return true;
        };
        self.refused(id, reason.as_ptr());
        self.warn("!", &[b"lane '", id.to_bytes(), told]);
        false
    }

    fn reserved(&mut self, id: &CStr, target: bool) -> bool {
        let reserved = rules::reserved(id.to_bytes(), target);
        if reserved {
            self.refused(id, c"an id reserved for the engine".as_ptr());
            self.warn("!", &[b"lane id '", id.to_bytes(), b"' is reserved for the engine"]);
        }
        reserved
    }

    /// `try_register`, `register_shared` and the quiet half of `register_lane`: the token, or 0
    pub(crate) fn take_for_script(&mut self, id: &CStr, by: By, how: How) -> u32 {
        if self.reserved(id, false) { 0 } else { self.take(id, by, how) }
    }

    /// `register_engine` too
    pub(crate) fn take(&mut self, id: &CStr, by: By, how: How) -> u32 {
        if self.arguments(id, &by) { self.take_checked(id, by, how) } else { 0 }
    }

    /// For arguments that are right
    fn take_checked(&mut self, id: &CStr, by: By, how: How) -> u32 {
        let short;
        let by = if by.source.count_bytes() < 256 {
            by
        } else {
            short = CString::new(&by.source.to_bytes()[..255]).unwrap_or_default();
            By { source: &short, ..by }
        };
        let Some(at) = self.find_or_add(id) else { return 0 };
        let (shared, registered, of) = { let lane = &*self.lanes.all[at]; (lane.shared, lane.registered, lane.owner.text()) };
        let share = how == How::Share;
        let (name, owner) = (id.to_bytes(), by.owner.to_bytes());
        if shared && (share || self.for_all(Some(at))) {
            return self.join_lane(at, by);
        }
        if share {
            if !registered {
                self.lanes.all[at].shared = true;
                return self.join_lane(at, by);
            }
            self.refused(id, c"it belongs to another owner alone".as_ptr());
            self.warn("~", &[b"lane '", name, b"' belongs to '", of.to_bytes(), b"' alone, '", owner, b"' cannot share it"]);
            return 0;
        }
        if shared {
            self.refused(id, c"it is shared, register_shared joins it".as_ptr());
            if how == How::Alone {
                self.warn("~", &[b"lane '", name, b"' is shared, '", owner, b"' did not take it, register_shared joins it"]);
            }
            return 0;
        }
        if registered {
            if of == by.owner {
                return self.lanes.all[at].token();
            }
            self.refused(id, c"it belongs to another owner".as_ptr());
            if how == How::Alone {
                self.warn("~", &[b"lane '", name, b"' stays with '", of.to_bytes(), b"', '", owner, b"' did not take it"]);
            }
            return 0;
        }
        let nonce = rules::next_nonce(&mut self.lanes.random);
        self.register(at, by, nonce);
        self.say(&[b"lane ", name, b" registered by '", owner, b"' from '", by.source.to_bytes(), b"'"]);
        self.lanes.all[at].token()
    }

    /// `register_lane` was refused: what the game ends with, if somebody else has the lane. An id of the engine is
    /// only refused.
    pub(crate) fn taken_by_other(&mut self, id: &CStr, by: By) -> Option<Word> {
        let at = self.find(id).filter(|&at| self.lanes.all[at].registered && !rules::reserved(id.to_bytes(), false))?;
        let lane = &*self.lanes.all[at];
        let (id, of, from) = (id.to_bytes(), lane.owner.text().to_bytes(), lane.source.text().to_bytes());
        let (owner, source) = (by.owner.to_bytes(), by.source.to_bytes());
        let line = if lane.shared {
            let all: Vec<_> = self.writers(at as u16).iter().map(|w| w.owner.to_bytes()).collect();
            let all = all.join(&b", "[..]);
            [b"shader bus lane '", id, b"' is shared by ", &*all, b", '", owner, b"' registered by '", source, b"' cannot take it alone"].concat()
        } else {
            [b"shader bus lane '", id, b"' already belongs to '", of, b"' registered by '", from, b"', '", owner, b"' registered by '", source, b"' cannot take it"].concat()
        };
        Some(self.lanes.words.keep(&CString::new(line).unwrap_or_default()))
    }

    // ---- targets, passes and masks ----

    fn refuse_new(&mut self, what: &str, id: &CStr, reason: &'static CStr) -> u32 {
        self.refuse_new_as(what, id, reason, reason.to_bytes())
    }

    /// With another line in the log than the reason that is kept
    fn refuse_new_as(&mut self, what: &str, id: &CStr, reason: &'static CStr, told: &[u8]) -> u32 {
        self.refused(id, reason.as_ptr());
        self.warn("!", &[what.as_bytes(), b" '", id.to_bytes(), b"' refused, ", told]);
        0
    }

    /// Can a target, a pass or a mask take the lane?
    fn role_free(&mut self, id: &CStr, owner: &CStr, role: Role) -> bool {
        let lane = self.lane(id);
        let (name, by) = (id.to_bytes(), owner.to_bytes());
        // these two are shared even before they are there
        if matches!(name, b"obj_hotness" | b"obj_tint") || lane.is_some_and(|l| l.shared) {
            self.refused(id, c"it is shared".as_ptr());
            self.warn("~", &[b"lane '", name, b"' is shared, '", by, b"' cannot take it as a target, pass or mask"]);
            return false;
        }
        let Some(lane) = lane.filter(|l| l.registered) else { return true };
        let of = lane.owner.text();
        let used = lane.role != role || !lane.texture_pending.is_empty() || !lane.texture_bound.is_empty() || lane.buffer_rows != 0;
        if of != owner {
            self.refused(id, c"it belongs to another owner".as_ptr());
            self.warn("~", &[b"lane '", name, b"' stays with '", of.to_bytes(), b"', '", by, b"' did not take it"]);
            return false;
        }
        if used {
            self.refused(id, c"it is in use as another kind of lane".as_ptr());
            self.warn("~", &[b"lane '", name, b"' of '", by, b"' is in use as another kind of lane"]);
            return false;
        }
        true
    }

    /// Are there lanes left for these?
    fn lanes_left(&mut self, ids: &[&CStr]) -> bool {
        let mut count = self.count();
        for id in ids {
            count += self.find(id).is_none() as usize;
            if count > MOST_LANES {
                self.refused(id, c"the bus is full".as_ptr());
                let now = number(self.count());
                self.warn("!", &[b"lane '", id.to_bytes(), b"' refused, the bus is full at ", &now, b" lanes"]);
                return false;
            }
        }
        true
    }

    /// Every refusal comes before the lanes are taken, so that a refused call adds none.
    ///
    /// # Safety
    /// The texts of the target are null or end with a 0.
    pub(crate) unsafe fn register_target(&mut self, by: By, target: &TargetSpec, screen: [u32; 2]) -> u32 {
        const WHAT: &str = "target";
        let id = unsafe { text(target.id) };
        if !self.arguments(id, &by) {
            return 0;
        }
        if !self.lanes.targets_on {
            return self.refuse_new(WHAT, id, c"this renderer has no targets");
        }
        if self.reserved(id, true) {
            return 0;
        }
        match rules::target_refusal(id.to_bytes(), target.size, target.sides, target.format, &target.clear) {
            0 => {}
            1 => return self.refuse_new_as(WHAT, id, c"a target id longer than 27 characters", b"a target id is at most 27 characters"),
            2 => return self.refuse_new(WHAT, id, c"a size side outside 1 to 4096"),
            3 => return self.refuse_new(WHAT, id, c"a format past rgba32f"),
            _ => return self.refuse_new(WHAT, id, c"a clear that is not finite"),
        }
        let last = CString::new([id.to_bytes(), HISTORY_SUFFIX].concat()).unwrap_or_default();
        if !self.role_free(id, by.owner, Role::Target) {
            return 0;
        }
        // what is wrong with the lane of the last frame is told for the target too
        if target.history && !self.role_free(&last, by.owner, Role::History) {
            let reason = self.refusal(&last);
            self.refused(id, reason);
            return 0;
        }
        let both = [id, &*last];
        if !self.lanes_left(&both[..1 + target.history as usize]) {
            self.refused(id, c"the bus is full".as_ptr());
            return 0;
        }
        match unsafe { self.specs.room_for(target, screen) } {
            0 => {}
            1 => return self.refuse_new(WHAT, id, c"the bus has 16 live targets"),
            _ => return self.refuse_new_as(WHAT, id, c"the targets would pass their memory budget", b"the bus targets would pass 1024 MB"),
        }
        let token = self.take_as(id, by, Role::Target);
        if target.history {
            self.take_as(&last, by, Role::History);
        }
        unsafe { self.specs.keep(target) };
        token
    }

    fn take_as(&mut self, id: &CStr, by: By, role: Role) -> u32 {
        let token = self.take_checked(id, by, How::Alone);
        if let Some(lane) = self.lane_mut(id) {
            lane.role = role;
        }
        token
    }

    /// # Safety
    /// The texts of the pass are null or end with a 0, and there are as many inputs as it says.
    pub(crate) unsafe fn register_pass(&mut self, by: By, pass: &mut PassSpec) -> u32 {
        const WHAT: &str = "pass";
        let id = unsafe { text(pass.id) };
        if !self.arguments(id, &by) {
            return 0;
        }
        if !self.lanes.targets_on {
            return self.refuse_new(WHAT, id, c"this renderer has no passes");
        }
        if self.reserved(id, false) {
            return 0;
        }
        let look = &mut pass.look;
        look.slots = self.lanes.pass_slots;
        let wrong = unsafe { look.refusal() } as usize;
        if wrong != 0 {
            return self.refuse_new(WHAT, id, PASS_REASONS[wrong]);
        }
        let [compute, indirect] = [look.cs, look.indirect].map(|t| unsafe { text(t) });
        let compute = !compute.is_empty();
        if compute && !self.lanes.gpu_lanes {
            return self.refuse_new(WHAT, id, c"this renderer has no compute passes");
        }
        // a buffer is the only output of a compute pass of its owner
        for output in look.outputs.iter().take(look.output_count as usize).map(|&o| unsafe { text(o) }) {
            let Some(lane) = self.lane(output).filter(|l| l.buffer_rows != 0) else { continue };
            let why = if !compute {
                ", which only a compute pass writes"
            } else if look.output_count > 1 {
                " beside other outputs"
            } else if lane.owner.text() != by.owner {
                " of another owner"
            } else if !look.has_grid && indirect.is_empty() && look.group[1] != 1 {
                ", its group takes y = 1"
            } else {
                continue;
            };
            let told = [b"output '", output.to_bytes(), b"' is a buffer lane", why.as_bytes()].concat();
            return self.refuse_new_as(WHAT, id, c"an output is a buffer lane it cannot write", &told);
        }
        if self.lane(indirect).is_some_and(|l| l.buffer_rows != 0 && l.owner.text() != by.owner) {
            let told = [b"indirect lane '", indirect.to_bytes(), b"' is a buffer lane of another owner"].concat();
            return self.refuse_new_as(WHAT, id, c"an indirect lane of another owner", &told);
        }
        if !self.role_free(id, by.owner, Role::Pass) || !self.lanes_left(&[id]) {
            return 0;
        }
        if !self.specs.room_for_pass(id) {
            return self.refuse_new(WHAT, id, c"the bus has 32 live passes");
        }
        let token = self.take_as(id, by, Role::Pass);
        if unsafe { self.specs.keep_as_pass(pass) } {
            self.pass_new(id);
        }
        token
    }

    pub(crate) fn register_mask(&mut self, id: &CStr, by: By) -> u32 {
        const WHAT: &str = "mask";
        if !self.arguments(id, &by) {
            return 0;
        }
        if !self.lanes.mask {
            return self.refuse_new(WHAT, id, c"this renderer has no object masks");
        }
        if self.reserved(id, false) {
            return 0;
        }
        if id.to_bytes().starts_with(b"obj_") {
            return self.refuse_new(WHAT, id, c"an obj_ id is an object value lane");
        }
        if !self.role_free(id, by.owner, Role::Mask) || !self.lanes_left(&[id]) {
            return 0;
        }
        let had = self.lane(id).filter(|l| l.registered).map_or(0, Lane::token);
        let Some(bit) = self.room_for_mask(had) else {
            return self.refuse_new(WHAT, id, c"all 14 object mask bits are taken");
        };
        let token = self.take_as(id, by, Role::Mask);
        self.take_mask(bit, token);
        if let Some(lane) = self.lane_mut(id) {
            (lane.pending, lane.kind) = ([1 << bit, 0, 0, 0], UINTS);
            lane.writes += 1;
        }
        token
    }

    /// `enable_mask`
    pub(crate) fn enable_mask(&mut self) {
        let description = c"x is how many objects hold a live mask bit, rows 1 to x hold their positions and bits";
        let token = self.take(c"engine_mask_objects", By { owner: c"engine", description, source: c"engine" }, How::Quiet);
        self.lanes.mask = true;
        if token != 0 {
            let at = token as usize & 0xffff;
            self.lanes.mask_objects = Some(at);
            self.lanes.all[at].kind = FLOATS;
        }
    }

    // ---- writing ----

    /// The lane that a token may write
    pub(crate) fn writable(&self, token: u32) -> Option<usize> {
        let (nonce, at) = ((token >> 16) as u16, token as usize & 0xffff);
        let lane = self.lanes.all.get(at).filter(|l| nonce != 0 && l.registered)?;
        let own = if lane.shared { self.writer(at as u16, nonce).is_some() } else { lane.nonce == nonce };
        own.then_some(at)
    }

    /// Always false, for the caller to answer
    pub(crate) fn refuse(&mut self, at: usize, what: &'static CStr) -> bool {
        let lane = &mut *self.lanes.all[at];
        lane.refusals += 1;
        lane.refusal = what.as_ptr();
        let (id, told) = (lane.id.text(), replace(&mut lane.warned, true));
        self.refused(id, what.as_ptr());
        if !told {
            self.warn("!", &[b"lane '", id.to_bytes(), b"' refused ", what.to_bytes()]);
        }
        false
    }

    /// What compute passes of its owner do with a buffer, as `XrRsBusUse`. Only one of unsigned numbers gives sizes.
    fn buffer_use(&self, at: usize) -> u32 {
        let lane = &*self.lanes.all[at];
        if lane.buffer_rows == 0 {
            return 0;
        }
        self.specs.buffer_use(lane.id.text(), lane.owner.text()) & if lane.kind == UINTS { 3 } else { 1 }
    }

    /// The lane of a token if it takes this. What is None is not asked.
    fn fit(&mut self, token: u32, unfit: Unfit) -> Option<usize> {
        let at = self.writable(token)?;
        let lane = &*self.lanes.all[at];
        let wrong = if lane.role == Role::Mask {
            Some(unfit.mask)
        } else if let Some(gpu) = unfit.gpu.filter(|_| self.buffer_use(at) & 1 != 0) {
            Some(gpu)
        } else {
            unfit.shared.filter(|_| lane.shared)
        };
        match wrong {
            Some(what) => {
                self.refuse(at, what);
                None
            }
            None => Some(at),
        }
    }

    pub(crate) fn set(&mut self, token: u32, value: Value) -> bool {
        let unfit = Unfit { mask: c"a value, it is an object mask", gpu: Some(c"a value, a compute pass writes the lane"), shared: None };
        let Some(at) = self.fit(token, unfit) else { return false };
        if !value.iter().all(|v| v.is_finite()) {
            return self.refuse(at, c"a value that is not finite");
        }
        let lane = &mut *self.lanes.all[at];
        if lane.shared {
            lane.kind = FLOATS;
            lane.writes += 1;
            Bus::write(self, at as u16, (token >> 16) as u16, value);
        } else {
            lane.write(raw(&value), FLOATS);
        }
        true
    }

    pub(crate) fn set_uint(&mut self, token: u32, value: Raw) -> bool {
        let unfit = Unfit {
            mask: c"a value, it is an object mask",
            gpu: Some(c"a value, a compute pass writes the lane"),
            shared: Some(c"a uint value, a shared lane takes set and set_object only"),
        };
        let at = self.fit(token, unfit);
        at.map(|at| self.lanes.all[at].write(value, UINTS)).is_some()
    }

    pub(crate) fn set_rows(&mut self, token: u32, first: u32, rows: &[Raw], kind: u8) -> bool {
        if rows.is_empty() {
            return false;
        }
        let unfit = Unfit {
            mask: c"rows, it is an object mask",
            gpu: Some(c"rows, a compute pass writes the lane"),
            shared: Some(c"rows, a shared lane takes set and set_object only"),
        };
        let Some(at) = self.fit(token, unfit) else { return false };
        if kind == FLOATS && !rows.iter().flatten().all(|&v| f32::from_bits(v).is_finite()) {
            return self.refuse(at, c"a value that is not finite");
        }
        let lane = &mut *self.lanes.all[at];
        let limit = MOST_ROWS.max(lane.buffer_rows);
        if first >= limit || rows.len() > (limit - first) as usize {
            return self.refuse(at, c"rows past the row limit");
        }
        let first = first as usize;
        lane.grow(first + rows.len());
        lane.pending = lane.rows_pending.with(|all| {
            all[first..first + rows.len()].copy_from_slice(rows);
            all[0]
        });
        (lane.rows_dirty, lane.kind) = (true, kind);
        lane.writes += 1;
        true
    }

    /// A value for one object, or None to take it back
    pub(crate) fn set_object(&mut self, token: u32, object: Object, value: Option<Value>) -> bool {
        let Some(at) = self.writable(token) else { return false };
        if !self.lanes.all[at].id.text().to_bytes().starts_with(b"obj_") {
            return self.refuse(at, c"an object value, the lane id does not start obj_");
        }
        if object.is_null() {
            return self.refuse(at, c"an object that does not exist");
        }
        if !value.iter().flatten().all(|v| v.is_finite()) {
            return self.refuse(at, c"a value that is not finite");
        }
        if self.lanes.all[at].shared {
            self.write_object(at as u16, (token >> 16) as u16, object, value);
        }
        self.queue(at, object, value.is_none(), value.map_or(ZERO, |v| raw(&v)));
        true
    }

    fn queue(&mut self, at: usize, object: Object, clear: bool, value: Raw) {
        self.lanes.writes.push(ObjectWrite { object, lane: at as u16, clear, engine: false, value });
        self.lanes.all[at].writes += 1;
    }

    pub(crate) fn set_mask(&mut self, token: u32, object: Object, on: bool) -> bool {
        let Some(at) = self.writable(token) else { return false };
        if self.lanes.all[at].role != Role::Mask {
            return self.refuse(at, c"an object, it is not a mask lane");
        }
        if self.mask_bit(token).is_none() {
            return self.refuse(at, c"an object, its mask bit is released");
        }
        if object.is_null() {
            return self.refuse(at, c"an object that does not exist");
        }
        self.queue(at, object, !on, ZERO);
        true
    }

    /// `copy_mask`: the engine wants an object to have these bits instead of those it has. True if that changes any.
    pub(crate) fn copy_mask(&mut self, object: Object, have: u32, want: u32) -> bool {
        let before = self.lanes.writes.len();
        for (bit, &token) in self.masks.tokens.iter().enumerate() {
            let b = 1 << bit;
            if (want ^ have) & b != 0 && token != 0 {
                self.lanes.writes.push(ObjectWrite { object, lane: token as u16, clear: want & b == 0, engine: true, value: ZERO });
            }
        }
        self.lanes.writes.len() > before
    }

    pub(crate) fn give_mask_back(&mut self, token: u32) -> bool {
        let Some(at) = self.writable(token) else { return false };
        if self.lanes.all[at].role != Role::Mask {
            return self.refuse(at, c"a release, it is not a mask lane");
        }
        if self.release_mask(token) {
            let lane = &mut *self.lanes.all[at];
            lane.pending = ZERO;
            lane.writes += 1;
        }
        true
    }

    /// `set_mask_layer`, `set_mask_hidden` and `set_mask_forward`
    pub(crate) fn set_mask_way(&mut self, token: u32, way: u32, on: bool) -> bool {
        let Some(at) = self.writable(token) else { return false };
        let [no_mask, released] = match way {
            0 => [c"a layer, it is not a mask lane", c"a layer, its mask bit is released"],
            1 => [c"hidden draws, it is not a mask lane", c"hidden draws, its mask bit is released"],
            _ => [c"forward draws, it is not a mask lane", c"forward draws, its mask bit is released"],
        };
        if self.lanes.all[at].role != Role::Mask {
            return self.refuse(at, no_mask);
        }
        if !self.mask_way(token, way, on) {
            return self.refuse(at, released);
        }
        self.lanes.all[at].writes += 1;
        true
    }

    pub(crate) fn set_texture(&mut self, token: u32, name: Option<&CStr>) -> bool {
        let Some(at) = self.writable(token) else { return false };
        if matches!(self.lanes.all[at].role, Role::Target | Role::History) {
            return self.refuse(at, c"a texture, it is a render target");
        }
        let shared = Some(c"a texture, a shared lane takes set and set_object only");
        if self.fit(token, Unfit { mask: c"a texture, it is an object mask", gpu: None, shared }).is_none() {
            return false;
        }
        let Some(name) = name.filter(|n| n.count_bytes() <= 255) else {
            return self.refuse(at, c"a texture name longer than 255 characters");
        };
        if name.to_bytes().get(..10).is_some_and(|n| n.eq_ignore_ascii_case(b"$user$bus_")) {
            return self.refuse(at, c"a texture lane as its texture");
        }
        let name = self.lanes.words.keep(name);
        let lane = &mut *self.lanes.all[at];
        lane.texture_pending = name;
        lane.writes += 1;
        true
    }

    /// The lane of a token that may read back
    fn reads_back(&mut self, token: u32) -> Option<usize> {
        let shared = Some(c"a readback, a shared lane takes set and set_object only");
        let at = self.fit(token, Unfit { mask: c"a readback, it is an object mask", gpu: None, shared })?;
        if !self.lanes.gpu_lanes {
            self.refuse(at, c"a readback, this renderer has none");
            return None;
        }
        Some(at)
    }

    fn request(&mut self, at: usize, reduce: Option<&CStr>, change: impl FnOnce(&mut Request)) -> bool {
        let ways = [c"none", c"mean", c"min", c"max"];
        let Some(way) = ways.iter().position(|&w| Some(w) == reduce) else {
            return self.refuse(at, c"a readback reduce other than none, mean, min or max");
        };
        let armed = |l: &Held| l.readback().is_some_and(|r| r.pending.source != OFF);
        if self.lanes.all.iter().enumerate().filter(|(i, l)| *i != at && armed(l)).count() >= MOST_READBACKS {
            return self.refuse(at, c"a readback past the 16 armed lanes");
        }
        let lane = &mut *self.lanes.all[at];
        if lane.readback.is_null() {
            let nothing = Request { source_id: Word::NONE, x: 0.0, y: 0.0, first: 0, count: 0, source: OFF, reduce: 0, w: 0, h: 0 };
            lane.readback = Box::into_raw(Box::new(Readback {
                pending: nothing,
                now: nothing,
                landed: List::default(),
                result: List::default(),
                generation: 0,
                landed_frame: 0,
                result_frame: 0,
                landed_state: NOTHING,
                landed_in_flight: 0,
                landed_new: false,
                state: NOTHING,
                in_flight: 0,
            }));
        }
        if let Some(r) = lane.readback() {
            r.pending.reduce = way as u8;
            change(&mut r.pending);
        }
        lane.writes += 1;
        true
    }

    pub(crate) fn set_readback(&mut self, token: u32, source: Option<&CStr>, place: [f32; 2], size: [u32; 2], reduce: Option<&CStr>) -> bool {
        let Some(at) = self.reads_back(token) else { return false };
        let pictures = [c"", c"light", c"scene", c"backbuffer"];
        let (from, id) = match pictures.iter().position(|&p| Some(p) == source) {
            Some(from) => (from as u8, Word::NONE),
            None => match source.and_then(|s| self.lane(s)).map(|l| (l.role, l.id)) {
                Some((Role::Target, id)) => (TARGET, id),
                Some((Role::History, id)) => {
                    let id = id.text().to_bytes();
                    let of = CString::new(&id[..id.len() - HISTORY_SUFFIX.len()]).unwrap_or_default();
                    (HISTORY, self.lanes.words.keep(&of))
                }
                _ => return self.refuse(at, c"a readback source other than light, scene, backbuffer or a render target"),
            },
        };
        // to stop needs no size, and leaves a lane that never read as it is
        if from == OFF {
            let lane = &mut *self.lanes.all[at];
            if let Some(r) = lane.readback() {
                (r.pending.source, r.pending.source_id) = (OFF, id);
                lane.writes += 1;
            }
            return true;
        }
        match rules::readback_refusal(place[0], place[1], size[0], size[1]) {
            0 => {}
            1 => return self.refuse(at, c"a readback centre outside 0 to 1"),
            _ => return self.refuse(at, c"a readback block outside 1 to 32 texels a side"),
        }
        self.request(at, reduce, |r| {
            (r.source, r.source_id, [r.x, r.y], [r.w, r.h]) = (from, id, place, size.map(|s| s as u8));
        })
    }

    pub(crate) fn set_readback_rows(&mut self, token: u32, source: Option<&CStr>, first: u32, count: u32, reduce: Option<&CStr>) -> bool {
        let Some(at) = self.reads_back(token) else { return false };
        let Some(id) = source.and_then(|s| self.lane(s)).filter(|l| l.buffer_rows != 0).map(|l| l.id) else {
            return self.refuse(at, c"a readback of rows from a lane that is not a buffer lane");
        };
        match rules::rows_refusal(first, count) {
            0 => {}
            1 => return self.refuse(at, c"a readback of rows outside 1 to 1024"),
            _ => return self.refuse(at, c"a readback first row past the buffer limit"),
        }
        self.request(at, reduce, |r| (r.source, r.source_id, r.first, r.count) = (BUFFER, id, first, count as u16))
    }

    pub(crate) fn set_buffer(&mut self, token: u32, rows: u32) -> bool {
        let Some(at) = self.writable(token) else { return false };
        if matches!(self.lanes.all[at].role, Role::Target | Role::History) {
            return self.refuse(at, c"a buffer, it is a render target");
        }
        let shared = Some(c"a buffer, a shared lane takes set and set_object only");
        if self.fit(token, Unfit { mask: c"a buffer, it is an object mask", gpu: None, shared }).is_none() {
            return false;
        }
        if !self.lanes.buffer_lanes {
            return self.refuse(at, c"a buffer, this renderer has none");
        }
        let now = self.lanes.all[at].buffer_rows;
        match rules::buffer_room(rows, now, self.lanes.buffer_bytes) {
            0 => {}
            1 => return self.refuse(at, c"a buffer outside 1 to 65536 rows"),
            2 => return true,
            _ => return self.refuse(at, c"a buffer past the 16 MiB all buffer lanes share"),
        }
        self.lanes.buffer_bytes += (rows - now) * 16;
        let lane = &mut *self.lanes.all[at];
        lane.grow(rows as usize);
        (lane.rows_dirty, lane.buffer_rows) = (true, rows);
        lane.writes += 1;
        true
    }

    pub(crate) fn set_late(&mut self, token: u32, on: bool) -> bool {
        let Some(at) = self.writable(token) else { return false };
        if self.lanes.all[at].shared {
            return self.refuse(at, c"a late latch, a shared lane takes set and set_object only");
        }
        self.lanes.all[at].late = on;
        true
    }

    pub(crate) fn enable_pass(&mut self, token: u32, on: bool) -> bool {
        let Some(at) = self.writable(token) else { return false };
        match self.lanes.all[at].role {
            Role::Pass => self.specs.enable(self.lanes.all[at].id.text(), on),
            _ => self.refuse(at, c"an enable, it is not a pass lane"),
        }
    }

    pub(crate) fn release_pass(&mut self, token: u32) -> bool {
        let Some(at) = self.writable(token) else { return false };
        match self.lanes.all[at].role {
            Role::Pass => self.specs.release_pass(self.lanes.all[at].id.text()),
            _ => self.refuse(at, c"a release, it is not a pass lane"),
        }
    }

    pub(crate) fn release_target(&mut self, token: u32) -> bool {
        let Some(at) = self.writable(token) else { return false };
        match self.lanes.all[at].role {
            Role::Target => self.specs.release_target(self.lanes.all[at].id.text()),
            _ => self.refuse(at, c"a release, it is not a target lane"),
        }
    }

    /// `bus_force` of the console, None for `bus_release`
    pub(crate) fn force(&mut self, id: &CStr, value: Option<Raw>) -> bool {
        let Some(lane) = self.lane_mut(id) else { return false };
        lane.is_forced = value.is_some();
        lane.forced = value.unwrap_or(lane.forced);
        true
    }

    // ---- reading ----

    /// The tokens that a lane has
    pub(crate) fn writer_count(&self, lane: &Lane) -> u32 {
        if lane.shared { self.writers(lane.index).len() as u32 } else { lane.registered as u32 }
    }

    /// What is written and not drawn with yet
    pub(crate) fn pending(&self, id: &CStr) -> Option<Raw> {
        let lane = self.lane(id)?;
        let shared = lane.shared.then(|| self.shared(lane.index)).flatten();
        Some(shared.map_or(lane.pending, |v| raw(&v)))
    }

    /// What draws of an object read
    pub(crate) fn of(&self, host: &Host, id: &CStr, object: Object) -> Option<Raw> {
        let lane = self.lane(id).filter(|_| !object.is_null())?;
        // SAFETY: null or made by `store`
        let block = unsafe { (*host.parts(object).values).as_ref() }.filter(|_| !lane.bound_forced);
        let own = block.and_then(|b| b.values.iter().find(|v| v.lane == lane.index as u32));
        Some(own.map_or(lane.bound, |v| v.value))
    }

    /// Does a shader read the lane that a token writes?
    pub(crate) fn declared(&self, token: u32) -> bool {
        self.writable(token).is_some_and(|at| self.lanes.all[at].rows_declared > 0)
    }

    pub(crate) fn note_old_command(&mut self, command: &CStr, writer: &CStr, ready: bool) {
        if self.old_command(command, writer, ready) {
            self.warn("~", &[command.to_bytes(), b" written from ", writer.to_bytes(), b", register a shader_bus lane instead"]);
        }
    }

    pub(crate) fn dump(&mut self, all: bool) {
        if all {
            let count = number(self.count());
            self.say(&[&count, b" lanes"]);
        }
        for at in 0..self.count() {
            // SAFETY: a lane stays where it is.
            let l = unsafe { &*self.at(at) };
            let id = l.id.text().to_bytes();
            if !l.registered {
                self.warn("~", &[b"bus_", id, b" is declared by a shader and registered by nobody"]);
            } else if all {
                let mut more = Vec::new();
                if !l.rows_bound.is_empty() || l.rows_declared > 1 {
                    more.extend_from_slice(format!(" rows {}/{}", l.rows_bound.len(), l.rows_declared).as_bytes());
                }
                if id.starts_with(b"obj_") {
                    more.extend_from_slice(format!(" objects {}", l.objects).as_bytes());
                }
                if !l.texture_bound.is_empty() {
                    more.extend([b" texture '", l.texture_bound.text().to_bytes(), b"'"].concat());
                }
                let forced: &[u8] = if l.is_forced { b" forced" } else { b"" };
                let kind: &[u8] = if l.kind == UINTS { b" uint" } else { b"" };
                let [owner, source, description] = [l.owner, l.source, l.description].map(|w| w.text().to_bytes());
                let value = value_text(l.kind == UINTS, &l.bound);
                self.say(&[b"bus_", id, b" owner '", owner, b"' from '", source, b"' = ", value.as_bytes(), forced, &more, kind, b" ", description]);
            }
            if l.is_forced && (!all || !l.registered) {
                let value = value_text(l.kind == UINTS, &l.forced);
                self.warn("~", &[b"bus_", id, b" is forced to ", value.as_bytes(), b" until bus_release"]);
            }
        }
    }

    // ---- the update of a frame ----

    /// `frame_latch`: what was written until now is what this frame draws with.
    pub(crate) fn latch(&mut self, host: &Host, frame: u32) {
        let lanes = &mut self.lanes;
        let reloaded = replace(&mut lanes.frame.level_epoch, lanes.level_epoch) != lanes.level_epoch;
        lanes.frame.readbacks.clear();
        lanes.frame.buffers.clear();
        lanes.late.clear();
        for (at, value) in &lanes.console {
            // SAFETY: commands stay as long as the console.
            lanes.all[*at].pending = unsafe { value.read() };
        }
        while let Some((at, value)) = self.next_changed() {
            self.lanes.all[at as usize].pending = raw(&value);
        }
        let mut other_texture = false;
        for at in 0..self.count() {
            let used = self.buffer_use(at);
            let lanes = &mut self.lanes;
            let held = lanes.all[at].0;
            let lane = &mut *lanes.all[at];
            other_texture |= lane.latch(frame);
            if let Some(r) = lane.readback() {
                r.latch(reloaded);
                if r.now.source != OFF {
                    lanes.frame.readbacks.push(held);
                }
            }
            if lane.buffer_rows != 0 {
                (lane.buffer_bound, lane.buffer_kind) = (lane.buffer_rows, lane.kind);
                (lane.buffer_gpu, lane.buffer_args) = (used & 1 != 0, used & 2 != 0);
                lanes.frame.buffers.push(held);
            }
            if lane.late {
                lanes.late.push(at);
            }
        }
        self.lanes.frame.texture_serial += other_texture as u32;

        for write in std::mem::take(&mut self.lanes.writes) {
            self.store(host, write);
        }
        self.latch_masks(host);
        let lanes = &mut self.lanes;
        lanes.mask_objects_live = lanes.mask_objects.is_some_and(|at| lanes.all[at].rows_declared != 0);
        let at = |at: Option<usize>| at.map_or(std::ptr::null_mut(), |at| lanes.all[at].0);
        (lanes.frame.hotness, lanes.frame.tint) = (at(lanes.hotness), at(lanes.tint));
        self.passes_seen(frame);
    }

    /// Something for one object arrives there.
    fn store(&mut self, host: &Host, write: ObjectWrite) {
        let ObjectWrite { object, lane: index, mut clear, engine, mut value } = write;
        let at = index as usize;
        if self.lanes.all[at].role == Role::Mask {
            // a bit that was given back since then stays away
            let Some(bit) = self.mask_bit(self.lanes.all[at].token()) else { return };
            let bits = host.mask(object);
            let was = *bits;
            *bits = if clear { was & !(1 << bit) } else { was | 1 << bit };
            if *bits == was {
                return;
            }
            let lanes = &mut self.lanes;
            if !engine {
                let objects = &mut lanes.all[at].objects;
                *objects = if clear { objects.saturating_sub(1) } else { *objects + 1 };
            }
            let holders = if engine { &mut lanes.copies } else { &mut lanes.holders };
            if was == 0 {
                holders.push(object);
            } else if *bits == 0 {
                drop_from(holders, object);
            }
            return;
        }
        if self.lanes.all[at].shared {
            let shared = self.shared_object(index, object);
            clear = shared.is_none();
            value = shared.map_or(value, |v| raw(&v));
        }
        let objects = &mut self.lanes.all[at].objects;
        // SAFETY: the object is there, or it would have told that it goes.
        let block = unsafe { &mut *host.parts(object).values };
        // SAFETY: null or made here
        let known = unsafe { block.as_ref() }.and_then(|b| b.values.iter().position(|v| v.lane == index as u32));
        if clear {
            let Some(known) = known else { return };
            *objects = objects.wrapping_sub(1);
            let values = unsafe { &mut (**block).values };
            values.with(|v| v.remove(known));
            if values.is_empty() {
                free_values(block);
            }
            return;
        }
        if block.is_null() {
            *block = Box::into_raw(Box::default());
        }
        let values = unsafe { &mut (**block).values };
        match known {
            Some(known) => values.with(|v| v[known].value = value),
            None => {
                values.push(ObjectValue { lane: index as u32, value });
                *objects += 1;
            }
        }
    }

    /// Bits that were given back leave all objects, and the lists of this frame are made.
    fn latch_masks(&mut self, host: &Host) {
        let freed = self.masks.parked;
        if freed != 0 {
            for holders in [&mut self.lanes.holders, &mut self.lanes.copies] {
                let mut i = 0;
                while i < holders.len() {
                    let bits = host.mask(holders[i]);
                    *bits &= !freed;
                    if *bits != 0 {
                        i += 1;
                    } else {
                        holders.swap_remove(i);
                    }
                }
            }
        }
        for bit in (FIRST_BIT..BITS_END).filter(|bit| freed & 1 << bit != 0) {
            self.lanes.all[self.masks.tokens[bit] as usize & 0xffff].objects = 0;
        }
        self.masks.frame();
        // something in a hand is drawn with who holds it, so they have to be in the frame
        let layer = self.masks.live_ways[0];
        let lanes = &mut self.lanes;
        lanes.frame.layer_roots.clear();
        if layer != 0 {
            for &holder in lanes.holders.iter().filter(|&&h| *host.mask(h) & layer != 0) {
                let root = unsafe { (host.holder)(holder) };
                if !root.is_null() {
                    lanes.frame.layer_roots.push(root);
                }
            }
        }
    }

    /// `frame_latch_late`: behind the scripts of the frame
    pub(crate) fn latch_late(&mut self, host: &Host, frame: u32) {
        if let Some(at) = self.lanes.mask_objects.filter(|_| self.lanes.mask_objects_live) {
            self.list_holders(host, at, frame);
        }
        let lanes = &mut self.lanes;
        let mut other_texture = false;
        for &at in &lanes.late {
            let lane = &mut *lanes.all[at];
            other_texture |= lane.latch(frame);
            if lane.buffer_rows != 0 {
                lane.buffer_kind = lane.kind;
            }
        }
        lanes.frame.texture_serial += other_texture as u32;
    }

    /// `bus_fill_mask_objects`: a row for each object with bits, behind the first with their number
    fn list_holders(&mut self, host: &Host, at: usize, frame: u32) {
        let live = self.masks.live;
        let lanes = &mut self.lanes;
        let count = lanes.holders.len().min(MOST_BUFFER_ROWS - 1);
        if count == 0 && lanes.mask_objects_count == 0 {
            return;
        }
        let held = lanes.all[at].0;
        let lane = &mut *lanes.all[at];
        if count + 1 > lane.buffer_rows as usize {
            let rows = rules::list_rows(count as u32);
            lane.rows_bound.with(|all| all.resize(rows as usize, ZERO));
            if lane.buffer_rows == 0 {
                lanes.frame.buffers.push(held);
            }
            lane.buffer_rows = rows;
        }
        lane.pending = raw(&[count as f32, 0.0, 0.0, 0.0]);
        lane.bound = lane.pending;
        let before = replace(&mut lanes.mask_objects_count, count);
        let holders = &lanes.holders[..count];
        lane.rows_bound.with(|all| {
            all[0] = lane.pending;
            for (row, &holder) in all[1..].iter_mut().zip(holders) {
                let parts = host.parts(holder);
                // SAFETY: as in `store`
                let (place, bits) = unsafe { (&*parts.place, *parts.mask & live) };
                *row = raw(&[place.x, place.y, place.z, bits as f32]);
            }
            all.iter_mut().take(before + 1).skip(count + 1).for_each(|row| *row = ZERO);
        });
        (lane.buffer_bound, lane.buffer_kind, lane.buffer_gpu) = (lane.buffer_rows, lane.kind, false);
        lane.changes += 1;
        lane.last_change_frame = frame;
    }

    /// `object_forget`: an object goes.
    pub(crate) fn forget(&mut self, host: &Host, object: Object) {
        self.lanes.writes.retain(|w| w.object != object);
        self.object_gone(object);
        let parts = host.parts(object);
        // SAFETY: it is still there.
        let (bits, block) = unsafe { (*parts.mask, &mut *parts.values) };
        let lanes = &mut self.lanes;
        if bits != 0 {
            let copy = lanes.copies.contains(&object);
            if !copy {
                for (bit, &token) in self.masks.tokens.iter().enumerate().skip(FIRST_BIT) {
                    if bits & 1 << bit != 0 && token != 0 {
                        let objects = &mut lanes.all[token as usize & 0xffff].objects;
                        *objects = objects.saturating_sub(1);
                    }
                }
            }
            drop_from(if copy { &mut lanes.copies } else { &mut lanes.holders }, object);
        }
        if let Some(values) = unsafe { block.as_ref() } {
            for value in &*values.values {
                let objects = &mut lanes.all[value.lane as usize].objects;
                *objects = objects.wrapping_sub(1);
            }
            free_values(block);
        }
    }
}

fn free_values(block: &mut *mut ObjectValues) {
    // SAFETY: made by `store`
    let mut values = unsafe { Box::from_raw(replace(block, std::ptr::null_mut())) };
    values.values.free();
}

/// `value_text`: a value as the log shows it
pub(crate) fn value_text(whole: bool, value: &Raw) -> String {
    let [x, y, z, w] = *value;
    if whole {
        return format!("({x}, {y}, {z}, {w})");
    }
    let [x, y, z, w] = value.map(|v| match f32::from_bits(v) {
        v if v.is_nan() => if v.is_sign_negative() { "-nan" } else { "nan" }.to_string(),
        v => format!("{:.6}", v as f64),
    });
    format!("({x}, {y}, {z}, {w})")
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn say(_: *const c_char) {}
    unsafe extern "C" fn console(_: *const c_char, _: *mut ConsoleValue) -> u32 {
        0
    }
    #[repr(C)]
    struct Thing {
        mask: u32,
        values: *mut ObjectValues,
        place: Vec3,
    }
    unsafe extern "C" fn object(object: Object, parts: *mut Parts) {
        let thing = object as *mut Thing;
        unsafe { *parts = Parts { mask: &raw mut (*thing).mask, values: &raw mut (*thing).values, place: &raw const (*thing).place } };
    }
    unsafe extern "C" fn holder(object: Object) -> Object {
        object
    }
    const HOST: Host = Host { say, console, object, holder };
    const MOD: By = By { owner: c"mod", description: c"", source: c"a.script" };
    const ONE: Value = [1.0, 2.0, 3.0, 4.0];

    #[test]
    fn values_wait_for_the_frame() {
        let mut bus = Bus::default();
        let token = bus.take_for_script(c"mine", MOD, How::Alone);
        assert!(token != 0 && token == bus.take_for_script(c"mine", MOD, How::Alone));
        assert_eq!(bus.take_for_script(c"mine", By { owner: c"other", ..MOD }, How::Alone), 0);
        assert_eq!(bus.lines.len(), 2);
        assert!(bus.set(token, ONE) && !bus.set(token ^ 1 << 16, ONE) && !bus.set(token, [f32::NAN; 4]));
        assert!(bus.set_rows(token, 1, &[[7; 4]], UINTS) && !bus.set_rows(token, 4096, &[[7; 4]], UINTS));
        assert_eq!((bus.lane(c"mine").unwrap().bound, bus.pending(c"mine")), (ZERO, Some(raw(&ONE))));
        bus.latch(&HOST, 5);
        let lane = bus.lane(c"mine").unwrap();
        assert_eq!((lane.bound, lane.row(1), lane.row(2), lane.changes, lane.last_change_frame), (raw(&ONE), None, None, 1, 5));
        assert_eq!((lane.rows_bound.len(), lane.rows_bound[1]), (2, [7; 4]));
    }

    #[test]
    fn values_of_objects() {
        let mut bus = Bus::default();
        let mut thing = Thing { mask: 0, values: std::ptr::null_mut(), place: Vec3::ZERO };
        let at = &raw mut thing as Object;
        let token = bus.take_for_script(c"obj_x", MOD, How::Alone);
        assert!(bus.set_object(token, at, Some(ONE)) && !bus.set_object(token, null(), Some(ONE)));
        assert_eq!(bus.of(&HOST, c"obj_x", at), Some(ZERO));
        bus.latch(&HOST, 1);
        assert_eq!((bus.of(&HOST, c"obj_x", at), bus.lane(c"obj_x").unwrap().objects), (Some(raw(&ONE)), 1));
        bus.enable_mask();
        let mask = bus.register_mask(c"m", MOD);
        assert!(mask != 0 && bus.set_mask(mask, at, true));
        bus.latch(&HOST, 2);
        assert_eq!((unsafe { *host_mask(at) }, bus.lanes.holders.len()), (1 << FIRST_BIT, 1));
        bus.forget(&HOST, at);
        assert_eq!((bus.lane(c"obj_x").unwrap().objects, bus.lane(c"m").unwrap().objects, bus.lanes.holders.len()), (0, 0, 0));
    }
    fn host_mask(at: Object) -> *const u32 {
        HOST.parts(at).mask
    }

    #[test]
    fn layouts() {
        assert_eq!([size_of::<Lane>(), size_of::<Readback>(), size_of::<Request>(), size_of::<Frame>(), size_of::<ObjectValue>(), size_of::<ConsoleValue>()], [224, 136, 32, 96, 20, 48]);
        assert_eq!(value_text(false, &raw(&[1.5, -0.0, 1e10, 0.0])), "(1.500000, -0.000000, 10000000000.000000, 0.000000)");
    }
}

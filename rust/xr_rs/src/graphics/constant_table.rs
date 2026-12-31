//! Shaders of Direct3D from their machine code, and the table of what each one reads: its constants with their places in
//! the buffers, its pictures and samplers. The tables of the shaders that draw together are merged into one.
//!
//! X-Ray had this in `create_shader` (`r4.cpp`), `R_constant_table` (`dx10r_constants.cpp`, `r_constants.cpp`) and
//! `dx10ConstantBuffer`. C++ reads the constants as `R_constant` and the tables as `R_constant_table`.

use super::engine::{engine, Engine, FAIL};
use super::resources::Contents;
use super::shader_make::{constant_kind, resource_kind};
use super::shared::{same_or_new, unused, ByContent, Held, Seen, Shared, Tables};
use super::values::{place_fits, Setup};
use crate::gpu::dx11::binding::{BufferRecord, Numbers, NUMBERS};
use crate::gpu::dx11::buffers::{xr_rs_buffers_make, Kind};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Answer, Any, Device1};
use crate::gpu::dx11::reflection::{Buffer, BufferDesc, ParameterDesc, Reflection, ResourceDesc, ShaderDesc, TypeDesc, VariableDesc};
use core::ffi::{c_char, c_void, CStr};
use core::arch::x86_64::{__m128i, _mm_setzero_si128};
use core::ptr::{null, null_mut};
use std::sync::atomic::AtomicU32;

/// `RC_dest_`: which kinds of shader use a constant, a bit each, or that it is a picture or a sampler
mod stage {
    pub const PIXEL: u32 = 1;
    pub const VERTEX: u32 = 2;
    pub const SAMPLER: u32 = 4;
    pub const GEOMETRY: u32 = 8;
    pub const HULL: u32 = 0x10;
    pub const DOMAIN: u32 = 0x20;
    pub const COMPUTE: u32 = 0x40;
}
/// Of each kind: its bit, where the number of the buffer is in `R_constant::destination`, and `CB_Buffer..Shader`.
/// In the order of the loads in a constant.
pub(super) const STAGES: [(u32, u32, u32); 6] =
    [(stage::PIXEL, 16, 0x10), (stage::VERTEX, 12, 0x20), (stage::GEOMETRY, 8, 0x30), (stage::HULL, 20, 0x40), (stage::DOMAIN, 24, 0x50), (stage::COMPUTE, 28, 0x60)];
pub(super) const PICTURE: u16 = 100; // RC_dx10texture
pub(super) const SAMPLER: u16 = 99; // RC_sampler

/// `shared_str`: texts that are the same have the same entry
#[repr(C)]
pub struct Name {
    /// A `str_value`, or null. `Engine::text_at` says where the text is in it.
    pub(super) entry: *const u8,
    /// All entries are in this
    _store: *const c_void,
}
/// `R_constant_load`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Load {
    pub(super) index: u16,
    pub(super) class: u16,
    pub(super) size: u32,
}
/// `R_constant`
#[repr(C)]
pub struct Constant {
    references: u32,
    pub(super) name: Name,
    pub(super) kind: u16,
    pub(super) destination: u32,
    pub(super) dimension: u8,
    pub(super) return_type: u8,
    pub(super) components: u8,
    pub(super) used: bool,
    /// As in `STAGES`
    pub(super) loads: [Load; 6],
    /// Of a picture, a sampler or a buffer to write to
    pub(super) sampler: Load,
    /// Who gives it its value, or null
    pub(super) handler: *const Setup,
}
const _: () = assert!(size_of::<Constant>() == 104);

impl Load {
    const NONE: Load = Load { index: u16::MAX, class: u16::MAX, size: 0 };
    fn number(&self) -> u64 {
        u64::from(self.index) | u64::from(self.class) << 16 | u64::from(self.size) << 32
    }
}
impl Constant {
    /// Of a picture, a sampler or a buffer to write to
    pub(super) fn place(&self) -> u16 {
        self.sampler.index
    }
    unsafe fn new(engine: &Engine, name: *const c_char) -> Constant {
        let mut own = Name { entry: null(), _store: null() };
        (engine.name)(name, &mut own);
        Constant {
            references: 1,
            name: own,
            kind: u16::MAX,
            destination: 0,
            dimension: 0,
            return_type: 0,
            components: 0,
            used: true,
            loads: [Load::NONE; 6],
            sampler: Load::NONE,
            handler: null(),
        }
    }
    /// `get_load`: `None` unless it is for one kind of shader exactly
    fn load(&mut self, destination: u32) -> Option<&mut Load> {
        let i = STAGES.iter().position(|s| s.0 == destination & 0xFF)?;
        Some(&mut self.loads[i])
    }
}

/// One of `R_constant_table::m_CBTable`, as `BufferRecord` in `binding.rs`: a buffer, and for which kind of shader it is in which place
#[repr(C)]
#[derive(Clone)]
struct BufferUse {
    number: u32,
    buffer: Held<NumberBuffer>,
}
/// What a shader reads, or the shaders of a pass. The constants stay where they are.
#[derive(Default)]
pub struct Reads {
    pub(super) constants: Vec<Box<Constant>>,
    buffers: Vec<BufferUse>,
}
fn records(all: &[BufferUse]) -> &[BufferRecord] {
    // SAFETY: the two are the same in memory.
    unsafe { core::slice::from_raw_parts(all.as_ptr().cast(), all.len()) }
}
impl Reads {
    #[cfg(not(windows))]
    pub(super) fn buffers(&self) -> &[BufferRecord] {
        records(&self.buffers)
    }
    pub(super) fn clear(&mut self) {
        self.constants.clear();
        self.buffers.clear();
    }
    /// Only after merging
    pub(super) fn get(&self, name: &CStr) -> Option<&Constant> {
        // SAFETY: a text
        let entry = unsafe { (engine().entry)(name.as_ptr()) };
        find(&self.constants, entry).map(|at| &*self.constants[at])
    }
    /// `merge`: adds what another shader reads.
    pub(super) unsafe fn merge(&mut self, other: &Reads) {
        Work { engine: engine(), reads: self }.merge(&other.constants);
        self.buffers.extend(other.buffers.iter().cloned());
    }
    /// Those with the same constants share one table. None if it reads nothing.
    pub(super) fn into_table(self) -> Held<Table> {
        if self.constants.is_empty() {
            return Held::NONE;
        }
        let mut content = Vec::with_capacity(self.constants.len() * 6);
        for c in &self.constants {
            let [pixel, vertex, ..] = c.loads;
            content.extend([c.name.entry as u64, u64::from(c.kind) | u64::from(c.destination) << 32]);
            content.extend([pixel.number(), vertex.number(), c.sampler.number(), c.handler as u64]);
        }
        // SAFETY: a box is a pointer, and a constant in one never moves.
        let constants = unsafe { core::mem::transmute::<Seen<Box<Constant>>, Seen<*const Constant>>(Seen::of(&self.constants)) };
        let buffers = Seen::of(&self.buffers);
        same_or_new(&content, Table { references: 1.into(), _unused: [0; 3], constants, buffers, reads: self }).0
    }
}

/// `R_constant_table`
#[repr(C)]
pub struct Table {
    references: AtomicU32,
    _unused: [u32; 3],
    /// Those of `reads`, for all that draws
    constants: Seen<*const Constant>,
    buffers: Seen<BufferUse>,
    reads: Reads,
}
const _: () = assert!(core::mem::offset_of!(Table, constants) == 16 && core::mem::offset_of!(Table, buffers) == 40);
impl Table {
    pub(super) fn reads(&self) -> &Reads {
        &self.reads
    }
    pub(super) fn constants(&self) -> &[*const Constant] {
        &self.constants
    }
    pub(super) fn buffers(&self) -> &[BufferRecord] {
        records(&self.buffers)
    }
    /// The names of the pictures of the shader bus that the engine makes, which are among those that are read
    pub(super) fn engine_pictures(&self) -> impl Iterator<Item = *const c_char> + '_ {
        let engine = engine();
        self.reads.constants.iter().filter(|c| c.kind == PICTURE && place_fits(c.sampler.index.into())).filter_map(move |c| {
            // SAFETY: the name of a constant stays.
            let name = unsafe { engine.text(c.name.entry) };
            name.to_bytes().starts_with(b"bus_engine_").then_some(name.as_ptr())
        })
    }
}
impl Shared for Table {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.constants.remove(self as *const _ as usize);
    }
}
impl ByContent for Table {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.constants
    }
}

/// What a shader reads, in work
struct Work<'a> {
    engine: &'static Engine,
    reads: &'a mut Reads,
}
impl Work<'_> {
    fn all(&self) -> &[Box<Constant>] {
        &self.reads.constants
    }
    /// The one with this name, or a new one at the end: and whether it is new
    unsafe fn get_or_add(&mut self, name: *const c_char) -> (&mut Constant, bool) {
        let there = find(self.all(), (self.engine.entry)(name));
        let at = there.unwrap_or(self.all().len());
        if there.is_none() {
            self.reads.constants.push(Box::new(Constant::new(self.engine, name)));
        }
        (&mut self.reads.constants[at], there.is_none())
    }
    unsafe fn name(&self, c: &Constant) -> &'static CStr {
        self.engine.text(c.name.entry)
    }
    unsafe fn fatal(&self, what: &CStr) {
        (self.engine.fatal)(what.as_ptr(), FAIL);
    }

    /// `parseConstants`: the members of a buffer
    unsafe fn members(&mut self, buffer: Buffer, destination: u32) {
        let mut desc = BufferDesc::EMPTY;
        buffer.GetDesc(&mut desc);
        for i in 0..desc.variables {
            let variable = buffer.GetVariableByIndex(i);
            let (mut v, mut t) = (VariableDesc::EMPTY, TypeDesc::EMPTY);
            variable.GetDesc(&mut v);
            variable.GetType().GetDesc(&mut t);
            let Some((kind, class)) = constant_kind(t.kind, t.class, t.columns, t.rows) else { continue };
            let used = v.flags & 2 != 0; // D3D_SVF_USED
            let (c, is_new) = self.get_or_add(v.name);
            if is_new {
                c.destination = destination;
                c.kind = kind;
                c.used = used;
            } else {
                c.destination |= destination;
                c.used |= used;
            }
            match c.load(destination) {
                Some(load) => *load = Load { index: v.start as u16, class, size: v.size },
                None => self.fatal(c"invalid enumeration for shader"),
            }
        }
    }
    /// `parseResources`: a picture, a sampler or a buffer to write to
    unsafe fn resource(&mut self, desc: &ResourceDesc, destination: u32) {
        let Some((kind, place)) = resource_kind(desc.kind, destination, desc.place) else { return };
        let (c, is_new) = self.get_or_add(desc.name);
        if is_new {
            c.destination = stage::SAMPLER;
            c.kind = kind;
            c.sampler.index = place;
            c.sampler.class = kind;
            c.dimension = desc.dimension as u8;
            c.return_type = desc.return_type as u8;
            c.components = ((desc.flags & 0xC) >> 2) as u8 + 1; // D3D_SIF_TEXTURE_COMPONENTS
        } else if c.destination != stage::SAMPLER || c.kind != kind || c.sampler.index != place || c.sampler.class != kind {
            self.fatal(c"a shader has two pictures or samplers of one name");
        }
    }
    /// `parse`: all that a shader reads. Afterwards the table is in the order of the names' letters.
    unsafe fn read(&mut self, shader: Reflection, destination: u32) {
        let mut desc = ShaderDesc::EMPTY;
        shader.GetDesc(&mut desc);
        for number in 0..desc.buffers {
            let buffer = shader.GetConstantBufferByIndex(number);
            if buffer.is_none() {
                continue;
            }
            let Some(&(_, shift, kind)) = STAGES.iter().find(|s| s.0 == destination & 0xFF) else {
                return self.fatal(c"invalid enumeration for shader");
            };
            self.members(buffer, destination | number << shift);
            self.reads.buffers.push(BufferUse { number: number | kind, buffer: NumberBuffer::of(self.engine, buffer) });
        }
        for i in 0..desc.resources {
            let mut resource = ResourceDesc::EMPTY;
            shader.GetResourceBindingDesc(i, &mut resource);
            self.resource(&resource, destination);
        }
        let engine = self.engine;
        self.reads.constants.sort_by(|a, b| engine.text(a.name.entry).cmp(engine.text(b.name.entry)));
    }
    /// `merge`: adds what another table has. Afterwards the table is in the order of the names' entries, for `get`.
    unsafe fn merge(&mut self, other: &[Box<Constant>]) {
        let own = self.all().len();
        for from in other {
            // Those that are new are looked at only by the next merge
            let Some(at) = find(&self.all()[..own], from.name.entry) else {
                let mut c = Constant::new(self.engine, self.name(from).as_ptr());
                c.destination = from.destination;
                c.kind = from.kind;
                c.loads = from.loads;
                c.sampler = from.sampler;
                c.dimension = from.dimension;
                c.return_type = from.return_type;
                c.components = from.components;
                c.used = from.used;
                self.reads.constants.push(Box::new(c));
                continue;
            };
            // A value from a mod keeps the shader merged first. One that does not agree with it, or reads it as a picture
            // again, is left out.
            let name = self.name(from);
            let refuse = self.engine.refuse;
            let c = &mut *self.reads.constants[at];
            if name.to_bytes().starts_with(b"bus_") {
                if c.destination & from.destination & stage::SAMPLER != 0 {
                    refuse(name.as_ptr(), c"is read in more than one shader stage of a pass, only the first stage binds it".as_ptr());
                    continue;
                }
                if c.kind != from.kind {
                    refuse(name.as_ptr(), c"has a different type in another shader stage, stages that differ from the first one read are skipped".as_ptr());
                    continue;
                }
            }
            c.destination |= from.destination;
            c.used |= from.used;
            match STAGES.iter().position(|s| s.0 == from.destination & 0xFF) {
                Some(i) => c.loads[i] = from.loads[i],
                None => self.fatal(c"invalid enumeration for shader"),
            }
        }
        if self.all().len() > own {
            self.reads.constants.sort_by_key(|c| c.name.entry);
        }
    }
}

unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    if s.is_null() {
        b""
    } else {
        CStr::from_ptr(s).to_bytes()
    }
}
/// `R_constant_table::get`: `std::lower_bound` by entry, with the steps of the C++ because it also looks into tables that
/// are not in this order
fn find(table: &[Box<Constant>], entry: *const u8) -> Option<usize> {
    let (mut first, mut count) = (0, table.len());
    while count > 0 {
        let half = count / 2;
        if table[first + half].name.entry < entry {
            first += half + 1;
            count -= half + 1;
        } else {
            count = half;
        }
    }
    table.get(first).filter(|c| c.name.entry == entry).map(|_| first)
}

// ---- The shaders themselves ------------------------------------------------------------------------------------

/// What is known of a new shader
pub(super) struct Made {
    pub object: Object,
    pub reads: Reads,
    /// Pixel shader: it reads `s_base` with `smp_base`, and from where: the picture, the sampler
    pub base: Option<[u8; 2]>,
    /// Vertex shader: the first it writes is where in the picture the vertex is
    pub place_first: bool,
}

/// `bus_base`: where the picture of the thing and its sampler are. The table is in the order of letters, so all are looked at.
unsafe fn base(work: &Work) -> Option<[u8; 2]> {
    let last = |name: &[u8]| work.all().iter().rev().find(|c| work.name(c).to_bytes() == name);
    let (picture, sampler) = (last(b"s_base")?, last(b"smp_base")?);
    (picture.kind == PICTURE && sampler.kind == SAMPLER).then_some([picture.sampler.index as u8, sampler.sampler.index as u8])
}
/// `bus_uv_first`: the first value that comes out is `TEXCOORD0`, and x and y of it are written
unsafe fn place_first(shader: Reflection) -> bool {
    let mut d = ParameterDesc::EMPTY;
    shader.GetOutputParameterDesc(0, &mut d) >= 0 && text(d.name) == b"TEXCOORD" && d.index == 0 && d.register == 0 && d.mask & 3 == 3 && d.read_write & 3 == 0
}

/// `D3D_SHADER_REQUIRES_64_UAVS`
const MANY_TO_WRITE_TO: u64 = 8;

/// Makes a shader of its machine code and finds out what it reads. `kind`: the first letter of what it was compiled for. `file`: for the log
/// # Safety
/// The device is a living one, and the code is what the compiler made for this kind of shader.
pub(super) unsafe fn create(device: Device1, kind: u8, code: &[u8], file: &CStr, made: &mut Made) -> Answer {
    let engine = engine();
    let Made { object, reads, base: to_base, place_first: to_place_first } = made;
    let work = &mut Work { engine, reads };
    let file = file.to_string_lossy();
    let log = |s: String| engine.say(s);
    let data = code.as_ptr().cast();
    // Without a short name the game cannot go on if it fails
    let (destination, short, name) = match kind {
        b'p' => (stage::PIXEL, "PS", "CreatePixelShader"),
        b'v' => (stage::VERTEX, "VS", "CreateVertexShader"),
        b'g' => (stage::GEOMETRY, "GS", "CreateGeometryShader"),
        b'h' => (stage::HULL, "", ""),
        b'd' => (stage::DOMAIN, "", ""),
        b'c' => (stage::COMPUTE, "", ""),
        _ => {
            work.fatal(c"unknown kind of shader");
            return FAIL;
        }
    };
    let mut reflection = Reflection(null_mut());
    let answer;
    // Direct3D 11.0 refuses a shader that writes to a buffer past the eighth
    if kind == b'c' {
        answer = (engine.reflect)(data, code.len(), &mut reflection);
        if answer >= 0 && !reflection.is_none() && reflection.GetRequiresFlags() & MANY_TO_WRITE_TO != 0 {
            log("! compute shader binds a UAV past u7 and is not created".into());
        } else {
            made_or_fatal(work, device.CreateComputeShader(data, code.len(), null_mut(), object));
        }
    } else {
        let (size, none, to) = (code.len(), null_mut(), &raw mut *object);
        let created = match kind {
            b'p' => device.CreatePixelShader(data, size, none, to),
            b'v' => device.CreateVertexShader(data, size, none, to),
            b'g' => device.CreateGeometryShader(data, size, none, to),
            b'h' => device.CreateHullShader(data, size, none, to),
            _ => device.CreateDomainShader(data, size, none, to),
        };
        if short.is_empty() {
            made_or_fatal(work, created);
        } else if created < 0 {
            log(format!("! {short}: {file}"));
            log(format!("! {name} hr == 0x{created:08x}"));
            return FAIL;
        }
        answer = (engine.reflect)(data, size, &mut reflection);
    }
    if answer < 0 || reflection.is_none() {
        if short.is_empty() {
            log(format!("! D3DReflectShader {file} hr == 0x{answer:08x}"));
        } else {
            log(format!("! {short}: {file}"));
            log(format!("! D3DReflectShader hr == 0x{answer:08x}"));
        }
        return answer;
    }
    work.read(reflection, destination);
    match kind {
        b'p' => *to_base = base(work),
        b'v' => *to_place_first = place_first(reflection),
        _ => {}
    }
    reflection.Release();
    answer
}
unsafe fn made_or_fatal(work: &Work, answer: Answer) {
    if answer < 0 {
        (work.engine.fatal)(c"creating a shader".as_ptr(), answer);
    }
}

// ---- Buffers of constants --------------------------------------------------------------------------------------

/// Eight to a number, the last one filled up with zeros
fn add_bytes(to: &mut Vec<u64>, bytes: &[u8]) {
    to.extend(bytes.chunks(8).map(|part| {
        let mut number = [0; 8];
        number[..part.len()].copy_from_slice(part);
        u64::from_le_bytes(number)
    }));
}

/// What is in a buffer of constants, as numbers: two shaders whose buffers have the same share one. Its kind and name,
/// and of each member its type and name. The place of the name of a type is among them, as it always was, so buffers are
/// shared only when the compiler's library gives the same one again.
unsafe fn layout(buffer: Buffer, desc: &BufferDesc) -> Vec<u64> {
    let mut to = vec![desc.kind.into()];
    let text = |to: &mut Vec<u64>, s: *const c_char| {
        let text = text(s);
        to.push(text.len() as u64);
        add_bytes(to, text);
    };
    text(&mut to, desc.name);
    for i in 0..desc.variables {
        let variable = buffer.GetVariableByIndex(i);
        let (mut v, mut t) = (VariableDesc::EMPTY, TypeDesc::EMPTY);
        variable.GetType().GetDesc(&mut t);
        variable.GetDesc(&mut v);
        to.extend([t.class, t.kind, t.rows, t.columns, t.elements, t.members, t.offset].map(u64::from));
        to.push(t.name as u64);
        text(&mut to, v.name);
    }
    to
}

/// `dx10ConstantBuffer`: a buffer of numbers on the graphics card, and what is to be in it
#[repr(C)]
pub struct NumberBuffer {
    references: AtomicU32,
    _unused: [u32; 9],
    /// For all that draws
    numbers: Numbers,
    /// What is to be in it, and behind that what was sent last
    memory: Vec<__m128i>,
}
const _: () = assert!(core::mem::offset_of!(NumberBuffer, numbers) == NUMBERS);
impl NumberBuffer {
    unsafe fn of(engine: &Engine, like: Buffer) -> Held<NumberBuffer> {
        let mut desc = BufferDesc::EMPTY;
        like.GetDesc(&mut desc);
        let numbers = Numbers { d3d: null_mut(), size: desc.size, data: null_mut(), changed: true, kept: false };
        let new = NumberBuffer { references: 1.into(), _unused: [0; 9], numbers, memory: Vec::new() };
        let made = same_or_new(&layout(like, &desc), new).0;
        if made.get().is_some_and(|b| b.numbers.d3d.is_null()) {
            engine.stop("a buffer of numbers for shaders");
        }
        made
    }
}
impl Shared for NumberBuffer {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.buffers.remove(self as *const _ as usize);
    }
    fn end(&mut self) {
        if !self.numbers.d3d.is_null() {
            // SAFETY: it is this one's.
            unsafe { Any(self.numbers.d3d).Release() };
        }
    }
}
impl ByContent for NumberBuffer {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.buffers
    }
    fn begin(&mut self, _: &mut Tables) {
        // SAFETY: a zero is a zero.
        self.memory = vec![unsafe { _mm_setzero_si128() }; (2 * self.numbers.size as usize).div_ceil(16)];
        self.numbers.data = self.memory.as_mut_ptr().cast();
        // SAFETY: the device is that of the game.
        unsafe { xr_rs_buffers_make(engine().device(), Kind::Numbers, self.numbers.size, null(), &mut self.numbers.d3d) };
    }
}

// ---- C interface, only for rigs: xr_rs_shaders.h of oracle/common/last_layers.sh ----

/// The graphics card no longer uses this buffer, and had the last count of it.
/// # Safety
/// It is from here.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_numbers_unused(buffer: *mut u8) {
    unused(buffer.cast::<NumberBuffer>());
}
/// `R_constant_table::get`: null if there is none with this name
/// # Safety
/// The table is a living one or null, `name` ends with a zero.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_constant_of(table: *const Table, name: *const c_char) -> *const Constant {
    let Some(table) = table.as_ref() else { return null() };
    table.reads.get(CStr::from_ptr(name)).map_or(null(), |c| c)
}

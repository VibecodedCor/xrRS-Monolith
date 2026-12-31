//! Compiled shaders: found by their names, and otherwise read, compiled and told to the graphics card. Ported from
//! `CResourceManager::CreateShader` (`dx10ResourceManager_Resources.cpp`), `create_shader` (`r4.cpp`) and `SVS`, `SPS`, `SGS`, `SHS`, `SDS`
//! and `SCS` of `SH_Atomic.h`. There is one type for all of them, which C++ reads as `ShaderCode`.

use super::constant_table::{create, Made, Reads};
use super::engine::{engine, Job, FAIL};
use super::resources::Contents;
use super::shader_compile::{xr_rs_shader_entry, xr_rs_shader_reason, Macro};
use super::shared::{same_or_new, ByContent, Held, Shared, Tables};
use crate::file_system::game;
use crate::gpu::dx11::binding::{blob, xr_rs_layouts_forget};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Answer, Any};
use core::ffi::{c_char, c_void, CStr};
use std::ffi::CString;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The folder of this renderer's shaders in that of all shaders
pub(super) const FOLDER: &[u8] = b"r3\\";
pub(super) const ALL_SHADERS: &CStr = c"$game_shaders$";

/// In the order of [`binding`](crate::gpu::dx11::binding)
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Pixel,
    Vertex,
    Geometry,
    Hull,
    Domain,
    Compute,
}
impl Stage {
    pub(super) const ALL: [Stage; 6] = [Stage::Pixel, Stage::Vertex, Stage::Geometry, Stage::Hull, Stage::Domain, Stage::Compute];

    /// From the first letter of what it is compiled for
    pub(super) fn of(letter: u8) -> Option<Stage> {
        Self::ALL.into_iter().find(|s| s.target().to_bytes()[0] == letter)
    }
    /// What it is compiled for, unless the shader says another version
    fn target(self) -> &'static CStr {
        [c"ps_2_0", c"vs_2_0", c"gs_4_0", c"hs_5_0", c"ds_5_0", c"cs_5_0"][self as usize]
    }
    pub(super) fn ending(self) -> &'static str {
        [".ps", ".vs", ".gs", ".hs", ".ds", ".cs"][self as usize]
    }
}

/// `SInputSignature`: how the vertices lie that a vertex shader reads. Shaders that read them the same way share one.
#[repr(C)]
pub struct Signature {
    references: AtomicU32,
    /// `ID3DBlob`
    pub(super) blob: Object,
}
impl Signature {
    /// Takes the blob.
    unsafe fn new(blob_of_it: Object) -> Held<Signature> {
        let bytes = blob(blob_of_it);
        let mut content = vec![bytes.len() as u64];
        content.extend(bytes.chunks(8).map(|part| {
            let mut number = [0; 8];
            number[..part.len()].copy_from_slice(part);
            u64::from_le_bytes(number)
        }));
        let (signature, is_new) = same_or_new(&content, Signature { references: 1.into(), blob: blob_of_it });
        if !is_new {
            Any(blob_of_it).Release();
        }
        signature
    }
}
impl Shared for Signature {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        for declaration in tables.declarations.things() {
            // SAFETY: what is in a table is alive.
            unsafe { xr_rs_layouts_forget(&mut *(*(declaration as *mut super::geometry::Declaration)).layouts, self.blob) };
        }
        // SAFETY: nobody draws with a shader that goes.
        unsafe { super::painter::xr_rs_painter_forget_signature(self.blob) };
        tables.signatures.remove(self as *const _ as usize);
    }
    fn end(&mut self) {
        // SAFETY: it is this one's.
        unsafe { Any(self.blob).Release() };
    }
}
impl ByContent for Signature {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.signatures
    }
}

/// `ShaderCode`
#[repr(C)]
pub struct Code {
    references: AtomicU32,
    kind: Stage,
    /// With its zero
    name: *const c_char,
    /// Null for the shader `null`
    pub(super) object: Object,
    pub(super) signature: Held<Signature>,
    /// `bus_uv_first`: the first that comes out is where in the picture of the thing the vertex is, so that masks can look there for holes
    pub(super) place_first: bool,
    /// `bus_base`: it reads the picture of the thing with its sampler. `bus_base_t`, `bus_base_s`: at which places
    pub(super) reads_base: bool,
    pub(super) base: [u8; 2],
    // The rest is only for Rust.
    pub(super) reads: Reads,
    own_name: CString,
}
impl Code {
    pub(super) fn name(&self) -> &CStr {
        &self.own_name
    }
    /// How many have it
    pub(super) fn uses(&self) -> u32 {
        self.references.load(Relaxed)
    }
}
impl Shared for Code {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.codes[self.kind as usize].take(&self.own_name);
    }
    fn end(&mut self) {
        if !self.object.is_null() {
            // SAFETY: it is this one's.
            unsafe { Any(self.object).Release() };
        }
    }
}

/// The text of a shader
fn open(file: &[u8], ending: &str) -> (Option<game::GameFile>, Vec<u8>) {
    let files = game::files();
    let path = files.path_in(ALL_SHADERS, &[FOLDER, file, ending.as_bytes()].concat());
    (files.open(&path), path)
}

/// The one with this name, or a new one. `asked`: the name of its file, and in brackets what else it is compiled with.
/// `sample`: for this sample of a pixel only, less than 0: for all
///
/// Only one thread at a time makes shaders, see `library.rs`.
pub(super) unsafe fn get(kind: Stage, asked: &CStr, sample: i32, options: &[Macro]) -> Held<Code> {
    let engine = engine();
    let mut name = asked.to_bytes().to_vec();
    match kind {
        // For no bones and for one the vertices lie differently.
        Stage::Vertex => {
            let skinning = engine.bones();
            if skinning >= 0 {
                name.extend(format!("_{skinning}").bytes());
            }
        }
        Stage::Pixel if (0..8).contains(&sample) => name.extend(format!("_{sample}").bytes()),
        _ => {}
    }
    let name = CString::new(name).unwrap_or_default();
    let there = Tables::with(|tables| tables.codes[kind as usize].thing(&name).map(|code| Held::of(code as *mut Code)));
    if let Some(there) = there {
        return there;
    }

    let mut code = Box::new(Code {
        references: 1.into(),
        kind,
        name: name.as_ptr(),
        object: null_mut(),
        signature: Held::NONE,
        place_first: false,
        reads_base: false,
        base: [0; 2],
        reads: Reads::default(),
        own_name: name,
    });
    if !asked.to_bytes().eq_ignore_ascii_case(b"null") {
        compile(kind, asked.to_bytes(), &mut code, options);
    }
    let code = Box::into_raw(code);
    Tables::with(|tables| tables.codes[kind as usize].add((*code).name, code as usize));
    Held::over(code)
}

unsafe fn compile(kind: Stage, asked: &[u8], to: &mut Code, options: &[Macro]) {
    let engine = engine();
    let file = asked.split(|&c| c == b'(').next().unwrap_or(asked);
    let (mut text, mut path) = open(file, kind.ending());
    if text.is_none() && matches!(kind, Stage::Pixel | Stage::Vertex | Stage::Geometry) {
        engine.say(format!("DX10: {} is missing. Replace with stub_default{}", String::from_utf8_lossy(&path), kind.ending()));
        (text, path) = open(b"stub_default", kind.ending());
    }
    let Some(text) = text else {
        return engine.stop([b"there is no shader " as &[u8], &path].concat());
    };
    let letter = kind.target().to_bytes()[0];
    let entry = CStr::from_ptr(xr_rs_shader_entry(letter, text.as_ptr(), text.len() as u32));
    // `main_ps_1_4` is for `ps_1_4`
    let target = entry.to_bytes().iter().position(|&c| c == b'_').map_or(kind.target(), |at| &entry[at + 1..]);
    let answer = (engine.compile)(&Job {
        name: to.name,
        text: text.as_ptr(),
        size: text.len() as u32,
        option_count: options.len() as u32,
        entry: entry.as_ptr(),
        target: target.as_ptr(),
        options: options.as_ptr(),
        code: to,
    });
    if answer < 0 {
        let reason = xr_rs_shader_reason();
        let mut why = b"Shader compilation failed, check your log file for additional information.".to_vec();
        if !reason.is_null() {
            why.extend_from_slice(b"\n\n");
            why.extend_from_slice(CStr::from_ptr(reason).to_bytes());
        }
        let why = CString::new(why).unwrap_or_default();
        (engine.quit)(why.as_ptr());
    }
}

/// `XrRsShaderHost::create`: tells the graphics card a shader that was compiled or read from the cache.
/// # Safety
/// `to` is what [`Job`] had. `target` and `file` end with a zero, and `code` has `size` bytes.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_code_create(to: *mut c_void, target: *const c_char, code: *const u8, size: u32, file: *const c_char) -> Answer {
    let engine = engine();
    let to = &mut *to.cast::<Code>();
    let letter = *target.cast::<u8>();
    if Stage::of(letter) != Some(to.kind) {
        engine.stop("a shader is of another kind than its text says");
        return FAIL;
    }
    let bytes = core::slice::from_raw_parts(code, size as usize);
    let file = CStr::from_ptr(file);
    let mut made = Made { object: null_mut(), reads: Reads::default(), base: None, place_first: false };
    let answer = create(engine.device(), letter, bytes, file, &mut made);
    // A try with another file may follow one that failed.
    let before = core::mem::replace(&mut to.object, made.object);
    if !before.is_null() {
        Any(before).Release();
    }
    to.reads = made.reads;
    to.reads_base = made.base.is_some();
    to.base = made.base.unwrap_or_default();
    to.place_first = made.place_first;
    if answer >= 0 && to.kind == Stage::Vertex && !to.object.is_null() {
        let signature = (engine.signature)(code.cast(), bytes.len());
        to.signature = if signature.is_null() { Held::NONE } else { Signature::new(signature) };
    }
    if engine.options().shows_shaders() {
        (engine.show)(letter.into(), file.as_ptr(), code.cast(), bytes.len());
    }
    answer
}

/// For the rig `oracle/constant_table`
#[cfg(not(windows))]
mod rigs {
    use super::super::constant_table::Constant;
    use crate::gpu::dx11::binding::BufferRecord;
    use super::super::shared::Seen;
    use super::*;

    /// A shader that is not compiled yet, and in no table
    #[no_mangle]
    unsafe extern "C" fn xr_rs_rig_code_new(letter: u8) -> *mut Code {
        let own_name = c"a shader".to_owned();
        let (name, kind) = (own_name.as_ptr(), Stage::of(letter).unwrap());
        let (object, signature, reads) = (null_mut(), Held::NONE, Reads::default());
        Box::into_raw(Box::new(Code { references: 1.into(), kind, name, object, signature, place_first: false, reads_base: false, base: [0; 2], reads, own_name }))
    }
}

//! The geometry of a level that does not move: `level.geom`, and `level.geomx` with vertices of position only for shadows
//! and depth. Vertices and indices go to the graphics card, their formats and the windows of trees stay in memory.
//!
//! X-Ray had this in `r4_loader.cpp` of its renderer. [`level_load`](super::level_load) has what is loaded.

use super::drawing::{Level, Levels};
use super::shader_make::Element9;
use crate::core_code::stream::{Error, Reader};
use crate::gpu::dx11::buffers::{describe, Kind};
use crate::gpu::dx11::context::{Functions, Object};
use crate::gpu::dx11::objects::{Contents, Device1};
use core::ptr::null_mut;

/// Chunks of the file, `fsL_`
const VERTICES: u32 = 9;
const INDICES: u32 = 10;
const WINDOWS: u32 = 11;
/// `MAXD3DDECLLENGTH`, without the element that ends a format
const MOST_ELEMENTS: usize = 64;

/// What is in one of the files
pub struct Geometry {
    /// Each ends with an element of its own.
    formats: Vec<Vec<Element9>>,
    /// Null where the graphics card refused
    vertices: Vec<Object>,
    indices: Vec<Object>,
    /// Trees with levels of detail keep addresses of these, which point into `_levels`.
    windows: Vec<Levels>,
    _levels: Vec<Vec<Level>>,
}

/// The file ends too early or makes no sense.
#[derive(Debug)]
struct Damaged;

impl From<Error> for Damaged {
    fn from(_: Error) -> Self {
        Damaged
    }
}

struct File<'a>(Reader<'a>);

impl<'a> File<'a> {
    /// Goes to the start of a chunk.
    fn chunk(&mut self, id: u32) -> Result<bool, Damaged> {
        match self.0.find_chunk(id) {
            None => Ok(false),
            Some(found) if !found.compressed => Ok(true),
            _ => Err(Damaged),
        }
    }
    /// So many things of so many bytes
    fn bytes(&mut self, count: u32, each: u32) -> Result<&'a [u8], Damaged> {
        let bytes = count.checked_mul(each).and_then(|n| i32::try_from(n).ok()).ok_or(Damaged)?;
        Ok(self.0.r(bytes)?)
    }
    fn list<T: Plain>(&mut self, count: u32) -> Result<Vec<T>, Damaged> {
        let bytes = self.bytes(count, size_of::<T>() as u32)?;
        // SAFETY: any bytes are a T
        Ok(bytes.chunks_exact(size_of::<T>()).map(|b| unsafe { b.as_ptr().cast::<T>().read_unaligned() }).collect())
    }
    fn number(&mut self) -> Result<u32, Damaged> {
        Ok(self.0.r_u32()?)
    }
    fn format(&mut self) -> Result<Vec<Element9>, Damaged> {
        let mut all = Vec::new();
        loop {
            let element = self.list::<Element9>(1)?[0];
            all.push(element);
            if element.is_end() {
                return Ok(all);
            }
            if all.len() > MOST_ELEMENTS {
                return Err(Damaged);
            }
        }
    }
}
/// # Safety
/// Any bytes must be one of these.
unsafe trait Plain: Copy {}
unsafe impl Plain for u32 {}
unsafe impl Plain for Element9 {}
unsafe impl Plain for Level {}

// SAFETY: buffers of Direct3D may be used and freed by any thread, and what `windows` points to is here too.
unsafe impl Send for Geometry {}

impl Geometry {
    const fn new() -> Self {
        Self { formats: Vec::new(), vertices: Vec::new(), indices: Vec::new(), windows: Vec::new(), _levels: Vec::new() }
    }
    /// What is in a buffer of vertices, and the buffer
    pub(super) fn vertices(&self, number: u32) -> Option<(&[Element9], Object)> {
        Some((self.formats.get(number as usize)?, self.vertices[number as usize]))
    }
    pub(super) fn indices(&self, number: u32) -> Option<Object> {
        self.indices.get(number as usize).copied()
    }
    /// They stay where they are.
    pub(super) fn levels(&self, number: u32) -> Option<*const Levels> {
        self.windows.get(number as usize).map(|w| w as *const _)
    }
    /// `make`: sends bytes to the graphics card
    fn read(&mut self, file: &mut File, make: impl Fn(Kind, &[u8]) -> Object, say: impl Fn(String)) -> Result<(), Damaged> {
        if !file.chunk(VERTICES)? {
            return Err(Damaged);
        }
        for _ in 0..file.number()? {
            let format = file.format()?;
            let size = Element9::size_together(&format, 0);
            let count = file.number()?;
            let bytes = file.bytes(count, size)?;
            say(format!("* [Loading VB] {count} verts, {} Kb", bytes.len() / 1024));
            self.formats.push(format);
            self.vertices.push(make(Kind::Vertices, bytes));
        }
        if !file.chunk(INDICES)? {
            return Err(Damaged);
        }
        for _ in 0..file.number()? {
            let count = file.number()?;
            let bytes = file.bytes(count, 2)?;
            say(format!("* [Loading IB] {count} indices, {} Kb", bytes.len() / 1024));
            self.indices.push(make(Kind::Indices, bytes));
        }
        if file.chunk(WINDOWS)? {
            for _ in 0..file.number()? {
                let reserved = file.list(4)?;
                let count = file.number()?;
                let levels: Vec<Level> = file.list(count)?;
                self.windows.push(Levels::new(&levels, [reserved[0], reserved[1], reserved[2], reserved[3]]));
                self._levels.push(levels);
            }
        }
        Ok(())
    }
}
impl Drop for Geometry {
    fn drop(&mut self) {
        for &buffer in self.vertices.iter().chain(&self.indices).filter(|b| !b.is_null()) {
            // SAFETY: they are made in `load`. Models count their own.
            unsafe { ((**buffer.cast::<*const Functions>()).Release)(buffer) };
        }
    }
}

impl Geometry {
    /// Reads one of the files. None if it is damaged.
    pub fn load(file: &[u8], device: Device1, say: impl Fn(String)) -> Option<Box<Self>> {
        let make = |kind, bytes: &[u8]| {
            let contents = Contents { data: bytes.as_ptr().cast(), row: 0, slice: 0 };
            let mut buffer = null_mut();
            // SAFETY: the device is there while a level is loaded, and it copies the bytes.
            unsafe { device.CreateBuffer(&describe(kind, bytes.len() as u32), &contents, &mut buffer) };
            buffer
        };
        let mut all = Box::new(Self::new());
        all.read(&mut File(Reader::new(file).ok()?), make, say).ok().map(|()| all)
    }
}

/// For rigs, which load a file of geometry without a level: `oracle/level_geometry` and `oracle/common/models.h`
#[cfg(any(not(windows), feature = "rigs"))]
mod rigs {
    use super::*;
    use core::ffi::{c_char, CStr};
    use core::ptr::null;

    /// Null if it is damaged
    #[no_mangle]
    unsafe extern "C" fn xr_rs_rig_geometry_load(file: *const u8, size: usize, device: Device1, say: unsafe extern "C" fn(*const c_char)) -> *mut Geometry {
        let say = |line: String| unsafe { say(CStr::from_bytes_with_nul(format!("{line}\0").as_bytes()).unwrap().as_ptr()) };
        Geometry::load(core::slice::from_raw_parts(file, size), device, say).map_or(null_mut(), Box::into_raw)
    }
    #[no_mangle]
    unsafe extern "C" fn xr_rs_rig_geometry_free(geometry: *mut Geometry) {
        drop((!geometry.is_null()).then(|| Box::from_raw(geometry)));
    }
    /// All of these are null if there is no such number.
    #[no_mangle]
    extern "C" fn xr_rs_rig_geometry_vertices(geometry: &Geometry, number: u32, format: &mut *const Element9) -> Object {
        let there = geometry.vertices(number);
        *format = there.map_or(null(), |(format, _)| format.as_ptr());
        there.map_or(null_mut(), |(_, buffer)| buffer)
    }
    #[no_mangle]
    extern "C" fn xr_rs_rig_geometry_indices(geometry: &Geometry, number: u32) -> Object {
        geometry.indices(number).unwrap_or(null_mut())
    }
    #[no_mangle]
    extern "C" fn xr_rs_rig_geometry_levels(geometry: &Geometry, number: u32) -> *const Levels {
        geometry.levels(number).unwrap_or(null())
    }
}

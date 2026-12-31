//! The checksums of shaders

use super::shader_source;
use crate::file_system::game::{self, GameFiles};
use crate::engine_core::say;
use crate::crash;
use core::ffi::{c_char, CStr};
use core::slice;

/// The checksum of a shader with all it includes
pub unsafe fn shader_checksum(source: *const u8, size: u32, folder: *const c_char) -> u32 {
    let source = if size == 0 { &[] } else { slice::from_raw_parts(source, size as usize) };
    let folder = if folder.is_null() { b"" } else { CStr::from_ptr(folder).to_bytes() };
    shader_source::with(|c| c.of(&mut ShaderFiles(game::files()), folder, source)).unwrap_or_else(|| {
        crash::fatal([b"Shader files in '", folder, b"' include each other without an end"].concat())
    })
}

/// The files that shaders include are kept from the call with true to that with false. Calls may lie inside each other.
pub unsafe fn keep_shader_files(keep: bool) {
    shader_source::with(|c| if keep { c.keep() } else { c.forget() });
}

/// For the rigs
///
/// # Safety
/// `data` must have `size` bytes.
#[cfg(any(not(windows), feature = "rigs"))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_core_checksum(data: *const u8, size: u32, start: u32) -> u32 {
    crate::crc::checksum(if size == 0 { &[] } else { slice::from_raw_parts(data, size as usize) }, start)
}

/// The game's shaders
struct ShaderFiles(&'static dyn GameFiles);

impl shader_source::Files for ShaderFiles {
    fn read(&mut self, folder: &[u8], name: &[u8]) -> Option<Vec<u8>> {
        let open = |name: &[u8]| self.0.open(&self.0.path_in(c"$game_shaders$", name));
        open(&[folder, name].concat()).or_else(|| open(name)).map(|file| file.to_vec())
    }

    fn is_missing(&mut self, name: &[u8]) {
        say::say([b"! Shader source CRC: can't find include '", name, b"', skipping it for cache validation"].concat());
    }
}

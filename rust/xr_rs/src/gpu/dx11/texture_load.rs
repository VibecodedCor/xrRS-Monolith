//! Makes the picture of a texture from its file. Plain `.dds` files go to Direct3D straight from the file. Cubes, deep
//! pictures, other formats and damaged files go through Microsoft's D3DX, which copies them first.
//!
//! X-Ray had this in `dx10Texture.cpp`. C++ side: `src/Layers/xrRender/xr_rs_textures.h`.

use super::context::Object;
use super::objects::{Contents, Device1, Texture2dDesc};
use crate::graphics::made_pictures::{picture_size, with_red_first};
use crate::graphics::texture_files::{smaller_layout, Layout, MOST_LEVELS};
use core::ffi::{c_char, c_void};
use core::ptr::{null, null_mut};
use core::slice;

// D3D11_USAGE_
const IMMUTABLE: u32 = 1;
const STAGING: u32 = 3;
// D3D11_BIND_SHADER_RESOURCE
const FOR_SHADERS: u32 = 8;
// D3D11_CPU_ACCESS_WRITE
const CPU_WRITES: u32 = 0x1_0000;

/// What is wanted of a file
pub struct How {
    /// How many of the largest sizes are left out
    pub skipped: u32,
    /// In memory only, see `xr_rs_card_texture_settle`
    pub is_staging: bool,
    /// One of the two for missing bumps: D3DX gets it without having been asked what it is
    pub is_flat_bump: bool,
}
/// `XrRsTextureInfo`: what D3DX says about a file
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Info {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) levels: u32,
    pub(crate) is_cube: bool,
}
/// `XrRsTextureWish`: what D3DX is to make of it. Of a cube always all.
#[repr(C)]
pub struct Wish {
    pub(crate) first: u32,
    pub(crate) of: Info,
}
/// `XrRsThroughD3dx`: what D3DX is told, and what it remembers of a file until it makes the picture
#[repr(C)]
pub struct ThroughD3dx {
    pub path: *const c_char,
    pub is_staging: bool,
    /// `D3DX11_IMAGE_INFO`
    pub info: [u32; 9],
}
pub type Look = unsafe extern "C-unwind" fn(context: *mut c_void, file: *const c_void, size: u32, to: &mut Info);
pub type Make = unsafe extern "C-unwind" fn(context: *mut c_void, file: *const c_void, size: u32, wish: &Wish) -> Object;
/// Both stop the game if D3DX can't.
pub struct D3dx {
    /// A [`ThroughD3dx`]
    pub context: *mut c_void,
    pub look: Look,
    pub make: Make,
}

/// Null if Direct3D refuses
unsafe fn make(device: Device1, file: &[u8], layout: &Layout, is_staging: bool) -> Object {
    let mut parts = [Contents { data: null(), row: 0, slice: 0 }; MOST_LEVELS];
    for (part, level) in parts.iter_mut().zip(layout.levels()) {
        *part = Contents { data: file.as_ptr().add(level.at as usize).cast(), row: level.row, slice: level.row * level.rows };
    }
    let (usage, bind, cpu_access) = if is_staging { (STAGING, 0, CPU_WRITES) } else { (IMMUTABLE, FOR_SHADERS, 0) };
    // What D3DX asks for
    let desc = Texture2dDesc {
        width: layout.width,
        height: layout.height,
        mips: layout.levels,
        slices: 1,
        format: layout.format,
        samples: [1, 0],
        usage,
        bind,
        cpu_access,
        misc: 0,
    };
    let mut picture = null_mut();
    if device.CreateTexture2D(&desc, parts.as_ptr().cast(), &mut picture) < 0 {
        return null_mut();
    }
    picture
}

/// The picture of a file, and about how much memory it takes
/// # Safety
/// `device` must be the one of the engine.
pub unsafe fn load(device: Device1, from: &[u8], how: &How, d3dx: &D3dx, memory: &mut u32) -> Object {
    let size = from.len() as u32;
    // D3DX converts pictures with blue first pixel by pixel, those with red first it copies
    let swapped = with_red_first(from);
    let data = match &swapped {
        Some(words) => slice::from_raw_parts(words.as_ptr().cast(), from.len()),
        None => from,
    };
    let mut info = Info::default();
    if !how.is_flat_bump {
        if let Some(layout) = smaller_layout(data, how.skipped as usize) {
            let picture = make(device, data, &layout, how.is_staging);
            if !picture.is_null() {
                *memory = picture_size(how.skipped as i32, layout.levels + how.skipped, size);
                return picture;
            }
        }
        (d3dx.look)(d3dx.context, from.as_ptr().cast(), size, &mut info);
    }
    let first = if info.is_cube { 0 } else { how.skipped };
    let mut wish = Wish { first, of: info };
    if first != 0 {
        let halved = first.min(info.levels.saturating_sub(1));
        wish.of.width = (info.width >> halved).max(1);
        wish.of.height = (info.height >> halved).max(1);
    }
    let picture = (d3dx.make)(d3dx.context, data.as_ptr().cast(), size, &wish);
    *memory = picture_size(first as i32, info.levels, size);
    picture
}

#[cfg(test)]
mod tests {
    #[test]
    fn layouts() {
        assert_eq!((size_of::<super::Info>(), size_of::<super::Wish>(), size_of::<super::ThroughD3dx>()), (16, 20, 48));
    }
}

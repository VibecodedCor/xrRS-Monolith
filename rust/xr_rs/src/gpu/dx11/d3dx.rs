//! Microsoft's D3DX 11: files of pictures that Direct3D does not take as they are, and pictures made into others.

use super::objects::{function, Answer, Device1, Object};
use super::texture_load::{Info, ThroughD3dx, Wish};
use crate::graphics::screenshot::Kind;
use crate::graphics::shader_compile::Blob;
use core::ffi::c_void;
use core::ptr::null_mut;

/// `D3DX11_IMAGE_LOAD_INFO`
#[repr(C)]
struct LoadInfo {
    width: u32,
    height: u32,
    depth: u32,
    first_level: u32,
    levels: u32,
    usage: u32,
    bind: u32,
    cpu_access: u32,
    others: u32,
    format: u32,
    filter: u32,
    level_filter: u32,
    of: *const [u32; 9],
}
const DEFAULT: u32 = u32::MAX; // D3DX11_DEFAULT
const AS_IN_FILE: u32 = -3_i32 as u32; // DXGI_FORMAT_FROM_FILE

extern "system" {
    fn D3DX11GetImageInfoFromMemory(data: *const c_void, size: usize, pump: Object, to: *mut [u32; 9], answer: *mut Answer) -> Answer;
    fn D3DX11CreateTextureFromMemory(device: Object, data: *const c_void, size: usize, how: *const LoadInfo, pump: Object, to: *mut Object, answer: *mut Answer) -> Answer;
    /// Makes one picture into another, of any size and format
    #[link_name = "D3DX11LoadTextureFromTexture"]
    pub fn remake(context: Object, from: Object, how: *const c_void, to: Object) -> Answer;
    /// Makes a file of a picture
    #[link_name = "D3DX11SaveTextureToMemory"]
    pub(crate) fn save(context: Object, from: Object, kind: Kind, to: *mut Blob, flags: u32) -> Answer;
    fn D3DX11FilterTexture(context: Object, picture: Object, from: u32, filter: u32) -> Answer;
}

/// The smaller sizes of a picture out of its largest one: of each four the first
/// # Safety
/// For all of these: the objects are living ones of one graphics card.
pub unsafe fn make_levels(context: Object, picture: Object) {
    const POINT: u32 = 2; // D3DX11_FILTER_POINT
    D3DX11FilterTexture(context, picture, 0, POINT);
}

/// What is in a file
/// # Safety
/// The file has so many bytes.
pub unsafe fn look(me: &mut ThroughD3dx, file: *const c_void, size: u32) -> Result<Info, Answer> {
    const CUBE: u32 = 4; // D3D11_RESOURCE_MISC_TEXTURECUBE
    let answer = D3DX11GetImageInfoFromMemory(file, size as usize, null_mut(), &mut me.info, null_mut());
    if answer < 0 {
        return Err(answer);
    }
    let [width, height, _, _, levels, others, ..] = me.info;
    Ok(Info { width, height, levels, is_cube: others & CUBE != 0 })
}
/// The picture of a file, after [`look`]. If it fails: the answer, and why the graphics card is gone if it is
/// # Safety
/// The file has so many bytes, and the device is there.
pub unsafe fn make(me: &ThroughD3dx, device: Device1, file: *const c_void, size: u32, wish: &Wish) -> Result<Object, [Answer; 2]> {
    const IMMUTABLE: u32 = 1; // D3D11_USAGE_IMMUTABLE
    const STAGING: u32 = 3;
    const FOR_SHADERS: u32 = 8; // D3D11_BIND_SHADER_RESOURCE
    const WRITES: u32 = 0x10000; // D3D11_CPU_ACCESS_WRITE
    const REASON: usize = 39; // ID3D11Device::GetDeviceRemovedReason
    let mut how = LoadInfo {
        width: DEFAULT,
        height: DEFAULT,
        depth: DEFAULT,
        first_level: DEFAULT,
        levels: DEFAULT,
        usage: IMMUTABLE,
        bind: FOR_SHADERS,
        cpu_access: 0,
        others: 0,
        format: AS_IN_FILE,
        filter: DEFAULT,
        level_filter: DEFAULT,
        of: &me.info,
    };
    if !wish.of.is_cube {
        (how.width, how.height, how.first_level, how.levels) = (wish.of.width, wish.of.height, wish.first, wish.of.levels);
    }
    if me.is_staging {
        (how.usage, how.bind, how.cpu_access) = (STAGING, 0, WRITES);
    }
    let mut texture = null_mut();
    let answer = D3DX11CreateTextureFromMemory(device.0, file, size as usize, &how, null_mut(), &mut texture, null_mut());
    if answer < 0 {
        let why: unsafe extern "system" fn(Object) -> Answer = core::mem::transmute(function(device.0, REASON));
        return Err([answer, why(device.0)]);
    }
    Ok(texture)
}

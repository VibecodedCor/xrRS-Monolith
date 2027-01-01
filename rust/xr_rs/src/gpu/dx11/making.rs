//! Small things that many parts of the engine need of any object of the graphics card, and pictures of simple forms.

use super::card::{Card, Owned};
use super::objects::{function, id, Answer, Any, Contents, Device1, Id, Object, SwapChain3, TargetView, Texture1dDesc, Texture2dDesc, Texture3dDesc};
use crate::math::Vec4;
use core::ffi::c_void;
use core::ptr::{null, null_mut};

const FOR_SHADERS: u32 = 8; // D3D11_BIND_SHADER_RESOURCE
const FOR_DRAWING: u32 = 32; // D3D11_BIND_RENDER_TARGET

/// One more needs it.
/// # Safety
/// It is a living object, as for all of these.
pub unsafe fn hold(object: Object) {
    Any(object).AddRef();
}
/// One fewer needs it. With the last one it goes.
/// # Safety
/// See [`hold`]
pub unsafe fn release(object: Object) {
    Any(object).Release();
}
/// For tools that show what the graphics card does
/// # Safety
/// See [`hold`]
pub unsafe fn tell_name(object: Object, name: &[u8]) {
    const NAME: Id = [0x429B_8C22, 0x4B0C_9188, 0xB0AC_4287, 0x00C2_85BF]; // WKPDID_D3DDebugObjectName
    const SET: usize = 5; // ID3D11DeviceChild::SetPrivateData
    let set: unsafe extern "system" fn(Object, *const Id, u32, *const c_void) -> Answer = core::mem::transmute(function(object, SET));
    set(object, &NAME, name.len() as u32, name.as_ptr().cast());
}

/// The picture that the monitor shows next
/// # Safety
/// See [`hold`]
pub unsafe fn shown_next(chain: SwapChain3) -> Option<Owned> {
    Owned::make(|to| chain.GetBuffer(0, &id::TEXTURE_2D, to))
}
/// The picture that is drawn to through this
/// # Safety
/// See [`hold`]
pub unsafe fn picture_of(target: Object) -> Owned {
    let mut picture = null_mut();
    TargetView(target).GetResource(&mut picture);
    Owned(picture)
}
/// How shaders see all of a picture
/// # Safety
/// See [`hold`]
pub unsafe fn seen(device: Device1, picture: Object) -> Option<Owned> {
    Owned::make(|to| device.CreateShaderResourceView(picture, null(), to))
}

/// A flat picture that shaders read. `mips`: how many sizes, 0 for all. `data`: of a picture with 4 bytes for each pixel and one size
/// # Safety
/// `data` has all pixels.
pub unsafe fn flat(device: Device1, [width, height]: [u32; 2], mips: u32, format: u32, data: Option<&[u32]>) -> Result<Owned, Answer> {
    let desc = Texture2dDesc { width, height, mips, slices: 1, format, samples: [1, 0], bind: FOR_SHADERS, ..Default::default() };
    let data = data.map(|pixels| Contents { data: pixels.as_ptr().cast(), row: width * 4, slice: 0 });
    let mut picture = null_mut();
    let answer = device.CreateTexture2D(&desc, data.as_ref().map_or(null(), |d| (d as *const Contents).cast()), &mut picture);
    if answer < 0 { Err(answer) } else { Ok(Owned(picture)) }
}
/// A row of pixels that shaders read, each of four numbers of half the size
/// # Safety
/// The device is there.
pub unsafe fn row_of_halves(device: Device1, pixels: &[[u16; 4]], to: *mut Object) -> Answer {
    const HALVES: u32 = 10; // DXGI_FORMAT_R16G16B16A16_FLOAT
    let desc = Texture1dDesc { width: pixels.len() as u32, mips: 1, slices: 1, format: HALVES, bind: FOR_SHADERS, ..Default::default() };
    let data = Contents { data: pixels.as_ptr().cast(), row: size_of_val(pixels) as u32, slice: 0 };
    device.CreateTexture1D(&desc, &data, to)
}

/// A picture with depth, whose slices are drawn to all at once
pub struct Deep {
    // In the order in which they go
    pub target: Owned,
    /// How shaders read it
    pub view: Owned,
    pub cells: Owned,
}
impl Deep {
    /// `format` of `DXGI_FORMAT`. It is empty. None if there is no memory for it.
    pub fn new(card: &Card, [width, height, depth]: [u32; 3], format: u32) -> Option<Self> {
        const VOLUME: u32 = 8; // D3D11_RTV_DIMENSION_TEXTURE3D
        let desc = Texture3dDesc { width, height, depth, mips: 1, format, bind: FOR_SHADERS | FOR_DRAWING, ..Default::default() };
        let device = card.device;
        // Safe: Direct3D is there, and what is made here has these forms.
        unsafe {
            let cells = Owned::make(|to| device.CreateTexture3D(&desc, null(), to))?;
            let view = seen(device, cells.0)?;
            // D3D11_RENDER_TARGET_VIEW_DESC: all slices
            let all = [format, VOLUME, 0, 0, depth];
            let target = Owned::make(|to| device.CreateRenderTargetView(cells.0, all.as_ptr().cast(), to))?;
            card.clear(target.0, &Vec4::new(0.0, 0.0, 0.0, 0.0));
            Some(Self { target, view, cells })
        }
    }
}

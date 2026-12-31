//! Objects of Direct3D 11 and DXGI: the functions of them that Rust calls, with their number in the object's table.
//!
//! `oracle/gpu` compares numbers and arguments with the C headers of mingw-w64.

#![allow(non_snake_case)]

use super::context::Object;
use super::screen_colors::{GammaCurve, GammaRange};
use crate::graphics::states::{Blend, DepthStencil, Rasterizer, Sampler};
use core::ffi::c_void;

pub type Id = [u32; 4];
/// `HRESULT`: negative if it failed
pub type Answer = i32;

/// The number comes first, then the function as in the header.
macro_rules! objects {
    ($($(#[$doc:meta])* $object:ident { $($number:literal $name:ident($($arg:ident: $kind:ty),*);)* })*) => {$(
        $(#[$doc])*
        #[repr(transparent)]
        #[derive(Clone, Copy, PartialEq, Debug)]
        pub struct $object(pub Object);

        impl $object {
            pub const NONE: Self = Self(core::ptr::null_mut());

            pub fn is_none(self) -> bool {
                self.0.is_null()
            }
            /// # Safety
            /// It must be a living object of this kind, as for all of these.
            pub unsafe fn QueryInterface(self, id: *const Id, to: *mut Object) -> Answer {
                let call: unsafe extern "system" fn(Object, *const Id, *mut Object) -> Answer = core::mem::transmute(function(self.0, 0));
                call(self.0, id, to)
            }
            /// # Safety
            /// See `QueryInterface`
            pub unsafe fn AddRef(self) -> u32 {
                let call: unsafe extern "system" fn(Object) -> u32 = core::mem::transmute(function(self.0, 1));
                call(self.0)
            }
            /// # Safety
            /// See `QueryInterface`
            pub unsafe fn Release(self) -> u32 {
                let call: unsafe extern "system" fn(Object) -> u32 = core::mem::transmute(function(self.0, 2));
                call(self.0)
            }
            $(
                /// # Safety
                /// See `QueryInterface`
                pub unsafe fn $name(self, $($arg: $kind),*) -> Answer {
                    let call: unsafe extern "system" fn(Object, $($kind),*) -> Answer = core::mem::transmute(function(self.0, $number));
                    call(self.0, $($arg),*)
                }
            )*
        }
    )*};
}

pub(crate) unsafe fn function(object: Object, number: usize) -> *const c_void {
    *(*object.cast::<*const *const c_void>()).add(number)
}

#[rustfmt::skip]
objects! {
    /// `IDXGIFactory2`
    Factory2 {
        12 EnumAdapters1(adapter: u32, to: *mut Adapter1);
        15 CreateSwapChainForHwnd(device: Object, window: Window, desc: *const ChainDesc, fullscreen: *const FullscreenDesc, output: Output, to: *mut SwapChain3);
    }
    /// `ID3DUserDefinedAnnotation`
    Annotation {
        3 BeginEvent(name: *const u16);
        4 EndEvent();
        6 GetStatus();
    }
    /// `IDXGIFactory5`
    Factory5 {
        28 CheckFeatureSupport(feature: u32, to: *mut c_void, size: u32);
    }
    /// `IDXGIAdapter1`
    Adapter1 {
        7 EnumOutputs(output: u32, to: *mut Output);
        8 GetDesc(to: *mut AdapterDesc);
    }
    /// `IDXGIAdapter3`
    Adapter3 {
        14 QueryVideoMemoryInfo(node: u32, segment: u32, to: *mut MemoryInfo);
    }
    /// `IDXGIOutput`: a monitor
    Output {
        7 GetDesc(to: *mut OutputDesc);
        8 GetDisplayModeList(format: u32, flags: u32, count: *mut u32, to: *mut Mode);
        13 GetGammaControlCapabilities(to: *mut GammaRange);
        14 SetGammaControl(curve: *const GammaCurve);
    }
    /// `IDXGISwapChain3`. Only the last two need the 3, the others are there in `IDXGISwapChain1` too.
    SwapChain3 {
        8 Present(interval: u32, flags: u32);
        9 GetBuffer(buffer: u32, id: *const Id, to: *mut Object);
        10 SetFullscreenState(fullscreen: i32, output: Output);
        13 ResizeBuffers(count: u32, width: u32, height: u32, format: u32, flags: u32);
        14 ResizeTarget(mode: *const Mode);
        15 GetContainingOutput(to: *mut Output);
        37 CheckColorSpaceSupport(space: u32, to: *mut u32);
        38 SetColorSpace1(space: u32);
    }
    /// `ID3D11Device1`
    Device1 {
        3 CreateBuffer(desc: *const BufferDesc, data: *const Contents, to: *mut Object);
        4 CreateTexture1D(desc: *const Texture1dDesc, data: *const Contents, to: *mut Object);
        5 CreateTexture2D(desc: *const Texture2dDesc, data: *const c_void, to: *mut Object);
        6 CreateTexture3D(desc: *const Texture3dDesc, data: *const Contents, to: *mut Object);
        7 CreateShaderResourceView(resource: Object, desc: *const ViewDesc, to: *mut Object);
        8 CreateUnorderedAccessView(resource: Object, desc: *const UnorderedViewDesc, to: *mut Object);
        9 CreateRenderTargetView(resource: Object, desc: *const c_void, to: *mut Object);
        10 CreateDepthStencilView(resource: Object, desc: *const c_void, to: *mut Object);
        11 CreateInputLayout(elements: *const c_void, count: u32, code: *const c_void, size: usize, to: *mut Object);
        12 CreateVertexShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        13 CreateGeometryShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        15 CreatePixelShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        16 CreateHullShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        17 CreateDomainShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        18 CreateComputeShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        20 CreateBlendState(desc: *const Blend, to: *mut Object);
        21 CreateDepthStencilState(desc: *const DepthStencil, to: *mut Object);
        22 CreateRasterizerState(desc: *const Rasterizer, to: *mut Object);
        23 CreateSamplerState(desc: *const Sampler, to: *mut Object);
        24 CreateQuery(desc: *const QueryDesc, to: *mut Object);
        27 CreateDeferredContext(flags: u32, to: *mut Object);
    }
    /// `ID3D11RasterizerState`. The answer of `GetDesc` means nothing here and below.
    RasterizerState {
        7 GetDesc(to: *mut Rasterizer);
    }
    /// `ID3D11DepthStencilState`
    DepthStencilState {
        7 GetDesc(to: *mut DepthStencil);
    }
    /// `ID3D11BlendState`
    BlendState {
        7 GetDesc(to: *mut Blend);
    }
    /// `ID3D11SamplerState`
    SamplerState {
        7 GetDesc(to: *mut Sampler);
    }
    /// `ID3D11Resource`: any picture or buffer
    Resource {
        7 GetType(to: *mut u32);
    }
    /// `ID3D11Buffer`
    Buffer {
        10 GetDesc(to: *mut BufferDesc);
    }
    /// `ID3D11Texture3D`
    Texture3d {
        10 GetDesc(to: *mut Texture3dDesc);
    }
    /// `ID3D11Texture2D`
    Texture2d {
        10 GetDesc(to: *mut Texture2dDesc);
    }
    /// `ID3D11RenderTargetView`
    TargetView {
        7 GetResource(to: *mut Object);
    }
    /// `IStream`: memory that Windows writes a file to
    Stream {
        3 Read(to: *mut c_void, size: u32, done: *mut u32);
        5 Seek(by: i64, from: u32, to: *mut u64);
    }
    /// `IWICImagingFactory`: writes files of pictures
    PictureFactory {
        8 CreateEncoder(kind: *const Id, vendor: *const Id, to: *mut Object);
    }
    /// `IWICBitmapEncoder`: a file
    PictureFile {
        3 Initialize(to: Stream, cache: u32);
        10 CreateNewFrame(to: *mut Object, options: *mut Object);
        11 Commit();
    }
    /// `IWICBitmapFrameEncode`: the picture in it
    PictureFrame {
        3 Initialize(options: Object);
        4 SetSize(width: u32, height: u32);
        6 SetPixelFormat(format: *mut Id);
        10 WritePixels(rows: u32, row: u32, size: u32, pixels: *const u8);
        12 Commit();
    }
    /// Any object, for the three functions that each of them has
    Any {}
}

/// `HWND`
pub type Window = *mut c_void;
/// `HMONITOR`
pub type Monitor = *mut c_void;

/// What the objects are called when one is asked for another
pub mod id {
    use super::Id;
    pub const FACTORY2: Id = [0x50C8_3A1C, 0x4C48_E072, 0x3036_B087, 0xD0A6_36FA];
    pub const FACTORY5: Id = [0x7632_E1F5, 0x4DCA_EE65, 0xCD84_FD87, 0x8D83_F875];
    pub const SWAP_CHAIN3: Id = [0x94D9_9BDB, 0x4AB0_F1F8, 0xA07D_36B2, 0xB1DA_0E17];
    pub const DEVICE1: Id = [0xA04B_FB29, 0x43D6_08EF, 0xBDA9_9CA4, 0x86E6_CBBD];
    pub const CONTEXT1: Id = [0xBB2C_6FAA, 0x4082_B5FB, 0x8B38_6B8E, 0xE190_FA8C];
    pub const ADAPTER3: Id = [0x6459_67A4, 0x4310_1392, 0x5380_98A7, 0xFD93_3ECE];
    pub const TEXTURE_2D: Id = [0x6F15_AAF2, 0x4E89_D208, 0x9548_B49A, 0x9C4F_D335];
    pub const ANNOTATION: Id = [0xB2DA_AD8B, 0x4DBF_03D4, 0xAB32_EB95, 0xABD0_634B];
    /// `CLSID_WICImagingFactory`, `IID_IWICImagingFactory`, `GUID_ContainerFormatPng`, `GUID_WICPixelFormat48bppRGB`
    pub const PICTURE_FACTORY_CLASS: Id = [0xCACA_F262, 0x4615_9370, 0x559F_3BA1, 0x0A4C_DA39];
    pub const PICTURE_FACTORY: Id = [0xEC5E_C8A9, 0x4314_C395, 0xD754_779C, 0x70FF_35A9];
    pub const PNG: Id = [0x1B7C_FAF4, 0x473C_713F, 0x3761_CDBB, 0xAFAE_5F42];
    pub const RGB16: Id = [0x6FDD_C324, 0x4BFE_4E03, 0x773D_85B1, 0x15C9_8D76];
}

/// `DXGI_RATIONAL`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rate {
    pub numerator: u32,
    pub denominator: u32,
}

/// `DXGI_MODE_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub rate: Rate,
    pub format: u32,
    pub scanline_order: u32,
    pub scaling: u32,
}

/// `DXGI_SWAP_CHAIN_DESC1`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct ChainDesc {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub stereo: i32,
    pub samples: [u32; 2],
    pub usage: u32,
    pub buffers: u32,
    pub scaling: u32,
    pub swap_effect: u32,
    pub alpha: u32,
    pub flags: u32,
}

/// `DXGI_SWAP_CHAIN_FULLSCREEN_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct FullscreenDesc {
    pub rate: Rate,
    pub scanline_order: u32,
    pub scaling: u32,
    pub windowed: i32,
}

/// `D3D11_QUERY_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct QueryDesc {
    pub kind: u32,
    pub misc: u32,
}

/// `DXGI_QUERY_VIDEO_MEMORY_INFO`, in bytes
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MemoryInfo {
    pub budget: u64,
    pub used: u64,
    pub available_for_reservation: u64,
    pub reserved: u64,
}

/// `DXGI_ADAPTER_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdapterDesc {
    pub description: [u16; 128],
    pub vendor: u32,
    pub device: u32,
    pub sub_system: u32,
    pub revision: u32,
    pub video_memory: usize,
    pub system_memory: usize,
    pub shared_memory: usize,
    pub luid: [u32; 2],
}

/// `DXGI_OUTPUT_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OutputDesc {
    pub name: [u16; 32],
    pub place: [i32; 4],
    pub on_desktop: i32,
    pub rotation: u32,
    pub monitor: Monitor,
}

/// `D3D11_BUFFER_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct BufferDesc {
    /// In bytes
    pub size: u32,
    pub usage: u32,
    pub bind: u32,
    pub cpu_access: u32,
    pub misc: u32,
    pub stride: u32,
}

/// `D3D11_SUBRESOURCE_DATA` and `D3D11_MAPPED_SUBRESOURCE`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Contents {
    pub data: *const c_void,
    pub row: u32,
    pub slice: u32,
}

/// `D3D11_TEXTURE1D_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Texture1dDesc {
    pub width: u32,
    pub mips: u32,
    pub slices: u32,
    pub format: u32,
    pub usage: u32,
    pub bind: u32,
    pub cpu_access: u32,
    pub misc: u32,
}

/// `D3D11_TEXTURE2D_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Texture2dDesc {
    pub width: u32,
    pub height: u32,
    pub mips: u32,
    pub slices: u32,
    pub format: u32,
    pub samples: [u32; 2],
    pub usage: u32,
    pub bind: u32,
    pub cpu_access: u32,
    pub misc: u32,
}

/// `D3D11_TEXTURE3D_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Texture3dDesc {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub mips: u32,
    pub format: u32,
    pub usage: u32,
    pub bind: u32,
    pub cpu_access: u32,
    pub misc: u32,
}

/// `D3D11_SHADER_RESOURCE_VIEW_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct ViewDesc {
    pub format: u32,
    pub dimension: u32,
    /// Which part of it. For flat pictures and cubes: the first size and how many
    pub place: [u32; 4],
}

/// `D3D11_DEPTH_STENCIL_VIEW_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct DepthViewDesc {
    pub format: u32,
    pub dimension: u32,
    pub flags: u32,
    pub place: [u32; 3],
}

/// `D3D11_UNORDERED_ACCESS_VIEW_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct UnorderedViewDesc {
    pub format: u32,
    pub dimension: u32,
    /// Which part of it. For flat pictures: the size
    pub place: [u32; 3],
}

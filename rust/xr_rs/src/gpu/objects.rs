//! Objects of Windows for the screen and for files of pictures: DXGI and WIC. Every version of Direct3D has the same ones.
//! The functions of them that Rust calls, with their number in the object's table.
//!
//! `oracle/gpu` compares numbers and arguments with the C headers of mingw-w64.

#![allow(non_snake_case)]

use core::ffi::c_void;

/// Some object of the graphics card, or null
pub type Object = *mut c_void;
pub type Id = [u32; 4];
/// `HRESULT`: negative if it failed
pub type Answer = i32;

/// The number comes first, then the function as in the header. Before all of them: who may call the functions
macro_rules! objects {
    ($vis:vis, $($(#[$doc:meta])* $object:ident { $($number:literal $name:ident($($arg:ident: $kind:ty),*);)* })*) => {$(
        $(#[$doc])*
        #[repr(transparent)]
        #[derive(Clone, Copy, PartialEq, Debug)]
        pub struct $object(pub Object);

        // Not every kind needs all of those that each has.
        #[allow(dead_code)]
        impl $object {
            pub const NONE: Self = Self(core::ptr::null_mut());

            pub fn is_none(self) -> bool {
                self.0.is_null()
            }
            /// # Safety
            /// It must be a living object of this kind, as for all of these.
            pub(in crate::gpu) unsafe fn QueryInterface(self, id: *const Id, to: *mut Object) -> Answer {
                let call: unsafe extern "system" fn(Object, *const Id, *mut Object) -> Answer = core::mem::transmute(function(self.0, 0));
                call(self.0, id, to)
            }
            /// # Safety
            /// See `QueryInterface`
            pub(in crate::gpu) unsafe fn AddRef(self) -> u32 {
                let call: unsafe extern "system" fn(Object) -> u32 = core::mem::transmute(function(self.0, 1));
                call(self.0)
            }
            /// # Safety
            /// See `QueryInterface`
            pub(in crate::gpu) unsafe fn Release(self) -> u32 {
                let call: unsafe extern "system" fn(Object) -> u32 = core::mem::transmute(function(self.0, 2));
                call(self.0)
            }
            $(
                /// # Safety
                /// See `QueryInterface`
                $vis unsafe fn $name(self, $($arg: $kind),*) -> Answer {
                    let call: unsafe extern "system" fn(Object, $($kind),*) -> Answer = core::mem::transmute(function(self.0, $number));
                    call(self.0, $($arg),*)
                }
            )*
        }
    )*};
}

pub(in crate::gpu) use objects;

pub(in crate::gpu) unsafe fn function(object: Object, number: usize) -> *const c_void {
    *(*object.cast::<*const *const c_void>()).add(number)
}

#[rustfmt::skip]
objects! {
    pub(in crate::gpu),
    /// `IDXGIFactory2`
    Factory2 {
        12 EnumAdapters1(adapter: u32, to: *mut Adapter1);
        15 CreateSwapChainForHwnd(device: Object, window: Window, desc: *const ChainDesc, fullscreen: *const FullscreenDesc, output: Output, to: *mut SwapChain3);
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
    /// Any object, for the three functions that each of them has
    Any {}
}
#[rustfmt::skip]
objects! {
    pub(crate),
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
}

impl Adapter1 {
    /// # Safety
    /// For both of these: it is a living one.
    pub(crate) unsafe fn about(self) -> Option<AdapterDesc> {
        // SAFETY: only numbers
        let mut desc = core::mem::zeroed();
        (self.GetDesc(&mut desc) >= 0).then_some(desc)
    }
    /// The memory of the graphics card itself
    pub(crate) unsafe fn memory(self) -> Option<MemoryInfo> {
        let mut newer = core::ptr::null_mut();
        if self.QueryInterface(&id::ADAPTER3, &mut newer) < 0 {
            return None;
        }
        let mut info = MemoryInfo::default();
        let answer = Adapter3(newer).QueryVideoMemoryInfo(0, 0, &mut info);
        Adapter3(newer).Release();
        (answer >= 0).then_some(info)
    }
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
    pub const ADAPTER3: Id = [0x6459_67A4, 0x4310_1392, 0x5380_98A7, 0xFD93_3ECE];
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

/// `DXGI_GAMMA_CONTROL_CAPABILITIES`
#[repr(C)]
pub struct GammaRange {
    pub scale_and_offset: i32,
    pub high: f32,
    pub low: f32,
    pub count: u32,
    pub points: [f32; 1025],
}
/// `DXGI_GAMMA_CONTROL`: red, green and blue
#[repr(C)]
pub struct GammaCurve {
    pub scale: [f32; 3],
    pub offset: [f32; 3],
    pub curve: [[f32; 3]; 1025],
}

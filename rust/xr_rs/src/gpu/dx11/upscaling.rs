//! The parts of Streamline and FidelityFX that are made for Direct3D 11.

#[cfg(windows)]
use crate::graphics::upscaler::{FsrBackend, FsrKind};
#[cfg(windows)]
use core::ffi::c_void;

/// `sl::RenderAPI`
pub const STREAMLINE: u32 = 0;

#[cfg(windows)]
extern "C" {
    #[link_name = "ffxGetScratchMemorySizeDX11"]
    pub fn fsr_memory_size(contexts: usize) -> usize;
    #[link_name = "ffxGetDeviceDX11"]
    pub fn fsr_device(device: *mut c_void) -> *mut c_void;
    #[link_name = "ffxGetInterfaceDX11"]
    pub fn fsr_backend(to: *mut FsrBackend, device: *mut c_void, memory: *mut c_void, size: usize, contexts: u32) -> i32;
    #[link_name = "GetFfxResourceDescriptionDX11"]
    pub fn fsr_describe(resource: *mut c_void) -> FsrKind;
}

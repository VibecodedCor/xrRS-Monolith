//! Streamline and FidelityFX are not started with Direct3D 12 yet.

use crate::graphics::upscaler::{FsrBackend, FsrKind};
use core::ffi::c_void;

/// `sl::RenderAPI`
pub const STREAMLINE: u32 = 1;

/// # Safety
/// None needed, as for all of these.
pub unsafe extern "C" fn fsr_memory_size(_contexts: usize) -> usize {
    0
}
/// # Safety
/// See [`fsr_memory_size`]
pub unsafe extern "C" fn fsr_device(device: *mut c_void) -> *mut c_void {
    device
}
/// # Safety
/// See [`fsr_memory_size`]
pub unsafe extern "C" fn fsr_backend(_to: *mut FsrBackend, _device: *mut c_void, _memory: *mut c_void, _size: usize, _contexts: u32) -> i32 {
    -1
}
/// # Safety
/// Nobody calls it, for nothing was started.
pub unsafe extern "C" fn fsr_describe(_resource: *mut c_void) -> FsrKind {
    unreachable!("FidelityFX was not started")
}

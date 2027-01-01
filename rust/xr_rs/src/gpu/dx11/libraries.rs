//! The functions of Windows that make the device and its factory.

use super::objects::{Answer, Any, Id, Object};
use crate::crash;
use crate::windows_api::{GetProcAddress, LoadLibraryA};
use core::ffi::{c_void, CStr};
use core::mem::transmute;
use core::ptr::null_mut;
use std::sync::OnceLock;

/// A function that makes the device or its factory. Streamline has both under the same names, and the game takes them from there, for DLSS
/// only works with objects that Streamline knows. The system's own library is asked where Streamline does not have the name.
unsafe fn of_library(library: &CStr, name: &CStr) -> *mut c_void {
    for library in [c"sl.interposer.dll", library] {
        let module = LoadLibraryA(library.as_ptr().cast());
        let found = if module.is_null() { null_mut() } else { GetProcAddress(module, name.as_ptr().cast()) };
        if !found.is_null() {
            return found;
        }
    }
    crash::fatal([b"This computer has no ", name.to_bytes(), b" in ", library.to_bytes()].concat());
}
/// # Safety
/// As Microsoft says
pub unsafe extern "system" fn create_factory(flags: u32, id: *const Id, to: *mut Object) -> Answer {
    type Create = unsafe extern "system" fn(u32, *const Id, *mut Object) -> Answer;
    static IT: OnceLock<Create> = OnceLock::new();
    IT.get_or_init(|| transmute::<*mut c_void, Create>(of_library(c"dxgi.dll", c"CreateDXGIFactory2")))(flags, id, to)
}
/// # Safety
/// As Microsoft says
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn create_device(
    adapter: Object, kind: u32, software: *mut c_void, flags: u32, levels: *const u32, count: u32, version: u32, device: *mut Any, level: *mut u32, context: *mut Any,
) -> Answer {
    type Create = unsafe extern "system" fn(Object, u32, *mut c_void, u32, *const u32, u32, u32, *mut Any, *mut u32, *mut Any) -> Answer;
    static IT: OnceLock<Create> = OnceLock::new();
    let create = IT.get_or_init(|| transmute::<*mut c_void, Create>(of_library(c"d3d11.dll", c"D3D11CreateDevice")));
    create(adapter, kind, software, flags, levels, count, version, device, level, context)
}

//! `-xr_rs_gpu_check` compares the calls of Direct3D 11. There is nothing like that here; Microsoft's own checks come with `--dxgi-dbg`.

use super::objects::Object;
use core::ffi::{c_char, c_void};

/// # Safety
/// None needed, as for all of these.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_gpu_watch(real: Object) -> Object {
    real
}
#[no_mangle]
pub extern "C" fn xr_rs_gpu_forget(_frame: bool) {}
/// # Safety
/// `line` takes a text.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_gpu_report(line: unsafe extern "C" fn(*mut c_void, *const c_char), to: *mut c_void) {
    line(to, c"* xr_rs: -xr_rs_gpu_check is only for DirectX 11".as_ptr());
}

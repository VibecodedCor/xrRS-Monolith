//! What opens the graphics card, and the factory for the window's pictures.

use super::objects::{Answer, Any, Id, Object};
use super::thing::{self, Body};
use windows::core::{IUnknown, Interface};

windows::core::link!("dxgi.dll" "system" fn CreateDXGIFactory2(flags: u32, id: *const Id, to: *mut Object) -> Answer);

/// # Safety
/// As Microsoft says
pub unsafe extern "system" fn create_factory(flags: u32, id: *const Id, to: *mut Object) -> Answer {
    CreateDXGIFactory2(flags, id, to)
}
/// # Safety
/// `adapter` is one of Windows', or null.
pub unsafe extern "system" fn create_device(adapter: Object, checks: bool, to: *mut Any) -> Answer {
    match super::gpu::open(IUnknown::from_raw_borrowed(&adapter), checks) {
        Ok(_) => {
            *to = Any(thing::new(Body::Card));
            0
        }
        Err(e) => e.code().0,
    }
}

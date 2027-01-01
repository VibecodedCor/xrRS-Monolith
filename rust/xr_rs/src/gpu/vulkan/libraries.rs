//! What opens the graphics card, and the factory of DXGI that knows cards and monitors.

use super::objects::{Adapter1, Answer, Any, Id, Object};
use super::thing::{self, Body};

windows::core::link!("dxgi.dll" "system" fn CreateDXGIFactory2(flags: u32, id: *const Id, to: *mut Object) -> Answer);

/// # Safety
/// As Microsoft says
pub unsafe extern "system" fn create_factory(flags: u32, id: *const Id, to: *mut Object) -> Answer {
    CreateDXGIFactory2(flags, id, to)
}
/// # Safety
/// `adapter` is one of Windows', or null.
pub unsafe extern "system" fn create_device(adapter: Object, checks: bool, to: *mut Any) -> Answer {
    let about = if adapter.is_null() { None } else { Adapter1(adapter).about() };
    match super::gpu::open(about.as_ref(), checks) {
        Ok(_) => {
            *to = Any(thing::new(Body::Card));
            0
        }
        Err(why) => {
            super::events::say(&format!("! Vulkan: {why}"));
            0x8000_4005_u32 as i32 // E_FAIL
        }
    }
}

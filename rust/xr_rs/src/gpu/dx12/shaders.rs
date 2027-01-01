//! Shaders of their machine code, and how vertices lie in memory for them.

use super::code::Code;
use super::objects::{Answer, Device1, Object};
use super::thing::{self, Body, Element};
use core::ffi::{c_char, c_void, CStr};

/// As with Direct3D 11.0, which the shaders were made for. `needs`: what the compiler says that it needs
pub fn has_places_for(needs: u64) -> bool {
    const MANY_TO_WRITE_TO: u64 = 8; // D3D_SHADER_REQUIRES_64_UAVS
    needs & MANY_TO_WRITE_TO == 0
}
/// Whether the graphics card takes it is only known when a pipeline is made of it.
/// # Safety
/// The code is what the compiler made.
pub unsafe fn make(_device: Device1, _kind: u8, code: &[u8], to: &mut Object) -> Answer {
    *to = thing::new(Body::Code(Code::new(code)));
    0
}

/// `D3D11_INPUT_ELEMENT_DESC`, which is that of Direct3D 12 too
#[repr(C)]
struct Given {
    name: *const c_char,
    number: u32,
    format: u32,
    slot: u32,
    offset: u32,
    per_instance: u32,
    step: u32,
}
/// # Safety
/// `elements` has `count` of them.
pub unsafe fn layout(elements: *const c_void, count: u32) -> Object {
    let all = core::slice::from_raw_parts(elements.cast::<Given>(), count as usize);
    let all = all.iter().map(|e| Element {
        name: CStr::from_ptr(e.name).to_owned(),
        number: e.number,
        format: e.format,
        slot: e.slot,
        offset: e.offset,
        per_instance: e.per_instance != 0,
        step: e.step,
    });
    thing::new(Body::Layout(all.collect()))
}

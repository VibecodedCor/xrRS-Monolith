//! The game calls these only from inside the library, so their C interface is here.
#![allow(clippy::missing_safety_doc)]

pub use xr_rs; // keeps the C interface of xr_rs in this library
use std::ffi::c_void;
use xr_rs::cdb::Tri;
use xr_rs::math::Vec3;
use xr_rs::physics::tri_collider::{self, box_may_touch, box_touches, Body, Contact, Host, Level, Memory};

#[no_mangle]
pub unsafe extern "C" fn leaf_box_may_touch(center: *const Vec3, half: *const Vec3, corners: *const [Vec3; 3]) -> bool {
    box_may_touch(*center, *half, &*corners)
}

#[no_mangle]
pub unsafe extern "C" fn leaf_box_touches(center: *const Vec3, half: *const Vec3, corners: *const [Vec3; 3]) -> bool {
    box_touches(*center, *half, &*corners)
}

/// `Calls` in `side_rust.cpp`
#[repr(C)]
pub struct Calls {
    nearby: unsafe extern "C" fn(*mut c_void, look_up: *const Vec3, ids: *mut *const i32, marks: *mut *mut u8) -> usize,
    passable: unsafe extern "C" fn(*mut c_void, u32) -> bool,
    contact: unsafe extern "C" fn(*mut c_void, *const Tri, *mut Contact),
    ctx: *mut c_void,
}

impl Host for Calls {
    unsafe fn nearby(&self, look_up: Option<Vec3>) -> (*const [i32], *mut u8) {
        let (mut ids, mut marks) = (std::ptr::null(), std::ptr::null_mut());
        let look_up = look_up.as_ref().map_or(std::ptr::null(), |half| half as *const Vec3);
        let count = (self.nearby)(self.ctx, look_up, &mut ids, &mut marks);
        (if count == 0 { &[] } else { std::slice::from_raw_parts(ids, count) }, marks)
    }
    unsafe fn passable(&self, material: u32) -> bool {
        (self.passable)(self.ctx, material)
    }
    unsafe fn contact(&self, tri: *const Tri, contact: *mut Contact) {
        (self.contact)(self.ctx, tri, contact)
    }
}

#[no_mangle]
pub unsafe extern "C" fn leaf_collide(
    calls: &Calls,
    body: &Body,
    memory: &Memory,
    level: &Level,
    look_up_scale: f32,
    flags: i32,
    contact: *mut Contact,
    skip: i32,
) -> i32 {
    tri_collider::collide(calls, body, *memory, *level, look_up_scale, flags, contact, skip)
}

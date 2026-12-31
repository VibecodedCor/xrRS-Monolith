//! The game calls these only from inside the library, so their C interface is here.
#![allow(clippy::missing_safety_doc)]

pub use xr_rs; // keeps the C interface of xr_rs in this library
use xr_rs::physics::cylinder::{self, Solid};
use xr_rs::physics::tri_collider::Contact;

#[no_mangle]
pub unsafe extern "C" fn leaf_cylinder_collide(with: u32, a: &Solid, b: &Solid, contact: *mut Contact, skip: i32) -> i32 {
    cylinder::collide(with, a, b, contact, skip)
}

#[no_mangle]
pub unsafe extern "C" fn leaf_cylinder_bounds(cylinder: &Solid, aabb: &mut [f32; 6]) {
    *aabb = cylinder::bounds(*cylinder.pos, &*cylinder.rot.cast(), cylinder.size[0], cylinder.size[1]);
}

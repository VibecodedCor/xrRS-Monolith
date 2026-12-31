//! What C++ calls for a lamp, declared in `src/xrEngine/xr_rs_lamp.h`.
//!
//! Safety, for all of these: the lamp comes from `xr_rs_lamp_new` and is not freed yet.
#![allow(clippy::missing_safety_doc)]

use super::*;
use crate::graphics::passes;

/// Lamps that nobody has any more. They are freed between two pictures.
static LEFT: Mutex<Vec<Address>> = Mutex::new(Vec::new());
#[derive(PartialEq)]
struct Address(*mut Lamp);
// SAFETY: only the thread that draws frees them.
unsafe impl Send for Address {}

/// `scene` is only kept.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_new(owner: Handle, scene: *mut Scene, host: &'static Host) -> *mut Lamp {
    HOST.store((host as *const Host).cast_mut(), Ordering::Relaxed);
    Box::into_raw(Box::new(Lamp::new(owner, scene, Renderer::game().make_question())))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_free(l: *mut Lamp) {
    lock(&LEFT).retain(|left| left.0 != l);
    passes::forget_lamp(l);
    Lamp::drop_sides(l);
    Lamp::activate(l, false);
    Renderer::release_question((*l).seen.question);
    drop(Box::from_raw(l));
}
/// `destroy(true)`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_leave(l: *mut Lamp) {
    Lamp::activate(l, false);
    let mut left = lock(&LEFT);
    if !left.contains(&Address(l)) {
        left.push(Address(l));
    }
}
/// Frees those that were left.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamps_free_left() {
    let left = core::mem::take(&mut *lock(&LEFT));
    for lamp in left {
        (super::host().free)((*lamp.0).owner);
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_activate(l: *mut Lamp, on: bool) {
    Lamp::activate(l, on);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_shadow(l: *mut Lamp, on: bool) {
    Lamp::give_shadow(l, on);
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_lamp_beam(l: *mut Lamp, on: bool) {
    (*l).give_beam(on);
}
/// The game's number does not count.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_lamp_beam_strength(l: *mut Lamp) {
    (*l).beam_strength = ps_ssfx_volumetric.get()[1];
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_move(l: *mut Lamp, to: &Vec3, eps: f32) {
    Lamp::move_to(l, *to, eps);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_turn(l: *mut Lamp, direction: &Vec3, right: &Vec3, eps: f32) {
    Lamp::turn(l, *direction, *right, eps);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_range(l: *mut Lamp, range: f32) {
    Lamp::reach(l, range);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_picture(l: *mut Lamp, picture: *const core::ffi::c_char) {
    (*l).throw(picture);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamp_cone(l: *mut Lamp, cone: f32) {
    Lamp::open(l, cone);
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_lamp_hands(l: *mut Lamp, on: bool) {
    Lamp::take(l, on);
}

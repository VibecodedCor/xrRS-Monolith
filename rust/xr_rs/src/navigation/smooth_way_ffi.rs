//! The C interface of [`super::smooth_way`], declared for C++ in `src/xrGame/xr_rs_smooth_way.h`.
//!
//! # Safety
//! Each function wants a way that [`xr_rs_way_new`] made, and what it writes to must be writable.

use super::detail_path::Velocity;
use super::ffi::{list, with, CLevel};
use super::smooth_way::{SmoothWay, Wish};
use crate::math::Vec3;

#[no_mangle]
pub extern "C" fn xr_rs_way_new() -> *mut SmoothWay {
    Box::into_raw(Box::new(SmoothWay::new()))
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_way_free(way: *mut SmoothWay) {
    drop(Box::from_raw(way));
}

#[no_mangle]
pub extern "C" fn xr_rs_way_go_straight(way: &SmoothWay, from: &Vec3, to: &Vec3) {
    way.go_straight(*from, *to);
}

#[no_mangle]
pub extern "C" fn xr_rs_way_learn(way: &SmoothWay, id: u32, linear: f32, angular: f32, real_angular: f32) {
    way.learn(Velocity { id, linear, angular, real_angular });
}

#[no_mangle]
pub extern "C" fn xr_rs_way_wish(way: &SmoothWay, what: Wish, value: u32) {
    way.wish(what, value);
}

#[no_mangle]
pub extern "C" fn xr_rs_way_go_to(way: &SmoothWay, place: &Vec3) {
    way.go_to(*place);
}

#[no_mangle]
pub extern "C" fn xr_rs_way_look_there(way: &SmoothWay, direction: &Vec3) {
    way.look_there(*direction);
}

/// For the rig in oracle/navigation
#[no_mangle]
pub unsafe extern "C" fn xr_rs_way_build(way: &SmoothWay, level: *const CLevel, level_way: *const u32, count: u32, now: u32) {
    with(level, |graph| way.build(graph, list(level_way, count), now));
}

#[no_mangle]
pub extern "C" fn xr_rs_way_is_over_at(way: &SmoothWay, really: bool, at: u32) -> bool {
    way.is_over_at(really, at)
}

/// Returns whether it goes on at all. If not, `direction` stays as it is.
#[no_mangle]
pub extern "C" fn xr_rs_way_direction(way: &SmoothWay, direction: &mut Vec3) -> bool {
    way.direction().map(|found| *direction = found).is_some()
}

#[no_mangle]
pub extern "C" fn xr_rs_way_passes(way: &SmoothWay) {
    way.passes();
}

#[no_mangle]
pub extern "C" fn xr_rs_way_rest(way: &SmoothWay) -> f32 {
    way.rest()
}

/// Returns whether it goes on at all. If not, `place` and `cell` stay as they are.
#[no_mangle]
pub extern "C" fn xr_rs_way_place_after(way: &SmoothWay, distance: f32, place: &mut Vec3, cell: &mut u32) -> bool {
    way.place_after(distance).map(|point| (*place, *cell) = (point.position, point.vertex_id)).is_some()
}

//! C interface, for `src/xrServerEntities/xr_rs_luabind.h`.
//! An error in Lua may jump out of any of these.
#![allow(clippy::missing_safety_doc)]

use super::call::call_script;
use super::class::{Class, Destructor};
use super::object::{select, Object, CONSTANT};
use super::registry::{self, TypeInfo};
use super::weak::Weak;
use crate::scripts::lua::State;
use core::ffi::{c_char, c_int, c_void, CStr};

/// Calls a function of a script that is on the stack, below so many arguments. An error in it ends the game.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_call(l: *mut State, given: c_int, answers: c_int) {
    call_script(l, given, answers)
}

/// The class of a type, null if scripts do not know it
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_class_of(l: *mut State, info: TypeInfo) -> *mut Class {
    registry::class_of(l, info)
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_push(l: *mut State, at: *mut c_void, class: &Class, flags: c_int, destructor: Option<Destructor>) {
    Object::push(l, at, class, flags, destructor)
}

/// For a value of `size` bytes, which has to be written where this points
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_push_value(l: *mut State, class: &Class, size: usize) -> *mut c_void {
    Object::push_value(l, class, size)
}

/// Where the part of the object is that has this type. The object itself if it has none.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_cast(object: &Object, wanted: TypeInfo) -> *mut c_void {
    object.at.wrapping_byte_offset((*object.class).cast(wanted).map_or(0, |(_, offset)| offset))
}

/// Which objects fit
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Constness {
    NoConstant,
    Any,
    /// A function that promises not to change an object comes second for one that may be changed.
    RatherConstant,
}

/// How far the object at `index` is from what a function wants, below zero if it cannot be that. With
/// `RatherConstant` everything fits that may be changed, whatever its class is: luabind counted one step for that on
/// top of the -1 for a wrong class, and scripts rely on which function they get.
pub unsafe fn xr_rs_bind_fits(l: *mut State, index: c_int, wanted: TypeInfo, constness: Constness) -> c_int {
    let object = registry::of(l).object_at(l, index);
    if object.is_null() {
        return -1;
    }
    let is_constant = (*object).flags & CONSTANT != 0;
    if is_constant && constness == Constness::NoConstant {
        return -1;
    }
    let more = constness == Constness::RatherConstant && !is_constant;
    (*(*object).class).cast(wanted).map_or(-1, |(steps, _)| steps) + more as c_int
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_select(l: *mut State, name: *const c_char) {
    select(l, CStr::from_ptr(name))
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_weak_share(weak: &mut Weak) {
    weak.share()
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_weak_release(weak: *mut Weak) {
    Weak::release(weak)
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bind_weak_get(weak: &Weak, l: *mut State) {
    weak.get(l)
}

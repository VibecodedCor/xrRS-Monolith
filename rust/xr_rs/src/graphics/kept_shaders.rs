//! Shaders and textures for the engine and the game, which only keep them (`ui_shader`, `WallMarkArray`).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::painter::{self, ShaderRef};
use super::shaders::Shader;
use crate::cpp_list::List;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use core::slice::from_raw_parts;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Those that stay until the renderer goes, by the names of their picture and themselves
static KEPT: Mutex<Option<HashMap<[Vec<u8>; 2], ShaderRef>>> = Mutex::new(None);
fn kept() -> MutexGuard<'static, Option<HashMap<[Vec<u8>; 2], ShaderRef>>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

fn address(shader: Option<ShaderRef>) -> *mut Shader {
    shader.map_or(null_mut(), ShaderRef::into_address)
}

// ---- C interface, declared in src/Include/xrRender/UIShader.h ----
//
// What they return is counted for the caller: xr_rs_painter_drop_shader

/// `picture` may be null. `stays`: the same names give the same shader.
/// # Safety
/// Texts
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ui_shader(name: *const c_char, picture: *const c_char, stays: bool) -> *mut Shader {
    let name = CStr::from_ptr(name);
    let picture = (!picture.is_null()).then(|| CStr::from_ptr(picture));
    let make = || ShaderRef::make_with(name, picture);
    if !stays {
        return address(make());
    }
    let key = [picture.unwrap_or_default().to_bytes().to_vec(), name.to_bytes().to_vec()];
    if let Some(there) = kept().as_ref().and_then(|all| all.get(&key)) {
        return address(Some(there.clone()));
    }
    let made = make();
    if let Some(made) = &made {
        kept().get_or_insert_default().insert(key, made.clone());
    }
    address(made)
}
/// The device goes.
/// # Safety
/// Nothing is drawn now.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ui_shaders_forget() {
    let gone = kept().take();
    drop(gone);
}
/// For marks on walls: blood may have a shader of its own.
/// # Safety
/// A text
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_mark_shader(picture: *const c_char) -> *mut Shader {
    let picture = CStr::from_ptr(picture);
    let is_blood = picture.to_bytes().windows(9).any(|w| w == b"wm_blood_");
    let name = if is_blood && painter::wants_blood() { c"effects\\wallmark_blood" } else { c"effects\\wallmark" };
    address(ShaderRef::make(name, picture))
}
/// One of these marks. Null if there is none
/// # Safety
/// There are so many, all living or null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_mark_any(marks: *const *mut Shader, count: u32) -> *mut Shader {
    if count == 0 {
        return null_mut();
    }
    let which = painter::random().rand_i_range(0, count as i32);
    address(ShaderRef::hold(from_raw_parts(marks, count as usize)[which as usize]))
}

/// `WallMarkArray`: marks of one kind, each counted for it
pub type Marks = List<*mut Shader>;

/// C++ packs its classes, so a list may lie at any address.
unsafe fn change(list: *mut Marks, change: impl FnOnce(&mut Marks)) {
    let mut all = list.read_unaligned();
    change(&mut all);
    list.write_unaligned(all);
}
/// # Safety
/// A list that Rust fills, here and below, and a text
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_marks_add(list: *mut Marks, picture: *const c_char) {
    let new = xr_rs_mark_shader(picture);
    change(list, |all| all.push(new));
}
/// It is empty then.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_marks_free(list: *mut Marks) {
    change(list, |all| {
        for &mark in all.iter().filter(|mark| !mark.is_null()) {
            painter::xr_rs_painter_drop_shader(mark);
        }
        all.free();
    });
}

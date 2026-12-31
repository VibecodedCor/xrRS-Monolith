//! The C interface, declared in `src/Include/xrRender/RenderVisual.h`, and for rigs in the last `xr_rs_model.h`.
//!
//! Safety, for all of these: the models are living ones, and names end with a zero or are null. Nobody else changes the
//! model meanwhile. Shaders are only changed by those that may make some.

use super::*;

/// Before the first model is made. The engine has to stay.
#[no_mangle]
pub extern "C" fn xr_rs_models_engine(engine: &'static real::Engine) {
    HOST.store(Box::into_raw(Box::new(real::host(engine))), Relaxed);
}
/// Another host, which writes down what models ask for. For comparisons outside the game (`rust/xr_rs/oracle`)
#[no_mangle]
pub extern "C" fn xr_rs_models_begin(host: &'static Host) {
    HOST.store((host as *const Host).cast_mut(), Relaxed);
}
/// For the constructor: an empty one
///
/// # Safety
/// `v` is the memory of a C++ object with its table of functions, and nothing else in it yet.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_model_begin(v: *mut Visual) {
    Visual::begin(v);
}
/// For the destructor. Its parts go too, unless they belong to the level.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_model_end(v: &mut Visual) {
    v.end();
}
/// 0: the name of the model, 1 and 2: its shader and texture, 3 and 4: those of the file. Null if there is none.
#[no_mangle]
pub extern "C" fn xr_rs_model_text(v: &Visual, which: u32) -> *const c_char {
    let (own, shared) = (v.own.as_deref(), v.shared.as_deref());
    let name = match which {
        0 => shared.map(|s| &s.name),
        1 => own.map(|o| &o.shader),
        2 => own.map(|o| &o.texture),
        3 => shared.map(|s| &s.shader),
        _ => shared.map(|s| &s.texture),
    };
    name.map_or(null(), text)
}
/// A name that is null or empty stays as it is.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_model_set_shader(v: &mut Visual, shader: *const c_char, texture: *const c_char) {
    v.change_shader(given(shader), given(texture));
}
/// Those of the file again
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_model_reset_shader(v: &mut Visual) {
    v.reset_shader();
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_model_set_hud(v: &mut Visual, on: bool) {
    v.set_hud(on);
}
/// As hot, with all its parts, or as glowing, without them
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_model_mark(v: &Visual, is_glowing: bool, on: bool) {
    v.mark(is_glowing.into(), on, !is_glowing);
}
/// Its parts that are drawn too
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_model_ignore_optimization(v: &mut Visual, on: bool) {
    v.ignore_optimization(on);
}

// ---- the level

/// Reads its models.
///
/// # Safety
/// See the note above, and `data` has `size` bytes. The shaders and the geometry of the level are there.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_level_models_load(data: *const u8, size: u32) {
    load::load_level(if size == 0 { &[] } else { core::slice::from_raw_parts(data, size as usize) });
}
#[no_mangle]
pub extern "C" fn xr_rs_level_model(number: u32) -> *mut Visual {
    load::of_level(number)
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// # Safety
/// Nobody draws them any more.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_level_models_unload() {
    load::unload_level();
}

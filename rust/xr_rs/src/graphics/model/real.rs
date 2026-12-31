//! What models get from the rest of the renderer in the game: shaders, geometry, buffers and files. The few things that only C++ can
//! do are in [`Engine`].

use super::*;
use crate::file_system::game;
use crate::graphics::backend::Renderer;
use crate::graphics::engine::{engine, for_model};
use crate::graphics::geometry::{from_old, xr_rs_geometry_drop, xr_rs_geometry_get};
use crate::graphics::level_load::{xr_rs_drawn_level_geometry, xr_rs_drawn_level_shader};
use crate::graphics::library::{xr_rs_shader_get, xr_rs_shader_pin};
use crate::graphics::shaders::xr_rs_shader_drop;
use crate::math::random::Shared as Random;
use std::sync::atomic::{AtomicBool, AtomicU32};

/// `XrRsModelEngine`: what only C++ can do
#[repr(C)]
pub struct Engine {
    /// A new object of `dxRender_Visual`. It calls [`Visual::begin`].
    pub(crate) make: unsafe extern "C-unwind" fn() -> *mut Visual,
    /// Deletes one. It calls [`Visual::end`].
    pub(crate) remove: unsafe extern "C-unwind" fn(v: *mut Visual),
    /// The game gets to know one that was read from its file.
    pub(crate) know: unsafe extern "C-unwind" fn(v: *mut Visual),
    pub(crate) settings: unsafe extern "C-unwind" fn(text: *const u8, size: u32) -> *mut c_void,
    pub(crate) drop_settings: unsafe extern "C" fn(settings: *mut c_void),
    pub(crate) new_lock: unsafe extern "C" fn() -> *mut c_void,
    pub(crate) drop_lock: unsafe extern "C" fn(lock: *mut c_void),
    pub(crate) enter: unsafe extern "C" fn(lock: *mut c_void),
    pub(crate) leave: unsafe extern "C" fn(lock: *mut c_void),
    pub(crate) instead: unsafe extern "C-unwind" fn(callback: *mut c_void, seconds: f32, plays: *mut Plays) -> bool,
    pub(crate) ended: unsafe extern "C-unwind" fn(callback: *mut c_void, blend: *mut Blend),
    pub(crate) hands: unsafe extern "C" fn() -> Hands,
    pub(crate) random: *const Random,
    /// `Device.dwTimeGlobal` and `Device.dwFrame`
    pub(crate) time: *const AtomicU32,
    pub(crate) frame: *const AtomicU32,
    /// `g_bRendering`
    pub(crate) is_drawing: *const AtomicBool,
}
const _: () = assert!(size_of::<Engine>() == 128);
// SAFETY: functions, and what all threads may look at
unsafe impl Sync for Engine {}

static ENGINE: AtomicPtr<Engine> = AtomicPtr::new(null_mut());
fn cpp() -> &'static Engine {
    // SAFETY: `host` was here before, with one that stays.
    unsafe { &*ENGINE.load(Relaxed) }
}

pub(super) fn host(engine: &'static Engine) -> Host {
    ENGINE.store((&raw const *engine).cast_mut(), Relaxed);
    let &Engine { remove, know, settings, drop_settings, new_lock, drop_lock, enter, leave, instead, ended, hands, .. } = engine;
    Host {
        make,
        remove,
        hud_loading,
        shader,
        level_shader,
        drop_shader,
        pin_shader,
        geometry,
        drop_geometry,
        format,
        device,
        level,
        mark,
        file,
        know,
        settings,
        drop_settings,
        new_lock,
        drop_lock,
        enter,
        leave,
        instead,
        ended,
        random,
        now,
        hands,
        is_drawing,
    }
}

// Safety, for all of these: as `Host` says.

unsafe extern "C-unwind" fn make(kind: u32) -> *mut Visual {
    if kind > FOG {
        engine().stop("Unknown visual type");
    }
    let v = (cpp().make)();
    // Not all who ask for one say it again: particles do not.
    (*v).kind = kind;
    v
}
unsafe extern "C" fn hud_loading() -> bool {
    engine().in_hands()
}
unsafe extern "C-unwind" fn shader(name: *const c_char, textures: *const c_char, skinning: i32, is_hud: bool) -> *mut Shader {
    let name = if name.is_null() { c"null".as_ptr() } else { name };
    for_model(skinning, is_hud, || xr_rs_shader_get(name, textures))
}
unsafe extern "C" fn level_shader(number: u32) -> *mut Shader {
    let shader = xr_rs_drawn_level_shader(number);
    if let Some(shader) = shader.as_ref() {
        shader.count_up();
    }
    shader
}
unsafe extern "C" fn drop_shader(shader: *mut Shader) {
    xr_rs_shader_drop(shader);
}
unsafe extern "C" fn pin_shader(shader: *mut Shader) {
    xr_rs_shader_pin(shader);
}
unsafe extern "C" fn geometry(format: *const Element9, vertices: Object, indices: Object) -> *const u8 {
    let (all_the_time, quads) = Renderer::game().own_buffers();
    let vertices = if vertices.is_null() { all_the_time } else { vertices };
    let indices = if indices.is_null() { quads } else { indices };
    xr_rs_geometry_get(format, vertices, indices).cast()
}
unsafe extern "C" fn drop_geometry(geometry: *const u8) {
    xr_rs_geometry_drop(geometry.cast_mut().cast());
}
unsafe extern "C" fn format(fvf: u32, to: *mut Element9) {
    let Some(all) = from_old(fvf) else {
        return engine().stop(format!("A model has vertices of the format {fvf:x}, which there is not"));
    };
    to.copy_from_nonoverlapping(all.as_ptr(), all.len());
}
unsafe extern "C" fn device() -> Device1 {
    engine().device()
}
unsafe extern "C" fn level(positions: bool) -> *const LevelGeometry {
    xr_rs_drawn_level_geometry(positions)
}
unsafe extern "C" fn mark(shader: *mut Shader, which: u32, on: bool) {
    let pass = (*shader).element(0).as_ref().and_then(|e| e.pass(0).as_ref());
    let first = pass.and_then(|p| p.textures().as_ref()).and_then(|list| list.all().first());
    if let Some(texture) = first.and_then(|stage| stage.texture().as_mut()) {
        *(if which == 0 { &mut texture.hot } else { &mut texture.glowing }) = on;
    }
}
/// Among the meshes of the level or of the game. A name without an ending gets one.
unsafe extern "C-unwind" fn file(name: *const c_char, to: *mut c_void, read: unsafe extern "C-unwind" fn(to: *mut c_void, data: *const u8, size: u32)) -> bool {
    let (files, name) = (game::files(), CStr::from_ptr(name).to_bytes());
    let path = if files.exists(None, name) {
        name.to_vec()
    } else {
        let ending: &[u8] = if name.contains(&b'.') { b"" } else { b".ogf" };
        let Some(path) = files.find(&[c"$level$", c"$game_meshes$"], &[name, ending].concat()) else { return false };
        path
    };
    let Some(data) = files.open(&path) else {
        engine().stop([b"Can't open the model ", &path[..]].concat());
        return false;
    };
    read(to, data.as_ptr(), data.len() as u32);
    drop(data);
    true
}
unsafe extern "C" fn random() -> *const Random {
    cpp().random
}
unsafe extern "C" fn now() -> Moment {
    let engine = cpp();
    Moment { time: (*engine.time).load(Relaxed), frame: (*engine.frame).load(Relaxed) }
}
unsafe extern "C" fn is_drawing() -> bool {
    (*cpp().is_drawing).load(std::sync::atomic::Ordering::SeqCst)
}

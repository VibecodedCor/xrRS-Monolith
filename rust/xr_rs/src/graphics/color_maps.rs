//! The tables of colours that effects of the camera lay over the picture (`set_cm_textures`): two textures of the game that the last
//! pass knows as `$user$cmap0` and `$user$cmap1`. Those that were shown once stay loaded, as the next effect often asks for them again.
//!
//! X-Ray had this as `ColorMapManager`.

use super::engine::engine;
use super::shared::Held;
use super::textures::{xr_rs_texture_get, xr_rs_texture_picture, xr_rs_texture_show, Texture};
use crate::gpu::dx11::card::Owned;
use core::ffi::{c_char, CStr};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Mutex, PoisonError};

struct Maps {
    /// The textures of the pass, and the name of what each shows. Empty: nothing
    shown: [(Held<Texture>, CString); 2],
    loaded: HashMap<CString, Held<Texture>>,
}
// SAFETY: textures are counted for all threads.
unsafe impl Send for Maps {}
static MAPS: Mutex<Option<Maps>> = Mutex::new(None);

unsafe fn texture(name: &CStr) -> Held<Texture> {
    Held::over(xr_rs_texture_get((engine().textures)(), name.as_ptr()))
}
impl Maps {
    unsafe fn new() -> Self {
        Self { shown: [c"$user$cmap0", c"$user$cmap1"].map(|name| (texture(name), CString::default())), loaded: HashMap::new() }
    }
    unsafe fn show(&mut self, which: usize, name: &CStr) {
        let (place, shown) = &mut self.shown[which];
        if shown.as_c_str() == name {
            return;
        }
        *shown = name.into();
        let host = (engine().textures)();
        let picture = if name.is_empty() {
            None
        } else {
            let from = self.loaded.entry(name.into()).or_insert_with(|| texture(name)).at();
            // Its picture is copied, so nobody ever uses the texture itself.
            from.as_mut().map(|from| {
                from.keep();
                Owned(xr_rs_texture_picture(host, from))
            })
        };
        xr_rs_texture_show(host, &mut *place.at(), picture.as_ref().map_or(core::ptr::null_mut(), |p| p.0));
    }
}

// ---- C interface, only for rigs: xr_rs_textures.h of oracle/common/last_layers.sh ----

/// Null or an empty name: none
/// # Safety
/// Only the thread that draws, while there is a renderer.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_color_maps_show(first: *const c_char, second: *const c_char) {
    let mut maps = MAPS.lock().unwrap_or_else(PoisonError::into_inner);
    let maps = maps.get_or_insert_with(|| Maps::new());
    for (which, name) in [first, second].into_iter().enumerate() {
        maps.show(which, if name.is_null() { c"" } else { CStr::from_ptr(name) });
    }
}
/// The renderer goes.
/// # Safety
/// As above
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_color_maps_free() {
    let maps = MAPS.lock().unwrap_or_else(PoisonError::into_inner).take();
    drop(maps);
}

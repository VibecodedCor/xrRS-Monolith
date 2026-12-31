//! The tables of colours that effects of the camera lay over the picture (`set_cm_textures`): two textures of the game that the last
//! pass knows as `$user$cmap0` and `$user$cmap1`. Those that were shown once stay loaded, as the next effect often asks for them again.
//!
//! X-Ray had this as `ColorMapManager`.

use super::engine::engine;
use super::shared::Held;
use super::textures::{acquire, xr_rs_texture_get, xr_rs_texture_picture, xr_rs_texture_show, Texture};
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
    /// False if it cannot be shown yet. Then it is tried again with the next picture.
    unsafe fn show(&mut self, which: usize, name: &CStr) -> bool {
        let (place, shown) = &mut self.shown[which];
        if shown.as_c_str() == name {
            return true;
        }
        let host = (engine().textures)();
        let picture = if name.is_empty() || name.to_bytes().eq_ignore_ascii_case(b"$null") {
            None
        } else {
            // It may have been unloaded with the last level, and nobody ever shows the texture itself, which would load it again.
            let from = match self.loaded.get(name) {
                Some(known) if (*known.at()).is_loaded() => known.at(),
                _ => {
                    let new = acquire(host, name);
                    let at = new.at();
                    self.loaded.insert(name.into(), new);
                    at
                }
            };
            let picture = from.as_mut().map(|from| Owned(xr_rs_texture_picture(host, from))).filter(|p| !p.0.is_null());
            if picture.is_none() {
                return false;
            }
            picture
        };
        *shown = name.into();
        xr_rs_texture_show(host, &mut *place.at(), picture.as_ref().map_or(core::ptr::null_mut(), |p| p.0));
        true
    }
}

// ---- C interface, only for rigs: xr_rs_textures.h of oracle/common/last_layers.sh ----

/// Null or an empty name: none. False if one of them cannot be shown yet: then none may be laid over the picture.
/// # Safety
/// Only the thread that draws, while there is a renderer.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_color_maps_show(first: *const c_char, second: *const c_char) -> bool {
    let mut maps = MAPS.lock().unwrap_or_else(PoisonError::into_inner);
    let maps = maps.get_or_insert_with(|| Maps::new());
    let mut show = |which, name: *const c_char| maps.show(which, if name.is_null() { c"" } else { CStr::from_ptr(name) });
    let first = show(0, first);
    show(1, second) && first
}
/// The renderer goes.
/// # Safety
/// As above
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_color_maps_free() {
    let maps = MAPS.lock().unwrap_or_else(PoisonError::into_inner).take();
    drop(maps);
}

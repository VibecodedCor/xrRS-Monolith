//! What the loading screen uses of the renderer, the frame and the files. A rig has its own.

#[cfg(windows)]
mod game {
    use crate::engine_device as device;
    use crate::file_system::{index, system};
    use crate::graphics::loading::{self, Loading};
    use crate::graphics::{kept_shaders, painter, shaders::Shader};
    use crate::math::random::Shared;
    use core::ffi::CStr;
    use core::ptr::null_mut;

    /// Counted for the caller, not kept by the renderer
    pub fn picture(name: &CStr) -> *mut Shader {
        unsafe { kept_shaders::xr_rs_ui_shader(c"hud\\default".as_ptr(), name.as_ptr(), false) }
    }
    /// # Safety
    /// It is from [`picture`], and dropped once.
    pub unsafe fn drop_picture(picture: *mut Shader) {
        painter::xr_rs_painter_drop_shader(picture);
    }
    pub fn random() -> &'static Shared {
        painter::random()
    }
    pub fn clear() {
        loading::xr_rs_loading_clear();
    }
    /// # Safety
    /// See [`loading::xr_rs_loading_draw`].
    pub unsafe fn draw(l: &Loading, with_texts: bool) {
        loading::xr_rs_loading_draw(l, with_texts);
    }
    /// A frame of its own. False: there is nothing to draw on.
    pub fn begin() -> bool {
        unsafe {
            (*device::data()).frame += 1;
            device::begin()
        }
    }
    pub fn end() {
        unsafe { device::end() }
    }
    /// How large it is, and whether the player is in the window
    pub fn window() -> ([u32; 2], bool) {
        unsafe { ((*device::data()).size, (*device::data()).is_active != 0) }
    }
    /// The files that shaders include are kept from the call with true to that with false.
    pub fn keep_shader_files(keep: bool) {
        // SAFETY: any time is fine.
        unsafe { crate::core_math::ffi::keep_shader_files(keep) };
    }
    /// Those of the levels, each with a backslash at its end
    pub fn folders() -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        if let Some(files) = system::of_the_game() {
            files.list(b"$game_levels$", index::LIST_FOLDERS | index::ROOT_ONLY, &[], |l| all.push(l.name.to_vec()));
        }
        all
    }
    /// The archives of a level. False if there are none that were not there before.
    pub fn mount(level: &[u8], version: &[u8]) -> bool {
        system::of_the_game().is_some_and(|files| files.mount_level(level, version))
    }
    /// From here on `$level$` is this folder.
    pub fn enter(folder: &[u8]) {
        if let Some(files) = system::of_the_game() {
            // SAFETY: the folder is one of these files.
            unsafe { files.set_folder(files.folder(b"$level$").unwrap_or(null_mut()), folder) };
        }
    }
}
#[cfg(windows)]
pub use game::*;

#[cfg(not(windows))]
pub use rigs::*;

/// `oracle/engine_frame/shell.cpp` has a function `rig_loading_...` for each.
#[cfg(not(windows))]
#[allow(clippy::missing_safety_doc)]
mod rigs {
    use crate::graphics::{loading::Loading, shaders::Shader};
    use crate::math::random::Shared;
    use crate::windows_api::stand_in;
    use core::ffi::{c_char, c_void, CStr};
    use std::ffi::CString;

    macro_rules! rigs {
        ($(fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)?;)*) => {mod rig { use super::*; $(
            pub fn $name($($arg: $type),*) $(-> $result)? {
                unsafe {
                    let f: unsafe extern "C-unwind" fn($($type),*) $(-> $result)? = core::mem::transmute(stand_in(concat!("rig_loading_", stringify!($name), "\0")));
                    f($($arg),*)
                }
            }
        )*}};
    }
    rigs! {
        fn picture(name: *const c_char) -> *mut Shader;
        fn drop_picture(picture: *mut Shader);
        fn random() -> &'static Shared;
        fn clear();
        fn draw(l: &Loading, with_texts: bool);
        fn begin() -> bool;
        fn end();
        fn window(size: &mut [u32; 2]) -> bool;
        fn keep_shader_files(keep: bool);
        fn folders(each: unsafe extern "C" fn(*mut c_void, *const c_char), to: *mut c_void);
        fn mount(level: *const c_char, version: *const c_char) -> bool;
        fn enter(folder: *const c_char);
    }
    pub use rig::{begin, clear, end, keep_shader_files, random};

    fn c_text(text: &[u8]) -> CString {
        CString::new(text).unwrap_or_default()
    }
    pub fn picture(name: &CStr) -> *mut Shader {
        rig::picture(name.as_ptr())
    }
    pub unsafe fn drop_picture(picture: *mut Shader) {
        rig::drop_picture(picture);
    }
    pub unsafe fn draw(l: &Loading, with_texts: bool) {
        rig::draw(l, with_texts);
    }
    pub fn window() -> ([u32; 2], bool) {
        let mut size = [0; 2];
        let is_active = rig::window(&mut size);
        (size, is_active)
    }
    pub fn folders() -> Vec<Vec<u8>> {
        unsafe extern "C" fn each(to: *mut c_void, name: *const c_char) {
            (*to.cast::<Vec<Vec<u8>>>()).push(CStr::from_ptr(name).to_bytes().to_vec());
        }
        let mut all: Vec<Vec<u8>> = Vec::new();
        rig::folders(each, (&raw mut all).cast());
        all
    }
    pub fn mount(level: &[u8], version: &[u8]) -> bool {
        rig::mount(c_text(level).as_ptr(), c_text(version).as_ptr())
    }
    pub fn enter(folder: &[u8]) {
        rig::enter(c_text(folder).as_ptr());
    }
}

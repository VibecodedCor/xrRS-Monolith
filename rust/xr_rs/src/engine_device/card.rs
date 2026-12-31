//! What the start, the end and the frames of the window's picture call of the renderer. A rig has its own.

#[cfg(windows)]
pub(crate) use crate::graphics::{
    device::exports::{
        begin, calculate_size, camera, close, end, gone, ready, reset, samplers, state, switch, xr_rs_device_show_colors as show_colors,
    },
    game::{
        before_picture, begin as renderer_begins, delete_models, end as renderer_ends, export_particles, first_light, forget_work, has_direct3d, import_particles, open, parallel_render,
        give_back, picture_named, bones_of, screenshot_now, sizes, read_textures, view_seen, wants_picture,
    },
    library::xr_rs_textures_drop_necessary as drop_necessary,
    upscaler::{
        latency_mark, xr_rs_latency_is_on as latency_is_on, xr_rs_latency_sleep as latency_sleep,
        xr_rs_streamline_stop as streamline_stop, xr_rs_upscalers_resize as upscalers_resize,
    },
};

/// The next picture for DLSS and Reflex
#[cfg(windows)]
pub(super) unsafe fn latency_frame() {
    crate::graphics::upscaler::xr_rs_latency_frame(&crate::graphics::upscaler::SDKS);
}

/// For who draws them soon
#[cfg(windows)]
pub(super) unsafe fn move_bones(bones: crate::graphics::hands::Bones) {
    (*bones).calculate(true);
}

#[cfg(not(windows))]
pub use rigs::*;

/// `oracle/engine_device` has a function `rig_…` for each.
#[cfg(not(windows))]
#[allow(clippy::missing_safety_doc)]
mod rigs {
    use crate::frustum::Frustum;
    use crate::graphics::hands::Bones;
    use crate::math::Matrix;
    use crate::spatial::Shared;
    use crate::text_and_console::settings::Choice;
    use crate::windows_api::{stand_in, Handle};
    /// These programs make no models.
    pub unsafe fn give_back(_model: *mut crate::graphics::model::Visual, _for_good: bool) {}
    use core::ffi::c_char;

    macro_rules! rigs {
        ($(fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)?;)*) => {$(
            pub unsafe fn $name($($arg: $type),*) $(-> $result)? {
                let f: unsafe extern "C-unwind" fn($($type),*) $(-> $result)? = core::mem::transmute(stand_in(concat!("rig_", stringify!($name), "\0")));
                f($($arg),*)
            }
        )*};
    }
    rigs! {
        fn begin();
        fn calculate_size();
        fn camera(view: &Matrix, project: &Matrix, before: bool);
        fn close();
        fn end();
        fn gone();
        fn ready(shaders: *const c_char);
        fn reset(window: Handle);
        fn samplers();
        fn state() -> u32;
        fn switch(monitor: Handle, window: Handle) -> bool;
        fn show_colors();
        fn drop_necessary();
        fn latency_mark(mark: u32);
        fn latency_frame();
        fn latency_is_on() -> bool;
        fn latency_sleep();
        fn streamline_stop();
        fn upscalers_resize();
        // `graphics::game`
        fn before_picture();
        fn renderer_begins();
        fn delete_models();
        fn renderer_ends();
        fn export_particles();
        fn first_light(on: bool);
        fn forget_work();
        fn has_direct3d() -> bool;
        fn import_particles();
        fn open(window: Handle);
        fn parallel_render();
        fn screenshot_now();
        fn bones_of(thing: &Shared) -> Option<Bones>;
        fn move_bones(bones: Bones);
        fn read_textures();
        fn view_seen() -> *const Frustum;
        fn wants_picture() -> bool;
        fn sizes() -> *const Choice;
        fn picture_named(mode: u32, name: *const c_char);
    }
}

//! What the weather calls of the renderer, to be seen and heard. A rig has its own.

#[cfg(windows)]
pub(super) use crate::graphics::outdoors::{
    xr_rs_outdoors_begin_anew as begin_anew, xr_rs_outdoors_draw_clouds as draw_clouds, xr_rs_outdoors_draw_flares as draw_flares,
    xr_rs_outdoors_draw_last as draw_last, xr_rs_outdoors_draw_sky as draw_sky, xr_rs_outdoors_drops as drops, xr_rs_outdoors_frame as frame,
    xr_rs_outdoors_free as free, xr_rs_outdoors_load as load, xr_rs_outdoors_loaded as loaded, xr_rs_outdoors_make_shaders as make_shaders,
    xr_rs_outdoors_new as new, xr_rs_outdoors_rain as rain, xr_rs_outdoors_rain_anew as rain_anew, xr_rs_outdoors_show_sky as show_sky,
    xr_rs_outdoors_storm_kind as storm_kind, xr_rs_outdoors_sun_kind as sun_kind, xr_rs_outdoors_unload as unload,
    xr_rs_outdoors_want_bolt as want_bolt,
};

/// The pictures of a weather. Those without a name stay as they are.
#[cfg(windows)]
pub(super) unsafe fn load_pictures(to: &mut crate::graphics::outdoors::SkyPictures, names: &[&core::ffi::CStr; 3]) {
    to.load(*names);
}

#[cfg(not(windows))]
pub use rigs::*;

/// `oracle/engine_frame/weather.cpp` has a function `rig_sky_…` for each.
#[cfg(not(windows))]
#[allow(clippy::missing_safety_doc)]
mod rigs {
    use crate::graphics::outdoors::{Frame, Game, Outdoors, SkyMix, SkyPictures, View};
    use crate::windows_api::stand_in;
    use core::ffi::{c_char, CStr};

    macro_rules! rigs {
        ($(fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)?;)*) => {$(
            pub unsafe fn $name($($arg: $type),*) $(-> $result)? {
                let f: unsafe extern "C-unwind" fn($($type),*) $(-> $result)? = core::mem::transmute(stand_in(concat!("rig_sky_", stringify!($name), "\0")));
                f($($arg),*)
            }
        )*};
    }
    rigs! {
        fn begin_anew(o: *mut Outdoors);
        fn draw_clouds(o: *mut Outdoors, view: &View, mix: &SkyMix);
        fn draw_flares(o: *mut Outdoors, view: &View);
        fn draw_last(o: *mut Outdoors, view: &View);
        fn draw_sky(o: *mut Outdoors, view: &View, mix: &SkyMix, motion: bool);
        fn drops(o: *const Outdoors, frame: &Frame);
        fn frame(o: *mut Outdoors, frame: &Frame);
        fn free(o: *mut Outdoors);
        fn load(o: *mut Outdoors, game: &'static Game);
        fn loaded(o: *const Outdoors) -> bool;
        fn make_shaders(o: *mut Outdoors);
        fn new() -> *mut Outdoors;
        fn rain(o: *const Outdoors, open: &mut f32, volume: &mut f32);
        fn rain_anew(o: *mut Outdoors);
        fn show_sky(o: *mut Outdoors, mix: &SkyMix);
        fn storm_kind(o: *mut Outdoors, name: *const c_char);
        fn sun_kind(o: *mut Outdoors, name: *const c_char);
        fn unload(o: *mut Outdoors);
        fn want_bolt(o: *mut Outdoors, name: *const c_char, wanted: &crate::thunderbolt::Wanted) -> bool;
        fn pictures(to: &mut SkyPictures, names: &[*const c_char; 3]);
    }
    pub unsafe fn load_pictures(to: &mut SkyPictures, names: &[&CStr; 3]) {
        pictures(to, &names.map(CStr::as_ptr));
    }
}

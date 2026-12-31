//! The screen, the camera and the time as scripts have them: `device()`. Was in `src/xrGame/script_render_device_script.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{free, known, offer_to_all, overload, shown, Nothing, Pointer};
use super::bind::whole::Whole;
use super::lua::State;
use crate::engine_device::{self, device::Device};
use crate::engine_settings::psCamAttachedFOV;
use crate::math::Vec3;
use core::mem::offset_of;

known!(Device = "CRenderDevice@");

type D = *mut Device;

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_device(l: *mut State) {
    let whole = |name, at| shown::<Device, u32>(name, at, false, |_| &0);
    let number = |name, at| shown::<Device, f32>(name, at, false, |_| &0.0);
    let vector = |name, at| shown::<Device, Vec3>(name, at, false, |_| &Vec3::ZERO);
    Whole::<Device>::new(c"render_device")
        .fields(vec![
            whole(c"width", offset_of!(Device, data.size)),
            whole(c"height", offset_of!(Device, data.size) + 4),
            whole(c"time_delta", offset_of!(Device, data.time.delta_ms)),
            number(c"f_time_delta", offset_of!(Device, data.time.delta)),
            vector(c"cam_pos", offset_of!(Device, data.numbers.position)),
            vector(c"cam_dir", offset_of!(Device, data.numbers.direction)),
            vector(c"cam_top", offset_of!(Device, data.numbers.top)),
            vector(c"cam_right", offset_of!(Device, data.numbers.right)),
            number(c"fov", offset_of!(Device, data.numbers.fov)),
            number(c"aspect_ratio", offset_of!(Device, data.numbers.aspect)),
            whole(c"precache_frame", offset_of!(Device, data.hidden_left)),
            whole(c"frame", offset_of!(Device, data.frame)),
        ])
        .functions(vec![
            (c"time_global", vec![overload(|d: D| f64::from((*d).data.time.global_ms))]),
            (c"time_continual", vec![overload(|d: D| f64::from((*d).data.time_continual))]),
            // What hangs on the camera is seen with this angle, in degrees.
            (c"set_cam_attached_fov", vec![overload(|_: D, angle: f32| {
                psCamAttachedFOV.set(if angle > 0.0 { angle.clamp(5.0, 170.0) } else { 83.0 });
                Nothing
            })]),
            (c"get_cam_attached_fov", vec![overload(|_: D| psCamAttachedFOV.get())]),
            (c"is_paused", vec![overload(|_: D| engine_device::is_paused())]),
            (c"pause", vec![overload(|_: D, on: bool| {
                engine_device::pause_now(on, true, false);
                Nothing
            })]),
            (c"pause_ex", vec![overload(|_: D, on: bool| {
                engine_device::pause_now(on, true, true);
                engine_device::show_pause_text(false);
                Nothing
            })]),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"app_ready", free(|| engine_device::is_loaded())), (c"device", free(|| Pointer(engine_device::device())))]);
}

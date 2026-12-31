//! The graphics card from its start to its end, and what goes on around each picture: `dxRenderDeviceRender.cpp`,
//! `R_Backend_Runtime.cpp` and the renderer's part of its console commands.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::options::Options;
use super::target;
use super::upscaler::Upscaling;
use crate::gpu::dx11::screen::{self, Screen};
use crate::shader_bus_ffi::SharedBus;
use core::ffi::c_char;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicPtr, Ordering};

/// `XrRsDeviceParts`: what the engine has and does for it
#[repr(C)]
pub struct Parts {
    pub screen: *mut Screen,
    pub(crate) screen_host: *const screen::Host,
    pub options: *const Options,
    pub level_loaded: *const i32,
    /// `Device.dwWidth`, `Target_Width` and `Real_Width`, each with its height
    pub(crate) size: *mut [u32; 2],
    pub target_size: *mut [u32; 2],
    pub real_size: *const [u32; 2],
    pub(crate) half_size: *mut [f32; 2],
    pub scale: *const f32,
    /// `Device.b_is_Ready`
    pub is_ready: *const i32,
    pub upscaling: *mut Upscaling<'static>,
    pub(crate) targets: unsafe extern "C-unwind" fn(&mut MaybeUninit<target::Host>),
    /// `CBackend::Invalidate`
    pub(crate) forget: unsafe extern "C-unwind" fn(),
    pub(crate) act: unsafe extern "C-unwind" fn(Act),
    /// This picture is for the player and not for a scope.
    pub(crate) is_shown: unsafe extern "C-unwind" fn() -> bool,
    pub depth_of_field: unsafe extern "C-unwind" fn(&[f32; 3]),
    /// Null for a name of its own
    pub screenshot: unsafe extern "C-unwind" fn(*const c_char),
    pub bus: unsafe extern "C-unwind" fn() -> *const SharedBus,
    /// One of the old commands of the bus was used
    pub old_command: unsafe extern "C-unwind" fn(name: *const c_char),
}
const _: () = assert!(size_of::<Parts>() == 19 * 8);

/// `XrRsDeviceAct`
#[repr(u32)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // rigs have no graphics card
pub(crate) enum Act {
    /// The renderer and the bus of mods start.
    Start,
    /// The renderer lets go of all that hangs on the size of the screen, and makes it again.
    BeforeReset,
    AfterReset,
    /// The profiler is told what was drawn.
    Count,
    // For the record of a frame. `Presented`: the picture was shown
    PresentStart,
    Presented,
    PresentEnd,
    /// The recorder of calls to the graphics card is told that a frame is over.
    CallsEnd,
}

static PARTS: AtomicPtr<Parts> = AtomicPtr::new(core::ptr::null_mut());

/// Before the console has its commands, and long before there is a graphics card
/// # Safety
/// They stay.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_device_parts(parts: *const Parts) {
    PARTS.store(parts.cast_mut(), Ordering::Release);
}
pub(super) fn parts() -> &'static Parts {
    // SAFETY: as `xr_rs_device_parts` says
    unsafe { PARTS.load(Ordering::Acquire).as_ref() }.expect("the renderer says first what it has")
}

/// All of these: only the thread of the window, in the order start, ready, frames and resets, gone, close.
#[cfg(windows)]
#[allow(clippy::missing_safety_doc)]
pub(crate) mod exports {
    use super::super::bus::game as bus;
    use super::super::backend::{Renderer, State, Transform};
    use super::super::engine::engine;
    use super::super::settings::{ps_r__gpu_timeline, ps_r__tf_Anisotropic, ps_r__tf_Mipbias};
    use super::super::upscaler::{latency_mark, xr_rs_upscaling_mip_bias, xr_rs_upscaling_size};
    use super::super::{debug_lines, kept_shaders, library, painter, picture_list, renderer, texture};
    use super::*;
    use crate::game_window::xr_rs_window_set_monitor;
    use crate::gpu::dx11::drawing_states::xr_rs_states_anisotropy;
    use crate::gpu::dx11::screen_colors::windows::xr_rs_screen_show_colors;
    use crate::gpu::timeline;
    use crate::math::Matrix;
    use crate::windows_api::Handle;
    use screen::calls::*;

    /// Bytes for what is drawn anew all the time
    const VERTICES: u32 = 4096 * 1024;
    const INDICES: u32 = 512 * 1024;
    // D3DCULL_
    const CULL_CW: u32 = 2;
    const CULL_CCW: u32 = 3;
    // `XrRsLatencyMark`
    const PRESENT_START: u32 = 4;
    const PRESENT_END: u32 = 5;

    unsafe fn act(what: Act) {
        (parts().act)(what);
    }
    unsafe fn targets() -> target::Host {
        let mut host = MaybeUninit::uninit();
        (parts().targets)(&mut host);
        host.assume_init()
    }
    unsafe fn msaa() -> bool {
        (*parts().options).dx10_msaa
    }
    /// The window's picture has another size now.
    unsafe fn take_size() {
        let p = parts();
        let size = (*p.screen).size();
        *p.size = size;
        *p.half_size = size.map(|side| (side / 2) as f32);
    }
    unsafe fn make_streams() {
        let answer = Renderer::game().make_buffers(VERTICES, INDICES);
        if answer < 0 {
            (engine().fatal)(c"xr_rs_backend_make_buffers".as_ptr(), answer);
        }
        engine().say(format!("* DVB created: {}K", VERTICES / 1024));
        engine().say(format!("* DIB created: {}K", INDICES / 1024));
    }
    unsafe fn end_drawing() {
        Renderer::game().orders().clear_state();
        (parts().forget)();
    }

    /// The size to draw in, for the upscaler of now
    pub(crate) unsafe fn calculate_size() {
        xr_rs_upscaling_size(&mut *parts().upscaling);
    }

    /// Opens the graphics card for a window.
    #[no_mangle]
    pub(crate) unsafe extern "C-unwind" fn xr_rs_device_open(window: Handle) {
        let p = parts();
        (*p.screen).begin(window);
        xr_rs_screen_open(p.screen, &*p.screen_host);
        take_size();
    }
    /// `shaders`: the path of `shaders.xr`
    pub(crate) unsafe fn ready(shaders: *const c_char) {
        make_streams();
        (parts().forget)();
        xr_rs_screen_show_colors(&*parts().screen);
        if *parts().is_ready != 0 {
            library::xr_rs_shaders_open(shaders);
            texture::xr_rs_textures_describe();
        }
        act(Act::Start);
        debug_lines::xr_rs_debug_lines_shader(true);
    }
    /// What the player wants for all samplers
    pub(crate) unsafe fn samplers() {
        let p = parts();
        xr_rs_states_anisotropy((*p.screen).device, ps_r__tf_Anisotropic.get() as u32);
        xr_rs_upscaling_mip_bias((*p.screen).device, &*p.upscaling, ps_r__tf_Mipbias.get());
    }
    pub(crate) unsafe fn reset(window: Handle) {
        let p = parts();
        bus::xr_rs_bus_device_goes(false);
        act(Act::BeforeReset);
        library::xr_rs_shaders_before_reset(&targets());

        xr_rs_screen_reset(p.screen, window, &*p.screen_host);
        take_size();
        // The targets are made in this size, so it has to be there before them.
        *p.target_size = *p.size;
        xr_rs_upscaling_size(&mut *p.upscaling);
        make_streams();
        library::xr_rs_shaders_after_reset(&targets());
        act(Act::AfterReset);
        library::xr_rs_shaders_dump(false);
    }
    pub(crate) unsafe fn gone() {
        debug_lines::xr_rs_debug_lines_shader(false);
        kept_shaders::xr_rs_ui_shaders_forget();
        painter::xr_rs_painter_device_goes();
        bus::xr_rs_bus_device_goes(true);
        if *parts().is_ready == 0 {
            library::xr_rs_shaders_close();
        }
        Renderer::game().free_buffers();
    }
    pub(crate) unsafe fn close() {
        let p = parts();
        library::xr_rs_textures_drop_necessary();
        library::xr_rs_shaders_dump(true);
        Renderer::game().device_goes(msaa());
        xr_rs_screen_close(p.screen, &*p.screen_host);
        (*p.screen_host).forget_sizes();
    }
    /// The picture goes to another monitor. False: it can't
    pub(crate) unsafe fn switch(monitor: Handle, window: Handle) -> bool {
        unsafe extern "C" fn chosen(monitor: Handle) {
            xr_rs_window_set_monitor(monitor);
        }
        let p = parts();
        !monitor.is_null() && xr_rs_screen_switch(p.screen, monitor, window, &*p.screen_host, chosen)
    }
    /// 0 it is there, 1 lost, 2 must be reset
    pub(crate) unsafe fn state() -> u32 {
        xr_rs_screen_state(parts().screen)
    }
    /// Gamma, brightness and contrast. Nothing without a graphics card
    #[no_mangle]
    pub(crate) unsafe extern "C" fn xr_rs_device_show_colors() {
        xr_rs_screen_show_colors(&*parts().screen);
    }

    pub(crate) unsafe fn begin() {
        if ps_r__gpu_timeline.get() != 0 {
            timeline::xr_rs_timeline_frame_start();
        }
        let r = Renderer::game();
        (parts().forget)();
        renderer::whole_range();
        r.begin();
        r.state(State::Cull, CULL_CW);
        r.state(State::Cull, CULL_CCW);
        bus::xr_rs_bus_frame();
    }
    pub(crate) unsafe fn end() {
        let measured = |now: bool| {
            if ps_r__gpu_timeline.get() != 0 {
                timeline::xr_rs_timeline_frame_end(now);
            }
        };
        act(Act::Count);
        end_drawing();
        super::super::game::take_waiting();
        measured(false);
        act(Act::PresentStart);
        if (parts().is_shown)() {
            latency_mark(PRESENT_START);
            let answer = xr_rs_screen_present(parts().screen);
            act(Act::CallsEnd);
            latency_mark(PRESENT_END);
            // A window that is covered shows nothing, and that is no error.
            if answer == 0 {
                act(Act::Presented);
            }
            measured(true);
        }
        act(Act::PresentEnd);
        bus::xr_rs_bus_frame_end();
    }
    /// The pictures and lines that the game laid over all else
    #[no_mangle]
    pub(crate) unsafe extern "C-unwind" fn xr_rs_device_overlay_end() {
        picture_list::xr_rs_pictures_draw();
        end_drawing();
    }
    /// From where the picture is seen; `before`: from where the last one was
    pub(crate) unsafe fn camera(view: &Matrix, project: &Matrix, before: bool) {
        let r = Renderer::game();
        let [v, p] = if before { [Transform::ViewBefore, Transform::ProjectBefore] } else { [Transform::View, Transform::Project] };
        r.transform(v, view);
        r.transform(p, project);
    }
}

//! The upscalers DLSS and FSR: whether the chosen one can run, how large the picture is that it gets, and when it has to
//! forget the pictures before. They build one from those, and after a cut these show something else and would shine
//! through. Each of the two keeps pictures of its own.

mod dlss;
mod fsr;

use super::options::jitter;
use super::settings::{ps_r3_msaa, ps_r_upscaler_qual_token, ps_r_upscaler_token, ps_ssfx_upscaler, ps_ssfx_upscaler_automipmap};
use crate::gpu::api::states::xr_rs_states_mip_bias;
use crate::gpu::api::Device;
use crate::gpu::api::screen::Screen;
use crate::math::scalar::deg2rad;
use crate::math::{crt, Vec3};
use std::ffi::{c_char, c_void, CString};
use std::sync::{Mutex, OnceLock};

pub(crate) use fsr::{Backend as FsrBackend, Kind as FsrKind};
pub use dlss::{set_reflex, xr_rs_latency_frame, xr_rs_latency_is_on, xr_rs_latency_mark as latency_mark, xr_rs_latency_message, xr_rs_latency_sleep};

/// `CRenderDeviceData::Upscalers`
const NONE: i32 = 0;
pub const FSR: i32 = 1;
pub const DLSS: i32 = 2;

/// `XrRsUpscaling`
#[repr(C)]
pub struct Upscaling<'a> {
    pub(crate) target: &'a [u32; 2],
    pub(crate) real: &'a mut [u32; 2],
    pub(crate) scale: &'a mut f32,
    pub(crate) log: extern "C" fn(*const c_char),
}

struct Here {
    /// They were started: only with Screen Space Shaders 24 and without MSAA
    tried: bool,
    msaa: bool,
    dlss: bool,
    fsr: bool,
}

/// How much of the picture's width and height is drawn, by the number of `ssfx_upscaler_resolution`
fn scale(quality: u32) -> f32 {
    match quality {
        2 => 0.666, // quality
        3 => 0.58,  // balanced
        4 => 0.5,   // performance
        5 => 0.33,  // ultra performance
        _ => 1.0,   // DLAA, native AA
    }
}

impl Upscaling<'_> {
    fn say(&self, text: String) {
        if let Ok(text) = CString::new(text) {
            (self.log)(text.as_ptr());
        }
    }

    fn draw_at(&mut self, scale: f32) {
        *self.real = self.target.map(|side| (side as f32 * scale) as u32);
        *self.scale = scale;
    }

    fn turn_off(&mut self) {
        ps_ssfx_upscaler.set(NONE); // the one that runs
        self.draw_at(1.0);
    }

    /// The saved upscaler may not run on this computer, for example after a change of graphics card.
    fn check(&mut self, here: Here) {
        if !here.tried {
            if here.msaa {
                self.say("! UPSCALING ERROR : Initialization failed. MSAA is enabled.".into());
            }
            self.turn_off(); // the choice is kept for another start
        } else if ps_ssfx_upscaler.get() == DLSS && !here.dlss || ps_ssfx_upscaler.get() == FSR && !here.fsr {
            self.say("! UPSCALING ERROR : The chosen upscaler isn't available. Upscaling is off.".into());
            self.turn_off();
            ps_r_upscaler_token.set(NONE as u32); // the one of the console, saved with the settings
        }
    }

    fn size(&mut self) {
        if ps_r3_msaa.get() > 0 {
            self.say("! UPSCALING ERROR : MSAA is enabled.".into());
            ps_ssfx_upscaler.set(NONE);
        }
        self.draw_at(if ps_ssfx_upscaler.get() == NONE { 1.0 } else { scale(ps_r_upscaler_qual_token.get()) });
        let ([wide, high], [real_wide, real_high]) = (*self.target, *self.real);
        self.say(format!("- UPSCALING : Resolution [ {wide}x{high} ] -> [ {real_wide}x{real_high} ]"));
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_upscaling_size(to: &mut Upscaling) {
    to.size();
}

/// Formula from the programming guides of DLSS and FSR
fn mip_bias(real_width: u32, target_width: u32) -> f32 {
    (real_width as f32 / target_width as f32).log2() - 1.0
}
/// Textures are read finer or coarser. `asked`: by the player. The upscalers know better, unless the player does not want that.
/// # Safety
/// `device` is there.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_upscaling_mip_bias(device: Device, to: &Upscaling, asked: f32) {
    let mut bias = asked;
    if ps_ssfx_upscaler.get() != NONE {
        if ps_ssfx_upscaler_automipmap.get() != 0 {
            bias = mip_bias(to.real[0], to.target[0]);
            to.say(format!("- UPSCALING : Auto Mip-Map Bias [ {bias:.6} ]"));
        } else {
            to.say("- UPSCALING : Auto Mip-Map disabled by command.".into());
        }
    }
    xr_rs_states_mip_bias(device, bias);
}

/// `sl::DLSSMode`
fn dlss_mode(quality: u32) -> u32 {
    match quality {
        2 => 3, // eMaxQuality
        3 => 2, // eBalanced
        4 => 1, // eMaxPerformance
        5 => 4, // eUltraPerformance
        _ => 6, // eDLAA
    }
}

/// `XrRsUpscalerView`: what a picture was drawn from
#[repr(C)]
#[derive(Clone, Copy)]
pub struct View {
    pub frame: u32,
    /// In pixels, wide and high: as it is drawn, and as it is shown
    pub render: [u32; 2],
    pub target: [u32; 2],
    pub position: Vec3,
    pub direction: Vec3,
    /// Degrees
    pub fov: f32,
    /// Behind the loading picture, also after a restart of the picture
    pub is_hidden: bool,
    /// Of the second viewport, drawn in turns with the player's
    pub is_scope: bool,
}

// Motion vectors follow every ordinary movement, zooming included. Forgetting the pictures then would only make the image
// flicker, so the limits lie far above what happens in play.
/// The menu, another upscaler, none at all
const FRAMES_AWAY: u32 = 8;
/// Metres in one frame
const JUMP: f32 = 10.0;
/// Cosine: 60 degrees in one frame
const TURN: f32 = 0.5;
/// Times in one frame
const ZOOM: f32 = 1.5;

impl View {
    fn is_cut_from(&self, last: &View) -> bool {
        let is_moved = || self.position.distance_to_sqr(last.position) > JUMP * JUMP || self.direction.dot(last.direction) < TURN;
        let is_zoomed = || {
            let [wide, wide_last] = [self.fov, last.fov].map(|fov| crt::tanf(deg2rad(fov) * 0.5));
            wide > wide_last * ZOOM || wide_last > wide * ZOOM
        };
        self.frame.wrapping_sub(last.frame) > FRAMES_AWAY || (self.render, self.target) != (last.render, last.target) || is_moved() || is_zoomed()
    }
}

/// The last picture of the player and that of the scope: they take turns, so each is compared with its own kind.
type Last = [Option<View>; 2];

fn is_cut(last: &mut Last, now: View) -> bool {
    let last = last[usize::from(now.is_scope)].replace(now);
    now.is_hidden || last.is_none_or(|last| now.is_cut_from(&last))
}

/// What an upscaler has to know of a picture, in the way that it wants it
struct Picture {
    /// Where within its pixels it was taken
    jitter: [f32; 2],
    /// Brings the motion vectors to its unit
    motion: [f32; 2],
    /// Of the camera, from top to bottom in radians
    fov: f32,
    aspect: f32,
    /// It has to forget the pictures before.
    is_cut: bool,
}

/// Asked once for each picture that goes through an upscaler
fn picture(which: i32, now: &View) -> Picture {
    static LAST: Mutex<[Last; 2]> = Mutex::new([[None; 2]; 2]);
    let [x, y] = jitter(now.frame);
    let [wide, high] = now.render.map(|side| side as f32);
    let is_dlss = which == DLSS;
    Picture {
        jitter: if is_dlss { [x, -y] } else { [x, y] },
        // DLSS takes them as parts of the picture, FSR in pixels.
        motion: if is_dlss { [-1.0; 2] } else { [-wide, -high] },
        fov: deg2rad(now.fov),
        aspect: wide / high,
        is_cut: is_cut(&mut LAST.lock().unwrap()[usize::from(is_dlss)], *now),
    }
}

// ---- the two libraries ----

/// `XrRsUpscalerSdks`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sdks {
    streamline: dlss::Sdk,
    fsr: fsr::Sdk,
}
/// Those that come with the game
#[cfg(windows)]
pub(crate) static SDKS: Sdks = Sdks { streamline: dlss::LIBRARY, fsr: fsr::LIBRARY };

/// `XrRsUpscalerHost`: what they are started with. All of it stays where it is while the game runs.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
    pub(crate) sdks: *const Sdks,
    pub(crate) screen: *const Screen,
    pub(crate) target: *const [u32; 2],
    pub(crate) real: *const [u32; 2],
    pub(crate) hdr10: bool,
}
// SAFETY: the engine's objects, which every thread may read
unsafe impl Send for Host {}
unsafe impl Sync for Host {}
/// Set only where upscalers can be used
static HOST: OnceLock<Host> = OnceLock::new();

/// `XrRsUpscalerFrame`: a picture to make larger, and the textures of it
#[repr(C)]
pub struct Frame {
    pub view: View,
    pub near: f32,
    pub far: f32,
    /// Since the last picture
    pub milliseconds: f32,
    pub color: *mut c_void,
    pub shown: *mut c_void,
    pub depth: *mut c_void,
    pub motion: *mut c_void,
}

/// With the renderer: starts both where the shaders can do with them, and turns off the chosen one if it can't run.
/// # Safety
/// `host` is as [`Host`] says.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_upscalers_start(to: &mut Upscaling, host: &Host, has_shaders: bool, msaa: bool) {
    let tried = crate::gpu::api::upscaling::ARE_THERE && has_shaders && !msaa;
    if tried {
        let host = HOST.get_or_init(|| *host);
        dlss::start(host);
        fsr::start(host);
    }
    to.check(Here { tried, msaa, dlss: dlss::has_dlss(), fsr: fsr::is_on() });
}

/// Whether `ssfx_upscaler` can be this one
pub fn works(which: i32) -> bool {
    if which == FSR { fsr::is_on() } else { dlss::has_dlss() }
}

/// DLSS has to know another preset or size.
pub fn dlss_changed() {
    if let Some(host) = HOST.get() {
        // SAFETY: `xr_rs_upscalers_start` was given it.
        unsafe { dlss::set_options(host) };
    }
}

/// The picture was started anew, perhaps in another size.
#[no_mangle]
pub extern "C" fn xr_rs_upscalers_resize() {
    dlss_changed();
    if let Some(host) = HOST.get() {
        // SAFETY: `xr_rs_upscalers_start` was given it.
        unsafe { fsr::start(host) };
    }
}

/// `which`: `CRenderDeviceData::Upscalers`
/// # Safety
/// The textures are there.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_upscale(which: i32, frame: &Frame) {
    match HOST.get() {
        Some(host) if which == FSR => fsr::draw(host, frame),
        Some(host) => dlss::draw(host, frame),
        None => {}
    }
}

/// The textures that FSR draws in go.
#[no_mangle]
pub extern "C" fn xr_rs_fsr_stop() {
    fsr::stop();
}
/// Before the graphics card's device goes
#[no_mangle]
pub extern "C" fn xr_rs_streamline_stop() {
    dlss::stop();
}

#[cfg(test)]
mod tests {
    #[test]
    fn layout() {
        assert_eq!((size_of::<super::View>(), size_of::<super::Upscaling>(), size_of::<super::Host>(), size_of::<super::Frame>()), (52, 32, 40, 96));
        assert_eq!((size_of::<super::dlss::Sdk>(), size_of::<super::fsr::Sdk>()), (80, 72));
    }
}

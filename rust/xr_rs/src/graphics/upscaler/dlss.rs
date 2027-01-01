//! DLSS and Reflex of Nvidia, through its library Streamline: start, options, one picture, and the marks that measure
//! how long an input takes until it can be seen.
//!
//! The structs are those of `src/3rd party/streamline-sdk-v2.11.1/include`, whose functions C++ hands over;
//! `upscaler_sdks.cpp` and `oracle/upscaler_sdks` compare them with the headers.

use super::{Frame, Host, dlss_mode, picture};
use crate::graphics::settings::{ps_r_dlsspreset_token, ps_r_upscaler_qual_token, ps_ssfx_reflex};
use crate::text_and_console::settings::say;
use core::ffi::{CStr, c_char, c_void};
use core::mem::transmute;
use core::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};

/// `sl::Result`: 0 is good
type Answer = i32;
/// `sl::getResultAsStr`
fn text(answer: Answer) -> &'static str {
    const NAMES: [&str; 40] = [
        "eOk", "eErrorIO", "eErrorDriverOutOfDate", "eErrorOSOutOfDate", "eErrorOSDisabledHWS", "eErrorDeviceNotCreated",
        "eErrorNoSupportedAdapterFound", "eErrorAdapterNotSupported", "eErrorNoPlugins", "eErrorVulkanAPI", "eErrorDXGIAPI",
        "eErrorD3DAPI", "eErrorNRDAPI", "eErrorNVAPI", "eErrorReflexAPI", "eErrorNGXFailed", "eErrorJSONParsing",
        "eErrorMissingProxy", "eErrorMissingResourceState", "eErrorInvalidIntegration", "eErrorMissingInputParameter",
        "eErrorNotInitialized", "eErrorComputeFailed", "eErrorInitNotCalled", "eErrorExceptionHandler", "eErrorInvalidParameter",
        "eErrorMissingConstants", "eErrorDuplicatedConstants", "eErrorMissingOrInvalidAPI", "eErrorCommonConstantsMissing",
        "eErrorUnsupportedInterface", "eErrorFeatureMissing", "eErrorFeatureNotSupported", "eErrorFeatureMissingHooks",
        "eErrorFeatureFailedToLoad", "eErrorFeatureWrongPriority", "eErrorFeatureMissingDependency",
        "eErrorFeatureManagerInvalidState", "eErrorInvalidState", "eWarnOutOfVRAM",
    ];
    usize::try_from(answer).ok().and_then(|at| NAMES.get(at)).unwrap_or(&"Unknown")
}
fn tell(what: &str, answer: Answer) {
    let result = if text(answer) == "Unknown" { "" } else { "Result::" };
    say(format!("{what} [ {result}{} ]", text(answer)));
}

// ---- structs ----

/// `sl::StructType`
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `sl::BaseStructure`
#[repr(C)]
#[derive(Clone, Copy)]
struct Head {
    next: *const c_void,
    kind: Guid,
    version: usize,
}
const fn head(a: u32, b: u16, c: u16, d: [u8; 8], version: usize) -> Head {
    Head { next: null(), kind: Guid(a, b, c, d), version }
}

/// `sl::Preferences`
#[repr(C)]
struct Preferences {
    head: Head,
    show_console: bool,
    log_level: u32,
    plugin_paths: *const c_void,
    plugin_path_count: u32,
    log_path: *const c_void,
    allocate: *const c_void,
    release: *const c_void,
    log: *const c_void,
    flags: u64,
    features: *const u32,
    feature_count: u32,
    application: u32,
    engine: u32,
    engine_version: *const c_char,
    project: *const c_char,
    api: u32,
}

/// `sl::AdapterInfo`
#[repr(C)]
struct Card {
    head: Head,
    luid: *const [u32; 2],
    luid_size: u32,
    vulkan: *const c_void,
}

/// `sl::ViewportHandle`
#[repr(C)]
struct Viewport {
    head: Head,
    number: u32,
}
const VIEWPORT: Viewport = Viewport { head: head(0x171B_6435, 0x9B3C, 0x4FC8, [0x99, 0x94, 0xFB, 0xE5, 0x25, 0x69, 0xAA, 0xA4], 1), number: 0 };

/// `sl::DLSSOptions`
#[repr(C)]
struct Options {
    head: Head,
    mode: u32,
    output: [u32; 2],
    sharpness: f32,
    pre_exposure: f32,
    exposure_scale: f32,
    /// `sl::Boolean`, as below: 0 no, 1 yes, 2 not told
    is_hdr: u8,
    invert_x: u8,
    invert_y: u8,
    /// DLAA, quality, balanced, performance, ultra performance, ultra quality
    presets: [u32; 6],
    auto_exposure: u8,
    scales_alpha: u8,
}

/// `sl::ReflexOptions`
#[repr(C)]
struct ReflexOptions {
    head: Head,
    mode: i32,
    frame_limit_us: u32,
    uses_marks: bool,
    key: u16,
    thread: u32,
}

/// `sl::ReflexReport`, `ReflexReport2` and `ReflexState`
#[repr(C)]
#[derive(Clone, Copy)]
struct Report {
    head: Head,
    times: [u64; 14],
    gpu_us: [u32; 2],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Report2 {
    head: Head,
    camera: u64,
    copy_us: u32,
}
#[repr(C)]
struct ReflexState {
    head: Head,
    is_available: bool,
    has_reports: bool,
    message: u32,
    reports: [Report; 64],
    driver_flashes: bool,
    reports2: [Report2; 64],
}

/// `sl::Constants`: what the picture was taken with
#[repr(C)]
struct Constants {
    head: Head,
    /// Five of them, which are not told
    matrices: [[f32; 16]; 5],
    jitter: [f32; 2],
    motion_scale: [f32; 2],
    pinhole: [f32; 2],
    /// Not told either: place, up, right and forward
    camera: [[f32; 3]; 4],
    near: f32,
    far: f32,
    fov: f32,
    aspect: f32,
    no_motion: f32,
    is_depth_inverted: u8,
    has_camera_motion: u8,
    is_motion_3d: u8,
    reset: u8,
    is_orthographic: u8,
    is_motion_dilated: u8,
    is_motion_jittered: u8,
    least_depth_step: f32,
}
const NOT_TOLD: f32 = f32::MAX;

/// `sl::Resource`
#[repr(C)]
struct Resource {
    head: Head,
    /// 0: a flat picture
    kind: u8,
    object: *mut c_void,
    memory: *mut c_void,
    view: *mut c_void,
    state: u32,
    size: [u32; 2],
    format: u32,
    mips: u32,
    slices: u32,
    address: u64,
    flags: u32,
    usage: u32,
    reserved: u32,
}

/// `sl::ResourceTag`
#[repr(C)]
struct Tag {
    head: Head,
    resource: *const Resource,
    /// `kBufferType...`
    kind: u32,
    /// `sl::ResourceLifecycle`
    lives: u32,
    /// Top, left, width, height
    part: [u32; 4],
}

const _: () = assert!(size_of::<Head>() == 32 && size_of::<Preferences>() == 144 && size_of::<Card>() == 56 && size_of::<Viewport>() == 40);
const _: () = assert!(size_of::<Options>() == 88 && size_of::<ReflexOptions>() == 48 && size_of::<ReflexState>() == 12848);
const _: () = assert!(size_of::<Constants>() == 456 && size_of::<Resource>() == 112 && size_of::<Tag>() == 64);

// ---- functions ----

/// `XrRsStreamline`
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Sdk {
    version: u64,
    init: unsafe extern "C" fn(*const Preferences, u64) -> Answer,
    shutdown: unsafe extern "C" fn() -> Answer,
    set_device: unsafe extern "C" fn(*mut c_void) -> Answer,
    is_supported: unsafe extern "C" fn(u32, *const Card) -> Answer,
    feature_function: unsafe extern "C" fn(u32, *const c_char, *mut *mut c_void) -> Answer,
    set_constants: unsafe extern "C" fn(*const Constants, *mut c_void, *const Viewport) -> Answer,
    tag: unsafe extern "C" fn(*mut c_void, *const Viewport, *const Tag, u32, *mut c_void) -> Answer,
    evaluate: unsafe extern "C" fn(u32, *mut c_void, *const *const Viewport, u32, *mut c_void) -> Answer,
    new_frame: unsafe extern "C" fn(*mut *mut c_void, *const u32) -> Answer,
}
/// Known from the first picture on, before the renderer starts anything
static SDK: OnceLock<Sdk> = OnceLock::new();

/// `sl::Feature`
const DLSS: u32 = 0;
const REFLEX: u32 = 3;
const PCL: u32 = 4;

/// A function that only one feature has. It is asked for once.
struct Feature {
    of: u32,
    name: &'static CStr,
    at: AtomicPtr<c_void>,
}
impl Feature {
    const fn new(of: u32, name: &'static CStr) -> Self {
        Self { of, name, at: AtomicPtr::new(null_mut()) }
    }
    fn get(&self) -> Result<*mut c_void, Answer> {
        let mut at = self.at.load(Relaxed);
        if at.is_null() {
            let Some(sdk) = SDK.get() else { return Err(-1) };
            let answer = unsafe { (sdk.feature_function)(self.of, self.name.as_ptr(), &mut at) };
            if answer != 0 || at.is_null() {
                return Err(answer);
            }
            self.at.store(at, Relaxed);
        }
        Ok(at)
    }
    /// # Safety
    /// It takes one pointer.
    unsafe fn call<T>(&self, to: *mut T) -> Answer {
        match self.get() {
            Ok(at) => transmute::<*mut c_void, unsafe extern "C" fn(*mut T) -> Answer>(at)(to),
            Err(answer) => answer,
        }
    }
}
static DLSS_OPTIONS: Feature = Feature::new(DLSS, c"slDLSSSetOptions");
static REFLEX_STATE: Feature = Feature::new(REFLEX, c"slReflexGetState");
static REFLEX_SLEEP: Feature = Feature::new(REFLEX, c"slReflexSleep");
static REFLEX_OPTIONS: Feature = Feature::new(REFLEX, c"slReflexSetOptions");
static MARK: Feature = Feature::new(PCL, c"slPCLSetMarker");

// ---- what runs ----

static IS_ON: AtomicBool = AtomicBool::new(false);
static HAS_DLSS: AtomicBool = AtomicBool::new(false);
static HAS_REFLEX: AtomicBool = AtomicBool::new(false);
/// `sl::FrameToken` of this frame, null without Streamline. Several threads mark what they do in it.
static FRAME: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

pub(super) fn has_dlss() -> bool {
    HAS_DLSS.load(Relaxed)
}

pub(super) unsafe fn start(host: &Host) {
    let sdk = SDK.get_or_init(|| (*host.sdks).streamline);
    let features = [REFLEX, PCL, DLSS];
    let wish = Preferences {
        head: head(0x1CA1_0965, 0xBF8E, 0x432B, [0x8D, 0xA1, 0x67, 0x16, 0xD8, 0x79, 0xFB, 0x14], 1),
        show_console: false,
        log_level: 0, // off
        plugin_paths: null(),
        plugin_path_count: 0,
        log_path: null(),
        allocate: null(),
        release: null(),
        log: null(),
        flags: 1 << 7, // eUseFrameBasedResourceTagging
        features: features.as_ptr(),
        feature_count: features.len() as u32,
        application: 231_313_132,
        engine: 0,
        engine_version: null(),
        project: null(),
        api: crate::gpu::api::upscaling::STREAMLINE,
    };
    match (sdk.init)(&wish, sdk.version) {
        0 => say(format!("- NV Streamline : SDK {}.{}.{} Initialized", sdk.version >> 48, sdk.version >> 32 & 0xFFFF, sdk.version >> 16 & 0xFFFF)),
        why => tell("! NV Streamline : Initialization failed", why),
    }
    match (sdk.set_device)((*host.screen).device.0) {
        0 => IS_ON.store(true, Relaxed),
        why => return tell("! NV Streamline : Failed to set D3DDevice", why),
    }
    start_dlss(sdk, host);
    start_reflex(sdk, host);
}

/// Whether the card can do it
unsafe fn is_supported(sdk: &Sdk, host: &Host, feature: u32) -> Option<Answer> {
    let desc = (*host.screen).card()?;
    let card = Card {
        head: head(0x0677_315F, 0xA746, 0x4492, [0x9F, 0x42, 0xCB, 0x61, 0x42, 0xC9, 0xC3, 0xD4], 1),
        luid: &desc.luid,
        luid_size: 8,
        vulkan: null(),
    };
    Some((sdk.is_supported)(feature, &card))
}

unsafe fn start_dlss(sdk: &Sdk, host: &Host) {
    if has_dlss() {
        return;
    }
    match is_supported(sdk, host, DLSS) {
        None => {}
        Some(0) => match set_options(host) {
            0 => say("- NV Streamline : DLSS is available."),
            why => tell("! NV Streamline : Failed to set DLSS options", why),
        },
        Some(why) => return tell("! NV Streamline : DLSS is not supported", why),
    }
    HAS_DLSS.store(true, Relaxed);
}

/// Mode, sizes and presets, after each change of them
pub(super) unsafe fn set_options(host: &Host) -> Answer {
    let mut options = Options {
        head: head(0x6AC8_26E4, 0x4C61, 0x4101, [0xA9, 0x2D, 0x63, 0x8D, 0x42, 0x10, 0x57, 0xB8], 3),
        mode: dlss_mode(ps_r_upscaler_qual_token.get()),
        output: *host.target,
        sharpness: 0.0,
        pre_exposure: 1.0,
        exposure_scale: 1.0,
        is_hdr: u8::from(host.hdr10),
        invert_x: 0,
        invert_y: 0,
        presets: [ps_r_dlsspreset_token.get(); 6],
        auto_exposure: 1,
        scales_alpha: 0,
    };
    match DLSS_OPTIONS.get() {
        Ok(at) => transmute::<*mut c_void, unsafe extern "C" fn(*const Viewport, *mut Options) -> Answer>(at)(&VIEWPORT, &mut options),
        Err(answer) => answer,
    }
}

fn reflex_options(mode: i32, uses_marks: bool) -> Answer {
    let mut options = ReflexOptions {
        head: head(0xF03A_F81A, 0x6D0B, 0x4902, [0xA6, 0x51, 0xC4, 0x96, 0x5E, 0x21, 0x54, 0x34], 1),
        mode,
        frame_limit_us: 0, // none
        uses_marks,
        key: 0,
        thread: 0,
    };
    unsafe { REFLEX_OPTIONS.call(&mut options) }
}

fn reflex_state(state: &mut ReflexState) -> Answer {
    unsafe { REFLEX_STATE.call(state) }
}
const EMPTY_STATE: ReflexState = ReflexState {
    head: head(0xF0BB_5985, 0xDAF9, 0x4728, [0xB2, 0xFD, 0xAE, 0x80, 0xA2, 0xBD, 0x79, 0x89], 2),
    is_available: false,
    has_reports: false,
    message: 0,
    reports: [Report { head: head(0x0D56_9B37, 0xA1C8, 0x4453, [0xBE, 0x4D, 0x40, 0xF4, 0xDE, 0x57, 0x95, 0x2B], 1), times: [0; 14], gpu_us: [0; 2] }; 64],
    driver_flashes: false,
    reports2: [Report2 { head: head(0x68BB_0632, 0x5E1C, 0x402B, [0x89, 0x9D, 0xB4, 0x9F, 0x63, 0x3C, 0x56, 0xC2], 1), camera: 0, copy_us: 0 }; 64],
};

unsafe fn start_reflex(sdk: &Sdk, host: &Host) {
    match is_supported(sdk, host, REFLEX) {
        None => return,
        Some(0) => {}
        Some(why) => return tell("! NV Streamline : Reflex is not supported", why),
    }
    let mut state = EMPTY_STATE;
    match reflex_state(&mut state) {
        0 => {}
        why => tell("! NV Streamline : Reflex can't get the current state", why),
    }
    HAS_REFLEX.store(state.is_available, Relaxed);
    if state.is_available {
        say("- NV Streamline : Reflex low Latency available.");
        let mode = ps_ssfx_reflex.get();
        match reflex_options(if (0..=2).contains(&mode) { mode } else { 0 }, true) {
            0 => {}
            why => tell("- NV Streamline : Failed to set Reflex option", why),
        }
    }
}

/// `ssfx_reflex`: off, on, on with boost
pub fn set_reflex(mode: u32) {
    if !HAS_REFLEX.load(Relaxed) {
        return say("! NV Streamline : Reflex isn't available.");
    }
    match reflex_options(mode as i32, false) {
        0 => say(format!("- NV Streamline : Reflex set to [ {} ].", ["OFF", "ON", "ON+BOOST"][mode as usize])),
        why => tell("! NV Streamline : Unable to set the Reflex option", why),
    }
}

/// One picture larger
pub(super) unsafe fn draw(host: &Host, frame: &Frame) {
    let (Some(sdk), true) = (SDK.get(), has_dlss()) else {
        return say("! NV Streamline : SL_DLSS_Evaluate() failed due an incorrect initialization.");
    };
    let p = picture(super::DLSS, &frame.view);
    let token = FRAME.load(Relaxed);
    if token.is_null() {
        return; // no frame of Streamline: nothing it could count this picture to
    }
    let constants = Constants {
        head: head(0xDCD3_5AD7, 0x4E4A, 0x4BAD, [0xA9, 0x0C, 0xE0, 0xC4, 0x9E, 0xB2, 0x3A, 0xFE], 2),
        matrices: [[NOT_TOLD; 16]; 5],
        jitter: p.jitter,
        motion_scale: p.motion,
        pinhole: [NOT_TOLD; 2],
        camera: [[NOT_TOLD; 3]; 4],
        near: frame.near,
        far: frame.far,
        fov: p.fov,
        aspect: p.aspect,
        no_motion: f32::MIN_POSITIVE,
        is_depth_inverted: 0,
        has_camera_motion: 1,
        is_motion_3d: 0,
        reset: u8::from(p.is_cut),
        is_orthographic: 0,
        is_motion_dilated: 0,
        is_motion_jittered: 0,
        least_depth_step: 40.0,
    };
    (sdk.set_constants)(&constants, token, &VIEWPORT);

    // sl::ResourceLifecycle
    const NOW: u32 = 0;
    const UNTIL_SHOWN: u32 = 1;
    let resources = [frame.color, frame.shown, frame.depth, frame.motion].map(|object| Resource {
        head: head(0x3A9D_70CF, 0x2418, 0x4B72, [0x83, 0x91, 0x13, 0xF8, 0x72, 0x1C, 0x72, 0x61], 1),
        kind: 0,
        object,
        memory: null_mut(),
        view: null_mut(),
        state: 0,
        size: [0; 2],
        format: 0,
        mips: 0,
        slices: 0,
        address: 0,
        flags: 0,
        usage: 0,
        reserved: 0,
    });
    // kBufferTypeScalingInputColor, ScalingOutputColor, Depth, MotionVectors
    let (drawn, shown) = (*host.real, *host.target);
    let kinds = [(3, NOW, drawn), (4, UNTIL_SHOWN, shown), (0, NOW, drawn), (1, NOW, drawn)];
    let tags: [Tag; 4] = core::array::from_fn(|i| Tag {
        head: head(0x4C6A_5AAD, 0xB445, 0x496C, [0x87, 0xFF, 0x1A, 0xF3, 0x84, 0x5B, 0xE6, 0x53], 1),
        resource: &resources[i],
        kind: kinds[i].0,
        lives: kinds[i].1,
        part: [0, 0, kinds[i].2[0], kinds[i].2[1]],
    });
    let context = (*host.screen).context.0;
    (sdk.tag)(token, &VIEWPORT, tags.as_ptr(), tags.len() as u32, context);

    let viewport: *const Viewport = &VIEWPORT;
    match (sdk.evaluate)(DLSS, token, &viewport, 1, context) {
        0 => {}
        why => tell("! NV Streamline : Failed the DLSS evaluation", why),
    }
}

pub(super) fn stop() {
    FRAME.store(null_mut(), Relaxed);
    if let (Some(sdk), true) = (SDK.get(), IS_ON.swap(false, Relaxed)) {
        match unsafe { (sdk.shutdown)() } {
            0 => say("- NV Streamline : Successful shutdown"),
            why => tell("! NV Streamline : Failed to shutdown", why),
        }
    }
    IS_PINGED.store(false, Relaxed);
}

// ---- how long an input takes until it can be seen ----

/// Nvidia's measuring has sent its message, and the next frame answers.
static IS_PINGED: AtomicBool = AtomicBool::new(false);
/// `sl::PCLMarker::ePCLatencyPing`
const PING: u32 = 8;

/// A new frame
#[no_mangle]
pub unsafe extern "C" fn xr_rs_latency_frame(sdks: &super::Sdks) {
    let sdk = SDK.get_or_init(|| sdks.streamline);
    let mut token = null_mut();
    if (sdk.new_frame)(&mut token, null()) != 0 {
        token = null_mut();
    }
    FRAME.store(token, Relaxed);
    if IS_PINGED.swap(false, Relaxed) {
        xr_rs_latency_mark(PING);
    }
}
#[no_mangle]
pub extern "C" fn xr_rs_latency_is_on() -> bool {
    !FRAME.load(Relaxed).is_null()
}
/// Waits until the player's input is best read.
#[no_mangle]
pub extern "C" fn xr_rs_latency_sleep() {
    let token = FRAME.load(Relaxed);
    if !token.is_null() {
        unsafe { REFLEX_SLEEP.call(token) };
    }
}
/// `XrRsLatencyMark`: where the frame is
#[no_mangle]
pub extern "C" fn xr_rs_latency_mark(mark: u32) {
    let token = FRAME.load(Relaxed);
    if token.is_null() {
        return;
    }
    if let Ok(at) = MARK.get() {
        unsafe { transmute::<*mut c_void, unsafe extern "C" fn(u32, *mut c_void) -> Answer>(at)(mark, token) };
    }
}
/// A message to the window
#[no_mangle]
pub extern "C" fn xr_rs_latency_message(message: u32) {
    if xr_rs_latency_is_on() {
        let mut state = EMPTY_STATE;
        if reflex_state(&mut state) == 0 && state.message == message {
            IS_PINGED.store(true, Relaxed);
        }
    }
}

/// Streamline. A newer one needs a look at its headers: structures and [`Sdk::version`], `sl::kSDKVersion`, are written down here.
#[cfg(windows)]
pub(super) const LIBRARY: Sdk = {
    extern "C" {
        fn slInit(wish: *const Preferences, version: u64) -> Answer;
        fn slShutdown() -> Answer;
        fn slSetD3DDevice(device: *mut c_void) -> Answer;
        fn slIsFeatureSupported(feature: u32, card: *const Card) -> Answer;
        fn slGetFeatureFunction(feature: u32, name: *const c_char, to: *mut *mut c_void) -> Answer;
        fn slSetConstants(constants: *const Constants, frame: *mut c_void, view: *const Viewport) -> Answer;
        fn slSetTagForFrame(frame: *mut c_void, view: *const Viewport, tags: *const Tag, count: u32, orders: *mut c_void) -> Answer;
        fn slEvaluateFeature(feature: u32, frame: *mut c_void, with: *const *const Viewport, count: u32, orders: *mut c_void) -> Answer;
        fn slGetNewFrameToken(to: *mut *mut c_void, number: *const u32) -> Answer;
    }
    Sdk {
        version: 2 << 48 | 11 << 32 | 1 << 16 | 0xfedc,
        init: slInit,
        shutdown: slShutdown,
        set_device: slSetD3DDevice,
        is_supported: slIsFeatureSupported,
        feature_function: slGetFeatureFunction,
        set_constants: slSetConstants,
        tag: slSetTagForFrame,
        evaluate: slEvaluateFeature,
        new_frame: slGetNewFrameToken,
    }
};

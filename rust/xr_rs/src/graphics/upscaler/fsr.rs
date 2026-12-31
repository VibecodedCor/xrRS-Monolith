//! FSR 3 of AMD: start, one picture, end. It works in Direct3D 11.1 through a backend of its own.
//!
//! The structs are those of `src/3rd party/FidelityFX-SDK-release-FSR3/FidelityFX/include/FidelityFX/host`, whose
//! functions C++ hands over; `upscaler_sdks.cpp` and `oracle/upscaler_sdks` compare them with the headers.

use super::{Frame, Host, picture};
use crate::text_and_console::settings::say;
use core::alloc::Layout;
use core::ffi::c_void;
use core::ptr::null_mut;
use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error};
use std::sync::Mutex;

/// `FfxErrorCode`: 0 is good
type Answer = i32;
/// The texts of `ffx_error.h`
fn text(answer: Answer) -> &'static str {
    const FAILED: [&str; 15] = [
        "The operation failed due to an invalid pointer.",
        "The operation failed due to an invalid alignment.",
        "The operation failed due to an invalid size.",
        "The end of the file was encountered.",
        "The operation failed because the specified path was invalid.",
        "The operation failed because end of file was reached.",
        "The operation failed because of some malformed data.",
        "The operation failed because it ran out memory.",
        "The operation failed because the interface was not fully configured.",
        "The operation failed because of an invalid enumeration value.",
        "The operation failed because an argument was invalid.",
        "The operation failed because a value was out of range.",
        "The operation failed because a device was null.",
        "The operation failed because the backend API returned an error code.",
        "The operation failed because there was not enough memory.",
    ];
    if answer == 0 {
        return "The operation completed successfully.";
    }
    (answer as u32).checked_sub(0x8000_0000).and_then(|at| FAILED.get(at as usize)).unwrap_or(&"Unknown")
}

/// `FfxInterface`: sixteen functions, their memory and how much of it, the device
#[repr(C)]
#[derive(Clone, Copy)]
struct Backend {
    functions: [*const c_void; 16],
    memory: *mut c_void,
    memory_size: usize,
    device: *mut c_void,
}
const NO_BACKEND: Backend = Backend { functions: [null_mut(); 16], memory: null_mut(), memory_size: 0, device: null_mut() };

/// `FfxFsr3ContextDescription`
#[repr(C)]
struct Wish {
    flags: u32,
    render: [u32; 2],
    upscale: [u32; 2],
    display: [u32; 2],
    shared: Backend,
    upscaling: Backend,
    interpolation: Backend,
    message: extern "C" fn(u32, *const u16),
    format: u32,
}

/// `FfxResourceDescription`
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Kind([u32; 8]);

/// `FfxResource`
#[repr(C)]
#[derive(Clone, Copy)]
struct Resource {
    object: *mut c_void,
    kind: Kind,
    state: u32,
    name: [u16; 64],
}
const NONE: Resource = Resource { object: null_mut(), kind: Kind([0; 8]), state: 0, name: [0; 64] };

/// `FfxFsr3DispatchUpscaleDescription`
#[repr(C)]
struct Order {
    context: *mut c_void,
    color: Resource,
    depth: Resource,
    motion: Resource,
    exposure: Resource,
    reactive: Resource,
    transparency: Resource,
    output: Resource,
    jitter: [f32; 2],
    motion_scale: [f32; 2],
    render: [u32; 2],
    upscale: [u32; 2],
    sharpens: bool,
    sharpness: f32,
    /// Since the last picture
    milliseconds: f32,
    pre_exposure: f32,
    reset: bool,
    near: f32,
    far: f32,
    fov: f32,
    metres: f32,
    flags: u32,
    frame: u64,
}

const _: () = assert!(size_of::<Backend>() == 152 && size_of::<Wish>() == 504 && size_of::<Resource>() == 176 && size_of::<Order>() == 1320);

/// `XrRsFsr`
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Sdk {
    /// `sizeof(FfxFsr3Context)`
    context_size: usize,
    /// `FFX_FSR3_CONTEXT_COUNT`
    context_count: usize,
    memory_size: unsafe extern "C" fn(usize) -> usize,
    device: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    backend: unsafe extern "C" fn(*mut Backend, *mut c_void, *mut c_void, usize, u32) -> Answer,
    describe: unsafe extern "C" fn(*mut c_void) -> Kind,
    create: unsafe extern "C" fn(*mut c_void, *mut Wish) -> Answer,
    dispatch: unsafe extern "C" fn(*mut c_void, *const Order) -> Answer,
    destroy: unsafe extern "C" fn(*mut c_void) -> Answer,
}

/// Zeros at first, and it never moves
struct Memory(*mut u8, Layout);
impl Memory {
    fn new(size: usize) -> Self {
        let layout = Layout::from_size_align(size.max(1), 16).expect("a size of the library");
        // SAFETY: it is not empty.
        let at = unsafe { alloc_zeroed(layout) };
        if at.is_null() {
            handle_alloc_error(layout);
        }
        Self(at, layout)
    }
    fn at(&self) -> *mut c_void {
        self.0.cast()
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: from `new`
        unsafe { dealloc(self.0, self.1) };
    }
}
// SAFETY: only the one that has it uses it.
unsafe impl Send for Memory {}

struct Fsr {
    sdk: Sdk,
    context: Memory,
    /// The context works in it.
    _scratch: Memory,
    /// Which start of FSR this is
    number: u32,
}
impl Drop for Fsr {
    fn drop(&mut self) {
        // SAFETY: it was made with `create`, and its memory goes after this.
        unsafe { (self.sdk.destroy)(self.context.at()) };
    }
}

static NOW: Mutex<Option<Fsr>> = Mutex::new(None);

extern "C" fn message(_: u32, text: *const u16) {
    // SAFETY: a text of the library that ends with zero
    let text = unsafe { core::slice::from_raw_parts(text, (0..).take_while(|&i| *text.add(i) != 0).count()) };
    say(format!("FSR Runtime: {{{}}}", String::from_utf16_lossy(text)));
}

pub(super) fn is_on() -> bool {
    NOW.lock().unwrap().is_some()
}

/// Again after each restart of the picture, because it knows the sizes from here on
pub(super) unsafe fn start(host: &Host) {
    let mut now = NOW.lock().unwrap();
    if now.is_some() {
        return;
    }
    let screen = &*host.screen;
    if screen.feature_level < 0xB100 {
        return say("! FSR : Failed to initialize. DirectX 11.1 is not supported.");
    }
    let sdk = (*host.sdks).fsr;
    let scratch = Memory::new((sdk.memory_size)(sdk.context_count));
    let mut upscaling = NO_BACKEND;
    let size = scratch.1.size();
    if (sdk.backend)(&mut upscaling, (sdk.device)(screen.device.0), scratch.at(), size, sdk.context_count as u32) != 0 {
        return say("! FSR :  Failed to initialize the FSR3 interface!");
    }
    let mut wish = Wish {
        flags: 1 << 9 | 1 << 5, // FFX_FSR3_ENABLE_UPSCALING_ONLY, FFX_FSR3_ENABLE_AUTO_EXPOSURE
        render: *host.real,
        upscale: *host.target,
        display: [0; 2],
        shared: NO_BACKEND,
        upscaling,
        interpolation: NO_BACKEND,
        message,
        format: 0,
    };
    let context = Memory::new(sdk.context_size);
    let answer = (sdk.create)(context.at(), &mut wish);
    if answer != 0 {
        return say(format!("! FSR : Failed to initialize the FSR3 context! : {{ {} }}", text(answer)));
    }
    static STARTS: Mutex<u32> = Mutex::new(0);
    let mut starts = STARTS.lock().unwrap();
    *starts += 1;
    say(format!("- FSR : Initialized successfully [ {starts} ]."));
    *now = Some(Fsr { sdk, context, _scratch: scratch, number: *starts });
}

/// One picture larger
pub(super) unsafe fn draw(host: &Host, frame: &Frame) {
    let now = NOW.lock().unwrap();
    let Some(fsr) = &*now else {
        return say("! FSR : Cannot be loaded due an incorrect initialization.");
    };
    // FfxResourceStates
    const READ: u32 = 1 << 2;
    const WRITTEN: u32 = 1 << 1;
    let resource = |object, state| Resource { object, kind: (fsr.sdk.describe)(object), state, ..NONE };
    let p = picture(super::FSR, &frame.view);
    let order = Order {
        context: (*host.screen).context.0,
        color: resource(frame.color, READ),
        depth: resource(frame.depth, READ),
        motion: resource(frame.motion, READ),
        exposure: NONE,
        reactive: NONE,
        transparency: NONE,
        output: resource(frame.shown, WRITTEN),
        jitter: p.jitter,
        motion_scale: p.motion,
        render: *host.real,
        upscale: [0; 2],
        sharpens: false,
        sharpness: 0.0,
        milliseconds: frame.milliseconds,
        pre_exposure: 1.0,
        reset: p.is_cut,
        near: frame.near,
        far: frame.far,
        fov: p.fov,
        metres: 0.0,
        flags: 0,
        frame: 0,
    };
    let answer = (fsr.sdk.dispatch)(fsr.context.at(), &order);
    if answer != 0 {
        say(format!("! FSR : Failed to dispatch the FSR3 upscale! : {{ {} }} [ {} ]", text(answer), fsr.number));
    }
}

/// Before the pictures it drew in go
pub(super) fn stop() {
    *NOW.lock().unwrap() = None;
}

/// FidelityFX. A newer one needs a look at its headers: structures and the size of a context are written down here.
#[cfg(windows)]
pub(super) const LIBRARY: Sdk = {
    extern "C" {
        fn ffxGetScratchMemorySizeDX11(contexts: usize) -> usize;
        fn ffxGetDeviceDX11(device: *mut c_void) -> *mut c_void;
        fn ffxGetInterfaceDX11(to: *mut Backend, device: *mut c_void, memory: *mut c_void, size: usize, contexts: u32) -> Answer;
        fn GetFfxResourceDescriptionDX11(resource: *mut c_void) -> Kind;
        fn ffxFsr3ContextCreate(to: *mut c_void, wish: *mut Wish) -> Answer;
        fn ffxFsr3ContextDispatchUpscale(context: *mut c_void, order: *const Order) -> Answer;
        fn ffxFsr3ContextDestroy(context: *mut c_void) -> Answer;
    }
    Sdk {
        context_size: 4 * 131_072 * 4,
        context_count: 4,
        memory_size: ffxGetScratchMemorySizeDX11,
        device: ffxGetDeviceDX11,
        backend: ffxGetInterfaceDX11,
        describe: GetFfxResourceDescriptionDX11,
        create: ffxFsr3ContextCreate,
        dispatch: ffxFsr3ContextDispatchUpscale,
        destroy: ffxFsr3ContextDestroy,
    }
};

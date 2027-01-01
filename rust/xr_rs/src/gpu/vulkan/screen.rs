//! The window, the graphics card and the pictures that go to the monitor: `CHW` of `dx10HW.cpp`.
//!
//! The first half decides, without calling anything: which size, which rate, where the window goes. The second half,
//! only on Windows, does it. C++ keeps `HW`, and [`Screen`] is the part of it that Rust fills.
//!
//! This is `dx12/screen.rs`, but that the pictures of the window are those of [`window`](super::window), and that full screen is a
//! window over all of the monitor, which Windows has given the size and the rate. DXGI only tells about cards and monitors.

use super::objects::*;
use crate::core_math::start::is_given;
use crate::engine_settings::{flags, g_screenmode, psCurrentVidMode, psDeviceFlags};
use crate::graphics::settings::ps_r4_hdr10_on;
use core::ffi::{c_char, c_void};

/// `HWState` in `HW.h`
#[repr(C)]
pub struct Screen {
    pub(crate) factory: Factory2,
    pub(crate) adapter: Adapter1,
    /// The monitor. Belongs to `adapter`.
    pub(crate) output: Output,
    pub device: Device1,
    pub context: Any,
    /// There is none of DXGI.
    pub swap_chain: SwapChain3,
    pub base_rt: Any,
    pub base_zb: Any,
    pub(crate) annotation: Any,
    pub chain: ChainDesc,
    pub(crate) fullscreen: FullscreenDesc,
    pub(crate) window: Window,
    pub feature_level: u32,
    pub vendor: u32,
    pub(crate) device_number: u32,
    /// Whether a window may be shown without waiting for the monitor (`DXGI_PRESENT_ALLOW_TEARING`)
    pub(crate) tearing: bool,
    pub(crate) move_window: bool,
}

impl Screen {
    pub fn adapter(&self) -> Adapter1 {
        self.adapter
    }
    /// For which window
    pub fn begin(&mut self, window: Window) {
        self.window = window;
        self.move_window = true;
    }
    pub fn size(&self) -> [u32; 2] {
        [self.chain.width, self.chain.height]
    }
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen.windowed == 0
    }
    /// `D3D_FEATURE_LEVEL_11_0`
    pub fn can_tessellate(&self) -> bool {
        self.feature_level >= 0xB000
    }
    /// What the driver says of the graphics card
    /// # Safety
    /// The card is there.
    pub unsafe fn card(&self) -> Option<AdapterDesc> {
        self.adapter.about()
    }
}

/// `g_screenmode`
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// 0: with a frame
    Window,
    /// 1: a window as large as the monitor
    Borderless,
    /// 2
    Fullscreen,
}

/// What the settings say
pub struct Wish {
    /// `Device.m_hWnd`, whose size counts for a window
    device_window: Window,
    /// `psCurrentVidMode`. Zero until something is chosen.
    size: *mut [u32; 2],
    /// `refresh_rate`: seconds
    refresh: *mut f32,
    /// `g_screenmode`
    screen_mode: u32,
    hdr10: bool,
    only_60hz: bool,
    /// `-dxgi-old`
    old: bool,
    /// `--dxgi-dbg`
    debug_layer: bool,
    /// `-no_dialog_header`
    no_header: bool,
}

/// Opens the graphics card, with Microsoft's checks or without
type CreateDevice = unsafe extern "system" fn(adapter: Object, checks: bool, to: *mut Any) -> Answer;

/// `XrRsScreenHost`: the engine
#[repr(C)]
pub struct Host {
    /// `CreateDXGIFactory2`, and what opens the graphics card
    pub(crate) create_factory: unsafe extern "system" fn(u32, *const Id, *mut Object) -> Answer,
    pub(crate) create_device: CreateDevice,
    pub(crate) log: unsafe extern "C" fn(*const c_char),
    /// `R_CHK`
    pub(crate) failed: unsafe extern "C" fn(Answer, *const c_char),
    /// `GetMonitorPosition` and `GetMonitorResolution`: x, y, width, height
    pub(crate) monitor: unsafe extern "C" fn(*mut [i32; 4]),
    /// Whether the console has its list of sizes
    pub(crate) have_sizes: unsafe extern "C" fn() -> i32,
    pub(crate) set_sizes: unsafe extern "C" fn(*const [u32; 2], u32),
    /// Full screen with a size that is not in the list: the console takes the first one
    pub(crate) known_size: unsafe extern "C" fn(),
    /// The device is there and has no picture yet
    pub(crate) made: unsafe extern "C" fn(),
    /// `Device.m_hWnd`
    pub(crate) device_window: unsafe extern "C" fn() -> Window,
    /// `refresh_rate`: how many seconds the monitor shows a picture
    pub(crate) refresh: *mut f32,
}

const _: () = assert!(size_of::<Screen>() == 72 + 48 + 24 + 8 + 16 && size_of::<Host>() == 88);

const RGBA8: u32 = 28; // DXGI_FORMAT_R8G8B8A8_UNORM
const RGB10A2: u32 = 24; // DXGI_FORMAT_R10G10B10A2_UNORM
const ALLOW_MODE_SWITCH: u32 = 1 << 1; // DXGI_SWAP_CHAIN_FLAG_...
const ALLOW_TEARING: u32 = 1 << 11;
const RATE_60: Rate = Rate { numerator: 60, denominator: 1 };

impl Wish {
    /// # Safety
    /// `host` does what it says.
    pub unsafe fn now(host: &Host) -> Self {
        Self {
            device_window: (host.device_window)(),
            size: psCurrentVidMode.as_ptr(),
            refresh: host.refresh,
            screen_mode: g_screenmode.get(),
            hdr10: ps_r4_hdr10_on.get() != 0,
            only_60hz: psDeviceFlags.get() & flags::rsRefresh60hz != 0 || is_given("60hz"),
            old: is_given("dxgi_old"),
            debug_layer: is_given("dxgi_dbg"),
            no_header: is_given("no_dialog_header"),
        }
    }
    pub fn kind(&self) -> Kind {
        match self.screen_mode {
            0 => Kind::Window,
            2 => Kind::Fullscreen,
            _ => Kind::Borderless,
        }
    }
}

/// `selectRefresh`: the highest rate above 60 that the monitor has for this size, and how many times a second that is
pub fn best_rate(modes: &[Mode], size: [u32; 2]) -> (Rate, f32) {
    modes.iter().filter(|m| [m.width, m.height] == size).fold((RATE_60, 60.0), |best, m| {
        let rate = m.rate.numerator as f32 / m.rate.denominator as f32;
        if rate > best.1 { (m.rate, rate) } else { best }
    })
}

/// `fill_vid_mode_list`: every size once, from 800 wide
pub fn sizes(modes: &[Mode]) -> Vec<[u32; 2]> {
    let mut all: Vec<[u32; 2]> = Vec::new();
    for size in modes.iter().map(|m| [m.width, m.height]) {
        if size[0] >= 800 && !all.contains(&size) {
            all.push(size);
        }
    }
    all
}

/// How the pictures for the monitor are made, at the start
pub fn chain(size: [u32; 2], hdr10: bool, tearing: bool) -> ChainDesc {
    ChainDesc {
        width: size[0],
        height: size[1],
        format: if hdr10 { RGB10A2 } else { RGBA8 },
        samples: [1, 0],
        usage: 0x20, // DXGI_USAGE_RENDER_TARGET_OUTPUT
        // One that is shown and two that are drawn
        buffers: 3,
        // DXGI_SWAP_EFFECT_FLIP_DISCARD: HDR needs it, and it is faster in a window
        swap_effect: 4,
        alpha: 3, // DXGI_ALPHA_MODE_IGNORE
        flags: if tearing { ALLOW_MODE_SWITCH | ALLOW_TEARING } else { ALLOW_MODE_SWITCH },
        ..Default::default()
    }
}
/// Style of the window
pub fn style(kind: Kind, no_header: bool) -> u32 {
    const POPUP: u32 = 0x8000_0000;
    const VISIBLE: u32 = 0x1000_0000;
    const BORDER: u32 = 0x0080_0000;
    const OVERLAPPED: u32 = 0x00CF_0000;
    const HEADER: u32 = 0x0040_0000 | 0x0008_0000 | 0x0002_0000; // WS_DLGFRAME, WS_SYSMENU, WS_MINIMIZEBOX
    match kind {
        Kind::Fullscreen => POPUP | VISIBLE,
        Kind::Borderless => POPUP,
        Kind::Window if no_header => BORDER | OVERLAPPED,
        Kind::Window => BORDER | OVERLAPPED | HEADER,
    }
}

/// Where a window goes, in the middle of the monitor: x, y, width, height
pub fn window_place(monitor: [i32; 4], size: [u32; 2]) -> [i32; 4] {
    let along = |at: i32, all: i32, part: u32| {
        let from = (all - part as i32) / 2;
        let to = ((all as u32).wrapping_add(part) / 2) as i32;
        (at + from, to - from)
    };
    let (x, width) = along(monitor[0], monitor[2], size[0]);
    let (y, height) = along(monitor[1], monitor[3], size[1]);
    [x, y, width, height]
}

/// After a change of monitor: the size, and x and y of the window. Only a window keeps its size, if the new monitor has it.
pub fn on_other_monitor(monitor: [i32; 4], kind: Kind, size: [u32; 2], known: &[[u32; 2]]) -> ([u32; 2], [i32; 2]) {
    let whole = [monitor[2] as u32, monitor[3] as u32];
    if kind != Kind::Window {
        return (whole, [monitor[0], monitor[1]]);
    }
    let size = if known.contains(&size) { size } else { whole };
    (size, [monitor[0] + (monitor[2] - size[0] as i32) / 2, monitor[1] + (monitor[3] - size[1] as i32) / 2])
}

#[cfg(windows)]
pub mod calls {
    use super::super::gpu::{self, gpu};
    use super::super::line;
    use super::super::picture::{self, Form, Picture};
    use super::super::thing::{self, Body};
    use super::super::window::Chain;
    use super::super::{formats, screen_colors};
    use super::*;
    use core::ptr::{null, null_mut};
    use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
    use std::ffi::CString;
    use std::sync::{Mutex, PoisonError};

    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(window: Window, how: i32) -> i32;
        fn SetForegroundWindow(window: Window) -> i32;
        fn SetWindowLongA(window: Window, what: i32, to: i32) -> i32;
        fn SetWindowPos(window: Window, after: Window, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
        fn GetClientRect(window: Window, to: *mut [i32; 4]) -> i32;
        fn MapWindowPoints(from: Window, to: Window, points: *mut [i32; 2], count: u32) -> i32;
        fn ClipCursor(to: *const [i32; 4]) -> i32;
        fn ShowCursor(show: i32) -> i32;
        fn MonitorFromWindow(window: Window, flags: u32) -> Monitor;
        fn GetMonitorInfoA(monitor: Monitor, to: *mut MonitorInfo) -> i32;
        fn ChangeDisplaySettingsExW(monitor: *const u16, to: *const MonitorMode, window: Window, flags: u32, more: *const c_void) -> i32;
    }

    /// `MONITORINFO`
    #[repr(C)]
    struct MonitorInfo {
        size: u32,
        whole: [i32; 4],
        work: [i32; 4],
        flags: u32,
    }

    /// `DEVMODEW`, of which only the size and the rate count here
    #[repr(C)]
    struct MonitorMode {
        name: [u16; 32],
        version: [u16; 2],
        size: u16,
        more: u16,
        fields: u32,
        place: [u32; 4],
        printer: [u16; 38],
        bits: u32,
        width: u32,
        height: u32,
        flags: u32,
        rate: u32,
        rest: [u32; 8],
    }
    const _: () = assert!(size_of::<MonitorMode>() == 220 && core::mem::offset_of!(MonitorMode, bits) == 168);

    /// Whether the monitor has the size and the rate of the game
    static IS_FULL: AtomicBool = AtomicBool::new(false);
    /// The pictures of the window, while it is open
    static CHAIN: Mutex<Option<Chain>> = Mutex::new(None);
    fn chain_of_window() -> std::sync::MutexGuard<'static, Option<Chain>> {
        CHAIN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something that must not fail did. The engine has been told.
    pub struct Failed;
    type Done = Result<(), Failed>;

    /// What the engine asks for tessellation: `D3D_FEATURE_LEVEL_11_0`
    const LEVEL_11_0: u32 = 0xB000;
    const NOT_FOUND: Answer = 0x887A_0002_u32 as i32; // DXGI_ERROR_NOT_FOUND

    impl Host {
        /// The console has no list of sizes any more.
        pub fn forget_sizes(&self) {
            // SAFETY: as below
            unsafe { (self.set_sizes)(core::ptr::null(), 0) }
        }
        fn log(&self, text: &str) {
            let text = CString::new(text.replace('\0', "")).unwrap_or_default();
            // SAFETY: C++ promised that its functions can be called, as for all of these.
            unsafe { (self.log)(text.as_ptr()) }
        }
        fn check(&self, answer: Answer, what: &core::ffi::CStr) -> Done {
            if answer >= 0 {
                return Ok(());
            }
            unsafe { (self.failed)(answer, what.as_ptr()) };
            Err(Failed)
        }
        fn monitor(&self) -> [i32; 4] {
            let mut place = [0; 4];
            unsafe { (self.monitor)(&mut place) };
            place
        }
    }

    macro_rules! release {
        ($object:expr) => {
            if !$object.is_none() {
                $object.Release();
                $object.0 = null_mut();
            }
        };
        // `_SHOW_REF` too
        ($object:expr, $host:expr, $name:literal) => {
            show_count($object.0, $host, $name);
            release!($object)
        };
    }
    /// How many hold on to it. The log has had these lines since the first DirectX 9 days.
    unsafe fn show_count(object: Object, host: &Host, name: &str) {
        let object = Any(object);
        if !object.is_none() {
            object.AddRef();
            host.log(&format!("{name} {}", object.Release() as i32));
        }
    }

    unsafe fn modes(output: Output, format: u32) -> Vec<Mode> {
        let mut count = 0;
        output.GetDisplayModeList(format, 0, &mut count, null_mut());
        let mut all = vec![Mode::default(); count as usize];
        output.GetDisplayModeList(format, 0, &mut count, all.as_mut_ptr());
        all
    }

    impl Screen {
        /// `CreateD3D`
        unsafe fn find_adapter(&mut self, host: &Host) -> Done {
            host.check((host.create_factory)(0, &id::FACTORY2, (&raw mut self.factory).cast()), c"CreateDXGIFactory2")?;
            self.adapter = Adapter1::NONE;
            self.output = Output::NONE;
            let monitor = MonitorFromWindow(self.window, 1); // MONITOR_DEFAULTTOPRIMARY
            for number in 0.. {
                let mut adapter = Adapter1::NONE;
                if self.factory.EnumAdapters1(number, &mut adapter) == NOT_FOUND {
                    break;
                }
                if let Some(output) = output_of(adapter, monitor) {
                    self.adapter = adapter;
                    self.output = output;
                    break;
                }
                adapter.Release();
            }
            if self.adapter.is_none() {
                host.log("!HW: selected monitor not found on any adapter, falling back to default");
                host.check(self.factory.EnumAdapters1(0, &mut self.adapter), c"EnumAdapters1")?;
                host.check(self.adapter.EnumOutputs(0, &mut self.output), c"EnumOutputs")?;
            }
            // A window is only free of the monitor's rhythm if this is there and is asked for with every picture.
            // On some computers (Windows 10 LTSC 21H2, NVIDIA 560.94) that is not enough until the game has been in
            // full screen once. Nobody knows why.
            let mut factory5 = Factory5::NONE;
            let mut tearing = 0i32;
            self.tearing = self.factory.QueryInterface(&id::FACTORY5, (&raw mut factory5).cast()) >= 0 && !factory5.is_none() && {
                let answer = factory5.CheckFeatureSupport(0, (&raw mut tearing).cast(), 4); // DXGI_FEATURE_PRESENT_ALLOW_TEARING
                factory5.Release();
                answer >= 0 && tearing != 0
            };
            Ok(())
        }

        unsafe fn fill_sizes(&self, host: &Host) {
            if (host.have_sizes)() == 0 {
                let all = sizes(&modes(self.output, RGBA8));
                (host.set_sizes)(all.as_ptr(), all.len() as u32);
            }
        }
        /// `selectResolution`
        unsafe fn choose_size(&mut self, wish: &Wish, host: &Host) {
            self.fill_sizes(host);
            whole_monitor_if_none(wish, host);
            [self.chain.width, self.chain.height] = match wish.kind() {
                Kind::Window => {
                    let mut inside = [0; 4];
                    GetClientRect(wish.device_window, &mut inside);
                    [inside[2] as u32, inside[3] as u32]
                }
                Kind::Borderless => *wish.size,
                Kind::Fullscreen => {
                    (host.known_size)();
                    *wish.size
                }
            };
        }
        /// `selectRefresh`, and 60 in a window
        unsafe fn choose_rate(&mut self, wish: &Wish) {
            self.fullscreen.rate = RATE_60;
            if wish.kind() == Kind::Fullscreen {
                let mut hertz = 60.0;
                if !wish.only_60hz {
                    (self.fullscreen.rate, hertz) = best_rate(&modes(self.output, self.chain.format), [self.chain.width, self.chain.height]);
                }
                *wish.refresh = 1.0 / hertz;
            }
        }

        /// `CreateDevice`
        pub unsafe fn open(&mut self, wish: &Wish, host: &Host) -> Done {
            self.find_adapter(host)?;
            let mut about: AdapterDesc = core::mem::zeroed();
            host.check(self.adapter.GetDesc(&mut about), c"IDXGIAdapter::GetDesc")?;
            (self.vendor, self.device_number) = (about.vendor, about.device);
            let end = about.description.iter().position(|&c| c == 0).unwrap_or(about.description.len());
            let name = String::from_utf16_lossy(&about.description[..end]);
            host.log(&format!("* GPU [vendor:{:X}]-[device:{:X}]: {name}", about.vendor, about.device));

            self.chain = ChainDesc::default();
            self.fullscreen = FullscreenDesc::default();
            self.choose_size(wish, host);
            self.chain = chain([self.chain.width, self.chain.height], wish.hdr10, self.tearing);
            self.fullscreen.windowed = (wish.kind() != Kind::Fullscreen) as i32;
            self.choose_rate(wish);

            let mut device = Any::NONE;
            host.check((host.create_device)(self.adapter.0, wish.debug_layer, &mut device), c"vkCreateDevice")?;
            // There is one line of orders, and whoever draws finds it by itself.
            (self.device, self.context) = (Device1(device.0), Any(thing::new(Body::Line(None))));
            self.feature_level = LEVEL_11_0;

            let wanted = formats::of(self.chain.format, gpu().has.depth_24);
            match Chain::new(self.window, wanted, wish.hdr10) {
                Ok(new) => *chain_of_window() = Some(new),
                Err(e) => return host.check(e.code().0, c"vkCreateWin32SurfaceKHR"),
            }
            (host.made)();
            show_count(self.device.0, host, "* CREATE: DeviceREF:");

            if wish.old {
                host.log("* dxgi-old enabled");
                self.make_views(host)?;
                if self.is_fullscreen() {
                    self.change_monitor(true);
                }
            }
            host.log(&format!("*     Texture memory: {} M", (about.video_memory / (1024 * 1024)) as i32));
            // The pictures have the size of the window only after a reset.
            if wish.old { self.place_window(self.window, wish, host) } else { self.reset(self.window, wish, host)? }
            self.fill_sizes(host);
            Ok(())
        }
        /// `UpdateViews`: the pictures that are drawn into one after the other, and the depth for them
        unsafe fn make_views(&mut self, host: &Host) -> Done {
            let size = [self.chain.width.max(1), self.chain.height.max(1), 1];
            let window = match Picture::new(Form { size, format: self.chain.format, is_target: true, ..Form::FLAT }, &[]) {
                Ok(window) => thing::new(Body::Picture(window)),
                Err(e) => return host.check(e.code().0, c"vkCreateImage"),
            };
            WINDOW.store(window, Relaxed);
            self.base_rt = Any(picture::target(window).map_or(null_mut(), |v| thing::new(Body::View(v))));
            Any(window).Release();
            // D24_UNORM_S8_UINT
            let depth = match Picture::new(Form { size, format: 45, is_depth: true, is_seen: false, ..Form::FLAT }, &[]) {
                Ok(depth) => thing::new(Body::Picture(depth)),
                Err(e) => return host.check(e.code().0, c"vkCreateImage"),
            };
            self.base_zb = Any(picture::depth(depth).map_or(null_mut(), |v| thing::new(Body::View(v))));
            Any(depth).Release();
            Ok(())
        }
        /// Nobody may hold the pictures of the window when it gets others.
        unsafe fn let_go(&self) {
            if !window_picture().is_null() {
                line::now().clear_state();
                line::now().finish();
            }
            WINDOW.store(null_mut(), Relaxed);
        }
        /// The window gets pictures of its size anew.
        unsafe fn resize_buffers(&self) {
            self.let_go();
            if let Some(chain) = chain_of_window().as_mut() {
                chain.changed();
            }
        }
        /// The monitor gets the size and the rate of full screen, or its own ones back.
        unsafe fn change_monitor(&self, is_full: bool) {
            const FULLSCREEN: u32 = 4; // CDS_FULLSCREEN: only as long as the game runs
            let mut about: OutputDesc = core::mem::zeroed();
            let was_full = IS_FULL.swap(is_full, Relaxed);
            if !is_full && !was_full || self.output.is_none() || self.output.GetDesc(&mut about) < 0 {
                return;
            }
            if !is_full {
                screen_colors::windows::give_back(self.window);
                ChangeDisplaySettingsExW(about.name.as_ptr(), null(), null_mut(), 0, null());
                return;
            }
            let mut mode: MonitorMode = core::mem::zeroed();
            mode.size = size_of::<MonitorMode>() as u16;
            (mode.width, mode.height) = (self.chain.width, self.chain.height);
            let rate = self.fullscreen.rate;
            mode.rate = rate.numerator / rate.denominator.max(1); // Windows calls 59.94 just 59
            const SIZE: u32 = 0x8_0000 | 0x10_0000; // DM_PELSWIDTH and DM_PELSHEIGHT
            for fields in [SIZE | 0x40_0000, SIZE] {
                mode.fields = fields; // with DM_DISPLAYFREQUENCY, or any rate
                if ChangeDisplaySettingsExW(about.name.as_ptr(), &mode, null_mut(), FULLSCREEN, null()) == 0 {
                    break;
                }
            }
            self.cover_monitor();
        }
        unsafe fn cover_monitor(&self) {
            let mut info: MonitorInfo = core::mem::zeroed();
            info.size = size_of::<MonitorInfo>() as u32;
            if GetMonitorInfoA(MonitorFromWindow(self.window, 1), &mut info) != 0 {
                let [left, top, right, bottom] = info.whole;
                // HWND_TOP; SWP_SHOWWINDOW, SWP_NOCOPYBITS and SWP_FRAMECHANGED
                SetWindowPos(self.window, null_mut(), left, top, right - left, bottom - top, 0x40 | 0x100 | 0x20);
            }
        }

        /// `Reset`: another size, or from a window to full screen and back
        pub unsafe fn reset(&mut self, window: Window, wish: &Wish, host: &Host) -> Done {
            let windowed = wish.kind() != Kind::Fullscreen;
            self.fullscreen.windowed = windowed as i32;
            if !windowed {
                ShowWindow(window, 1); // SW_SHOWNORMAL
                SetForegroundWindow(window);
            }
            self.choose_size(wish, host);
            self.choose_rate(wish);
            self.change_monitor(!windowed);
            self.let_go();
            show_count(self.base_zb.0, host, "refCount:pBaseZB");
            show_count(self.base_rt.0, host, "refCount:pBaseRT");
            release!(self.base_zb);
            release!(self.base_rt);
            self.resize_buffers();
            self.make_views(host)?;
            self.place_window(window, wish, host);
            Ok(())
        }

        /// `updateWindowProps`
        unsafe fn place_window(&self, window: Window, wish: &Wish, host: &Host) {
            const STYLE: i32 = -16;
            let kind = wish.kind();
            if kind == Kind::Fullscreen {
                SetWindowLongA(window, STYLE, style(kind, wish.no_header) as i32);
            } else if self.move_window {
                // Only now that the monitor has its own size again: Windows allows no window larger than the desktop.
                SetWindowLongA(window, STYLE, style(kind, wish.no_header) as i32);
                let monitor = host.monitor();
                whole_monitor_if_none(wish, host);
                let size = if kind == Kind::Window { *wish.size } else { [monitor[2] as u32, monitor[3] as u32] };
                let [x, y, width, height] = window_place(monitor, size);
                // HWND_NOTOPMOST; SWP_SHOWWINDOW, SWP_NOCOPYBITS and SWP_DRAWFRAME
                SetWindowPos(window, -2isize as Window, x, y, width, height, 0x40 | 0x100 | 0x20);
            }
            ShowCursor(0);
            SetForegroundWindow(window);
            let mut inside = [0; 4];
            GetClientRect(window, &mut inside);
            MapWindowPoints(window, null_mut(), inside.as_mut_ptr().cast(), 2);
            ClipCursor(&inside);
        }

        /// `DestroyDevice`
        pub unsafe fn close(&mut self, host: &Host) -> Done {
            self.let_go();
            release!(self.base_zb, host, "refCount:pBaseZB");
            release!(self.base_rt, host, "refCount:pBaseRT");
            self.change_monitor(false);
            self.let_go();
            *chain_of_window() = None;
            release!(self.context);
            release!(self.device, host, "DeviceREF:");
            release!(self.annotation);
            release!(self.output, host, "refCount:m_pOutput");
            release!(self.adapter, host, "refCount:m_pAdapter");
            release!(self.factory, host, "refCount:m_pFactory");
            Ok(())
        }

        /// `OnAppActivate` and `OnAppDeactivate` in full screen: Alt+Tab
        pub unsafe fn activate(&mut self, active: bool, wish: &Wish, host: &Host) -> Done {
            if active {
                ShowWindow(self.window, 9); // SW_RESTORE
            }
            self.change_monitor(active);
            self.let_go();
            if !wish.old {
                release!(self.base_zb, host, "refCount:pBaseZB");
                release!(self.base_rt, host, "refCount:pBaseRT");
            }
            self.resize_buffers();
            self.make_views(host)?;
            if !active {
                ShowWindow(self.window, 6); // SW_MINIMIZE
            }
            Ok(())
        }

        /// `SwitchOutputMonitor`. False if it is no monitor or belongs to another graphics card.
        pub unsafe fn switch_monitor(&mut self, monitor: Monitor, window: Window, wish: &Wish, host: &Host, chosen: unsafe extern "C" fn(Monitor)) -> bool {
            let mut info: MonitorInfo = core::mem::zeroed();
            info.size = size_of::<MonitorInfo>() as u32;
            if GetMonitorInfoA(monitor, &mut info) == 0 {
                host.log("! vid_monitor: GetMonitorInfoA failed for target monitor");
                return false;
            }
            let Some(output) = output_of(self.adapter, monitor) else {
                host.log("! vid_monitor: target monitor is not on the current adapter, restart to apply");
                return false;
            };
            chosen(monitor);
            let kind = wish.kind();
            if kind == Kind::Fullscreen {
                self.change_monitor(false);
            }
            release!(self.output);
            self.output = output;
            let known = sizes(&modes(output, RGBA8));
            (host.set_sizes)(known.as_ptr(), known.len() as u32);

            let [left, top, right, bottom] = info.whole;
            let place = [left, top, right - left, bottom - top];
            let (size, [x, y]) = on_other_monitor(place, kind, *wish.size, &known);
            *wish.size = size;
            // HWND_TOP; SWP_FRAMECHANGED and SWP_NOCOPYBITS
            SetWindowPos(window, null_mut(), x, y, size[0] as i32, size[1] as i32, 0x20 | 0x100);
            host.log(&format!("* vid_monitor: output swapped, final mode {}x{}", size[0], size[1]));
            true
        }
    }

    unsafe fn whole_monitor_if_none(wish: &Wish, host: &Host) {
        if (*wish.size).contains(&0) {
            let [_, _, width, height] = host.monitor();
            *wish.size = [width as u32, height as u32];
        }
    }

    /// `FindOutputOnCurrentAdapter`
    unsafe fn output_of(adapter: Adapter1, monitor: Monitor) -> Option<Output> {
        if adapter.is_none() || monitor.is_null() {
            return None;
        }
        for number in 0.. {
            let mut output = Output::NONE;
            if adapter.EnumOutputs(number, &mut output) == NOT_FOUND {
                break;
            }
            let mut about: OutputDesc = core::mem::zeroed();
            if output.GetDesc(&mut about) >= 0 && about.monitor == monitor {
                return Some(output);
            }
            output.Release();
        }
        None
    }

    /// The picture of the window, as long as there is one
    static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
    /// For who wants to copy it
    pub(in crate::gpu::vulkan) fn window_picture() -> Object {
        WINDOW.load(Relaxed)
    }

    /// Whether there is a graphics card with Vulkan
    unsafe fn is_supported(log: impl Fn(&str)) -> bool {
        match gpu::is_supported() {
            Ok(()) => true,
            Err(e) => {
                log(&format!("* Vulkan can't be used: {e}"));
                false
            }
        }
    }

    // ---- C interface, only for rigs: xr_rs_screen.h of oracle/common/last_layers.sh
    //
    // Safety, for all of these: the pointers are to the part of `HW` that is `HWState` and to what the header says, and
    // it is the thread of the window that calls. Where something fails that must not, the engine is told and the rest is left out.

    /// # Safety
    /// `log` must take a string.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_supported(log: unsafe extern "C" fn(*const c_char)) -> bool {
        is_supported(|text| log(CString::new(text).unwrap_or_default().as_ptr()))
    }
    /// # Safety
    /// See above
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_open(screen: *mut Screen, host: &Host) {
        let _ = (*screen).open(&Wish::now(host), host);
    }
    /// # Safety
    /// See above
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_reset(screen: *mut Screen, window: Window, host: &Host) {
        let _ = (*screen).reset(window, &Wish::now(host), host);
    }
    /// # Safety
    /// See above
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_close(screen: *mut Screen, host: &Host) {
        let _ = (*screen).close(host);
    }
    /// # Safety
    /// See above. There must be a picture in full screen.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_activate(screen: *mut Screen, active: bool, host: &Host) {
        let _ = (*screen).activate(active, &Wish::now(host), host);
    }
    /// # Safety
    /// See above
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_switch(
        screen: *mut Screen,
        monitor: Monitor,
        window: Window,
        host: &Host,
        chosen: unsafe extern "C" fn(Monitor),
    ) -> bool {
        (*screen).switch_monitor(monitor, window, &Wish::now(host), host, chosen)
    }
    /// `Present`: shows what was drawn
    ///
    /// # Safety
    /// See above
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_present(screen: *const Screen) -> Answer {
        let _ = screen;
        let waits = psDeviceFlags.get() & flags::rsVSync != 0;
        match chain_of_window().as_mut().map(|chain| chain.show(window_picture(), waits)) {
            Some(Err(e)) => e.code().0,
            _ => 0,
        }
    }
    /// Asks whether the graphics card is still there, without showing anything: 0 yes, 1 lost, 2 must be reset
    ///
    /// # Safety
    /// See above
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_state(screen: *const Screen) -> u32 {
        let _ = screen;
        gpu().lost().is_some() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: u32, height: u32, rate: u32) -> Mode {
        Mode { width, height, rate: Rate { numerator: rate, denominator: 1000 }, ..Default::default() }
    }

    #[test]
    fn the_highest_rate_of_the_size() {
        let modes = [mode(800, 600, 200_000), mode(1920, 1080, 59_940), mode(1920, 1080, 144_000), mode(1920, 1080, 119_880)];
        assert_eq!(best_rate(&modes, [1920, 1080]), (modes[2].rate, 144.0));
        assert_eq!(best_rate(&modes[..2], [1920, 1080]), (RATE_60, 60.0));
        assert_eq!(best_rate(&[], [1920, 1080]), (RATE_60, 60.0));
    }

    #[test]
    fn every_size_once() {
        let modes = [mode(640, 480, 60_000), mode(800, 600, 60_000), mode(1920, 1080, 60_000), mode(800, 600, 75_000)];
        assert_eq!(sizes(&modes), [[800, 600], [1920, 1080]]);
    }

    #[test]
    fn windows_in_the_middle_of_their_monitor() {
        assert_eq!(window_place([1920, 0, 2560, 1440], [1280, 720]), [2560, 360, 1280, 720]);
        // Larger than the monitor
        assert_eq!(window_place([0, 0, 1280, 720], [1921, 1081]), [-320, -180, 1920, 1080]);
        assert_eq!(on_other_monitor([1920, 0, 2560, 1440], Kind::Window, [1280, 720], &[[1280, 720]]), ([1280, 720], [2560, 360]));
        assert_eq!(on_other_monitor([1920, 0, 2560, 1440], Kind::Window, [1280, 720], &[]), ([2560, 1440], [1920, 0]));
        assert_eq!(on_other_monitor([1920, 0, 2560, 1440], Kind::Fullscreen, [1280, 720], &[[1280, 720]]), ([2560, 1440], [1920, 0]));
    }
}

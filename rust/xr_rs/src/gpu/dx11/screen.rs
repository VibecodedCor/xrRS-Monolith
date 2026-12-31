//! The window, the graphics card and the pictures that go to the monitor: `CHW` of `dx10HW.cpp`.
//!
//! The first half decides, without calling anything: which size, which rate, where the window goes. The second half,
//! only on Windows, does it. C++ keeps `HW`, and [`Screen`] is the part of it that Rust fills.

use super::context::Object;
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
    /// `D3D_FEATURE_LEVEL_11_0`
    pub fn can_tessellate(&self) -> bool {
        self.feature_level >= 0xB000
    }
    /// What the driver says of the graphics card
    /// # Safety
    /// The card is there.
    pub unsafe fn card(&self) -> Option<AdapterDesc> {
        // SAFETY: only numbers
        let mut desc = core::mem::zeroed();
        (self.adapter.GetDesc(&mut desc) >= 0).then_some(desc)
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
    /// `-dxgi-dbg`
    debug_layer: bool,
    /// `-no_dialog_header`
    no_header: bool,
}

/// `D3D11CreateDevice`
type CreateDevice = unsafe extern "system" fn(Object, u32, *mut c_void, u32, *const u32, u32, u32, *mut Any, *mut u32, *mut Any) -> Answer;

/// `XrRsScreenHost`: the engine
#[repr(C)]
pub struct Host {
    /// `CreateDXGIFactory2` and `D3D11CreateDevice`, as the renderer is linked with them: Streamline has them too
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
        buffers: 2,
        // DXGI_SWAP_EFFECT_FLIP_DISCARD: HDR needs it, and it is faster in a window
        swap_effect: 4,
        alpha: 3, // DXGI_ALPHA_MODE_IGNORE
        flags: chain_flags(tearing),
        ..Default::default()
    }
}
fn chain_flags(tearing: bool) -> u32 {
    if tearing { ALLOW_MODE_SWITCH | ALLOW_TEARING } else { ALLOW_MODE_SWITCH }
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
    use super::*;
    use crate::windows_api::{FreeLibrary, GetProcAddress, LoadLibraryA};
    use core::ptr::{null, null_mut};
    use std::ffi::CString;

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
    }

    /// `MONITORINFO`
    #[repr(C)]
    struct MonitorInfo {
        size: u32,
        whole: [i32; 4],
        work: [i32; 4],
        flags: u32,
    }

    /// Something that must not fail did. The engine has been told.
    pub struct Failed;
    type Done = Result<(), Failed>;

    const HARDWARE: u32 = 1; // D3D_DRIVER_TYPE_HARDWARE
    const SDK_VERSION: u32 = 7;
    const LEVEL_11_0: u32 = 0xB000;
    const LEVEL_11_1: u32 = 0xB100;
    const NOT_FOUND: Answer = 0x887A_0002_u32 as i32; // DXGI_ERROR_NOT_FOUND
    const HDR10: u32 = 12; // DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
    const SRGB: u32 = 0; // DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709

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

            let levels = [LEVEL_11_1, LEVEL_11_0];
            // D3D11_CREATE_DEVICE_BGRA_SUPPORT and _DEBUG. The messages of the latter are for a debugger or DebugView.
            let flags = if wish.debug_layer { 0x20 | 2 } else { 0x20 };
            let (mut device, mut context) = (Any::NONE, Any::NONE);
            let answer = (host.create_device)(null_mut(), HARDWARE, null_mut(), flags, levels.as_ptr(), 2, SDK_VERSION, &mut device, &mut self.feature_level, &mut context);
            host.check(answer, c"D3D11CreateDevice")?;
            host.check(device.QueryInterface(&id::DEVICE1, (&raw mut self.device).cast()), c"ID3D11Device1")?;
            host.check(context.QueryInterface(&id::CONTEXT1, (&raw mut self.context).cast()), c"ID3D11DeviceContext1")?;
            device.Release();
            context.Release();

            let answer = self.factory.CreateSwapChainForHwnd(self.device.0, self.window, &self.chain, &self.fullscreen, Output::NONE, &mut self.swap_chain);
            host.check(answer, c"CreateSwapChainForHwnd")?;
            self.set_colors(wish.hdr10, host)?;
            host.check(self.context.QueryInterface(&id::ANNOTATION, (&raw mut self.annotation).cast()), c"ID3DUserDefinedAnnotation")?;
            (host.made)();
            show_count(self.device.0, host, "* CREATE: DeviceREF:");

            if wish.old {
                host.log("* dxgi-old enabled");
                self.make_views(host)?;
            }
            host.log(&format!("*     Texture memory: {} M", (about.video_memory / (1024 * 1024)) as i32));
            // The pictures have the size of the window only after a reset.
            if wish.old { self.place_window(self.window, wish, host) } else { self.reset(self.window, wish, host)? }
            self.fill_sizes(host);
            Ok(())
        }
        /// What the numbers of a picture mean: HDR10 or as ever
        unsafe fn set_colors(&self, hdr10: bool, host: &Host) -> Done {
            let mut chain = SwapChain3::NONE;
            host.check(self.swap_chain.QueryInterface(&id::SWAP_CHAIN3, (&raw mut chain).cast()), c"IDXGISwapChain3")?;
            let mut space = SRGB;
            if hdr10 {
                let mut supported = 0;
                host.check(chain.CheckColorSpaceSupport(HDR10, &mut supported), c"CheckColorSpaceSupport")?;
                if supported & 1 != 0 {
                    space = HDR10;
                } else {
                    host.log("HDR10 color space unsupported, failed to enable HDR10 output");
                }
            }
            host.check(chain.SetColorSpace1(space), c"SetColorSpace1")?;
            chain.Release();
            Ok(())
        }

        /// `UpdateViews`: the picture that is drawn into, and its depth
        unsafe fn make_views(&mut self, host: &Host) -> Done {
            let mut picture = Any::NONE;
            host.check(self.swap_chain.GetBuffer(0, &id::TEXTURE_2D, (&raw mut picture).cast()), c"GetBuffer")?;
            let answer = self.device.CreateRenderTargetView(picture.0, null(), (&raw mut self.base_rt).cast());
            picture.Release();
            host.check(answer, c"CreateRenderTargetView")?;
            let desc = Texture2dDesc {
                width: self.chain.width,
                height: self.chain.height,
                mips: 1,
                slices: 1,
                format: 45, // DXGI_FORMAT_D24_UNORM_S8_UINT
                samples: [1, 0],
                bind: 0x40, // D3D11_BIND_DEPTH_STENCIL
                ..Default::default()
            };
            let mut depth = Any::NONE;
            host.check(self.device.CreateTexture2D(&desc, null(), (&raw mut depth).cast()), c"CreateTexture2D")?;
            host.check(self.device.CreateDepthStencilView(depth.0, null(), (&raw mut self.base_zb).cast()), c"CreateDepthStencilView")?;
            depth.Release();
            Ok(())
        }
        unsafe fn resize_buffers(&self, flags: u32) {
            let c = &self.chain;
            self.swap_chain.ResizeBuffers(c.buffers, c.width, c.height, c.format, flags);
        }

        /// `Reset`: another size, or from a window to full screen and back
        pub unsafe fn reset(&mut self, window: Window, wish: &Wish, host: &Host) -> Done {
            let windowed = wish.kind() != Kind::Fullscreen;
            self.fullscreen.windowed = windowed as i32;
            if !windowed {
                ShowWindow(window, 1); // SW_SHOWNORMAL
                SetForegroundWindow(window);
            }
            self.swap_chain.SetFullscreenState(!windowed as i32, if windowed { Output::NONE } else { self.output });
            self.choose_size(wish, host);
            self.choose_rate(wish);
            let mode = Mode { width: self.chain.width, height: self.chain.height, format: self.chain.format, rate: self.fullscreen.rate, ..Default::default() };
            self.swap_chain.ResizeTarget(&mode);
            show_count(self.base_zb.0, host, "refCount:pBaseZB");
            show_count(self.base_rt.0, host, "refCount:pBaseRT");
            release!(self.base_zb);
            release!(self.base_rt);
            self.resize_buffers(chain_flags(self.tearing));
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
        pub unsafe fn close(&mut self, wish: &Wish, host: &Host) -> Done {
            release!(self.base_zb, host, "refCount:pBaseZB");
            release!(self.base_rt, host, "refCount:pBaseRT");
            // The pictures can only go in a window.
            if self.fullscreen.windowed == 0 {
                self.swap_chain.SetFullscreenState(0, Output::NONE);
                if wish.old {
                    self.resize_buffers(ALLOW_MODE_SWITCH);
                    self.make_views(host)?;
                }
            }
            release!(self.swap_chain, host, "refCount:m_pSwapChain");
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
            self.swap_chain.SetFullscreenState(active as i32, if active { self.output } else { Output::NONE });
            if !wish.old {
                release!(self.base_zb, host, "refCount:pBaseZB");
                release!(self.base_rt, host, "refCount:pBaseRT");
            }
            self.resize_buffers(chain_flags(self.tearing));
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
                self.swap_chain.SetFullscreenState(0, Output::NONE); // it may refuse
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

    /// Whether there is a graphics card with Direct3D 11.0. Tried with the system's own library, not with what the renderer is
    /// linked with, for Streamline is not started yet.
    unsafe fn is_supported(log: impl Fn(&str)) -> bool {
        let library = LoadLibraryA(c"d3d11.dll".as_ptr().cast());
        if library.is_null() {
            log("* DX11: failed to load d3d11.dll");
            return false;
        }
        let create = GetProcAddress(library, c"D3D11CreateDevice".as_ptr().cast());
        let is_there = if create.is_null() {
            log("* DX11: failed to get address of D3D11CreateDevice");
            false
        } else {
            let create = core::mem::transmute::<*mut c_void, CreateDevice>(create);
            let (mut device, mut context, mut level) = (Any::NONE, Any::NONE, 0);
            let answer = create(null_mut(), HARDWARE, null_mut(), 0, &LEVEL_11_0, 1, SDK_VERSION, &mut device, &mut level, &mut context);
            if answer < 0 {
                log(&format!("* D3D11: device creation failed with hr=0x{answer:08x}"));
            }
            for object in [context, device].into_iter().filter(|o| !o.is_none()) {
                object.Release();
            }
            answer >= 0
        };
        FreeLibrary(library);
        is_there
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
        let _ = (*screen).close(&Wish::now(host), host);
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
        let s = &*screen;
        let wait = psDeviceFlags.get() & flags::rsVSync != 0;
        let tearing = s.fullscreen.windowed != 0 && !wait && s.tearing;
        s.swap_chain.Present(wait as u32, if tearing { 0x200 } else { 0 }) // DXGI_PRESENT_ALLOW_TEARING
    }
    /// Asks whether the graphics card is still there, without showing anything: 0 yes, 1 lost, 2 must be reset
    ///
    /// # Safety
    /// See above
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_state(screen: *const Screen) -> u32 {
        match (*screen).swap_chain.Present(0, 1) as u32 {
            0x887A_0005 => 1, // DXGI_ERROR_DEVICE_REMOVED
            0x887A_0007 => 2, // DXGI_ERROR_DEVICE_RESET
            _ => 0,
        }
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

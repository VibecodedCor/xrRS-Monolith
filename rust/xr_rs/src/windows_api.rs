//! The functions of Windows that Rust calls itself, written down by hand from Microsoft's
//! documentation. The game's final link finds them in the libraries that its C++ uses anyway.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
//!
//! Elsewhere than on Windows, in the tests and the rigs, each is looked up by its name in the program
//! when it is called. So a rig only has to define those that its piece needs (`extern "C"`, linked with
//! `-rdynamic`), and nothing else has to know of them.
//!
//! Any of them may call our window's procedure before it returns, and with it the whole game.

use core::ffi::c_void;

pub type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// `MSG`
#[repr(C)]
pub struct Message {
    pub window: Handle,
    pub what: u32,
    pub w: usize,
    pub l: isize,
    pub time: u32,
    pub place: Point,
    pub private: u32,
}

/// `WNDPROC`
pub type Procedure = unsafe extern "system-unwind" fn(window: Handle, what: u32, w: usize, l: isize) -> isize;

/// `WNDCLASSA`
#[repr(C)]
pub struct WindowClass {
    pub style: u32,
    pub procedure: Procedure,
    pub class_extra: i32,
    pub window_extra: i32,
    pub module: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu: *const u8,
    pub name: *const u8,
}

/// `MONITORINFO`
#[repr(C)]
#[derive(Default)]
pub struct MonitorInfo {
    pub size: u32,
    pub monitor: Rect,
    pub work: Rect,
    pub flags: u32,
}

/// `MONITORINFOEXA`
#[repr(C)]
#[derive(Default)]
pub struct NamedMonitorInfo {
    pub info: MonitorInfo,
    /// Such as `\\.\DISPLAY1`
    pub name: [u8; 32],
}

/// `MONITORENUMPROC`
pub type EachMonitor = unsafe extern "system-unwind" fn(monitor: Handle, drawing: Handle, place: *mut Rect, with: isize) -> i32;

/// `DISPLAYCONFIG_PATH_INFO`: from a picture to a screen
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DisplayPath {
    pub source_adapter: [u32; 2],
    pub source: u32,
    pub source_others: [u32; 2],
    pub target_adapter: [u32; 2],
    pub target: u32,
    pub target_others: [u32; 10],
}

/// `DISPLAYCONFIG_MODE_INFO`, of which nobody reads anything
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DisplayPathMode([u64; 8]);

/// `DISPLAYCONFIG_DEVICE_INFO_HEADER`
#[repr(C)]
#[derive(Default)]
pub struct DisplayQuestion {
    pub what: u32,
    pub size: u32,
    pub adapter: [u32; 2],
    pub id: u32,
}

/// `DISPLAYCONFIG_SOURCE_DEVICE_NAME`
#[repr(C)]
#[derive(Default)]
pub struct DisplaySourceName {
    pub question: DisplayQuestion,
    pub name: [u16; 32],
}

/// `DISPLAYCONFIG_TARGET_DEVICE_NAME`
#[repr(C)]
pub struct DisplayTargetName {
    pub question: DisplayQuestion,
    pub flags: u32,
    /// `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY`
    pub connector: u32,
    pub maker: u16,
    pub product: u16,
    pub connector_number: u32,
    pub name: [u16; 64],
    pub path: [u16; 128],
}

/// `GUID`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

/// `DEVPROPKEY`
#[repr(C)]
pub struct PropertyKey {
    pub group: Guid,
    pub number: u32,
}

const _: () = assert!(size_of::<NamedMonitorInfo>() == 72 && size_of::<DisplayPath>() == 72 && size_of::<DisplayPathMode>() == 64);
const _: () = assert!(size_of::<DisplaySourceName>() == 84 && size_of::<DisplayTargetName>() == 420 && size_of::<PropertyKey>() == 20);

/// `DEVMODEA`, as far as somebody looks at it
#[repr(C)]
pub struct DisplayMode {
    pub name: [u8; 32],
    pub versions: [u16; 2],
    pub size: u16,
    pub extra: u16,
    pub others: [u32; 20],
    pub frequency: u32,
    pub rest: [u32; 8],
}

const _: () = assert!(size_of::<Message>() == 48 && size_of::<WindowClass>() == 72 && size_of::<MonitorInfo>() == 40 && size_of::<DisplayMode>() == 156);

/// `BITMAPINFOHEADER`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct BitmapHeader {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub bits: u16,
    pub compression: u32,
    pub image_size: u32,
    pub per_meter: [i32; 2],
    pub colors: [u32; 2],
}

/// `AVIFILEINFOA`
#[repr(C)]
#[derive(Default)]
pub struct AviInfo {
    pub most_bytes: u32,
    pub flags: u32,
    pub can: u32,
    pub streams: u32,
    pub buffer: u32,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub rate: u32,
    pub length: u32,
    pub edits: u32,
    pub kind: [[u32; 8]; 2],
}

const _: () = assert!(size_of::<BitmapHeader>() == 40 && size_of::<AviInfo>() == 108);

pub const ICDECOMPRESS_NOTKEYFRAME: u32 = 0x0800_0000;
pub const ICDECOMPRESS_NULLFRAME: u32 = 0x1000_0000;
pub const ICDECOMPRESS_PREROLL: u32 = 0x2000_0000;
pub const ICDECOMPRESS_HURRYUP: u32 = 0x8000_0000;

macro_rules! functions {
    ($($library:literal { $(fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)?;)* })*) => {$(
        #[cfg(windows)]
        #[link(name = $library)]
        #[allow(non_snake_case)]
        extern "system-unwind" {
            $(pub fn $name($($arg: $type),*) $(-> $result)?;)*
        }
        $(
            /// # Safety
            /// As Microsoft says.
            #[cfg(not(windows))]
            #[allow(non_snake_case, clippy::too_many_arguments)]
            pub unsafe fn $name($($arg: $type),*) $(-> $result)? {
                let f: unsafe extern "C-unwind" fn($($type),*) $(-> $result)? =
                    unsafe { core::mem::transmute($crate::windows_api::stand_in(concat!(stringify!($name), "\0"))) };
                unsafe { f($($arg),*) }
            }
        )*
    )*};
}

pub(crate) fn this_thread() -> u32 {
    #[cfg(windows)]
    unsafe {
        GetCurrentThreadId()
    }
    #[cfg(not(windows))]
    0
}

/// The function of that name in the test program
#[cfg(not(windows))]
pub(crate) fn stand_in(name: &str) -> *mut c_void {
    extern "C" {
        fn dlsym(library: *mut c_void, name: *const u8) -> *mut c_void;
    }
    // The memory of the engine works in unit tests too.
    #[cfg(test)]
    let name = match name {
        "_aligned_malloc\0" => {
            extern "C" fn aligned(size: usize, alignment: usize) -> *mut c_void {
                extern "C" {
                    fn aligned_alloc(alignment: usize, size: usize) -> *mut c_void;
                }
                unsafe { aligned_alloc(alignment, size.next_multiple_of(alignment)) }
            }
            return aligned as *mut c_void;
        }
        "_aligned_free\0" => "free\0",
        "QueryPerformanceCounter\0" => {
            extern "C" fn no_time(to: &mut u64) -> i32 {
                *to = 0;
                1
            }
            return no_time as *mut c_void;
        }
        name => name,
    };
    let f = unsafe { dlsym(core::ptr::null_mut(), name.as_ptr()) };
    assert!(!f.is_null(), "the rig has no {}", name.trim_end_matches('\0'));
    f
}

pub(crate) use functions;

functions! {
    "kernel32" {
        fn GetModuleHandleA(name: *const u8) -> Handle;
        fn WideCharToMultiByte(page: u32, flags: u32, from: *const u16, count: i32, to: *mut u8, size: i32, instead: *const u8, used: *mut i32) -> i32;
        fn GetModuleFileNameA(module: Handle, to: *mut u8, size: u32) -> u32;
        fn LoadLibraryA(name: *const u8) -> Handle;
        fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
        fn GetModuleHandleW(name: *const u16) -> Handle;
        fn GetModuleFileNameW(module: Handle, to: *mut u16, size: u32) -> u32;
        fn GetFileAttributesA(name: *const u8) -> u32;
        fn CreateDirectoryA(name: *const u8, security: *const c_void) -> i32;
        fn FreeLibrary(module: Handle) -> i32;
        fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
        fn GetCommandLineA() -> *const u8;
        fn GetLastError() -> u32;
        fn CloseHandle(what: Handle) -> i32;
        fn CreateMutexA(security: *mut c_void, mine: i32, name: *const u8) -> Handle;
        fn IsDebuggerPresent() -> i32;
        fn GetProcessHeap() -> Handle;
        fn HeapSetInformation(heap: Handle, what: i32, value: *const c_void, size: usize) -> i32;
        fn SetLastError(error: u32);
        fn FormatMessageA(flags: u32, from: *const c_void, what: u32, language: u32, to: *mut u8, size: u32, with: *mut c_void) -> u32;
        fn GetModuleHandleExA(flags: u32, name: *const u8, to: *mut Handle) -> i32;
        fn RtlLookupFunctionEntry(place: u64, base: *mut u64, history: *mut c_void) -> *mut c_void;
        fn RtlVirtualUnwind(kind: u32, base: u64, place: u64, function: *mut c_void, registers: *mut c_void, data: *mut *mut c_void, frame: *mut u64, saved: *mut c_void) -> *mut c_void;
        fn GetLocalTime(to: *mut [u16; 8]);
        fn CreateFileA(name: *const u8, how: u32, share: u32, security: *const c_void, new: u32, flags: u32, like: Handle) -> Handle;
        fn GetCurrentProcess() -> Handle;
        fn GetLogicalProcessorInformationEx(kind: u32, to: *mut c_void, size: *mut u32) -> i32;
        fn GetSystemCpuSetInformation(to: *mut c_void, size: u32, given: *mut u32, process: Handle, flags: u32) -> i32;
        fn GetActiveProcessorGroupCount() -> u16;
        fn GetProcessAffinityMask(process: Handle, its: *mut usize, all: *mut usize) -> i32;
        fn SetProcessAffinityMask(process: Handle, to: usize) -> i32;
        fn QueryPerformanceFrequency(to: *mut u64) -> i32;
        fn QueryPerformanceCounter(to: *mut u64) -> i32;
        fn GetCurrentProcessId() -> u32;
        fn MultiByteToWideChar(page: u32, flags: u32, from: *const u8, count: i32, to: *mut u16, size: i32) -> i32;
        fn Sleep(milliseconds: u32);
        fn GetCurrentThreadId() -> u32;
        fn CreateThread(security: *mut c_void, stack: usize, work: unsafe extern "system-unwind" fn(*mut c_void) -> u32, with: *mut c_void, flags: u32, id: *mut u32) -> Handle;
        fn WaitForSingleObject(what: Handle, milliseconds: u32) -> u32;
        fn TerminateProcess(process: Handle, code: u32) -> i32;
        fn DebugBreak();
        fn GlobalAlloc(flags: u32, size: usize) -> Handle;
        fn GlobalLock(memory: Handle) -> *mut u8;
        fn GlobalUnlock(memory: Handle) -> i32;
        fn GetLocaleInfoA(locale: u32, what: u32, to: *mut u8, size: i32) -> i32;
    }
    "cfgmgr32" {
        fn CM_Get_Device_Interface_PropertyW(path: *const u16, key: *const PropertyKey, kind: *mut u32, to: *mut u8, size: *mut u32, flags: u32) -> u32;
        fn CM_Locate_DevNodeW(to: *mut u32, name: *const u16, flags: u32) -> u32;
        fn CM_Get_DevNode_PropertyW(node: u32, key: *const PropertyKey, kind: *mut u32, to: *mut u8, size: *mut u32, flags: u32) -> u32;
    }
    "winmm" {
        fn timeGetTime() -> u32;
    }
    "gdi32" {
        fn GetStockObject(which: i32) -> Handle;
    }
    "user32" {
        fn PostQuitMessage(code: i32);
        fn RegisterClassA(class: *const WindowClass) -> u16;
        fn AdjustWindowRect(rect: *mut Rect, style: u32, menu: i32) -> i32;
        fn CreateWindowExA(extra: u32, class: *const u8, name: *const u8, style: u32, x: i32, y: i32, width: i32, height: i32, parent: Handle, menu: Handle, module: Handle, with: *mut c_void) -> Handle;
        fn DefWindowProcA(window: Handle, what: u32, w: usize, l: isize) -> isize;
        fn LoadIconA(module: Handle, name: *const u8) -> Handle;
        fn LoadCursorA(module: Handle, name: *const u8) -> Handle;
        fn PeekMessageA(to: *mut Message, window: Handle, first: u32, last: u32, how: u32) -> i32;
        fn TranslateMessage(message: *const Message) -> i32;
        fn DispatchMessageA(message: *const Message) -> isize;
        fn GetClientRect(window: Handle, to: *mut Rect) -> i32;
        fn GetWindowRect(window: Handle, to: *mut Rect) -> i32;
        fn GetDesktopWindow() -> Handle;
        fn MapWindowPoints(from: Handle, to: Handle, points: *mut Point, count: u32) -> i32;
        fn MessageBoxA(owner: Handle, text: *const u8, title: *const u8, how: u32) -> i32;
        fn ShowWindow(window: Handle, how: i32) -> i32;
        fn GetActiveWindow() -> Handle;
        fn GetTopWindow(of: Handle) -> Handle;
        fn SetWindowLongPtrA(window: Handle, what: i32, to: isize) -> isize;
        fn SetActiveWindow(window: Handle) -> Handle;
        fn SetForegroundWindow(window: Handle) -> i32;
        fn IsIconic(window: Handle) -> i32;
        fn DisableProcessWindowsGhosting();
        fn ShowCursor(show: i32) -> i32;
        fn ClipCursor(to: *const Rect) -> i32;
        fn GetCursorPos(to: *mut Point) -> i32;
        fn SetCursorPos(x: i32, y: i32) -> i32;
        fn ScreenToClient(window: Handle, point: *mut Point) -> i32;
        fn ClientToScreen(window: Handle, point: *mut Point) -> i32;
        fn SendMessageA(window: Handle, what: u32, w: usize, l: isize) -> isize;
        fn GetSystemMetrics(which: i32) -> i32;
        fn GetKeyState(key: i32) -> i16;
        fn GetKeyboardLayout(thread: u32) -> Handle;
        fn ActivateKeyboardLayout(layout: Handle, flags: u32) -> Handle;
        fn MapVirtualKeyExA(code: u32, how: u32, layout: Handle) -> u32;
        fn ToUnicodeEx(key: u32, scan: u32, held: *const u8, to: *mut u16, size: i32, flags: u32, layout: Handle) -> i32;
        fn OpenClipboard(window: Handle) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(kind: u32, memory: Handle) -> Handle;
        fn GetClipboardData(kind: u32) -> Handle;
        fn MonitorFromPoint(point: Point, how: u32) -> Handle;
        fn EnumDisplayMonitors(drawing: Handle, inside: *const Rect, each: EachMonitor, with: isize) -> i32;
        fn GetDisplayConfigBufferSizes(which: u32, paths: *mut u32, modes: *mut u32) -> i32;
        fn QueryDisplayConfig(which: u32, path_count: *mut u32, paths: *mut DisplayPath, mode_count: *mut u32, modes: *mut DisplayPathMode, topology: *mut u32) -> i32;
        fn DisplayConfigGetDeviceInfo(question: *mut DisplayQuestion) -> i32;
        fn MonitorFromWindow(window: Handle, flags: u32) -> Handle;
        fn GetMonitorInfoA(monitor: Handle, to: *mut MonitorInfo) -> i32;
        fn CreateDialogParamA(module: Handle, name: *const u8, parent: Handle, procedure: Procedure, with: isize) -> Handle;
        fn GetDlgItem(dialog: Handle, which: i32) -> Handle;
        fn SetWindowPos(window: Handle, behind: Handle, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
        fn UpdateWindow(window: Handle) -> i32;
        fn DestroyWindow(window: Handle) -> i32;
        fn SystemParametersInfoA(what: u32, number: u32, value: *mut c_void, flags: u32) -> i32;
        fn EnumDisplaySettingsA(device: *const u8, which: u32, to: *mut DisplayMode) -> i32;
    }
    "dinput8" {
        fn DirectInput8Create(module: Handle, version: u32, face: *const [u8; 16], to: *mut *mut c_void, outer: *mut c_void) -> i32;
    }
    "ole32" {
        fn CoInitializeEx(_reserved: *mut c_void, how: u32) -> i32;
        fn CoCreateInstance(class: *const [u8; 16], outer: *mut c_void, how: u32, face: *const [u8; 16], to: *mut *mut c_void) -> i32;
    }
    "vfw32" {
        fn AVIFileInit();
        fn AVIFileOpenA(to: *mut *mut c_void, name: *const u8, how: u32, class: *const c_void) -> i32;
        fn AVIFileInfoA(film: *mut c_void, to: *mut AviInfo, size: i32) -> i32;
        fn AVIFileRelease(film: *mut c_void) -> u32;
        fn ICLocate(kind: u32, name: u32, packed: *mut BitmapHeader, picture: *mut BitmapHeader, how: u16) -> Handle;
        fn ICSendMessage(codec: Handle, what: u32, one: usize, two: usize) -> isize;
        fn ICDecompress(codec: Handle, flags: u32, packed: *mut BitmapHeader, data: *mut c_void, picture: *mut BitmapHeader, to: *mut c_void) -> u32;
        fn ICClose(codec: Handle) -> isize;
    }
}

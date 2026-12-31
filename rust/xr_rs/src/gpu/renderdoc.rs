//! RenderDoc, a program that records everything the graphics card is told in a frame: with `-renderdoc`, or if it started the game
//! itself. The commands `rdoc_capture`, `rdoc_open` and `rdoc_overlay`. C++ side: `src/xrEngine/renderdoc_integration.h`.
//!
//! X-Ray Monolith had this in `renderdoc_integration.cpp`. What RenderDoc offers is in `src/xrEngine/renderdoc_app.h` (MIT License,
//! Copyright (c) 2015-2026 Baldur Karlsson).

use crate::file_system::open::folders;
use crate::windows_api::*;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

const NEWEST: u32 = 10700;
/// It says 1 only for a version that it has. The oldest one here is the first that takes several frames.
const VERSIONS: [u32; 5] = [NEWEST, 10600, 10500, 10400, 10100];
const CAN_SHOW_ITS_WINDOW: u32 = 10500;
const OVERLAY_ON: u32 = 1;
const OVERLAY_USUAL: u32 = 0xF;

/// Its functions. An older version has fewer.
#[derive(Clone, Copy)]
struct Api(*const *const c_void);
macro_rules! functions {
    ($($number:literal $name:ident($($arg:ident: $kind:ty),*) $(-> $result:ty)?;)*) => {
        impl Api {$(
            /// SAFETY: its version has this one.
            unsafe fn $name(self, $($arg: $kind),*) $(-> $result)? {
                let call: unsafe extern "C" fn($($kind),*) $(-> $result)? = core::mem::transmute(*self.0.add($number));
                call($($arg),*)
            }
        )*}
    };
}
functions! {
    0 version(major: &mut c_int, minor: &mut c_int, patch: &mut c_int);
    1 set_option(option: u32, to: u32) -> c_int;
    3 option(option: u32) -> u32;
    7 overlay() -> u32;
    8 mask_overlay(and: u32, or: u32);
    10 unload_crash_handler();
    11 set_path(template: *const c_char);
    13 captures() -> u32;
    14 capture(number: u32, name: *mut u8, len: &mut u32, time: &mut u64) -> u32;
    15 trigger();
    16 is_connected() -> u32;
    17 launch(connect: u32, line: *const c_char) -> u32;
    18 set_window(device: *mut c_void, window: *mut c_void);
    20 is_capturing() -> u32;
    22 trigger_some(frames: u32);
    25 show() -> u32;
    28 annotate(device: *mut c_void, commands: *mut c_void, key: *const c_char, kind: u32, width: u32, value: &Value) -> u32;
}
/// `RENDERDOC_AnnotationValue`: a union of all kinds of numbers, four of each
type Value = [u64; 4];
const UINT32: u32 = 3;
const FLOAT: u32 = 6;
const STRING: u32 = 8;

static API: AtomicPtr<*const c_void> = AtomicPtr::new(null_mut());
static VERSION: AtomicU32 = AtomicU32::new(0);
/// The captures that the log knows of
static SEEN: AtomicU32 = AtomicU32::new(0);
static LATEST: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static LOG: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

fn say(line: impl Into<Vec<u8>>) {
    let log = LOG.load(Relaxed);
    if let (false, Ok(line)) = (log.is_null(), CString::new(line)) {
        // SAFETY: `begin` put it there.
        unsafe { core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const c_char)>(log)(line.as_ptr()) };
    }
}
fn api() -> Option<Api> {
    let api = API.load(Relaxed);
    (!api.is_null()).then_some(Api(api))
}
fn wanted() -> Option<Api> {
    let api = api();
    if api.is_none() {
        say("~ [RDC] renderdoc.dll is not loaded, inject with RenderDoc or launch with -renderdoc");
    }
    api
}
fn connected(api: Api) -> &'static str {
    if unsafe { api.is_connected() } == 1 { "connected" } else { "not connected" }
}

/// `XrRsRenderDocWish`
#[repr(C)]
pub struct Wish {
    log: *const c_void,
    /// The folder for captures in the one of the player, or false if there is none. `to` has room for 520.
    folder: unsafe extern "C" fn(to: *mut u8) -> bool,
    /// `-renderdoc`: also if RenderDoc did not start the game
    load: bool,
    /// `-rdoc_refall` and `-rdoc_cmdlists`
    all_resources: bool,
    all_command_lists: bool,
}
const _: () = assert!(size_of::<Wish>() == 24);

const LIBRARY: [u16; 14] = {
    let (name, mut wide, mut i) = (b"renderdoc.dll", [0; 14], 0);
    while i < name.len() {
        wide[i] = name[i] as u16;
        i += 1;
    }
    wide
};
/// The one that is there, or the one beside the program
unsafe fn library(load: bool) -> Handle {
    let there = GetModuleHandleW(LIBRARY.as_ptr());
    if !there.is_null() || !load {
        return there;
    }
    let mut path = [0u16; 260 * 4];
    let len = GetModuleFileNameW(null_mut(), path.as_mut_ptr(), path.len() as u32) as usize;
    let folder = path.get(..len).filter(|_| len < path.len()).and_then(|p| p.iter().rposition(|&c| c == b'\\' as u16));
    let Some(name) = folder.map(|end| end + 1).filter(|at| at + LIBRARY.len() <= path.len()) else {
        say("! [RDC] executable path unavailable, capture disabled");
        return null_mut();
    };
    path[name..name + LIBRARY.len()].copy_from_slice(&LIBRARY);
    const OWN_FOLDER_AND_USUAL: u32 = 0x100 | 0x1000; // LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS
    let library = LoadLibraryExW(path.as_ptr(), null_mut(), OWN_FOLDER_AND_USUAL);
    if library.is_null() {
        say(format!("~ [RDC] renderdoc.dll not loaded from the game bin folder ({}), capture disabled", GetLastError()));
    }
    library
}
/// Makes it too
unsafe fn is_folder(path: &[u8]) -> bool {
    for folder in folders(path) {
        if let Ok(name) = CString::new(folder) {
            CreateDirectoryA(name.as_ptr().cast(), null());
        }
    }
    let Ok(name) = CString::new(path) else { return false };
    let is = GetFileAttributesA(name.as_ptr().cast());
    is != u32::MAX && is & 0x10 != 0
}
/// Where captures go, and how their names begin. RenderDoc adds `_frameN.rdc`.
unsafe fn place(wish: &Wish) -> Option<Vec<u8>> {
    let mut to = [0u8; 520];
    if GetModuleFileNameA(null_mut(), to.as_mut_ptr(), to.len() as u32) == 0 {
        return None;
    }
    let program = CStr::from_bytes_until_nul(&to).map_or(&to[..], CStr::to_bytes).to_vec();
    let end = program.iter().rposition(|&c| c == b'\\')?;
    let (folder, name) = (&program[..end], &program[end + 1..]);
    let name = &name[..name.iter().rposition(|&c| c == b'.').unwrap_or(name.len())];

    let mut to = [0u8; 520];
    let of_player = (wish.folder)(to.as_mut_ptr()).then(|| CStr::from_bytes_until_nul(&to).unwrap_or_default().to_bytes().to_vec());
    let place = of_player.filter(|p| is_folder(p)).unwrap_or_else(|| {
        let beside = [folder, b"\\renderdoc\\captures\\"].concat();
        is_folder(&beside);
        say([b"~ [RDC] engine data root unusable, captures land in ", &beside[..]].concat());
        beside
    });
    Some([&place, name].concat())
}

// ---- C interface, declared in src/xrEngine/renderdoc_integration.h ------------------------------------------------
//
// SAFETY of all: RenderDoc wants to be asked by one thread at a time, as the game does.

/// With what the player asked for in the command line, and captures in the player's folder
pub(crate) unsafe fn begin_with_options() {
    unsafe extern "C" fn log(line: *const c_char) {
        crate::engine_core::say::say(core::ffi::CStr::from_ptr(line).to_bytes());
    }
    unsafe extern "C" fn folder(to: *mut u8) -> bool {
        let path = crate::file_system::game::files().path_in(c"$app_data_root$", b"renderdoc\\captures\\");
        let is_known = !path.is_empty() && path.len() < 520;
        if is_known {
            to.copy_from_nonoverlapping(path.as_ptr(), path.len());
            to.add(path.len()).write(0);
        }
        is_known
    }
    xr_rs_renderdoc_begin(&Wish {
        log: log as *const c_void,
        folder,
        load: crate::core_math::start::is_given("renderdoc"),
        all_resources: crate::core_math::start::is_given("rdoc_refall"),
        all_command_lists: crate::core_math::start::is_given("rdoc_cmdlists"),
    });
}

/// Before Direct3D. Once
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_renderdoc_begin(wish: &Wish) {
    LOG.store(wish.log.cast_mut(), Relaxed);
    let library = library(wish.load);
    if library.is_null() {
        return;
    }
    let get = GetProcAddress(library, c"RENDERDOC_GetAPI".as_ptr().cast());
    let found = VERSIONS.into_iter().filter(|_| !get.is_null()).find_map(|version| {
        let get: unsafe extern "C" fn(u32, &mut *mut *const c_void) -> c_int = core::mem::transmute(get);
        let mut api = null_mut();
        (get(version, &mut api) == 1 && !api.is_null()).then_some((version, api))
    });
    let Some((version, functions)) = found else { return say("! [RDC] API negotiation failed, capture disabled") };
    VERSION.store(version, Relaxed);
    API.store(functions, Relaxed);
    let api = Api(functions);

    api.unload_crash_handler(); // the game has its own
    for (is_wanted, option, name) in [(wish.all_resources, 8, "reference all resources"), (wish.all_command_lists, 10, "capture all command lists")] {
        if is_wanted {
            api.set_option(option, 1);
            say(format!("* [RDC] option {name} now {}", api.option(option)));
        }
    }
    let place = place(wish).unwrap_or_default();
    if let (false, Ok(place)) = (place.is_empty(), CString::new(&place[..])) {
        api.set_path(place.as_ptr());
    }
    SEEN.store(api.captures(), Relaxed);

    let (mut major, mut minor, mut patch) = (0, 0, 0);
    api.version(&mut major, &mut minor, &mut patch);
    let annotations = if version >= NEWEST { "available" } else { "unavailable" };
    say(format!("* [RDC] capture API {major}.{minor}.{patch} ready, ui {}, annotations {annotations}", connected(api)));
    say([b"* [RDC] captures land in ", &place[..], b"_frameN.rdc"].concat());
}
/// It is there.
#[no_mangle]
pub extern "C" fn xr_rs_renderdoc_is_there() -> bool {
    api().is_some()
}
/// The next frames, each into a file
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_renderdoc_capture(frames: u32) {
    let Some(api) = wanted() else { return };
    if frames > 1 {
        api.trigger_some(frames);
    } else {
        api.trigger();
    }
    say(format!("* [RDC] queued {frames} frame(s), each one writes its own rdc file, ui {}", connected(api)));
}
/// Tells the log of new captures. In each frame
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_renderdoc_look() {
    let Some(api) = api() else { return };
    for number in SEEN.load(Relaxed)..api.captures() {
        SEEN.store(number + 1, Relaxed);
        let (mut len, mut time) = (0, 0);
        if api.capture(number, null_mut(), &mut len, &mut time) == 0 || len == 0 {
            continue;
        }
        let mut path = vec![0; len as usize + 1];
        if api.capture(number, path.as_mut_ptr(), &mut len, &mut time) == 0 {
            continue;
        }
        path.truncate(path.iter().position(|&c| c == 0).unwrap_or(path.len()));
        say([b"* [RDC] capture written ", &path[..], format!("  timestamp {time}").as_bytes()].concat());
        *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = path;
    }
}
/// Its window with the latest capture
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_renderdoc_open() {
    let Some(api) = wanted() else { return };
    if api.is_connected() == 1 && VERSION.load(Relaxed) >= CAN_SHOW_ITS_WINDOW {
        let (mark, answer) = if api.show() != 0 { ("*", "accepted") } else { ("~", "refused") };
        return say(format!("{mark} [RDC] connected ui raise {answer}"));
    }
    let latest = LATEST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // It becomes part of a command line, and folders may have spaces.
    let line = CString::new([b"\"", &latest[..], b"\""].concat()).ok().filter(|_| !latest.is_empty());
    match api.launch(1, line.as_ref().map_or(null(), |l| l.as_ptr())) {
        0 => say("! [RDC] replay ui launch failed"),
        process => say([format!("* [RDC] replay ui launched pid {process} ").as_bytes(), line.as_ref().map_or(&b"with no capture"[..], |l| l.as_bytes())].concat()),
    }
}
/// Its text over the picture
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_renderdoc_show(on: bool) {
    let Some(api) = wanted() else { return };
    api.mask_overlay(0, if on { OVERLAY_USUAL } else { 0 });
    say(format!("* [RDC] overlay bits 0x{:08x}", api.overlay()));
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_renderdoc_is_shown() -> bool {
    wanted().is_some_and(|api| api.overlay() & OVERLAY_ON != 0)
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_renderdoc_window(device: *mut c_void, window: *mut c_void) {
    if let (Some(api), false, false) = (api(), device.is_null(), window.is_null()) {
        api.set_window(device, window);
    }
}

/// `XrRsRenderDocFrame`: what a capture tells of the game
#[repr(C)]
pub struct Frame {
    pub(crate) number: u32,
    pub(crate) time: f32,
    pub(crate) eye: [f32; 3],
    pub(crate) direction: [f32; 3],
    pub(crate) fov: f32,
    pub(crate) aspect: f32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// For the second picture, of a scope
    pub(crate) is_second: u32,
    pub(crate) level: *const c_char,
}
const _: () = assert!(size_of::<Frame>() == 64);
/// While it captures: into the stream of commands
/// # Safety
/// See above. `level` is a text.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_renderdoc_describe(frame: &Frame) {
    use crate::graphics::settings::*;
    let Some(api) = api().filter(|a| VERSION.load(Relaxed) >= NEWEST && a.is_capturing() == 1) else { return };
    let tell = |key: &CStr, kind: u32, width: u32, value: Value| {
        static IS_REPORTED: AtomicU32 = AtomicU32::new(0);
        // Direct3D 11 has one stream of commands, so there is nothing to name.
        let failed = api.annotate(null_mut(), null_mut(), key.as_ptr(), kind, width, &value);
        if failed != 0 && IS_REPORTED.swap(1, Relaxed) == 0 {
            say(format!("! [RDC] SetCommandAnnotation failed {failed} on {}", key.to_string_lossy()));
        }
    };
    let number = |key: &CStr, number: u32| tell(key, UINT32, 0, [number.into(), 0, 0, 0]);
    let float = |key: &CStr, float: f32| tell(key, FLOAT, 0, [float.to_bits().into(), 0, 0, 0]);
    let floats = |key: &CStr, width, all: [f32; 4]| {
        let [a, b, c, d] = all.map(|f| u64::from(f.to_bits()));
        tell(key, FLOAT, width, [a | b << 32, c | d << 32, 0, 0]);
    };
    let place = |key: &CStr, [x, y, z]: [f32; 3]| floats(key, 3, [x, y, z, 0.0]);
    number(c"xray.frame.number", frame.number);
    float(c"xray.frame.time", frame.time);
    place(c"xray.camera.position", frame.eye);
    place(c"xray.camera.direction", frame.direction);
    float(c"xray.camera.fov", frame.fov);
    float(c"xray.camera.aspect", frame.aspect);
    number(c"xray.render.width", frame.width);
    number(c"xray.render.height", frame.height);
    number(c"xray.svp", frame.is_second);
    tell(c"xray.level.name", STRING, 0, [frame.level as u64, 0, 0, 0]);
    let parameters = [&ps_dev_param_1, &ps_dev_param_2, &ps_dev_param_3, &ps_dev_param_4, &ps_dev_param_5, &ps_dev_param_6, &ps_dev_param_7, &ps_dev_param_8];
    for (i, parameter) in (1..).zip(parameters) {
        let key = CString::new(format!("xray.shader_param.{i}")).unwrap_or_default();
        floats(&key, 4, parameter.get());
    }
}

//! Names for parts of a frame (`PIX_EVENT`), which tools such as RenderDoc show, and which `timeline` measures.
//! X-Ray Monolith had this in `dx10EventWrapper.cpp`.

use super::dx11::context::Object;
use super::dx11::objects::Annotation;
use super::{renderdoc, timeline};
use crate::graphics::settings::ps_r__gpu_timeline;
use crate::windows_api::*;
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::OnceLock;

/// A name as [`xr_rs_mark_begin`] wants it. It stays.
macro_rules! wide {
    ($name:literal) => {{
        static NAME: [u16; $name.len() + 1] = $crate::gpu::marks::widened($name);
        &NAME
    }};
}
pub(crate) use wide;
pub(crate) const fn widened<const N: usize>(name: &str) -> [u16; N] {
    let mut to = [0; N];
    let mut at = 0;
    while at + 1 < N {
        to[at] = name.as_bytes()[at] as u16;
        at += 1;
    }
    to
}

/// The functions of Direct3D 9 for this. Only they have colours. RenderDoc watches those of the library of Windows.
struct Colored {
    begin: unsafe extern "system" fn(color: u32, name: *const u16) -> i32,
    end: unsafe extern "system" fn() -> i32,
    status: unsafe extern "system" fn() -> u32,
}
impl Colored {
    /// `None` if this Windows has them not
    fn all() -> Option<&'static Self> {
        static ALL: OnceLock<Option<Colored>> = OnceLock::new();
        const NAME: [u16; 9] = [b'd' as u16, b'3' as u16, b'd' as u16, b'9' as u16, b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0];
        const SYSTEM32: u32 = 0x800; // LOAD_LIBRARY_SEARCH_SYSTEM32
        ALL.get_or_init(|| unsafe {
            let library = LoadLibraryExW(NAME.as_ptr(), null_mut(), SYSTEM32);
            if library.is_null() {
                return None;
            }
            let [begin, end, status] = [c"D3DPERF_BeginEvent", c"D3DPERF_EndEvent", c"D3DPERF_GetStatus"].map(|name| GetProcAddress(library, name.as_ptr().cast()));
            if begin.is_null() || end.is_null() || status.is_null() {
                return None;
            }
            // SAFETY: Microsoft's names for them
            Some(Self { begin: core::mem::transmute::<*mut c_void, _>(begin), end: core::mem::transmute::<*mut c_void, _>(end), status: core::mem::transmute::<*mut c_void, _>(status) })
        })
        .as_ref()
    }
}

/// Who listens
#[derive(Clone, Copy, PartialEq)]
enum Listener {
    Nobody,
    Annotation,
    Colored,
}
impl Listener {
    /// Asked once in a frame by each thread
    unsafe fn now(annotation: Object, frame: u32) -> Self {
        thread_local!(static KNOWN: Cell<(Object, u32, Listener)> = const { Cell::new((null_mut(), u32::MAX, Listener::Nobody)) });
        let (of, at, listener) = KNOWN.get();
        if of == annotation && at == frame {
            return listener;
        }
        // RenderDoc says that nobody listens until a capture begins.
        let listener = if !renderdoc::xr_rs_renderdoc_is_there() && Annotation(annotation).GetStatus() == 0 {
            Listener::Nobody
        } else if Colored::all().is_some_and(|c| (c.status)() != 0) {
            Listener::Colored
        } else {
            Listener::Annotation
        };
        KNOWN.set((annotation, frame, listener));
        listener
    }
}

/// `XrRsMark`: one that has begun
#[repr(C)]
pub struct Mark {
    /// `ID3DUserDefinedAnnotation`, if that was told of it
    annotation: Object,
    /// For `timeline`
    scope: u32,
    is_colored: u32,
}

/// `color`: 0 for none
/// # Safety
/// `annotation` is the one of the device or null. The name stays where it is.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_mark_begin(annotation: Object, frame: u32, name: *const u16, color: u32, to: &mut Mark) {
    let scope = if ps_r__gpu_timeline.get() != 0 { timeline::xr_rs_timeline_scope_begin(name) } else { timeline::NO_SCOPE };
    *to = Mark { annotation: null_mut(), scope, is_colored: 0 };
    if annotation.is_null() {
        return;
    }
    let listener = Listener::now(annotation, frame);
    if listener == Listener::Nobody {
        return;
    }
    if color != 0 && listener == Listener::Colored && Colored::all().is_some_and(|c| (c.begin)(color, name) >= 0) {
        to.is_colored = 1;
    } else if Annotation(annotation).BeginEvent(name) >= 0 {
        to.annotation = annotation;
    }
}
/// # Safety
/// It has begun, and those within it have ended.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_mark_end(mark: &Mark) {
    if mark.is_colored != 0 {
        if let Some(colored) = Colored::all() {
            (colored.end)();
        }
    } else if !mark.annotation.is_null() {
        Annotation(mark.annotation).EndEvent();
    }
    if mark.scope != timeline::NO_SCOPE {
        timeline::xr_rs_timeline_scope_end(mark.scope);
    }
}

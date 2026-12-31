//! ReShade, if the player has it: it draws its effects before the game's windows. To ReShade the game is one of its
//! add-ons, so that the game says at which moment of the picture the effects are drawn.
//!
//! The idea is that of [SSE ReShade Helper](https://www.nexusmods.com/skyrimspecialedition/mods/78961). The names, numbers
//! and places in tables are those of version 16 of ReShade's interface for add-ons (Patrick Mours, BSD-3-Clause or MIT).

use super::device::HAS_RESHADE;
use crate::windows_api::{functions, GetCurrentProcess, GetModuleHandleA, GetProcAddress, Handle};
use core::ffi::{c_void, CStr};
use core::mem::{size_of, size_of_val, transmute};
use core::ptr::{null, null_mut};

const VERSION: u32 = 16;
/// `addon_event::reshade_begin_effects`
const EFFECTS_BEGIN: u32 = 76;
/// Place of `effect_runtime::render_effects` in the table: after 3 functions of `api_object`, 1 of `device_object` and 5 of its own
const RENDER_EFFECTS: usize = 9;

functions! {
    "kernel32" {
        fn K32EnumProcessModules(process: Handle, modules: *mut Handle, size: u32, needed: *mut u32) -> i32;
    }
}

type OnBegin = unsafe extern "C-unwind" fn(runtime: *mut c_void, commands: *mut c_void, target: u64, target_srgb: u64);
type Tell = unsafe extern "C-unwind" fn(event: u32, on_it: OnBegin);
type Render = unsafe extern "C-unwind" fn(runtime: *mut c_void, commands: *mut c_void, target: u64, target_srgb: u64);

/// What ReShade was last about to draw with. It says so in the thread that shows the picture, the one that draws here too.
struct Last {
    runtime: *mut c_void,
    commands: *mut c_void,
    target: u64,
    target_srgb: u64,
}
static mut LAST: Last = Last { runtime: null_mut(), commands: null_mut(), target: 0, target_srgb: 0 };

unsafe extern "C-unwind" fn effects_begin(runtime: *mut c_void, commands: *mut c_void, target: u64, target_srgb: u64) {
    LAST = Last { runtime, commands, target, target_srgb };
}

/// Whichever library of the program it is: it can have the name of one of Windows'
unsafe fn library() -> Option<Handle> {
    let mut modules = [null_mut::<c_void>(); 1024];
    let mut needed = 0;
    if K32EnumProcessModules(GetCurrentProcess(), modules.as_mut_ptr(), size_of_val(&modules) as u32, &mut needed) == 0 {
        return None;
    }
    let count = (needed as usize / size_of::<Handle>()).min(modules.len());
    let has = |module: Handle, name: &CStr| !GetProcAddress(module, name.as_ptr().cast()).is_null();
    modules[..count].iter().copied().find(|&m| has(m, c"ReShadeRegisterAddon") && has(m, c"ReShadeUnregisterAddon"))
}
unsafe fn tell(library: Handle, name: &CStr) {
    let f = GetProcAddress(library, name.as_ptr().cast());
    if !f.is_null() {
        transmute::<*mut c_void, Tell>(f)(EFFECTS_BEGIN, effects_begin);
    }
}

/// Whether it takes us
pub(crate) unsafe fn enter() -> bool {
    let Some(library) = library() else { return false };
    let add = GetProcAddress(library, c"ReShadeRegisterAddon".as_ptr().cast());
    let add: unsafe extern "C-unwind" fn(Handle, u32) -> bool = transmute(add);
    if !add(GetModuleHandleA(null()), VERSION) {
        return false;
    }
    tell(library, c"ReShadeRegisterEvent");
    true
}
pub(crate) unsafe fn leave() {
    if let Some(library) = library() {
        tell(library, c"ReShadeUnregisterEvent");
        let remove = GetProcAddress(library, c"ReShadeUnregisterAddon".as_ptr().cast());
        transmute::<*mut c_void, unsafe extern "C-unwind" fn(Handle)>(remove)(GetModuleHandleA(null()));
    }
    LAST = Last { runtime: null_mut(), commands: null_mut(), target: 0, target_srgb: 0 };
}

for_cpp! {
    "?render_reshade_effects@@YAXXZ" fn show() {
        let Last { runtime, commands, target, target_srgb } = LAST;
        if !runtime.is_null() {
            let table = *runtime.cast::<*const Render>();
            (*table.add(RENDER_EFFECTS))(runtime, commands, target, target_srgb);
        }
    }
}

/// Whether it is there
pub(crate) unsafe fn begin() -> bool {
    HAS_RESHADE = enter();
    HAS_RESHADE
}
pub(crate) unsafe fn is_there() -> bool {
    HAS_RESHADE
}
/// Its effects, in a picture that has begun
pub(crate) unsafe fn draw() {
    if HAS_RESHADE {
        show();
    }
}
pub(crate) unsafe fn end() {
    if core::mem::take(&mut *&raw mut HAS_RESHADE) {
        leave();
    }
}

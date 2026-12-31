//! The engine's own threads, and what each thread has to be told before it calculates or crashes

use super::crt::*;
use crate::crash;
use crate::windows_api::{GetModuleHandleA, GetProcAddress, Handle};
use core::arch::asm;
use core::ffi::{c_char, c_void, CStr};

type Work = unsafe extern "C-unwind" fn(with: *mut c_void);

/// Numbers next to zero count as zero, both given and taken, and all are rounded to the nearest.
pub fn begin_thread() {
    crash::begin_thread();
    const NEXT_TO_ZERO: u32 = 0x8040;
    const ROUNDING: u32 = 0x6000;
    let mut mode = 0u32;
    // SAFETY: Rust's own sums do not depend on it, as everywhere in the engine.
    unsafe {
        asm!("stmxcsr [{}]", in(reg) &mut mode, options(nostack));
        mode = mode & !ROUNDING | NEXT_TO_ZERO;
        asm!("ldmxcsr [{}]", in(reg) &mode, options(nostack));
    }
}

/// For debuggers and dumps. Older Windows than 10 has no such names.
pub fn name_thread(name: &CStr) {
    let wide: Vec<u16> = name.to_bytes().iter().map(|&c| u16::from(c)).chain([0]).collect();
    // SAFETY: `HRESULT SetThreadDescription(HANDLE, PCWSTR)`
    unsafe {
        let set = GetProcAddress(GetModuleHandleA(c"kernel32.dll".as_ptr().cast()), c"SetThreadDescription".as_ptr().cast());
        if !set.is_null() {
            let set: unsafe extern "system" fn(Handle, *const u16) -> i32 = core::mem::transmute(set);
            set(GetCurrentThread(), wide.as_ptr());
        }
    }
}

struct Start {
    work: Box<dyn FnOnce() + Send>,
    name: &'static CStr,
}

unsafe extern "C-unwind" fn enter(with: *mut c_void) {
    // SAFETY: `spawn` made it for this thread.
    let Start { work, name } = *unsafe { Box::from_raw(with.cast::<Start>()) };
    name_thread(name);
    begin_thread();
    work();
}

/// `stack`: its size, 0 for the usual one
pub fn spawn(name: &'static CStr, stack: u32, work: impl FnOnce() + Send + 'static) {
    crash::begin();
    let start = Box::into_raw(Box::new(Start { work: Box::new(work), name }));
    // SAFETY: the thread takes the box.
    unsafe { _beginthread(enter, stack, start.cast()) };
}

pub unsafe fn thread_name(name: *const c_char) { name_thread(CStr::from_ptr(name)) }

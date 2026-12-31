//! The functions of Microsoft's C runtime and of Windows that only these objects use

use crate::windows_api::{functions, Handle};
use core::ffi::c_void;

/// `_HEAPINFO`
#[repr(C)]
pub struct HeapEntry {
    pub place: *mut c_void,
    pub size: usize,
    pub is_used: i32,
}

pub type OnSignal = Option<unsafe extern "C-unwind" fn(which: i32)>;
pub type OnBadArgument = unsafe extern "C-unwind" fn(expression: *const u16, function: *const u16, file: *const u16, line: u32, reserved: usize);

functions! {
    "ucrt" {
        fn _localtime64_s(to: *mut [i32; 9], time: *const i64) -> i32;
        fn _mktime64(tm: *mut [i32; 9]) -> i64;
        fn _aligned_malloc(size: usize, alignment: usize) -> *mut c_void;
        fn _aligned_realloc(memory: *mut c_void, size: usize, alignment: usize) -> *mut c_void;
        fn _aligned_msize(memory: *mut c_void, alignment: usize, offset: usize) -> usize;
        fn _aligned_free(memory: *mut c_void);
        fn _heapwalk(entry: *mut HeapEntry) -> i32;
        fn _beginthread(work: unsafe extern "C-unwind" fn(*mut c_void), stack: u32, with: *mut c_void) -> usize;
        fn _set_abort_behavior(flags: u32, which: u32) -> u32;
        fn signal(which: i32, act: OnSignal) -> usize;
        fn _set_invalid_parameter_handler(act: OnBadArgument) -> usize;
        fn _set_new_mode(on: i32) -> i32;
        fn _set_new_handler(act: unsafe extern "C-unwind" fn(size: usize) -> i32) -> usize;
        fn _set_purecall_handler(act: unsafe extern "C-unwind" fn()) -> usize;
        fn strerror(error: i32) -> *const u8;
        fn _ismbblead(byte: u32) -> i32;
        fn isspace(c: i32) -> i32;
    }
    "kernel32" {
        fn AcquireSRWLockExclusive(lock: *mut *mut c_void);
        fn TryAcquireSRWLockExclusive(lock: *mut *mut c_void) -> u8;
        fn ReleaseSRWLockExclusive(lock: *mut *mut c_void);
        fn OutputDebugStringA(text: *const u8);
        fn SetThreadStackGuarantee(bytes: *mut u32) -> i32;
        fn SetUnhandledExceptionFilter(filter: unsafe extern "system-unwind" fn(*mut c_void) -> i32) -> usize;
        fn GetCurrentThread() -> Handle;
        fn VirtualQuery(place: *const c_void, to: *mut [usize; 6], size: usize) -> usize;
        fn GetComputerNameA(to: *mut u8, size: *mut u32) -> i32;
        fn RtlCaptureContext(to: *mut c_void);
        fn GlobalAlloc(flags: u32, size: usize) -> Handle;
        fn GlobalLock(memory: Handle) -> *mut c_void;
        fn GlobalUnlock(memory: Handle) -> i32;
    }
    "user32" {
        fn OpenClipboard(window: Handle) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(what: u32, memory: Handle) -> Handle;
        fn GetClipboardData(what: u32) -> Handle;
    }
    "advapi32" {
        fn GetUserNameA(to: *mut u8, size: *mut u32) -> i32;
    }
    "winmm" {
        fn timeBeginPeriod(milliseconds: u32) -> u32;
    }
}

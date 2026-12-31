//! The memory of the game, `xrMemory`: from Microsoft's C runtime, 16 bytes aligned, and zero unless somebody asks for it as it
//! is. All that C++ makes comes from here. What Rust gives to C++ to free, or frees for it, has to as well.

use super::crt::{HeapEntry, *};
use super::say;
use crate::crash;
use core::ffi::{c_char, c_void};
use core::ptr::{null_mut, write_bytes};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

const ALIGNMENT: usize = 16;

/// `xrMemory`
#[repr(C)]
pub struct Memory {
    /// How often somebody asked. The statistics read it and set it back
    calls: AtomicU32,
}

variables_for_cpp! {
    "?Memory@@3VxrMemory@@A" MEMORY: Memory = Memory { calls: AtomicU32::new(0) };
}

/// Not exact when several threads ask at once, but none waits for another
fn count() {
    let calls = unsafe { &(*&raw const MEMORY).calls };
    calls.store(calls.load(Relaxed).wrapping_add(1), Relaxed);
}

/// How often somebody asked since the last time
pub(crate) fn take_calls() -> u32 {
    // SAFETY: as above
    unsafe { &(*&raw const MEMORY).calls }.swap(0, Relaxed)
}

/// Without zeros in it. Null if there is no more
pub fn alloc_raw(size: usize) -> *mut u8 {
    count();
    unsafe { _aligned_malloc(size, ALIGNMENT) }.cast()
}

/// Null if there is no more
pub fn alloc(size: usize) -> *mut u8 {
    let memory = alloc_raw(size);
    if !memory.is_null() {
        // SAFETY: it has that size.
        unsafe { write_bytes(memory, 0, size) };
    }
    memory
}

/// A thing for C++, which frees it with `xr_delete`
pub fn new<T>(what: T) -> *mut T {
    const { assert!(align_of::<T>() <= ALIGNMENT) };
    let place: *mut T = alloc_raw(size_of::<T>().max(1)).cast();
    // SAFETY: it is of that size. Without memory the game has ended before this.
    unsafe { place.write(what) };
    place
}

/// A text with a zero behind it, for C++ to free
pub fn text(text: &[u8]) -> *mut c_char {
    let to = alloc_raw(text.len() + 1);
    // SAFETY: there is room.
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
        *to.add(text.len()) = 0;
    }
    to.cast()
}

/// # Safety
/// `memory` comes from here, or is null, and nobody uses it any more.
pub unsafe fn free(memory: *mut u8) {
    count();
    unsafe { _aligned_free(memory.cast()) }
}

/// What it grows by is zero.
///
/// # Safety
/// As [`free`]
pub unsafe fn realloc(memory: *mut u8, size: usize) -> *mut u8 {
    if memory.is_null() {
        return alloc(size);
    }
    count();
    unsafe {
        let old = _aligned_msize(memory.cast(), ALIGNMENT, 0);
        // It may stay as it is and keep its old size. What it loses has to be zero when it grows again.
        if size != 0 && size < old {
            write_bytes(memory.add(size), 0, old - size);
        }
        let new: *mut u8 = _aligned_realloc(memory.cast(), size, ALIGNMENT).cast();
        if !new.is_null() && size > old {
            write_bytes(new.add(old), 0, size - old);
        }
        new
    }
}

static ONE_LOOKS: Mutex<()> = Mutex::new(());

/// How many bytes are in use, 0 if it cannot be found out. `is_told`: then the log says so.
pub fn in_use(is_told: bool) -> usize {
    /// Other threads take memory meanwhile, so a look that fails starts over.
    const TRIES: u32 = 3;
    const USED: i32 = 1;
    const EMPTY: i32 = -1;
    const OK: i32 = -2;
    const END: i32 = -5;
    let _one = ONE_LOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut end = OK;
    for _ in 0..TRIES {
        let mut entry = HeapEntry { place: null_mut(), size: 0, is_used: 0 };
        let mut all = 0;
        end = loop {
            // SAFETY: the runtime fills it.
            match unsafe { _heapwalk(&mut entry) } {
                OK if entry.is_used == USED => all += entry.size,
                OK => {}
                end => break end,
            }
        };
        if matches!(end, EMPTY | END) {
            return all;
        }
    }
    if is_told {
        say::say(format!("! [x-ray]: heap walk failed {TRIES} times, last status {end}, process heap stats unavailable"));
    }
    0
}

/// As texts say it
pub(crate) fn in_use_text(is_told: bool) -> String {
    match in_use(is_told) {
        0 => "unavailable".into(),
        bytes => format!("{} K", bytes / 1024),
    }
}

/// Whether there is memory at a place that can be read, though nothing may live there any more
pub(crate) fn is_readable(at: *const c_void, size: usize) -> bool {
    const COMMITTED: usize = 0x1000;
    const NO_ACCESS_OR_GUARD: usize = 0x101;
    let ends = [at as usize, (at as usize).wrapping_add(size.saturating_sub(1))];
    ends.iter().all(|&place| {
        let mut about = [0usize; 6];
        // SAFETY: it only looks.
        let is_known = unsafe { VirtualQuery(place as *const c_void, &mut about, size_of_val(&about)) } != 0;
        is_known && about[4] & 0xffff_ffff == COMMITTED && about[4] >> 32 & NO_ACCESS_OR_GUARD == 0
    })
}

/// `log_vminfo`: the address space
pub fn say_space() {
    const PARTS: [usize; 3] = [0x10000, 0x2000, 0x1000]; // MEM_FREE, MEM_RESERVE, MEM_COMMIT
    let _one = ONE_LOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut sums, mut at, mut about) = ([0; 3], 0usize, [0usize; 6]);
    // SAFETY: it only looks.
    while unsafe { VirtualQuery(at as *const c_void, &mut about, size_of_val(&about)) } != 0 {
        let (size, state) = (about[3], about[4] & 0xffff_ffff);
        if let Some(sum) = PARTS.iter().position(|&part| part == state).and_then(|i| sums.get_mut(i)) {
            *sum += size;
        }
        at = about[0].wrapping_add(size);
    }
    let [free, reserved, committed] = sums.map(|bytes| bytes / 1024);
    super::say::say(format!("* [win32]: free[{free} K], reserved[{reserved} K], committed[{committed} K]"));
}

for_cpp! {
    "?mem_alloc@xrMemory@@QEAAPEAX_K_N@Z" fn mem_alloc(_me: *const Memory, size: usize, zero: bool) -> *mut u8 {
        if zero { alloc(size) } else { alloc_raw(size) }
    }
    "?mem_free@xrMemory@@QEAAXPEAX@Z" fn mem_free(_me: *const Memory, memory: *mut u8) { free(memory) }
}



pub unsafe fn mem_realloc(_me: *const Memory, memory: *mut u8, size: usize) -> *mut u8 { realloc(memory, size) }

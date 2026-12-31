//! What C++ and Rust hand to the frame, to be done later or elsewhere: beside the next picture, or at once
//! on another thread. The C++ side is in
//! `src/xrEngine/device.h`; it had lists of delegates in `CRenderDevice` for this.
//!
//! No lock is held while something is done. So what is done may ask for more, and what C++ throws leaves nothing locked.

use crate::frame_calls;
use core::ffi::c_void;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Something to do with an object of C++, which takes it back before it goes
#[derive(Clone, Copy, PartialEq)]
struct Work {
    who: usize,
    #[allow(unpredictable_function_pointer_comparisons)] // C++ takes back what it has given, by the same address
    does: frame_calls::Work,
}
/// `seqParallel`
static LATER: Mutex<VecDeque<Work>> = Mutex::new(VecDeque::new());

fn held<T>(list: &Mutex<T>) -> MutexGuard<'_, T> {
    list.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does what was handed over for the time in which a picture is drawn, and what comes up meanwhile.
pub(crate) unsafe fn do_later() {
    loop {
        let next = held(&LATER).pop_front();
        let Some(work) = next else { return };
        (work.does)(work.who as *mut c_void);
    }
}
/// The picture goes, and what was to be done beside it.
pub(crate) fn forget() {
    held(&LATER).clear();
}

// ---- C interface, declared in src/xrEngine/device.h. Any thread ----

#[no_mangle]
pub extern "C" fn xr_rs_later(who: *mut c_void, does: frame_calls::Work) {
    held(&LATER).push_back(Work { who: who as usize, does });
}
/// Takes back the first of these.
#[no_mangle]
pub extern "C" fn xr_rs_not_later(who: *mut c_void, does: frame_calls::Work) {
    let mut all = held(&LATER);
    let it = Work { who: who as usize, does };
    if let Some(at) = all.iter().position(|&work| work == it) {
        all.remove(at);
    }
}
/// # Safety
/// `does` takes `it`, on any thread.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_beside(does: frame_calls::Work, it: *mut c_void) {
    frame_calls::start_work(does, it);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

    unsafe extern "C-unwind" fn add(to: *mut c_void) {
        (*to.cast::<AtomicU32>()).fetch_add(1, Relaxed);
    }
    unsafe extern "C-unwind" fn add_and_ask_again(to: *mut c_void) {
        (*to.cast::<AtomicU32>()).fetch_add(10, Relaxed);
        xr_rs_later(to, add);
    }

    #[test]
    fn later_and_not_later() {
        let sum = AtomicU32::new(0);
        let who = (&raw const sum).cast_mut().cast();
        (0..3).for_each(|_| xr_rs_later(who, add));
        xr_rs_not_later(who, add);
        xr_rs_later(who, add_and_ask_again);
        unsafe { do_later() };
        assert_eq!(sum.load(Relaxed), 13);
        unsafe { do_later() };
        assert_eq!(sum.load(Relaxed), 13);
    }
}

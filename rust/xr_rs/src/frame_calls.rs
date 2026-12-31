//! Work beside a frame, done by Rust's own [`workers`](crate::workers). The frame waits for all of it at its end.
//!
//! Nothing is caught on the way: a crash in work of C++ reaches the engine's filter from where it happened.

use crate::engine_cpp::{during, During};
use crate::workers::Group;
use core::ffi::c_void;

/// Work of the game that Rust calls. May throw or crash.
pub type Work = unsafe extern "C-unwind" fn(to: *mut c_void);

/// All that is done beside a frame, by C++ too
static BESIDE: Group = Group::new();

/// Starts `work(to)` beside the frame. A test program has no frames: there it is done at once.
///
/// # Safety
/// `work` must take `to`, on any thread.
pub unsafe fn start_work(work: Work, to: *mut c_void) {
    if cfg!(any(test, not(windows))) {
        return work(to);
    }
    let to = to as usize;
    BESIDE.start(move || work(to as *mut c_void));
}

/// Starts `work` beside the frame. The engine waits for all of it at the end of every frame, and before objects are
/// destroyed or a level goes, so nothing runs longer than that. In a test program it is done at once.
///
/// Only what no other thread changes may be touched beside the frame.
pub fn start(work: impl FnOnce() + Send + 'static) {
    if cfg!(any(test, not(windows))) {
        return work();
    }
    BESIDE.start(work);
}

/// Waits for everything that was started, by C++ too. Only on the main thread: work that waits for its own group
/// waits for ever. No lock may be held that a task could want.
pub fn wait() {
    during(During::WaitBeside, || BESIDE.wait());
}

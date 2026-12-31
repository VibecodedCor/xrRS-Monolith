//! `xrCriticalSection`: a lock that the thread that has it may take again. All zeros is a free one, so there is nothing to make or
//! to give back.

use super::crt::*;
use crate::windows_api::GetCurrentThreadId;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[repr(C)]
pub struct GameLock {
    /// Windows' `SRWLOCK`
    lock: UnsafeCell<*mut c_void>,
    /// The thread that has it, 0 for none
    owner: AtomicU32,
    /// How often it took it. Only for the owner
    depth: UnsafeCell<u32>,
}

const _: () = assert!(size_of::<GameLock>() == 16);

// SAFETY: that is what it is for.
unsafe impl Sync for GameLock {}
unsafe impl Send for GameLock {}

impl Default for GameLock {
    fn default() -> Self {
        Self::new()
    }
}

/// The lock is free again when this is dropped.
pub struct Held<'a>(&'a GameLock);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        // SAFETY: this thread took it.
        unsafe { self.0.leave() }
    }
}

impl GameLock {
    pub const fn new() -> Self {
        GameLock { lock: UnsafeCell::new(null_mut()), owner: AtomicU32::new(0), depth: UnsafeCell::new(0) }
    }

    pub fn hold(&self) -> Held<'_> {
        self.enter();
        Held(self)
    }

    /// Whether this thread has it already. Nobody else can have written its number.
    fn again(&self, me: u32) -> bool {
        let mine = self.owner.load(Relaxed) == me;
        if mine {
            // SAFETY: only the owner looks at it.
            unsafe { *self.depth.get() += 1 };
        }
        mine
    }

    fn begin(&self, me: u32) {
        self.owner.store(me, Relaxed);
        // SAFETY: as above.
        unsafe { *self.depth.get() = 1 };
    }

    pub fn enter(&self) {
        let me = unsafe { GetCurrentThreadId() };
        if !self.again(me) {
            unsafe { AcquireSRWLockExclusive(self.lock.get()) };
            self.begin(me);
        }
    }

    pub fn try_enter(&self) -> bool {
        let me = unsafe { GetCurrentThreadId() };
        if self.again(me) {
            return true;
        }
        let taken = unsafe { TryAcquireSRWLockExclusive(self.lock.get()) } != 0;
        if taken {
            self.begin(me);
        }
        taken
    }

    /// # Safety
    /// This thread has it.
    pub unsafe fn leave(&self) {
        unsafe {
            *self.depth.get() -= 1;
            if *self.depth.get() == 0 {
                self.owner.store(0, Relaxed);
                ReleaseSRWLockExclusive(self.lock.get());
            }
        }
    }
}

//! A lock that calls back into the game may be held over: whoever has it may take it again.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

/// A lock whose owner may take it again, as with a critical section of Windows
#[derive(Default)]
pub struct Turn {
    of: Mutex<(Option<ThreadId>, u32)>,
    free: Condvar,
}

/// Gives the turn back
pub struct Taken<'a>(&'a Turn);

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        self.0.leave()
    }
}

impl Turn {
    pub const fn new() -> Self {
        Turn { of: Mutex::new((None, 0)), free: Condvar::new() }
    }

    pub fn take(&self) -> Taken<'_> {
        self.enter();
        Taken(self)
    }

    fn now(&self) -> MutexGuard<'_, (Option<ThreadId>, u32)> {
        self.of.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn enter(&self) {
        let me = Some(std::thread::current().id());
        let mut of = self.now();
        while of.1 > 0 && of.0 != me {
            of = self.free.wait(of).unwrap_or_else(PoisonError::into_inner);
        }
        *of = (me, of.1 + 1);
    }

    pub fn leave(&self) {
        let mut of = self.now();
        of.1 -= 1;
        if of.1 == 0 {
            self.free.notify_one();
        }
    }
}

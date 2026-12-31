//! Something that one thread owns and others look at now and then, such as the bones, which are worked out beside the game. The owner takes
//! it out of sight and waits until nobody looks at it any more before it changes or frees it. Nobody else ever waits.
//!
//! The owner must not hold anything that those who look at it may wait for.

use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering::{Relaxed, Release, SeqCst}};

pub struct Watched<T> {
    seen: AtomicPtr<T>,
    /// How many threads look at it now, or did a moment ago
    watching: AtomicU32,
}

struct Look<'a>(&'a AtomicU32);
impl Drop for Look<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Release);
    }
}

impl<T> Watched<T> {
    pub const fn nothing() -> Watched<T> {
        Watched { seen: AtomicPtr::new(null_mut()), watching: AtomicU32::new(0) }
    }

    /// This from now on. What was seen before may still be looked at, see [`Watched::wait`].
    pub fn show(&self, it: *mut T) {
        self.seen.store(it, SeqCst);
    }

    /// Afterwards nobody looks at anything that is not shown any more.
    pub fn wait(&self) {
        let mut tries = 0;
        while self.watching.load(SeqCst) != 0 {
            tries += 1;
            if tries < 1000 {
                core::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
    }

    /// Nothing is seen, and nobody looks.
    pub fn hide(&self) {
        self.show(null_mut());
        self.wait();
    }

    /// For any thread. `look` must neither hide it nor wait.
    pub fn look(&self, look: impl FnOnce(*const T)) {
        if self.seen.load(Relaxed).is_null() {
            return;
        }
        self.watching.fetch_add(1, SeqCst);
        let _look = Look(&self.watching);
        // Who takes it away does that first and then sees whether somebody looks. So this is there, or it is no longer seen.
        let it = self.seen.load(SeqCst);
        if !it.is_null() {
            look(it);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicU64};

    /// One thread puts up and frees things while two others look at them.
    #[test]
    fn nobody_sees_what_is_gone() {
        const ALIVE: u64 = 0x1234_5678_9abc_def0;
        let (watched, over, looks) = (Watched::<AtomicU64>::nothing(), AtomicBool::new(false), AtomicU64::new(0));
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    while !over.load(Relaxed) {
                        watched.look(|it| {
                            // SAFETY: that is what is tested.
                            assert_eq!(unsafe { (*it).load(Relaxed) }, ALIVE);
                            looks.fetch_add(1, Relaxed);
                        });
                    }
                });
            }
            let mut turns = 0;
            while turns < 20_000 || (looks.load(Relaxed) < 100 && turns < 50_000_000) {
                let new = Box::into_raw(Box::new(AtomicU64::new(ALIVE)));
                watched.show(new);
                watched.hide();
                // SAFETY: nobody looks at it.
                unsafe {
                    (*new).store(0, Relaxed);
                    drop(Box::from_raw(new));
                }
                turns += 1;
            }
            over.store(true, Relaxed);
        });
        assert!(looks.load(Relaxed) > 0);
    }
}

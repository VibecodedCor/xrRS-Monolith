//! `Rc`, `Weak`, `RefCell` and `OnceCell` for windows. The main thread draws them while the game's second thread runs the planned updates, and from
//! those scripts open, close and fill windows too. The `Rc` and `RefCell` of the standard library would count wrong then, or end the game.
//!
//! What somebody else holds is waited for here. That is short, because nothing is held while the game is called, except while drawing.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::cell::RefCell as OfOneThread;
use std::time::{Duration, Instant};

pub use std::sync::{Arc as Rc, OnceLock as OnceCell, Weak};

/// Looked at by one, being changed
const CHANGING: i32 = -1;
/// So long nobody holds anything. Then the game would stand still for ever, and a crash tells where.
const TOO_LONG: Duration = Duration::from_secs(20);

thread_local!(static MINE: OfOneThread<Vec<*const AtomicI32>> = const { OfOneThread::new(Vec::new()) });

/// As that of the standard library, for more than one thread: the same thread must not change what it still holds.
#[derive(Default)]
pub struct RefCell<T> {
    /// How many look at it, or [`CHANGING`]
    state: AtomicI32,
    value: UnsafeCell<T>,
}

impl<T> RefCell<T> {
    pub const fn new(value: T) -> RefCell<T> {
        RefCell { state: AtomicI32::new(0), value: UnsafeCell::new(value) }
    }

    #[track_caller]
    pub fn borrow(&self) -> Ref<'_, T> {
        self.enter(|now| (now != CHANGING).then_some(now + 1));
        Ref(self)
    }
    #[track_caller]
    pub fn borrow_mut(&self) -> RefMut<'_, T> {
        self.enter(|now| (now == 0).then_some(CHANGING));
        RefMut(self)
    }
    #[track_caller]
    pub fn replace(&self, value: T) -> T {
        core::mem::replace(&mut *self.borrow_mut(), value)
    }

    #[track_caller]
    fn enter(&self, next: impl Fn(i32) -> Option<i32>) {
        if self.state.fetch_update(Ordering::Acquire, Ordering::Relaxed, &next).is_err() {
            assert!(!MINE.with_borrow(|all| all.contains(&&raw const self.state)), "this thread already holds it");
            let start = Instant::now();
            while self.state.fetch_update(Ordering::Acquire, Ordering::Relaxed, &next).is_err() {
                assert!(start.elapsed() < TOO_LONG, "another thread does not let go of it");
                std::thread::yield_now();
            }
        }
        MINE.with_borrow_mut(|all| all.push(&raw const self.state));
    }
    fn leave(&self) {
        MINE.with_borrow_mut(|all| {
            let place = all.iter().rposition(|&s| s == &raw const self.state).expect("it was entered on this thread");
            all.swap_remove(place);
        });
        // One who looks less, or nobody changes it any more
        self.state.fetch_add(if self.state.load(Ordering::Relaxed) == CHANGING { 1 } else { -1 }, Ordering::Release);
    }
}

impl<T: Default> RefCell<T> {
    #[track_caller]
    pub fn take(&self) -> T {
        self.replace(T::default())
    }
}

pub struct Ref<'a, T>(&'a RefCell<T>);
pub struct RefMut<'a, T>(&'a RefCell<T>);

impl<T> Deref for Ref<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: nobody changes it while somebody looks
        unsafe { &*self.0.value.get() }
    }
}
impl<T> Deref for RefMut<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: only this one has it
        unsafe { &*self.0.value.get() }
    }
}
impl<T> DerefMut for RefMut<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: only this one has it
        unsafe { &mut *self.0.value.get() }
    }
}
impl<T> Drop for Ref<'_, T> {
    fn drop(&mut self) {
        self.0.leave();
    }
}
impl<T> Drop for RefMut<'_, T> {
    fn drop(&mut self) {
        self.0.leave();
    }
}

/// One thread after the other. The thread whose turn it is can take it again.
#[derive(Default)]
pub struct Turns {
    lock: std::sync::Mutex<()>,
    /// The thread whose turn it is, 0 for none
    whose: AtomicUsize,
    /// How often it has taken it, and how it gives it back
    held: UnsafeCell<(u32, Option<std::sync::MutexGuard<'static, ()>>)>,
}
// SAFETY: only the thread whose turn it is looks at `held`.
unsafe impl Send for Turns {}
unsafe impl Sync for Turns {}

pub struct Turn<'a>(&'a Turns);

impl Turns {
    pub fn take(&self) -> Turn<'_> {
        let me = MINE.with(|m| &raw const *m as usize);
        if self.whose.load(Ordering::Relaxed) != me {
            let guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            self.whose.store(me, Ordering::Relaxed);
            // SAFETY: it is this thread's turn. The guard goes before the lock, because a `Turn` borrows it.
            unsafe { (*self.held.get()).1 = Some(core::mem::transmute::<std::sync::MutexGuard<'_, ()>, std::sync::MutexGuard<'static, ()>>(guard)) };
        }
        // SAFETY: it is this thread's turn.
        unsafe { (*self.held.get()).0 += 1 };
        Turn(self)
    }
}
impl Turn<'_> {
    /// Somebody ends it with [`Turns::end`].
    pub fn stays(self) {
        core::mem::forget(self);
    }
}
impl Turns {
    /// # Safety
    /// This thread has taken a turn that stays.
    pub unsafe fn end(&self) {
        drop(Turn(self));
    }
}
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        // SAFETY: it is this thread's turn.
        let held = unsafe { &mut *self.0.held.get() };
        held.0 -= 1;
        if held.0 == 0 {
            let guard = held.1.take();
            self.0.whose.store(0, Ordering::Relaxed);
            drop(guard);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Both(RefCell<Vec<u32>>);
    unsafe impl Sync for Both {}

    #[test]
    fn two_threads() {
        let both = Both(RefCell::new(vec![0; 3]));
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    let both = &both;
                    for n in 0..100_000 {
                        both.0.borrow_mut().iter_mut().for_each(|x| *x += 1);
                        let (a, b) = (both.0.borrow(), both.0.borrow());
                        assert!(a.iter().all(|x| *x == b[0] && *x > n));
                    }
                });
            }
        });
        assert_eq!(both.0.take(), [200_000; 3]);
        assert_eq!(both.0.state.load(Ordering::Relaxed), 0);
    }

    #[test]
    #[should_panic(expected = "already holds")]
    fn one_thread_must_let_go_first() {
        let one = RefCell::new(1);
        let _held = one.borrow();
        one.borrow_mut();
    }

    #[test]
    fn turns() {
        let (turns, both) = (Turns::default(), Both(RefCell::new(vec![0])));
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    let (turns, both) = (&turns, &both);
                    for _ in 0..50_000 {
                        let _turn = turns.take();
                        let now = both.0.borrow()[0];
                        drop(turns.take());
                        both.0.borrow_mut()[0] = now + 1;
                    }
                });
            }
        });
        assert_eq!(both.0.take(), [100_000]);
    }
}

//! Threads that wait for work. A frame gives them parts of itself and waits for those, which it helps with; what may take
//! longer than a frame has only half of the threads.
//!
//! X-Ray Monolith had `concurrency::task_group` of Windows for this.

use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

type Work = Box<dyn FnOnce() + Send>;

/// Work that somebody waits for
pub struct Group(Mutex<u32>, Condvar);

struct Crew {
    jobs: Mutex<Jobs>,
    comes: Condvar,
    /// So many threads at most for what is slow
    slow: usize,
    count: usize,
}
#[derive(Default)]
struct Jobs {
    quick: VecDeque<(&'static Group, Work)>,
    slow: VecDeque<Work>,
    slow_now: usize,
}

fn held<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn crew() -> &'static Crew {
    static CREW: OnceLock<Crew> = OnceLock::new();
    static ONCE: std::sync::Once = std::sync::Once::new();
    let crew = CREW.get_or_init(|| {
        let count = std::thread::available_parallelism().map_or(4, usize::from).saturating_sub(1).max(2);
        Crew { jobs: Mutex::default(), comes: Condvar::new(), slow: (count / 2).max(1), count }
    });
    ONCE.call_once(|| {
        for _ in 0..crew.count {
            #[cfg(windows)]
            crate::engine_core::threads::spawn(c"X-Ray worker", 0, || crew.work());
            #[cfg(not(windows))]
            std::thread::spawn(|| crew.work());
        }
    });
    crew
}

impl Crew {
    fn work(&self) -> ! {
        let mut jobs = held(&self.jobs);
        loop {
            if let Some((group, work)) = jobs.quick.pop_front() {
                drop(jobs);
                group.finish(work);
                jobs = held(&self.jobs);
            } else if let Some(work) = (jobs.slow_now < self.slow).then(|| jobs.slow.pop_front()).flatten() {
                jobs.slow_now += 1;
                drop(jobs);
                work();
                jobs = held(&self.jobs);
                jobs.slow_now -= 1;
            } else {
                jobs = self.comes.wait(jobs).unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

/// Is done some time. Nobody waits for it.
pub fn later(work: impl FnOnce() + Send + 'static) {
    let crew = crew();
    held(&crew.jobs).slow.push_back(Box::new(work));
    crew.comes.notify_one();
}

impl Group {
    pub const fn new() -> Self {
        Self(Mutex::new(0), Condvar::new())
    }
    fn finish(&self, work: Work) {
        work();
        let mut left = held(&self.0);
        *left -= 1;
        if *left == 0 {
            self.1.notify_all();
        }
    }
    /// Another thread does it, or this one once it waits.
    pub fn start(&'static self, work: impl FnOnce() + Send + 'static) {
        *held(&self.0) += 1;
        let crew = crew();
        held(&crew.jobs).quick.push_back((self, Box::new(work)));
        crew.comes.notify_one();
    }
    /// Until all of it is done
    pub fn wait(&'static self) {
        loop {
            if *held(&self.0) == 0 {
                return;
            }
            let mut jobs = held(&crew().jobs);
            let mine = jobs.quick.iter().position(|(group, _)| core::ptr::eq(*group, self));
            let mine = mine.and_then(|at| jobs.quick.remove(at));
            drop(jobs);
            let Some((_, work)) = mine else { break };
            self.finish(work);
        }
        // What is left is being done.
        let mut left = held(&self.0);
        while *left != 0 {
            left = self.1.wait(left).unwrap_or_else(PoisonError::into_inner);
        }
    }
}
/// Does it for each of them, with as many threads as there are.
pub fn each<T: Sync>(all: &[T], work: impl Fn(&T) + Sync) {
    struct Wait(&'static Group);
    impl Drop for Wait {
        fn drop(&mut self) {
            self.0.wait();
        }
    }
    let next = AtomicUsize::new(0);
    let take = || {
        while let Some(one) = all.get(next.fetch_add(1, Relaxed)) {
            work(one);
        }
    };
    let group = Group::new();
    let work: &(dyn Fn() + Sync) = &take;
    // SAFETY: `Wait` does not let this function end before all others are done with them.
    let (group, work) = unsafe { (&*(&raw const group), core::mem::transmute::<&(dyn Fn() + Sync), &'static (dyn Fn() + Sync)>(work)) };
    let _wait = Wait(group);
    for _ in 1..all.len().min(crew().count + 1) {
        group.start(work);
    }
    take();
}

impl Default for Group {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

    #[test]
    fn a_group_waits_for_its_work_alone() {
        static GROUP: Group = Group::new();
        static DONE: AtomicU32 = AtomicU32::new(0);
        static SLOW: AtomicU32 = AtomicU32::new(0);
        GROUP.wait();
        for round in 1..=50 {
            for _ in 0..20 {
                GROUP.start(|| {
                    DONE.fetch_add(1, SeqCst);
                });
                later(|| {
                    SLOW.fetch_add(1, SeqCst);
                });
            }
            GROUP.wait();
            assert_eq!(DONE.load(SeqCst), round * 20);
        }
        while SLOW.load(SeqCst) != 1000 {
            std::thread::yield_now();
        }
    }

    #[test]
    fn each_is_done_once() {
        let all: Vec<AtomicU32> = (0..1000).map(|_| AtomicU32::new(0)).collect();
        for round in 1..=20 {
            each(&all, |one| {
                one.fetch_add(1, SeqCst);
            });
            assert!(all.iter().all(|one| one.load(SeqCst) == round));
        }
        each(&all[..0], |_| unreachable!());
    }

    /// Work that starts other work and waits for it does not hold up everything.
    #[test]
    fn work_can_have_work_of_its_own() {
        static DONE: AtomicU32 = AtomicU32::new(0);
        static OUTER: Group = Group::new();
        for _ in 0..64 {
            OUTER.start(|| {
                let inner: &'static Group = Box::leak(Box::default());
                for _ in 0..4 {
                    inner.start(|| {
                        DONE.fetch_add(1, SeqCst);
                    });
                }
                inner.wait();
            });
        }
        OUTER.wait();
        assert_eq!(DONE.load(SeqCst), 256);
    }
}

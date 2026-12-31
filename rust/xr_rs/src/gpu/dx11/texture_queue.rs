//! Textures whose load waits for a thread or runs on one. A texture may be deleted before its turn comes: then its load
//! must not begin, and one that runs must be over first.
//! `graphics/textures.rs` uses it. The threads are the engine's.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, MutexGuard};

#[derive(Clone, Copy, PartialEq)]
enum Load {
    Waits,
    Runs,
}

/// By the address of the texture, which nothing here looks into
#[derive(Default)]
pub struct Queue {
    loads: Mutex<Option<HashMap<usize, Load>>>,
    over: Condvar,
}

impl Queue {
    const fn new() -> Self {
        Self { loads: Mutex::new(None), over: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Option<HashMap<usize, Load>>> {
        self.loads.lock().unwrap()
    }

    /// Whether it was not in there
    pub fn add(&self, texture: usize) -> bool {
        let mut all = self.lock();
        let all = all.get_or_insert_default();
        let is_new = !all.contains_key(&texture);
        if is_new {
            all.insert(texture, Load::Waits);
        }
        is_new
    }

    /// Whether there still is something to load. Of two threads that ask only one gets it.
    pub fn begin(&self, texture: usize) -> bool {
        match self.lock().get_or_insert_default().get_mut(&texture) {
            Some(load) if *load == Load::Waits => {
                *load = Load::Runs;
                true
            }
            _ => false,
        }
    }

    pub fn end(&self, texture: usize) {
        self.lock().get_or_insert_default().remove(&texture);
        self.over.notify_all();
    }

    pub fn forget(&self, texture: usize) {
        let runs = |all: &mut Option<HashMap<usize, Load>>| all.get_or_insert_default().get(&texture) == Some(&Load::Runs);
        let mut all = self.over.wait_while(self.lock(), runs).unwrap();
        all.get_or_insert_default().remove(&texture);
    }
}

pub static QUEUE: Queue = Queue::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use std::thread;

    #[test]
    fn a_load_goes_through_once() {
        let queue = Queue::new();
        assert!(queue.add(1));
        assert!(!queue.add(1), "waits already");
        assert!(queue.begin(1));
        assert!(!queue.begin(1) && !queue.add(1), "runs already");
        queue.end(1);
        assert!(!queue.begin(1), "is over");
        assert!(queue.add(1), "an evicted one is loaded again");
    }

    #[test]
    fn a_deleted_texture_is_not_loaded() {
        let queue = Queue::new();
        queue.forget(1);
        queue.add(1);
        queue.add(2);
        queue.forget(1);
        assert!(!queue.begin(1) && queue.begin(2));
        // Another texture at the same address has a turn of its own.
        assert!(queue.add(1) && queue.begin(1));
    }

    /// Threads load while the owner deletes: nothing may be loaded once `forget` came back.
    #[test]
    fn deleting_waits_for_a_load_that_runs() {
        const TEXTURES: usize = 200;
        let queue = Queue::new();
        let alive: Vec<AtomicU32> = (0..TEXTURES).map(|_| AtomicU32::new(1)).collect();
        let [bad, loaded] = [AtomicU32::new(0), AtomicU32::new(0)];
        (0..TEXTURES).for_each(|at| assert!(queue.add(at)));
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for at in 0..TEXTURES {
                        if !queue.begin(at) {
                            continue;
                        }
                        for _ in 0..50 {
                            bad.fetch_add(1 - alive[at].load(SeqCst), SeqCst);
                            thread::yield_now();
                        }
                        loaded.fetch_add(1, SeqCst);
                        queue.end(at);
                    }
                });
            }
            // Under load the others may begin late, so wait for the first.
            while loaded.load(SeqCst) == 0 {
                thread::yield_now();
            }
            for at in (0..TEXTURES).rev() {
                queue.forget(at);
                alive[at].store(0, SeqCst);
            }
        });
        assert_eq!(bad.load(SeqCst), 0);
        assert!(loaded.load(SeqCst) > 0 && queue.lock().as_ref().unwrap().is_empty());
    }
}

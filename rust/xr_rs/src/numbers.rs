//! Numbers for things that come and go, instead of pointers to them. A number is never given twice while the game
//! runs, so one that was kept too long finds nothing, never something else. Not for saved games: the next start
//! begins anew.
//!
//! Finding takes no lock and may be done by any thread. That something was found does not keep it alive: whoever
//! uses it must know, as with a pointer, that it is not destroyed meanwhile.

use std::sync::atomic::{
    AtomicU32, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{Mutex, OnceLock, PoisonError};

const IN_CHUNK: usize = 1024;
const CHUNKS: usize = 64;

struct Slot {
    /// Goes up when the thing leaves. The upper half of its number
    turn: AtomicU32,
    /// 0: nothing here
    address: AtomicUsize,
}

struct Free {
    slots: Vec<u32>,
    used: u32,
}

/// Up to 65,536 things at a time.
pub struct Numbers {
    chunks: [OnceLock<Box<[Slot]>>; CHUNKS],
    free: Mutex<Free>,
}

impl Numbers {
    pub const fn new() -> Self {
        Self { chunks: [const { OnceLock::new() }; CHUNKS], free: Mutex::new(Free { slots: Vec::new(), used: 0 }) }
    }

    fn slot(&self, number: u64) -> Option<&Slot> {
        let index = number as u32 as usize;
        self.chunks.get(index / IN_CHUNK)?.get()?.get(index % IN_CHUNK)
    }

    /// A number for what is at `address`, which is not 0. Never 0 itself, unless there are too many things.
    pub fn give(&self, address: usize) -> u64 {
        let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let index = match free.slots.pop() {
            Some(index) => index,
            None if (free.used as usize) < CHUNKS * IN_CHUNK => {
                free.used += 1;
                free.used - 1
            }
            None => return 0,
        };
        let slot = &self.chunks[index as usize / IN_CHUNK].get_or_init(|| {
            (0..IN_CHUNK).map(|_| Slot { turn: AtomicU32::new(1), address: AtomicUsize::new(0) }).collect()
        })[index as usize % IN_CHUNK];
        slot.address.store(address, Release);
        (slot.turn.load(Relaxed) as u64) << 32 | index as u64
    }

    /// The thing is gone. A number that is not known, or no longer, does nothing.
    pub fn take_back(&self, number: u64) {
        let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(slot) = self.slot(number) else { return };
        let turn = slot.turn.load(Relaxed);
        if turn as u64 != number >> 32 || slot.address.load(Relaxed) == 0 {
            return;
        }
        slot.address.store(0, Release);
        // After the last turn the slot stays empty for ever, so that no number comes back
        if turn != u32::MAX {
            slot.turn.store(turn + 1, Release);
            free.slots.push(number as u32);
        }
    }

    /// Where the thing is, or None if it is gone.
    #[inline]
    pub fn find(&self, number: u64) -> Option<usize> {
        let slot = self.slot(number)?;
        let turn = (number >> 32) as u32;
        if slot.turn.load(Acquire) != turn {
            return None;
        }
        // If this is already the next thing, its turn is seen below, since that went up before
        let address = slot.address.load(Acquire);
        (address != 0 && slot.turn.load(Relaxed) == turn).then_some(address)
    }
}

impl Default for Numbers {
    fn default() -> Self {
        Self::new()
    }
}

/// Every `CObject` from its constructor to its destructor
static OBJECTS: Numbers = Numbers::new();

/// The `CObject` with this number (`CObject::number()`), or None if it is gone.
#[inline]
pub fn object(number: u64) -> Option<usize> {
    OBJECTS.find(number)
}

#[no_mangle]
pub extern "C" fn xr_rs_object_born(object: usize) -> u64 {
    OBJECTS.give(object)
}

#[no_mangle]
pub extern "C" fn xr_rs_object_gone(number: u64) {
    OBJECTS.take_back(number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    #[test]
    fn numbers_never_come_back() {
        let numbers = Numbers::new();
        let (mut here, mut gone, mut seen) = (HashMap::new(), Vec::new(), HashSet::new());
        let mut x = 1u32;
        for address in 1..50_000usize {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if x >> 30 != 0 || here.is_empty() {
                let n = numbers.give(address);
                assert!(n != 0 && seen.insert(n));
                here.insert(n, address);
            } else {
                let n = *here.keys().next().unwrap();
                here.remove(&n);
                numbers.take_back(n);
                numbers.take_back(n); // a second time does nothing
                gone.push(n);
            }
        }
        assert!(here.iter().all(|(&n, &address)| numbers.find(n) == Some(address)));
        assert!(gone.iter().all(|&n| numbers.find(n).is_none()));
        assert!([0, 7, u64::MAX, 1 << 32 | 65_535].iter().all(|&n| numbers.find(n).is_none()));
    }

    #[test]
    fn a_worn_out_slot_stays_empty() {
        let numbers = Numbers::new();
        let first = numbers.give(1);
        numbers.slot(first).unwrap().turn.store(u32::MAX, Relaxed);
        let last = (u32::MAX as u64) << 32 | first as u32 as u64;
        assert_eq!(numbers.find(last), Some(1));
        numbers.take_back(last);
        assert_eq!(numbers.find(last), None);
        assert_ne!(numbers.give(2) as u32, last as u32);
    }

    #[test]
    fn too_many_have_no_number() {
        let numbers = Numbers::new();
        let all: Vec<_> = (0..CHUNKS * IN_CHUNK).map(|i| numbers.give(i + 1)).collect();
        assert!(all.iter().all(|&n| n != 0));
        assert_eq!(numbers.give(1), 0);
        numbers.take_back(0);
        numbers.take_back(all[5]);
        assert_eq!(numbers.give(1) as u32, all[5] as u32);
    }

    #[test]
    fn found_beside_births_and_ends() {
        // Each thing's address is worked out from its number, so a wrong pair would be noticed
        let numbers = Numbers::new();
        let latest = std::sync::atomic::AtomicU64::new(0);
        let expected = Mutex::new(HashMap::new());
        std::thread::scope(|s| {
            let maker = s.spawn(|| {
                for address in 1..200_000usize {
                    let n = numbers.give(address);
                    if address % 64 == 0 {
                        expected.lock().unwrap().insert(n, address);
                    }
                    latest.store(n, Release);
                    numbers.take_back(n);
                }
            });
            let mut found = Vec::new();
            while !maker.is_finished() {
                let n = latest.load(Acquire);
                if let Some(address) = numbers.find(n) {
                    found.push((n, address));
                }
            }
            let expected = expected.lock().unwrap();
            assert!(found.iter().all(|(n, a)| expected.get(n).is_none_or(|e| e == a)));
        });
    }
}

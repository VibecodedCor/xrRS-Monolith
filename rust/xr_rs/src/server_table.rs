//! What the server knows of its objects by number: which object has a number, which numbers are free, and which
//! objects are to come back later, and which ones a new client has. Takes the place of `xrS_entities`,
//! `CID_Generator`, `svs_respawn` and `conn_spawned_ids` in `src/xrGame/xrServer.h`.
//!
//! What is done with them is in [`crate::game_server`]. Nobody is called from here.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::entities::fields::AbstractFields;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::collections::{HashSet, VecDeque};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering::Relaxed};

const NOBODY: u16 = 0xffff;
const ALL: usize = 1 << 16;

/// `CSE_Abstract` by its number. Others may look while the level's thread changes it, so each place is an atomic.
struct Objects {
    all: Box<[AtomicPtr<AbstractFields>]>,
    /// One bit for each number that is in use, to go through them quickly
    used: Box<[AtomicU64]>,
    count: AtomicU32,
}

impl Default for Objects {
    fn default() -> Self {
        Self { all: (0..ALL).map(|_| AtomicPtr::default()).collect(), used: (0..ALL / 64).map(|_| AtomicU64::new(0)).collect(), count: AtomicU32::new(0) }
    }
}

impl Objects {
    fn get(&self, id: u16) -> *mut AbstractFields {
        self.all[id as usize].load(Relaxed)
    }

    /// Whoever is there already stays.
    fn add(&self, id: u16, object: *mut AbstractFields) {
        if self.get(id).is_null() {
            self.set(id, object);
        }
    }

    fn set(&self, id: u16, object: *mut AbstractFields) {
        let was = self.all[id as usize].swap(object, Relaxed);
        let (word, bit) = (&self.used[id as usize / 64], 1 << (id % 64));
        match (was.is_null(), object.is_null()) {
            (true, false) => {
                word.fetch_or(bit, Relaxed);
                self.count.fetch_add(1, Relaxed);
            }
            (false, true) => {
                word.fetch_and(!bit, Relaxed);
                self.count.fetch_sub(1, Relaxed);
            }
            _ => {}
        }
    }

    /// The numbers in use from this one on, the smallest first
    fn from(&self, first: u32) -> impl Iterator<Item = u16> + '_ {
        let start = first as usize / 64;
        (start..self.used.len()).flat_map(move |i| {
            let mut bits = self.used[i].load(Relaxed);
            if i == start {
                bits &= !0 << (first % 64);
            }
            std::iter::from_fn(move || {
                let bit = (bits != 0).then(|| bits.trailing_zeros())?;
                bits &= bits - 1;
                Some((i as u32 * 64 + bit) as u16)
            })
        })
    }

    fn clear(&self) {
        for id in self.from(0) {
            self.set(id, null_mut());
        }
    }
}

const BLOCK: usize = 256;

/// 256 numbers that follow each other. The one that came back last goes out first.
#[derive(Clone, Copy)]
struct Block {
    count: usize,
    /// When one of them came back last
    time: u32,
    free: [u8; BLOCK],
}

impl Block {
    /// Is it to be used before this one? Whoever got a number back longest ago comes first, and then the first of them.
    fn is_before(&self, other: &Block) -> bool {
        self.count != 0 && (self.time < other.time || other.count == 0)
    }

    fn take(&mut self, place: usize) -> u8 {
        self.count -= 1;
        let low = self.free[place];
        self.free[place] = self.free[self.count];
        low
    }
}

/// The numbers that nobody has, as `CID_Generator` keeps them. Which number the next object gets shows in saves and
/// scripts, so the order is the same.
struct Numbers(Box<[Block]>);

impl Default for Numbers {
    fn default() -> Self {
        // 0 comes first and 0xfffe last. 0xffff is nobody's.
        let mut free = [0; BLOCK];
        for (i, low) in free.iter_mut().enumerate() {
            *low = (BLOCK - 1 - i) as u8;
        }
        let mut blocks = vec![Block { count: BLOCK, time: 0, free }; ALL / BLOCK].into_boxed_slice();
        let last = &mut blocks[ALL / BLOCK - 1];
        last.free.rotate_left(1);
        last.count -= 1;
        Self(blocks)
    }
}

impl Numbers {
    /// This number, or any for [`NOBODY`]. Nothing if somebody has it or all are gone.
    fn take(&mut self, id: u16) -> Option<u16> {
        if id != NOBODY {
            let block = &mut self.0[id as usize / BLOCK];
            let place = block.free[..block.count].iter().position(|&low| low == id as u8)?;
            block.take(place);
            return Some(id);
        }
        let mut best = 0;
        for i in 1..self.0.len() {
            if self.0[i].is_before(&self.0[best]) {
                best = i;
            }
        }
        let block = &mut self.0[best];
        let last = block.count.checked_sub(1)?;
        Some((best * BLOCK) as u16 + block.take(last) as u16)
    }

    /// Gives a number back. One that is free already stays where it is: the C++ would have given it to two objects.
    fn give(&mut self, id: u16, time: u32) {
        let block = &mut self.0[id as usize / BLOCK];
        block.time = time;
        if id != NOBODY && !block.free[..block.count].contains(&(id as u8)) {
            block.free[block.count] = id as u8;
            block.count += 1;
        }
    }

    fn count(&self) -> u32 {
        self.0.iter().map(|b| b.count as u32).sum()
    }
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub struct Table {
    objects: Objects,
    numbers: Mutex<Numbers>,
    /// When a phantom's object comes back: the earliest first, and among those of one time the one that was told first
    returns: Mutex<VecDeque<(u32, u16)>>,
    /// Which objects a client that has just come was sent
    sent: Mutex<HashSet<u16>>,
}

impl Table {
    /// Null if there is none
    pub fn object(&self, id: u16) -> *mut AbstractFields {
        self.objects.get(id)
    }

    /// Whoever has the number already stays.
    pub fn add(&self, id: u16, object: *mut AbstractFields) {
        self.objects.add(id, object);
    }

    pub fn remove(&self, id: u16) {
        self.objects.set(id, null_mut());
    }

    pub fn clear(&self) {
        self.objects.clear();
    }

    /// How many objects there are
    pub fn count(&self) -> u32 {
        self.objects.count.load(Relaxed)
    }

    /// This number, or any for [`NOBODY`]. Nothing if somebody has it or all are gone.
    pub fn take_number(&self, id: u16) -> Option<u16> {
        locked(&self.numbers).take(id)
    }

    pub fn give_number(&self, id: u16, time: u32) {
        locked(&self.numbers).give(id, time);
    }

    pub fn free_numbers(&self) -> u32 {
        locked(&self.numbers).count()
    }

    pub fn all_numbers_free(&self) {
        *locked(&self.numbers) = Numbers::default();
    }

    /// Remembers that a new client gets this object. True if it has it already
    pub fn mark_sent(&self, id: u16) -> bool {
        !locked(&self.sent).insert(id)
    }

    /// Another client is new.
    pub fn none_is_sent(&self) {
        locked(&self.sent).clear();
    }

    pub fn come_back(&self, time: u32, phantom: u16) {
        let mut returns = locked(&self.returns);
        let place = returns.partition_point(|&(other, _)| other <= time);
        returns.insert(place, (time, phantom));
    }

    /// The next phantom whose object is due, which is forgotten with this
    pub fn due(&self, now: u32) -> Option<u16> {
        let mut returns = locked(&self.returns);
        returns.front().is_some_and(|&(time, _)| time <= now).then(|| returns.pop_front())?.map(|(_, phantom)| phantom)
    }

    /// All numbers in use. Whoever carries something comes before it, and the actor, who has the number 0, first of all.
    ///
    /// # Safety
    /// The objects in the table live.
    pub unsafe fn order(&self) -> Vec<u16> {
        // SAFETY: as the caller promises
        self.order_by(|object| unsafe { (*object).id_parent })
    }

    fn order_by(&self, parent_of: impl Fn(*mut AbstractFields) -> u16) -> Vec<u16> {
        let mut order = Vec::with_capacity(self.objects.count.load(Relaxed) as usize);
        let mut is_visited = vec![false; ALL];
        let mut chain = Vec::new();
        for id in self.objects.from(0) {
            // Numbers are marked before their parents are followed, so that nobody goes in circles.
            let mut next = id;
            loop {
                let object = self.objects.get(next);
                if object.is_null() || std::mem::replace(&mut is_visited[next as usize], true) {
                    break;
                }
                chain.push(next);
                next = parent_of(object);
            }
            order.extend(chain.drain(..).rev());
        }
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(id: usize) -> *mut AbstractFields {
        (id + 1) as *mut AbstractFields
    }

    #[test]
    fn objects_by_number() {
        let o = Objects::default();
        for id in [5, 0, 63, 64, 0xfffe, 700] {
            o.add(id, object(id as usize));
        }
        o.add(5, object(9));
        assert_eq!((o.get(5), o.get(6), o.count.load(Relaxed)), (object(5), null_mut(), 6));
        assert_eq!(o.from(0).collect::<Vec<_>>(), [0, 5, 63, 64, 700, 0xfffe]);
        assert_eq!(o.from(64).collect::<Vec<_>>(), [64, 700, 0xfffe]);
        o.set(64, null_mut());
        o.set(64, null_mut());
        assert_eq!((o.from(6).collect::<Vec<_>>(), o.count.load(Relaxed)), (vec![63, 700, 0xfffe], 5));
        o.clear();
        assert_eq!((o.from(0).next(), o.count.load(Relaxed)), (None, 0));
    }

    #[test]
    fn numbers_go_out_and_come_back() {
        let mut n = Numbers::default();
        assert_eq!(n.count(), 0xffff);
        assert_eq!((n.take(0), n.take(0), n.take(NOBODY), n.take(NOBODY)), (Some(0), None, Some(1), Some(2)));
        n.give(1, 0);
        assert_eq!(n.take(NOBODY), Some(1)); // as scripts do that write an object and take its number again
        n.give(1, 10);
        n.give(1, 20);
        assert_eq!((n.take(NOBODY), n.count()), (Some(256), 0xffff - 3));
        let mut all: Vec<u16> = std::iter::from_fn(|| n.take(NOBODY)).collect();
        assert_eq!((all.len(), all[all.len() - 254]), (0xffff - 3, 1)); // the block that got one back latest is last
        all.sort_unstable();
        all.dedup();
        assert_eq!((all.len(), n.count(), n.take(NOBODY)), (0xffff - 3, 0, None));
        assert!(!all.contains(&NOBODY));
    }

    #[test]
    fn come_back_in_time() {
        let t = Table::default();
        for (time, phantom) in [(30, 1), (10, 2), (30, 3), (20, 4)] {
            t.come_back(time, phantom);
        }
        assert_eq!((t.due(9), t.due(10), t.due(10)), (None, Some(2), None));
        assert_eq!((t.due(99), t.due(99), t.due(99), t.due(99)), (Some(4), Some(1), Some(3), None));
    }

    #[test]
    fn parents_first() {
        let t = Table::default();
        let parents = [NOBODY, 3, NOBODY, 2, 5, 4, 77];
        for id in 0..parents.len() {
            t.objects.add(id as u16, object(id));
        }
        assert_eq!(t.order_by(|o| parents[o as usize - 1]), [0, 2, 3, 1, 5, 4, 6]);
    }

    #[test]
    fn each_is_sent_once() {
        let t = Table::default();
        let sent = [7, 9, 7].map(|id| t.mark_sent(id));
        t.none_is_sent();
        assert_eq!((sent, t.mark_sent(7)), ([false, false, true], false));
    }
}

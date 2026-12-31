//! The store of shared strings, `str_container` in `src/xrCore/xrstring.cpp`.
//!
//! Every `shared_str` of the engine points to an entry here, and there is one
//! entry for each text, so two of them are equal when their pointers are. An
//! entry never moves and is never removed while the store exists.
//!
//! The entry itself (`str_value`) belongs to the C++: all of the engine reads
//! its fields and changes its reference counter inline. So the store keeps
//! room for it that it never looks into, and the C++ fills it.
//!
//! Differences from the C++:
//! * looking up a text takes no lock. An entry is complete before others can
//!   see it, and does not change after that;
//! * entry and text lie in one place, in the order in which they came;
//! * the hash is a different one. It is not used anywhere else.
//!
//! # Looking up without a lock
//!
//! The table has a fixed number of slots, each the head of a linked list. It
//! never grows and is never rebuilt, so a lookup cannot meet a table that is
//! being changed; with more strings the lists only get longer.
//!
//! A thread that adds a string holds the lock of `blocks`, so there is one at
//! a time. It looks through the slot again, writes header, text and the C++
//! side's entry into memory that nobody else knows, with `next` set to the
//! present head, and only then makes the entry the new head. That store is
//! `Release` and the load of the head in a lookup is `Acquire`: whoever sees
//! the new head sees everything that was written before it, and by way of
//! `next` all older entries, each of which was published the same way.
//!
//! So a lookup at the time of an insert sees the list with the new entry or
//! without it, never a part of one. If it does not find its text it takes the
//! lock and looks again, and with the lock held the list is up to date. That
//! is why two threads can never both add the same text.
//!
//! Nothing here is written again after that, with one exception: the C++ side
//! changes the reference counter in its entry, which the store never reads.
//! That counter frees nothing. A string without references stays, as in the
//! C++, and the next lookup finds it at its old address.
//!
//! Memory is only given back in `drop`, all of it at once. That needs the
//! only access there is (`&mut`), so no lookup can be on its way then. In the
//! game each `shared_str` holds a reference to the store, whose counter is
//! atomic, and the last one to go deletes it.

use core::ffi::{c_char, c_void};
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::alloc::{alloc, alloc_zeroed, dealloc, handle_alloc_error, Layout};
use std::sync::Mutex;

/// Slots of the hash table, as in the C++.
const SLOTS: usize = if cfg!(miri) { 4 } else { 1 << 19 };
/// Strings are put into blocks of this size. Longer ones get their own.
const BLOCK: usize = 4 * 1024 * 1024;
const ALIGN: usize = 8;

/// Fills the room for the C++ side's entry: the room, the text and its
/// length, which ends with a zero.
pub type Make = unsafe extern "C" fn(node: *mut c_void, text: *mut c_char, hash: u64, len: u32);

/// What the store keeps in front of each entry. After it come the C++ side's
/// entry and the text.
#[repr(C)]
struct Header {
    /// The next one in the same slot. Set before the entry can be seen.
    next: *mut Header,
    hash: u64,
    len: u32,
}

const HEADER: usize = size_of::<Header>().next_multiple_of(ALIGN);

struct Blocks {
    all: Vec<(*mut u8, Layout)>,
    /// The free part of the block in use.
    free: *mut u8,
    left: usize,
    /// Size of all blocks together.
    bytes: u64,
}

impl Blocks {
    fn block(&mut self, size: usize) -> *mut u8 {
        let layout = Layout::from_size_align(size, ALIGN).expect("a string of this length fits into memory");
        // SAFETY: size is never 0.
        let p = unsafe { alloc(layout) };
        if p.is_null() {
            handle_alloc_error(layout);
        }
        self.all.push((p, layout));
        self.bytes += size as u64;
        p
    }

    fn take(&mut self, size: usize) -> *mut u8 {
        let size = size.next_multiple_of(ALIGN);
        if size > BLOCK / 4 {
            return self.block(size);
        }
        if size > self.left {
            self.free = self.block(BLOCK);
            self.left = BLOCK;
        }
        let p = self.free;
        // SAFETY: there are `left` bytes from here on, and size is not more.
        self.free = unsafe { p.add(size) };
        self.left -= size;
        p
    }
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub bytes: u64,
    pub blocks: u32,
    pub count: u32,
    /// Most strings in one slot.
    pub longest: u32,
}

pub struct Strings {
    slots: Box<[AtomicPtr<Header>]>,
    /// Also the lock for adding a string.
    blocks: Mutex<Blocks>,
    /// Bytes from an entry of the C++ side to its text.
    node_size: usize,
    make: Make,
}

// SAFETY: the raw pointers are to memory of the store, which lives as long as
// it does. Entries are only written before they are published in `slots`.
unsafe impl Send for Strings {}
unsafe impl Sync for Strings {}

/// Eight bytes at a time: multiply to twice the width and fold.
pub(crate) fn hash(text: &[u8]) -> u64 {
    fn mix(h: u64, word: u64) -> u64 {
        let m = u128::from(h ^ word) * 0x9E37_79B9_7F4A_7C15_u128;
        (m as u64) ^ ((m >> 64) as u64)
    }
    let mut h = mix(0x51_7C_C1_B7_27_22_0A_95, text.len() as u64);
    let word = |at: usize| u64::from_le_bytes(text[at..at + 8].try_into().unwrap());
    let half = |at: usize| u64::from(u32::from_le_bytes(text[at..at + 4].try_into().unwrap()));
    let n = text.len();
    if n >= 8 {
        let mut at = 0;
        while at + 8 < n {
            h = mix(h, word(at));
            at += 8;
        }
        // The last eight, some of them for a second time
        h = mix(h, word(n - 8));
    } else if n >= 4 {
        h = mix(h, half(0) << 32 | half(n - 4));
    } else if n != 0 {
        h = mix(h, u64::from(text[0]) << 16 | u64::from(text[n / 2]) << 8 | u64::from(text[n - 1]));
    }
    h
}

impl Strings {
    /// `node_size` is the size of the C++ side's entry, which `make` fills.
    pub fn new(node_size: usize, make: Make) -> Self {
        let layout = Layout::array::<AtomicPtr<Header>>(SLOTS).unwrap();
        // SAFETY: the layout is not empty, and zeroes are null pointers.
        let slots = unsafe {
            let p = alloc_zeroed(layout) as *mut AtomicPtr<Header>;
            if p.is_null() {
                handle_alloc_error(layout);
            }
            Box::from_raw(ptr::slice_from_raw_parts_mut(p, SLOTS))
        };
        let blocks = Blocks { all: Vec::with_capacity(16), free: ptr::null_mut(), left: 0, bytes: 0 };
        Strings { slots, blocks: Mutex::new(blocks), node_size: node_size.next_multiple_of(ALIGN), make }
    }

    fn node(&self, header: *mut Header) -> *mut c_void {
        // SAFETY: the room for the C++ side's entry follows the header.
        unsafe { header.cast::<u8>().add(HEADER).cast() }
    }

    /// Looks through a slot from `from` on.
    fn find(&self, from: *mut Header, hash: u64, text: &[u8]) -> Option<*mut c_void> {
        let mut at = from;
        while !at.is_null() {
            // SAFETY: a header that is in a slot is complete and stays, and so
            // does its text, which is len bytes long.
            unsafe {
                let h = &*at;
                if h.hash == hash && h.len as usize == text.len() {
                    let its = at.cast::<u8>().add(HEADER + self.node_size);
                    if core::slice::from_raw_parts(its, text.len()) == text {
                        return Some(self.node(at));
                    }
                }
                at = h.next;
            }
        }
        None
    }

    /// `dock`: the entry of this text, a new one if there is none. The text
    /// must not contain a zero and must be shorter than 4 GB.
    pub fn dock(&self, text: &[u8]) -> *mut c_void {
        let len = u32::try_from(text.len()).expect("a shared string is shorter than 4 GB");
        let hash = hash(text);
        let slot = &self.slots[hash as usize % SLOTS];
        // Most of the time the string is already there.
        let head = slot.load(Ordering::Acquire);
        if let Some(node) = self.find(head, hash, text) {
            return node;
        }

        let mut blocks = self.blocks.lock().unwrap_or_else(|e| e.into_inner());
        // Another thread may have added it in the meantime. Nobody can now.
        let head = slot.load(Ordering::Acquire);
        if let Some(node) = self.find(head, hash, text) {
            return node;
        }
        let header = blocks.take(HEADER + self.node_size + text.len() + 1).cast::<Header>();
        let node = self.node(header);
        // SAFETY: take gave room for all three, which nobody else knows yet.
        unsafe {
            header.write(Header { next: head, hash, len });
            let its = header.cast::<u8>().add(HEADER + self.node_size);
            ptr::copy_nonoverlapping(text.as_ptr(), its, text.len());
            its.add(text.len()).write(0);
            (self.make)(node, its.cast(), hash, len);
        }
        slot.store(header, Ordering::Release);
        node
    }

    /// Calls `f` with every entry, slot by slot, and the number of its slot.
    pub fn each(&self, mut f: impl FnMut(*mut c_void, usize)) {
        for (i, slot) in self.slots.iter().enumerate() {
            let mut at = slot.load(Ordering::Acquire);
            while !at.is_null() {
                f(self.node(at), i);
                // SAFETY: as in find.
                at = unsafe { (*at).next };
            }
        }
    }

    pub fn stats(&self) -> Stats {
        let mut s = Stats::default();
        let (mut slot, mut in_slot) = (usize::MAX, 0);
        self.each(|_, i| {
            in_slot = if i == slot { in_slot + 1 } else { 1 };
            slot = i;
            s.count += 1;
            s.longest = s.longest.max(in_slot);
        });
        let blocks = self.blocks.lock().unwrap_or_else(|e| e.into_inner());
        s.blocks = blocks.all.len() as u32;
        s.bytes = blocks.bytes + (SLOTS * size_of::<AtomicPtr<Header>>()) as u64;
        s
    }
}

impl Drop for Strings {
    fn drop(&mut self) {
        let blocks = self.blocks.get_mut().unwrap_or_else(|e| e.into_inner());
        for (p, layout) in blocks.all.drain(..) {
            // SAFETY: allocated in block with this layout.
            unsafe { dealloc(p, layout) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[repr(C)]
    struct Node {
        text: *const c_char,
        hash: u64,
        len: u32,
    }

    unsafe extern "C" fn make(node: *mut c_void, text: *mut c_char, hash: u64, len: u32) {
        node.cast::<Node>().write(Node { text, hash, len });
    }

    fn store() -> Strings {
        Strings::new(size_of::<Node>(), make)
    }

    fn text(node: *mut c_void) -> Vec<u8> {
        let n = unsafe { &*node.cast::<Node>() };
        let s = unsafe { core::ffi::CStr::from_ptr(n.text) }.to_bytes().to_vec();
        assert_eq!(s.len(), n.len as usize);
        assert_eq!(hash(&s), n.hash);
        s
    }

    #[test]
    fn one_entry_for_each_text() {
        let s = store();
        let words = [&b""[..], b"a", b"b", b"A", b"actor", b"actor\xff", b"level_01", b"level_012", b"level_01\x01"];
        let nodes: Vec<_> = words.iter().map(|w| s.dock(w)).collect();
        for (w, n) in words.iter().zip(&nodes) {
            assert_eq!(s.dock(w), *n);
            assert_eq!(text(*n), *w);
        }
        assert_eq!(nodes.iter().collect::<HashSet<_>>().len(), words.len());
        assert_eq!(s.stats().count as usize, words.len());
    }

    #[test]
    #[cfg_attr(miri, ignore)] // takes too long
    fn more_strings_than_slots() {
        let s = store();
        let n = SLOTS as u32 + SLOTS as u32 / 2;
        let nodes: Vec<_> = (0..n).map(|i| s.dock(format!("name_{i}").as_bytes())).collect();
        for i in (0..n).step_by(7) {
            assert_eq!(s.dock(format!("name_{i}").as_bytes()), nodes[i as usize]);
            assert_eq!(text(nodes[i as usize]), format!("name_{i}").as_bytes());
        }
        let stats = s.stats();
        assert_eq!(stats.count, n);
        // A bad hash would put many into one slot.
        assert!(stats.longest > 1 && stats.longest < 16, "{stats:?}");
        assert!(stats.blocks > 1);
    }

    #[test]
    #[cfg_attr(miri, ignore)]
    fn long_strings_get_their_own_block() {
        let s = store();
        let first = s.dock(b"first");
        let long = vec![b'x'; BLOCK + 5];
        let node = s.dock(&long);
        assert_eq!(text(node), long);
        assert_eq!(s.dock(&long), node);
        s.dock(b"second");
        assert_eq!(s.dock(b"first"), first);
        assert_eq!(s.stats().blocks, 2);
    }

    /// Threads add, look up and let go of texts for a while: some that all
    /// use, some of their own, some that share a slot. No text may ever be
    /// seen at two addresses, and what a thread holds must stay as it was.
    ///
    /// `XR_RS_STRESS_SECONDS` sets the time, and `--nocapture` shows the counts:
    /// `cargo test --release --lib strings::tests::stress -- --nocapture`
    #[test]
    fn stress() {
        use std::sync::atomic::{AtomicU64, AtomicUsize};
        use std::time::{Duration, Instant};
        const SHARED: usize = if cfg!(miri) { 12 } else { 50_000 };
        const HELD: usize = if cfg!(miri) { 4 } else { 500 };
        let threads = if cfg!(miri) { 3 } else { 2 * std::thread::available_parallelism().map_or(8, |n| n.get()).max(8) };
        let seconds = std::env::var("XR_RS_STRESS_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(2.0);

        let (mut rounds, lookups, mut strings) = (0, AtomicU64::new(0), 0);
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        // A new store each round, because texts are only new once.
        while rounds == 0 || (!cfg!(miri) && Instant::now() < end) {
            let s = store();
            // Where the first thread that got a shared text found it.
            let places: Vec<AtomicUsize> = (0..SHARED).map(|_| AtomicUsize::new(0)).collect();
            let barrier = std::sync::Barrier::new(threads);
            let own_texts = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for t in 0..threads {
                    let (s, places, barrier, lookups, own_texts) = (&s, &places, &barrier, &lookups, &own_texts);
                    scope.spawn(move || {
                        let mut x = 0x9E37_79B9_u64 * (t as u64 + 1) + rounds;
                        let mut random = move || {
                            x ^= x << 13;
                            x ^= x >> 7;
                            x ^= x << 17;
                            (x >> 11) as usize
                        };
                        let mut held: Vec<(String, usize)> = Vec::new();
                        let mut own: Vec<(String, usize)> = Vec::new();
                        barrier.wait();
                        for step in 0..SHARED * 2 {
                            // All walk through the shared texts at about the same place, so
                            // that several want to add the same one at the same moment.
                            let (text, place) = match random() % 8 {
                                0 => {
                                    let text = format!("own {t} {step}");
                                    let place = s.dock(text.as_bytes()) as usize;
                                    own.push((text.clone(), place));
                                    (text, place)
                                }
                                1 if !own.is_empty() => {
                                    let (text, before) = own[random() % own.len()].clone();
                                    let place = s.dock(text.as_bytes()) as usize;
                                    assert_eq!(place, before, "{text} has two entries");
                                    (text, place)
                                }
                                _ => {
                                    let i = (step / 2 + random() % 4) % SHARED;
                                    let text = format!("shared {i}");
                                    let place = s.dock(text.as_bytes()) as usize;
                                    if let Err(first) = places[i].compare_exchange(0, place, Ordering::Relaxed, Ordering::Relaxed) {
                                        assert_eq!(place, first, "{text} has two entries");
                                    }
                                    (text, place)
                                }
                            };
                            assert_eq!(super::tests::text(place as *mut c_void), text.as_bytes());
                            // Hold it for a while, then let go of any.
                            if held.len() == HELD {
                                let (text, place) = held.swap_remove(random() % HELD);
                                assert_eq!(super::tests::text(place as *mut c_void), text.as_bytes());
                                assert_eq!(s.dock(text.as_bytes()) as usize, place, "{text} has moved");
                            }
                            held.push((text, place));
                        }
                        for (text, place) in held.iter().chain(&own) {
                            assert_eq!(super::tests::text(*place as *mut c_void), text.as_bytes());
                        }
                        own_texts.fetch_add(own.len(), Ordering::Relaxed);
                        lookups.fetch_add(SHARED as u64 * 2, Ordering::Relaxed);
                    });
                }
            });
            let mut seen = HashSet::new();
            s.each(|node, _| assert!(seen.insert(text(node)), "a text is there twice"));
            let shared = places.iter().filter(|p| p.load(Ordering::Relaxed) != 0).count();
            assert_eq!(seen.len(), shared + own_texts.load(Ordering::Relaxed));
            strings += seen.len();
            rounds += 1;
        }
        println!("{threads} threads, {rounds} rounds, {lookups:?} lookups, {strings} strings added, each once");
    }
}

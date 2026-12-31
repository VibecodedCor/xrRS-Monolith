//! The cache of decoded sound, ported from `SoundRender_Cache.cpp`.
//!
//! A fixed number of equally large lines, kept in order of last use. Every sound has a table
//! with one entry per block: the line that holds it, or [`FREE`]. A block that is not in memory
//! takes the line that was not used for the longest time, and the sound that had it loses it.
//!
//! The C++ keeps a pointer from each line to the table entry that names it. Here that is
//! [`Entry`], a table and a position in it, so a table must stay where it is while lines point to it.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `CAT_FREE`: this block is not in memory.
pub const FREE: u16 = 0xffff;
const NONE: u16 = FREE;

/// A table entry some line points back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry(NonNull<u16>);

#[derive(Clone, Copy, Debug)]
struct Line {
    prev: u16,
    next: u16,
    user: Option<Entry>,
}

/// The lines in order of use. Knows nothing about the sound data itself.
#[derive(Debug, Default)]
pub struct Cache {
    lines: Vec<Line>,
    first: u16,
    last: u16,
    line_bytes: u32,
    /// Since they were last taken, which another thread may do at any time.
    pub hits: AtomicU32,
    pub misses: AtomicU32,
}

/// Lines needed for a cache of `kilobytes`. The engine takes twice what was asked for, "to avoid
/// bad configs".
pub fn line_count(kilobytes: u32, line_bytes: u32) -> u32 {
    (kilobytes.wrapping_mul(2).wrapping_mul(1024) / line_bytes).wrapping_add(1)
}

/// Blocks in the table of a sound (`cat_create`), rounded up.
pub fn block_count(bytes: u32, line_bytes: u32) -> u32 {
    bytes / line_bytes + (bytes % line_bytes != 0) as u32
}

impl Cache {
    /// `None` if there are more lines than a table entry can name.
    pub fn new(kilobytes: u32, line_bytes: u32) -> Option<Cache> {
        let count = line_count(kilobytes, line_bytes);
        if count >= FREE as u32 {
            return None;
        }
        let mut cache = Cache { lines: Vec::new(), first: 0, last: 0, line_bytes, ..Cache::default() };
        cache.format(count as u16);
        Some(cache)
    }

    pub fn line_bytes(&self) -> u32 {
        self.line_bytes
    }

    pub fn lines(&self) -> u32 {
        self.lines.len() as u32
    }

    fn format(&mut self, count: u16) {
        self.lines.clear();
        self.lines.extend((0..count).map(|i| Line {
            prev: if i == 0 { NONE } else { i - 1 },
            next: if i == count - 1 { NONE } else { i + 1 },
            user: None,
        }));
        self.first = 0;
        self.last = count - 1;
    }

    fn move_to_top(&mut self, at: u16) {
        if at == self.first {
            return;
        }
        let Line { prev, next, .. } = self.lines[at as usize];
        if at == self.last {
            self.last = prev;
        }
        if prev != NONE {
            self.lines[prev as usize].next = next;
        }
        if next != NONE {
            self.lines[next as usize].prev = prev;
        }
        self.lines[at as usize].prev = NONE;
        self.lines[at as usize].next = self.first;
        self.lines[self.first as usize].prev = at;
        self.first = at;
    }

    /// Makes sure block `id` of a sound has a line, and marks it as just used. True if the line
    /// is new and has to be filled. Block numbers past the end start over.
    ///
    /// # Safety
    /// `table` must point to `size` entries, `size` must not be 0, and the table must stay in
    /// place until [`Cache::purge`] or the end of the cache.
    pub unsafe fn request(&mut self, table: NonNull<u16>, size: u32, id: u32) -> bool {
        let entry = Entry(table.add((id % size) as usize));
        let line = entry.0.read();
        if line != FREE {
            self.hits.fetch_add(1, Relaxed);
            self.move_to_top(line);
            return false;
        }
        self.misses.fetch_add(1, Relaxed);
        self.move_to_top(self.last);
        let top = &mut self.lines[self.first as usize];
        if let Some(old) = top.user.replace(entry) {
            old.0.write(FREE);
        }
        entry.0.write(self.first);
        true
    }

    /// Forgets everything and tells the sounds.
    ///
    /// # Safety
    /// The tables given to [`Cache::request`] since the last purge must still be there.
    pub unsafe fn purge(&mut self) {
        for line in &mut self.lines {
            if let Some(entry) = line.user.take() {
                entry.0.write(FREE);
            }
        }
        self.format(self.lines.len() as u16);
    }

    /// Lines from the last used to the one that goes next. For tests and the engine's check mode.
    pub fn order(&self) -> impl Iterator<Item = u16> + '_ {
        let mut at = if self.lines.is_empty() { NONE } else { self.first };
        core::iter::from_fn(move || {
            let line = self.lines.get(at as usize)?;
            Some(core::mem::replace(&mut at, line.next))
        })
    }
}

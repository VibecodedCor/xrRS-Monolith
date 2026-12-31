//! Lists for the length of one step, in memory that each thread keeps. The C++ has them on the stack (`ALLOCA`).

use std::cell::{Cell, UnsafeCell};
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

/// What the memory consists of: a line of the processor's cache. If the speed of a body lies across two of them,
/// the quick stepper takes 1.7 times as long.
#[derive(Clone, Copy)]
#[repr(align(64))]
struct Unit(#[allow(dead_code)] [u64; 8]);

/// The memory of a thread. Lists take it from the front to the back. When the last one of them has ended, all of it is
/// free again: a step ends its lists in any order, but none outlives it.
struct Store {
    /// The last block is the one in use. Those before it were too small and only wait for their lists to end.
    blocks: UnsafeCell<Vec<Box<[Unit]>>>,
    /// What is still free of the last block
    next: Cell<*mut Unit>,
    left: Cell<usize>,
    /// How many lists there are
    lists: Cell<usize>,
}

thread_local! {
    static STORE: Store = const {
        Store { blocks: UnsafeCell::new(Vec::new()), next: Cell::new(std::ptr::null_mut()), left: Cell::new(0), lists: Cell::new(0) }
    };
}

impl Store {
    /// Memory for `room` units, which may hold anything
    #[inline(always)]
    fn take(&self, room: usize) -> NonNull<Unit> {
        if room > self.left.get() || self.next.get().is_null() {
            self.grow(room);
        }
        let start = self.next.get();
        self.left.set(self.left.get() - room);
        self.next.set(start.wrapping_add(room));
        self.lists.set(self.lists.get() + 1);
        // SAFETY: `grow` has made a block, so it is not null.
        unsafe { NonNull::new_unchecked(start) }
    }

    #[cold]
    #[inline(never)]
    fn grow(&self, room: usize) {
        // SAFETY: only here and in `give_back` is this list used, for a moment, and by this thread alone. Moving a box
        // does not move what is in it.
        let blocks = unsafe { &mut *self.blocks.get() };
        let size = (2 * blocks.last().map_or(0, |b| b.len())).max(room).max(1024);
        blocks.push(vec![Unit([0; 8]); size].into_boxed_slice());
        if let Some(block) = blocks.last_mut() {
            self.next.set(block.as_mut_ptr());
            self.left.set(size);
        }
    }

    #[inline(always)]
    fn give_back(&self) {
        let lists = self.lists.get() - 1;
        self.lists.set(lists);
        if lists == 0 {
            // SAFETY: as in `grow`. Nobody has any of this memory now.
            let blocks = unsafe { &mut *self.blocks.get() };
            if blocks.len() > 1 {
                blocks.drain(..blocks.len() - 1);
            }
            if let Some(block) = blocks.last_mut() {
                self.next.set(block.as_mut_ptr());
                self.left.set(block.len());
            }
        }
    }
}

/// A list of up to a fixed number of plain values. Its memory goes back to its thread at the end.
pub struct Scratch<T: Copy> {
    memory: NonNull<T>,
    room: usize,
    count: usize,
    kind: PhantomData<T>,
}

impl<T: Copy> Scratch<T> {
    /// An empty list with room for `room`
    #[inline]
    pub fn with_room(room: usize) -> Scratch<T> {
        const { assert!(align_of::<T>() <= align_of::<Unit>()) };
        let size = room.checked_mul(size_of::<T>()).expect("no room").div_ceil(size_of::<Unit>());
        Scratch { memory: STORE.with(|store| store.take(size)).cast(), room, count: 0, kind: PhantomData }
    }

    pub fn filled(count: usize, value: T) -> Scratch<T> {
        let mut list: Scratch<T> = Scratch::with_room(count);
        for i in 0..count {
            // SAFETY: there is room for `count`.
            unsafe { list.start().add(i).write(value) };
        }
        list.count = count;
        list
    }

    /// The same with memory for `spare` more after the end, which hold `value` too. Only [`Self::start`] reaches them.
    pub fn filled_with_spare(count: usize, spare: usize, value: T) -> Scratch<T> {
        let mut list = Scratch::filled(count + spare, value);
        list.count = count;
        list
    }

    pub fn push(&mut self, value: T) {
        assert!(self.count < self.room, "no room");
        // SAFETY: there is room, as just checked.
        unsafe { self.start().add(self.count).write(value) };
        self.count += 1;
    }

    pub fn extend(&mut self, values: impl IntoIterator<Item = T>) {
        for value in values {
            self.push(value);
        }
    }

    pub fn start(&mut self) -> *mut T {
        self.memory.as_ptr()
    }
}

impl<T: Copy> Deref for Scratch<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        // SAFETY: the first `count` have been written, and the memory is aligned for `T`.
        unsafe { std::slice::from_raw_parts(self.memory.as_ptr(), self.count) }
    }
}

impl<T: Copy> DerefMut for Scratch<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: as above
        unsafe { std::slice::from_raw_parts_mut(self.start(), self.count) }
    }
}

impl<'a, T: Copy> IntoIterator for &'a Scratch<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T: Copy> IntoIterator for &'a mut Scratch<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<T: Copy> Drop for Scratch<T> {
    #[inline]
    fn drop(&mut self) {
        STORE.with(Store::give_back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_do_not_share_memory_and_give_it_back() {
        let first = {
            let mut a = Scratch::filled(100, 1.5f32);
            let mut b = Scratch::<[u8; 3]>::with_room(3);
            b.extend([[1, 2, 3], [4, 5, 6]]);
            a[99] = 2.5;
            assert_eq!((a.len(), a[0], a[99], &b[..]), (100, 1.5, 2.5, &[[1, 2, 3], [4, 5, 6]][..]));
            a.as_ptr()
        };
        let again = Scratch::filled(100, 0.0f32);
        assert_eq!(first, again.as_ptr());
        assert!(again.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn more_room_than_there_was() {
        let small = Scratch::filled(10, 7u32);
        let large = Scratch::filled(100_000, 1.0f64);
        let larger = Scratch::filled(300_000, 2.0f64);
        drop(small);
        assert!(large.iter().all(|&v| v == 1.0) && larger.iter().all(|&v| v == 2.0));
        drop((larger, large));
        let again = Scratch::filled(300_000, 3.0f64);
        assert_eq!((again[0], again[299_999]), (3.0, 3.0));
    }

    #[test]
    #[should_panic(expected = "no room")]
    fn no_more_than_the_room() {
        let mut list = Scratch::with_room(1);
        for _ in 0..1000 {
            list.push([0u64; 8]);
        }
    }
}

//! Lists of objects that are called in the order of their priority, such as every frame. They belong to
//! `CRegistrator` of `src/xrEngine/pure.h`. All of them are there from the start, see [`crate::engine_device`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
//!
//! An object may add and remove others while it is called, or start another walk over the same list.
//! So nothing of the list is held during a call.

use crate::frame_calls::Work;
use core::ffi::c_void;

/// `REG_PRIORITY_INVALID`: removed, but still in the list
const REMOVED: i32 = -1;
/// `REG_PRIORITY_CAPTURE`: if the first object has it no other is called
const CAPTURE: i32 = 0x7fff_ffff;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub object: usize,
    pub priority: i32,
    pub flags: u32, // of nobody
}

/// Where a walk is: 0 before its start
pub type Position = u32;
const LAST: Position = u32::MAX;

#[derive(Debug, Default)]
pub struct CallbackList {
    entries: Vec<Entry>,
    walking: bool,
    changed: bool,
}

unsafe extern "C" {
    /// The order of objects with the same priority is up to it, so it has to be the one that the engine always used.
    fn qsort(first: *mut c_void, count: usize, size: usize, compare: extern "C" fn(*const Entry, *const Entry) -> i32);
}

/// The difference does not fit for a removed object and one with `CAPTURE`: then the
/// removed one goes first, and the other one is not alone any more.
extern "C" fn compare(a: *const Entry, b: *const Entry) -> i32 {
    unsafe { (*b).priority.wrapping_sub((*a).priority) }
}

impl CallbackList {
    pub const fn new() -> Self {
        CallbackList { entries: Vec::new(), walking: false, changed: false }
    }
    fn sort(&mut self) {
        let e = &mut self.entries;
        if !e.is_empty() {
            unsafe { qsort(e.as_mut_ptr().cast(), e.len(), size_of::<Entry>(), compare) };
        }
        while e.last().is_some_and(|e| e.priority == REMOVED) {
            e.pop();
        }
        self.changed = false;
    }

    /// Sorts now, or after the walk.
    fn change(&mut self) {
        if self.walking {
            self.changed = true;
        } else {
            self.sort();
        }
    }

    pub fn add(&mut self, entry: Entry) {
        self.entries.push(entry);
        self.change();
    }

    pub fn remove(&mut self, object: usize) {
        self.entries.iter_mut().filter(|e| e.object == object).for_each(|e| e.priority = REMOVED);
        self.change();
    }

    /// `Process`, an object at a time: whom to call next. After the last one the list is sorted, if
    /// it was changed. As in the C++ a walk over an empty list never ends: what is added to it is
    /// sorted after the next walk only.
    pub fn next(&mut self, at: &mut Position) -> Option<usize> {
        if *at == 0 {
            self.walking = true;
            let first = self.entries.first()?;
            if first.priority == CAPTURE {
                *at = LAST;
                return Some(first.object);
            }
        }
        if *at != LAST {
            while let Some(e) = self.entries.get(*at as usize) {
                *at += 1;
                if e.priority != REMOVED {
                    return Some(e.object);
                }
            }
        }
        if self.changed {
            self.sort();
        }
        self.walking = false;
        None
    }
}

// ---- C interface --------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_callbacks_add(l: &mut CallbackList, object: usize, priority: i32, flags: u32) {
    l.add(Entry { object, priority, flags });
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_callbacks_remove(l: &mut CallbackList, object: usize) {
    l.remove(object);
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_callbacks_clear(l: &mut CallbackList) {
    l.entries.clear();
}

/// A whole walk: `call` for one object after the other. What it throws comes out here as it is.
///
/// # Safety
/// `l` must stay until the end, and `call` must take its objects.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_callbacks_call_all(l: *mut CallbackList, call: Work) {
    let mut at = 0;
    // The list is borrowed for as long as `next` takes, not during the call.
    while let Some(object) = unsafe { (*l).next(&mut at) } {
        unsafe { call(object as *mut c_void) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(object: usize, priority: i32) -> Entry {
        Entry { object, priority, flags: 0 }
    }

    fn walk(l: &mut CallbackList, mut called: impl FnMut(&mut CallbackList, usize)) -> Vec<usize> {
        let (mut at, mut all) = (0, vec![]);
        while let Some(o) = l.next(&mut at) {
            all.push(o);
            called(l, o);
        }
        all
    }

    #[test]
    fn by_priority_and_changed_on_the_way() {
        let mut l = CallbackList::default();
        [(1, 10), (2, 30), (3, 20)].into_iter().for_each(|(o, p)| l.add(entry(o, p)));
        assert_eq!(walk(&mut l, |_, _| {}), [2, 3, 1]);
        let called = walk(&mut l, |l, o| {
            if o == 2 {
                l.remove(3);
                l.add(entry(4, 40));
            }
        });
        assert_eq!(called, [2, 1, 4]);
        assert_eq!(walk(&mut l, |_, _| {}), [4, 2, 1]);
        l.add(entry(5, CAPTURE));
        assert_eq!(walk(&mut l, |_, _| {}), [5]);
        l.remove(5);
        assert_eq!(walk(&mut l, |_, _| {}), [4, 2, 1]);
    }

    #[test]
    fn a_walk_over_nothing_goes_on() {
        let mut l = CallbackList::default();
        assert_eq!(walk(&mut l, |_, _| {}), []);
        l.add(entry(1, 10));
        l.add(entry(2, 20));
        assert_eq!(walk(&mut l, |_, _| {}), [1, 2]);
        assert_eq!(walk(&mut l, |_, _| {}), [2, 1]);
    }
}

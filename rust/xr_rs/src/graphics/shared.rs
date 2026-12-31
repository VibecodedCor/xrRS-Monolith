//! Things that are given out again when somebody asks for the same one: counted, and freed when nobody has them any more. They are
//! found by what is in them, compiled shaders by their name.
//!
//! X-Ray had a list for each kind in `CResourceManager`, and each kind took itself out when it was deleted.

use super::choice::Ids;
use super::resources::{Contents, Names};
use super::textures::{xr_rs_texture_drop, Texture};
use core::ops::Deref;
use std::ptr::null_mut;
use std::sync::atomic::{
    AtomicU32,
    Ordering::{AcqRel, Acquire, Relaxed},
};
use std::sync::{LazyLock, Mutex};

/// All there are
#[derive(Default)]
pub(super) struct Tables {
    pub states: Contents,
    pub signatures: Contents,
    pub buffers: Contents,
    pub constants: Contents,
    pub declarations: Contents,
    pub geometries: Contents,
    pub lists: Contents,
    pub passes: Contents,
    pub elements: Contents,
    pub shaders: Contents,
    /// Compiled ones of each kind
    pub codes: [Names; 6],
    pub ids: Ids,
}
// SAFETY: what the names belong to goes only after it was taken out under the lock.
unsafe impl Send for Tables {}
impl Tables {
    /// Nothing of C++ may be called in `work`, and no [`Held`] dropped: this lock is the last one that anybody takes.
    pub fn with<R>(work: impl FnOnce(&mut Tables) -> R) -> R {
        static TABLES: LazyLock<Mutex<Tables>> = LazyLock::new(Default::default);
        work(&mut TABLES.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// Something that is counted
pub trait Counted {
    fn references(&self) -> &AtomicU32;
    /// Takes back a count. The last one frees it.
    /// # Safety
    /// It is a living one, and the count was the caller's.
    unsafe fn give_back(this: *mut Self);
}
impl Counted for Texture {
    fn references(&self) -> &AtomicU32 {
        Texture::count(self)
    }
    unsafe fn give_back(this: *mut Self) {
        xr_rs_texture_drop(this);
    }
}

/// A count of a thing, or none. In C++ a `resptr_core`.
#[repr(transparent)]
pub struct Held<T: Counted>(*mut T);
impl<T: Counted> Held<T> {
    pub const NONE: Self = Held(null_mut());
    /// Takes over a count that somebody had, or null
    /// # Safety
    /// It is a living one.
    pub unsafe fn over(thing: *mut T) -> Self {
        Held(thing)
    }
    /// One more count
    /// # Safety
    /// It is a living one, or null.
    pub unsafe fn of(thing: *mut T) -> Self {
        if let Some(thing) = thing.as_ref() {
            thing.references().fetch_add(1, Relaxed);
        }
        Held(thing)
    }
    pub fn at(&self) -> *mut T {
        self.0
    }
    /// The count goes to somebody else.
    pub fn give(self) -> *mut T {
        core::mem::ManuallyDrop::new(self).0
    }
    pub fn get(&self) -> Option<&T> {
        // SAFETY: it lives as long as somebody has a count.
        unsafe { self.0.as_ref() }
    }
}
impl<T: Counted> Default for Held<T> {
    fn default() -> Self {
        Self::NONE
    }
}
impl<T: Counted> Clone for Held<T> {
    fn clone(&self) -> Self {
        // SAFETY: this one has a count.
        unsafe { Held::of(self.0) }
    }
}
impl<T: Counted> Drop for Held<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the count was this one's.
            unsafe { T::give_back(self.0) }
        }
    }
}

/// One that is in [`Tables`]
pub(super) trait Shared: Sized {
    fn count(&self) -> &AtomicU32;
    /// Takes it out.
    fn leave(&self, tables: &mut Tables);
    /// Nobody has it any more, and it is in no table. What it has is dropped after this.
    fn end(&mut self) {}
}
impl<T: Shared> Counted for T {
    fn references(&self) -> &AtomicU32 {
        self.count()
    }
    unsafe fn give_back(this: *mut Self) {
        let count = (*this).count();
        // The last one goes only under the lock, so that nobody is given a thing that is about to go.
        if count.fetch_update(AcqRel, Relaxed, |n| (n > 1).then(|| n - 1)).is_ok() {
            return;
        }
        let gone = Tables::with(|tables| {
            if count.fetch_sub(1, AcqRel) != 1 {
                return None;
            }
            (*this).leave(tables);
            Some(Box::from_raw(this))
        });
        if let Some(mut gone) = gone {
            gone.end();
        }
    }
}
/// One that is found by what is in it
pub(super) trait ByContent: Shared {
    fn table(tables: &mut Tables) -> &mut Contents;
    /// It is a new one.
    fn begin(&mut self, _: &mut Tables) {}
}

/// The one with this content, or `new`: and whether it is new
pub(super) fn same_or_new<T: ByContent>(content: &[u64], new: T) -> (Held<T>, bool) {
    let mut new = Some(Box::new(new));
    let found = Tables::with(|tables| {
        let same = T::table(tables).find(content) as *mut T;
        if !same.is_null() {
            // SAFETY: what is in a table is alive, and goes only under this lock.
            return (unsafe { Held::of(same) }, false);
        }
        let mut new = new.take().unwrap();
        new.begin(tables);
        let made = Box::into_raw(new);
        T::table(tables).add(made as usize, content);
        (Held(made), true)
    });
    // One that was not needed goes here, not under the lock.
    drop(new);
    found
}

/// For one whose last count somebody took back who knows nothing of tables: frees it, unless it was given out again meanwhile.
/// # Safety
/// `this` is an address of one that was in the table.
pub(super) unsafe fn unused<T: ByContent>(this: *mut T) {
    let gone = Tables::with(|tables| {
        // It may be gone already: it can have been given out and back again.
        let is_there = T::table(tables).has(this as usize);
        (is_there && (*this).count().load(Acquire) == 0).then(|| {
            (*this).leave(tables);
            Box::from_raw(this)
        })
    });
    if let Some(mut gone) = gone {
        gone.end();
    }
}

/// A list with an end for C++, as in `std::vector`. It is the list of somebody else.
#[repr(C)]
pub struct Seen<T> {
    first: *const T,
    end: *const T,
    room: *const T,
}
impl<T> Seen<T> {
    pub fn of(list: &[T]) -> Self {
        let end = list.as_ptr_range().end;
        Seen { first: list.as_ptr(), end, room: end }
    }
}
impl<T> Deref for Seen<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        let count = (self.end as usize - self.first as usize) / size_of::<T>();
        // SAFETY: whoever has this has the list too. An empty one of C++ has no place.
        if count == 0 { &[] } else { unsafe { core::slice::from_raw_parts(self.first, count) } }
    }
}

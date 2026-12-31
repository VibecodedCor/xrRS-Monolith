//! A list whose memory is of Rust and that C++ reads: `XrRsThings` of the renderer, `ShaderBus::list` of the engine.

use core::mem::ManuallyDrop;
use core::ops::Deref;

/// The parts of a `Vec`. All zero is an empty one. It is not freed by itself, because C++ holds it by value.
#[repr(C)]
pub struct List<T> {
    first: *mut T,
    pub(crate) count: usize,
    pub(crate) room: usize,
}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl<T> Deref for List<T> {
    type Target = [T];
    #[inline(always)]
    fn deref(&self) -> &[T] {
        // SAFETY: made of a Vec in `with`, or empty. C++ only makes the count smaller.
        if self.count == 0 { &[] } else { unsafe { core::slice::from_raw_parts(self.first, self.count) } }
    }
}

impl<T> List<T> {
    pub(crate) const EMPTY: Self = Self { first: core::ptr::null_mut(), count: 0, room: 0 };
    /// Changes it as a `Vec`.
    #[inline(always)]
    pub(crate) fn with<R>(&mut self, work: impl FnOnce(&mut Vec<T>) -> R) -> R {
        // SAFETY: as above
        let mut list = ManuallyDrop::new(match self.room {
            0 => Vec::new(),
            room => unsafe { Vec::from_raw_parts(self.first, self.count, room) },
        });
        let result = work(&mut list);
        (self.first, self.count, self.room) = (list.as_mut_ptr(), list.len(), list.capacity());
        result
    }
    #[inline(always)]
    pub(crate) fn push(&mut self, thing: T) {
        self.with(|list| list.push(thing));
    }
    pub(crate) fn clear(&mut self) {
        self.with(Vec::clear);
    }
    pub(crate) fn free(&mut self) {
        self.with(|list| *list = Vec::new());
        self.room = 0;
    }
}

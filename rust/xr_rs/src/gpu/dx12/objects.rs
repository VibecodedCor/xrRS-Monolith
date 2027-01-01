//! What the engine holds of the graphics card, and what it asks a picture to be.

#![allow(non_snake_case)]

pub use crate::gpu::objects::*;

/// The graphics card itself. There is only one, [`gpu`](super::gpu::gpu); this says whether it is open.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Device1(pub Object);
impl Device1 {
    pub const NONE: Self = Self(core::ptr::null_mut());
    pub fn is_none(self) -> bool {
        self.0.is_null()
    }
    /// # Safety
    /// It is open.
    pub(in crate::gpu) unsafe fn Release(self) -> u32 {
        Any(self.0).Release()
    }
}

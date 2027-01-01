//! The graphics card as code in Rust gets it from the engine for one call, and what it makes there.

use super::line::line;
use super::objects::{Any, Device1, Object};
use crate::math::Vec4;

/// A thing that was made here
pub struct Owned(pub Object);
impl Owned {
    /// None if it could not be made
    pub fn make(call: impl FnOnce(*mut Object) -> i32) -> Option<Self> {
        let mut object = core::ptr::null_mut();
        (call(&mut object) >= 0).then_some(Self(object))
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { Any(self.0).Release() };
        }
    }
}

/// Both alive as long as this is
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Card {
    pub device: Device1,
    pub context: Object,
}
impl Card {
    pub fn clear(&self, target: Object, color: &Vec4) {
        unsafe { line(self.context).clear_colours(target, &[color.x, color.y, color.z, color.w]) }
    }
    /// Left, top, width, height, and the range of depths
    pub fn set_viewport(&self, count: u32, v: &[f32; 6]) {
        unsafe { line(self.context).viewport((count != 0).then_some(*v)) }
    }
}

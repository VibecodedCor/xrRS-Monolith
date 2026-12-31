//! The graphics card as code in Rust gets it from the engine for one call, and what it makes there.

use super::context::{Functions, Object};
use super::objects::{Any, Device1};
use crate::math::Vec4;

/// An object of Direct3D that was made here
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

/// `ID3D11Device*` and `ID3D11DeviceContext*`, both alive as long as this is
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Card {
    pub device: Device1,
    pub context: Object,
}
impl Card {
    pub fn functions(&self) -> &Functions {
        unsafe { &**self.context.cast::<*const Functions>() }
    }
    pub fn clear(&self, target: Object, color: &Vec4) {
        unsafe { (self.functions().ClearRenderTargetView)(self.context, target, (color as *const Vec4).cast()) }
    }
    /// Left, top, width, height, and the range of depths
    pub fn set_viewport(&self, count: u32, v: &[f32; 6]) {
        unsafe { (self.functions().RSSetViewports)(self.context, count, (v as *const [f32; 6]).cast()) }
    }
}

//! What the engine holds: counted things of our own. They begin like an object of Windows, so that whoever only counts them does not
//! have to know which of the two it has.

use super::code::Code;
use super::memory::Buffer;
use super::objects::{Answer, Id, Object};
use super::picture::{Picture, View};
use super::questions::Asked;
use crate::graphics::states::{Blend, DepthStencil, Rasterizer};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::ffi::CString;

/// What it is
pub enum Body {
    Card,
    /// A line of its own, or none: then it is the one of the thread that draws
    Line(Option<Box<super::line::Own>>),
    /// What such a line has written down
    Listed(super::line::Listed),
    Picture(Picture),
    Buffer(Buffer),
    View(View),
    Code(Code),
    /// Its place among the samplers
    Sampler(super::heaps::Slot),
    Sides(Rasterizer),
    Depth(DepthStencil),
    Blend(Blend),
    Layout(Vec<Element>),
    Asked(Asked),
}
/// One part of a vertex
pub struct Element {
    pub name: CString,
    pub number: u32,
    pub format: u32,
    pub slot: u32,
    pub offset: u32,
    pub per_instance: bool,
    pub step: u32,
}

#[repr(C)]
struct Table {
    query: unsafe extern "system" fn(Object, *const Id, *mut Object) -> Answer,
    add: unsafe extern "system" fn(Object) -> u32,
    release: unsafe extern "system" fn(Object) -> u32,
}
static TABLE: Table = Table { query, add, release };

#[repr(C)]
pub struct Thing {
    table: *const Table,
    count: AtomicU32,
    /// Of no other thing, also not of one that is gone
    pub id: u64,
    pub body: Body,
}

unsafe extern "system" fn query(_: Object, _: *const Id, to: *mut Object) -> Answer {
    *to = core::ptr::null_mut();
    0x8000_4002_u32 as i32 // E_NOINTERFACE
}
unsafe extern "system" fn add(me: Object) -> u32 {
    (*me.cast::<Thing>()).count.fetch_add(1, Ordering::Relaxed) + 1
}
unsafe extern "system" fn release(me: Object) -> u32 {
    let left = (*me.cast::<Thing>()).count.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(me.cast::<Thing>()));
    }
    left
}

/// Counted once, for who asked for it
pub fn new(body: Body) -> Object {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Box::into_raw(Box::new(Thing { table: &TABLE, count: AtomicU32::new(1), id: NEXT.fetch_add(1, Ordering::Relaxed), body })).cast()
}
/// # Safety
/// For all of these: null, or a living one from here.
pub unsafe fn of<'a>(object: Object) -> Option<&'a Thing> {
    object.cast::<Thing>().as_ref()
}
pub unsafe fn id(object: Object) -> u64 {
    of(object).map_or(0, |t| t.id)
}
macro_rules! as_kind {
    ($($name:ident $kind:ident $type:ty;)*) => {$(
        pub unsafe fn $name<'a>(object: Object) -> Option<&'a $type> {
            match &of(object)?.body {
                Body::$kind(it) => Some(it),
                _ => None,
            }
        }
    )*};
}
as_kind! {
    picture Picture Picture;
    buffer Buffer Buffer;
    view View View;
    code Code Code;
    sampler Sampler super::heaps::Slot;
    sides Sides Rasterizer;
    depth Depth DepthStencil;
    blend Blend Blend;
    layout Layout Vec<Element>;
    asked Asked Asked;
    listed Listed super::line::Listed;
}

/// Holds a thing as long as this is there. It may be none.
#[derive(Debug)]
pub struct Held(Object);
impl Held {
    pub const NONE: Self = Self(core::ptr::null_mut());
    pub unsafe fn new(object: Object) -> Self {
        if !object.is_null() {
            add(object);
        }
        Self(object)
    }
    pub fn get(&self) -> Object {
        self.0
    }
    /// Whether it is another one now
    pub unsafe fn set(&mut self, to: Object) -> bool {
        let is_new = self.0 != to;
        if is_new {
            *self = Self::new(to);
        }
        is_new
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: counted in `new`
            unsafe { release(self.0) };
        }
    }
}

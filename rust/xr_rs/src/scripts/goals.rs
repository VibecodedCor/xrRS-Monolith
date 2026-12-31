//! What planners know, want and remember, as scripts have it: `world_property`, `world_state` and `property_storage`. The rules are in
//! `stalkers/states.rs`, and the planner classes in [`super::planners`].

use super::bind::offer::{known, overload, New, Nothing, Read};
use super::bind::whole::Whole;
use super::lua::State as Lua;
use crate::stalkers::ffi::{
    xr_rs_state_add, xr_rs_state_compare, xr_rs_state_free, xr_rs_state_includes, xr_rs_state_property, xr_rs_state_remove, xr_rs_state_share,
};
use crate::stalkers::states::{Property, State, Storage};
use core::ptr::null;
use std::sync::Arc;

/// `CWorldState`: a share of a list, or null for one without properties
#[repr(transparent)]
pub struct World(*const State);

impl World {
    pub fn list(&self) -> *const State {
        self.0
    }
    pub fn share(&self) -> Arc<State> {
        // SAFETY: it has a share of its own, which stays.
        unsafe { crate::stalkers::ffi::share(self.0) }
    }
    pub fn share_of(list: *const State) -> Self {
        // SAFETY: whoever has the list has a share of it.
        Self(unsafe { xr_rs_state_share(list) })
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // SAFETY: this is its share.
        unsafe { xr_rs_state_free(self.0) }
    }
}

/// `CPropertyStorage`
#[repr(transparent)]
pub struct Memory(*mut Storage);

impl Memory {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(Box::into_raw(Box::default()))
    }
    pub fn list(&self) -> *const Storage {
        self.0
    }
    pub fn all(&self) -> Vec<Property> {
        // SAFETY: as below. Nothing keeps a reference to it. So in the next two.
        unsafe { (*self.0).0.clone() }
    }
    pub fn set(&self, id: u32, value: bool) {
        unsafe { (*self.0).set(id, value) }
    }
    pub fn clear(&self) {
        unsafe { (*self.0).0.clear() }
    }
    pub fn copy(&self) -> Self {
        // SAFETY: it is there as long as this is.
        Self(Box::into_raw(Box::new(unsafe { (*self.0).clone() })))
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        unsafe { drop(Box::from_raw(self.0)) }
    }
}
known!(Property = "CWorldProperty", World = "CWorldState", Memory = "CPropertyStorage");

type W = *mut World;

/// # Safety
/// Its classes are open.
pub unsafe fn offer_goals(l: *mut Lua) {
    Whole::<Property>::new(c"world_property")
        .made_by(|id: u32, value: bool| Property { id, value })
        .functions(vec![
            (c"condition", vec![overload(|p: *const Property| f64::from((*p).id))]),
            (c"value", vec![overload(|p: *const Property| (*p).value)]),
            (c"__lt", vec![overload(|p: *const Property, other: Property| *p < other)]),
            (c"__eq", vec![overload(|p: *const Property, other: Property| *p == other)]),
        ])
        .register(l, None);
    Whole::<World>::new(c"world_state")
        .made_by(|| World(null()))
        .made_by(|from: Read<World>| World(xr_rs_state_share((*from.0).0)))
        .functions(vec![
            (c"add_property", vec![overload(|w: W, p: Property| {
                xr_rs_state_add(&raw mut (*w).0, p.id, p.value as i32);
                Nothing
            })]),
            (c"remove_property", vec![overload(|w: W, id: u32| {
                xr_rs_state_remove(&raw mut (*w).0, id);
                Nothing
            })]),
            (c"clear", vec![overload(|w: W| {
                *w = World(null());
                Nothing
            })]),
            (c"includes", vec![overload(|w: *const World, other: Read<World>| xr_rs_state_includes((*w).0, (*other.0).0) != 0)]),
            // C++ gave a place in the list, which the next change took away.
            (c"property", vec![overload(|w: *const World, id: u32| xr_rs_state_property((*w).0, id).as_ref().map(|p| New(*p)))]),
            (c"__lt", vec![overload(|w: *const World, other: Read<World>| xr_rs_state_compare((*w).0, (*other.0).0) < 0)]),
            (c"__eq", vec![overload(|w: *const World, other: Read<World>| xr_rs_state_compare((*w).0, (*other.0).0) == 0)]),
        ])
        .register(l, None);
    Whole::<Memory>::new(c"property_storage")
        .made_by(|| Memory::new())
        .functions(vec![
            (c"set_property", vec![overload(|m: *mut Memory, id: u32, value: bool| {
                (*(*m).0).set(id, value);
                Nothing
            })]),
            (c"property", vec![overload(|m: *const Memory, id: u32| (*(*m).0).get(id))]),
        ])
        .register(l, None);
}

//! C interface of planners, declared for C++ in `src/xrGame/xr_rs_plans.h`.
//!
//! A state of the world is a share of a list that nobody changes: whoever changes one that others have gets a copy of
//! their own. Null is a state without properties.

use super::states::{Property, State, Storage};
use std::sync::Arc;

type StatePointer = *const State;

/// # Safety
/// `state` must be null or a state that somebody has a share of.
pub unsafe fn share(state: StatePointer) -> Arc<State> {
    if state.is_null() {
        return Arc::default();
    }
    Arc::increment_strong_count(state);
    Arc::from_raw(state)
}

unsafe fn look<'a>(state: StatePointer) -> &'a [Property] {
    state.as_ref().map_or(&[], State::list)
}

fn give(state: Arc<State>) -> StatePointer {
    Arc::into_raw(state)
}

/// Changes a state in place.
unsafe fn change(state: *mut StatePointer, change: impl FnOnce(&mut State)) {
    let mut own = if (*state).is_null() { Arc::default() } else { Arc::from_raw(*state) };
    change(Arc::make_mut(&mut own));
    *state = give(own);
}

macro_rules! entries {
    ($($(#[$doc:meta])* fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)? $body:block)*) => {
        $(
            $(#[$doc])*
            /// # Safety
            /// Objects must come from the functions here that make them and not be freed yet. What is written to must be
            /// writable.
            #[no_mangle]
            pub unsafe extern "C" fn $name($($arg: $type),*) $(-> $result)? $body
        )*
    };
}

entries! {
    fn xr_rs_state_share(state: StatePointer) -> StatePointer {
        if !state.is_null() {
            Arc::increment_strong_count(state);
        }
        state
    }

    fn xr_rs_state_free(state: StatePointer) {
        if !state.is_null() {
            Arc::decrement_strong_count(state);
        }
    }

    fn xr_rs_state_add(state: *mut StatePointer, id: u32, value: i32) {
        change(state, |s| s.add(Property { id, value: value != 0 }));
    }

    fn xr_rs_state_remove(state: *mut StatePointer, id: u32) {
        change(state, |s| s.remove(id));
    }

    /// The property with this number, or the next one, or null
    fn xr_rs_state_property(state: StatePointer, id: u32) -> *const Property {
        state.as_ref().and_then(|s| s.property(id)).map_or(std::ptr::null(), |p| p)
    }

    fn xr_rs_state_includes(state: StatePointer, other: StatePointer) -> i32 {
        share(state).includes(&share(other)) as i32
    }

    /// -1, 0 or 1: which state comes first
    fn xr_rs_state_compare(a: StatePointer, b: StatePointer) -> i32 {
        look(a).cmp(look(b)) as i32
    }

    fn xr_rs_storage_get(storage: *const Storage, id: u32) -> i32 {
        (*storage).get(id) as i32
    }
}

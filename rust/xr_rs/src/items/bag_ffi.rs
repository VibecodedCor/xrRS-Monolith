//! The C interface of what somebody carries. Keep it in step with `src/xrGame/xr_rs_bag.h`.

use super::bag::{Bag, BagKept, Carried, Chest, List, Slot};
use core::ffi::{c_char, c_void, CStr};

const _: () = {
    use core::mem::size_of;
    assert!(size_of::<Carried>() == 16 && size_of::<List>() == 16 && size_of::<Slot>() == 24 && size_of::<Bag>() == 96 && size_of::<Chest>() == 48);
};

// The safety of all of these rests on the C++ side keeping to the header. While the game is asked it may come back here
// with the same bag: everything in it that changes is in a cell. What the game throws goes through to C++.

#[unsafe(no_mangle)]
pub extern "C-unwind" fn xr_rs_bag_activate(bag: &BagKept, slot: u16, by_force: bool) {
    bag.activate(slot, by_force);
}

#[unsafe(no_mangle)]
// Searches. Null: there is none

/// `Action`. `has_pda`: the PDA is a thing, not only a window.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn xr_rs_bag_action(bag: &BagKept, command: u32, flags: u32, has_pda: bool) -> bool {
    bag.action(command, flags, has_pda)
}


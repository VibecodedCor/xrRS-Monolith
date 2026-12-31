// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! What ODE tells the outside, and the random order of the quick stepper. A test rig can hand in a table, which hears
//! the messages and puts things into the same order on both sides.

use std::cell::Cell;
use std::hash::{BuildHasher, RandomState};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering};

/// `XrRsOdeOutside` in `oracle/physics_ode/outside.h`. Any of them may be missing.
#[repr(C)]
pub struct Outside {
    say: Option<unsafe extern "C" fn(Message, f32)>,
    shuffle: Option<unsafe extern "C" fn(*mut i32, i32)>,
}

/// What can go wrong, with a number
#[repr(i32)]
pub enum Message {
    /// The exact solver gave up at a step of this size.
    GaveUp,
    /// A joint gave a row of friction that is limited by a row that is not there: this one.
    BadFriction,
    /// A world went away before the joints in a group that it had.
    GroupedJoint,
}

static OUTSIDE: AtomicPtr<Outside> = AtomicPtr::new(null_mut());

fn outside() -> Option<&'static Outside> {
    // SAFETY: xr_rs_ode_set_outside wants a table that stays.
    unsafe { OUTSIDE.load(Ordering::Acquire).as_ref() }
}

/// `dMessage`: like the C++, to the standard error output, which the game does not show
pub fn say(what: Message, value: f32) {
    if let Some(say) = outside().and_then(|o| o.say) {
        // SAFETY: it takes only numbers.
        return unsafe { say(what, value) };
    }
    match what {
        Message::GaveUp => eprintln!("ODE Message 3: LCP internal error, s <= 0 (s={value:e})"),
        Message::BadFriction => {
            eprintln!("ODE Message 3: a joint's friction depends on row {value}, which is not there: it gets no friction")
        }
        Message::GroupedJoint => eprintln!("ODE Message: warning: destroying world containing grouped joints"),
    }
}

/// Puts the numbers in a random order. The C++ took `std::shuffle` with a generator for each thread, which began with
/// a random number of the system. So does this.
pub fn shuffle(order: &mut [i32]) {
    if let Some(shuffle) = outside().and_then(|o| o.shuffle) {
        // SAFETY: a list and its length
        return unsafe { shuffle(order.as_mut_ptr(), order.len() as i32) };
    }
    thread_local!(static STATE: Cell<u64> = Cell::new(RandomState::new().hash_one(0)));
    STATE.with(|state| {
        for i in (1..order.len()).rev() {
            // SplitMix64
            state.set(state.get().wrapping_add(0x9E37_79B9_7F4A_7C15));
            let mut z = state.get();
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            order.swap(i, ((u128::from(z) * (i as u128 + 1)) >> 64) as usize);
        }
    });
}

/// Only for the test rigs
///
/// # Safety
/// The table must be valid until the program ends, and its functions do what their names say.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ode_set_outside(table: *const Outside) {
    OUTSIDE.store(table.cast_mut(), Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_order_is_as_likely() {
        let mut seen = [0; 27];
        for _ in 0..6000 {
            let mut order = [0, 1, 2];
            shuffle(&mut order);
            seen[(order[0] * 9 + order[1] * 3 + order[2]) as usize] += 1;
        }
        let orders: Vec<_> = seen.into_iter().filter(|&n| n > 0).collect();
        assert_eq!(orders.len(), 6);
        assert!(orders.iter().all(|n| (850..1150).contains(n)), "{orders:?}");
    }
}

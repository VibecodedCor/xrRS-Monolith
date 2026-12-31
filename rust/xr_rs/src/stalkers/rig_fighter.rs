//! [`Fighter`] as `CAI_Stalker` called it when that was C++, for the rigs.
#![allow(clippy::missing_safety_doc)]

use super::*;
use crate::rules::aim::{Line, Shooter};
use crate::stalkers::moves::Moves;
use crate::stop::if_thrown;

/// `XrRsStalkerFighterHost`
#[repr(C)]
pub struct CHost {
    ctx: *mut c_void,
    ask: unsafe extern "C" fn(ctx: *mut c_void, what: u32, a: u32, b: u32) -> u32,
    told: Told,
    /// Something was thrown, and nothing more is to be asked.
    thrown: Cell<i32>,
}

impl CHost {
    fn put(&self, what: u32, a: u32, b: u32) -> u32 {
        // SAFETY: the host is what the rig makes.
        let answer = unsafe { (self.ask)(self.ctx, what, a, b) };
        if_thrown(self.thrown.get() != 0);
        answer
    }

    fn rule<A: Question>(&self, work: impl FnOnce(&Host<A>)) {
        until_thrown(|| work(&Host { ask: &|what: A, a, b| self.put(what.number(), a, b), told: &self.told }));
    }

    fn own(&self, work: impl FnOnce(&Host<Ask>)) {
        until_thrown(|| work(&Host { ask: &|what, a, b| self.put(what as u32, a, b), told: &self.told }));
    }
}

// ---- what he does with a gun ----

/// `is_exact`: does the shot go where the head should look?
#[no_mangle]
pub unsafe extern "C" fn xr_rs_stalker_rig_line_of_fire(moves: &Moves, shooter: &Shooter, is_exact: &mut bool) -> Line {
    let (line, exact) = aim::line_of_fire(moves.stance(), shooter);
    *is_exact = exact;
    line
}

/// He looks for a cover again.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_stalker_fighter_doubt_cover(fighter: &Fighter) {
    fighter.doubt_cover();
}

/// He cannot take it now.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_stalker_fighter_leave(fighter: &Fighter, thing: Thing) {
    fighter.left.borrow_mut().push(thing);
}

/// He takes what he had left. 0: that is none
#[no_mangle]
pub unsafe extern "C" fn xr_rs_stalker_fighter_take_left(fighter: &Fighter, thing: Thing) -> i32 {
    fighter.take_left(thing).into()
}

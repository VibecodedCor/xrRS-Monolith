//! What the engine has bound itself, so that it is not bound again.
//!
//! The first part of the state of the graphics card that Rust owns: the samplers of all six kinds of shaders, and how the
//! sides of triangles are drawn. In the game 1,383 calls of a frame set what was set already, nearly all of them
//! samplers of shaders that have none.
//!
//! Who changes these behind the engine's back (a library, code that calls Direct3D itself) has to be followed by
//! [`xr_rs_bound_forget`]. Direct3D keeps a share of what is bound, so the address of a bound object is never that of
//! another one later.

use super::context::Object;
use super::state::{SAMPLERS, STAGES};
use core::ptr::null_mut;

/// In `known`, behind a bit for each stage
const SIDES: u32 = 1 << STAGES;

/// `XrRsBoundStates`. All zeros: nothing is known.
#[repr(C)]
pub struct Bound {
    /// In the order of [`super::state::State::stages`]
    pub samplers: [[Object; SAMPLERS]; STAGES],
    pub sides: Object,
    /// Behind so many samplers of a stage there are only nulls
    pub used: [u32; STAGES],
    pub known: u32,
    /// For the report: calls the engine wanted, and those that were not needed
    pub wanted: u64,
    pub left_out: u64,
}

impl Bound {
    /// The samplers of one stage, given as numbers. True if Direct3D has to be told.
    fn stage(&mut self, stage: usize, handles: &[u32], object: &impl Fn(u32) -> Object) -> bool {
        let handles = &handles[..handles.len().min(SAMPLERS)];
        let is_known = self.known & 1 << stage != 0;
        if is_known && handles.is_empty() && self.used[stage] == 0 {
            return false;
        }
        let end = if is_known { handles.len().max(self.used[stage] as usize) } else { SAMPLERS };
        let (mut changed, mut used) = (!is_known, 0);
        for (i, now) in self.samplers[stage][..end].iter_mut().enumerate() {
            let new = handles.get(i).map_or(null_mut(), |&h| object(h));
            changed |= *now != new;
            *now = new;
            if !new.is_null() {
                used = i as u32 + 1;
            }
        }
        self.used[stage] = used;
        self.known |= 1 << stage;
        changed
    }
    /// One bit for each stage that Direct3D has to be told about, with what is now in `samplers`
    pub fn all_stages(&mut self, handles: [&[u32]; STAGES], object: impl Fn(u32) -> Object) -> u32 {
        let mut todo = 0;
        for (i, h) in handles.into_iter().enumerate() {
            todo |= (self.stage(i, h, &object) as u32) << i;
        }
        self.wanted += STAGES as u64;
        self.left_out += STAGES as u64 - todo.count_ones() as u64;
        todo
    }
    pub fn forget(&mut self, which: u32) {
        self.known &= !which;
    }
    pub fn set_sides(&mut self, new: Object) -> bool {
        let changed = self.known & SIDES == 0 || self.sides != new;
        self.sides = new;
        self.known |= SIDES;
        self.wanted += 1;
        self.left_out += !changed as u64;
        changed
    }
}

/// Somebody else has changed these (a bit for each stage, then one for the sides): the next time they are set.
#[no_mangle]
pub extern "C" fn xr_rs_bound_forget(bound: &mut Bound, which: u32) {
    bound.forget(which);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed() {
        assert_eq!(size_of::<Bound>(), 824);
        let object = |n: usize| n as Object;
        let mut b: Bound = unsafe { core::mem::zeroed() };
        let mut second = object(16);
        let of = |second| move |h| if h == 0 { object(8) } else if h == 1 { second } else { null_mut() };
        let none: [&[u32]; STAGES] = [&[]; STAGES];
        let mut some = none;
        some[1] = &[0, u32::MAX, 1];
        assert_eq!(b.all_stages(some, of(second)), 0b11_1111); // nothing was known
        assert_eq!(b.samplers[1][..4], [object(8), null_mut(), object(16), null_mut()]);
        assert_eq!(b.all_stages(some, of(second)), 0);
        second = object(24); // made anew for another filter
        assert_eq!(b.all_stages(some, of(second)), 0b10);
        assert_eq!(b.all_stages(none, of(second)), 0b10);
        assert_eq!(b.samplers[1], [null_mut(); SAMPLERS]);
        assert_eq!((b.wanted, b.left_out), (24, 16));
        assert!(b.set_sides(null_mut()) && !b.set_sides(null_mut()) && b.set_sides(object(8)));
        xr_rs_bound_forget(&mut b, 0b10);
        assert_eq!(b.all_stages(none, of(second)), 0b10);
        xr_rs_bound_forget(&mut b, u32::MAX);
        assert!(b.set_sides(object(8)) && b.all_stages(none, of(second)) == 0b11_1111);
    }
}

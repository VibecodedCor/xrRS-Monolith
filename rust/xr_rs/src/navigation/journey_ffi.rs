//! The C interface of [`super::journey`], declared for C++ in `src/xrGame/xr_rs_journey.h`.
//!
//! # Safety
//! Each function wants what [`xr_rs_journey_new`] made. It has to know its smooth way before it is asked about it.

use super::ffi::{game, list, CGame};
use super::following::Wanderer;
use super::journey::Journey;
use core::ffi::c_void;

#[no_mangle]
pub extern "C" fn xr_rs_journey_new() -> *mut Journey {
    Box::into_raw(Box::new(Journey::new()))
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_journey_free(journey: *mut Journey) {
    drop(Box::from_raw(journey));
}

/// `SWanderer`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CWanderer {
    ctx: *mut c_void,
    may_enter: extern "C" fn(*mut c_void, u32) -> bool,
    draw: extern "C" fn(*mut c_void, u32) -> u32,
}

impl Wanderer for CWanderer {
    fn may_enter(&mut self, cell: u32) -> bool {
        (self.may_enter)(self.ctx, cell)
    }
    fn draw(&mut self, count: u32) -> u32 {
        (self.draw)(self.ctx, count)
    }
}

/// For the rigs in oracle: `start` is where it is in `graph`. If the graph is damaged, it goes nowhere else.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_journey_choose_place(journey: &Journey, graph: *const CGame, level: u8, start: u32, terrains: *const [u8; 4], terrain_count: u32, npc: &CWanderer) {
    if let Some(graph) = game(graph) {
        journey.choose_place(&graph, level, start, list(terrains, terrain_count), &mut { *npc });
    }
}

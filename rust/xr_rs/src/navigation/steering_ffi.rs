//! The C interface to [`steering`](super::steering). Declared for
//! C++ in `src/xrGame/xr_rs_steering.h`, which also says what is what.

#![allow(clippy::missing_safety_doc)] // the same for all: pointers with their counts are readable, `out` is writable

use super::ffi::{with, CLevel};
use super::steering::{self, Hunt, Hunter, Spot, Zones};
use super::level_graph::LevelGraph;
use crate::math::random::{Random, Shared};
use crate::math::Vec3;
use std::ffi::c_void;

/// `xr_rs_steer_npc`: what only the game knows about where an NPC may go.
#[repr(C)]
pub struct CNpc {
    context: *mut c_void,
    allow_place: extern "C" fn(*mut c_void, *const Vec3) -> i32,
    allow_cell: extern "C" fn(*mut c_void, u32) -> i32,
    nearest: extern "C" fn(*mut c_void, *const Vec3, *mut Vec3) -> u32,
    straight: extern "C" fn(*mut c_void, u32, *const Vec3, *const Vec3) -> u32,
    cover: extern "C" fn(*mut c_void, *const Vec3, *mut Spot) -> i32,
    reachable: extern "C" fn(*mut c_void, *const Vec3) -> u32,
    random: *mut Random,
    /// Keeps searches from a cell to another one inside its zones, and lets them out again. With `is_only_zones` it does
    /// not mind what it goes around otherwise
    close: extern "C" fn(*mut c_void, from: u32, to: u32, is_only_zones: bool),
    open: extern "C" fn(*mut c_void, is_only_zones: bool),
}

impl CNpc {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_borders(
        context: *mut c_void, allow_place: extern "C" fn(*mut c_void, *const Vec3) -> i32, allow_cell: extern "C" fn(*mut c_void, u32) -> i32,
        nearest: extern "C" fn(*mut c_void, *const Vec3, *mut Vec3) -> u32, straight: extern "C" fn(*mut c_void, u32, *const Vec3, *const Vec3) -> u32,
        cover: extern "C" fn(*mut c_void, *const Vec3, *mut Spot) -> i32, reachable: extern "C" fn(*mut c_void, *const Vec3) -> u32, random: &Shared,
        close: extern "C" fn(*mut c_void, u32, u32, bool), open: extern "C" fn(*mut c_void, bool),
    ) -> CNpc {
        CNpc { context, allow_place, allow_cell, nearest, straight, cover, reachable, random: (&raw const *random).cast_mut().cast(), close, open }
    }

    pub(super) fn set_context(&mut self, context: *mut c_void) {
        self.context = context;
    }

    /// One whose own Rust answers. It has no borders to close.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        context: *mut c_void,
        allow_place: extern "C" fn(*mut c_void, *const Vec3) -> i32,
        allow_cell: extern "C" fn(*mut c_void, u32) -> i32,
        nearest: extern "C" fn(*mut c_void, *const Vec3, *mut Vec3) -> u32,
        straight: extern "C" fn(*mut c_void, u32, *const Vec3, *const Vec3) -> u32,
        cover: extern "C" fn(*mut c_void, *const Vec3, *mut Spot) -> i32,
        reachable: extern "C" fn(*mut c_void, *const Vec3) -> u32,
        random: *const Shared,
    ) -> CNpc {
        extern "C" fn close(_: *mut c_void, _: u32, _: u32, _: bool) {}
        extern "C" fn open(_: *mut c_void, _: bool) {}
        CNpc { context, allow_place, allow_cell, nearest, straight, cover, reachable, random: random.cast_mut().cast(), close, open }
    }

    /// `check_position_in_direction` inside its borders
    pub(crate) fn straight_on(&self, cell: u32, from: Vec3, to: Vec3) -> u32 {
        (self.straight)(self.context, cell, &from, &to)
    }

    pub(crate) fn allow_cell(&self, cell: u32) -> bool {
        (self.allow_cell)(self.context, cell) != 0
    }

    pub(crate) fn allow_place(&self, place: Vec3) -> bool {
        (self.allow_place)(self.context, &place) != 0
    }

    /// `accessible_nearest`: the cell, and the place there, or `otherwise` if there is none
    pub(crate) fn nearest_or(&self, place: Vec3, otherwise: Vec3) -> (u32, Vec3) {
        let mut found = otherwise;
        let cell = (self.nearest)(self.context, &place, &mut found);
        (cell, found)
    }

    /// `f` runs while the border is closed.
    pub(crate) fn inside<T>(&self, from: u32, to: u32, is_only_zones: bool, f: impl FnOnce() -> T) -> T {
        (self.close)(self.context, from, to, is_only_zones);
        let result = f();
        (self.open)(self.context, is_only_zones);
        result
    }

    /// `::Random`
    pub(super) fn chance(&self) -> &Shared {
        // SAFETY: it is as large as an `i32`, and everybody draws from it like this.
        unsafe { &*self.random.cast() }
    }
}

/// A cell from `min` to `max` away from another one, which was tried last, and whether it is a good one: `xr_rs_steer_cell_in_radius`
/// on the level that is played
pub(crate) fn cell_around(npc: &CNpc, from: u32, min: f32, max: f32, attempts: u32) -> (u32, bool) {
    let at = Spot { cell: from, place: Vec3::default() };
    super::here::level(|graph, _| Hunter { graph, hunt: npc, at }.cell_in_radius(from, min, max, attempts)).unwrap_or((u32::MAX, false))
}

impl Zones for &CNpc {
    fn allow_place(&mut self, place: Vec3) -> bool {
        CNpc::allow_place(self, place)
    }
    fn allow_cell(&mut self, cell: u32) -> bool {
        CNpc::allow_cell(self, cell)
    }
    fn nearest(&mut self, place: Vec3) -> (u32, Vec3) {
        self.nearest_or(place, place)
    }
    fn straight(&mut self, cell: u32, from: Vec3, to: Vec3) -> u32 {
        self.straight_on(cell, from, to)
    }
}

impl Hunt for &CNpc {
    fn random(&mut self) -> &mut Random {
        // SAFETY: the engine's random numbers, which nothing else draws from while Rust does
        unsafe { &mut *self.random }
    }
    fn cover(&mut self, near: Vec3) -> Option<Spot> {
        let mut spot = Spot { cell: 0, place: near };
        ((self.cover)(self.context, &near, &mut spot) != 0).then_some(spot)
    }
    fn reachable(&mut self, near: Vec3) -> u32 {
        (self.reachable)(self.context, &near)
    }
}

/// Returns whether the place itself was allowed.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_steer_settle(level: *const CLevel, npc: *const CNpc, spot: *mut Spot) -> i32 {
    let (settled, was_allowed) = with(level, |g| steering::settle(g, &mut &*npc, *spot));
    *spot = settled;
    was_allowed as i32
}

unsafe fn hunt<R>(level: *const CLevel, npc: *const CNpc, at: *const Spot, f: impl FnOnce(&mut Hunter<&CNpc>) -> R) -> R {
    with(level, |graph: &LevelGraph| f(&mut Hunter { graph, hunt: &*npc, at: *at }))
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_steer_pitch_of_ground(level: *const CLevel, cell: u32, place: *const Vec3, direction: *const Vec3) -> f32 {
    with(level, |g| steering::pitch_of_ground(g, cell, *place, *direction))
}

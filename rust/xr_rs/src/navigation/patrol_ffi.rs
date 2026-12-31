//! The C interface of [`super::patrol`], declared for C++ in `src/xrGame/xr_rs_patrol.h`.
//!
//! # Safety
//! A path has to be readable with its lists, and the functions of an NPC have to accept its context.

use super::ffi::list;
use super::patrol::{Choice, Link, Npc, Path, Patrol, Point};
use crate::math::Vec3;
use core::ffi::c_void;

/// `SPatrolPath`
#[repr(C)]
pub struct CPath {
    points: *const Point,
    links: *const Link,
    point_count: u32,
    link_count: u32,
}

impl CPath {
    pub(super) const EMPTY: Self = Self { points: core::ptr::null(), links: core::ptr::null(), point_count: 0, link_count: 0 };

    pub(super) fn of(points: &[Point], links: &[Link]) -> Self {
        Self { points: points.as_ptr(), links: links.as_ptr(), point_count: points.len() as u32, link_count: links.len() as u32 }
    }

    unsafe fn path(&self) -> Path<'_> {
        Path { points: list(self.points, self.point_count), links: list(self.links, self.link_count) }
    }
}

/// `SPatrolNpc`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CNpc {
    ctx: *mut c_void,
    may_enter: extern "C" fn(*mut c_void, &Vec3) -> bool,
    draw: extern "C" fn(*mut c_void, f32) -> f32,
}

impl Npc for CNpc {
    fn may_enter(&mut self, position: &Vec3) -> bool {
        (self.may_enter)(self.ctx, position)
    }
    fn draw(&mut self, max: f32) -> f32 {
        (self.draw)(self.ctx, max)
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_patrol_outdate(patrol: &Patrol) {
    patrol.outdate();
}

#[no_mangle]
pub extern "C" fn xr_rs_patrol_set_start(patrol: &Patrol, start: u32) {
    patrol.set_start(start);
}

#[no_mangle]
pub extern "C" fn xr_rs_patrol_set_route(patrol: &Patrol, route: u32) {
    patrol.set_route(route);
}

/// `cell` changes only if it has to go somewhere.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_patrol_choose(patrol: &Patrol, path: &CPath, npc: &CNpc, stands: &Vec3, cell: &mut u32) -> Choice {
    patrol.choose(&path.path(), *stands, &mut { *npc }, cell)
}

/// Does the path go on? If it does, `cell` is where.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_patrol_go_on(patrol: &Patrol, path: &CPath, npc: &CNpc, cell: &mut u32) -> bool {
    patrol.go_on(&path.path(), &mut { *npc }, cell)
}

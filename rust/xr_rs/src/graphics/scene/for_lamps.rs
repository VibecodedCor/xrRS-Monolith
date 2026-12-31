//! What lamps ask of a scene. In tests on the other system something else can answer, because these have no level.

use super::{Hom, Rooms, Scene};
use crate::frustum::Frustum;
use crate::graphics::lamp::Lamp;
use crate::math::{Matrix, Vec3};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

/// What is seen of the level, for a lamp in the sector `start`
pub struct Look<'a> {
    pub start: u32,
    pub hom: *const Hom<'static>,
    pub rooms: *const Rooms,
    pub view: &'a Frustum,
    pub eye: Vec3,
    pub xform: &'a Matrix,
}

#[repr(C)]
pub struct StandIn {
    lights: unsafe extern "C-unwind" fn(*mut Scene, count: &mut u32) -> *const *mut Lamp,
    sees: unsafe extern "C-unwind" fn(*mut Scene, sector: u32) -> bool,
    has: unsafe extern "C-unwind" fn(*mut Scene) -> u32,
    find_level: unsafe extern "C-unwind" fn(*mut Scene, beside: bool, start: u32, view: &Frustum, eye: &Vec3, xform: &Matrix),
    take_beside: unsafe extern "C-unwind" fn(*mut Scene) -> bool,
    find_things: unsafe extern "C-unwind" fn(*mut Scene, ignore: *mut c_void),
    clear_things: unsafe extern "C-unwind" fn(*mut Scene),
}
static STAND_IN: AtomicPtr<StandIn> = AtomicPtr::new(null_mut());
/// Never in the game
#[inline(always)]
unsafe fn stand_in<'a>() -> Option<&'a StandIn> {
    if cfg!(windows) { None } else { STAND_IN.load(Ordering::Relaxed).as_ref() }
}

/// All of these need a living scene.
pub unsafe fn find_lights(s: *mut Scene, mut each: impl FnMut(*mut Lamp)) {
    match stand_in() {
        Some(with) => {
            let mut count = 0;
            let all = (with.lights)(s, &mut count);
            (0..count as usize).for_each(|i| each(*all.add(i)));
        }
        None => Scene::find_lights(s, each),
    }
}
pub unsafe fn sees(s: *mut Scene, sector: u32) -> bool {
    stand_in().map_or_else(|| Scene::sees(s, sector), |with| (with.sees)(s, sector))
}
/// Of [`super::draw::HAS_SOLID`] and the like
pub unsafe fn has(s: *mut Scene) -> u32 {
    stand_in().map_or_else(|| Scene::has(s), |with| (with.has)(s))
}
pub unsafe fn find_level(s: *mut Scene, beside: bool, l: &Look) {
    match stand_in() {
        Some(with) => (with.find_level)(s, beside, l.start, l.view, &l.eye, l.xform),
        None if beside => Scene::find_beside(s, l.start, l.hom, l.rooms, l.view, l.eye, l.xform),
        None => Scene::find_level_from(s, l.start, l.hom, l.rooms, l.view, l.eye, l.xform),
    }
}
pub unsafe fn take_beside(s: *mut Scene) -> bool {
    stand_in().map_or_else(|| Scene::take_beside(s), |with| (with.take_beside)(s))
}
pub unsafe fn find_things(s: *mut Scene, ignore: *mut c_void) {
    stand_in().map_or_else(|| Scene::find_things(s, ignore), |with| (with.find_things)(s, ignore));
}
pub unsafe fn clear_things(s: *mut Scene) {
    stand_in().map_or_else(|| Scene::clear_things(s), |with| (with.clear_things)(s));
}

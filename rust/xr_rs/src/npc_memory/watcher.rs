//! The eyes of the player and of a gun on a car: `vision_client`. What they have seen is a [`Mind`] that shares it with nobody.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::eyes::Eye;
use super::ffi::{xr_rs_npc_end, xr_rs_npc_look_around, xr_rs_npc_reload, xr_rs_npc_vision};
use super::mind::Mind;
use crate::crews::is_alive;
use crate::engine_device::data;
use crate::math::scalar::deg2rad;
use crate::math::{Matrix, Vec3};
use crate::object::{Kind, Object};
use crate::scheduler::{self, Planned, Table};
use crate::senses::{xr_rs_eyes_free, xr_rs_eyes_new, Seeing};
use crate::stats;
use crate::vehicles::world::View;
use crate::work_lists::xr_rs_beside;
use core::cell::Cell;
use core::ffi::{c_char, c_void};

/// Milliseconds
const PAUSE: u32 = 100;
const NEAR: f32 = 0.1;

type Ask = unsafe extern "C-unwind" fn(owner: Object, view: &mut View);

/// Only the main thread has to do with it, but for [`Look`].
#[repr(C)]
pub struct Watcher {
    /// First, for the scheduler
    planned: Planned,
    owner: Object,
    seeing: *mut Seeing,
    /// `CVisualMemoryManager` in C++, which is only this
    mind: *mut Mind,
    /// Null: it asks
    view: *const View,
    ask: Option<Ask>,
    /// What it does next: true for looking at what is in view, false for finding that
    looks: Cell<bool>,
    last_look: Cell<u32>,
    at: Cell<Vec3>,
}

static TABLE: Table = Table::always(update);

unsafe extern "C-unwind" fn update(it: usize, elapsed: u32) {
    let it = &*(it as *const Watcher);
    if !is_alive(it.owner) {
        return;
    }
    if it.looks.replace(!it.looks.get()) {
        it.look();
    } else {
        it.find();
    }
    xr_rs_npc_look_around(it.mind, elapsed as f32 / 1000.0, core::ptr::null());
}

/// What another thread does with what is in view
struct Look {
    seeing: *const Seeing,
    at: Vec3,
    dt: f32,
    threshold: f32,
}
unsafe extern "C-unwind" fn look(it: *mut c_void) {
    let it = Box::from_raw(it.cast::<Look>());
    (*it.seeing).update(it.at, it.dt, it.threshold);
}

unsafe extern "C-unwind" fn is_alive_kind(_: *mut c_void, object: *mut c_void) -> bool {
    Object::new(object).is_some_and(|object| object.is(Kind::EntityAlive))
}
unsafe extern "C-unwind" fn is_player(_: *mut c_void, object: *mut c_void) -> bool {
    Object::new(object).is_some_and(|object| object.is(Kind::Actor))
}

impl Watcher {
    unsafe fn view(&self) -> View {
        let mut view = View::default();
        match self.ask {
            Some(ask) => ask(self.owner, &mut view),
            None => view = *self.view,
        }
        view
    }

    pub(super) unsafe fn eye(&self, to: &mut Eye) {
        let view = self.view();
        (to.at, to.direction) = (view.at, view.dir);
        (to.range, to.field_of_view) = (view.range, deg2rad(view.fov));
    }

    unsafe fn find(&self) {
        let timing = stats::begin(|all| &mut all.vision_query);
        let View { at, dir, up, fov, aspect, range } = self.view();
        self.at.set(at);
        (*self.seeing).query(&Matrix::projection(deg2rad(fov), aspect, NEAR, range).mul(&Matrix::camera_dir(at, dir, up)));
        timing.end();
    }

    unsafe fn look(&self) {
        let timing = stats::begin(|all| &mut all.vision_rays);
        let now = (*data()).time.global_ms;
        let dt = now.wrapping_sub(self.last_look.replace(now)) as f32 / 1000.0;
        let threshold = (*xr_rs_npc_vision(self.mind)).transparency_threshold;
        xr_rs_beside(look, Box::into_raw(Box::new(Look { seeing: self.seeing, at: self.at.get(), dt, threshold })).cast());
        timing.end();
    }
}

impl Watcher {
    /// What it knows of others
    pub(crate) fn mind(&self) -> *mut Mind {
        self.mind
    }
}

crate::rules::ffi::exports! {
    fn xr_rs_watcher_new(owner: Object, view: *const View, ask: Option<Ask>) -> *mut Watcher {
        let relevant = if ask.is_some() { is_alive_kind } else { is_player };
        let seeing = xr_rs_eyes_new(core::ptr::null_mut(), relevant, owner.address());
        let it = Box::into_raw(Box::new(Watcher {
            planned: Planned::new(&TABLE, PAUSE, PAUSE),
            owner,
            seeing,
            mind: core::ptr::null_mut(),
            view,
            ask,
            looks: Cell::new(false),
            last_look: Cell::new(0),
            at: Cell::new(Vec3::ZERO),
        }));
        (*it).mind = Box::into_raw(Box::new(Mind::of_client(it, seeing)));
        scheduler::xr_rs_scheduler_register(it as usize, 0);
        it
    }
    fn xr_rs_watcher_free(it: *mut Watcher) {
        if it.is_null() {
            return;
        }
        scheduler::xr_rs_scheduler_unregister(it as usize, 0);
        xr_rs_npc_end((*it).mind);
        xr_rs_eyes_free((*it).seeing);
        scheduler::xr_rs_scheduler_destroyed(it as usize);
        drop(Box::from_raw(it));
    }
    fn xr_rs_watcher_reload(it: &Watcher, section: *const c_char) {
        const EYES_OF_A_PLAYER: u32 = 1;
        xr_rs_npc_reload(it.mind, section, EYES_OF_A_PLAYER);
    }
    fn xr_rs_watcher_sight(it: &Watcher) -> *const *mut Mind {
        &raw const it.mind
    }
}

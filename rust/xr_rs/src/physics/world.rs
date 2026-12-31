//! `CPHWorld`: all objects of the physics, and the order of a step. The game has one world at a time.
//!
//! Its face in C++ is `src/xrPhysics/PHWorld.h`, the C interface of this file and of [`super::objects`] and
//! [`super::contacts`] is `xr_rs_ph_world.h`.

#![allow(clippy::missing_safety_doc)] // All of it works on the one world, and on objects of C++ in it.

use super::camera::Contacts;
use super::contacts::{Blocks, Effector, Material, Meeting};
use super::elements::frame_steps;
use super::islands;
use super::kinds::{self, cut_speed, meet_all, tune, update};
use super::objects::{check_recent, GameObject, GameUpdated, List, Object, Updated};
use super::ode::making::{dJointGroupCreate, dJointGroupDestroy, dJointGroupEmpty, dWorldSetCFM, dWorldSetERP, dWorldSetGravity, Group};
use super::ode::objects::Feedback;
use super::ode::shapes::dGeomDestroy;
use super::ode::spaces::Geom;
use super::room::Search;
use super::shapes::{new_level, new_way};
use crate::cdb::{Hit, LevelModel};
use crate::leftovers::calls::{self, STEPS};
use crate::math::Vec3;
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};

/// `XrRsPhSettings`: numbers that C++ has
#[repr(C)]
pub struct Settings {
    /// Of a step, in seconds. This and the next four change with [`xr_rs_ph_world_set_step`].
    pub(super) step: *mut f32,
    pub(super) cfm: *mut f32,
    pub(super) erp: *mut f32,
    pub(super) spring: *mut f32,
    pub(super) damping: *mut f32,
    pub(super) time_factor: *const f32,
    pub(super) rest_count: *const u16,
    pub(super) recent_checks: *const i32,
    pub(super) dead_body_collision: *const u32,
    /// `ph_tri_query_ex_aabb_rate`: how much larger than a shape the box is in which its triangles are looked up
    pub(super) look_up_scale: *const f32,
    /// `phRigidBreakWeaponFactor`, `phBreakCommonFactor`
    pub(super) weapon_factor: *const f32,
    pub(super) common_factor: *const f32,
    /// `phBoundaries.y1`: whatever falls below it is not simulated any more
    pub(super) floor: *const f32,
}

/// `XrRsPhGame`: what the game knows. Exceptions of scripts may come out of all of them and go on through Rust, so nothing
/// here may rely on being at its end.
#[repr(C)]
pub struct Game {
    // Of an object
    /// Its place in the grid of all objects has changed.
    pub(super) shift: unsafe extern "C-unwind" fn(*mut GameObject),
    /// It gets into the grid, or leaves it.
    pub(super) enter: unsafe extern "C-unwind" fn(*mut GameObject, bool),
    /// Where a `CPHObject` has its [`Object`]
    pub(super) object_at: usize,
    // Of what is only told about steps
    pub(super) tune_updated: unsafe extern "C-unwind" fn(*mut GameUpdated, f32),
    pub(super) update_updated: unsafe extern "C-unwind" fn(*mut GameUpdated, f32),
    pub(super) forget_shell: unsafe extern "C-unwind" fn(*mut GameUpdated, *mut c_void),
    // The grid of all objects: how many are near, one of them, and forget them
    pub(super) near_box: unsafe extern "C-unwind" fn(*mut GameObject) -> u32,
    pub(super) near_ray: unsafe extern "C-unwind" fn(*const Vec3, *const Vec3, f32) -> u32,
    pub(super) found: unsafe extern "C-unwind" fn(u32) -> *mut Object,
    pub(super) forget_found: unsafe extern "C-unwind" fn(),
    /// The collision model of the level, with its tree
    pub(super) level: unsafe extern "C-unwind" fn() -> *const LevelModel,
    pub(super) material: unsafe extern "C-unwind" fn(u16) -> *mut Material,
    /// Of the solver, else of colliding: whether it begins
    pub(super) timer: unsafe extern "C-unwind" fn(bool, bool),
}

/// The first part, up to `exists`, is `XrRsPhWorld`: C++ reads it.
#[repr(C)]
pub struct World {
    pub(super) objects: List<Object>,
    pub(super) contacts: *mut Group,
    pub(super) steps: u64,
    /// The time that is left of a frame after its steps, and the same of the frame with steps before it
    pub(super) left: f32,
    last_left: f32,
    pub(crate) gravity: f32,
    pub(super) steps_short: u16,
    /// Steps until objects that have just fallen asleep are looked at again
    pub(super) rest_count: u16,
    /// Changes whenever there are steps
    mark: bool,
    pub(super) is_frozen: bool,
    pub(super) is_processing: bool,
    exists: bool,

    pub(super) frozen: List<Object>,
    pub(super) recent: List<Object>,
    pub(super) updated: List<Updated>,
    frozen_updated: List<Updated>,
    pub(super) settings: *const Settings,
    pub(super) game: *const Game,
    /// The shape of the level, and that of the way of a fast object
    pub(super) level: *mut Geom,
    pub(super) ray: *mut Geom,
    pub(super) feedback: Blocks<Feedback>,
    pub(super) effectors: Blocks<Effector>,
    /// Where contacts are written to before they become joints
    pub(super) meetings: Vec<Meeting>,
    /// Triangles that a character may walk into
    pub(super) hits: Vec<Hit>,
    pub(super) search: Search,
    pub(super) camera: Contacts,
}

static WORLD: AtomicPtr<World> = AtomicPtr::new(null_mut());

pub(super) fn world() -> *mut World {
    let world = WORLD.load(Ordering::Relaxed);
    assert!(!world.is_null(), "no physics world");
    world
}

impl World {
    /// `DisableCount`, 0 without a world
    pub(super) fn steps_to_rest() -> u16 {
        // SAFETY: it is the world until it is taken out of there.
        unsafe { WORLD.load(Ordering::Relaxed).as_ref() }.map_or(0, |w| w.rest_count)
    }

    /// `FrameTime`: how far the frame is into the next step. 1: all of it
    pub(super) unsafe fn share_of_step() -> f32 {
        let world = &*world();
        world.left / *(*world.settings).step
    }

    pub(super) unsafe fn step_time() -> f32 {
        *(*(*world()).settings).step
    }

    /// Those of the last step
    pub(super) unsafe fn forget_contacts(&mut self) {
        dJointGroupEmpty(self.contacts);
        self.feedback.empty();
        self.effectors.empty();
    }

    /// `FrameStep`: how many steps this time gets
    unsafe fn steps_of_frame(&mut self, time: f32) -> u32 {
        let (factor, step) = (*(*self.settings).time_factor, *(*self.settings).step);
        let all = self.left + time * factor;
        if all < step {
            self.left = all;
            return 0;
        }
        self.last_left = self.left;
        let (steps, left) = frame_steps(all, step);
        self.left = left;
        self.mark = !self.mark;
        steps
    }
}

/// `CPHWorld::Step`
unsafe fn step(w: *mut World) {
    let game = &*(*w).game;
    let step = *(*(*w).settings).step;
    let objects = addr_of_mut!((*w).objects);
    let updated = addr_of_mut!((*w).updated);
    if (*w).rest_count == 0 {
        (*w).rest_count = *(*(*w).settings).rest_count;
        List::each(addr_of_mut!((*w).recent), false, |o| check_recent(o));
    }
    if !(*w).is_frozen {
        (*w).rest_count = (*w).rest_count.wrapping_sub(1);
    }
    (*w).steps += 1;
    (*w).steps_short = (*w).steps_short.wrapping_add(1);

    (game.timer)(false, true);
    List::each(objects, false, |o| meet_all(o));
    (game.timer)(false, false);
    List::each(objects, true, |o| tune(o));
    List::each(updated, true, |o| match (*o).own.as_ref() {
        Some(own) => (own.tune)((*o).game),
        None => (game.tune_updated)((*o).game, step),
    });
    (game.timer)(true, true);
    STEPS.update((*w).steps);
    #[cfg(not(windows))]
    rig::everybody_else();
    List::each(objects, true, |o| islands::step_island(addr_of_mut!((*o).island), step));
    (game.timer)(true, false);
    List::each(objects, true, |o| {
        islands::unmerge(addr_of_mut!((*o).island));
        update(o);
        (game.shift)((*o).game);
    });
    List::each(updated, true, |o| match (*o).own.as_ref() {
        Some(own) => (own.update)((*o).game),
        None => (game.update_updated)((*o).game, step),
    });
    (*w).forget_contacts(); // Whoever is updated still reads them.
}

/// `CPHWorld::StepTouch`
unsafe fn touch(w: *mut World) {
    let game = &*(*w).game;
    let objects = addr_of_mut!((*w).objects);
    List::each(objects, false, |o| meet_all(o));
    List::each(objects, true, |o| islands::wake_bodies(addr_of_mut!((*o).island)));
    List::each(objects, true, |o| {
        islands::unmerge(addr_of_mut!((*o).island));
        (game.shift)((*o).game);
    });
    (*w).forget_contacts();
}

/// The softness of the world's joints and contacts as `cfm`, `erp`, spring and damping. It feels the same for all sizes
/// of steps.
pub(super) const fn numbers_of_step(step: f32) -> [f32; 4] {
    const BASE_STEP: f32 = 0.02;
    const BASE_ERP: f32 = 0.545_454_56;
    const BASE_CFM: f32 = 1.136_363_6e-6;
    let hard = step * (BASE_ERP / BASE_CFM / BASE_STEP);
    let damping = (1.0 - BASE_ERP) / BASE_CFM;
    let cfm = 1.0 / (hard + damping);
    let erp = hard / (hard + damping);
    [cfm, erp, erp / cfm / step, (1.0 - erp) / cfm]
}

// ---- C interface: src/xrPhysics/xr_rs_ph_world.h ----------------------------------------------

/// `settings` and `game` must stay.
pub(crate) unsafe fn xr_rs_ph_world_new(settings: *const Settings, game: *const Game, gravity: f32) -> *mut World {
    let w = Box::into_raw(Box::new(World {
        objects: List::NEW,
        contacts: null_mut(),
        steps: 0,
        left: 0.0,
        last_left: 0.0,
        gravity,
        steps_short: 0,
        rest_count: 0,
        mark: false,
        is_frozen: false,
        is_processing: false,
        exists: false,
        frozen: List::NEW,
        recent: List::NEW,
        updated: List::NEW,
        frozen_updated: List::NEW,
        settings,
        game,
        level: null_mut(),
        ray: null_mut(),
        feedback: Blocks::default(),
        effectors: Blocks::default(),
        meetings: Vec::new(),
        hits: Vec::new(),
        search: Search::NEW,
        camera: Contacts::NEW,
    }));
    for list in [addr_of_mut!((*w).objects), addr_of_mut!((*w).frozen), addr_of_mut!((*w).recent)] {
        List::empty(list);
    }
    for list in [addr_of_mut!((*w).updated), addr_of_mut!((*w).frozen_updated)] {
        List::empty(list);
    }
    WORLD.store(w, Ordering::Relaxed);
    w
}

pub(crate) unsafe fn xr_rs_ph_world_free(w: *mut World) {
    WORLD.store(null_mut(), Ordering::Relaxed);
    drop(Box::from_raw(w));
}

/// `CPHWorld::Create`
pub(crate) unsafe fn xr_rs_ph_world_begin(w: *mut World) {
    (*w).contacts = dJointGroupCreate(0);
    (*w).level = new_level();
    (*w).ray = new_way();
    (*w).rest_count = 0;
    dWorldSetGravity(null_mut(), 0.0, -(*w).gravity, 0.0);
    let s = &*(*w).settings;
    let hard = *s.step * *s.spring;
    dWorldSetERP(null_mut(), hard / (hard + *s.damping));
    dWorldSetCFM(null_mut(), 1.0 / (hard + *s.damping));
    (*w).exists = true;
}

/// `CPHWorld::Destroy`
pub(crate) unsafe fn xr_rs_ph_world_end(w: *mut World) {
    dGeomDestroy((*w).level);
    dGeomDestroy((*w).ray);
    ((*w).level, (*w).ray) = (null_mut(), null_mut());
    dJointGroupDestroy((*w).contacts);
    (*w).contacts = null_mut();
    (*w).feedback = Blocks::default();
    (*w).effectors = Blocks::default();
    (*w).exists = false;
}

/// `CPHWorld::SetStep`: how long a step is. `frame`: how long the last frame was
pub(crate) unsafe fn xr_rs_ph_world_set_step(settings: &Settings, step: f32, frame: f32) {
    *settings.step = step;
    [*settings.cfm, *settings.erp, *settings.spring, *settings.damping] = numbers_of_step(step);
    let w = WORLD.load(Ordering::Relaxed);
    if !w.is_null() && (*w).exists {
        let (_, left) = frame_steps(frame, step);
        (*w).left = left;
        (*w).last_left = left;
    }
}

pub(crate) unsafe fn xr_rs_ph_world_set_gravity(w: *mut World, gravity: f32) {
    (*w).gravity = gravity;
    dWorldSetGravity(null_mut(), 0.0, -gravity, 0.0);
}

/// `CPHWorld::FrameStep`: how many steps this frame gets. If there are any, the world is processing until C++ says that
/// it is not.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_world_frame(w: *mut World, time: f32) -> u32 {
    if (*w).is_frozen {
        return 0;
    }
    let steps = (*w).steps_of_frame(time);
    (*w).is_processing |= steps != 0;
    steps
}

pub(crate) unsafe fn xr_rs_ph_world_step(w: *mut World) {
    step(w);
}

/// Finds out what touches, and nothing moves.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_world_touch(w: *mut World) {
    touch(w);
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_world_freeze(w: *mut World, is: bool) {
    let (objects, frozen) = (addr_of_mut!((*w).objects), addr_of_mut!((*w).frozen));
    let (updated, frozen_updated) = (addr_of_mut!((*w).updated), addr_of_mut!((*w).frozen_updated));
    assert!((*w).is_frozen != is, "the physics world is frozen, or not, already");
    if is {
        List::take_all(frozen, objects);
    }
    List::each(frozen, false, |o| kinds::freeze(o, is));
    if is {
        List::take_all(frozen_updated, updated);
    } else {
        List::take_all(objects, frozen);
        List::take_all(updated, frozen_updated);
    }
    (*w).is_frozen = is;
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_world_cut_velocity(w: *mut World, speed: f32, turn: f32) {
    List::each(addr_of_mut!((*w).objects), false, |o| cut_speed(o, speed, turn));
}

/// `CPHWorld::NetRelcase`: a shell goes away.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_world_forget_shell(w: *mut World, shell: *mut c_void) {
    let game = &*(*w).game;
    calls::forget_shell(shell);
    #[cfg(not(windows))]
    rig::shell_goes(shell);
    List::each(addr_of_mut!((*w).updated), true, |o| match (*o).own.as_ref() {
        Some(own) => (own.forget)((*o).game, shell),
        None => (game.forget_shell)((*o).game, shell),
    });
}

/// Comparisons with the old C++ do things in the middle of a step.
#[cfg(not(windows))]
mod rig {
    use std::ffi::c_void;
    use std::sync::RwLock;

    type Steps = unsafe extern "C-unwind" fn();
    type Goes = unsafe extern "C-unwind" fn(*mut c_void);
    static TOLD: RwLock<Option<(Steps, Goes)>> = RwLock::new(None);

    #[no_mangle]
    extern "C" fn xr_rs_ph_rig_tell(steps: Steps, goes: Goes) {
        *TOLD.write().unwrap() = Some((steps, goes));
    }

    pub unsafe fn everybody_else() {
        let told = *TOLD.read().unwrap();
        if let Some((steps, _)) = told {
            steps()
        }
    }

    pub unsafe fn shell_goes(shell: *mut c_void) {
        let told = *TOLD.read().unwrap();
        if let Some((_, goes)) = told {
            goes(shell)
        }
    }
}

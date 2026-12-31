//! `CPHWorld`: the world of all bodies, from when a level is loaded until it goes, and its steps in each frame. What happens in a step
//! is in [`super::world`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::for_scripts::{Held, Scripted};
use super::numbers;
use super::objects::xr_rs_ph_groups_reset;
use super::ode::making::dWorldSetQuickStepNumIterations;
use super::shapes::LevelCallback;
use super::world::*;
use super::{grid, making};
use crate::engine_cpp::{List, OnIt, Told};
use crate::engine_device::{tell_no_more, tell_too};
use crate::game_settings::phIterations;
use crate::leftovers::contacts;
use crate::level_space::LevelSpace;
use crate::math::Box3;
use crate::stats;
use core::ffi::c_void;
use core::ptr::null_mut;

/// `IPHWorld`
#[repr(C)]
pub struct GameWorld {
    world: *mut World,
    scripted: Scripted,
    /// What contacts with the level tell, of things and of characters: whoever leaves marks and makes noise
    on_level: Option<LevelCallback>,
    person_on_level: Option<LevelCallback>,
}

static mut WORLD: *mut GameWorld = null_mut();

/// The world of the level, if there is one
pub(crate) unsafe fn now() -> Option<*mut World> {
    WORLD.as_ref().map(|it| it.world)
}
/// For shapes that are made now
pub(super) unsafe fn on_level() -> Option<LevelCallback> {
    (*WORLD).on_level
}
pub(super) unsafe extern "C-unwind" fn person_on_level() -> Option<LevelCallback> {
    (*WORLD).person_on_level
}
/// A `CPhysicsShell` goes: whoever is told about steps hears of it.
pub(super) unsafe fn forget_shell(shell: *mut c_void) {
    xr_rs_ph_world_forget_shell((*WORLD).world, shell);
}

/// What scripts have of the world. Null without one
/// `ph_frequency`: how long a step is from now on, in seconds
pub(crate) unsafe fn set_step(seconds: f32) {
    numbers::NEXT_STEP = seconds;
    if is_there() {
        numbers::xr_rs_ph_step_is(seconds);
    }
}
pub(crate) unsafe fn is_there() -> bool {
    !WORLD.is_null()
}
pub(super) unsafe fn held() -> *mut Held {
    WORLD.as_mut().map_or(null_mut(), |it| it.scripted.held(WORLD.cast()))
}
/// How many it has done. 0 without a world
pub(super) unsafe fn steps() -> u64 {
    WORLD.as_ref().map_or(0, |it| (*it.world).steps)
}

/// `pureFrame`
static FRAME: Told<OnIt> = Told::new(&(on_frame as OnIt));

unsafe extern "C-unwind" fn on_frame(_: *mut c_void) {
    let timing = stats::begin(|counted| &mut counted.physics);
    let w = (*WORLD).world;
    let steps = xr_rs_ph_world_frame(w, numbers::frame_time());
    if steps != 0 {
        for _ in 0..steps {
            xr_rs_ph_world_step(w);
        }
        (*w).is_processing = false;
    }
    timing.end();
}

/// The first and the last of those that are told, `REG_PRIORITY_HIGH` and `REG_PRIORITY_LOW`
const EARLY: i32 = 0x3333_3333;
const LATE: i32 = 0x1111_1111;

pub(crate) unsafe fn physics_world() -> *mut GameWorld {
    WORLD
}

/// `beside`: the steps are done while the rest of the frame is. The game's lists and its device are Rust's already.
pub(crate) unsafe fn create_physics_world(beside: bool, level: *const LevelSpace, _things: *mut c_void, _device: *mut c_void) {
    super::holders::xr_rs_ph_know_holders((&raw const crate::game_object::body::HOLDERS).cast_mut());
    begin((*level).bounds());
    (*WORLD).on_level = Some(contacts::thing_touches);
    (*WORLD).person_on_level = Some(contacts::character_touches);
    let (list, priority) = if beside { (List::FrameBeside, EARLY) } else { (List::Frame, LATE) };
    tell_too(list, (&raw const FRAME).cast(), priority);
    numbers::xr_rs_ph_step_is(numbers::NEXT_STEP);
}
/// `bounds`: of the level
unsafe fn begin(bounds: &Box3) {
    let world = xr_rs_ph_world_new(&numbers::WORLD_NUMBERS, &grid::GAME, numbers::GRAVITY);
    WORLD = Box::into_raw(Box::new(GameWorld { world, scripted: Scripted::NONE, on_level: None, person_on_level: None }));
    numbers::begin(bounds);
    xr_rs_ph_groups_reset();
    xr_rs_ph_world_begin(world);
    dWorldSetQuickStepNumIterations(null_mut(), phIterations.get());
}

pub(crate) unsafe fn destroy_physics_world() {
    for list in [List::Frame, List::FrameBeside] {
        tell_no_more(list, (&raw const FRAME).cast());
    }
    end();
}
unsafe fn end() {
    let world = (*WORLD).world;
    grid::end();
    making::forget_speeds();
    xr_rs_ph_world_end(world);
    xr_rs_ph_world_free(world);
    drop(Box::from_raw(core::mem::replace(&mut *&raw mut WORLD, null_mut())));
}

/// Objects as the game makes them, without the game: nobody has a model, and there is no level.
#[cfg(test)]
mod tests {
    use super::super::geometry::xr_rs_ph_geoms_at;
    use super::super::holders::{Holder, Holders};
    use super::super::making::*;
    use super::super::ode::step::vector;
    use super::super::owned::*;
    use super::super::people::{self, *};
    use super::super::shells::*;
    use super::*;
    use crate::collide_form::kind;
    use crate::math::obb::Obb;
    use crate::math::{Matrix, Matrix33, Vec3};
    use core::mem::{size_of, transmute, MaybeUninit};
    use std::sync::Mutex;

    static POSE: Matrix = Matrix { c: Vec3 { x: 0.0, y: 50.0, z: 0.0 }, ..Matrix::IDENTITY };
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    unsafe extern "C-unwind" fn nothing() -> usize {
        0
    }
    unsafe extern "C-unwind" fn pose(_: *mut Holder) -> *const Matrix {
        &POSE
    }
    unsafe extern "C-unwind" fn owner(shell: *mut c_void) -> *mut Holder {
        (*shell.cast::<OwnShell>()).owner()
    }
    /// A table of functions that do nothing
    unsafe fn table<T>() -> &'static mut T {
        let all: &mut MaybeUninit<T> = Box::leak(Box::new_uninit());
        let functions = all.as_mut_ptr().cast::<unsafe extern "C-unwind" fn() -> usize>();
        for i in 0..size_of::<T>() / size_of::<usize>() {
            functions.add(i).write(nothing);
        }
        transmute(all)
    }
    fn in_world(act: impl FnOnce(*mut World)) {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let holders: &mut Holders = table();
            (holders.pose, holders.owner) = (pose, owner);
            super::super::holders::xr_rs_ph_know_holders(holders);
            crate::level_space::begin();
            crate::spatial::xr_rs_space_begin(crate::level_space::bodies().unwrap());
            begin(&Box3 { min: Vec3::new(-100.0, -100.0, -100.0), max: Vec3::new(100.0, 100.0, 100.0) });
            act((*WORLD).world);
            end();
            crate::level_space::end();
        }
    }
    unsafe fn part(at: f32) -> *mut OwnPart {
        let part = OwnPart::new();
        let form = Obb { rotate: Matrix33::IDENTITY, translate: Vec3::new(at, 0.0, 0.0), halfsize: Vec3::new(0.5, 0.25, 0.25) };
        (*part).add(kind::BOX.into(), form_of(&form));
        part
    }

    #[test]
    fn object_falls_and_goes() {
        let holder = 0x1000 as *mut Holder;
        in_world(|w| unsafe {
            let me = OwnShell::new();
            let shell = &mut *me;
            shell.placed.object.class |= super::super::objects::class::NOT_LEVEL;
            let (first, second) = (part(-0.6), part(0.6));
            shell.add(first);
            shell.add(second);
            let joint = OwnJoint::new(1, first, second);
            xr_rs_ph_shell_add_joint(&mut shell.shell, &raw mut (*joint).joint);
            xr_rs_ph_shell_set_mass(&shell.shell, 10.0, false);
            xr_rs_ph_shell_belong_to(&shell.shell, holder.cast());
            assert_eq!(shell.owner(), holder);
            xr_rs_ph_shell_start(&mut shell.shell, &POSE, &Vec3::ZERO, &Vec3::ZERO, false);
            assert!((xr_rs_ph_shell_mass(&shell.shell) - 10.0).abs() < 1e-4);
            for _ in 0..50 {
                xr_rs_ph_world_step(w);
            }
            // Half a second at twice the usual gravity, a little slower at each step
            for part in [first, second] {
                let y = vector(&(*(*part).part.body).pos).y;
                assert!((47.5..48.0).contains(&y), "{y}");
                assert!(!xr_rs_ph_geoms_at(&*(*part).part.shapes, 0).is_null());
            }
            let mut shell = me;
            destroy_physics_shell(&mut shell);
            assert!(shell.is_null());
            xr_rs_ph_world_step(w);
        });
    }

    #[test]
    fn still_things_and_people_come_and_go() {
        in_world(|w| unsafe {
            let around = Obb { rotate: Matrix33::IDENTITY, translate: Vec3::ZERO, halfsize: Vec3::new(1.0, 1.0, 1.0) };
            let still = OwnStill::new(0x1000 as *mut Holder, &around, NOWHERE, None);
            for who in [new(false), new(true)] {
                xr_rs_ph_person_make(&mut *who, &Vec3::new(0.35, 1.8, 0.0));
                assert!((*who).figure.exists);
                free(who);
            }
            xr_rs_ph_world_step(w);
            OwnStill::free(still);
        });
    }
}

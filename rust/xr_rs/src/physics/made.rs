//! Shells and what stands still, as the game's things make them, change them and let them go: what `CPhysicsShellHolder`, `CPHSkeleton`,
//! `CBreakableObject` and `CCharacterPhysicsSupport` did with `CPhysicsShell` beyond [`super::hands`].
//!
//! A [`Shell`] is an [`OwnShell`]. All of them must be there.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)]

use super::animating::xr_rs_ph_animator_frame;
use super::bones::{xr_rs_ph_bone_moved, xr_rs_ph_shell_element, xr_rs_ph_shell_tell_bones, xr_rs_ph_shell_tell_branch};
use super::geometry::{xr_rs_ph_geom_destroy, xr_rs_ph_geoms_callback_data, xr_rs_ph_geoms_count, GameShape};
use super::hands::{Part, Shell, Solid};
use super::joints::{xr_rs_ph_joint_aim, xr_rs_ph_joint_hold, xr_rs_ph_joint_limits, CONTROL, SECOND};
use super::ladder::Rungs;
use super::making;
use super::numbers::{self, RESTS};
use super::ode::mass;
use super::owned::{form_of, OwnJoint, OwnPart, OwnShell, OwnStill};
use super::parts::{flag, xr_rs_ph_part_weigh};
use super::people::model_of;
use super::shapes::dGeomUserDataAddObjectContactCallback;
use super::shells::*;
use super::splitting::xr_rs_ph_shell_split;
use super::world::{world, xr_rs_ph_world_freeze, xr_rs_ph_world_step};
use crate::collide_form::kind;
use crate::engine_core::memory;
use crate::graphics::hands::{self as models, Bones};
use crate::engine_core::say::say;
use crate::gear::rockets::Body as Rocket;
use crate::math::obb::Obb;
use crate::math::sphere::Sphere;
use crate::math::{Matrix, Matrix33, Vec3};
use crate::object::Object;
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};

unsafe fn own<'a>(s: Shell) -> &'a mut OwnShell {
    &mut *s.cast()
}

/// Its bones do not know of the shell, and it is not in the world yet.
unsafe fn shell_of<'a>(object: Object, me: *mut OwnShell) -> &'a mut OwnShell {
    let shell = &mut *me;
    shell.build(model_of(object));
    shell.model = null_mut();
    shell.pose = object.place();
    shell
}

/// The shell of somebody who dies. It is not in the world yet.
pub(crate) unsafe fn skeleton(object: Object) -> Shell {
    let me = OwnShell::new();
    let shell = shell_of(object, me);
    xr_rs_ph_shell_smooth_masses(&shell.shell, 0.3);
    xr_rs_ph_shell_belong_to(&shell.shell, object.holder());
    rests(shell, object);
    xr_rs_ph_shell_prepare(&mut shell.shell, false);
    me.cast()
}

/// `SAllDDOParams`: when it falls asleep, as the config of its model says
unsafe fn rests(shell: &OwnShell, object: Object) {
    let mut limits = RESTS;
    numbers::rest_load(&mut limits, models::settings(model_of(object)).cast());
    xr_rs_ph_shell_limit_rest(&shell.shell, &limits);
}
pub(crate) unsafe fn rest_as_told(s: Shell, object: Object) {
    rests(own(s), object);
}

/// It has the model of the object.
pub(crate) unsafe fn wear(s: Shell, object: Object) {
    own(s).model = model_of(object);
}

/// One that follows the bones of the model, and they do not know of it
pub(crate) unsafe fn follower(object: Object) -> Shell {
    making::build(object.holder().cast(), true, false).cast()
}

/// Out of the world, and gone. Whoever has it must not ask for it any more.
pub(crate) unsafe fn free(s: Shell) {
    OwnShell::free(s.cast());
}

/// A solid that belongs to no part
pub(crate) unsafe fn free_solid(solid: Solid) {
    xr_rs_ph_geom_destroy(&mut *solid);
    memory::free(solid.cast::<GameShape>().cast());
}

/// What a shell had before it flew alone
#[derive(Default)]
pub(crate) struct Flown {
    falls: bool,
    data: usize,
}

/// Nothing but this shell moves, and only through the level.
pub(crate) unsafe fn freeze_others(s: Shell) -> Flown {
    xr_rs_ph_world_freeze(world(), true);
    let shell = own(s);
    let had = Flown { falls: super::hands::falls(s), data: xr_rs_ph_geoms_callback_data(&*shell.root().part.shapes) as usize };
    super::hands::fall(s, false);
    xr_rs_ph_shell_object_contact(&shell.shell, 1, Some(making::meets_level));
    xr_rs_ph_shell_set_callback_data(&shell.shell, (&raw mut shell.placed.object.island).cast());
    super::objects::xr_rs_ph_object_freeze(&raw mut shell.placed.object, false);
    had
}
pub(crate) unsafe fn step_world() {
    xr_rs_ph_world_step(world());
}
pub(crate) unsafe fn thaw_others(s: Shell, had: &Flown) {
    super::hands::fall(s, had.falls);
    xr_rs_ph_shell_set_callback_data(&own(s).shell, had.data as *mut c_void);
    xr_rs_ph_shell_object_contact(&own(s).shell, -1, Some(making::meets_level));
    xr_rs_ph_world_freeze(world(), false);
}

// ---- things ----

/// One box as large as the model
pub(crate) unsafe fn simple(object: Object, mass: f32, sleeps: bool) -> Shell {
    making::build_simple(object.holder().cast(), mass, sleeps).cast()
}

/// One box of a material, without a model
pub(crate) unsafe fn of_box(around: &Obb, density: f32, material: u16) -> Shell {
    let part = OwnPart::new();
    (*part).add(kind::BOX.into(), form_of(around));
    xr_rs_ph_part_weigh(&mut (*part).part, density, true, null());
    super::geometry::xr_rs_ph_geoms_set_material(&mut *(*part).part.shapes, material);
    let me = OwnShell::new();
    (*me).add(part);
    me.cast()
}

/// Without parts: [`add_bone`]
pub(crate) unsafe fn chain(object: Object) -> Shell {
    let me = OwnShell::new();
    (*me).model = model_of(object);
    me.cast()
}

/// A part for a bone, with a box and a mass, on another one if there is that
pub(crate) unsafe fn add_bone(s: Shell, object: Object, bone: u16, around: &Obb, mass: f32, on: Part) -> Part {
    let model = model_of(object);
    let part = OwnPart::new();
    (*part).pose = *models::bone(model, bone);
    (*part).add(kind::BOX.into(), form_of(around));
    xr_rs_ph_part_weigh(&mut (*part).part, mass, false, null());
    (*part).part.set_flag(flag::HAS_PARENT, !on.is_null());
    models::tie(model, bone, super::bones::PHYSICS, xr_rs_ph_bone_moved, part.cast(), false);
    own(s).add(part);
    part.cast()
}

/// `on` may be null: the world. How far it turns to both sides
pub(crate) unsafe fn add_joint(s: Shell, on: Part, part: Part, limit: f32) {
    let joint = &mut (*OwnJoint::new(CONTROL, on.cast(), part.cast())).joint;
    xr_rs_ph_joint_hold(joint, SECOND, 0.0, 0.0, 0.0);
    xr_rs_ph_joint_aim(joint, SECOND, 1.0, 0.0, 0.0, 0);
    xr_rs_ph_joint_aim(joint, SECOND, 0.0, 1.0, 0.0, 2);
    for axis in 0..3 {
        xr_rs_ph_joint_limits(joint, -limit, limit, axis);
    }
    xr_rs_ph_shell_add_joint(&raw mut own(s).shell, joint);
}

/// `MassAddBox`: of a cube one metre wide
pub(crate) unsafe fn add_box_mass(s: Shell, total: f32) {
    xr_rs_ph_shell_set_masses(&own(s).shell, &mass::cuboid_total(total, Vec3::splat(1.0)), true);
}

/// Of something that breaks: made, but not in the world yet. It meets nothing but the level.
pub(crate) unsafe fn splinters(object: Object) -> Shell {
    let me = making::new_piece();
    let shell = shell_of(object, me);
    xr_rs_ph_shell_belong_to(&shell.shell, object.holder());
    xr_rs_ph_shell_prepare(&mut shell.shell, false);
    me.cast()
}
/// `SetMaxAABBRadius`
pub(crate) unsafe fn limit_bounds(s: Shell, size: f32) {
    let placed = &mut own(s).placed;
    if placed.object.only_level {
        placed.most_radius = size;
    }
}
/// `RunSimulation`, `SetCallbacks`: from now on it moves and leads the bones of its object.
pub(crate) unsafe fn start(s: Shell, object: Object) {
    wear(s, object);
    xr_rs_ph_shell_run(&mut own(s).shell, true);
    xr_rs_ph_shell_tell_bones(&own(s).shell);
}

/// `SplitProcess`: what came off, each with the bone at its root
pub(crate) unsafe fn split(s: Shell) -> Vec<(Shell, u16)> {
    unsafe extern "C-unwind" fn came_off(all: *mut c_void, shell: *mut c_void, bone: u16) {
        (*all.cast::<Vec<(Shell, u16)>>()).push((shell, bone));
    }
    let mut all = Vec::<(Shell, u16)>::new();
    xr_rs_ph_shell_split(&mut own(s).shell, came_off, (&raw mut all).cast());
    all
}

/// Another object has the shell now: it has the bones of its model from one on, those that `visible` says.
pub(crate) unsafe fn adopt(s: Shell, object: Object, root: u16, visible: u64) {
    wear(s, object);
    xr_rs_ph_shell_tell_branch(&own(s).shell, root, visible);
    own(s).shell.object_in_root = Matrix::IDENTITY;
}

/// `ApplySpawnIniToPhysicShell`: what a config says of it. `is_fixed`: some of its bones do not move.
pub(crate) unsafe fn apply(s: Shell, ini: *const c_void, is_fixed: bool) {
    making::apply_spawn_config(ini.cast(), s.cast(), is_fixed);
}

/// `AnimatorOnFrame`, if an animation moves it. `may_be_seen`: its bones have to be where they belong.
pub(crate) unsafe fn animate(s: Shell, may_be_seen: impl FnOnce() -> bool) {
    if let Some(animator) = own(s).animator.as_ref() {
        xr_rs_ph_animator_frame(animator, may_be_seen());
    }
}

/// What it touches of the level gets marks, and is heard.
pub(crate) unsafe fn mark_level(s: Shell) {
    xr_rs_ph_shell_set_contact(&own(s).shell, Some(crate::leftovers::contacts::thing_touches));
}

/// What hits the shape of this bone is told to who wants to know how hard: `DamageReceiverCollisionCallback`
pub(crate) unsafe fn feel(s: Shell, bone: u16) {
    let shape: *mut GameShape = xr_rs_ph_shell_shape_of_bone(&own(s).shell, bone).cast();
    if let Some(shape) = shape.as_ref().filter(|shape| !shape.holder.is_null()) {
        dGeomUserDataAddObjectContactCallback(shape.inner(), Some(making::hurts));
    }
}

/// The shape of something whole that does not move: `P_BuildStaticGeomShell`
pub(crate) unsafe fn whole(object: Object) -> *mut c_void {
    making::build_still(object.holder().cast(), Some(making::hurts_fixed)).cast()
}
/// `P_BuildLeaderGeomShell`: what characters touch of a ladder, a box around it
pub(crate) unsafe fn ladder(rungs: *const Rungs, around: &Obb) -> *mut c_void {
    making::new_ladder(rungs, around).cast()
}
pub(crate) unsafe fn free_whole(whole: *mut c_void) {
    if !whole.is_null() {
        OwnStill::free(whole.cast());
    }
}

/// Of the bones of a model, and not in the world yet. `holder`: whose it is, or null
pub(crate) unsafe fn of_bones(model: Bones, holder: *mut c_void) -> Shell {
    let me = OwnShell::new();
    (*me).build(model);
    if !holder.is_null() {
        xr_rs_ph_shell_belong_to(&(*me).shell, holder);
    }
    me.cast()
}

/// The part of the bone of this name gets another size, if there is one.
pub(crate) unsafe fn scale_bone(s: Shell, name: &CStr, scale: f32) {
    let shell = &*s.cast::<OwnShell>();
    let part: *mut OwnPart = xr_rs_ph_shell_element(&shell.shell, models::find(shell.model, name.as_ptr())).cast();
    if let Some(part) = part.as_mut() {
        super::owned::xr_rs_ph_part_set_scale(part, &Vec3::new(scale, scale, scale));
    }
}

/// Of a thing that lies around: as its model says
pub(crate) unsafe fn of_model(object: Object) -> Shell {
    let me = OwnShell::new();
    let shell = &mut *me;
    shell.build(model_of(object));
    let wrong = match shell.shell.parts.first() {
        None => Some("elements"),
        Some(&part) => {
            let part: *mut OwnPart = (*part).face.cast();
            (xr_rs_ph_geoms_count(&*(*part).shapes) == 0).then_some("shape")
        }
    };
    if let Some(what) = wrong {
        let name = object.visual_name();
        say(format!(" ! Error: world item visual [{}] has no {what}!", name.c_str().unwrap_or_default().to_string_lossy()).as_bytes());
    }
    xr_rs_ph_shell_belong_to(&shell.shell, object.holder());
    shell.pose = object.place();
    xr_rs_ph_shell_set(&shell.shell, Setting::Air, 0.001, 0.02);
    me.cast()
}

/// Of a rocket: a box with a ball at each end
pub(crate) unsafe fn rocket(object: Object, body: &Rocket) {
    let part = OwnPart::new();
    (*part).add(kind::BOX.into(), form_of(&Obb { rotate: Matrix33::IDENTITY, translate: body.center, halfsize: body.half }));
    for (p, r) in [(body.front, body.front_radius), (body.back, body.back_radius)] {
        (*part).add(kind::SPHERE.into(), form_of(&Sphere { p, r }));
    }
    let me = OwnShell::new();
    (*object.solid()).set_shell(me.cast());
    (*me).add(part);
    xr_rs_ph_shell_set_mass(&(*me).shell, 7.0, false);
    xr_rs_ph_shell_set(&(*me).shell, Setting::Air, numbers::AIR_SPEED, numbers::AIR_TURN);
}

// ---- room to appear in ----

/// For somebody who gets a character. `passes_people`: people are no obstacle
pub(crate) unsafe fn room_for_character(object: Object, size: &Vec3, center: &Vec3, passes_people: bool, turns: bool) -> Vec3 {
    making::room_for_character(size, *center, &object.place(), passes_people, turns, object.holder().cast())
}
/// For something that has a shell already
pub(crate) unsafe fn room_for_thing(object: Object, size: &Vec3, center: Vec3) -> Vec3 {
    making::room_for_thing(object.holder().cast(), &object.place(), size, center)
}
/// How large something is that explodes, and where, so that it is not in a wall
pub(crate) unsafe fn room_for_explosion(object: Object, size: Vec3, center: Vec3) -> (Vec3, Vec3) {
    making::room_for_explosion(object.holder().cast(), size, center)
}

/// `CPhysicItem::create_physic_shell`. It is not in the world yet.
///
/// # Safety
/// An object of the game with a place for its shell
pub(crate) unsafe fn makes_shell(object: Object) {
    let solid = object.solid();
    if !object.visual().is_null() && (*solid).shell().is_null() {
        (*solid).set_shell(of_model(object));
    }
}

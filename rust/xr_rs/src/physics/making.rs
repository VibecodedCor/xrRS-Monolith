//! How the game makes and frees objects with bodies, looks for room for them, lets somebody carry them, and moves the camera of the
//! player: what stands in `PhysicsShell.h`, `IActivationShape.h`, `ActorCameraCollision.h`,
//! `icollisiondamagereceiver.h` and `PhysicsExternalCommon.h` of `src/xrPhysics`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bones::xr_rs_ph_shell_element;
use super::camera::*;
use super::carrying::*;
use super::contacts::{Material, Meeting};
use super::figure::Figure;
use super::geometry::*;
use super::grid::Placed;
use super::holders::{holders, xr_rs_ph_hurts, xr_rs_ph_hurts_fixed, Holder};
use super::islands::{active, connect_joint, Island};
use super::kinds::{xr_rs_ph_ladder_touched, Is};
use super::ladder::Rungs;
use crate::rules::ffi::exports;
use super::numbers::{self, Lines};
use super::objects::{class, List, Object as WorldObject};
use super::ode::bodies::{dBodyGetPosition, dBodySetGravityMode, dJointAttach};
use super::ode::joints::dJointCreateContact;
use super::ode::mass;
use super::ode::shapes::{dGeomGetBody, dGeomGetCollideBits, dGeomSetCollideBits};
use super::owned::{bones_of, form_of, OwnPart, OwnShell, OwnStill, Synced, NOWHERE};
use super::parts::{xr_rs_ph_part_fix, xr_rs_ph_part_set_center, xr_rs_ph_part_take_shape, Part};
use super::people::{model_of, model_of_holder, Person};
use super::room::*;
use super::shapes::*;
use super::shells::{flag as shells_flag, *};
use super::world::world;
use crate::collide_form::kind;
use crate::engine_core::configs::Ini;
use crate::engine_device;
use crate::entities::fields::NetState;
use crate::game_settings::g_clamp_actor_camera_collision;
use crate::graphics::hands as models;
use crate::math::obb::Obb;
use crate::math::crt::tanf;
use crate::math::scalar::deg2rad;
use crate::math::{Cylinder, Matrix, Matrix33, Vec3};
use crate::object::{Kind, Object};
use crate::player_cameras::Cam;
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;
/// `bctPhysics`: who has tied a bone
const PHYSICS: u32 = 1;

// ---- objects of parts ----

pub(crate) unsafe fn build(holder: *mut Holder, sleeps: bool, tells_bones: bool) -> *mut OwnShell {
    let me = OwnShell::new();
    let shell = &mut *me;
    shell.build(model_of_holder(holder.cast()));
    xr_rs_ph_shell_belong_to(&shell.shell, holder.cast());
    shell.pose = *(holders().pose)(holder);
    xr_rs_ph_shell_start_here(&mut shell.shell, sleeps, tells_bones);
    xr_rs_ph_shell_set(&shell.shell, Setting::Air, numbers::AIR_SPEED, numbers::AIR_TURN);
    me
}

/// `P_create_Shell` and `build_FromKinematics`: it is not in the world yet.
pub(crate) unsafe fn build_only(object: Object) -> super::hands::Shell {
    let shell = OwnShell::new();
    (*shell).build(crate::graphics::hands::bones(object.visual().cast()).cast());
    xr_rs_ph_shell_belong_to(&(*shell).shell, object.holder());
    shell.cast()
}

unsafe fn fix(part: *mut c_void) {
    if let Some(part) = part.cast::<OwnPart>().as_mut() {
        xr_rs_ph_part_fix(&mut part.part);
    }
}

/// One box as large as the model
pub(super) unsafe fn build_simple(holder: *mut Holder, mass: f32, sleeps: bool) -> *mut OwnShell {
    let object = Object::of_holder(holder.cast()).expect("a body for nobody");
    let me = OwnShell::new();
    let shell = &mut *me;
    let (translate, halfsize) = (*models::range(object.visual().cast())).center_half_size();
    let part = OwnPart::new();
    (*part).add(kind::BOX.into(), form_of(&Obb { rotate: Matrix33::IDENTITY, translate, halfsize }));
    shell.add(part);
    xr_rs_ph_shell_set_mass(&shell.shell, mass, false);
    xr_rs_ph_shell_belong_to(&shell.shell, holder.cast());
    if object.parent().is_none() {
        let pose = *(holders().pose)(holder);
        xr_rs_ph_shell_start_moving(&mut shell.shell, &pose, &pose, sleeps);
    }
    me
}

/// What the config of an object that is set on the map says about its body
unsafe fn apply(from: Lines, shell: &mut OwnShell, mut fixed: bool) {
    const COMMON: &CStr = c"physics_common";
    const COLLIDE: &CStr = c"collide";
    const ANIMATED: &CStr = c"animated_object";
    if from.has_section(COMMON) {
        fixed |= from.has(COMMON, c"fixed_bones");
        for bone in bones_of(shell.model, from.text(COMMON, c"fixed_bones")) {
            fix(xr_rs_ph_shell_element(&shell.shell, bone));
        }
    }
    let is_animated = from.has_section(ANIMATED);
    if from.has_section(COLLIDE) {
        let mut be = |name, bit| {
            if from.has(COLLIDE, name) {
                shell.placed.object.class |= bit;
            }
        };
        if fixed || is_animated {
            be(c"ignore_static", class::NOT_LEVEL);
        }
        be(c"small_object", class::SMALL);
        be(c"ignore_small_objects", class::NOT_SMALL);
        be(c"ignore_ragdoll", class::NOT_RAGDOLL);
        be(c"ignore_animated_objects", class::NOT_ANIMATED);
    }
    if is_animated {
        shell.be_animated(from, ANIMATED);
    }
}

pub(crate) unsafe fn destroy_physics_shell(shell: &mut *mut OwnShell) {
    let shell = core::mem::replace(shell, null_mut());
    if !shell.is_null() {
        OwnShell::free(shell);
    }
}

/// It meets nothing but the level.
pub(crate) unsafe fn new_piece() -> *mut OwnShell {
    let shell = OwnShell::new();
    (*shell).placed.object.only_level = true;
    shell
}

pub(crate) unsafe fn build_simple_shell(holder: *mut Holder, mass: f32, sleeps: bool) -> *mut OwnShell { build_simple(holder, mass, sleeps) }

pub(crate) unsafe fn apply_spawn_config(from: *const Ini, shell: *mut OwnShell, fixed: bool) {
    if let Some(from) = Lines::of(from) {
        apply(from, &mut *shell, fixed);
    }
}

/// Of a model with solids, but not in the world yet
pub(crate) unsafe fn body_of_model(model: models::Bones) -> super::hands::Shell {
    let shell = OwnShell::new();
    (*shell).build(model);
    shell.cast()
}
/// It leaves the world and is deleted.
pub(crate) unsafe fn free_body(shell: super::hands::Shell) {
    OwnShell::free(shell.cast());
}
/// One that belongs to no part any more
pub(crate) unsafe fn free_solid(solid: super::hands::Solid) {
    (*solid).destroy();
    crate::engine_core::memory::free(solid.cast());
}

// ---- what stands still ----

/// Nothing moves the bones of something that has not broken yet.
unsafe extern "C-unwind" fn bone_stays(_: *mut models::Instance) {}

/// Something that breaks when it is hit hard enough
pub unsafe fn build_still(holder: *mut Holder, touched: Option<Callback>) -> *mut OwnStill {
    let object = Object::of_holder(holder.cast()).expect("a body for nobody");
    let model = model_of(object);
    assert!(!model.is_null(), "need visual to build");
    models::calculate(model, true);
    let halfsize = (*models::range(object.visual().cast())).half_size();
    let around = Obb { rotate: Matrix33::IDENTITY, translate: Vec3::ZERO, halfsize };
    let still = OwnStill::new(holder, &around, NOWHERE, touched);
    models::calculate(model, true);
    for bone in 0..models::bone_count(model) {
        let param = (*models::instance(model, bone)).callback_param();
        models::tie(model, bone, PHYSICS, bone_stays, param, true);
    }
    still
}

pub unsafe fn new_ladder(ladder: *const Rungs, around: &Obb) -> *mut OwnStill {
    let still = OwnStill::new((*ladder).holder.cast(), around, ladder, Some(xr_rs_ph_ladder_touched));
    (*still).be_of((*ladder).material);
    still
}

// ---- contacts ----

/// `StaticEnvironmentCB`: such a contact goes to the island that the callback data of the shape names, and to nobody else.
pub(super) unsafe extern "C-unwind" fn meets_level(collides: *mut bool, is_first: bool, c: *mut Meeting, _first: *mut c_void, _second: *mut c_void) {
    let joint = dJointCreateContact(null_mut(), (*world()).contacts, c.cast()).cast();
    let shape = (*c).geom.shapes[usize::from(!is_first)];
    connect_joint(active((*data_of(shape)).callback_data.cast::<Island>()), joint);
    let body = dGeomGetBody(shape);
    let (first, second) = if is_first { (body, null_mut()) } else { (null_mut(), body) };
    dJointAttach(joint, first, second);
    *collides = false;
}
/// `DamageReceiverCollisionCallback`
pub(super) unsafe extern "C-unwind" fn hurts(_collides: *mut bool, is_first: bool, c: *mut Meeting, first: *mut c_void, second: *mut c_void) {
    xr_rs_ph_hurts(is_first, &*c, &[&*first.cast::<Material>(), &*second.cast()]);
}
/// `BreakableObjectCollisionCallback`
pub(super) unsafe extern "C-unwind" fn hurts_fixed(_collides: *mut bool, is_first: bool, c: *mut Meeting, _first: *mut c_void, _second: *mut c_void) {
    xr_rs_ph_hurts_fixed(is_first, &*c);
}

// ---- carrying ----

/// Who carries needs a section "capture" in the config of their model.
unsafe fn capture(who: *mut Person, thing: *mut Holder, find: impl FnOnce(*mut Shell, &Vec3) -> *mut c_void) -> *mut Capture {
    let figure: *mut Figure = &raw mut (*who).figure;
    let found = able(&*figure, thing).and_then(|(shell, model, config)| {
        const CAPTURE: &CStr = c"capture";
        let bone = models::find(model, config.text(CAPTURE, c"bone").as_ptr());
        assert!(bone != NO_BONE, "wrong capture bone");
        let hand: *const Matrix = models::bone_now(model, bone);
        let part = find(shell, &(*hand).c).cast::<OwnPart>().as_mut()?;
        let number = |name| config.float(CAPTURE, name);
        let skill = Skill {
            reach: number(c"pull_distance"),
            close: number(c"distance"),
            force: number(c"capture_force"),
            most_pull: number(c"pull_force"),
            speed_scale: number(c"velocity_scale"),
            time: (config.int(CAPTURE, c"time_limit") as u32).wrapping_mul(1000),
        };
        Some((&raw mut part.part, hand, skill))
    });
    let (part, hand, skill): (*mut Part, _, _) = found.unwrap_or((null_mut(), null(), Skill::NONE));
    xr_rs_ph_capture_new(figure, thing, part, hand, &skill, now)
}
unsafe fn able(who: &Figure, thing: *mut Holder) -> Option<(*mut Shell, models::Bones, Lines)> {
    if thing.is_null() || !who.exists || who.owner.is_null() {
        return None;
    }
    let shell = (holders().shell)(thing);
    if shell.is_null() || !(*shell).is(shells_flag::ACTIVE) || Object::of_holder(thing.cast())?.is(Kind::InventoryItem) {
        return None;
    }
    let model = model_of_holder(who.owner);
    if model.is_null() {
        return None;
    }
    let config = Lines::of(models::settings(model).cast())?;
    config.has_section(c"capture").then_some((shell, model, config))
}
unsafe extern "C-unwind" fn now() -> u32 {
    numbers::now()
}

/// `phcapture_create`: the part closest to the hand
pub(crate) unsafe fn xr_rs_ph_capture_near(
    who: *mut Person,
    thing: *mut Holder,
    may: Option<unsafe extern "C-unwind" fn(*mut c_void, *mut c_void) -> bool>,
    asked: *mut c_void,
) -> *mut Capture {
    capture(who, thing, |shell, hand| xr_rs_ph_shell_nearest(&*shell, hand, may, asked))
}
/// The part at a bone
pub(crate) unsafe fn xr_rs_ph_capture_bone(who: *mut Person, thing: *mut Holder, bone: u16) -> *mut Capture {
    capture(who, thing, |_, _| {
        let model = model_of_holder(thing.cast());
        if bone == NO_BONE || model.is_null() { null_mut() } else { (*models::instance(model, bone)).callback_param() }
    })
}

// ---- room to appear in ----

/// The box that looks for it. It must stay where it is while it does.
#[repr(C)]
struct Looking {
    placed: Placed,
    room: Room,
}

/// Looks for room around a place. Tells whether there was some, where, and how large the box is then.
pub(crate) unsafe fn look_for_room(holder: *mut Holder, at: Vec3, size: Vec3, prepare: impl FnOnce(&mut Placed, &mut Room)) -> (bool, Vec3, Vec3) {
    let mut memory = Box::<Looking>::new_uninit();
    let me = memory.as_mut_ptr();
    Placed::begin(&raw mut (*me).placed);
    xr_rs_ph_room_init(&raw mut (*me).room, &raw mut (*me).placed.object);
    xr_rs_ph_room_begin(&mut (*me).room, &at, &size, holder.cast());
    (*me).placed.enter(true);
    prepare(&mut (*me).placed, &mut (*me).room);
    let is_found = xr_rs_ph_room_find(&raw mut (*me).room, &size, 1, core::f32::consts::PI / 8.0, false, speeds_of_others);
    let [x, y, z, ..] = *dBodyGetPosition((*me).room.body).cast::<[f32; 3]>();
    let mut now = Vec3::ZERO;
    xr_rs_ph_room_size(&(*me).room, &mut now);
    (*me).placed.enter(false);
    xr_rs_ph_room_end(&mut (*me).room);
    Placed::end(&raw mut (*me).placed);
    (is_found, Vec3::new(x, y, z), now)
}

/// What everything in the world did before somebody looked for room. The rest stays where the search has pushed it, but not in motion.
static mut SPEEDS: Vec<(Synced, NetState)> = Vec::new();

/// `remember`: or give them back
unsafe extern "C-unwind" fn speeds_of_others(remember: bool) {
    let all = &mut *&raw mut SPEEDS;
    if !remember {
        for (who, before) in core::mem::take(all) {
            let mut now = NetState::default();
            who.get(&mut now);
            (now.angular_vel, now.linear_vel, now.enabled) = (before.angular_vel, before.linear_vel, before.enabled);
            who.set(&now);
        }
        return;
    }
    all.clear();
    let mut add = |who: Synced| {
        let mut state = NetState::default();
        who.get(&mut state);
        all.push((who, state));
    };
    List::each(&raw mut (*world()).objects, false, |o| match WorldObject::is_what(o) {
        Is::Shell(shell) => {
            for &part in &(*shell).parts {
                add(Synced::part(part));
            }
        }
        Is::Figure(figure) => add(Synced::figure(figure)),
        _ => {}
    });
}
pub(super) unsafe fn forget_speeds() {
    *&mut *&raw mut SPEEDS = Vec::new();
}

pub(super) unsafe fn room_for_explosion(holder: *mut Holder, size: Vec3, at: Vec3) -> (Vec3, Vec3) {
    let (_, place, now) = look_for_room(holder, at, size, |placed, room| {
        placed.object.class |= class::NOT_CHARACTER;
        dBodySetGravityMode(room.body, 0);
    });
    (now, place)
}
pub(super) unsafe fn room_for_thing(holder: *mut Holder, pose: &Matrix, size: &Vec3, at: Vec3) -> Vec3 {
    look_for_room(holder, at, *size, |placed, room| {
        xr_rs_ph_room_turn(room, pose);
        if let Some(shell) = (holders().shell)(holder).as_ref() {
            (placed.object.group, placed.object.class) = ((*shell.object).group, (*shell.object).class);
        }
    })
    .1
}
pub(super) unsafe fn room_for_character(size: &Vec3, at: Vec3, pose: &Matrix, no_characters: bool, turns: bool, holder: *mut Holder) -> Vec3 {
    look_for_room(holder, at, *size, |placed, room| {
        if no_characters {
            placed.object.class |= class::NOT_CHARACTER;
        }
        if turns {
            xr_rs_ph_room_turn(room, pose);
        }
    })
    .1
}

// ---- the camera of the player ----

/// What it is pushed with: a box for walls and a cylinder for people. Null: not made yet
static mut CAMERA_SHELL: *mut OwnShell = null_mut();
/// How deep it may be in somebody, and how far in front of it the cylinder is
const SKIN: f32 = 0.4;
const SHIFT: f32 = 0.3;

unsafe fn camera_shell(player: *mut Holder) -> *mut OwnShell {
    const MASS: f32 = 10.0;
    let me = build_simple(player, MASS, true);
    let shell = &mut *me;
    let root = &mut shell.root().part;
    let cylinder = Cylinder { center: Vec3::new(0.0, -0.8, 0.0), direction: Vec3::new(0.0, 1.0, 0.0), height: 1.8, radius: 0.5 };
    let people = GameShape::new(kind::CYLINDER.into(), form_of(&cylinder));
    xr_rs_ph_geom_build(&mut *people, &Vec3::ZERO);
    xr_rs_ph_geom_set_body(&mut *people, root.body);
    own_data((*people).inner()).others[0] = player.cast();
    let transform = (*people).holder.cast();
    dGeomSetCollideBits(transform, dGeomGetCollideBits(transform) & !1);
    xr_rs_ph_part_take_shape(root, people);
    xr_rs_ph_shell_set(&shell.shell, Setting::Gravity, 0.0, 0.0);
    xr_rs_ph_shell_object_contact(&shell.shell, 0, Some(xr_rs_ph_camera_meets));
    dGeomUserDataSetObjectContactCallback((*people).inner(), Some(xr_rs_ph_camera_meets_people));
    xr_rs_ph_shell_set_contact(&shell.shell, None);
    xr_rs_ph_shell_set_callback_data(&shell.shell, me.cast());
    // Nothing turns it.
    let mut heavy = mass::sphere(1.0, 10_000_000.0);
    mass::adjust(&mut heavy, MASS);
    xr_rs_ph_shell_set_masses(&shell.shell, &heavy, false);
    xr_rs_ph_part_set_center(root, &Vec3::ZERO);
    let walls = xr_rs_ph_geoms_at(&*root.shapes, 0).cast::<GameShape>();
    xr_rs_ph_geom_put(&mut *walls, &Matrix::IDENTITY);
    shell.placed.collides(false);
    xr_rs_ph_shell_disable(&shell.shell);
    me
}
unsafe fn camera(player: *mut Holder, size: Vec3, pose: Matrix) -> Camera {
    if CAMERA_SHELL.as_ref().is_some_and(|shell| shell.owner() != player) {
        destroy_physics_shell(&mut *&raw mut CAMERA_SHELL);
    }
    if CAMERA_SHELL.is_null() {
        CAMERA_SHELL = camera_shell(player);
    }
    let clamp = g_clamp_actor_camera_collision.get() != 0;
    Camera { shell: &raw mut (*CAMERA_SHELL).shell, holder: player, size, pose, clamp, skin: SKIN, shift: SHIFT }
}

/// The body of the camera goes. `of`: only if it is theirs
pub(crate) unsafe fn drop_camera(of: Option<Object>) {
    if of.is_none_or(|who| CAMERA_SHELL.as_ref().is_some_and(|shell| shell.owner() == who.holder().cast())) {
        destroy_physics_shell(&mut *&raw mut CAMERA_SHELL);
    }
    super::clear_view::drop_bodies(of.map(|who| who.holder().cast()));
}

pub(crate) unsafe fn is_camera_stuck(size: *const Vec3, pose: *const Matrix, player: *mut Holder) -> bool {
    xr_rs_ph_camera_is_stuck(&camera(player, *size, *pose))
}

/// `near`: of what is drawn. The box is what lies before that.
pub(crate) unsafe fn move_camera(face: *mut CameraBase, near: f32, player: *mut Holder) {
    const AROUND: f32 = 0.04;
    let cam = &mut (*face).cam;
    let height = near * tanf(deg2rad(cam.fov) / 2.0);
    let width = height / (*engine_device::data()).numbers.aspect;
    let size = Vec3::new(width + AROUND, height + AROUND, near / 2.0 + AROUND);
    let pose = Matrix { i: cam.up.cross(cam.dir), j: cam.up, k: cam.dir, c: cam.at + cam.dir.mul(near / 2.0), ..Matrix::IDENTITY };
    if xr_rs_ph_camera_move(&camera(player, size, pose), &mut cam.at) {
        cam.at = cam.at + cam.dir.mul(-near / 2.0);
    }
}
/// `CCameraBase`
#[repr(C)]
pub(crate) struct CameraBase {
    _table: *const c_void,
    _parent: *mut c_void,
    cam: Cam,
}

//! What the game's things do with the physics of their bodies, for Rust that knows them as C++ does: by `CPhysicsShell`, `CPhysicsElement`
//! and `CPhysicsJoint`. Cars, drones, whirlwinds, helicopters and all that can be dropped go through here instead of through C++.
//!
//! Shells have parts, which are counted from 0, and joints between them. A handle must be of something that is still there.
//!
//! The rigs of those things have made-up bodies, and say with `xr_rs_ph_rig_hand` what each of these functions does with them.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)]

use super::bones::{part_of, xr_rs_ph_part_forget_bone, xr_rs_ph_part_tell_bone, xr_rs_ph_shell_follow, xr_rs_ph_shell_hold_bones, xr_rs_ph_shell_to_bones, xr_rs_ph_shell_built, xr_rs_ph_shell_element, xr_rs_ph_shell_element_above};
use super::contacts::Meeting;
use super::geometry::*;
use super::joints::*;
use super::objects::{xr_rs_ph_object_collide, xr_rs_ph_object_reinit, class, flag as object_flag, xr_rs_ph_group_new, xr_rs_ph_updated_set, Object, Updated};
use super::ode::bodies::{dBodyGetGravityMode, dBodyGetPointVel, dBodyGetPosition};
use super::ode::shapes::{dGeomGetData, dGeomSetPosition};
use super::parts::{history, *};
use super::rules::BoxOf;
use super::shapes::{data_of, xr_rs_ph_shape_before_triangle, xr_rs_ph_shape_calls, ShapeData};
use super::shells::{self, *};
use super::world::world;
use super::{joints, parts};
use crate::math::{Matrix, Vec2, Vec3};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// `CPhysicsShell`, `CPhysicsElement`, `CPhysicsJoint`
pub type Shell = *mut c_void;
pub type Part = *mut c_void;
pub type Joint = *mut c_void;
/// `XrRsPhGeom`: what a `CODEGeom` has in Rust
pub type Solid = *mut GameShape;
/// `bctPhysics`: that a part leads a bone
pub const LEADS: u32 = super::bones::PHYSICS;
/// `ObjectContactCallbackFun`
pub type Touch = super::shapes::Callback;
/// `dContact`
pub type Contact = Meeting;

/// One of two solids that touch
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Toucher {
    /// `IPhysicsShellHolder`, or null
    pub holder: *mut c_void,
    /// Minus infinity if it has not touched the level yet
    pub was_at: Vec3,
    /// It is being pushed out of a triangle that it came through.
    pub is_pushed: bool,
}

/// Where a `CPhysicsShell` has its [`shells::Shell`], and a `CPhysicsJoint` its [`GameJoint`]
static SHELL_AT: AtomicUsize = AtomicUsize::new(0);
static JOINT_AT: AtomicUsize = AtomicUsize::new(0);

pub(super) fn know_where_they_are(shell: usize, joint: usize) {
    SHELL_AT.store(shell, Relaxed);
    JOINT_AT.store(joint, Relaxed);
}

pub(crate) unsafe fn sh<'a>(shell: Shell) -> &'a mut shells::Shell {
    &mut *shell.cast::<u8>().add(SHELL_AT.load(Relaxed)).cast()
}

pub(super) unsafe fn pt<'a>(part: Part) -> &'a mut parts::Part {
    &mut *part_of(part)
}

pub(super) unsafe fn jt<'a>(joint: Joint) -> &'a mut GameJoint {
    &mut *joint.cast::<u8>().add(JOINT_AT.load(Relaxed)).cast()
}

pub(super) unsafe fn object(shell: Shell) -> *mut Object {
    sh(shell).object
}

crate::hands! {
    xr_rs_ph_rig_hand
    // ---- a shell
    fn is_active(s: Shell) -> bool { sh(s).is(shells::flag::ACTIVE) }
    /// Its bones have told it its place too.
    fn is_full_active(s: Shell) -> bool { sh(s).is(shells::flag::ACTIVE) && !sh(s).is(shells::flag::ACTIVATING) }
    fn is_awake(s: Shell) -> bool { (*object(s)).is_awake() }
    /// Some part of it can break off.
    fn is_breakable(s: Shell) -> bool { xr_rs_ph_shell_breaking(sh(s)) & 1 != 0 }
    /// Its fast parts are watched: `HasTracedGeoms`
    fn is_traced(s: Shell) -> bool { xr_rs_ph_shell_traces(sh(s)) }
    fn is_fractured(s: Shell) -> bool { xr_rs_ph_shell_breaking(sh(s)) & 4 != 0 }
    fn wake(s: Shell, on: bool) {
        if on { xr_rs_ph_shell_enable(sh(s)) } else { xr_rs_ph_shell_disable(sh(s)) }
    }
    /// `SplitterHolderActivate`, `SplitterHolderDeactivate`
    fn may_split(s: Shell, on: bool) { shells::xr_rs_ph_shell_places_wake(sh(s), on) }
    /// `EnableCollision`, `DisableCollision`
    fn collide(s: Shell, on: bool) {
        let object = object(s);
        ((*(*world()).game).enter)((*object).game, on);
        (*object).set(object_flag::COLLIDES_NOT, !on);
    }
    /// `mXFORM`: where it was when somebody last asked
    fn frame(s: Shell) -> *mut Matrix { sh(s).pose }
    /// `GetGlobalTransformDynamic`: where it is
    fn place(s: Shell, out: *mut Matrix) { xr_rs_ph_shell_now(sh(s), out) }
    /// `InterpolateGlobalTransform`: where it is drawn
    fn shown(s: Shell, out: *mut Matrix) { xr_rs_ph_shell_shown(sh(s), out) }
    /// `SetGlTransformDynamic`
    fn put(s: Shell, to: *const Matrix) { xr_rs_ph_shell_move_to(sh(s), &*to) }
    /// `TransformPosition`
    fn move_by(s: Shell, way: *const Matrix) { xr_rs_ph_shell_move(sh(s), &*way, history::WHERE_IT_IS) }
    /// `SetTransform`
    fn lead(s: Shell, to: *const Matrix) { xr_rs_ph_shell_place(sh(s), &*to, history::NOWHERE) }
    /// `get_box`: its bounds in a place
    fn bounds(s: Shell, place: *const Matrix, size: *mut Vec3, center: *mut Vec3) {
        let axes = [(*place).i, (*place).j, (*place).k];
        let (mut low, mut high) = ([0.0; 3], [0.0; 3]);
        for i in 0..3 {
            xr_rs_ph_shell_reach(sh(s), &axes[i], 0.0, &mut low[i], &mut high[i]);
        }
        let mut answer = BoxOf { axes, low, high, size: Vec3::ZERO, middle: Vec3::ZERO };
        answer.decide();
        (*size, *center) = (answer.size, answer.middle);
    }
    /// `Activate`: into the world, on its way from one place to another
    fn activate(s: Shell, from: *const Matrix, to: *const Matrix) { xr_rs_ph_shell_start_moving(sh(s), &*from, &*to, false) }
    /// `Activate` with a speed
    fn launch(s: Shell, from: *const Matrix, speed: *const Vec3, spin: *const Vec3) { xr_rs_ph_shell_start(sh(s), &*from, &*speed, &*spin, false) }
    fn set_scale(s: Shell, scale: f32) {
        if sh(s).bones().is_some() {
            xr_rs_ph_shell_scale(sh(s), &Vec3::new(scale, scale, scale));
        }
    }
    /// `Activate` where its frame is. Its bones do not hear of it, unless it says so.
    fn activate_here(s: Shell, sleeps: bool, tells_bones: bool) { xr_rs_ph_shell_start_here(sh(s), sleeps, tells_bones) }
    /// `SetPrefereExactIntegration`
    fn be_exact(s: Shell) { super::islands::xr_rs_ph_island_exact(&raw mut (*object(s)).island, false) }
    /// `SetScale`, each axis on its own
    fn stretch(s: Shell, scale: *const Vec3) {
        if sh(s).bones().is_some() {
            xr_rs_ph_shell_scale(sh(s), &*scale);
        }
    }
    /// `cbNCStatic`: it does not collide with the level.
    fn ignore_level(s: Shell, on: bool) { (*object(s)).set_class(class::NOT_LEVEL, on) }
    /// `set_ObjectContactCallback`: the only one that hears of what it touches, or no one
    fn tell_touch(s: Shell, whom: Option<Touch>) { xr_rs_ph_shell_object_contact(sh(s), 0, whom) }
    /// `add_ObjectContactCallback`, `remove_ObjectContactCallback`
    fn hear_touch(s: Shell, on: bool, whom: Touch) { xr_rs_ph_shell_object_contact(sh(s), if on { 1 } else { -1 }, Some(whom)) }
    /// `set_ContactCallback`: nobody hears of what it touches of the level.
    fn hush_level(s: Shell) { xr_rs_ph_shell_set_contact(sh(s), None) }
    /// `set_PhysicsRefObject`: whose body it is, an `IPhysicsShellHolder`
    fn belong_to(s: Shell, holder: *mut c_void) { xr_rs_ph_shell_belong_to(sh(s), holder) }
    /// `SetAllGeomTraced`: it is so fast that the ways of its solids are looked at too.
    fn trace(s: Shell) { xr_rs_ph_shell_trace_shapes(sh(s)) }
    /// `CollideAll`: finds out what it touches now, without moving
    fn look_around(s: Shell) {
        xr_rs_ph_object_collide(object(s));
        xr_rs_ph_object_reinit(object(s));
    }
    /// `EnabledCallbacks`: whether it leads the bones of its model
    fn lead_bones(s: Shell, on: bool) { xr_rs_ph_shell_hold_bones(sh(s), on) }
    /// `GetBonesCallback`: whom a bone calls to be where the part is that it is given with it
    fn bones_call(_s: Shell) -> crate::graphics::hands::Callback { super::bones::xr_rs_ph_bone_moved }
    /// `ToAnimBonesPositions`: to where the bones are, and nobody knows how it got there
    fn to_bones(s: Shell) { xr_rs_ph_shell_to_bones(sh(s), history::NOWHERE) }
    /// `AnimToVelocityState`: as fast as it takes to be where the bones are by then. False if some part is too slow
    fn follow_bones(s: Shell, seconds: f32, times: f32) -> bool {
        xr_rs_ph_shell_follow(sh(s), seconds, parts::MOST_SPEED * times, parts::MOST_TURN * times)
    }
    /// `setForce` and `setTorque` of nothing
    fn forget_forces(s: Shell) {
        xr_rs_ph_shell_push_each(sh(s), push::SET_FORCE, &Vec3::ZERO);
        xr_rs_ph_shell_push_each(sh(s), push::SET_TORQUE, &Vec3::ZERO);
    }
    /// `Update`
    fn update(s: Shell) { xr_rs_ph_shell_frame(sh(s)) }
    fn speed(s: Shell, out: *mut Vec3) { xr_rs_ph_part_speed(&*sh(s).parts[0], false, out) }
    fn spin(s: Shell, out: *mut Vec3) { xr_rs_ph_part_speed(&*sh(s).parts[0], true, out) }
    fn set_speed(s: Shell, speed: *const Vec3) { xr_rs_ph_shell_set_speed(sh(s), false, &*speed) }
    fn set_spin(s: Shell, spin: *const Vec3) { xr_rs_ph_shell_set_speed(sh(s), true, &*spin) }
    /// `SetMaterial`
    fn set_material(s: Shell, material: u16) { xr_rs_ph_shell_set_material(sh(s), material) }
    fn volume(s: Shell) -> f32 { xr_rs_ph_shell_volume(sh(s)) }
    fn shell_mass(s: Shell) -> f32 { xr_rs_ph_shell_mass(sh(s)) }
    /// `setMass`: shared by the volumes
    fn set_mass(s: Shell, mass: f32) { xr_rs_ph_shell_set_mass(sh(s), mass, false) }
    /// `setMass1`: shared evenly
    fn share_mass(s: Shell, mass: f32) { xr_rs_ph_shell_set_mass(sh(s), mass, true) }
    /// `SmoothElementsInertia`
    fn smooth(s: Shell, share: f32) { xr_rs_ph_shell_smooth_masses(sh(s), share) }
    fn resist_air(s: Shell, speed: f32, turn: f32) { xr_rs_ph_shell_set(sh(s), Setting::Air, speed, turn) }
    /// `set_DynamicScales`: how much of its speed and turning it keeps
    fn keep_speed(s: Shell, speed: f32, turn: f32) { xr_rs_ph_shell_set(sh(s), Setting::Scales, speed, turn) }
    /// `get_ApplyByGravity`
    fn falls(s: Shell) -> bool { sh(s).parts.first().is_some_and(|part| dBodyGetGravityMode((**part).body) != 0) }
    /// `set_ApplyByGravity`
    fn fall(s: Shell, on: bool) { xr_rs_ph_shell_set(sh(s), Setting::Gravity, f32::from(u8::from(on)), 0.0) }
    /// `setForce` and `setTorque` of nothing, and no speed
    fn stop(s: Shell) {
        xr_rs_ph_shell_push_each(sh(s), push::SET_TORQUE, &Vec3::ZERO);
        xr_rs_ph_shell_push_each(sh(s), push::SET_FORCE, &Vec3::ZERO);
        xr_rs_ph_shell_set_speed(sh(s), false, &Vec3::ZERO);
        xr_rs_ph_shell_set_speed(sh(s), true, &Vec3::ZERO);
    }
    /// `applyGravityAccel`
    fn pull(s: Shell, accel: *const Vec3) { xr_rs_ph_shell_pull(sh(s), &*accel) }
    /// `applyImpulse`
    fn hit(s: Shell, dir: *const Vec3, impulse: f32) { xr_rs_ph_shell_hit(sh(s), &*dir, impulse) }
    /// `applyImpulseTrace`: at a place of a bone
    fn hit_bone(s: Shell, at: *const Vec3, dir: *const Vec3, impulse: f32, bone: u16) {
        super::bones::xr_rs_ph_shell_trace(sh(s), &*at, &*dir, impulse, Some(&bone))
    }
    /// `applyImpulseTrace` without a bone: at a place of the first part
    fn hit_in_root(s: Shell, at: *const Vec3, dir: *const Vec3, impulse: f32) {
        super::bones::xr_rs_ph_shell_trace(sh(s), &*at, &*dir, impulse, None)
    }
    /// `applyForce`, `applyTorque`, `applyRelTorque`: shared by the masses
    fn force(s: Shell, v: *const Vec3) { xr_rs_ph_shell_push_by(sh(s), push::FORCE, (*v).x, (*v).y, (*v).z) }
    fn torque(s: Shell, v: *const Vec3) { xr_rs_ph_shell_push_by(sh(s), push::TORQUE, (*v).x, (*v).y, (*v).z) }
    fn own_torque(s: Shell, v: *const Vec3) { xr_rs_ph_shell_push_by(sh(s), push::OWN_TORQUE, (*v).x, (*v).y, (*v).z) }
    /// `SetSmall`, `SetIgnoreSmall`
    fn set_small(s: Shell) { (*object(s)).add_class(class::SMALL) }
    fn ignore_small(s: Shell) { (*object(s)).add_class(class::SMALL << 1) }
    /// In a new group, or in that of another shell if that has one: things of a group do not collide.
    fn group(s: Shell, with: Shell) {
        if with.is_null() {
            (*object(s)).join_group(xr_rs_ph_group_new());
        } else {
            (*object(s)).join_group_of(&*object(with));
        }
    }
    fn part_count(s: Shell) -> u16 { sh(s).parts.len() as u16 }
    fn part(s: Shell, i: u16) -> Part { (*sh(s).parts[i as usize]).face }
    /// `get_Element`: the part of a bone, or null
    fn part_of_bone(s: Shell, bone: u16) -> Part { xr_rs_ph_shell_element(sh(s), bone) }
    /// `get_PhysicsParrentElement`: the part of a bone or of the next one above it that has one, or null
    fn part_above(s: Shell, bone: u16) -> Part { xr_rs_ph_shell_element_above(sh(s), bone) }
    /// `get_BuiltElement`: what a bone became, or null
    fn built_part(s: Shell, bone: u16) -> Part { xr_rs_ph_shell_built(sh(s), bone) }
    /// `get_Joint`: the joint of a bone, or null
    fn joint_of_bone(s: Shell, bone: u16) -> Joint { xr_rs_ph_shell_joint_of_bone(sh(s), bone) }

    // ---- where two solids touch
    /// `flPassable` of an `SGameMtl` that a [`Touch`] is told
    fn is_passable(material: *const c_void) -> bool { (*material.cast::<super::contacts::Material>()).is(super::contacts::material::PASSABLE) }
    /// The first or the second of them. False if it is the level
    fn toucher(touch: *const Meeting, second: bool, out: *mut Toucher) -> bool {
        let data = data_of((*touch).geom.shapes[usize::from(second)]);
        if data.is_null() {
            return false;
        }
        let [x, y, z, _] = (*data).last_pos;
        *out = Toucher { holder: (*data).others[0], was_at: Vec3::new(x, y, z), is_pushed: (*data).is_pushed };
        true
    }
    /// `ph_ref_attachment` of the first or the second of them: a [`crate::attached::Thing`], or null
    fn hangs(touch: *const Meeting, second: bool) -> *mut c_void {
        data_of((*touch).geom.shapes[usize::from(second)]).as_ref().map_or(null_mut(), |data| data.others[1])
    }
    /// `m_Name` of an `SGameMtl`
    fn material_name(material: *const c_void) -> *const core::ffi::c_char { (*material.cast::<super::contacts::Material>()).name() }
    /// Where they touch
    fn touch_place(touch: *const Meeting, out: *mut Vec3) {
        let [x, y, z, _] = (*touch).geom.pos;
        *out = Vec3::new(x, y, z);
    }
    /// Which way the first of them is pushed
    fn touch_normal(touch: *const Meeting, out: *mut Vec3) {
        let [x, y, z, _] = (*touch).geom.normal;
        *out = Vec3::new(x, y, z);
    }
    /// For a solid that is being pushed out of a triangle: how far in front of it its middle is, and which way that faces
    fn before_wall(touch: *const Meeting, second: bool, facing: *mut Vec3) -> f32 {
        xr_rs_ph_shape_before_triangle((*touch).geom.shapes[usize::from(second)], facing)
    }
    /// `fixed_step`: the seconds of a step of the world
    fn step_time() -> f32 { *(*(*world()).settings).step }
    /// `phTimefactor`
    fn time_factor() -> f32 { *(*(*world()).settings).time_factor }
    /// `CPHWorld::Gravity`
    fn gravity() -> f32 { (*world()).gravity }
    /// Whether something of Rust is told about each step
    fn hear_steps(who: *mut Updated, on: bool) { xr_rs_ph_updated_set(who, on) }

    /// `fShootFactor`: how much of a shot a material takes. `material`: its number
    fn stops_shots(material: u16) -> f32 { (*((*(*world()).game).material)(material)).shoot[0] }
    /// `fVisTransparencyFactor`: how much one sees through a material
    fn lets_see(material: u16) -> f32 { (*((*(*world()).game).material)(material)).lets_see }

    // ---- a part
    fn is_part_active(p: Part) -> bool { pt(p).is_active() }
    fn is_part_awake(p: Part) -> bool { pt(p).is_awake() }
    fn wake_part(p: Part) { xr_rs_ph_part_enable(pt(p)) }
    /// `mXFORM`: in the shell
    fn part_frame(p: Part) -> *mut Matrix { pt(p).pose }
    fn part_shown(p: Part, out: *mut Matrix) { xr_rs_ph_part_shown(pt(p), out) }
    fn mass(p: Part) -> f32 { pt(p).mass.mass }
    /// `mass_Center`: where it is in the world
    fn center(p: Part) -> *const Vec3 { dBodyGetPosition(pt(p).body).cast() }
    /// `getRadius`
    fn radius(p: Part) -> f32 { xr_rs_ph_geoms_radius(&*pt(p).shapes) }
    /// `get_Extensions`: from where to where it reaches along a direction, seen from a point of it
    fn reach(p: Part, dir: *const Vec3, from: f32, out: *mut Vec2) {
        xr_rs_ph_geoms_reach(&*pt(p).shapes, &*dir, from, &mut (*out).x, &mut (*out).y)
    }
    /// `get_MaxAreaDir`
    fn largest_side(p: Part, out: *mut Vec3) { xr_rs_ph_geoms_largest_side(&*pt(p).shapes, out) }
    fn part_speed(p: Part, out: *mut Vec3) { xr_rs_ph_part_speed(pt(p), false, out) }
    fn part_spin(p: Part, out: *mut Vec3) { xr_rs_ph_part_speed(pt(p), true, out) }
    fn set_part_speed(p: Part, speed: *const Vec3) { xr_rs_ph_part_set_speed(pt(p), false, &*speed) }
    fn set_part_spin(p: Part, spin: *const Vec3) { xr_rs_ph_part_set_speed(pt(p), true, &*spin) }
    /// `GetPointVel`: of a place in the world
    fn speed_at(p: Part, at: *const Vec3, out: *mut Vec3) { dBodyGetPointVel(pt(p).body, (*at).x, (*at).y, (*at).z, out.cast()) }
    fn part_force(p: Part, v: *const Vec3) { xr_rs_ph_part_push(pt(p), push::FORCE, &*v) }
    /// `applyGravityAccel`
    fn pull_part(p: Part, accel: *const Vec3) { xr_rs_ph_part_pull(pt(p), &*accel) }
    fn part_own_force(p: Part, v: *const Vec3) { xr_rs_ph_part_push(pt(p), push::OWN_FORCE, &*v) }
    /// `setTorque`
    fn set_part_torque(p: Part, v: *const Vec3) { xr_rs_ph_part_push(pt(p), push::SET_TORQUE, &*v) }
    /// `applyImpulse`
    fn hit_part(p: Part, dir: *const Vec3, impulse: f32) { xr_rs_ph_part_hit(pt(p), &*dir, impulse) }
    /// `applyImpulseVsGF`: at a place in the world
    fn hit_part_at(p: Part, at: *const Vec3, dir: *const Vec3, impulse: f32) { xr_rs_ph_part_hit_at(pt(p), push::HIT, &*dir, &*at, impulse) }
    /// `applyImpulseTrace`: at a place of the first bone
    fn hit_part_in(p: Part, at: *const Vec3, dir: *const Vec3, impulse: f32) { xr_rs_ph_part_trace(pt(p), &*at, &*dir, impulse, 0) }
    /// `set_DynamicLimits`: how many times as fast as others it may turn
    fn spin_freely(p: Part, times: f32) { pt(p).limit_speed(parts::MOST_SPEED, parts::MOST_TURN * times) }
    /// It rolls: it may turn fast, no air holds it, and what it touches does as `grip` says.
    fn roll(p: Part, grip: *mut Grip) {
        spin_freely(p, 100.0);
        xr_rs_ph_geoms_add_object_contact(&mut *pt(p).shapes, Some(wheel_touches));
        xr_rs_ph_geoms_set_callback_data(&*pt(p).shapes, grip.cast());
        pt(p).hold_in_air(0.0, 0.0);
    }

    /// `Fix`, `ReleaseFixed`: nothing moves it.
    fn fix(p: Part, on: bool) {
        if on { xr_rs_ph_part_fix(pt(p)) } else { xr_rs_ph_part_unfix(pt(p)) }
    }
    /// `Activate`: into the world, with its bone, where the shell is there. `Deactivate`
    fn start_part(p: Part, shell_at: *const Matrix) {
        xr_rs_ph_part_start(pt(p), &(*shell_at).mul_43(&*pt(p).pose), &Vec3::ZERO, &Vec3::ZERO, false);
        xr_rs_ph_part_tell_bone(pt(p));
    }
    fn stop_part(p: Part) {
        xr_rs_ph_part_destroy(pt(p));
        xr_rs_ph_part_forget_bone(pt(p));
    }
    /// `m_SelfID`
    fn bone_of(p: Part) -> u16 { pt(p).bone_id() }
    /// `local_mass_Center`
    fn own_center(p: Part) -> *const Vec3 { &raw const (*pt(p).shapes).mass_center }

    // ---- the solids that a part is made of
    fn solid_count(p: Part) -> u16 { (*pt(p).shapes).count() }
    fn solid(p: Part, i: u16) -> Solid { (*pt(p).shapes).at(i) }
    /// `add_geom`: one that has been in another part, where it is in the world
    fn give_solid(p: Part, solid: Solid, bone: u16) {
        (*solid).set_bone(bone);
        xr_rs_ph_part_take_shape(pt(p), solid)
    }
    /// `remove_geom`
    fn take_solid(p: Part, solid: Solid) {
        xr_rs_ph_geom_set_body(&mut *solid, null_mut());
        xr_rs_ph_geoms_remove(&mut *pt(p).shapes, solid);
    }
    /// The `CODEGeom`
    fn solid_face(solid: Solid) -> *mut c_void { (*solid).face() }
    /// Of `collide_form::kind`
    fn solid_kind(solid: Solid) -> u32 { (*solid).kind() }
    /// Half of the sides of a box, or the radius and the height
    fn solid_size(solid: Solid, out: *mut Vec3) { xr_rs_ph_geom_size(&mut *solid, out) }
    fn set_solid_size(solid: Solid, size: *const Vec3) { xr_rs_ph_geom_set_size(&mut *solid, &*size) }
    /// `local_center`
    fn solid_center(solid: Solid) -> *const Vec3 { xr_rs_ph_geom_center(&mut *solid) }
    /// Its middle, in the part
    fn put_solid(solid: Solid, to: *const Vec3) { dGeomSetPosition((*solid).inner(), (*to).x, (*to).y, (*to).z) }
    /// `ph_ref_attachment`: the `Iscript_attachment` that it belongs to. Nothing for one that is not built
    fn solid_of_attached(solid: Solid, whom: *mut c_void) {
        if !(*solid).holder.is_null() {
            let data = dGeomGetData((*solid).inner()).cast::<ShapeData>();
            if !data.is_null() {
                (*data).others[1] = whom;
            }
        }
    }

    // ---- a joint
    /// The pointer becomes null when the joint is gone.
    fn tell_when_gone(j: Joint, whom: *mut Joint) { jt(j).back = whom }
    /// `IsWheelJoint`, `IsHingeJoint`
    fn is_wheel(j: Joint) -> bool { jt(j).kind == joints::WHEEL }
    fn is_hinge(j: Joint) -> bool { jt(j).kind == joints::HINGE }
    fn is_joint_active(j: Joint) -> bool { jt(j).is_active() }
    /// `Activate`, `Deactivate`
    fn start_joint(j: Joint) {
        xr_rs_ph_joint_create(jt(j));
        xr_rs_ph_joint_run(jt(j));
    }
    fn stop_joint(j: Joint) { xr_rs_ph_joint_destroy(jt(j)) }
    fn first_part(j: Joint) -> Part { face_of(jt(j).parts[0]) }
    fn second_part(j: Joint) -> Part { face_of(jt(j).parts[1]) }
    fn set_force(j: Joint, axis: i32, force: f32) { xr_rs_ph_joint_motor(jt(j), false, force, axis) }
    fn set_joint_speed(j: Joint, axis: i32, speed: f32) { xr_rs_ph_joint_motor(jt(j), true, speed, axis) }
    /// `SetForceAndVelocity`, which wakes the shell too
    fn drive(j: Joint, axis: i32, force: f32, speed: f32) {
        if let Some(shell) = jt(j).shell.as_ref() {
            xr_rs_ph_shell_enable(shell);
        }
        xr_rs_ph_joint_motor(jt(j), false, force, axis);
        xr_rs_ph_joint_motor(jt(j), true, speed, axis);
    }
    /// `SetHiLimitDynamic`, `SetLoLimitDynamic`: of the first axis, until the limits are set again
    fn set_end(j: Joint, is_high: bool, end: f32) { xr_rs_ph_joint_limit_now(jt(j), is_high, 0, end) }
    /// Of the first axis
    fn limits(j: Joint, out: *mut Vec2) { xr_rs_ph_joint_get_limits(jt(j), 0, &mut (*out).x, &mut (*out).y) }
    fn set_limits(j: Joint, to: *const Vec2) { xr_rs_ph_joint_limits(jt(j), (*to).x, (*to).y, 0) }
    /// Around the first axis, and how fast around the second one
    fn angle(j: Joint) -> f32 { xr_rs_ph_joint_angle(jt(j), 0) }
    fn rate(j: Joint) -> f32 { xr_rs_ph_joint_angle_rate(jt(j), 1) }
    /// Spring and damping of the joint
    fn springs(j: Joint, out: *mut Vec2) { xr_rs_ph_joint_factors(jt(j), true, 0, &world_springs(), &mut *out.cast()) }
    fn set_springs(j: Joint, to: *const Vec2) { xr_rs_ph_joint_springs(jt(j), (*to).x, (*to).y, &world_springs()) }
    /// Of the limits of its first axis
    fn axis_springs(j: Joint, out: *mut Vec2) { xr_rs_ph_joint_factors(jt(j), false, 0, &world_springs(), &mut *out.cast()) }
    fn set_axis_springs(j: Joint, to: *const Vec2) { xr_rs_ph_joint_axis_springs(jt(j), (*to).x, (*to).y, 0, &world_springs()) }
    /// Where an axis points in the world. Nothing if it is not active
    fn axis(j: Joint, axis: i32, out: *mut Vec3) { xr_rs_ph_joint_axis_now(jt(j), axis, &mut *out) }
    fn set_axis(j: Joint, axis: i32, to: *const Vec3) { xr_rs_ph_joint_aim(jt(j), joints::WHOLE, (*to).x, (*to).y, (*to).z, axis) }
    fn anchor(j: Joint, out: *mut Vec3) { xr_rs_ph_joint_anchor_now(jt(j), &mut *out) }
    /// `SetJointFudgefactorActive`
    fn set_leaving(j: Joint, factor: f32) { xr_rs_ph_joint_leaving(jt(j), factor) }
}

/// A bone that something else has moved goes with the shell again. Some models have no part for such a bone (the `stationary_mgun` of
/// base Anomaly is one), and calling one that is not there would crash. Such a bone calls nobody any more.
pub unsafe fn give_bone_back(s: Shell, model: crate::graphics::hands::Bones, bone: u16) {
    use crate::graphics::hands as models;
    let part = part_of_bone(s, bone);
    if part.is_null() {
        models::untie(model, bone);
    } else {
        models::tie(model, bone, super::bones::PHYSICS, bones_call(s), part, false);
    }
}

/// `applyHit`: a hit on a bone, as its kind of hit does it
pub unsafe fn take_hit(s: Shell, at: &Vec3, dir: &Vec3, impulse: f32, bone: u16, explodes: bool) {
    super::bones::xr_rs_ph_shell_get_hit(sh(s), at, dir, impulse, bone, explodes, crate::whole::everybody().random());
}

/// `flActorObstacle`: whether characters do not get through this. `material` may be null.
pub unsafe fn stops_characters(material: *const c_void) -> bool {
    material.cast::<super::contacts::Material>().as_ref().is_some_and(|it| it.is(super::contacts::material::STOPS_CHARACTERS))
}

/// `SetAirResistance` without numbers: `default_k_l`, `default_k_w`
pub unsafe fn resist_air_as_usual(s: Shell) {
    resist_air(s, 0.0002, 0.05);
}

/// `world_spring`, `world_damping`, `fixed_step`
unsafe fn world_springs() -> Springs {
    let settings = &*(*world()).settings;
    Springs { spring: *settings.spring, damping: *settings.damping, step: *settings.step }
}

unsafe fn face_of(part: *mut parts::Part) -> Part {
    part.as_ref().map_or(null_mut(), |part| part.face)
}

/// How a wheel holds on to the ground: factors for what the materials say
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub spring: f32,
    pub damping: f32,
    pub friction: f32,
}

impl Grip {
    /// What the materials say of a contact becomes what the wheel does.
    fn change(&self, friction: &mut f32, softness: &mut f32) {
        *friction *= self.friction;
        // `MulSprDmp`, which has always been given the softness for the stiffness as well
        let cfm = *softness;
        let factor = 1.0 / (self.spring * cfm + self.damping * (1.0 - cfm));
        *softness = cfm * factor * (factor * self.spring);
    }
}

/// Of each of the two shapes that touch, if it is a wheel
unsafe extern "C-unwind" fn wheel_touches(_collide: *mut bool, _is_first: bool, touch: *mut Meeting, _one: *mut c_void, _other: *mut c_void) {
    for shape in (*touch).geom.shapes {
        let data = data_of(shape);
        if !data.is_null() && xr_rs_ph_shape_calls(data, wheel_touches) {
            let grip = &*(*data).callback_data.cast::<Grip>();
            grip.change(&mut (*touch).friction, &mut (*touch).soft_cfm);
        }
    }
}

// ---- the shell of somebody who was alive ----

/// `Deactivate`
pub(crate) unsafe fn leave_world(s: Shell) {
    (*s.cast::<super::owned::OwnShell>()).leave();
}

/// `RunSimulation`: it is moved from now on.
pub unsafe fn run(s: Shell) {
    xr_rs_ph_shell_run(sh(s), true);
}

/// `SetCallbacks`: the bones ask the parts where they are.
pub unsafe fn tell_bones(s: Shell) {
    super::bones::xr_rs_ph_shell_tell_bones(sh(s));
}

/// `SetDeadBody`
pub unsafe fn be_dead(s: Shell) {
    (*object(s)).set(object_flag::DEAD, true);
}

/// `SetRagDoll`
pub unsafe fn be_ragdoll(s: Shell) {
    (*object(s)).add_class(class::RAGDOLL);
}

/// `SetAnimated`
pub unsafe fn be_animated(s: Shell) {
    xr_rs_ph_shell_set(sh(s), Setting::Animated, 1.0, 0.0);
}

/// `set_JointResistance`
pub unsafe fn resist(s: Shell, force: f32) {
    xr_rs_ph_shell_set(sh(s), Setting::Resistance, force, 0.0);
}

/// `NearestToPoint`
pub unsafe fn nearest_part(s: Shell, to: &Vec3) -> Part {
    xr_rs_ph_shell_nearest(sh(s), to, None, null_mut())
}

/// `GetGlobalTransformDynamic` of a part
pub unsafe fn part_place(p: Part) -> Matrix {
    let mut place = Matrix::IDENTITY;
    xr_rs_ph_part_pose(pt(p), &mut place);
    place
}

/// All joints of a shell, `get_JointByStoreOrder`
pub unsafe fn joints(s: Shell) -> Vec<Joint> {
    sh(s).joints.iter().map(|&joint| (*joint).face).collect()
}

/// `SetTransform` of a part, and nobody knows how it got there
pub unsafe fn put_part(p: Part, to: &Matrix) {
    xr_rs_ph_part_set_pose(pt(p), to, history::NOWHERE);
}

/// `get_xform` of a solid
pub unsafe fn solid_place(solid: Solid) -> Matrix {
    let mut place = Matrix::IDENTITY;
    xr_rs_ph_geom_pose(&*solid, &mut place);
    place
}

/// For what asks whoever has shapes in the world
pub(crate) unsafe fn inner(s: Shell) -> *mut shells::Shell {
    sh(s)
}

/// Whose the part is, an `IPhysicsShellHolder`
pub unsafe fn part_holder(p: Part) -> *mut c_void {
    (*pt(p).shapes).holder
}

/// `SplitterHolderActivate`, `SplitterHolderDeactivate`: whether nothing breaks off it. Of none: nothing
pub unsafe fn hang_together(s: Option<Shell>, on: bool) {
    if let Some(s) = s {
        xr_rs_ph_shell_places_wake(sh(s), on);
    }
}

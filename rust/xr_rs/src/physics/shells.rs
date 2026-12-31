//! `CPHShell` of `PHShell.cpp`: an object made of parts and joints.
//!
//! * the lists of its parts and joints, its space, and its pose from that of its first part
//! * mass, speeds and pushes of all parts together
//! * its step
//!
//! How it breaks apart is in `splitting.rs`. C++ still has what the game holds pointers to: the `CPHShell`, `CPHElement` and
//! `CPHJoint`, which hold a [`Shell`], [`Part`] and [`GameJoint`]. What Rust asks them is in [`ShellGame`].

#![allow(clippy::missing_safety_doc)] // All of it works on objects of C++ that point to each other.

use super::breaking::{Mass, NONE};
use super::bones::{know_where_parts_are, xr_rs_ph_shell_forget_bones};
use super::building::Bone;
use super::contacts::xr_rs_ph_slow_down;
use super::fractures::Places;
use super::geometry::*;
use super::joints::{xr_rs_ph_joint_motor, GameJoint};
use super::holders::holders;
use super::islands::Island;
use super::kinds::{moves, Kind};
use super::objects::{become_recent, flag as object_flag, no_longer_recent, sleep, thaw, wake, Object};
use super::ode::bodies::dBodyIsEnabled;
use super::ode::mass;
use super::ode::objects::Body;
use super::ode::shapes::{dSimpleSpaceCreate, dSpaceDestroy, dSpaceSetCleanup};
use super::ode::spaces::Space;
use super::ode::step::vector;
use super::parts::{flag as part_flag, *};
use super::rest::RestLimits;
use super::shapes::{Callback, LevelCallback};
use super::rules::{Blast, Push};
use super::world::{world, xr_rs_ph_world_freeze, xr_rs_ph_world_touch};
use crate::collide_form::BoneShape;
use crate::graphics::skeleton::body::Bones;
use crate::math::random::Shared;
use crate::math::{Matrix, Vec3};
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr::{addr_of_mut, null, null_mut};

/// `XrRsPhShellGame`: what the game knows. As with `Game`, exceptions of scripts may come out of it.
#[repr(C)]
pub struct ShellGame {
    /// Those of its model, or null
    pub(super) bones: unsafe extern "C-unwind" fn(shell: *mut c_void) -> *const Bones,
    /// Where the animation has a bone. Nothing happens if it is not below the root.
    pub(super) animated: unsafe extern "C-unwind" fn(shell: *mut c_void, id: u16, out: *mut Matrix),
    /// `CalculateBones` of its model
    pub(super) pose_model: unsafe extern "C-unwind" fn(shell: *mut c_void),
    pub(super) new_shell: unsafe extern "C-unwind" fn() -> *mut Shell,
    pub(super) new_part: unsafe extern "C-unwind" fn(bone: u16) -> *mut Part,
    pub(super) new_joint: unsafe extern "C-unwind" fn(kind: i32, first: *mut c_void, second: *mut c_void) -> *mut GameJoint,
    pub(super) free_joint: unsafe extern "C-unwind" fn(joint: *mut c_void),
    pub(super) bone_data: unsafe extern "C-unwind" fn(shell: *mut c_void, id: u16, out: *mut Bone),
    /// `offset`: null if it is that of the part
    pub(super) add_shape: unsafe extern "C-unwind" fn(part: *mut c_void, shape: *const BoneShape, offset: *const Matrix),
    /// Where a `CPHElement` has its [`Part`]
    pub(super) part_at: usize,
    /// Where a `CPhysicsShell` has its [`Shell`], and a `CPhysicsJoint` its [`GameJoint`]
    pub(super) shell_at: usize,
    pub(super) joint_at: usize,
}

/// Bits of [`Shell::flags`]
pub(super) mod flag {
    pub const ACTIVE: u8 = 1 << 0;
    /// Its bones have not told it its place yet.
    pub const ACTIVATING: u8 = 1 << 1;
}

/// `XrRsPhShell`: what a `CPHShell` has. C++ reads all before the lists.
#[repr(C)]
pub struct Shell {
    /// `CPHShell`
    pub(super) face: *mut c_void,
    pub(super) game: *const ShellGame,
    pub(super) object: *mut Object,
    /// `mXFORM`
    pub(super) pose: *mut Matrix,
    pub(super) space: *mut Space,
    pub(super) object_in_root: Matrix,
    pub(super) scale: Vec3,
    pub(super) flags: u8,
    /// `m_active_count`: above 0 if the game has yet to hear that it moves, below 0 if that it has come to rest
    news: i16,
    /// Where it can break. Null if it cannot
    pub(super) places: *mut Places,
    pub(super) parts: Vec<*mut Part>,
    pub(super) joints: Vec<*mut GameJoint>,
    /// `CPHMoveStorage`: shapes that may be faster than they are big, so the way of each in a step is looked at too
    pub(super) traced: Vec<*mut GameShape>,
}

impl Shell {
    pub(super) fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    pub(super) unsafe fn each(&self, act: impl FnMut(&mut Part)) {
        let mut act = act;
        // By number: a callback may ask the object something.
        for i in 0..self.parts.len() {
            let part: *mut Part = self.parts[i];
            act(&mut *part);
        }
    }

    /// `EnableObject`: the places where it can break wake too.
    pub(super) unsafe fn wake(&self) {
        assert!(!self.space.is_null(), "trying to activate destroyed or not created object!");
        wake(self.object);
        xr_rs_ph_shell_places_wake(self, true);
    }

    /// `DisableObject`
    pub(super) unsafe fn sleep(&self) {
        if (*self.object).only_level {
            return sleep(self.object);
        }
        let holder = self.holder();
        if !holder.is_null() {
            (holders().falls_asleep)(holder);
        }
        sleep(self.object);
        xr_rs_ph_shell_places_wake(self, false);
    }

    /// `vis_update_activate`, `vis_update_deactivate`: the game hears of the second one when it asks where the object is drawn.
    pub(super) unsafe fn moves(s: *mut Shell, is: bool) {
        if !is {
            (*s).news = (*s).news.wrapping_sub(1);
            return;
        }
        (*s).news = (*s).news.wrapping_add(1);
        let holder = (*s).holder();
        if !holder.is_null() && (*s).news > 0 {
            (*s).news = 0;
            (holders().moves)(holder, true);
        }
    }

    /// `spatial_register`
    pub(super) unsafe fn enter(&self) {
        ((*(*world()).game).enter)((*self.object).game, true);
    }

    /// `spatial_move`
    pub(super) unsafe fn moved(&self) {
        ((*(*world()).game).shift)((*self.object).game);
    }

    /// `getMass`
    unsafe fn mass(&self) -> f32 {
        self.parts.iter().fold(0.0, |sum, &part| sum + (*part).mass.mass)
    }

    /// `getVolume`
    unsafe fn volume(&self) -> f32 {
        self.parts.iter().fold(0.0, |sum, &part| {
            xr_rs_ph_geoms_find_volume(&mut *(*part).shapes);
            sum + (*(*part).shapes).volume
        })
    }

    /// `GetGlobalTransformDynamic`: all parts get to know where they are.
    pub(super) unsafe fn now(&self) -> Matrix {
        self.each(|part| *part.pose = part.pose_now());
        self.follow_root()
    }

    unsafe fn follow_root(&self) -> Matrix {
        let pose = (*(*self.parts[0]).pose).mul_43(&self.object_in_root);
        *self.pose = pose;
        pose
    }

    /// `Disable`
    unsafe fn lie_down(&self) {
        self.sleep();
        self.each(|part| xr_rs_ph_part_sleep(part));
        self.forget_near();
    }

    #[allow(clippy::mut_from_ref)] // It is not in here.
    pub(super) unsafe fn island(&self) -> *mut Island {
        addr_of_mut!((*self.object).island)
    }

    /// `BoneIdToRootGeom`: the number that the shape of a bone has in its part. Only if the object can break
    pub(super) unsafe fn shape_of(&self, bone: u16) -> u16 {
        self.places.as_ref().map_or(NONE, |places| places.shape(bone))
    }

    pub(super) unsafe fn add_part(&mut self, part: *mut Part) {
        (*part).belong_to(self);
        self.parts.push(part);
    }

    pub(super) unsafe fn add_joint(&mut self, joint: *mut GameJoint) {
        self.joints.push(joint);
        (*joint).belong_to(self);
    }

    pub(super) unsafe fn delete_joint(&mut self, i: usize) {
        let joint = self.joints[i];
        (*joint).end();
        ((*self.game).free_joint)((*joint).face);
        self.joints.remove(i);
    }

    pub(super) unsafe fn places(&mut self) -> &mut Places {
        if self.places.is_null() {
            self.places = Places::new(self);
        }
        &mut *self.places
    }

    /// `ClearBreakInfo`, for the places
    pub(super) unsafe fn drop_places(&mut self) {
        if !self.places.is_null() {
            (*self.places).sleep();
            drop(Box::from_raw(self.places));
            self.places = null_mut();
        }
    }

    /// `PresetActive`: it needs a space.
    pub(super) unsafe fn make_space(&mut self) {
        if self.space.is_null() {
            self.space = dSimpleSpaceCreate(null_mut()).cast();
            dSpaceSetCleanup(self.space, 0);
        }
    }
}

/// `CPHShell::Shares`, `setMass`: what each part gets of a whole: of a mass by its volume, of a force by its mass
fn share(parts: &mut [f32], whole: f32, divide_first: bool) {
    let sum = parts.iter().fold(0.0, |sum, part| sum + part);
    for part in parts {
        *part = if divide_first { whole / sum * *part } else { *part / sum * whole };
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_shell.h -----------------------------------------------

const _: () = assert!(size_of::<Shell>() == 200 && offset_of!(Shell, object_in_root) == 40 && offset_of!(Shell, places) == 120);
const _: () = assert!(size_of::<ShellGame>() == 96);

pub(crate) unsafe fn xr_rs_ph_shell_init(s: *mut Shell, face: *mut c_void, game: *const ShellGame, object: *mut Object, pose: *mut Matrix) {
    know_where_parts_are((*game).part_at);
    super::hands::know_where_they_are((*game).shell_at, (*game).joint_at);
    s.write(Shell {
        face,
        game,
        object,
        pose,
        space: null_mut(),
        object_in_root: Matrix::IDENTITY,
        scale: Vec3::new(1.0, 1.0, 1.0),
        flags: 0,
        news: 0,
        places: null_mut(),
        parts: Vec::new(),
        joints: Vec::new(),
        traced: Vec::new(),
    });
    Object::become_kind(object, Kind::Shell, s.cast());
}

/// The parts and joints themselves C++ deletes.
pub(crate) unsafe fn xr_rs_ph_shell_drop(s: *mut Shell) {
    (*s).drop_places();
    s.drop_in_place();
}

/// `add_Element`
pub(crate) unsafe fn xr_rs_ph_shell_add_part(s: *mut Shell, part: *mut Part) {
    (*s).add_part(part);
}

/// `add_Joint`
pub(crate) unsafe fn xr_rs_ph_shell_add_joint(s: *mut Shell, joint: *mut GameJoint) {
    (*s).add_joint(joint);
}

pub(crate) unsafe fn xr_rs_ph_shell_mass(s: &Shell) -> f32 {
    s.mass()
}

pub(crate) unsafe fn xr_rs_ph_shell_volume(s: &Shell) -> f32 {
    s.volume()
}

/// `setMass`, or `setMass1` if all parts get the same
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_set_mass(s: &Shell, mass: f32, evenly: bool) {
    let mut shares: Vec<f32> = Vec::with_capacity(s.parts.len());
    s.each(|part| {
        if !evenly {
            xr_rs_ph_geoms_find_volume(&mut *part.shapes);
        }
        shares.push((*part.shapes).volume);
    });
    if evenly {
        shares.fill(mass / s.parts.len() as f32);
    } else {
        share(&mut shares, mass, false);
    }
    for (&part, &mass) in s.parts.iter().zip(&shares) {
        xr_rs_ph_part_weigh(&mut *part, mass, false, null());
    }
}

/// `SmoothElementsInertia`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_smooth_masses(s: &Shell, k: f32) {
    let mut average = NO_MASS;
    s.each(|part| mass::add(&mut average, &part.mass));
    mass::scale(&mut average, k / s.parts.len() as f32);
    s.each(|part| mass::smooth(&mut part.mass, &average, k)); // the center of mass stays
}

/// `setEquelInertiaForEls`, `addEquelInertiaToEls`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_set_masses(s: &Shell, m: &Mass, adds: bool) {
    s.each(|part| xr_rs_ph_part_set_mass(part, m, adds));
}

/// `applyForce`, `applyTorque`, `applyRelForce`, `applyRelTorque`: shared by mass
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_push(s: &Shell, what: i32, dir: &Vec3, size: f32) {
    if !s.is(flag::ACTIVE) {
        return;
    }
    let mut shares: Vec<f32> = s.parts.iter().map(|&part| (*part).mass.mass).collect();
    share(&mut shares, size, true);
    for (i, &size) in shares.iter().enumerate() {
        (*s.parts[i]).push(what, dir.mul(size));
    }
    s.wake();
}

/// The same with a vector that has the size
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_push_by(s: &Shell, what: i32, x: f32, y: f32, z: f32) {
    if let Some(push) = Push::of(Vec3::new(x, y, z)) {
        xr_rs_ph_shell_push(s, what, &push.dir, push.size);
    }
}

/// `XrRsPhSetting`: what all parts get
#[repr(i32)]
pub enum Setting {
    /// `set_DynamicLimits`: speed and turn
    Limits,
    /// `set_DynamicScales`
    Scales,
    /// `SetAirResistance`
    Air,
    /// `set_ApplyByGravity`
    Gravity,
    /// `SetAnimated`
    Animated,
    /// `setDensity`
    Density,
    /// `set_JointResistance`, which is for the joints
    Resistance,
}

/// `a` and `b`: as [`Setting`] says. Of a switch, 0 is off.
pub(crate) unsafe fn xr_rs_ph_shell_set(s: &Shell, what: Setting, a: f32, b: f32) {
    if let Setting::Resistance = what {
        for &joint in &s.joints {
            xr_rs_ph_joint_motor(&mut *joint, false, a, -1);
            xr_rs_ph_joint_motor(&mut *joint, true, 0.0, -1);
        }
        return;
    }
    s.each(|part| match what {
        Setting::Limits => part.limit_speed(a, b),
        Setting::Scales => part.scale_speed_by(a, b),
        Setting::Air => part.hold_in_air(a, b),
        Setting::Gravity => part.fall(a != 0.0),
        Setting::Animated => part.set_flag(part_flag::ANIMATED, a != 0.0),
        Setting::Density => xr_rs_ph_part_weigh(part, a, true, null()),
        Setting::Resistance => {}
    });
}

/// `set_DisableParams`
pub(crate) unsafe fn xr_rs_ph_shell_limit_rest(s: &Shell, limits: &RestLimits) {
    s.each(|part| xr_rs_ph_part_limit_rest(part, limits));
}

/// `SetMaterial`
pub(crate) unsafe fn xr_rs_ph_shell_set_material(s: &Shell, material: u16) {
    s.each(|part| xr_rs_ph_geoms_set_material(&mut *part.shapes, material));
}

/// `set_PhysicsRefObject`
pub(crate) unsafe fn xr_rs_ph_shell_belong_to(s: &Shell, holder: *mut c_void) {
    if s.parts.first().is_some_and(|&root| (*(*root).shapes).holder != holder) {
        s.each(|part| xr_rs_ph_geoms_set_ref_object(&mut *part.shapes, holder));
    }
}

/// `set_CallbackData`
pub(crate) unsafe fn xr_rs_ph_shell_set_callback_data(s: &Shell, data: *mut c_void) {
    s.each(|part| xr_rs_ph_geoms_set_callback_data(&*part.shapes, data));
}

/// `set_ContactCallback`
pub(crate) unsafe fn xr_rs_ph_shell_set_contact(s: &Shell, callback: Option<LevelCallback>) {
    s.each(|part| xr_rs_ph_geoms_set_contact(&mut *part.shapes, callback));
}

/// `set_ObjectContactCallback`, `add_ObjectContactCallback`, `remove_ObjectContactCallback`: `how` is 0, 1 or -1.
pub(crate) unsafe fn xr_rs_ph_shell_object_contact(s: &Shell, how: i32, callback: Option<Callback>) {
    s.each(|part| {
        let shapes = &mut *part.shapes;
        match how {
            0 => xr_rs_ph_geoms_set_object_contact(shapes, callback),
            1 => xr_rs_ph_geoms_add_object_contact(shapes, callback),
            _ => xr_rs_ph_geoms_remove_object_contact(shapes, callback),
        }
    });
}

/// `get_Joint`: the `CPHJoint` of a bone, or null
pub(crate) unsafe fn xr_rs_ph_shell_joint_of_bone(s: &Shell, id: u16) -> *mut c_void {
    s.joints.iter().find(|&&joint| (*joint).bone == id).map_or(null_mut(), |&joint| (*joint).face)
}

/// `get_GeomByID`: the `CODEGeom` of a bone, or null
pub(crate) unsafe fn xr_rs_ph_shell_shape_of_bone(s: &Shell, id: u16) -> *mut c_void {
    let shapes = s.parts.iter().map(|&part| xr_rs_ph_geoms_of_bone(&*(*part).shapes, id));
    shapes.into_iter().find(|shape| !shape.is_null()).unwrap_or(null_mut())
}

/// `setForce`, `setTorque`: the same for all parts
pub(crate) unsafe fn xr_rs_ph_shell_push_each(s: &Shell, what: i32, v: &Vec3) {
    s.each(|part| part.push(what, *v));
}

/// `applyGravityAccel`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_pull(s: &Shell, accel: &Vec3) {
    if s.is(flag::ACTIVE) {
        let accel = accel.mul(s.parts.len() as f32);
        s.each(|part| xr_rs_ph_part_pull(part, &accel));
        s.wake();
    }
}

/// `applyImpulse`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_hit(s: &Shell, dir: &Vec3, size: f32) {
    if s.is(flag::ACTIVE) {
        xr_rs_ph_part_hit(&*s.parts[0], dir, size);
        s.wake();
    }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_set_speed(s: &Shell, is_turn: bool, v: &Vec3) {
    s.each(|part| xr_rs_ph_part_set_speed(part, is_turn, v));
}

/// `Enable`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_enable(s: &Shell) {
    if s.is(flag::ACTIVE) {
        s.each(|part| xr_rs_ph_part_enable(part));
        s.wake();
    }
}

/// `Disable`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_disable(s: &Shell) {
    s.lie_down();
}

impl Shell {
    /// `ClearCashedTries`
    pub(super) unsafe fn forget_near(&self) {
        self.each(|part| xr_rs_ph_geoms_forget_near(&*part.shapes));
    }

    /// `FreezeContent`, `UnFreezeContent`
    pub(super) unsafe fn freeze(&self, is: bool) {
        self.each(|part| xr_rs_ph_part_freeze(part, is));
    }

    pub(super) unsafe fn cut_speed(&self, max_speed: f32, max_turn: f32) {
        self.each(|part| xr_rs_ph_part_cut_speed(part, max_speed, max_turn));
    }

    /// `PhTune`
    pub(super) unsafe fn tune(&self) {
        self.each(|part| {
            if part.is_active() {
                xr_rs_ph_slow_down(part.body);
            }
        });
    }

    /// `PhDataUpdate`
    pub(super) unsafe fn after_step(&self) {
        let mut sleeps = true;
        self.each(|part| {
            xr_rs_ph_part_step(part);
            if !part.body.is_null() && dBodyIsEnabled(part.body) != 0 {
                sleeps = false;
            }
        });
        if sleeps {
            self.sleep();
            become_recent(self.object);
        }
        let root: *const Body = (*self.parts[0]).body;
        if (*root).pos[1] < *(*(*world()).settings).floor {
            self.lie_down();
        }
    }
}

/// `Update`: the poses that are drawn
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_frame(s: &mut Shell) {
    if s.is(flag::ACTIVE) {
        s.flags &= !flag::ACTIVATING;
        s.each(|part| {
            xr_rs_ph_part_frame(part, part.pose);
        });
        *s.pose = *(*s.parts[0]).pose;
    }
}

/// `InterpolateGlobalTransform`: where it is drawn
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_shown(s: *mut Shell, out: *mut Matrix) {
    (*s).each(|part| xr_rs_ph_part_shown(part, part.pose));
    *out = (*s).follow_root();
    let holder = (*s).holder();
    if !holder.is_null() && (*s).news < 0 {
        (holders().moves)(holder, false);
        (*s).news = 0;
    }
}

/// `GetGlobalTransformDynamic`: where it is
pub(crate) unsafe fn xr_rs_ph_shell_now(s: &Shell, out: *mut Matrix) {
    *out = s.now();
}

/// `SetTransform`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_place(s: &Shell, pose: &Matrix, history: i32) {
    *s.pose = *pose;
    s.each(|part| xr_rs_ph_part_set_pose(part, pose, history));
    s.moved();
}

/// `TransformPosition`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_move(s: &Shell, way: &Matrix, history: i32) {
    s.each(|part| xr_rs_ph_part_shift(part, way, history));
}

/// `SetGlTransformDynamic`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_move_to(s: &Shell, pose: &Matrix) {
    let way = pose.mul(&s.now().invert());
    xr_rs_ph_shell_move(s, &way, history::WHERE_IT_IS);
}

/// `SetScale`. For an object without a model it does nothing: C++ does not ask then.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_scale(s: &mut Shell, scale: &Vec3) {
    let before = s.scale;
    if before.x == scale.x && before.y == scale.y && before.z == scale.z {
        return;
    }
    s.scale = *scale;
    s.each(|part| xr_rs_ph_part_scale(part, &before, scale));
}

/// `get_Extensions`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_reach(s: &Shell, axis: &Vec3, center: f32, low: &mut f32, high: &mut f32) {
    (*low, *high) = (f32::INFINITY, f32::NEG_INFINITY);
    s.each(|part| {
        let (mut l, mut h) = (0.0, 0.0);
        xr_rs_ph_geoms_reach(&*part.shapes, axis, center, &mut l, &mut h);
        if *low > l {
            *low = l;
        }
        if *high < h {
            *high = h;
        }
    });
}

/// `NearestToPoint`: the `CPHElement`, or null. `may`: which parts count, null for all
pub(crate) unsafe fn xr_rs_ph_shell_nearest(
    s: &Shell,
    point: &Vec3,
    may: Option<unsafe extern "C-unwind" fn(*mut c_void, *mut c_void) -> bool>,
    asked: *mut c_void,
) -> *mut c_void {
    let (mut nearest, mut least) = (null_mut(), f32::INFINITY);
    s.each(|part| {
        if may.is_some_and(|may| !may(asked, part.face)) {
            return;
        }
        let place = if part.is_active() { vector(&(*part.body).pos) } else { Vec3::ZERO };
        let distance = place.sub(*point).magnitude();
        if distance < least {
            (nearest, least) = (part.face, distance);
        }
    });
    nearest
}

// ---- into the world and out of it ----

impl Shell {
    /// `vis_update_deactivate`: from now on it is drawn where it was seen last.
    pub(super) unsafe fn start_showing(&self) {
        if !(*self.object).is_awake() {
            moves(self.object, false);
        }
    }

    /// `activate`
    unsafe fn begin(&mut self, sleeps: bool) {
        self.make_space();
        self.start_showing();
        if !sleeps {
            self.wake();
        }
    }

    unsafe fn start_joints(&self) {
        for &joint in &self.joints {
            (*joint).make();
            (*joint).run();
        }
    }

    /// Its parts start where they are in the object.
    unsafe fn start_parts(&self, sleeps: bool) {
        self.each(|part| part.start(&(*self.pose).mul_43(&*part.pose), Vec3::ZERO, Vec3::ZERO, sleeps));
        self.start_joints();
    }
}

/// `Activate` with a pose and speeds: all parts start there.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_start(s: &mut Shell, pose: &Matrix, speed: &Vec3, turn: &Vec3, sleeps: bool) {
    if s.is(flag::ACTIVE) {
        return;
    }
    s.begin(sleeps);
    *s.pose = *pose;
    s.each(|part| part.start(pose, *speed, *turn, false));
    s.start_joints();
    s.tell_bones();
    s.enter();
    s.flags |= flag::ACTIVE | flag::ACTIVATING;
}

/// `Activate` with two poses: it starts at the first one, on its way to the second one.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_start_moving(s: &mut Shell, from: &Matrix, to: &Matrix, sleeps: bool) {
    if s.is(flag::ACTIVE) {
        return;
    }
    s.begin(sleeps);
    *s.pose = *from;
    s.start_parts(sleeps);
    let now = s.now();
    *s.pose = *from;
    xr_rs_ph_shell_move(s, &from.mul_43(&now.invert()), history::NOWHERE);
    s.tell_bones();
    s.flags |= flag::ACTIVE | flag::ACTIVATING;
    s.enter();
    xr_rs_ph_shell_set_speed(s, false, &to.c.sub(from.c));
}

/// `Activate`: where it is
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_start_here(s: &mut Shell, sleeps: bool, tells_bones: bool) {
    if s.is(flag::ACTIVE) {
        return;
    }
    s.begin(sleeps);
    s.start_parts(sleeps);
    if tells_bones {
        s.tell_bones();
    }
    s.enter();
    s.flags |= flag::ACTIVE | flag::ACTIVATING;
}

/// `Build`: it has bodies, but is not in the world before [`xr_rs_ph_shell_run`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_prepare(s: &mut Shell, sleeps: bool) {
    if s.is(flag::ACTIVE) {
        return;
    }
    s.make_space();
    s.flags |= flag::ACTIVE | flag::ACTIVATING;
    s.each(|part| part.prepare(sleeps));
    s.joints.iter().for_each(|&joint| (*joint).make());
}

/// `RunSimulation`. `places`: the parts go where they are in the object.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_run(s: &mut Shell, places: bool) {
    s.start_showing();
    s.wake();
    dSpaceSetCleanup(s.space, 0);
    if places {
        s.each(|part| {
            xr_rs_ph_part_enter(part);
            xr_rs_ph_part_set_pose(part, &(*s.pose).mul(&*part.pose), history::NOWHERE);
        });
    }
    s.joints.iter().for_each(|&joint| (*joint).run());
    s.enter();
}

/// `Deactivate`, once the world and the animation have forgotten it
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_leave(s: &mut Shell) {
    if !s.is(flag::ACTIVE) {
        return;
    }
    let (w, object) = (world(), s.object);
    assert!(!(*w).is_processing, "can not deactivate physics shell during physics processing!!!");
    assert!(!(*w).is_frozen, "can not deactivate physics shell when ph world is freezed!!!");
    assert!(!(*object).is(object_flag::FROZEN), "can not deactivate freezed !!!");
    s.leave_bones();
    if !s.is(flag::ACTIVATING) {
        // All that lies on it wakes up.
        moves(object, false);
        wake(object);
        xr_rs_ph_world_freeze(w, true);
        thaw(object);
        xr_rs_ph_world_touch(w);
        xr_rs_ph_world_freeze(w, false);
    }
    ((*(*w).game).enter)((*object).game, false);
    moves(object, true);
    s.sleep();
    no_longer_recent(object);

    xr_rs_ph_shell_forget_bones(s);
    s.each(|part| xr_rs_ph_part_destroy(part));
    s.joints.iter().for_each(|&joint| (*joint).end());
    if !s.space.is_null() {
        dSpaceDestroy(s.space);
        s.space = null_mut();
    }
    s.flags &= !(flag::ACTIVE | flag::ACTIVATING);
    s.traced.clear();
    (*object).set(object_flag::FAST, false);
}

// ---- shapes that are faster than they are big ----

/// `SetAllGeomTraced`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_trace_shapes(s: &mut Shell) {
    for &part in &s.parts {
        let shapes = &*(*part).shapes;
        for i in 0..shapes.count() {
            let shape = shapes.at(i);
            (*shape).belong_to((*s.object).game);
            s.traced.push(shape);
        }
    }
    if xr_rs_ph_shell_traces(s) {
        (*s.object).set(object_flag::FAST, true);
    }
}

/// `HasTracedGeoms`
pub(crate) fn xr_rs_ph_shell_traces(s: &Shell) -> bool {
    !s.traced.is_empty()
}

/// `ExplosionHit`: each shape gets pushed somewhere else. `random` may be `::Random` itself, which other threads draw from too.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_shell_explode(s: &Shell, at: &Vec3, dir: &Vec3, size: f32, random: &Shared) {
    if !s.is(flag::ACTIVE) {
        return;
    }
    s.wake();
    s.each(|part| {
        let count = (*part.shapes).count();
        for i in 0..count {
            let blast = Blast { at: *at, dir: *dir, size: size / (s.parts.len() as f32).sqrt().sqrt() / count as f32, radius: xr_rs_ph_geoms_radius(&*part.shapes) };
            let (place, way) = blast.draw(random);
            let bone = (*part.shapes).bone(i);
            xr_rs_ph_part_trace(part, &place, &way, blast.size, bone);
        }
    });
}

// ---- where it can break ----

/// `EnableObject`, `SplitterHolderActivate`: the places wake too.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_places_wake(s: &Shell, is: bool) {
    if let Some(places) = s.places.as_mut() {
        if is {
            places.wake();
        } else {
            places.sleep();
        }
    }
}

/// `BlockBreaking`, `UnblockBreaking`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_block_breaking(s: &Shell, is: bool) {
    if let Some(places) = s.places.as_mut() {
        places.is_blocked = is;
        if is {
            places.sleep();
        } else if (*s.object).is_awake() {
            places.wake();
        }
    }
}

/// `isBreakable`, `IsBreakingBlocked`, `isFractured`: one bit for each
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_shell_breaking(s: &Shell) -> u32 {
    s.places.as_ref().map_or(0, |p| u32::from(!p.is_blocked) | u32::from(p.is_blocked) << 1 | u32::from(p.has_breaks) << 2)
}


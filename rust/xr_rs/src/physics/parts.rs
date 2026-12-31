//! `CPHElement` of `PHElement.cpp`: a part of an object, which a body of ODE moves.
//!
//! * pushes and speeds that others give it, within its limits
//! * its pose: that of its bone, while ODE has the place of the mass center
//! * its step: damping, speed limits, the resistance of the air
//! * its mass, also when the shape of one more bone is added
//!
//! * its body, which it gets when its object goes into the world
//!
//! Coming to rest and what is drawn between two steps are in `rest.rs`, its shapes in `geometry.rs`, its object in `shells.rs`. The
//! C++ keeps what a part tells its bone.

use super::bodies::cut_force;
use super::bones::Pose;
use super::breaking::{Impact, Mass, Matrix3, NONE};
use super::contacts::forget_body;
use super::elements::{air, from_mass_center, scale_speed, Air};
use super::fractures::PartFractures;
use super::geometry::*;
use super::islands::{add_body, remove_body};
use super::movement::{limit, put_in_range, speed_to_reach};
use super::ode::bodies::{dBodyDisable, dBodyEnable, dBodySetGravityMode, dBodySetPosition, dBodySetQuaternion, At};
use super::ode::making::{dBodyCreate, dBodyDestroy};
use super::ode::mass;
use super::ode::objects::{Body, DISABLED, NO_GRAVITY};
use super::ode::rotation::quaternion_from_matrix;
use super::ode::shapes::dSpaceAdd;
use super::ode::spaces::body_moved;
use super::ode::step::{array, step_body, vector};
use super::rest::{Between, Rest, RestLimits};
use super::shells::Shell;
use super::world::World;
use crate::collide_form::{kind, BoneShape};
use crate::entities::fields::NetState;
use crate::math::scalar::{is_valid, is_zero};
use crate::math::{Matrix, Matrix33, Quat, Vec3, EPS_S};
use std::ffi::c_void;
use std::mem::offset_of;
use std::ptr::{null, null_mut};

/// Bits of [`Part::flags`]
pub(super) mod flag {
    /// It has a body that is in the world.
    pub const ACTIVE: u8 = 1 << 0;
    /// Its bone has not told it its place yet.
    pub const ACTIVATING: u8 = 1 << 1;
    /// What is drawn is not up to date.
    pub const UPDATE: u8 = 1 << 2;
    pub const WAS_ENABLED: u8 = 1 << 3;
    pub const ENABLED_ON_STEP: u8 = 1 << 4;
    pub const FIXED: u8 = 1 << 5;
    pub const ANIMATED: u8 = 1 << 6;
    /// It is not the first part of its object. `m_parent_element`
    pub const HAS_PARENT: u8 = 1 << 7;
}

/// `XrRsPhPart`: what a `CPHElement` has. C++ reads some of it.
#[repr(C)]
pub struct Part {
    /// `CPHElement`
    pub(super) face: *mut c_void,
    pub(super) body: *mut Body,
    /// They also have the mass center, relative to the bone, and the volume.
    pub(super) shapes: *mut PartShapes,
    pub(super) mass: Mass,
    /// `m_l_limit`, `m_w_limit`
    max_speed: f32,
    max_turn: f32,
    /// `m_l_scale`, `m_w_scale`: its speeds are divided by them at each step.
    speed_scale: f32,
    turn_scale: f32,
    /// `k_l`, `k_w`: how much the air holds it
    air_speed: f32,
    air_turn: f32,
    /// See [`flag`].
    pub(super) flags: u8,
    between: Between,
    rest: Rest,
    /// `mXFORM`
    pub(super) pose: *mut Matrix,
    pub(super) shell: *mut Shell,
    /// Null if it cannot break. See [`PartFractures`].
    pub(super) fractures: *mut PartFractures,
    /// `m_SelfID`: the bone of the model whose place it has
    bone: *const u16,
}

/// `motion_history_state`: where the shapes of a part were before, when it is put somewhere
pub(super) mod history {
    pub const WHERE_IT_IS: i32 = 0;
    pub const NOWHERE: i32 = 1;
    pub const AS_IT_WAS: i32 = 2;
}

/// `FMXtoDMX`, `FMX33toDMX`: ODE's matrices have the axes in their columns.
pub(super) fn ode_matrix(i: Vec3, j: Vec3, k: Vec3) -> Matrix3 {
    [i.x, j.x, k.x, 0.0, i.y, j.y, k.y, 0.0, i.z, j.z, k.z, 0.0]
}

pub(super) fn ode_matrix33(m: &Matrix33) -> Matrix3 {
    ode_matrix(m.i, m.j, m.k)
}

/// `DMXPStoFMX`: the pose of a body, with the mass center as its place
fn body_pose(b: &Body) -> Matrix {
    let axis = |i: usize| Vec3::new(b.r[i], b.r[i + 4], b.r[i + 8]);
    Matrix::from_axes(axis(0), axis(1), axis(2), vector(&b.pos))
}

fn set(to: &mut [f32; 4], v: Vec3) {
    to[..3].copy_from_slice(&array(v));
}

/// `default_l_limit`, `default_w_limit`: how fast a part may get in a step
pub(super) const MOST_SPEED: f32 = 150.0;
pub(super) const MOST_TURN: f32 = 9.817477;

impl Part {
    /// `set_DynamicLimits`
    pub(super) fn limit_speed(&mut self, speed: f32, turn: f32) {
        (self.max_speed, self.max_turn) = (speed, turn);
    }

    /// `set_DynamicScales`
    pub(super) fn scale_speed_by(&mut self, speed: f32, turn: f32) {
        (self.speed_scale, self.turn_scale) = (speed, turn);
    }

    /// `SetAirResistance`
    pub(super) fn hold_in_air(&mut self, speed: f32, turn: f32) {
        (self.air_speed, self.air_turn) = (speed, turn);
    }

    /// `set_ApplyByGravity`
    pub(super) unsafe fn fall(&self, on: bool) {
        if self.is_active() && !self.is(flag::FIXED) {
            dBodySetGravityMode(self.body, on.into());
        }
    }

    /// `SplitFromEnd`, for the new part: a body, and what of its shapes it did not have yet. They move by `way`. `mass`: that of its
    /// bones and their mass center, else it has the `density`.
    pub(super) unsafe fn take_over(&mut self, way: &Matrix, mass: Option<(f32, Vec3)>, density: f32) {
        self.body = dBodyCreate(null_mut());
        add_body((*self.shell).island(), self.body);
        dBodyDisable(self.body);
        xr_rs_ph_geoms_shift(&mut *self.shapes, way);
        match mass {
            Some((mass, center)) => xr_rs_ph_part_weigh(self, mass, false, &center),
            None => xr_rs_ph_part_weigh(self, density, true, null()),
        }
        self.body().set_mass(&self.mass);
        xr_rs_ph_geoms_enter(&mut *self.shapes, self.body);
    }

    /// `PresetActive`: into the world. `now`: the pose of its bone
    pub(super) unsafe fn enter_as_drawn(&mut self, now: Matrix) {
        *self.pose = now;
        let shell = &mut *self.shell;
        xr_rs_ph_part_set_pose(self, &(*shell.pose).mul_43(&now), history::NOWHERE);
        if !self.is(flag::HAS_PARENT) {
            shell.object_in_root = now.invert();
        }
        self.between.set_body(self.body);
        self.jump();
        self.flags |= flag::ACTIVE;
        xr_rs_ph_part_enter(self);
    }

    pub(super) fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    pub(super) fn is_active(&self) -> bool {
        self.is(flag::ACTIVE)
    }

    pub(super) fn set_flag(&mut self, flag: u8, on: bool) {
        if on {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
    }

    fn center(&self) -> Vec3 {
        // SAFETY: the game deletes the shapes after the part.
        unsafe { (*self.shapes).mass_center }
    }

    #[allow(clippy::mut_from_ref)] // It is not in here: ODE's lists have it.
    unsafe fn body(&self) -> &mut Body {
        &mut *self.body
    }

    pub(super) unsafe fn is_awake(&self) -> bool {
        self.body().flags & DISABLED == 0
    }

    /// Whether a push can move it. Wakes it then
    unsafe fn wake(&self) -> bool {
        if !self.is(flag::ACTIVE) || self.is(flag::FIXED) {
            return false;
        }
        dBodyEnable(self.body);
        true
    }

    /// `BodyCutForce`: no more than takes it to its largest speed in one step
    unsafe fn cut_force(&self, step: f32) {
        let b = self.body();
        let (force, torque) = cut_force(vector(&b.force), vector(&b.torque), &b.mass, &b.r, &b.inverse_inertia, self.max_speed, self.max_turn, step);
        if let Some(force) = force {
            set(&mut b.force, force);
        }
        if let Some(torque) = torque {
            set(&mut b.torque, torque);
        }
    }

    /// `GetGlobalTransformDynamic`
    pub(super) unsafe fn pose_now(&self) -> Matrix {
        let mut pose = body_pose(self.body());
        pose.c = from_mass_center(&pose, self.center());
        pose
    }

    unsafe fn set_body_pose(&self, axes: &Matrix, center: Vec3) {
        let b = self.body();
        set(&mut b.pos, center);
        b.set_turn(quaternion_from_matrix(&ode_matrix(axes.i, axes.j, axes.k)));
        body_moved(b);
    }

    /// `CutVelocity`: a body that is too fast goes on with its largest speed. What it had more takes it back a step.
    unsafe fn cut_speed(&self, max_speed: f32, max_turn: f32) {
        let b = self.body();
        let (speed, turn) = (vector(&b.speed), vector(&b.turn));
        let (new_speed, new_turn) = (limit(speed, max_speed), limit(turn, max_turn));
        if new_speed.is_none() && new_turn.is_none() {
            return;
        }
        let (new_speed, new_turn) = (new_speed.unwrap_or(speed), new_turn.unwrap_or(turn));
        set(&mut b.speed, new_speed.sub(speed));
        set(&mut b.turn, new_turn.sub(turn));
        step_body(b, World::step_time());
        body_moved(b);
        set(&mut b.speed, new_speed);
        set(&mut b.turn, new_turn);
    }

    /// The start of a step: damping and limits. Returns the size of the speed.
    unsafe fn slow_down(&self) -> f32 {
        let b = self.body();
        let speeds = scale_speed(vector(&b.speed), vector(&b.turn), self.speed_scale, self.turn_scale);
        set(&mut b.speed, speeds.linear);
        set(&mut b.turn, speeds.angular);
        let (mut speed, mut turn) = (speeds.linear_size, speeds.angular_size);
        if speed > self.max_speed {
            self.cut_speed(self.max_speed, self.max_turn);
            speed = vector(&b.speed).magnitude();
            turn = vector(&b.turn).magnitude();
        }
        if turn > self.max_turn {
            self.cut_speed(self.max_speed, self.max_turn);
            speed = vector(&b.speed).magnitude();
        }
        speed
    }

    /// The end of a step: the resistance of the air. `speed`: from before the part was checked for rest
    unsafe fn resist(&self, speed: f32) {
        let b = self.body();
        let (torque, force) = air(&Air {
            linear: vector(&b.speed),
            angular: vector(&b.turn),
            size: speed,
            linear_factor: self.air_speed,
            angular_factor: self.air_turn,
            mass: b.mass.mass,
            step: World::step_time(),
        });
        if let Some(torque) = torque {
            b.add_torque(false, torque);
        }
        if let Some(force) = force {
            b.add_force(false, force, At::Center);
        }
    }

    /// `FillInterpolation`: it is drawn where it is now, and not on a way from somewhere else.
    pub(super) unsafe fn jump(&mut self) {
        self.between.reset_place();
        self.between.reset_turn();
        self.flags |= flag::UPDATE;
    }

    unsafe fn sleep(&mut self) {
        if self.is(flag::ACTIVE) && self.is_awake() {
            self.jump();
            dBodyDisable(self.body);
        }
    }

    /// `SetShell`
    pub(super) unsafe fn belong_to(&mut self, shell: *mut Shell) {
        if !self.body.is_null() && !self.shell.is_null() && self.shell != shell {
            remove_body((*self.shell).island(), self.body);
            add_body((*shell).island(), self.body);
        }
        self.shell = shell;
    }

    /// `m_SelfID`
    pub(crate) unsafe fn bone_id(&self) -> u16 {
        *self.bone
    }

    /// A push of [`push`] but for impulses. It wakes the object too.
    pub(super) unsafe fn push(&self, what: i32, v: Vec3) {
        if self.wake() {
            (*self.shell).wake();
            self.give(what, v, null(), 0.0);
        }
    }

    unsafe fn give(&self, what: i32, v: Vec3, point: *const Vec3, size: f32) {
        if !self.wake() {
            return;
        }
        let step = World::step_time();
        let (b, hit) = (self.body(), v.mul(size / step));
        match what {
            push::SET_FORCE => set(&mut b.force, v),
            push::SET_TORQUE => set(&mut b.torque, v),
            push::HIT => b.add_force(false, hit, At::Point(*point)),
            push::HIT_AT_OWN => b.add_force(false, hit, At::Own(*point)),
            push::TORQUE | push::OWN_TORQUE => b.add_torque(what == push::OWN_TORQUE, v),
            _ => b.add_force(what == push::OWN_FORCE, v, At::Center),
        }
        self.cut_force(step);
    }

    unsafe fn came_from(&self, history: i32) {
        if history != history::AS_IT_WAS {
            xr_rs_ph_geoms_forget_way(&*self.shapes, history == history::NOWHERE);
        }
    }

    /// `add_Mass`: one more bone, with the pose `offset` in this part. Returns what is added to the mass, relative to
    /// the new mass center.
    unsafe fn add_mass(&mut self, shape: &BoneShape, offset: &Matrix, center: Vec3, mass: f32) -> Mass {
        let mut m = shape_mass(shape, center, mass);
        mass::rotate(&mut m, &ode_matrix(offset.i, offset.j, offset.k));
        let (own, own_center) = (&mut self.mass, &mut (*self.shapes).mass_center);
        let center = offset.transform_tiny(center);
        let both = own_center.mul(own.mass).add(center.mul(mass)).mul(1.0 / (mass + own.mass));
        mass::translate(&mut m, center.sub(both));
        mass::translate(own, own_center.sub(both));
        mass::add(own, &m);
        *own_center = both;
        m
    }

    /// The same for the fractures too
    pub(super) unsafe fn add_bone_mass(&mut self, shape: &BoneShape, offset: &Matrix, center: Vec3, mass: f32) -> Mass {
        let more = self.add_mass(shape, offset, center, mass);
        assert!(
            is_valid(more.mass) && more.center[..3].iter().all(|&n| is_valid(n)) && {
                more.inertia.chunks(4).all(|row| row[..3].iter().all(|&n| is_valid(n)))
            },
            "bad bone mass params"
        );
        if let Some(fractures) = self.fractures.as_mut() {
            fractures.add_mass(&more);
        }
        more
    }

    pub(super) unsafe fn fractures(&mut self) -> &mut PartFractures {
        if self.fractures.is_null() {
            self.fractures = Box::into_raw(Box::default());
        }
        &mut *self.fractures
    }

    /// `Activate`: into the world. `pose`: where its bone is
    pub(super) unsafe fn start(&mut self, pose: &Matrix, speed: Vec3, turn: Vec3, sleeps: bool) {
        *self.pose = *pose;
        self.build();
        xr_rs_ph_part_enter(self);
        xr_rs_ph_part_set_pose(self, pose, history::NOWHERE);
        set(&mut self.body().speed, speed);
        set(&mut self.body().turn, turn);
        self.activate(sleeps);
    }

    /// `build(bool)`: with a body, but not in the world yet
    pub(super) unsafe fn prepare(&mut self, sleeps: bool) {
        if self.is_active() {
            return;
        }
        self.build();
        let pose = *self.pose;
        xr_rs_ph_part_set_pose(self, &pose, history::NOWHERE);
        self.activate(sleeps);
    }

    /// `calculate_it_data_use_density`: the mass of its shapes
    unsafe fn weigh(&mut self, density: f32) {
        self.mass = NO_MASS;
        xr_rs_ph_geoms_mass(&*self.shapes, &self.center(), density, &mut self.mass);
    }
}

pub(super) const NO_MASS: Mass = Mass { mass: 0.0, center: [0.0; 4], inertia: [0.0; 12] };

/// The mass of the shape of a bone, relative to the mass center of the bone
fn shape_mass(shape: &BoneShape, center: Vec3, mass: f32) -> Mass {
    let of_mass = |mut m: Mass, turned: Option<Matrix3>, place: Vec3| {
        mass::adjust(&mut m, mass);
        if let Some(turned) = turned {
            mass::rotate(&mut m, &turned);
        }
        mass::translate(&mut m, place.sub(center));
        m
    };
    match shape.kind {
        kind::BOX => {
            let b = &shape.obb;
            of_mass(mass::cuboid(1.0, b.halfsize.mul(2.0)), Some(ode_matrix33(&b.rotate)), b.translate)
        }
        kind::SPHERE => of_mass(mass::sphere(1.0, shape.sphere.r), None, shape.sphere.p),
        kind::CYLINDER => {
            let c = &shape.cylinder;
            let (k, i) = c.direction.orthonormal_basis();
            of_mass(mass::cylinder(1.0, 1, c.radius, c.height), Some(ode_matrix(i, c.direction, k)), c.center)
        }
        // The C++ goes on with a mass that it never set.
        _ => mass::sphere(0.0, 0.0),
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_part.h ------------------------------------------------

const _: () =
    assert!(size_of::<Part>() == 352 && offset_of!(Part, max_speed) == 92 && offset_of!(Part, between) == 120 && offset_of!(Part, pose) == 320);

/// # Safety
/// All functions here need valid pointers. Those of a body need one, and those of a step a world.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_init(
    p: *mut Part,
    face: *mut c_void,
    pose: *mut Matrix,
    bone: *const u16,
    shapes: *mut PartShapes,
    defaults: &[f32; 6],
    limits: &RestLimits,
) {
    let [max_speed, max_turn, speed_scale, turn_scale, air_speed, air_turn] = *defaults;
    p.write(Part {
        face,
        body: null_mut(),
        shapes,
        mass: NO_MASS,
        max_speed,
        max_turn,
        speed_scale,
        turn_scale,
        air_speed,
        air_turn,
        flags: 0,
        between: Between::NEW,
        rest: Rest::new(limits, true),
        pose,
        shell: null_mut(),
        fractures: null_mut(),
        bone,
    });
    ((*shapes).mass_center, (*shapes).volume) = (Vec3::ZERO, 0.0);
}

/// The shapes go on their own.
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
pub(crate) unsafe fn xr_rs_ph_part_drop(p: &mut Part) {
    p.drop_fractures();
}

// ---- a body for it

impl Part {
    /// `build`: makes the body, with its shapes. Without any, nothing moves it.
    unsafe fn build(&mut self) {
        let (body, shapes) = (dBodyCreate(null_mut()), &mut *self.shapes);
        self.body = body;
        dBodyDisable(body);
        if shapes.is_empty() {
            xr_rs_ph_part_fix(self);
        } else {
            (*body).set_mass(&self.mass);
        }
        let c = shapes.mass_center;
        dBodySetPosition(body, c.x, c.y, c.z);
        self.rest.start_place(body);
        xr_rs_ph_geoms_build(shapes);
        xr_rs_ph_geoms_set_body(shapes, body);
    }

    /// Its body is in its place. `sleeps`: until something wakes it
    unsafe fn activate(&mut self, sleeps: bool) {
        self.between.set_body(self.body);
        if sleeps {
            dBodyDisable(self.body);
        }
        self.flags |= flag::ACTIVE | flag::ACTIVATING;
    }
}

/// `RunSimulation`: into the space and the island of its object
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_enter(p: &mut Part) {
    let (space, island) = ((*p.shell).space, (*p.shell).island());
    let own = (*p.shapes).space;
    if !own.is_null() {
        dSpaceAdd(space, own.cast());
    }
    if (*p.body).object.world.is_null() {
        add_body(island, p.body);
    }
    dBodyEnable(p.body);
}

/// `Deactivate`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_destroy(p: &mut Part) {
    let shapes = &mut *p.shapes;
    xr_rs_ph_geoms_destroy(shapes);
    if !p.body.is_null() {
        if !(*p.body).object.world.is_null() {
            remove_body((*p.shell).island(), p.body);
        }
        forget_body(p.body);
        dBodyDestroy(p.body);
        p.body = null_mut();
    }
    xr_rs_ph_geoms_destroy_space(shapes);
    p.flags &= !(flag::ACTIVE | flag::ACTIVATING);
}

/// `Activate`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
pub(crate) unsafe fn xr_rs_ph_part_start(p: &mut Part, pose: &Matrix, speed: &Vec3, turn: &Vec3, sleeps: bool) {
    p.start(pose, *speed, *turn, sleeps);
}

// ---- its place

/// `SetTransform`: puts it where its bone is.
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_part_set_pose(p: &mut Part, pose: &Matrix, history: i32) {
    p.set_body_pose(pose, pose.transform_tiny(p.center()));
    p.rest.start_all(p.body);
    p.flags |= flag::UPDATE;
    (*p.shell).moved();
    p.came_from(history);
}

/// `TransformPosition`: moved by `way`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_part_shift(p: &mut Part, way: &Matrix, history: i32) {
    if !p.is_active() {
        return;
    }
    let pose = way.mul(&body_pose(p.body()));
    p.set_body_pose(&pose, pose.c);
    p.rest.start_all(p.body);
    p.jump();
    p.came_from(history);
    (*p.shell).moved();
}

/// `setQuaternion`, `SetGlobalPositionDynamic`: of its body
///
/// # Safety
/// See [`xr_rs_ph_part_init`]. One of `place` and `turn` can be null.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_part_put(p: &mut Part, place: *const Vec3, turn: *const Quat) {
    if !p.is_active() {
        return;
    }
    if let Some(v) = place.as_ref() {
        dBodySetPosition(p.body, v.x, v.y, v.z);
        p.rest.start_place(p.body);
    }
    if let Some(q) = turn.as_ref() {
        dBodySetQuaternion(p.body, &[-q.w, q.x, q.y, q.z]);
        p.rest.start_turn(p.body);
    }
    p.flags |= flag::UPDATE;
    (*p.shell).moved();
}

/// `GetGlobalTransformDynamic`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
pub(crate) unsafe fn xr_rs_ph_part_pose(p: &Part, out: *mut Matrix) {
    *out = p.pose_now();
}

/// `InterpolateGlobalTransform`: where it is drawn
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_shown(p: &mut Part, out: *mut Matrix) {
    if !p.is(flag::UPDATE) {
        *out = p.pose_now();
        return;
    }
    let mut pose = p.between.turn();
    pose.c = p.between.place();
    pose.c = from_mass_center(&pose, p.center());
    p.flags &= !flag::UPDATE;
    *out = pose;
}

/// `Update`: whether `out` got a new pose
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_frame(p: &mut Part, out: *mut Matrix) -> bool {
    if !p.is(flag::ACTIVE) {
        return false;
    }
    p.flags &= !flag::ACTIVATING;
    if !p.is_awake() && !p.is(flag::UPDATE) {
        return false;
    }
    xr_rs_ph_part_shown(p, out);
    true
}

/// `InterpolateGlobalPosition`: of its mass center
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
pub(crate) unsafe fn xr_rs_ph_part_shown_place(p: &mut Part, out: *mut Vec3) {
    *out = p.between.place();
}

/// `get_State`, for saved games. What it does not know stays as it is: without a body, all but its speeds.
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_state(p: &mut Part, out: &mut NetState) {
    if let Some((v, q)) = p.between.get(0) {
        (out.previous_position, out.previous_quaternion) = (v, [q.x, q.y, q.z, q.w]);
    }
    xr_rs_ph_part_speed(p, false, &mut out.linear_vel);
    xr_rs_ph_part_speed(p, true, &mut out.angular_vel);
    out.enabled = (p.is_active() && p.is_awake()).into();
    if p.is_active() {
        let b = p.body();
        out.position = vector(&b.pos);
        out.quaternion = [b.q[1], b.q[2], b.q[3], -b.q[0]];
        (out.force, out.torque) = (vector(&b.force), vector(&b.torque));
    }
}

/// `set_State`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_part_set_state(p: &mut Part, state: &NetState) {
    let quat = |[x, y, z, w]: [f32; 4]| Quat { x, y, z, w };
    let (turn, turn_before) = (quat(state.quaternion), quat(state.previous_quaternion));
    xr_rs_ph_part_put(p, &state.position, null());
    xr_rs_ph_part_put(p, null(), &turn);
    p.between.set(0, Some(state.previous_position), Some(turn_before));
    p.between.set(1, Some(state.position), Some(turn));
    xr_rs_ph_part_set_speed(p, false, &state.linear_vel);
    xr_rs_ph_part_set_speed(p, true, &state.angular_vel);
    p.push(push::SET_FORCE, state.force);
    p.push(push::SET_TORQUE, state.torque);
    if p.is_active() {
        if state.enabled != 0 && !p.is_awake() {
            dBodyEnable(p.body);
            (*p.shell).wake();
        }
        if state.enabled == 0 && p.is_awake() {
            (*p.shell).sleep();
            p.sleep();
        }
        p.rest.start_all(p.body);
    }
    p.flags |= flag::UPDATE;
}

// ---- its steps

/// `PhDataUpdate`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_step(p: &mut Part) {
    if !p.is(flag::ACTIVE) {
        return;
    }
    p.set_flag(flag::ENABLED_ON_STEP, p.is_awake());
    if !p.is(flag::ENABLED_ON_STEP) {
        return;
    }
    let speed = p.slow_down();
    if p.rest.step(p.body) {
        p.sleep();
    }
    p.between.step_place();
    p.between.step_turn();
    p.flags |= flag::UPDATE;
    if p.is_awake() {
        p.resist(speed);
    }
}

/// `CutVelocity`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
pub(crate) unsafe fn xr_rs_ph_part_cut_speed(p: &mut Part, max_speed: f32, max_turn: f32) {
    if p.is(flag::ACTIVE) {
        p.cut_speed(max_speed, max_turn);
    }
}

/// `Disable`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_sleep(p: &mut Part) {
    p.sleep();
}

/// `Freeze`, `UnFreeze`
///
/// # Safety
/// See [`xr_rs_ph_part_init`]. It need not have a body.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_freeze(p: &mut Part, is: bool) {
    if p.body.is_null() {
        return;
    }
    if is {
        p.set_flag(flag::WAS_ENABLED, p.is_awake());
        dBodyDisable(p.body);
    } else if p.is(flag::WAS_ENABLED) {
        dBodyEnable(p.body);
    }
}

pub(crate) fn xr_rs_ph_part_limit_rest(p: &mut Part, limits: &RestLimits) {
    p.rest.limit(limits);
}

// ---- what moves it

/// `XrRsPhPush`: what a push is
pub(super) mod push {
    pub const FORCE: i32 = 0;
    pub const TORQUE: i32 = 1;
    /// In the part's own directions
    pub const OWN_FORCE: i32 = 2;
    pub const OWN_TORQUE: i32 = 3;
    /// Impulses, at a point in the world and at one of the body
    pub const HIT: i32 = 4;
    pub const HIT_AT_OWN: i32 = 5;
    /// In the place of what there is
    pub const SET_FORCE: i32 = 6;
    pub const SET_TORQUE: i32 = 7;
}

/// `applyForce`, `applyTorque`, `applyRelForce`, `applyRelTorque`, `setForce`, `setTorque`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
pub(crate) unsafe fn xr_rs_ph_part_push(p: &Part, what: i32, v: &Vec3) {
    p.push(what, *v);
}

/// `applyImpulseVsGF`, `applyImpulseVsMC`: does not wake the object.
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_hit_at(p: &Part, what: i32, dir: &Vec3, point: &Vec3, size: f32) {
    p.give(what, *dir, point, size);
}

/// `applyImpulse`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
pub(crate) unsafe fn xr_rs_ph_part_hit(p: &Part, dir: &Vec3, size: f32) {
    let step = World::step_time();
    p.push(push::FORCE, Vec3::new(dir.x * size / step, dir.y * size / step, dir.z * size / step));
}

/// `applyGravityAccel`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_part_pull(p: &Part, accel: &Vec3) {
    if p.is(flag::FIXED) {
        return;
    }
    dBodyEnable(p.body);
    (*p.shell).wake();
    p.push(push::FORCE, accel.mul(p.mass.mass));
}

/// `applyImpulseTrace`: a hit at a point of the bone `id`. The part may break of it.
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_part_trace(p: &mut Part, point: &Vec3, dir: &Vec3, size: f32, id: u16) {
    if !p.is_active() || p.is(flag::FIXED) {
        return;
    }
    let own = p.bone_id();
    let point = if id == NONE {
        None
    } else if id == own {
        Some(*point)
    } else {
        // Of its own bone, relative to that of the hit
        match (p.bone(own, Pose::Known), p.bone(id, Pose::Known)) {
            (Some(own), Some(other)) => Some(own.invert().mul_43(&other).transform(*point)),
            _ => None,
        }
    };
    let point = point.map_or(Vec3::ZERO, |point| point.sub(p.center()));
    p.give(push::HIT_AT_OWN, *dir, &point, size);
    if let Some(fractures) = p.fractures.as_mut() {
        let force = dir.mul(size / World::step_time());
        fractures.hit(Impact { force, point, geom: (*p.shell).shape_of(id) });
    }
}

impl Part {
    /// `applyImpact`: a hit that the part has had which this one came off
    pub(super) unsafe fn hit_again(&mut self, hit: Impact) {
        let Impact { force, point, geom } = hit;
        let size = force.magnitude();
        if is_zero(size, EPS_S) || xr_rs_ph_geoms_of_bone(&*self.shapes, geom).is_null() {
            return;
        }
        xr_rs_ph_part_trace(self, &point.add(self.center()), &force.mul(1.0 / size), size, geom);
    }
}

/// `Enable`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_part_enable(p: &Part) {
    if p.is_active() {
        (*p.shell).wake();
        dBodyEnable(p.body);
    }
}

/// `set_LinearVel`, `set_AngularVel`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_set_speed(p: &Part, is_turn: bool, v: &Vec3) {
    if !p.is(flag::ACTIVE) || p.is(flag::FIXED) {
        return;
    }
    if is_turn {
        set(&mut p.body().turn, put_in_range(*v, p.max_turn));
    } else {
        set(&mut p.body().speed, put_in_range(*v, p.max_speed));
    }
}

/// `get_LinearVel`, `get_AngularVel`: 0 if it sleeps, but for one that an animation moves
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_speed(p: &Part, is_turn: bool, out: *mut Vec3) {
    *out = if !p.is(flag::ACTIVE) || !p.is(flag::ANIMATED) && !p.is_awake() {
        Vec3::ZERO
    } else if is_turn {
        vector(&p.body().turn)
    } else {
        vector(&p.body().speed)
    };
}

impl Part {
    /// `AnimToVel`: gives it the speed that takes it to its bone of an animation in the time `dt`. Whether its limits
    /// `max_speed` and `max_turn` let it get there
    pub(super) unsafe fn follow(&self, object: &Matrix, bone: &Matrix, dt: f32, max_speed: f32, max_turn: f32) -> bool {
        let goal = object.mul_43(bone);
        let center = goal.transform_tiny(self.center());
        let (speed, in_time) = speed_to_reach(&self.pose_now(), &goal, vector(&self.body().pos), center, dt, max_speed, max_turn);
        set(&mut self.body().speed, speed.linear);
        set(&mut self.body().turn, speed.angular);
        in_time
    }
}

// ---- its mass and its shapes

/// `setMass`, `setDensity`, `setMassMC`, `setDensityMC`: `value` is a mass, or `is_density`. `center`: the mass center, else
/// it is that of its shapes.
///
/// # Safety
/// See [`xr_rs_ph_part_init`]. `center` can be null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_weigh(p: &mut Part, value: f32, is_density: bool, center: *const Vec3) {
    let shapes = &mut *p.shapes;
    if let Some(center) = center.as_ref() {
        shapes.mass_center = *center;
        xr_rs_ph_geoms_find_volume(shapes);
    } else {
        xr_rs_ph_geoms_find_center(shapes);
    }
    p.weigh(if is_density { value } else { value / shapes.volume });
}

/// `setInertia`, or `addInertia` if it `adds`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_set_mass(p: &mut Part, m: &Mass, adds: bool) {
    if adds {
        mass::add(&mut p.mass, m);
    } else {
        p.mass = *m;
        if p.is(flag::FIXED) {
            return;
        }
    }
    if p.is(flag::ACTIVE) {
        p.body().set_mass(&p.mass);
    }
}

/// `set_local_mass_center`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_set_center(p: &mut Part, center: &Vec3) {
    (*p.shapes).mass_center = *center;
    set(&mut p.mass.center, *center);
}

/// `add_geom`: takes a shape that is built, and leaves it where it is in the world.
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
pub(crate) unsafe fn xr_rs_ph_part_take_shape(p: &mut Part, shape: *mut GameShape) {
    let mut pose = Matrix::IDENTITY;
    xr_rs_ph_geom_pose(&*shape, &mut pose);
    xr_rs_ph_geom_put(&mut *shape, &body_pose(p.body()).invert().mul_43(&pose));
    xr_rs_ph_geom_set_body(&mut *shape, p.body);
    xr_rs_ph_geoms_take(&mut *p.shapes, shape);
}

/// `SetScale`: from one size to another
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_scale(p: &mut Part, before: &Vec3, now: &Vec3) {
    xr_rs_ph_part_set_center(p, &p.center().div_v(*before).mul_v(*now));
    (*p.shapes).scale(*before, *now);
}

/// `Fix`: so heavy that nothing moves it
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_fix(p: &mut Part) {
    p.flags |= flag::FIXED;
    fix_body(p.body);
}

/// `ReleaseFixed`
///
/// # Safety
/// See [`xr_rs_ph_part_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_part_unfix(p: &mut Part) {
    if !p.is(flag::FIXED) {
        return;
    }
    p.flags &= !flag::FIXED;
    if p.is(flag::ACTIVE) {
        p.body().set_mass(&p.mass);
        p.body().flags &= !NO_GRAVITY;
    }
}

/// `FixBody`: so heavy that nothing moves it
unsafe fn fix_body(b: *mut Body) {
    let mut m = mass::sphere(1.0, 10_000.0);
    mass::adjust(&mut m, 100_000_000.0);
    let b = &mut *b;
    b.set_mass(&m);
    b.flags |= NO_GRAVITY;
    for v in [&mut b.speed, &mut b.turn, &mut b.force, &mut b.torque] {
        set(v, Vec3::ZERO);
    }
}

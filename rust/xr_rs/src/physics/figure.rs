//! `CPHSimpleCharacter`, `CPHActorCharacter`, `CPHAICharacter`: the body and the shapes of a character, and what happens to them in a step.
//!
//! What a character makes of its contacts and where it pushes itself is in [`super::character`], what it does on a ladder in
//! [`super::ladder`]. The game has a [`Figure`] in each of its characters (`CPHCharacter`) and reads it, but only Rust changes the body and
//! the shapes. The C interface is `src/xrPhysics/xr_rs_ph_figure.h`.
//!
//! A character is a sphere to stand on, a cylinder and a sphere for the head. The largest sphere touches nothing: it finds out whether there
//! is something above. The player has outlines too, which keep others away.

#![allow(clippy::missing_safety_doc)] // All of it works on characters of C++, on ODE's shapes and on the one world.

use super::bodies::{cut_force, other_way};
use super::character::{damage_by_body, damage_by_level, Character, Contact, Crash, Forces, Limits, Met, Moment, Part, SpeedLimit};
use super::contacts::{forget_body, material, Material, Meeting};
use super::elements::{jump, steps_to};
use super::holders::holders;
use super::islands::{self, add_body, remove_body};
use super::kinds::{self, figure_of};
use super::ladder::{self, control_dir, length_and_way, Climb, Feet, Rungs, State, Step, View};
use super::movement::{limit, walk_on_level, Walk};
use super::objects::{
    collide, flag, xr_rs_ph_object_freeze, xr_rs_ph_object_sleep, step_free, touches, xr_rs_ph_object_wake,
    Object,
};
use super::ode::bodies::*;
use super::ode::joints::dJointCreateContactSpecial;
use super::ode::making::{dBodyCreate, dBodyDestroy};
use super::ode::mass;
use super::ode::objects::Body;
use super::ode::shapes::*;
use super::ode::spaces::{Geom, Space};
use super::ode::step::{dxStepBody, vector};
use super::parts::MOST_SPEED;
use super::rest::{xr_rs_ph_between_get, xr_rs_ph_between_set, Between, Rest, RestLimits};
use super::shapes::*;
use super::tri_collider::Level;
use super::world::{world, xr_rs_ph_world_freeze, xr_rs_ph_world_step, xr_rs_ph_world_touch};
use crate::entities::fields::NetState;
use crate::math::scalar::{is_valid, is_zero, similar};
use crate::graphics::skeleton::body::Bones;
use crate::math::{Vec3, EPS, EPS_L, EPS_S};
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr::{addr_of_mut, null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `GAMEMTL_NONE_IDX`, and an object without a number
const NONE: u16 = u16::MAX;

/// `XrRsPhFigureGame`: what the game knows
#[repr(C)]
pub struct Game {
    /// `object_damage_factor`, `fun_allowed`, `g_actor_allow_ladder`
    pub(super) other_damage: *const f32,
    pub(super) fun: *const i32,
    pub(super) player_climbs: *const bool,
    /// Milliseconds
    pub(super) now: unsafe extern "C-unwind" fn() -> u32,
    /// The number of whoever has a shape, or below 0 if they are about to go
    pub(super) number: unsafe extern "C-unwind" fn(*mut c_void) -> i32,
    /// The first thing below a place, no further than so much. Whoever has a character does not count.
    pub(super) below: unsafe extern "C-unwind" fn(*mut c_void, &Vec3, f32, &mut Below) -> i32,
    /// What contacts of new characters with the level tell
    pub(super) on_level: unsafe extern "C-unwind" fn() -> Option<LevelCallback>,
}

/// `XrRsPhBelow`: what [`Game::below`] found
#[repr(C)]
pub(super) struct Below {
    pub(super) how_far: f32,
    pub(super) material: u16,
}

/// What [`Game::below`] answers: the level, or a bone of an object. An object without bones is another number, nothing at all 0.
pub(super) const LEVEL: i32 = 1;
pub(super) const BONE: i32 = 2;

/// `ERestrictionType`: with which outline of the player a character collides
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum Kind {
    Stalker = 0,
    StalkerSmall = 1,
    Monster = 2,
    None = 3,
    Player = 4,
}

/// `SPHCharacterRestrictor`
#[repr(C)]
struct Outline {
    shape: *mut Geom,
    transform: *mut Geom,
    radius: f32,
}

/// `SCollisionDamageInfo`: the hardest contact since somebody asked
#[repr(C)]
pub(super) struct Hit {
    pub(super) contact: Meeting,
    pub(super) speed: f32,
    /// To which side the normal of the contact points
    pub(super) sign: f32,
    /// Whose. `NONE`: the level's
    pub(super) by: u16,
    pub(super) initiated: bool,
    pub(super) by_object: bool,
}

/// `XrRsPhFigure`
#[repr(C)]
pub struct Figure {
    pub(super) state: Character,
    safe_speed: [f32; 4],
    safe_place: [f32; 4],
    /// Its way in the last step, as a speed
    pub(super) last_move: Vec3,
    pub(super) camera: Vec3,
    pub(super) mass: f32,
    mean_y: f32,
    /// Of the cylinder
    height: f32,
    /// `m_current_object_radius`
    pub(super) object_radius: f32,
    kind: Kind,
    /// What it wants to be: see [`xr_rs_ph_figure_change_kind`]
    new_kind: Kind,
    own_ground: u16,
    harmful: u16,
    /// The material that the player cannot stand on
    pub(super) slippery: u16,
    pub(super) exists: bool,
    movable: bool,
    pub(super) is_player: bool,
    /// `m_forced_physics_control`: nobody may put it somewhere
    pub(super) only_moves: bool,
    created_at: u64,
    /// The step at which an impulse ends
    push_ends: u64,
    /// The material of the ground: `own_ground`, or a number of the game's
    pub(super) ground: *mut u16,
    pub(super) object: *mut Object,
    face: *mut c_void,
    game: *const Game,
    pub(super) body: *mut Body,
    /// `m_phys_ref_object`
    pub(super) owner: *mut c_void,
    pub(super) space: *mut Space,
    pub(super) foot: *mut Geom,
    trunk: *mut Geom,
    head: *mut Geom,
    feeler: *mut Geom,
    trunk_transform: *mut Geom,
    head_transform: *mut Geom,
    feeler_transform: *mut Geom,
    pub(super) callback: Option<Callback>,
    outlines: [Outline; 3],
    pub(super) climb: Climb,
    pub(super) hit: Hit,
    between: Between,
    rest: Rest,
    /// `m_last_environment_update`, `m_last_picked_material`: the ground when it was looked for last
    looked_at: Vec3,
    found: u16,
}

const _: () = assert!(
    offset_of!(Figure, safe_speed) == 236
        && offset_of!(Figure, exists) == 322
        && offset_of!(Figure, created_at) == 328
        && offset_of!(Figure, body) == 376
        && offset_of!(Figure, outlines) == 464
        && offset_of!(Figure, climb) == 536
        && offset_of!(Figure, hit) == 568
        && offset_of!(Figure, between) == 704
        && size_of::<Figure>() == 920
        && offset_of!(Figure, looked_at) == 900
        && size_of::<Game>() == 56
);

/// `SPHNetState`, what a character uses of it
pub(super) struct Saved {
    feet: Vec3,
    before: Vec3,
    speed: Vec3,
    force: Vec3,
    awake: bool,
}

impl Saved {
    pub(super) fn tell(&self, to: &mut NetState) {
        *to = NetState {
            linear_vel: self.speed,
            force: self.force,
            position: self.feet,
            previous_position: self.before,
            quaternion: [0.0, 0.0, 0.0, 1.0],
            previous_quaternion: [0.0, 0.0, 0.0, 1.0],
            enabled: self.awake.into(),
            ..NetState::default()
        };
    }
    pub(super) fn of(from: &NetState) -> Saved {
        Saved { feet: from.position, before: from.previous_position, speed: from.linear_vel, force: from.force, awake: from.enabled != 0 }
    }
}

/// The sizes of the shapes of a character
struct Sizes {
    radius: f32,
    height: f32,
    /// How much further down the cylinder goes, into the sphere
    down: f32,
}

/// The cylinder and the head are thinner than the sphere below.
const THINNER: f32 = 1.2;

impl Sizes {
    fn of(size: Vec3) -> Sizes {
        let radius = (if size.x < size.z { size.x } else { size.z }) / 2.0;
        let mut height = size.y - 2.0 * radius;
        if height < 0.0 {
            height = 0.01;
        }
        Sizes { radius, height, down: radius * (1.0 - 1.0 / THINNER / THINNER).sqrt() / 2.0 }
    }
    fn trunk(&self) -> (f32, f32, f32) {
        (self.radius / THINNER, self.height + self.down, self.height / 2.0 - self.down)
    }
    /// Radius and place
    fn feeler(&self) -> (f32, f32) {
        let radius = self.radius * 2.0;
        (radius, radius + self.radius / 2.0)
    }
}

fn set3(to: &mut [f32; 4], v: Vec3) {
    to[..3].copy_from_slice(&[v.x, v.y, v.z]);
}

fn valid3(v: &[f32; 4]) -> bool {
    is_valid(v[0]) && is_valid(v[1]) && is_valid(v[2])
}

unsafe fn step_time() -> f32 {
    *(*(*world()).settings).step
}

unsafe fn material_at<'a>(index: u16) -> &'a Material {
    &*((*(*world()).game).material)(index)
}

/// `material_pick_upset`, `material_pick_dist`: from above its feet to below them
const LOOK_FROM: f32 = 0.5;
const LOOK_DOWN: f32 = 0.5;
/// `material_update_tolerance`
const LOOK_AGAIN: f32 = 0.1;

/// `default_k_l`, `free_fly_up_force_limit`, `impulse_time_constant`
const AIR: f32 = 0.0002;
const MOST_LIFT: f32 = 4000.0;
const PUSH_STEPS: u64 = 30;
/// `JUMP_UP_VELOCITY`: off a ladder, half as much
const JUMP_UP: f32 = 6.0;

impl Figure {
    unsafe fn game(&self) -> &Game {
        &*self.game
    }

    pub(super) unsafe fn on_level(&self) -> Option<LevelCallback> {
        (self.game().on_level)()
    }

    pub(super) unsafe fn now(&self) -> u32 {
        (self.game().now)()
    }

    pub(super) unsafe fn place(&self) -> Vec3 {
        vector(&(*self.body).pos)
    }

    pub(super) unsafe fn speed(&self) -> Vec3 {
        if self.exists {
            vector(&(*self.body).speed)
        } else {
            vector(&self.safe_speed)
        }
    }

    fn touched(&self) -> [*mut Geom; 3] {
        [self.head, self.trunk, self.foot]
    }

    // ---- what it stands on ----

    /// `PickMaterial`: the material under a place. The level's that only characters touch does not count.
    unsafe fn material_below(&self, mut from: Vec3, mut range: f32) -> Option<u16> {
        from.y += EPS_L;
        let mut hit = Below { how_far: 0.0, material: NONE };
        loop {
            let what = (self.game().below)(self.owner, &from, range, &mut hit);
            if what == 0 {
                return None;
            }
            if what == BONE || what == LEVEL && !material_at(hit.material).is(material::STOPS_CHARACTERS) {
                return Some(hit.material);
            }
            let past = hit.how_far + EPS_L;
            from.y -= past;
            range -= past;
            if range < EPS_L {
                return None;
            }
        }
    }

    /// `update_last_material`: the ground below, looked for again only if the character has moved. The player asks only while the last
    /// contact says nothing about the ground.
    unsafe fn look_down(&mut self) {
        if self.is_player && !material_at(*self.ground).is(material::STOPS_CHARACTERS) {
            return;
        }
        let mut from = self.feet();
        from.y += LOOK_FROM;
        if self.found != NONE && from.similar(self.looked_at, LOOK_AGAIN) {
            *self.ground = self.found;
        } else if let Some(found) = self.material_below(from, LOOK_FROM + LOOK_DOWN) {
            (self.found, *self.ground, self.looked_at) = (found, found, from);
        }
    }

    /// `ContactBone`, for a contact that meets no shape of its owner: the bone that is nearest
    unsafe fn bone_near_hit(&self, bones: &Bones) -> u16 {
        let owner = (holders().pose)(self.owner.cast());
        let at = (*owner).transpose().transform_dir(vector(&self.hit.contact.geom.pos) - (*owner).c);
        let (mut nearest, mut least) = (0, f32::INFINITY);
        for id in 0..bones.count() {
            let bone = bones.at(id).expect("a model has its bones");
            let distance = ((*(*bone).transform()).c - at).square_magnitude();
            if distance < least {
                (nearest, least) = (id, distance);
            }
        }
        nearest
    }

    // ---- making it ----

    /// What holds a shape that is not in the middle of the body. The order in which they come to the body and into the space matters.
    unsafe fn hold(&self, shape: *mut Geom) -> *mut Geom {
        let transform = dCreateGeomTransform(null_mut());
        dGeomTransformSetCleanup(transform.cast(), 0);
        dGeomTransformSetInfo(transform.cast(), 1);
        dGeomTransformSetGeom(transform.cast(), shape);
        dGeomCreateUserData(shape);
        own_data(shape).object = (*self.object).game;
        transform
    }

    unsafe fn make(&mut self, size: Vec3, on_level: Option<LevelCallback>) {
        self.state.in_air = false;
        (self.own_ground, self.harmful) = (NONE, NONE);
        (self.looked_at, self.found) = (Vec3::splat(-f32::MAX), NONE);
        self.created_at = (*world()).steps;
        let s = Sizes::of(size);
        (self.state.radius, self.object_radius, self.height) = (s.radius, s.radius, s.height);
        self.exists = true;
        self.only_moves = false;

        let (radius, length, up) = s.trunk();
        self.trunk = dCreateCylinder(null_mut(), radius, length);
        self.foot = dCreateSphere(null_mut(), s.radius);
        self.head = dCreateSphere(null_mut(), s.radius / THINNER);
        dGeomSetPosition(self.head, 0.0, s.height, 0.0);
        dGeomSetPosition(self.trunk, 0.0, up, 0.0);

        self.body = dBodyCreate(null_mut());
        add_body(addr_of_mut!((*self.object).island), self.body);
        let mut m = mass::cuboid(1.0, Vec3::splat(1_000_000.0));
        mass::adjust(&mut m, self.mass);
        dBodySetMass(self.body, &m);

        self.space = dSimpleSpaceCreate(null_mut()).cast();
        self.trunk_transform = self.hold(self.trunk);
        self.head_transform = self.hold(self.head);
        dGeomCreateUserData(self.foot);
        own_data(self.foot).object = (*self.object).game;
        for shape in [self.trunk_transform, self.head_transform, self.foot] {
            dGeomSetBody(shape, self.body);
        }
        for shape in [self.foot, self.trunk_transform, self.head_transform] {
            dSpaceAdd(self.space, shape);
        }
        self.between.set_body(self.body);

        let (radius, up) = s.feeler();
        self.feeler = dCreateSphere(null_mut(), radius);
        dGeomSetPosition(self.feeler, 0.0, up, 0.0);
        self.feeler_transform = self.hold(self.feeler);
        dSpaceAdd(self.space, self.feeler_transform);
        dGeomSetBody(self.feeler_transform, self.body);
        own_data(self.feeler).collides_with_level = false;
        dGeomUserDataSetObjectContactCallback(self.feeler, Some(feels));

        self.set_owner(self.owner);
        if self.callback.is_some() {
            self.set_callback(self.callback);
        }
        for shape in self.touched() {
            own_data(shape).callback = on_level;
        }
        self.switch(State::NoLadder);
        xr_rs_ph_object_wake(self.object);
        self.last_move = Vec3::ZERO;
        (self.hit.speed, self.hit.by, self.hit.initiated) = (0.0, NONE, false);
    }

    unsafe fn destroy(&mut self) {
        self.exists = false;
        self.climb_off();
        xr_rs_ph_object_sleep(self.object);
        let mut outlines = [null_mut(); 6];
        for (o, [shape, transform]) in self.outlines.iter_mut().zip(outlines.as_chunks_mut().0) {
            (*shape, *transform) = (o.shape, o.transform);
            (o.shape, o.transform) = (null_mut(), null_mut());
        }
        // The shape before what holds it: that one does not own it.
        for shape in outlines.into_iter().chain([
            self.feeler,
            self.feeler_transform,
            self.trunk,
            self.foot,
            self.trunk_transform,
            self.head,
            self.head_transform,
        ]) {
            if !shape.is_null() {
                dGeomDestroyUserData(shape);
                dGeomDestroy(shape);
            }
        }
        dSpaceDestroy(self.space);
        remove_body(addr_of_mut!((*self.object).island), self.body);
        forget_body(self.body);
        dBodyDestroy(self.body);
        (self.foot, self.trunk, self.head, self.feeler) = (null_mut(), null_mut(), null_mut(), null_mut());
        (self.trunk_transform, self.head_transform, self.feeler_transform) = (null_mut(), null_mut(), null_mut());
        (self.space, self.body) = (null_mut(), null_mut());
    }

    pub(super) unsafe fn resize(&mut self, size: Vec3) {
        let s = Sizes::of(size);
        (self.state.radius, self.height) = (s.radius, s.height);
        let (radius, length, up) = s.trunk();
        dGeomCylinderSetParams(self.trunk.cast(), radius, length);
        dGeomSphereSetRadius(self.foot.cast(), s.radius);
        dGeomSphereSetRadius(self.head.cast(), s.radius / THINNER);
        dGeomSetPosition(self.head, 0.0, s.height, 0.0);
        dGeomSetPosition(self.trunk, 0.0, up, 0.0);
        let (radius, up) = s.feeler();
        dGeomSphereSetRadius(self.feeler.cast(), radius);
        dGeomSetPosition(self.feeler, 0.0, up, 0.0);
    }

    unsafe fn set_owner(&mut self, owner: *mut c_void) {
        self.owner = owner;
        if self.exists {
            for shape in [self.trunk, self.foot, self.head, self.feeler] {
                own_data(shape).others[0] = owner;
            }
            for o in &self.outlines {
                if !o.shape.is_null() {
                    own_data(o.shape).others[0] = owner;
                }
            }
        }
    }

    pub(super) unsafe fn set_callback(&mut self, callback: Option<Callback>) {
        self.callback = callback;
        if self.exists {
            for shape in self.touched() {
                dGeomUserDataSetObjectContactCallback(shape, callback);
            }
        }
    }

    // ---- what the game asks ----

    /// `IsEnabled`
    pub(super) unsafe fn is_awake(&self) -> bool {
        self.exists && dBodyIsEnabled(self.body) != 0
    }

    /// `GetPosition`: of its feet
    pub(super) unsafe fn feet(&self) -> Vec3 {
        let place = if self.exists { &(*self.body).pos } else { &self.safe_place };
        Vec3::new(place[0], place[1] - self.state.radius, place[2])
    }

    /// `IPosition`: where its feet are drawn
    pub(super) unsafe fn shown(&mut self) -> Vec3 {
        // The C++ forgets the radius of one that is not there.
        let radius = if self.exists { self.state.radius } else { 0.0 };
        let place = if self.exists { self.between.place() } else { vector(&self.safe_place) };
        Vec3::new(place.x, place.y - radius, place.z)
    }

    /// `GetSavedVelocity`: that of the last step
    pub(super) unsafe fn speed_of_step(&self) -> Vec3 {
        if self.is_awake() {
            vector(&self.safe_speed)
        } else {
            self.speed()
        }
    }

    /// `ContactWas`: has it got control back since somebody asked?
    pub(super) fn has_landed(&mut self) -> bool {
        std::mem::take(&mut self.state.got_control)
    }

    /// `ContactVelocity`: how hard it hit something since somebody asked
    pub(super) fn crash(&mut self) -> f32 {
        std::mem::take(&mut self.hit.speed)
    }

    /// `Reinit`
    pub(super) fn forget_crash(&mut self) {
        (self.hit.by, self.hit.speed, self.hit.initiated) = (NONE, 0.0, false);
    }

    /// `Jump`
    pub(super) unsafe fn jump(&mut self, speed: Vec3) {
        if self.is_player {
            self.jump_player();
        } else {
            (self.state.jumps, self.state.jump) = (true, speed);
        }
    }

    /// `get_State`: where it is, where it was, its speed, its force and whether it is awake
    pub(super) unsafe fn moment(&mut self) -> Saved {
        let mut before = Vec3::ZERO;
        xr_rs_ph_between_get(&mut self.between, 0, &mut before);
        before.y -= self.state.radius;
        let force = if self.exists { vector(&(*self.body).force) } else { Vec3::ZERO };
        let awake = self.exists && (*self.object).is(flag::ACTIVE);
        Saved { feet: self.feet(), before, speed: self.speed(), force, awake }
    }

    /// `set_State`
    pub(super) unsafe fn go_back(&mut self, s: &Saved) {
        xr_rs_ph_between_set(&mut self.between, 0, &s.before);
        xr_rs_ph_between_set(&mut self.between, 1, &s.feet);
        self.put(s.feet);
        self.set_speed(s.speed);
        self.set_force(s.force);
        if s.awake {
            self.wake();
        } else {
            self.sleep();
        }
    }

    pub(super) unsafe fn set_force(&self, force: Vec3) {
        if self.exists {
            dBodySetForce(self.body, force.x, force.y, force.z);
        }
    }

    // ---- waking and moving it ----

    /// It is no longer being pushed out of anything.
    unsafe fn is_free(&self, shapes: &[*mut Geom]) {
        for &shape in shapes {
            let data = own_data(shape);
            (data.is_pushed, data.are_bounds_pushed) = (false, false);
        }
    }

    /// `EnableObject`: only the object. Its body stays as it is.
    pub(super) unsafe fn wake_object(&self) {
        self.is_free(&[self.foot, self.trunk, self.head, self.feeler]);
        xr_rs_ph_object_wake(self.object);
    }

    pub(super) unsafe fn wake(&self) {
        if self.exists {
            self.wake_object();
            dBodyEnable(self.body);
        }
    }

    pub(super) unsafe fn sleep(&mut self) {
        if self.exists {
            self.is_free(&[self.foot, self.trunk, self.head, self.feeler]);
            xr_rs_ph_object_sleep(self.object);
            dBodyDisable(self.body);
            self.between.reset_place();
        }
    }

    pub(super) unsafe fn put(&mut self, place: Vec3) {
        if !self.exists {
            return;
        }
        let place = Vec3::new(place.x, place.y + self.state.radius, place.z);
        set3(&mut self.state.stuck_at, place);
        set3(&mut self.safe_place, place);
        self.state.stuck = false;
        self.is_free(&self.touched());
        dBodySetPosition(self.body, place.x, place.y, place.z);
        self.rest.start_place(self.body);
        self.between.reset_place();
        ((*(*world()).game).shift)((*self.object).game);
    }

    pub(super) unsafe fn set_speed(&self, mut speed: Vec3) {
        if !self.exists {
            return;
        }
        let sqr = speed.square_magnitude();
        if sqr > MOST_SPEED * MOST_SPEED {
            speed = speed.mul(MOST_SPEED / sqr.sqrt());
        }
        dBodySetLinearVel(self.body, speed.x, speed.y, speed.z);
    }

    pub(super) unsafe fn add_force(&self, force: Vec3) {
        if self.exists {
            self.wake();
            dBodyAddForce(self.body, force.x, force.y, force.z);
        }
    }

    pub(super) unsafe fn push(&mut self, dir: Vec3, size: f32) {
        if !self.exists || self.state.pushed {
            return;
        }
        let flies = self.state.lost_control || self.state.jumping || self.state.jumps;
        self.state.outside_push = if flies { Vec3::new(0.0, -1.0, 0.0) } else { dir };
        self.wake();
        self.state.lost_control = true;
        self.state.pushed = true;
        self.push_ends = (*world()).steps + PUSH_STEPS;
        dBodySetLinearVel(self.body, 0.0, 0.0, 0.0);
        let (push, step) = (self.state.outside_push, step_time());
        dBodySetForce(self.body, push.x * size / step, push.y * size / step, push.z * size / step);
    }

    pub(super) unsafe fn accelerate(&mut self, accel: Vec3) {
        if self.is_player && !other_way(self.state.accel, accel) || !self.exists {
            return;
        }
        if dBodyIsEnabled(self.body) == 0 && !similar(0.0, accel.magnitude(), EPS) {
            self.wake();
        }
        self.state.accel = accel;
    }

    /// `CutVelocity`: the step that comes, with what is taken away
    pub(super) unsafe fn cut_speed(&self, most: f32) {
        let b = self.body;
        let speed = vector(&(*b).speed);
        if let Some(limited) = limit(speed, most) {
            let less = limited.sub(speed);
            dBodySetLinearVel(b, less.x, less.y, less.z);
            dBodySetAngularVel(b, 0.0, 0.0, 0.0);
            dxStepBody(b, step_time());
            dBodySetLinearVel(b, limited.x, limited.y, limited.z);
        }
    }

    // ---- a step ----

    pub(super) unsafe fn is_climbing(&self) -> bool {
        self.climb.state.climbs()
    }

    /// `Active`
    fn has_ladder(&self) -> bool {
        !self.climb.ladder.is_null() && self.climb.state != State::None
    }

    fn slides(&self) -> bool {
        // SAFETY: it leads to `own_ground` or to a number of the game's that stays as long as the character.
        self.is_player && unsafe { *self.ground } == self.slippery
    }

    /// `WalkOnMesh`: what is in front of it
    unsafe fn look_ahead(&self) -> Walk {
        let w = world();
        let model = ((*(*w).game).level)().as_ref().expect("no level");
        let place = self.place();
        let hits = &mut (*w).hits;
        hits.clear();
        walk_on_level(
            |center, half| {
                model.box_query(center, half, 0, &mut |hit| hits.push(*hit));
                hits.as_slice()
            },
            |index| material_at(index as u16).is(material::PASSABLE),
            Level { tris: model.tris().as_ptr(), verts: model.verts().as_ptr() },
            Vec3::new(place.x, place.y - self.state.radius, place.z),
            self.state.accel,
            self.state.radius,
        )
    }

    /// `PhTune`
    unsafe fn tune(&mut self) {
        let b = self.body;
        self.last_move = self.place();
        self.climb_on();
        let foot = own_data(self.foot);
        let mut at = Moment {
            pos: self.place(),
            speed: vector(&(*b).speed),
            mass: (*b).mass.mass,
            step: step_time(),
            to_ladder: Vec3::ZERO,
            along_ladder: Vec3::ZERO,
            ahead: Walk::No,
            on_ladder: false,
            has_ladder: false,
            near_ladder: false,
            below_ladder: false,
            ladder_leads: false,
            in_level: foot.is_pushed || foot.are_bounds_pushed,
            is_player: self.is_player,
            fun: *self.game().fun != 0,
            slides: false,
        };
        self.state.start(&at);
        super::contacts::xr_rs_ph_slow_down(b);
        if dBodyIsEnabled(b) == 0 {
            if !(*world()).is_frozen {
                self.state.lost_control = false;
            }
            return;
        }

        at.slides = self.slides();
        if !at.slides {
            at.ahead = self.look_ahead();
        }
        at.on_ladder = self.is_climbing();
        at.has_ladder = self.has_ladder();
        at.below_ladder = self.climb.state == State::NearDown;
        let decision = self.state.decide(&at);
        if decision.stand {
            dBodySetLinearVel(b, 0.0, 0.0, 0.0);
        }
        if decision.jump {
            let speed = self.state.jump;
            dBodySetLinearVel(b, speed.x, speed.y, speed.z);
            if !self.climb.ladder.is_null() && self.is_climbing() {
                self.switch(State::Depart);
            }
            self.wake();
        }

        at.speed = vector(&(*b).speed);
        at.on_ladder = self.is_climbing();
        at.has_ladder = self.has_ladder();
        if at.has_ladder && !self.state.lost_control {
            at.near_ladder = matches!(self.climb.state, State::NearUp | State::NearDown);
            at.to_ladder = Vec3::new(self.state.accel.x, 0.0, self.state.accel.z);
            if at.near_ladder {
                at.to_ladder = control_dir(self.climb.state, &self.view(), at.to_ladder).unwrap_or(at.to_ladder);
            }
            if at.on_ladder {
                let dir = control_dir(self.climb.state, &self.view(), at.along_ladder);
                at.ladder_leads = dir.is_some();
                at.along_ladder = dir.unwrap_or(at.along_ladder);
            }
        }
        let Forces { count, list } = self.state.push(&at);
        for f in &list[..count] {
            dBodyAddForce(b, f.x, f.y, f.z);
        }
        let (force, torque) = cut_force(vector(&(*b).force), vector(&(*b).torque), &(*b).mass, &(*b).r, &(*b).inverse_inertia, 5.0, 0.0, step_time());
        if let Some(f) = force {
            dBodySetForce(b, f.x, f.y, f.z);
        }
        if let Some(t) = torque {
            dBodySetTorque(b, t.x, t.y, t.z);
        }
    }

    /// `PhTune` of the player: in free flight no more than so much lifts them.
    unsafe fn tune_player(&self) {
        if self.state.lost_control && !self.state.pushed {
            let force = &mut (*self.body).force;
            if force[1] > MOST_LIFT {
                force[1] = MOST_LIFT;
            }
        }
    }

    /// `SafeAndLimitVelocity`
    unsafe fn limit_speed(&mut self) {
        let b = self.body;
        let step = step_time();
        if valid3(&(*b).speed) {
            let limits =
                Limits { speed: vector(&(*b).speed), mean_y: self.mean_y, time_factor: *(*(*world()).settings).time_factor, most: MOST_SPEED, step };
            let limited = self.state.limit_speed(&limits);
            self.mean_y = limited.mean_y;
            match limited.what {
                SpeedLimit::Fine => {}
                SpeedLimit::Cut => self.cut_speed(limited.limit),
                SpeedLimit::Stop | SpeedLimit::Set => dBodySetLinearVel(b, limited.speed.x, limited.speed.y, limited.speed.z),
            }
            if limited.again {
                let place = vector(&self.safe_place).add(vector(&(*b).speed).mul(step));
                dBodySetPosition(b, place.x, place.y, place.z);
            }
        } else {
            dBodySetLinearVel(b, self.safe_speed[0], self.safe_speed[1], self.safe_speed[2]);
        }
        if !valid3(&(*b).pos) {
            let place = vector(&self.safe_place).sub(vector(&self.safe_speed).mul(step));
            dBodySetPosition(b, place.x, place.y, place.z);
        }
        set3(&mut self.safe_place, vector(&(*b).pos));
        set3(&mut self.safe_speed, vector(&(*b).speed));
        for v in &mut self.safe_speed[..3] {
            if is_zero(*v, EPS_S) {
                *v = 0.0;
            }
        }
    }

    /// `fix_body_rotation`: it stands upright.
    unsafe fn straighten(&self) {
        dBodySetAngularVel(self.body, 0.0, 0.0, 0.0);
        #[rustfmt::skip]
        dBodySetRotation(self.body, &[
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
        ]);
    }

    /// `PhDataUpdate`
    pub(super) unsafe fn update(&mut self) {
        self.limit_speed();
        let b = self.body;
        if dBodyIsEnabled(b) == 0 {
            if !(*world()).is_frozen {
                self.state.lost_control = false;
            }
            return;
        }
        if self.state.contact && !self.state.control && !self.state.lost_ground && self.rest.step(b) {
            self.sleep();
        }
        if (*world()).steps > self.push_ends {
            self.state.pushed = false;
            self.push_ends = u64::MAX;
            self.state.outside_push = Vec3::ZERO;
            self.set_speed(Vec3::ZERO);
        }
        self.straighten();
        if let Some(air) = self.state.settle(vector(&(*b).speed), (*b).mass.mass, step_time(), AIR) {
            dBodyAddForce(b, air.x, air.y, air.z);
        }
        if self.state.non_interactive {
            self.sleep();
            dBodySetPosition(b, self.last_move.x, self.last_move.y, self.last_move.z);
        }
        self.last_move = self.place().sub(self.last_move).mul(1.0 / step_time());
        if (*b).pos[1] < *(*(*world()).settings).floor {
            self.sleep();
        }
        self.between.step_place();
    }

    // ---- on ladders: `CElevatorState` ----

    unsafe fn view(&self) -> View {
        let mut v: View = std::mem::zeroed();
        v.foot = self.place();
        v.accel = self.state.accel;
        v.camera = self.camera;
        v.velocity = self.speed();
        v.foot_radius = if self.exists { self.state.radius } else { 0.0 };
        v.mass = self.mass;
        v.gravity = (*world()).gravity;
        v.now = (self.game().now)();
        (*self.climb.ladder).seen_from(&self.on_ladder(), &mut v);
        v
    }

    pub(super) unsafe fn on_ladder(&self) -> Feet {
        Feet { at: self.place(), radius: if self.exists { self.state.radius } else { 0.0 } }
    }

    unsafe fn take(&mut self, step: &Step) {
        self.climb.state = step.state;
        self.climb.start = step.start;
        self.climb.since = step.since;
        if step.leaves {
            self.climb.ladder = std::ptr::null();
        }
        if step.gravity >= 0 {
            dBodySetGravityMode(self.body, step.gravity);
        }
        for &force in &step.forces[..step.force_count as usize] {
            self.add_force(force);
        }
    }

    /// `SwitchState`
    unsafe fn switch(&mut self, to: State) {
        let mut step = self.climb.step();
        step.switch(to, self.place(), (self.game().now)());
        self.take(&step);
    }

    /// `PhTune` of a ladder
    unsafe fn climb_on(&mut self) {
        if self.climb.ladder.is_null() {
            return;
        }
        let allowed = !(!*self.game().player_climbs && self.kind == Kind::Player || self.kind == Kind::Monster);
        let mut step = self.climb.step();
        step.tune(&self.view(), allowed);
        self.take(&step);
    }

    /// `Deactivate`
    unsafe fn climb_off(&mut self) {
        self.switch(State::NoLadder);
        self.climb.state = State::NoLadder;
        self.climb.ladder = std::ptr::null();
    }

    // ---- contacts ----

    /// `UpdateStaticDamage`
    unsafe fn hits_level(&mut self, c: *const Meeting, m: &Material, is_first: bool) {
        let speed = damage_by_level(vector(&(*self.body).speed), vector(&(*c).geom.normal), &m.for_damage());
        if speed > self.hit.speed {
            self.hit = Hit { contact: *c, speed, sign: if is_first { 1.0 } else { -1.0 }, by: NONE, by_object: false, initiated: self.hit.initiated };
        }
    }

    /// `UpdateDynamicDamage`
    unsafe fn hits_body(&mut self, c: *const Meeting, m: &Material, other: *const Body, is_first: bool) {
        let crash = Crash {
            speed: vector(&(*self.body).speed),
            mass: self.mass,
            other_speed: vector(&(*other).speed),
            other_mass: (*other).mass.mass,
            normal: vector(&(*c).geom.normal),
            factor: self.state.damage_factor,
            other_factor: *self.game().other_damage,
            damage: m.damage,
            first: is_first,
        };
        let Some(speed) = damage_by_body(&crash) else { return };
        if !(speed > self.hit.speed) {
            return;
        }
        let data = data_of((*c).geom.shapes[usize::from(is_first)]);
        let number = if data.is_null() { -1 } else { (self.game().number)((*data).others[0]) };
        if number >= 0 {
            self.hit = Hit {
                contact: *c,
                speed,
                sign: if is_first { 1.0 } else { -1.0 },
                by: number as u16,
                by_object: true,
                initiated: self.hit.initiated,
            };
        }
    }

    /// `foot_material_update`: what it stands on
    unsafe fn stands_on(&mut self, contact: u16, foot: u16) {
        if self.is_climbing() {
            *self.ground = (*self.climb.ladder).material;
            return;
        }
        if *self.ground != NONE && material_at(*self.ground).is(material::PASSABLE) && !self.state.check_ground {
            return;
        }
        self.state.check_ground = false;
        let m = material_at(contact);
        if !m.is(material::PASSABLE) {
            *self.ground = foot;
        } else if m.is(material::HARMFUL) {
            self.harmful = contact;
        } else {
            *self.ground = contact;
        }
    }

    /// `InitContact`. People and mutants are not hurt by the level: `by_level`.
    unsafe fn meet(&mut self, c: *mut Meeting, collides: &mut bool, materials: [u16; 2], by_level: bool) {
        let shapes = (*c).geom.shapes;
        let is_first = [self.foot, self.feeler_transform, self.trunk_transform, self.head_transform].contains(&shapes[0]);
        let (mine, other) = if is_first { (shapes[0], shapes[1]) } else { (shapes[1], shapes[0]) };
        let index = materials[usize::from(is_first)];
        let m = material_at(index);
        let mut foot = own_data(self.foot).triangle_material;
        let settings = &*(*world()).settings;
        let meeting = super::character::Meeting {
            cfm: *settings.cfm,
            erp: *settings.erp,
            height: (*self.body).pos[1],
            part: if mine == self.foot {
                Part::Foot
            } else if mine == self.trunk_transform {
                Part::Body
            } else {
                Part::Other
            },
            first: is_first,
            collides: *collides,
            passable: m.is(material::PASSABLE),
            object: !dGeomGetBody(shapes[0]).is_null() && !dGeomGetBody(shapes[1]).is_null(),
            on_ladder: self.is_climbing(),
            head: shapes.contains(&self.head_transform),
        };
        let mut contact = Contact {
            normal: vector(&(*c).geom.normal),
            pos: vector(&(*c).geom.pos),
            depth: (*c).geom.depth,
            mu: (*c).friction,
            cfm: (*c).soft_cfm,
            erp: (*c).soft_erp,
        };
        let changed = |contact: &Contact| {
            set3(&mut (*c).geom.normal, contact.normal);
            (*c).geom.depth = contact.depth;
            (*c).friction = contact.mu;
            (*c).soft_cfm = contact.cfm;
            (*c).soft_erp = contact.erp;
        };
        let met = self.state.meet(&mut contact, &meeting);
        changed(&contact);
        match met {
            Met::Passes => {
                if by_level {
                    self.hits_level(c, m, is_first);
                }
                return self.stands_on(index, foot);
            }
            Met::Ignored => {
                *collides = false;
                return;
            }
            Met::Collides => {}
        }
        if meeting.object {
            self.hits_body(c, m, dGeomGetBody(other), is_first);
            if shapes.contains(&self.foot) {
                foot = (*data_of(other)).material;
            }
        }
        self.stands_on(index, foot);
        self.state.touch(&mut contact, &meeting);
        changed(&contact);
        if by_level {
            self.hits_level(c, m, is_first);
        }
    }

    /// The other character of a contact, if it is one
    unsafe fn other(&self, shape: *mut Geom) -> *mut Figure {
        character(shape)
    }

    /// `InitContact` of the player and of all others
    pub(super) unsafe fn touches(&mut self, c: *mut Meeting, collides: &mut bool, materials: [u16; 2]) {
        if self.is_player {
            self.meet_player(c, collides, materials);
        } else {
            self.meet_other(c, collides, materials);
        }
    }

    /// `PhTune`
    pub(super) unsafe fn before_step(f: *mut Figure) {
        (*f).tune();
        if (*f).is_player {
            (*f).tune_player();
        }
    }

    /// `Collide`
    pub(super) unsafe fn meet_all(f: *mut Figure) {
        (*f).harmful = NONE;
        collide((*f).object);
        let ground = *(*f).ground;
        if (*f).harmful == NONE && ground != NONE && material_at(ground).is(material::HARMFUL) {
            (*f).harmful = ground;
        }
    }

    /// `CPHActorCharacter::InitContact`
    unsafe fn meet_player(&mut self, c: *mut Meeting, collides: &mut bool, materials: [u16; 2]) {
        let shapes = (*c).geom.shapes;
        let outline = self.outlines.iter().map(|o| o.transform).find(|o| !o.is_null() && shapes.contains(o));
        stops_all(collides, materials);
        let Some(outline) = outline else { return self.meet(c, collides, materials, true) };
        self.state.side = true;
        (*c).friction = 0.0;
        if !*collides {
            return;
        }
        let is_first = shapes[0] == outline;
        // Something that is no character can be here too, if its material stops the player.
        let other = self.other(shapes[usize::from(is_first)]);
        if other.is_null() || (*other).movable {
            return;
        }
        let joint = dJointCreateContactSpecial(null_mut(), (*world()).contacts, c.cast()).cast();
        self.wake();
        islands::connect_joint(islands::active(addr_of_mut!((*self.object).island)), joint);
        if is_first {
            attach(joint, dGeomGetBody(shapes[0]), null_mut());
        } else {
            attach(joint, null_mut(), dGeomGetBody(shapes[1]));
        }
        *collides = false;
        self.state.friction *= 0.1;
    }

    /// `CPHAICharacter::InitContact`
    unsafe fn meet_other(&mut self, c: *mut Meeting, collides: &mut bool, materials: [u16; 2]) {
        stops_all(collides, materials);
        self.meet(c, collides, materials, false);
        if self.state.control || self.state.lost_control || self.state.jumping {
            (*c).friction = 0.0;
        }
        if (*c).geom.shapes.iter().all(|&shape| !self.other(shape).is_null()) {
            self.state.on_object = true;
            self.state.has_wall = false;
        }
    }

    /// `ChooseRestrictionType`: which outline of this player keeps a stalker away, by how large it is now
    unsafe fn choose_kind(&self, other: &mut Figure) {
        let small = self.outlines[Kind::StalkerSmall as usize].radius;
        match other.kind {
            Kind::StalkerSmall if other.object_radius > small => other.new_kind = Kind::Stalker,
            Kind::Stalker if other.object_radius < small => (other.kind, other.new_kind) = (Kind::StalkerSmall, Kind::StalkerSmall),
            _ => return,
        }
        self.wake();
    }

    /// `TryPosition`: goes there in steps of its own. Is it free of others all the way?
    ///
    /// In a step the character is changed from outside, so nothing here may hold a reference to it. The same in [`xr_rs_ph_figure_collide`]
    /// and [`xr_rs_ph_figure_change_kind`].
    pub(super) unsafe fn go(f: *mut Figure, to: Vec3, frame: f32) -> bool {
        let o = (*f).object;
        if (*f).state.jumping || (*f).state.jumps || touches(o) {
            return false;
        }
        let b = (*f).body;
        let here = || Vec3::new((*b).pos[0], (*b).pos[1] - (*f).state.radius, (*b).pos[2]);
        let from = here();
        let speed = vector(&(*b).speed);
        let way = to.sub(from);
        if is_zero(way.magnitude(), EPS_S) || is_zero(frame, EPS_S) {
            return true;
        }
        let steps = steps_to(way, (*f).state.radius, step_time());
        let gravity = dBodyGetGravityMode(b);
        dBodySetGravityMode(b, 0);
        for _ in 0..steps.count as u32 {
            (*f).set_speed(steps.speed);
            (*f).wake();
            if !step_free(o) {
                (*f).set_speed(speed);
                break;
            }
        }
        (*f).set_speed(steps.last_speed);
        (*f).wake();
        let is_free = step_free(o);
        dBodySetGravityMode(b, gravity);
        (*f).set_speed(speed);
        let now = here();
        (*f).put(now);
        (*f).last_move = now.sub(from).mul(1.0 / frame);
        (*f).between.step_place();
        (*f).between.step_place();
        if is_free {
            (*f).sleep();
        }
        (*f).hit.speed = 0.0;
        is_free
    }

    /// `CPHActorCharacter::Jump`
    unsafe fn jump_player(&mut self) {
        let climbs = self.is_climbing();
        if !self.exists || self.state.lost_control || self.slides() || !(self.state.ground_normal[1] > 0.5 || climbs) {
            return;
        }
        self.state.jumps = true;
        self.state.jump = if climbs {
            let Rungs { norm, side, .. } = *self.climb.ladder;
            let (normal, side) = (length_and_way(norm).1, length_and_way(side).1);
            ladder::jump_dir(self.state.accel, normal, side).mul(JUMP_UP / 2.0)
        } else {
            jump(vector(&(*self.body).speed), self.state.accel, self.state.jump_up)
        };
        self.wake();
    }
}

/// Some materials stop characters even if things go through them.
unsafe fn stops_all(collides: &mut bool, materials: [u16; 2]) {
    if materials.iter().any(|&m| {
        let m = ((*(*world()).game).material)(m);
        !m.is_null() && (*m).is(material::STOPS_CHARACTERS)
    }) {
        *collides = true;
    }
}

/// The character that a shape is part of, or null
unsafe fn character(shape: *mut Geom) -> *mut Figure {
    let data = data_of(shape);
    if data.is_null() || (*data).object.is_null() {
        null_mut()
    } else {
        figure_of((*data).object)
    }
}

/// `TestPathCallback`: the feeler of a character touches something.
unsafe extern "C-unwind" fn feels(collides: *mut bool, is_first: bool, c: *mut Meeting, _: *mut c_void, _: *mut c_void) {
    *collides = false;
    let object = (*data_of((*c).geom.shapes[usize::from(!is_first)])).object;
    (*figure_of(object)).state.side = true;
}

/// `RestrictorCallBack`: an outline of the player touches something. Only characters of its kind are kept away.
unsafe extern "C-unwind" fn keeps_away<const KIND: i32>(collides: *mut bool, is_first: bool, c: *mut Meeting, _: *mut c_void, _: *mut c_void) {
    *collides = false;
    let shapes = (*c).geom.shapes;
    if shapes.iter().any(|&shape| dGeomGetBody(shape).is_null()) {
        return;
    }
    let both = shapes.map(|shape| character(shape));
    if both.iter().any(|f| f.is_null()) {
        return;
    }
    let (player, other) = if is_first { (both[0], both[1]) } else { (both[1], both[0]) };
    if KIND == Kind::Stalker as i32 {
        (*player).choose_kind(&mut *other);
    }
    (*other).state.restricted = true;
    *collides = (*other).kind as i32 == KIND;
}

/// `restrictor_depth`: how deep somebody is in an outline of the player
static DEPTH: AtomicU32 = AtomicU32::new(0);

/// `TestRestrictorContactCallbackFun`
unsafe extern "C-unwind" fn measures(collides: *mut bool, is_first: bool, c: *mut Meeting, _: *mut c_void, _: *mut c_void) {
    let other = character((*c).geom.shapes[usize::from(is_first)]);
    if other.is_null() || !(*other).is_player {
        return;
    }
    let depth = (*c).geom.depth;
    if f32::from_bits(DEPTH.load(Relaxed)) < depth {
        DEPTH.store(depth.to_bits(), Relaxed);
    }
    *collides = true;
    (*c).friction = 0.0;
}

// ---- for whoever has a figure, in `walker.rs` ----

impl TryFrom<i32> for Kind {
    type Error = ();
    fn try_from(kind: i32) -> Result<Kind, ()> {
        [Kind::Stalker, Kind::StalkerSmall, Kind::Monster, Kind::None, Kind::Player].get(usize::try_from(kind).map_err(drop)?).copied().ok_or(())
    }
}

impl Figure {
    /// `SetRestrictionType`
    pub(super) fn set_kind(&mut self, kind: Kind) {
        (self.kind, self.new_kind) = (kind, kind);
    }

    /// `SetActorMovable`
    pub(super) fn set_movable(&mut self, on: bool) {
        self.movable = on;
    }

    /// `InjuriousMaterialIDX`
    pub(super) fn harmful_ground(&self) -> u16 {
        self.harmful
    }

    pub(super) fn ladder_state(&self) -> State {
        self.climb.state
    }

    /// Whoever has the ladder goes.
    pub(super) unsafe fn forget_ladder_of(&mut self, holder: *mut c_void) {
        if !holder.is_null() && self.climb.ladder.as_ref().is_some_and(|ladder| ladder.holder == holder) {
            (self.climb.state, self.climb.ladder) = (State::NoLadder, null());
        }
    }

    /// `collision_enable`, `collision_disable`
    pub(super) unsafe fn collide(&self, on: bool) {
        ((*(*world()).game).enter)((*self.object).game, on);
        (*self.object).set(flag::COLLIDES_NOT, !on);
    }

    /// Whose number hit it hardest: none if it was the level, and none inside if nobody has that
    pub(super) fn hit_by(&self) -> Option<Option<u16>> {
        self.hit.by_object.then(|| (self.hit.by != NONE).then_some(self.hit.by))
    }

    /// Where it was hit, and which way
    pub(super) unsafe fn hit_from(&self) -> (Vec3, Vec3) {
        (vector(&self.hit.contact.geom.pos), vector(&self.hit.contact.geom.normal).mul(self.hit.sign))
    }

    /// `SetInitiated`, `GetAndResetInitiated`: that somebody made it hit this. It returns whether that was so before.
    pub(super) fn is_by_somebody(&mut self, now: bool) -> bool {
        core::mem::replace(&mut self.hit.initiated, now)
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_figure.h ----------------------------------------------

/// The memory of a character. `game` must stay.
pub(crate) unsafe fn xr_rs_ph_figure_init(
    f: *mut Figure,
    object: *mut Object,
    face: *mut c_void,
    game: *const Game,
    is_player: bool,
    limits: &RestLimits,
) {
    f.cast::<u8>().write_bytes(0, size_of::<Figure>());
    addr_of_mut!((*f).rest).write(Rest::new(limits, false));
    addr_of_mut!((*f).between).write(Between::NEW);
    let f = &mut *f;
    (f.object, f.face, f.game, f.is_player) = (object, face, game, is_player);
    Object::become_kind(object, kinds::Kind::Figure, addr_of_mut!(*f).cast());
    f.state.friction = 1.0;
    f.state.lost_control = true;
    f.state.lost_ground = true;
    f.state.max_speed = 5.0;
    f.state.jump_up = 6.0;
    f.state.damage_factor = 1.0;
    f.state.check_ground = true;
    f.mass = 70.0;
    f.object_radius = -1.0;
    f.movable = true;
    let kind = if is_player { Kind::Player } else { Kind::None };
    (f.kind, f.new_kind) = (kind, kind);
    (f.own_ground, f.harmful, f.slippery, f.found) = (NONE, NONE, NONE, NONE);
    f.ground = &mut f.own_ground;
    (f.created_at, f.push_ends) = (u64::MAX, u64::MAX);
    f.climb.state = State::NoLadder;
    f.hit.by = NONE;
    for outline in &mut f.outlines {
        outline.radius = 0.1;
    }
}

/// `Create`, up to its place in the grid of all objects. `on_level`: told of each contact with the level
pub(crate) unsafe fn xr_rs_ph_figure_make(f: &mut Figure, size: &Vec3, on_level: Option<LevelCallback>) {
    f.make(*size, on_level);
}

/// The outlines of the player
pub(crate) unsafe fn xr_rs_ph_figure_make_outlines(f: &mut Figure, height: f32) {
    let callbacks: [Callback; 3] = [keeps_away::<0>, keeps_away::<1>, keeps_away::<2>];
    for (i, callback) in callbacks.into_iter().enumerate() {
        let shape = dCreateCylinder(null_mut(), f.outlines[i].radius, height);
        dGeomSetPosition(shape, 0.0, height / 2.0, 0.0);
        let transform = f.hold(shape);
        dGeomSetBody(transform, f.body);
        dSpaceAdd(f.space, transform);
        let data = own_data(shape);
        data.collides_with_level = false;
        data.others[0] = f.owner;
        dGeomUserDataSetObjectContactCallback(shape, Some(callback));
        (f.outlines[i].shape, f.outlines[i].transform) = (shape, transform);
    }
}

pub(crate) unsafe fn xr_rs_ph_figure_set_outline(f: &mut Figure, kind: Kind, radius: f32) {
    let outline = &mut f.outlines[kind as usize];
    outline.radius = radius;
    if !outline.shape.is_null() {
        (*outline.shape.cast::<Simple>()).size[0] = radius;
    }
}

/// `Destroy`, after it has left the grid
pub(crate) unsafe fn xr_rs_ph_figure_destroy(f: &mut Figure) {
    f.destroy();
}

pub(crate) unsafe fn xr_rs_ph_figure_set_mass(f: &mut Figure, mass: f32) {
    f.mass = mass;
    if f.exists {
        let mut m = mass::sphere(1.0, 1_000_000.0 / 2.0);
        mass::adjust(&mut m, mass);
        dBodySetMass(f.body, &m);
    }
}

/// `SetPhysicsRefObject`
pub(crate) unsafe fn xr_rs_ph_figure_set_owner(f: &mut Figure, owner: *mut c_void) {
    f.set_owner(owner);
}

pub(crate) unsafe fn xr_rs_ph_figure_set_material(f: &mut Figure, material: u16) {
    if f.exists {
        for shape in [f.trunk, f.foot, f.feeler, f.head].into_iter().chain(f.outlines.iter().map(|o| o.shape)) {
            if !shape.is_null() {
                own_data(shape).material = material;
            }
        }
    }
}

/// `SetObjectContactCallback`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_figure_set_callback(f: &mut Figure, callback: Option<Callback>) {
    f.set_callback(callback);
}

/// `SetObjectContactCallbackData`
pub(crate) unsafe fn xr_rs_ph_figure_set_callback_data(f: &mut Figure, data: *mut c_void) {
    for shape in f.touched() {
        own_data(shape).callback_data = data;
    }
}

/// `SetStaticContactCallBack`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_figure_set_level_callback(f: &mut Figure, callback: Option<LevelCallback>) {
    if f.exists {
        for shape in f.touched() {
            own_data(shape).callback = callback;
        }
    }
}

/// `SwitchInInitContact`, `SwitchOFFInitContact`: whether it looks at its contacts itself
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_figure_look_at_contacts(f: &mut Figure, on: bool) {
    let object = if on { (*f.object).game } else { null_mut() };
    for shape in f.touched() {
        own_data(shape).object = object;
    }
    if !on {
        f.state.lost_control = true;
        f.state.any_contact = false;
        f.state.contact = false;
        f.state.check_ground = true;
        f.state.on_ground = false;
        f.state.has_ground = false;
    }
}

/// `Enable`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_figure_wake(f: &Figure) {
    f.wake();
}

pub(crate) unsafe fn xr_rs_ph_figure_look_down(f: &mut Figure) {
    f.look_down();
}

pub(crate) unsafe fn xr_rs_ph_figure_bone_near_hit(f: &Figure, bones: &Bones) -> u16 {
    f.bone_near_hit(bones)
}

/// `ApplyForce`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_figure_add_force(f: &Figure, force: &Vec3) {
    f.add_force(*force);
}

/// `fix_body_rotation`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_figure_straighten(f: &Figure) {
    if !f.body.is_null() {
        f.straighten();
    }
}

/// `ChooseRestrictionType` for a stalker
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_figure_choose_kind(player: &Figure, f: &mut Figure) {
    player.choose_kind(f);
}

/// `UpdateRestrictionType`: it becomes what it wants to be (`new_kind`), if the player can be pushed away far enough. Else it does not
/// want it any more.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_figure_change_kind(f: *mut Figure, player: *mut Figure) -> bool {
    const FREE: f32 = 0.05;
    let depth = || f32::from_bits(DEPTH.load(Relaxed));
    let forget = || DEPTH.store(0, Relaxed);
    if (*f).kind == (*f).new_kind {
        return true;
    }
    let w = world();
    (*player).wake();
    (*f).wake();
    forget();
    xr_rs_ph_world_freeze(w, true);
    let old = addr_of_mut!((*f).kind).replace((*f).new_kind);
    for shape in (*f).touched() {
        dGeomUserDataAddObjectContactCallback(shape, Some(measures));
    }
    xr_rs_ph_object_freeze((*f).object, false);
    xr_rs_ph_world_touch(w);
    xr_rs_ph_figure_look_at_contacts(&mut *player, false);
    let mut is_free = depth() < FREE;
    if !is_free {
        let steps = 2 * crate::math::scalar::i_ceil(depth() / FREE) as u16;
        for _ in 0..steps {
            forget();
            (*player).wake();
            (*f).wake();
            xr_rs_ph_world_step(w);
            is_free = depth() < FREE;
            if is_free {
                break;
            }
        }
    }
    if (*f).exists {
        for shape in (*f).touched() {
            dGeomUserDataRemoveObjectContactCallback(shape, Some(measures));
        }
    }
    xr_rs_ph_figure_look_at_contacts(&mut *player, true);
    xr_rs_ph_world_freeze(w, false);
    if !is_free {
        (*f).new_kind = old;
    }
    is_free
}

/// `SetElevator`: a ladder is near. The nearest one counts.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_figure_near_ladder(f: &mut Figure, ladder: *const Rungs) {
    const NEAR: f32 = 1.5;
    let distance = |ladder: *const Rungs| (*ladder).distance(&f.on_ladder());
    let dist = distance(ladder);
    let old = f.climb.ladder;
    if old == ladder || dist > NEAR || !old.is_null() && distance(old) < dist {
        return;
    }
    f.switch(State::None);
    f.climb.ladder = ladder;
}

/// `GroundNormal`
pub(crate) unsafe fn xr_rs_ph_figure_ground(f: &Figure, out: *mut Vec3) {
    if !f.is_climbing() {
        *out = vector(&f.state.ground_normal);
    } else if !f.climb.ladder.is_null() {
        *out = length_and_way((*f.climb.ladder).norm).1;
    }
}

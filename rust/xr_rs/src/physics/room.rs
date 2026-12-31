//! Room for a body that appears, or for somebody who stands up: `CPHActivationShape`, `ActivateBoxDynamic`.
//!
//! The rest of the world stands still while a shape grows and pushes away what is there, or is pushed. If it is still too deep in something
//! at the end, there is no room. The C interface is `src/xrPhysics/xr_rs_ph_holders.h`.

#![allow(clippy::missing_safety_doc)] // All of it works on characters, objects and the one world.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::breaking::Matrix3;
use super::contacts::{forget_body, material, Material, Meeting};
use super::elements::{fit_box, fit_shape, press, Press, PressPars};
use super::figure::*;
use super::holders::holders;
use super::islands::add_body;
use super::kinds::Kind;
use super::movement::{limit, limit_box_speed};
use super::objects::{xr_rs_ph_object_freeze, xr_rs_ph_object_sleep, xr_rs_ph_object_wake, xr_rs_ph_updated_set, Object, Own, Updated};
use super::ode::bodies::*;
use super::ode::making::{dBodyCreate, dBodyDestroy};
use super::ode::mass;
use super::ode::objects::Body;
use super::ode::shapes::*;
use super::ode::spaces::Geom;
use super::ode::step::{array, dxStepBody, vector};
use super::parts::{ode_matrix, MOST_SPEED, MOST_TURN};
use super::shapes::{dGeomCreateUserData, dGeomDestroyUserData, dGeomUserDataSetObjectContactCallback, data_of, own_data, Callback, LevelCallback};
use super::shells::xr_rs_ph_shell_enable;
use super::world::{world, xr_rs_ph_world_cut_velocity, xr_rs_ph_world_freeze, xr_rs_ph_world_step, xr_rs_ph_world_touch};
use crate::math::scalar::is_valid;
use crate::math::{Matrix, Vec3};
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null_mut};

/// What the contacts of something that looks for room have shown. The world has it: there is one search at a time.
pub(super) struct Search {
    /// How deep it is in something
    depth: f32,
    /// Of a character: what else its contacts are told to
    callback: Option<Callback>,
}

impl Search {
    pub(super) const NEW: Search = Search { depth: 0.0, callback: None };

    fn find(&mut self, depth: f32) {
        if depth > self.depth {
            self.depth = depth;
        }
    }
}

unsafe fn search<'a>() -> &'a mut Search {
    &mut (*world()).search
}

unsafe fn step_time() -> f32 {
    *(*(*world()).settings).step
}

unsafe fn is_solid(materials: [*mut c_void; 2]) -> bool {
    materials.iter().all(|m| !(*m.cast::<Material>()).is(material::PASSABLE))
}

// ---- a shape that appears ----

/// `XrRsPhRoom`, which a `CPHActivationShape` has
#[repr(C)]
pub struct Room {
    object: *mut Object,
    pub(super) body: *mut Body,
    pub(super) shape: *mut Geom,
    /// It does not turn.
    turn: Matrix3,
    safe_place: [f32; 3],
    safe_speed: [f32; 3],
}

const _: () = assert!(size_of::<Room>() == 96);

/// `CSafeVector3::new_val`: a number that is none becomes the one before it.
fn keep_valid(now: Vec3, safe: &mut [f32; 3]) -> Vec3 {
    for (safe, now) in safe.iter_mut().zip(array(now)) {
        if is_valid(now) {
            *safe = now;
        }
    }
    vector(&*safe)
}

impl Room {
    /// `PhDataUpdate`, `CSafeFixedRotationState::new_state`
    pub(super) unsafe fn update(&mut self) {
        let b = self.body;
        dBodySetRotation(b, &self.turn);
        dBodySetAngularVel(b, 0.0, 0.0, 0.0);
        let place = keep_valid(vector(&(*b).pos), &mut self.safe_place);
        dBodySetPosition(b, place.x, place.y, place.z);
        let speed = keep_valid(vector(&(*b).speed), &mut self.safe_speed);
        dBodySetLinearVel(b, speed.x, speed.y, speed.z);
    }

    /// `CutVelocity`: what is taken away still moves it.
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

    unsafe fn size(&self) -> Vec3 {
        let mut size = [0.0; 3];
        dGeomBoxGetLengths(self.shape.cast(), &mut size);
        vector(&size)
    }
}

/// `GetMaxDepthCallback`: before it grows, all contacts count.
unsafe extern "C-unwind" fn adds_depth(collides: *mut bool, _: bool, c: *mut Meeting, first: *mut c_void, second: *mut c_void) {
    if *collides && is_solid([first, second]) {
        search().depth += (*c).geom.depth;
    }
}

/// `ActivateTestDepthCallback`: the deepest one counts, and all of them are hard and smooth.
unsafe extern "C-unwind" fn finds_depth(collides: *mut bool, _: bool, c: *mut Meeting, first: *mut c_void, second: *mut c_void) {
    if *collides && is_solid([first, second]) {
        search().find((*c).geom.depth);
        (*c).friction *= 0.0;
        (*c).soft_cfm = 1.0e-10;
        (*c).soft_erp = 1.0;
    }
}

pub(crate) unsafe fn xr_rs_ph_room_init(r: *mut Room, object: *mut Object) {
    let turn = ode_matrix(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
    r.write(Room { object, body: null_mut(), shape: null_mut(), turn, safe_place: [0.0; 3], safe_speed: [0.0; 3] });
    Object::become_kind(object, Kind::Room, r.cast());
}

/// `Create`. The object is not in the grid of all objects yet.
pub(crate) unsafe fn xr_rs_ph_room_begin(r: &mut Room, place: &Vec3, size: &Vec3, holder: *mut c_void) {
    assert!([place, size].iter().all(|v| is_valid(v.x) && is_valid(v.y) && is_valid(v.z)), "a body appears nowhere");
    let body = dBodyCreate(null_mut());
    let mut m = mass::sphere(1.0, 100_000.0);
    mass::adjust(&mut m, 1.0);
    dBodySetMass(body, &m);
    let shape = dCreateBox(null_mut(), size.x, size.y, size.z);
    dGeomCreateUserData(shape);
    dGeomUserDataSetObjectContactCallback(shape, Some(finds_depth));
    own_data(shape).others[0] = holder;
    dGeomSetBody(shape, body);
    dBodySetPosition(body, place.x, place.y, place.z);
    add_body(addr_of_mut!((*r.object).island), body);
    dBodyEnable(body);
    (r.body, r.shape, r.turn) = (body, shape, (*body).r);
    r.update();
}

/// `Destroy`. The object has left the grid.
pub(crate) unsafe fn xr_rs_ph_room_end(r: &mut Room) {
    xr_rs_ph_object_sleep(r.object);
    dGeomDestroyUserData(r.shape);
    dGeomDestroy(r.shape);
    forget_body(r.body);
    dBodyDestroy(r.body);
    (r.shape, r.body) = (null_mut(), null_mut());
}

/// `set_rotation`
pub(crate) unsafe fn xr_rs_ph_room_turn(r: &mut Room, pose: &Matrix) {
    r.turn = ode_matrix(pose.i, pose.j, pose.k);
    dBodySetRotation(r.body, &r.turn);
}

pub(crate) unsafe fn xr_rs_ph_room_size(r: &Room, out: *mut Vec3) {
    *out = r.size();
}

/// `Activate`: grows to `size` in some steps. Is there room? `speeds`: whether to remember the speeds of all others, or to give them back
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_room_find(
    r: *mut Room,
    size: &Vec3,
    steps: u16,
    turn: f32,
    stays_frozen: bool,
    speeds: unsafe extern "C-unwind" fn(bool),
) -> bool {
    /// This deep is no matter.
    const DEEP: f32 = 0.01;
    let (w, object, shape) = (world(), (*r).object, (*r).shape);
    xr_rs_ph_object_wake(object);
    xr_rs_ph_world_freeze(w, true);
    xr_rs_ph_object_freeze(object, false);
    search().depth = 0.0;
    dGeomUserDataSetObjectContactCallback(shape, Some(adds_depth));
    xr_rs_ph_world_touch(w);
    let count = f32::from(steps);
    let (most_speed, most_turn) = fit_shape(search().depth, *size, count, turn, step_time(), (MOST_SPEED, MOST_TURN));
    dGeomUserDataSetObjectContactCallback(shape, Some(finds_depth));

    let mut now = (*r).size();
    let each = size.sub(now).mul(1.0 / count);
    speeds(true);
    let mut fits = false;
    for _ in 0..steps {
        now = now.add(each);
        dGeomBoxSetLengths(shape.cast(), now.x, now.y, now.z);
        // 10 times 15 steps
        fits = false;
        for _ in 0..150 {
            search().depth = 0.0;
            xr_rs_ph_world_step(w);
            xr_rs_ph_world_cut_velocity(w, most_speed, most_turn);
            if search().depth < DEEP {
                fits = true;
                break;
            }
        }
    }
    speeds(false);
    if !stays_frozen {
        xr_rs_ph_world_freeze(w, false);
    }
    fits
}

// ---- somebody who gets another box ----

/// `CVelocityLimiter`: how fast somebody may move while they grow
struct Limiter {
    updated: Updated,
    pub(super) body: *mut Body,
    most: f32,
    safe_speed: Vec3,
    safe_place: Vec3,
}

static LIMITER: Own =
    Own { tune: |l| unsafe { _ = (*l.cast::<Limiter>()).limit() }, update: |l| unsafe { (*l.cast::<Limiter>()).update() }, forget: |_, _| {} };

fn is_valid3(v: Vec3) -> bool {
    is_valid(v.x) && is_valid(v.y) && is_valid(v.z)
}

impl Limiter {
    unsafe fn new(body: *mut Body, most: f32) -> Box<Limiter> {
        let mut l =
            Box::new(Limiter { updated: Updated::of(&LIMITER), body, most, safe_speed: vector(&(*body).speed), safe_place: vector(&(*body).pos) });
        l.updated.game = addr_of_mut!(*l).cast();
        xr_rs_ph_updated_set(&mut l.updated, true);
        l
    }

    /// `VelocityLimit`: whether it was too fast
    unsafe fn limit(&self) -> bool {
        let speed = vector(&(*self.body).speed);
        let (speed, is_limited) = if is_valid3(speed) { limit_box_speed(speed, self.most, self.most) } else { (self.safe_speed, true) };
        dBodySetLinearVel(self.body, speed.x, speed.y, speed.z);
        is_limited
    }

    /// `PhDataUpdate`
    unsafe fn update(&mut self) {
        let step = step_time();
        let is_limited = self.limit();
        let speed = vector(&(*self.body).speed);
        let mut place = vector(&(*self.body).pos);
        if is_limited {
            place = self.safe_place.add(speed.mul(step));
        }
        let is_lost = !is_valid3(place);
        if is_lost {
            place = self.safe_place.sub(self.safe_speed.mul(step));
        }
        if is_limited || is_lost {
            dBodySetPosition(self.body, place.x, place.y, place.z);
        }
        (self.safe_place, self.safe_speed) = (vector(&(*self.body).pos), speed);
    }
}

impl Drop for Limiter {
    fn drop(&mut self) {
        // SAFETY: the world outlives it.
        unsafe { xr_rs_ph_updated_set(&mut self.updated, false) };
    }
}

/// `TTestDepthCallback`: where a character is deep in something, both are pushed apart. The `FOOT` stands on something, so a bit does not
/// count.
unsafe extern "C-unwind" fn presses<const FOOT: bool>(collides: *mut bool, is_first: bool, c: *mut Meeting, first: *mut c_void, second: *mut c_void) {
    if let Some(callback) = search().callback {
        callback(collides, is_first, c, first, second);
    }
    if !*collides || !is_solid([first, second]) {
        return;
    }
    let (friction, allowed) = if FOOT { (0.3, 0.05) } else { (0.0, 0.0) };
    let (friction, depth, deep, what) = press((*c).friction, (*c).geom.depth, &PressPars { friction, allowed, push: 0.3, soft: 0.0, most: 0.2 });
    search().find(deep);
    (*c).friction = friction;
    match what {
        Press::Leave => {}
        Press::Soften => {
            // The C++ took a hundred-thousandth of `world_cfm`, but when the program started, and `MovementBoxDynamicActivate.cpp` was
            // linked before `Physics.cpp`, which sets that. So it was 0.
            (*c).soft_cfm = 0.0;
            (*c).soft_erp = 1.0;
        }
        Press::Push => {
            let force = 10.0 * (*world()).gravity;
            let shapes = (*c).geom.shapes;
            let push = vector(&(*c).geom.normal).mul(force);
            for (shape, push) in shapes.into_iter().zip([push, push.neg()]) {
                let body = dGeomGetBody(shape);
                if !body.is_null() {
                    dBodyAddForce(body, push.x, push.y, push.z);
                }
            }
            for shape in shapes {
                let Some(data) = data_of(shape).as_ref() else { continue };
                if !data.others[0].is_null() {
                    if let Some(shell) = (holders().shell)(data.others[0].cast()).as_ref() {
                        xr_rs_ph_shell_enable(shell);
                    }
                }
            }
            *collides = false;
        }
    }
    (*c).geom.depth = depth;
}

/// Somebody gets another box, such as one to stand up.
pub(super) struct Fit {
    /// How much larger they get
    pub size: f32,
    /// This deep is no matter.
    pub deep: f32,
    pub tries: i32,
    pub steps: i32,
    /// What it tells its contacts with the level to afterwards
    pub on_level: Option<LevelCallback>,
}

/// `ActivateBoxDynamic`: did they fit? `stand`: they stand still. `grow` gives them a box between that of now, 0, and the new one, 1.
pub(super) unsafe fn fit(f: *mut Figure, q: &Fit, stand: &dyn Fn(), grow: &dyn Fn(f32)) -> bool {
    let (w, object) = (world(), (*f).object);
    xr_rs_ph_object_wake(object);
    xr_rs_ph_world_freeze(w, true);
    xr_rs_ph_object_freeze(object, false);
    let callback = (*f).callback;
    *search() = Search { depth: 0.0, callback };
    xr_rs_ph_figure_set_callback(&mut *f, Some(presses::<false>));
    dGeomUserDataSetObjectContactCallback((*f).foot, Some(presses::<true>));

    let (tries, steps) = (q.tries as f32, q.steps as f32);
    let [most, most_turn, most_others] = fit_box(q.size, tries, steps, step_time());
    let body = (*f).body;
    dBodySetForce(body, 0.0, 0.0, 0.0);
    dBodySetLinearVel(body, 0.0, 0.0, 0.0);
    stand();
    let mut limiter = Limiter::new(body, most);
    xr_rs_ph_figure_look_at_contacts(&mut *f, false);
    xr_rs_ph_figure_set_level_callback(&mut *f, None);

    // A step, after which nobody is fast
    let prepare = || {
        stand();
        xr_rs_ph_figure_wake(&*f);
        xr_rs_ph_figure_add_force(&*f, &Vec3::new(0.0, (*w).gravity * (*f).mass, 0.0));
    };
    let share = tries * steps / 5.0;
    limiter.most *= share;
    for _ in 0..30 {
        prepare();
        search().depth = 0.0;
        xr_rs_ph_world_step(w);
        if search().depth < q.deep {
            break;
        }
        xr_rs_ph_world_cut_velocity(w, most_others, most_turn);
    }
    limiter.most /= share;

    let per_step = 1.0 / steps;
    let fits_after = |step: i32| {
        grow(per_step * (1 + step) as f32);
        (0..q.tries).any(|_| {
            search().depth = 0.0;
            prepare();
            xr_rs_ph_world_step(w);
            xr_rs_ph_world_cut_velocity(w, most_others, most_turn);
            search().depth < q.deep
        })
    };
    let fits = q.steps > 0 && (0..q.steps).all(fits_after);

    xr_rs_ph_figure_look_at_contacts(&mut *f, true);
    xr_rs_ph_figure_set_level_callback(&mut *f, q.on_level);
    drop(limiter);
    xr_rs_ph_world_freeze(w, false);
    xr_rs_ph_figure_set_callback(&mut *f, callback);
    search().callback = None;
    fits
}

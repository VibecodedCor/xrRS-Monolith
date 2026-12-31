//! What the game knows of whoever has shapes in the world (`IPhysicsShellHolder`), and what happens to them when something hits them:
//! `DamageReceiverCollisionCallback`, `BreakableObjectCollisionCallback`.
//!
//! The C interface of this file and of [`super::carrying`], [`super::room`] and [`super::camera`] is `src/xrPhysics/xr_rs_ph_holders.h`.

#![allow(clippy::missing_safety_doc)] // All of it works on objects of the game and on ODE's shapes.

use super::bodies::{crash_energy, hit_energy};
use super::carrying::Capture;
use super::contacts::{material, Material, Meeting};
use super::kinds::figure_of;
use super::ode::objects::Body;
use super::ode::shapes::{dGeomGetBody, dGeomGetPosition};
use super::ode::step::vector;
use super::shapes::data_of;
use super::shells::Shell;
use crate::math::scalar::is_zero;
use crate::math::{Matrix, Vec3, EPS_S};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};

/// `IPhysicsShellHolder`
pub enum Holder {}

/// `XrRsPhHolders`: exceptions of scripts may come out of all of them.
#[repr(C)]
pub struct Holders {
    pub(crate) number: unsafe extern "C-unwind" fn(*mut Holder) -> u16,
    pub(crate) pose: unsafe extern "C-unwind" fn(*mut Holder) -> *const Matrix,
    /// Null if it has none
    pub(crate) shell: unsafe extern "C-unwind" fn(*mut Holder) -> *mut Shell,
    /// Whose shell this is. It is one that C++ knows.
    pub(crate) owner: unsafe extern "C-unwind" fn(*mut c_void) -> *mut Holder,
    /// It is about to go.
    pub(crate) leaves: unsafe extern "C-unwind" fn(*mut Holder) -> bool,
    pub(crate) is_player: unsafe extern "C-unwind" fn(*mut Holder) -> bool,
    pub(crate) is_stalker: unsafe extern "C-unwind" fn(*mut Holder) -> bool,
    /// What it carries, or null
    pub(crate) capture: unsafe extern "C-unwind" fn(*mut Holder) -> *mut Capture,
    pub(crate) hide_weapons: unsafe extern "C-unwind" fn(*mut Holder, bool),
    /// Whether what moves it collides
    pub(crate) collides: unsafe extern "C-unwind" fn(*mut Holder, bool),
    /// `ICollisionDamageReceiver`: does it take harm when it runs into something?
    pub(crate) can_break: unsafe extern "C-unwind" fn(*mut Holder) -> bool,
    /// It has hit somebody, and may change by how much that hurts.
    pub(crate) bounces: unsafe extern "C-unwind" fn(*mut Holder, *mut f32),
    /// Tells it if it can break: by whom, which bone, how hard, the direction and where
    pub(crate) hit: unsafe extern "C-unwind" fn(*mut Holder, u16, u16, f32, *const Vec3, *mut Vec3),
    /// `ObjectProcessingActivate`: it begins to move. Or `ObjectProcessingDeactivate`, `ObjectSpatialMove`: it has come to rest.
    pub(crate) moves: unsafe extern "C-unwind" fn(*mut Holder, bool),
    /// `on_physics_disable`
    pub(crate) falls_asleep: unsafe extern "C-unwind" fn(*mut Holder),
    /// `enable_notificate`: something has touched what is still.
    pub(crate) touched: unsafe extern "C-unwind" fn(*mut Holder),
}

static HOLDERS: AtomicPtr<Holders> = AtomicPtr::new(null_mut());

pub(super) fn holders() -> &'static Holders {
    // SAFETY: C++ gives it once, before anything can ask, and it stays.
    unsafe { HOLDERS.load(Relaxed).as_ref() }.expect("the game has not said how to ask it")
}

/// `holders` must stay.
#[no_mangle]
pub extern "C" fn xr_rs_ph_know_holders(holders: *mut Holders) {
    HOLDERS.store(holders, Relaxed);
}

/// `E_NlS`
unsafe fn energy_against(b: *const Body, normal: Vec3, sign: f32) -> f32 {
    hit_energy(vector(&(*b).speed), (*b).mass.mass, normal, sign)
}

/// `E_NL`: what a contact costs. One of the bodies may be null: the level.
unsafe fn energy(first: *const Body, second: *const Body, normal: Vec3) -> f32 {
    match (first.as_ref(), second.as_ref()) {
        (Some(a), Some(b)) => crash_energy(vector(&a.speed), a.mass.mass, vector(&b.speed), b.mass.mass, normal),
        (Some(_), None) => energy_against(first, normal, 1.0),
        _ => energy_against(second, normal, -1.0),
    }
}

/// `DamageReceiverCollisionCallback`: tells the owner of the first shape, if `is_first`, else that of the second
pub(crate) unsafe fn xr_rs_ph_hurts(is_first: bool, c: &Meeting, materials: &[&Material; 2]) {
    if materials.iter().any(|m| m.is(material::PASSABLE)) {
        return;
    }
    let ask = holders();
    let (own, other) = if is_first { (0, 1) } else { (1, 0) };
    let shapes = c.geom.shapes;
    let bodies = shapes.map(|shape| dGeomGetBody(shape));
    let data = shapes.map(|shape| data_of(shape));
    let by = data[other].as_ref().map_or(null_mut(), |d| d.others[0]).cast::<Holder>();
    let number = if by.is_null() { u16::MAX } else { (ask.number)(by) };

    let whom = (*data[own]).others[0].cast::<Holder>();
    if whom.is_null() || !(ask.can_break)(whom) {
        return;
    }
    let mut hardness = materials[other].damage;
    if !by.is_null() {
        let object = (*data[other]).object;
        if !figure_of(object).is_null() {
            (ask.bounces)(by, &mut hardness);
        }
    }
    let normal = vector(&c.geom.normal);
    let energy = energy(bodies[0], bodies[1], normal);
    let sum = materials[own].damage + hardness;
    if is_zero(sum, EPS_S) {
        return;
    }
    let mut at = vector(&c.geom.pos).sub(vector(&*dGeomGetPosition(shapes[own])));
    (ask.hit)(whom, number, (*data[own]).bone, energy * hardness / sum, &normal, &mut at);
}

/// `BreakableObjectCollisionCallback`: the same for something that does not move. It has the first shape, if `is_first`, else the second.
pub(crate) unsafe fn xr_rs_ph_hurts_fixed(is_first: bool, c: &Meeting) {
    let shapes = c.geom.shapes;
    let data = shapes.map(|shape| data_of(shape));
    if data[0].is_null() || data[1].is_null() {
        return;
    }
    let (own, other, sign) = if is_first { (0, 1, -1.0) } else { (1, 0, 1.0) };
    let whom = (*data[own]).others[0].cast::<Holder>();
    let ask = holders();
    if whom.is_null() || !(ask.can_break)(whom) {
        return;
    }
    let normal = vector(&c.geom.normal);
    let energy = energy_against(dGeomGetBody(shapes[other]), normal, sign);
    let dir = Vec3::new(-normal.x * sign, -normal.y * sign, -normal.z * sign);
    (ask.hit)(whom, u16::MAX, u16::MAX, energy, &dir, &mut vector(&c.geom.pos));
}

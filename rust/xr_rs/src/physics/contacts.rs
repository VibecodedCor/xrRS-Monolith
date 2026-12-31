//! What happens where two shapes touch (`Physics.cpp`): contacts become joints of ODE for one step, by the materials of
//! both, and whoever has something to say about it is asked. Also `CPHContactBodyEffector`: water, bushes and the like slow
//! down what is in them.

#![allow(clippy::missing_safety_doc)] // All of it works on ODE's shapes and on objects of C++ that they lead to.

use super::bodies::{contact_surface, drag, Touch};
use super::islands::{self, Island};
use super::kinds::{is_near, object_of, touches, wake_up};
use super::objects::{flag, Object};
use super::ode::bodies::{attach, dBodyAddForce};
use super::ode::joints::dJointCreateContact;
use super::ode::objects::{Body, Feedback};
use super::ode::shapes::{dCollide, dGeomGetBody, dGeomGetClass};
use super::ode::spaces::{Geom, LEVEL};
use super::shapes::{call_back, data_of, ShapeData};
use super::tri_collider::Contact;
use super::world::world;
use crate::cdb::Tri;
use crate::math::{scalar, Vec3};
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null_mut};

// ---- memory for one step ----

/// `CBlockAllocator`: things that all go at once. The memory stays and does not move.
pub(super) struct Blocks<T> {
    blocks: Vec<Box<[T; BLOCK]>>,
    used: usize,
}

const BLOCK: usize = 128;

impl<T> Default for Blocks<T> {
    fn default() -> Self {
        Blocks { blocks: Vec::new(), used: 0 }
    }
}

impl<T> Blocks<T> {
    /// A new one holds only zeros, and one that was used before still what was in it.
    ///
    /// # Safety
    /// `T` may be all zeros.
    unsafe fn add(&mut self) -> *mut T {
        let at = self.used;
        self.used += 1;
        if at / BLOCK == self.blocks.len() {
            self.blocks.push(Box::new(std::mem::zeroed()));
        }
        &mut self.blocks[at / BLOCK][at % BLOCK]
    }

    pub(super) fn empty(&mut self) {
        self.used = 0;
    }
}

// ---- what the game has ----

/// `SGameMtl`, as far as it matters here
#[repr(C)]
pub struct Material {
    id: i32,
    names: [usize; 4], // two `shared_str`, 16 bytes each
    flags: u32,
    friction: f32,
    damping: f32,
    spring: f32,
    bounce_from: f32,
    bouncing: f32,
    /// 1: nothing slows down.
    flotation: f32,
    /// `fShootFactor`, `fShootFactorMP`
    pub(super) shoot: [f32; 2],
    /// `fBounceDamageFactor`: how much it hurts
    pub(super) damage: f32,
    harm: f32,
    /// `fVisTransparencyFactor`
    pub(super) lets_see: f32,
}

/// The flags of [`Material`]
pub(super) mod material {
    pub const BOUNCEABLE: u32 = 1 << 2;
    pub const PASSABLE: u32 = 1 << 7;
    pub const LIQUID: u32 = 1 << 9;
    /// Characters cannot go through it, though others may.
    pub const STOPS_CHARACTERS: u32 = 1 << 12;
    pub const HARMFUL: u32 = 1 << 28;
    pub const SLOWS: u32 = 1 << 31;
}

impl Material {
    pub(super) fn is(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
    /// Its first name
    pub(super) unsafe fn name(&self) -> *const core::ffi::c_char {
        (*self.names.as_ptr().cast::<crate::configs::SharedStr>()).c_str().unwrap_or_default().as_ptr()
    }
    pub(super) fn for_damage(&self) -> super::character::Material {
        super::character::Material { friction: self.friction, damage: self.damage, passable: self.is(material::PASSABLE) }
    }
    fn touch(&self) -> Touch {
        Touch {
            spring: self.spring,
            damping: self.damping,
            friction: self.friction,
            bounce_from: self.bounce_from,
            bouncing: self.bouncing,
            bounceable: self.is(material::BOUNCEABLE).into(),
        }
    }
}

/// `dContact`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Meeting {
    /// The collider of the level leaves the material of the triangle here.
    pub(super) mode: i32,
    pub(super) friction: f32,
    pub(super) friction2: f32,
    pub(super) bounce: f32,
    pub(super) bounce_speed: f32,
    pub(super) soft_erp: f32,
    pub(super) soft_cfm: f32,
    pub(super) motion_slip: [f32; 4],
    pub(super) geom: Touching,
    pub(super) direction: [f32; 4],
}

impl Meeting {
    pub(crate) fn depth(&self) -> f32 {
        self.geom.depth
    }
}

/// `dContactGeom`, like [`Contact`]
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Touching {
    pub(super) pos: [f32; 4],
    pub(super) normal: [f32; 4],
    pub(super) depth: f32,
    pub(super) shapes: [*mut Geom; 2],
}

/// The game counts on at most so many contacts of two shapes, one less than there is room for.
const ROOM: usize = 810;

const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(Material, flags) == 40 && offset_of!(Material, damage) == 76);
    assert!(size_of::<Meeting>() == 120 && offset_of!(Meeting, geom) == 48 && size_of::<Touching>() == size_of::<Contact>());
};

// ---- contacts ----

/// The material of a triangle of the level
unsafe fn material_of(triangle: *const Tri) -> *mut Material {
    ((*(*world()).game).material)(((*triangle).dummy & 0x3fff) as u16)
}

/// Whether things go through a material
pub(crate) unsafe fn is_passable(material: u16) -> bool {
    (*((*(*world()).game).material)(material)).is(material::PASSABLE)
}

/// What the level does with what touches it: it may slow it down. True if one goes through it.
unsafe fn goes_through(ground: *mut Material, shape: *mut Geom, data: *const ShapeData, meeting: *mut Meeting) -> bool {
    if (*ground).is(material::SLOWS) && !data.is_null() && !(*data).is_pushed && !(*data).are_bounds_pushed {
        let is_fast = || {
            let object = (*data).object;
            !object.is_null() && (*object_of(object)).is(flag::FAST)
        };
        if (*ground).is(material::LIQUID) || !is_fast() {
            let body = dGeomGetBody(shape);
            assert!(!body.is_null(), "static - static collision !!!");
            put_in(body, meeting, ground);
        }
    }
    (*ground).is(material::PASSABLE)
}

/// Asks who has something to say about a contact of this shape: callbacks, then its object. Is it being pushed out of
/// something that is not passable?
unsafe fn ask_object(data: *mut ShapeData, collides: *mut bool, meeting: *mut Meeting, materials: [u16; 2]) -> bool {
    let is_wall = |triangle| !(*material_of(triangle)).is(material::PASSABLE);
    (*data).are_bounds_pushed = (*data).are_bounds_pushed && is_wall((*data).bounds_triangle);
    (*data).is_pushed = (*data).is_pushed && is_wall((*data).triangle);
    let is_pushed = (*data).are_bounds_pushed || (*data).is_pushed;
    if !(*data).object.is_null() {
        touches(object_of((*data).object), meeting, &mut *collides, materials);
    }
    is_pushed
}

/// `CollideIntoGroup`: makes contacts between two shapes, no more than `most`, and gives them to an island. How many?
unsafe fn meet(o1: *mut Geom, o2: *mut Geom, island: *mut Island, most: i32) -> i32 {
    // ODE's `dContactBounce` and `dContactApprox1 | dContactSoftERP | dContactSoftCFM`
    const BOUNCES: i32 = 4;
    const SOFT: i32 = 0x3018;
    let w = world();
    let (game, settings) = (&*(*w).game, &*(*w).settings);
    if (*w).meetings.is_empty() {
        (*w).meetings = vec![std::mem::zeroed(); ROOM];
    }
    let meetings = (*w).meetings.as_mut_ptr();
    let count = dCollide(o1, o2, ROOM as i32, addr_of_mut!((*meetings).geom).cast(), size_of::<Meeting>() as i32);
    let mut made = 0;
    for i in 0..count.min(ROOM as i32 - 1) as usize {
        let c = meetings.add(i);
        let shapes = (*c).geom.shapes;
        let data = shapes.map(|shape| data_of(shape));
        let are_level = shapes.map(|shape| dGeomGetClass(shape) == LEVEL);
        if are_level == [false; 2] {
            (*c).mode = 0;
        }
        let index = [0, 1].map(|i| match data[i] {
            _ if are_level[i] => (*c).mode as u16,
            data if data.is_null() => 0,
            data => (*data).material,
        });
        let materials = index.map(|index| (game.material)(index));
        let surface = contact_surface(&(*materials[0]).touch(), &(*materials[1]).touch(), *settings.spring, *settings.damping, *settings.step);
        // Whoever is asked may change all of this.
        (*c).mode = SOFT;
        (*c).friction = surface.mu;
        (*c).soft_erp = surface.erp;
        (*c).soft_cfm = surface.cfm;
        (*c).bounce = 0.01;
        (*c).bounce_speed = 1.5;
        let mut collides = true;
        for i in 0..2 {
            if are_level[i] && goes_through(materials[i], shapes[1 - i], data[1 - i], c) {
                collides = false;
            }
        }
        if surface.bounces != 0 {
            (*c).mode |= BOUNCES;
            (*c).bounce = surface.bounce;
            (*c).bounce_speed = surface.bounce_from;
        }
        for i in [1, 0] {
            if !data[i].is_null() {
                call_back(data[i], |callback| callback(&mut collides, i == 0, c, materials[0].cast(), materials[1].cast()));
            }
        }
        let mut is_pushed = false;
        for data in [data[1], data[0]] {
            if !data.is_null() {
                is_pushed = ask_object(data, &mut collides, c, index);
            }
        }
        if is_pushed {
            (*c).friction = f32::MAX; // It should not slide along what it is pushed out of.
        }
        if collides && made < most {
            made += 1;
            let joint = dJointCreateContact(null_mut(), (*w).contacts, c.cast()).cast();
            islands::connect_joint(island, joint);
            attach(joint, dGeomGetBody(shapes[0]), dGeomGetBody(shapes[1]));
        }
    }
    made
}

/// `NearCallback`: two objects that are near each other. If they touch, they become one island for this step, and `b` wakes
/// up.
pub(super) unsafe fn near(a: *mut Object, b: *mut Object, shape_a: *mut Geom, shape_b: *mut Geom) {
    let island_a = islands::active(addr_of_mut!((*a).island));
    let island_b = islands::active(addr_of_mut!((*b).island));
    is_near(b, a);
    let Some(room) = (*island_a).room_with(&*island_b) else { return };
    if meet(shape_a, shape_b, island_a, room) != 0 {
        islands::merge(addr_of_mut!((*a).island), addr_of_mut!((*b).island));
        if !(*b).is(flag::ACTIVE) {
            wake_up(b);
        }
    }
}

/// `CollideStatic`
pub(super) unsafe fn near_level(shape: *mut Geom, o: *mut Object) {
    let island = islands::active(addr_of_mut!((*o).island));
    meet((*world()).level, shape, island, (*island).room());
}

// ---- bodies in something ----

/// `CPHContactBodyEffector`: a body is in something that slows it down. The body leads here until that is done.
pub(super) struct Effector {
    body: *mut Body,
    /// Of the first contact
    normal: [f32; 4],
    material: *const Material,
    /// 0: like air
    thickness: f32,
}

/// `add_contact_body_effector`
unsafe fn put_in(body: *mut Body, meeting: *const Meeting, material: *const Material) {
    let thickness = 1.0 - (*material).flotation;
    let effector: *mut Effector = (*body).object.userdata.cast();
    if !effector.is_null() {
        (*effector).thickness = scalar::max(thickness, (*effector).thickness);
        return;
    }
    let effector = (*world()).effectors.add();
    effector.write(Effector { body, normal: (*meeting).geom.normal, material, thickness });
    (*body).object.userdata = effector.cast::<c_void>();
}

/// The body goes. A body that was in something can still lead to an effector of a step before, which by now is that of another body, and in
/// the C++ then also of one that was gone.
#[export_name = "xr_rs_ph_forget_body"]
pub(super) unsafe extern "C" fn forget_body(body: *const Body) {
    for effector in (*world()).effectors.blocks.iter_mut().flat_map(|block| block.iter_mut()) {
        if std::ptr::eq(effector.body, body) {
            effector.body = null_mut();
        }
    }
}

/// `CPHContactBodyEffector::Apply`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_slow_down(body: *mut Body) {
    let effector: *const Effector = (*body).object.userdata.cast();
    if effector.is_null() {
        return;
    }
    let e = &*effector;
    if e.body.is_null() {
        (*body).object.userdata = null_mut();
        return;
    }
    let vec = |v: &[f32; 4]| Vec3::new(v[0], v[1], v[2]);
    let normal = (!(*e.material).is(material::PASSABLE)).then(|| vec(&e.normal));
    let step = *(*(*world()).settings).step;
    if let Some(force) = drag(vec(&(*e.body).speed), e.thickness, (*e.body).mass.mass, step, normal) {
        dBodyAddForce(e.body, force.x, force.y, force.z);
    }
    (*e.body).object.userdata = null_mut();
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_feedback() -> *mut Feedback {
    (*world()).feedback.add()
}


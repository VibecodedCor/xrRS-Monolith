//! The kinds of shapes that ODE does not have: the level itself, cylinders, and the way that a fast shape has gone in a step
//! (`dTriList.cpp`, `dCylinder.cpp`, `dRayMotions.cpp`). And what the game knows of a shape: `dxGeomUserData`.
//!
//! [`super::ode::spaces`] sends every pair with one of these kinds to [`collide`]. The sums are in
//! [`super::tri_collider`] and [`super::cylinder`]. The C interface is `src/xrPhysics/xr_rs_ph_shapes.h`.

#![allow(clippy::missing_safety_doc)] // All of it works on ODE's shapes and on the one world.

use super::contacts::is_passable;
use super::cylinder::{self, Solid};
use super::objects::GameObject;
use super::ode::collision;
use super::ode::shapes::{
    dGeomGetBody, dGeomGetData, dGeomRaySet, dGeomRaySetLength, dGeomSetCategoryBits, dGeomSetData, head, make, retrieve, Simple,
};
use super::ode::spaces::{final_place, reverse, solid, Geom, Space, CYLINDER, LEVEL, ROOM, TRANSFORM, WAY};
use super::ode::bodies::{dBodyGetMass, dBodyGetPointVel};
use super::breaking::Mass;
use super::tri_collider::{self, Contact, Host, Memory};
use super::world::world;
use crate::cdb::{LevelModel, Tri};
use crate::math::Vec3;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null, null_mut};

/// The level: `dxTriList` with its `dcTriListCollider`. Its triangles are those of the collision model of the game.
#[repr(C)]
pub(super) struct Level {
    geom: Geom,
    /// Corners and edges that have given a contact already, for each triangle near the shape. Nothing ever clears a mark,
    /// so one can be left from another shape.
    marks: UnsafeCell<Vec<u8>>,
}

/// `dxRayMotions`: a ray that stands for the way of a shape, whose name its contacts get
#[repr(C)]
pub(super) struct Way {
    ray: Simple,
    owner: *mut Geom,
}

/// `gct_static`
const STATIC: std::ffi::c_ulong = 1;

/// `dCreateTriList`
pub(super) unsafe fn new_level() -> *mut Geom {
    let level = make(Level { geom: head(LEVEL, true), marks: UnsafeCell::default() }, null_mut());
    dGeomSetCategoryBits(level, STATIC);
    level
}

/// `dCreateRayMotions`
pub(super) unsafe fn new_way() -> *mut Geom {
    make(Way { ray: Simple { geom: head(WAY, true), size: [1.0, 0.0, 0.0, 0.0] }, owner: null_mut() }, null_mut())
}

/// `dGeomRayMotionSetGeom`, `dGeomRayMotionsSet`: `way` is now that of `owner`.
pub(super) unsafe fn aim(way: *mut Geom, owner: *mut Geom, from: Vec3, dir: Vec3, length: f32) {
    (*way.cast::<Way>()).owner = owner;
    dGeomRaySetLength(way.cast(), length);
    dGeomRaySet(way, from.x, from.y, from.z, dir.x, dir.y, dir.z);
}

/// Frees a shape of these kinds. It is in no list any more.
pub(super) unsafe fn free(geom: *mut Geom) {
    match (*geom).kind {
        LEVEL => drop(Box::from_raw(geom.cast::<Level>())),
        WAY => drop(Box::from_raw(geom.cast::<Way>())),
        _ => drop(Box::from_raw(geom.cast::<Simple>())),
    }
}

/// The box around a shape of these kinds
pub(super) unsafe fn bounds(geom: *const Geom) -> [f32; 6] {
    match (*geom).kind {
        LEVEL => collision::ENDLESS,
        WAY => collision::bounds(collision::RAY, &solid(geom)),
        _ => {
            let s = solid(geom);
            cylinder::bounds(*s.pos, &*s.rot.cast(), s.size[0], s.size[1])
        }
    }
}

/// `dColliderFn`: a shape of these kinds against another, which is not of a kind that has to come first: see
/// [`super::ode::spaces`]
pub(super) unsafe fn collide(a: *mut Geom, b: *mut Geom, flags: i32, contact: *mut Contact, skip: i32) -> i32 {
    match (*a).kind {
        LEVEL => collide_level(a.cast(), b, flags, contact, skip),
        WAY => collide_way(a.cast(), b, flags, contact, skip),
        _ => match cylinder_with((*b).kind) {
            Some(with) => cylinder::collide(with, &solid(a), &solid(b), contact, skip),
            None => 0,
        },
    }
}

/// `dCylinderColliderFn`
fn cylinder_with(kind: i32) -> Option<u32> {
    match kind {
        CYLINDER => Some(cylinder::CYLINDER),
        kind if kind == collision::SPHERE as i32 => Some(cylinder::SPHERE),
        kind if kind == collision::BOX as i32 => Some(cylinder::BOX),
        kind if kind == collision::PLANE as i32 => Some(cylinder::PLANE),
        _ => None,
    }
}

/// `dCollideRMB`, `dCollideRMS`, `dCollideRMCyl`
unsafe fn collide_way(way: *mut Way, other: *mut Geom, flags: i32, contact: *mut Contact, skip: i32) -> i32 {
    let ray = solid(way.cast());
    let count = match (*other).kind {
        CYLINDER => {
            let r = &*(*way).ray.geom.r;
            let dir = [r[2], r[6], r[10]];
            let ray = Solid { rot: dir.as_ptr(), ..ray };
            let count = cylinder::collide(cylinder::RAY, &solid(other), &ray, contact, skip);
            reverse(count, contact, skip);
            count
        }
        kind if kind == collision::SPHERE as i32 || kind == collision::BOX as i32 => {
            collision::collide(collision::RAY, &ray, kind as u32, &solid(other), flags & ROOM, contact, skip)
        }
        _ => 0,
    };
    for i in 0..count {
        (*contact.byte_offset(skip as isize * i as isize)).g1 = (*way).owner.cast();
    }
    count
}

// ---- the level -------------------------------------------------------------------------------

struct Near<'a> {
    model: &'a LevelModel,
    level: *mut Level,
    data: *mut ShapeData,
    pos: Vec3,
}

impl Host for Near<'_> {
    unsafe fn nearby(&self, look_up: Option<Vec3>) -> (*const [i32], *mut u8) {
        let near = &mut (*self.data).near;
        if let Some(half) = look_up {
            near.clear();
            self.model.box_query(self.pos, half, 0, &mut |hit| near.push(hit.id));
        }
        let marks = &mut *(*self.level).marks.get();
        marks.resize(near.len(), 0);
        (near.as_slice(), marks.as_mut_ptr())
    }
    unsafe fn passable(&self, material: u32) -> bool {
        is_passable(material as u16)
    }
    unsafe fn contact(&self, tri: *const Tri, contact: *mut Contact) {
        if let Some(callback) = (*self.data).callback {
            callback(tri, contact);
        }
    }
}

/// `dCollideSTL`, `dCollideBTL`, `dCollideCTL`
unsafe fn collide_level(level: *mut Level, other: *mut Geom, flags: i32, contact: *mut Contact, skip: i32) -> i32 {
    let shape = match (*other).kind {
        CYLINDER => tri_collider::CYLINDER,
        kind if kind == collision::SPHERE as i32 => tri_collider::SPHERE,
        kind if kind == collision::BOX as i32 => tri_collider::BOX,
        _ => return 0,
    };
    let data = (*other).data.cast::<ShapeData>();
    if !(*data).collides_with_level {
        return 0;
    }
    let w = world();
    let model = ((*(*w).game).level)().as_ref().expect("no level to collide with");
    let Solid { pos, rot, size, .. } = solid(other);
    let body = dGeomGetBody(other);
    let body = tri_collider::Body {
        shape,
        size: [size[0], size[1], size[2]],
        pos: pos.cast(),
        rot: rot.cast(),
        velocity: if body.is_null() { null() } else { addr_of_mut!((*body).speed).cast() },
        geom: other.cast(),
        level: level.cast(),
    };
    let memory = Memory {
        last_pos: addr_of_mut!((*data).last_pos).cast(),
        pushing_neg: addr_of_mut!((*data).is_pushed),
        pushing_b_neg: addr_of_mut!((*data).are_bounds_pushed),
        neg_tri: addr_of_mut!((*data).triangle),
        b_neg_tri: addr_of_mut!((*data).bounds_triangle),
        tri_material: addr_of_mut!((*data).triangle_material),
        last_aabb_pos: addr_of_mut!((*data).near_pos),
        last_aabb_size: addr_of_mut!((*data).near_size),
    };
    let triangles = tri_collider::Level { tris: model.tris().as_ptr(), verts: model.verts().as_ptr() };
    let near = Near { model, level, data, pos: *pos };
    tri_collider::collide(&near, &body, memory, triangles, *(*(*w).settings).look_up_scale, flags, contact, skip)
}

// ---- what the game knows of a shape ----------------------------------------------------------

/// `ObjectContactCallbackFun`: whether there is a contact, whether this is the first shape, the contact, both materials
pub type Callback = unsafe extern "C-unwind" fn(*mut bool, bool, *mut super::contacts::Meeting, *mut c_void, *mut c_void);

/// `ContactCallbackFun`: for each contact with the level
pub type LevelCallback = unsafe extern "C-unwind" fn(*const Tri, *mut Contact);

/// `dxGeomUserData`. C++ sees all up to `bone`.
#[repr(C)]
pub struct ShapeData {
    /// Where it was when it last touched the level, or minus infinity
    pub(super) last_pos: [f32; 4],
    /// It is being pushed out of a triangle that it came through, with its middle or its bounds.
    pub is_pushed: bool,
    pub are_bounds_pushed: bool,
    pub(super) collides_with_level: bool,
    pub triangle: *const Tri,
    pub bounds_triangle: *const Tri,
    pub object: *mut GameObject,
    /// `ph_ref_object`, `ph_ref_attachment`
    pub(super) others: [*mut c_void; 2],
    pub material: u16,
    /// Of the triangle that it touched last
    pub(super) triangle_material: u16,
    pub(super) callback: Option<LevelCallback>,
    pub(super) callback_data: *mut c_void,
    pub(super) element: u16,
    pub(super) bone: u16,

    /// `cashed_tries`: the triangles in the box of `near_size` around `near_pos`
    near: Vec<i32>,
    near_size: Vec3,
    near_pos: Vec3,
    /// For each contact, one after the other
    callbacks: Vec<Callback>,
}

const NOWHERE: f32 = f32::NEG_INFINITY;

const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(ShapeData, is_pushed) == 16 && offset_of!(ShapeData, triangle) == 24 && offset_of!(ShapeData, material) == 64);
    assert!(offset_of!(ShapeData, callback) == 72 && offset_of!(ShapeData, element) == 88 && offset_of!(ShapeData, near) == 96);
};

impl ShapeData {
    const NEW: ShapeData = ShapeData {
        last_pos: [NOWHERE, NOWHERE, NOWHERE, 0.0],
        is_pushed: false,
        are_bounds_pushed: false,
        collides_with_level: true,
        triangle: null(),
        bounds_triangle: null(),
        object: null_mut(),
        others: [null_mut(); 2],
        material: 0,
        triangle_material: 0,
        callback: None,
        callback_data: null_mut(),
        element: u16::MAX,
        bone: u16::MAX,
        near: Vec::new(),
        near_size: Vec3::ZERO,
        near_pos: Vec3::ZERO,
        callbacks: Vec::new(),
    };
}

/// `retrieveGeomUserData`
pub(super) unsafe fn data_of(shape: *mut Geom) -> *mut ShapeData {
    dGeomGetData(retrieve(shape)).cast()
}

/// `CObjectContactCallback::Call`. A callback may take itself off the list, and then the next one has its place.
pub(super) unsafe fn call_back(data: *mut ShapeData, mut act: impl FnMut(Callback)) {
    let mut i = 0;
    while let Some(&callback) = (&(*data).callbacks).get(i) {
        act(callback);
        if (&(*data).callbacks).get(i).is_some_and(|&now| now as usize == callback as usize) {
            i += 1;
        }
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_shapes.h ----------------------------------------------

pub(crate) unsafe fn dCreateCylinder(space: *mut Space, radius: f32, length: f32) -> *mut Geom {
    make(Simple { geom: head(CYLINDER, true), size: [radius, length, 0.0, 0.0] }, space)
}

/// The C++ does not tell the space of it, so the bounds stay as they were until the shape moves.
pub(crate) unsafe fn dGeomCylinderSetParams(cylinder: *mut Simple, radius: f32, length: f32) {
    (*cylinder).size[0] = radius;
    (*cylinder).size[1] = length;
}

pub(crate) unsafe fn dGeomCreateUserData(shape: *mut Geom) {
    if !shape.is_null() {
        dGeomSetData(shape, Box::into_raw(Box::new(ShapeData::NEW)).cast());
    }
}

pub(crate) unsafe fn dGeomDestroyUserData(shape: *mut Geom) {
    if shape.is_null() {
        return;
    }
    let data = (*shape).data.cast::<ShapeData>();
    if !data.is_null() {
        drop(Box::from_raw(data));
    }
    (*shape).data = null_mut();
}

pub(super) unsafe fn own_data<'a>(shape: *mut Geom) -> &'a mut ShapeData {
    &mut *(*shape).data.cast()
}

/// In place of all others. Null: there are none any more.
pub(crate) unsafe fn dGeomUserDataSetObjectContactCallback(shape: *mut Geom, callback: Option<Callback>) {
    own_data(shape).callbacks = callback.into_iter().collect();
}

pub(crate) unsafe fn dGeomUserDataAddObjectContactCallback(shape: *mut Geom, callback: Option<Callback>) {
    own_data(shape).callbacks.extend(callback);
}

pub(crate) unsafe fn dGeomUserDataRemoveObjectContactCallback(shape: *mut Geom, callback: Option<Callback>) {
    let callbacks = &mut own_data(shape).callbacks;
    if let Some(at) = callbacks.iter().position(|&c| Some(c as usize) == callback.map(|c| c as usize)) {
        callbacks.remove(at);
    }
}

pub(crate) unsafe fn xr_rs_ph_shape_calls(data: *const ShapeData, callback: Callback) -> bool {
    (*data).callbacks.iter().any(|&c| c as usize == callback as usize)
}

/// It has jumped: where it was does not matter.
pub(crate) unsafe fn dGeomUserDataResetLastPos(shape: *mut Geom) {
    let data = own_data(shape);
    data.last_pos[..3].fill(NOWHERE);
    data.is_pushed = false;
    data.are_bounds_pushed = false;
    data.collides_with_level = true;
    data.near_size = Vec3::ZERO;
}

pub(crate) unsafe fn dGeomUserDataClearCashedTries(shape: *mut Geom) {
    let data = own_data(shape);
    data.near = Vec::new();
    data.near_size = Vec3::ZERO;
}

/// `CalculateTriangle` for the triangle that the shape is being pushed out of: how far in front of it the shape's middle is,
/// and which way it faces
pub(crate) unsafe fn xr_rs_ph_shape_before_triangle(shape: *mut Geom, facing: *mut Vec3) -> f32 {
    let pos = if (*shape).kind == TRANSFORM { final_place(shape.cast()) } else { *(*shape).pos };
    let model = ((*(*world()).game).level)().as_ref().expect("no level");
    let corners = (*(*data_of(shape)).triangle).verts.map(|v| *model.verts().as_ptr().add(v as usize));
    let (norm, dist) = tri_collider::before(Vec3::new(pos[0], pos[1], pos[2]), &corners);
    *facing = norm;
    dist
}

/// A body that touches the level
pub(crate) struct LevelTouch {
    pub at: Vec3,
    /// Away from the level
    pub normal: Vec3,
    /// Along the normal, times the root of the mass
    pub speed: f32,
    pub level_material: u16,
    pub material: u16,
    /// `IPhysicsShellHolder`, or null
    pub holder: *mut c_void,
    pub has_attachment: bool,
    pub is_character: bool,
}

/// `ContactShotMarkGetEffectPars`: nothing if it does not move
///
/// # Safety
/// The physics has just found this contact with a triangle of the level.
pub(crate) unsafe fn touch_of_level(triangle: *const Tri, contact: *mut Contact) -> Option<LevelTouch> {
    let c = &*contact;
    let (first, second) = (dGeomGetBody(c.g1.cast()), dGeomGetBody(c.g2.cast()));
    let is_second = first.is_null();
    let body = if is_second { second } else { first };
    let data = data_of(if is_second { c.g2 } else { c.g1 }.cast_mut().cast()).as_ref();
    let (false, Some(data)) = (body.is_null(), data) else { return None };
    let [x, y, z, _] = c.pos;
    let [nx, ny, nz, _] = c.normal;
    let mut speed = [0.0; 3];
    dBodyGetPointVel(body, x, y, z, &mut speed);
    let mut mass = Mass { mass: 0.0, center: [0.0; 4], inertia: [0.0; 12] };
    dBodyGetMass(body, &mut mass);
    let normal = Vec3::new(nx, ny, nz);
    Some(LevelTouch {
        at: Vec3::new(x, y, z),
        normal: if is_second { normal.mul(-1.0) } else { normal },
        speed: (speed[0] * nx + speed[1] * ny + speed[2] * nz).abs() * mass.mass.sqrt(),
        level_material: (*triangle).material(),
        material: data.material,
        holder: data.others[0],
        has_attachment: !data.others[1].is_null(),
        is_character: !data.object.is_null() && matches!(super::objects::Object::is_what(super::kinds::object_of(data.object)), super::kinds::Is::Figure(_)),
    })
}

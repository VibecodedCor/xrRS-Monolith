// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! How shapes and spaces come and go, and what the game asks of them and changes. The rest of `collision_kernel.cpp`, `collision_space.cpp`, `collision_transform.cpp`,
//! `collision_std.cpp` and `collision_util.cpp`; the work is in `spaces.rs` and `collision.rs`. The kinds of shapes that ODE does not have
//! are in [`super::super::shapes`].
//!
//! The C++ of the game keeps pointers to all of these, so nothing ever moves. What it never calls is not here: hash
//! spaces, quadtrees, meshes (`dTriMesh`) and some questions. The C++ looks into shapes and spaces too: `collision_kernel.h`
//! compares every place with the C++ at compile time.

use super::super::breaking::Matrix3;
use super::super::shapes::free;
use super::super::tri_collider::Contact;
use super::bodies::{dBodySetPosition, dBodySetRotation};
use super::collision;
use super::objects::Body;
use super::rotation::dRFromZAxis;
use super::spaces::*;
use std::ffi::{c_ulong, c_void};
use std::ptr::{addr_of_mut, null, null_mut};

/// `dxSphere`, `dxBox`, `dxCCylinder`, `dxPlane`, `dxRay`. `size`: radius; lengths of the sides; radius and length;
/// normal and distance; length. A cylinder of the game is one too: radius and length.
#[repr(C)]
pub struct Simple {
    pub(in crate::physics) geom: Geom,
    pub(in crate::physics) size: [f32; 4],
}

const NO_TURN: Matrix3 = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// `dxPosR`: the place of a shape without a body
#[repr(C)]
pub(super) struct Place {
    pub pos: [f32; 4],
    pub r: Matrix3,
}

impl Place {
    /// Puts it where it can stay: for [`Geom::pos`] and [`Geom::r`].
    pub fn make(self) -> (*mut [f32; 4], *mut Matrix3) {
        let place = Box::into_raw(Box::new(self));
        // SAFETY: it was just made.
        unsafe { (addr_of_mut!((*place).pos), addr_of_mut!((*place).r)) }
    }

    /// # Safety
    /// `pos` must come from [`Place::make`].
    pub unsafe fn free(pos: *mut [f32; 4]) {
        drop(Box::from_raw(pos.cast::<Place>()));
    }
}

// ---- coming and going ------------------------------------------------------------------------

/// `dxGeom::dxGeom`
pub(in crate::physics) fn head(kind: i32, has_place: bool) -> Geom {
    let (pos, r) = if has_place { Place { pos: [0.0; 4], r: NO_TURN }.make() } else { (null_mut(), null_mut()) };
    Geom {
        unused: null(),
        kind,
        flags: DIRTY | OLD_BOUNDS | ENABLED | if has_place { PLACEABLE } else { 0 },
        data: null_mut(),
        body: null_mut(),
        body_next: null_mut(),
        pos,
        r,
        next: null_mut(),
        tome: null_mut(),
        space: null_mut(),
        bounds: [0.0; 6],
        category: c_ulong::MAX,
        collides_with: c_ulong::MAX,
    }
}

/// Makes room for a shape that begins with a [`Geom`], and puts it into the space, if there is one.
pub(in crate::physics) unsafe fn make<T>(shape: T, space: *mut Space) -> *mut Geom {
    let geom: *mut Geom = Box::into_raw(Box::new(shape)).cast();
    if !space.is_null() {
        add(space, geom);
    }
    geom
}

unsafe fn simple(space: *mut Space, kind: u32, size: [f32; 4]) -> *mut Geom {
    make(Simple { geom: head(kind as i32, kind != collision::PLANE), size }, space)
}

/// The destructors. A space takes what is in it along or lets it go, and a transform may take its shape along.
unsafe fn destroy(geom: *mut Geom) {
    match (*geom).kind {
        SPACE => {
            let space: *mut Space = geom.cast();
            let mut inside = (*space).first;
            while !inside.is_null() {
                let next = (*inside).next;
                if (*space).cleanup != 0 {
                    destroy(inside);
                } else {
                    remove(space, inside);
                }
                inside = next;
            }
        }
        TRANSFORM => {
            let owner: *mut Transform = geom.cast();
            if !(*owner).object.is_null() && (*owner).cleanup != 0 {
                destroy((*owner).object);
            }
        }
        _ => {}
    }
    if !(*geom).space.is_null() {
        remove((*geom).space, geom);
    }
    if (*geom).flags & PLACEABLE != 0 && (*geom).body.is_null() {
        Place::free((*geom).pos);
    }
    leave_body(geom);
    match (*geom).kind {
        SPACE => drop(Box::from_raw(geom.cast::<Space>())),
        TRANSFORM => drop(Box::from_raw(geom.cast::<Transform>())),
        kind if kind >= LEVEL => free(geom),
        _ => drop(Box::from_raw(geom.cast::<Simple>())),
    }
}

// ---- C interface: src/3rd party/ode/include/ode/collision.h, collision_space.h ---------------

/// # Safety
/// All functions here need valid pointers, or null for a space or a body that is not there, and lists that are whole.
/// Shapes must be of the kind that the name of the function says.
pub(crate) unsafe fn dCreateSphere(space: *mut Space, radius: f32) -> *mut Geom {
    simple(space, collision::SPHERE, [radius, 0.0, 0.0, 0.0])
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dCreateBox(space: *mut Space, x: f32, y: f32, z: f32) -> *mut Geom {
    simple(space, collision::BOX, [x, y, z, 0.0])
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dCreateGeomTransform(space: *mut Space) -> *mut Geom {
    let shape = Transform {
        geom: head(TRANSFORM, true),
        object: null_mut(),
        cleanup: 0,
        names_itself: 0,
        final_pos: [0.0; 4],
        final_r: NO_TURN,
    };
    make(shape, space)
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dSimpleSpaceCreate(space: *mut Space) -> *mut Geom {
    let shape =
        Space { geom: head(SPACE, false), count: 0, first: null_mut(), cleanup: 1, unused_index: 0, unused_geom: null_mut(), locks: 0 };
    make(shape, space)
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomDestroy(geom: *mut Geom) {
    destroy(geom);
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dSpaceDestroy(space: *mut Space) {
    destroy(space.cast());
}

// ---- places

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomSetBody(geom: *mut Geom, body: *mut Body) {
    set_body(geom, body);
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomSetPosition(geom: *mut Geom, x: f32, y: f32, z: f32) {
    if !(*geom).body.is_null() {
        return dBodySetPosition((*geom).body, x, y, z);
    }
    (&mut *(*geom).pos)[..3].copy_from_slice(&[x, y, z]);
    moved(geom);
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomSetRotation(geom: *mut Geom, r: *const Matrix3) {
    if !(*geom).body.is_null() {
        return dBodySetRotation((*geom).body, r);
    }
    *(*geom).r = *r;
    moved(geom);
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomGetPosition(geom: *const Geom) -> *const [f32; 4] {
    (*geom).pos
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomGetAABB(geom: *mut Geom, bounds: *mut [f32; 6]) {
    refresh(geom);
    // It can be the shape's own.
    *bounds = (*geom).bounds;
}

/// `computeAABB`: finds the bounds anew even if they are not old, and leaves them in the shape. Made for `SpaceUtils.h`,
/// which called this function of the shape itself.
///
/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dxComputeAABB(geom: *mut Geom) {
    find_bounds(geom);
}

// ---- contacts

/// # Safety
/// See [`dCreateSphere`]. There must be room for as many contacts as `flags` says, for boxes at least for 7.
pub(crate) unsafe fn dCollide(o1: *mut Geom, o2: *mut Geom, flags: i32, contact: *mut Contact, skip: i32) -> i32 {
    collide(o1, o2, flags, contact, skip)
}

// ---- what is known of a shape

/// `retrieveGeom`: the shape in it, if it is a transform
pub(in crate::physics) unsafe fn retrieve(geom: *mut Geom) -> *mut Geom {
    if (*geom).kind == TRANSFORM {
        (*geom.cast::<Transform>()).object
    } else {
        geom
    }
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomGetClass(geom: *const Geom) -> i32 {
    (*geom).kind
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomGetBody(geom: *const Geom) -> *mut Body {
    (*geom).body
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomSetData(geom: *mut Geom, data: *mut c_void) {
    (*geom).data = data;
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomGetData(geom: *const Geom) -> *mut c_void {
    (*geom).data
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomSetCategoryBits(geom: *mut Geom, bits: c_ulong) {
    (*geom).category = bits;
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomSetCollideBits(geom: *mut Geom, bits: c_ulong) {
    (*geom).collides_with = bits;
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomGetCollideBits(geom: *const Geom) -> c_ulong {
    (*geom).collides_with
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomSphereSetRadius(sphere: *mut Simple, radius: f32) {
    (*sphere).size[0] = radius;
    moved(sphere.cast());
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomBoxSetLengths(shape: *mut Simple, x: f32, y: f32, z: f32) {
    (&mut (*shape).size)[..3].copy_from_slice(&[x, y, z]);
    moved(shape.cast());
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomBoxGetLengths(shape: *const Simple, to: *mut [f32; 3]) {
    (*to).copy_from_slice(&(&(*shape).size)[..3]);
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomRaySetLength(ray: *mut Simple, length: f32) {
    (*ray).size[0] = length;
    moved(ray.cast());
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomRaySet(ray: *mut Geom, x: f32, y: f32, z: f32, dx: f32, dy: f32, dz: f32) {
    dGeomSetPosition(ray, x, y, z);
    let mut r: Matrix3 = [0.0; 12];
    dRFromZAxis(&mut r, dx, dy, dz);
    dGeomSetRotation(ray, &r);
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomTransformSetGeom(owner: *mut Transform, object: *mut Geom) {
    if !(*owner).object.is_null() && (*owner).cleanup != 0 {
        destroy((*owner).object);
    }
    (*owner).object = object;
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomTransformGetGeom(owner: *const Transform) -> *mut Geom {
    (*owner).object
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomTransformSetCleanup(owner: *mut Transform, mode: i32) {
    (*owner).cleanup = mode;
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dGeomTransformSetInfo(owner: *mut Transform, mode: i32) {
    (*owner).names_itself = mode;
}

// ---- spaces

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dSpaceAdd(space: *mut Space, geom: *mut Geom) {
    add(space, geom);
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dSpaceRemove(space: *mut Space, geom: *mut Geom) {
    remove(space, geom);
}

/// Whether the space takes its shapes along when it goes
///
/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dSpaceSetCleanup(space: *mut Space, mode: i32) {
    (*space).cleanup = (mode != 0) as i32;
}

/// # Safety
/// See [`dCreateSphere`].
pub(crate) unsafe fn dSpaceGetNumGeoms(space: *const Space) -> i32 {
    (*space).count
}

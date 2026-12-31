// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `collision_kernel.cpp`, `collision_space.cpp` and `collision_transform.cpp`: places of shapes, the lists of
//! spaces and bodies they are in, and which shape is tested against which.
//!
//! Only the simple space is here, because the game makes no other. How shapes come and go: `shapes.rs`.

use super::super::breaking::{transform, Matrix3};
use super::super::cylinder::Solid;
use super::super::shapes;
use super::super::tri_collider::Contact;
use super::collision;
use super::objects::Body;
use super::shapes::{Place, Simple};
use super::step::vector;
use std::arch::x86_64::*;
use std::ffi::{c_ulong, c_void};
use std::ptr::{addr_of_mut, null_mut};

/// `dxGeom`: what every shape begins with
#[repr(C)]
pub struct Geom {
    /// The C++ had its table of functions here. The game does not look at it, and the test rigs read both kinds alike.
    pub(in crate::physics) unused: *const c_void,
    pub(in crate::physics) kind: i32,
    pub(in crate::physics) flags: i32,
    pub(in crate::physics) data: *mut c_void,
    pub(in crate::physics) body: *mut Body,
    /// The next shape of the body
    pub(in crate::physics) body_next: *mut Geom,
    /// Its own place, or that of its body
    pub(in crate::physics) pos: *mut [f32; 4],
    pub(in crate::physics) r: *mut Matrix3,
    /// The next one in the space, and the place of the pointer that leads here
    pub(in crate::physics) next: *mut Geom,
    pub(in crate::physics) tome: *mut *mut Geom,
    pub(in crate::physics) space: *mut Space,
    /// Lowest and highest x, y, z
    pub(in crate::physics) bounds: [f32; 6],
    pub(in crate::physics) category: c_ulong,
    pub(in crate::physics) collides_with: c_ulong,
}

/// `dxSpace`
#[repr(C)]
pub struct Space {
    pub(super) geom: Geom,
    pub(super) count: i32,
    pub(super) first: *mut Geom,
    pub(super) cleanup: i32,
    /// The C++ kept the last shape here that was asked for by its number, which nobody does.
    pub(super) unused_index: i32,
    pub(super) unused_geom: *mut Geom,
    pub(super) locks: i32,
}

/// `dxGeomTransform`: a shape that sits in another place than its owner
#[repr(C)]
pub struct Transform {
    pub(super) geom: Geom,
    pub(super) object: *mut Geom,
    pub(super) cleanup: i32,
    /// Contacts name this shape instead of the one in it.
    pub(super) names_itself: i32,
    pub(in crate::physics) final_pos: [f32; 4],
    pub(super) final_r: Matrix3,
}

/// `dGeomTransformClass`, `dSimpleSpaceClass`. The simple shapes have the numbers of `collision.rs`, which are lower,
/// and those that ODE does not have are higher.
pub(in crate::physics) const TRANSFORM: i32 = 6;
pub(super) const SPACE: i32 = 8;
/// `dTriListClass`, `dCylinderClassUser`, `dRayMotionsClassUser`: see [`shapes`]
pub(in crate::physics) const LEVEL: i32 = 11;
pub(in crate::physics) const CYLINDER: i32 = 12;
pub(in crate::physics) const WAY: i32 = 13;

/// `GEOM_DIRTY`: moved since its space last looked. `GEOM_AABB_BAD`: its bounds are old.
pub(super) const DIRTY: i32 = 1;
pub(super) const OLD_BOUNDS: i32 = 2;
/// `GEOM_PLACEABLE`: has a place. `GEOM_ENABLED`: the game never takes this away.
pub(super) const PLACEABLE: i32 = 4;
pub(super) const ENABLED: i32 = 8;

/// `NUMC_MASK`: how many contacts there is room for
pub(in crate::physics) const ROOM: i32 = 0xffff;

/// A sphere, box, capsule, plane or ray
fn is_simple(kind: i32) -> bool {
    kind < TRANSFORM
}

#[inline(always)]
pub(in crate::physics) unsafe fn solid(geom: *const Geom) -> Solid {
    let shape: *const Simple = geom.cast();
    Solid { pos: (*geom).pos.cast(), rot: (*geom).r.cast(), size: (*shape).size, geom: geom.cast() }
}

// ---- places and lists ------------------------------------------------------------------------

/// `spaceAdd`
unsafe fn link(geom: *mut Geom, first: *mut *mut Geom) {
    (*geom).next = *first;
    (*geom).tome = first;
    if !(*first).is_null() {
        (**first).tome = addr_of_mut!((*geom).next);
    }
    *first = geom;
}

/// `spaceRemove`
unsafe fn unlink(geom: *mut Geom) {
    let (next, tome) = ((*geom).next, (*geom).tome);
    if !next.is_null() {
        (*next).tome = tome;
    }
    *tome = next;
}

/// `dGeomMoved`: brings a shape to the front of its space, where the moved ones are, and the space to the front
/// of its own, and so on.
pub(in crate::physics) unsafe fn moved(mut geom: *mut Geom) {
    let mut space = (*geom).space;
    while !space.is_null() && (*geom).flags & DIRTY == 0 {
        (*geom).flags |= DIRTY | OLD_BOUNDS;
        unlink(geom);
        link(geom, addr_of_mut!((*space).first));
        geom = space.cast();
        space = (*geom).space;
    }
    // The rest is at the front already.
    while !geom.is_null() {
        (*geom).flags |= DIRTY | OLD_BOUNDS;
        geom = (*geom).space.cast();
    }
}

/// `dGeomMoved` for all shapes of a body
pub(in crate::physics) unsafe fn body_moved(body: *const Body) {
    let mut geom: *mut Geom = (*body).geom.cast();
    while !geom.is_null() {
        moved(geom);
        geom = (*geom).body_next;
    }
}

/// `dxSpace::add`
pub(super) unsafe fn add(space: *mut Space, geom: *mut Geom) {
    (*geom).space = space;
    link(geom, addr_of_mut!((*space).first));
    (*space).count += 1;
    (*geom).flags |= DIRTY | OLD_BOUNDS;
    moved(space.cast());
}

/// `dxSpace::remove`
pub(super) unsafe fn remove(space: *mut Space, geom: *mut Geom) {
    unlink(geom);
    (*space).count -= 1;
    (*geom).next = null_mut();
    (*geom).tome = null_mut();
    (*geom).space = null_mut();
    moved(space.cast());
}

/// `dxGeom::bodyRemove`
pub(super) unsafe fn leave_body(geom: *mut Geom) {
    let body = (*geom).body;
    if body.is_null() {
        return;
    }
    let mut at: *mut *mut Geom = addr_of_mut!((*body).geom).cast();
    while !(*at).is_null() {
        if *at == geom {
            *at = (*geom).body_next;
            break;
        }
        at = addr_of_mut!((**at).body_next);
    }
    (*geom).body = null_mut();
    (*geom).body_next = null_mut();
}

/// `dGeomSetBody`. Without a body the shape stays where the old one was, at a place of its own.
pub(super) unsafe fn set_body(geom: *mut Geom, body: *mut Body) {
    if !body.is_null() {
        if (*geom).body.is_null() {
            Place::free((*geom).pos);
        }
        (*geom).pos = addr_of_mut!((*body).pos);
        (*geom).r = addr_of_mut!((*body).r);
        moved(geom);
        if (*geom).body != body {
            leave_body(geom);
            (*geom).body = body;
            (*geom).body_next = (*body).geom.cast();
            (*body).geom = geom.cast();
        }
    } else if !(*geom).body.is_null() {
        let old = (*geom).body;
        ((*geom).pos, (*geom).r) = Place { pos: (*old).pos, r: (*old).r }.make();
        leave_body(geom);
    }
}

/// `dGeomSetBody(shape, 0)` for all shapes of a body
pub(super) unsafe fn let_go(body: *mut Body) {
    while !(*body).geom.is_null() {
        set_body((*body).geom.cast(), null_mut());
    }
}

// ---- bounds ------------------------------------------------------------------------------------

pub(super) unsafe fn is_space(geom: *const Geom) -> bool {
    (*geom).kind == SPACE
}

/// `recomputeAABB`
pub(super) unsafe fn refresh(geom: *mut Geom) {
    if (*geom).flags & OLD_BOUNDS != 0 {
        find_bounds(geom);
        (*geom).flags &= !OLD_BOUNDS;
    }
}

/// `computeAABB` of any shape
pub(super) unsafe fn find_bounds(geom: *mut Geom) {
    match (*geom).kind {
        SPACE => space_bounds(geom.cast()),
        TRANSFORM => transform_bounds(geom.cast()),
        kind if is_simple(kind) => (*geom).bounds = collision::bounds(kind as u32, &solid(geom)),
        _ => (*geom).bounds = shapes::bounds(geom),
    }
}

unsafe fn space_bounds(space: *mut Space) {
    if (*space).first.is_null() {
        (*space).geom.bounds = [0.0; 6];
        return;
    }
    const FAR: f32 = f32::INFINITY;
    let mut all = [FAR, -FAR, FAR, -FAR, FAR, -FAR];
    let mut geom = (*space).first;
    while !geom.is_null() {
        refresh(geom);
        for (i, (all, one)) in all.iter_mut().zip((*geom).bounds).enumerate() {
            if if i % 2 == 0 { one < *all } else { one > *all } {
                *all = one;
            }
        }
        geom = (*geom).next;
    }
    (*space).geom.bounds = all;
}

unsafe fn transform_bounds(owner: *mut Transform) {
    let object = (*owner).object;
    if object.is_null() {
        (*owner).geom.bounds = [0.0; 6];
        return;
    }
    find_final_place(owner);
    let (pos, r) = ((*object).pos, (*object).r);
    (*object).pos = addr_of_mut!((*owner).final_pos);
    (*object).r = addr_of_mut!((*owner).final_r);
    find_bounds(object);
    (*owner).geom.bounds = (*object).bounds;
    (*object).pos = pos;
    (*object).r = r;
}

/// `computeFinalTx`: the place in the world of the shape in it
unsafe fn find_final_place(owner: *mut Transform) {
    let (pos, r) = (&*(*owner).geom.pos, &*(*owner).geom.r);
    let object = (*owner).object;
    let (own_pos, own_r) = (&*(*object).pos, &*(*object).r);
    let place = transform(r, vector(own_pos)) + vector(pos);
    let (to_pos, to_r) = (&mut (*owner).final_pos, &mut (*owner).final_r);
    (to_pos[0], to_pos[1], to_pos[2]) = (place.x, place.y, place.z);
    // Whole rows at once. The fourth number of each stays as it was.
    let own = [0, 4, 8].map(|row| _mm_loadu_ps(own_r.as_ptr().add(row)));
    for row in [0, 4, 8] {
        let part = |k: usize| _mm_mul_ps(_mm_set1_ps(r[row + k]), own[k]);
        let sum = _mm_add_ps(_mm_add_ps(part(0), part(1)), part(2));
        let to = to_r.as_mut_ptr().add(row);
        _mm_storel_epi64(to.cast(), _mm_castps_si128(sum));
        _mm_store_ss(to.add(2), _mm_movehl_ps(sum, sum));
    }
}

/// The same for whoever asks
pub(in crate::physics) unsafe fn final_place(owner: *mut Transform) -> [f32; 4] {
    find_final_place(owner);
    (*owner).final_pos
}

/// `cleanGeoms`: new bounds for all that has moved
pub(super) unsafe fn clean(space: *mut Space) {
    (*space).locks += 1;
    let mut geom = (*space).first;
    while !geom.is_null() && (*geom).flags & DIRTY != 0 {
        if is_space(geom) {
            clean(geom.cast());
        }
        refresh(geom);
        (*geom).flags &= !(DIRTY | OLD_BOUNDS);
        geom = (*geom).next;
    }
    (*space).locks -= 1;
}

// ---- contacts ----------------------------------------------------------------------------------

/// Where the next contacts go, and in `flags` how many there is still room for
struct Found {
    flags: i32,
    contact: *mut Contact,
    skip: i32,
}

unsafe fn contact_at(contact: *mut Contact, skip: i32, i: i32) -> *mut Contact {
    contact.byte_offset(skip.wrapping_mul(i) as isize)
}

/// Which of two simple shapes the function for the pair wants first: the one with the higher number
fn rank(kind: i32) -> i32 {
    match kind as u32 {
        collision::RAY => 4,
        collision::CAPSULE => 3,
        collision::SPHERE => 2,
        collision::BOX => 1,
        _ => 0,
    }
}

/// The table of `initColliders`, `setCollider` and `dCollideUserGeomWithGeom`: whether the two shapes change places
fn is_reverse(kind1: i32, kind2: i32) -> bool {
    if (kind1, kind2) == (CYLINDER, CYLINDER) {
        return true;
    }
    for first in [SPACE, TRANSFORM, LEVEL, WAY, CYLINDER] {
        if kind1 == first || kind2 == first {
            return kind1 != first;
        }
    }
    rank(kind1) < rank(kind2)
}

/// Turns contacts of a pair round.
pub(in crate::physics) unsafe fn reverse(count: i32, contact: *mut Contact, skip: i32) {
    for i in 0..count {
        let c = &mut *contact_at(contact, skip, i);
        for n in &mut c.normal[..3] {
            *n = -*n;
        }
        std::mem::swap(&mut c.g1, &mut c.g2);
    }
}

/// `dCollide`: how many contacts it found
pub(super) unsafe fn collide(o1: *mut Geom, o2: *mut Geom, flags: i32, contact: *mut Contact, skip: i32) -> i32 {
    if o1 == o2 || ((*o1).body == (*o2).body && !(*o1).body.is_null()) {
        return 0;
    }
    let is_reverse = is_reverse((*o1).kind, (*o2).kind);
    let (a, b) = if is_reverse { (o2, o1) } else { (o1, o2) };
    let count = match (*a).kind {
        SPACE => collide_space(a.cast(), b, flags, contact, skip),
        TRANSFORM => collide_transform(a.cast(), b, flags, contact, skip),
        kind if is_simple(kind) && is_simple((*b).kind) => {
            collision::collide(kind as u32, &solid(a), (*b).kind as u32, &solid(b), flags & ROOM, contact, skip)
        }
        _ => shapes::collide(a, b, flags, contact, skip),
    };
    if is_reverse {
        reverse(count, contact, skip);
    }
    count
}

/// `dCollideSpaceGeom`, `dSpaceCollide2`
unsafe fn collide_space(space: *mut Space, other: *mut Geom, flags: i32, contact: *mut Contact, skip: i32) -> i32 {
    let mut found = Found { flags, contact, skip };
    if is_space(other) {
        // Each of the smaller one against all of the larger one
        let other: *mut Space = other.cast();
        let (few, many) = if (*space).count < (*other).count { (space, other) } else { (other, space) };
        let mut geom = (*few).first;
        while !geom.is_null() {
            against_space(many, geom, &mut found);
            geom = (*geom).next;
        }
    } else {
        against_space(space, other, &mut found);
    }
    (flags & ROOM) - (found.flags & ROOM)
}

/// `dxSimpleSpace::collide2`
unsafe fn against_space(space: *mut Space, other: *mut Geom, found: &mut Found) {
    (*space).locks += 1;
    clean(space);
    refresh(other);
    let mut geom = (*space).first;
    while !geom.is_null() {
        if (*geom).flags & ENABLED != 0 && may_touch(geom, other) && found.flags & ROOM != 0 {
            let n = collide(geom, other, found.flags, found.contact, found.skip);
            found.contact = contact_at(found.contact, found.skip, n);
            // Two boxes can give more contacts than there is room for. Then the C++ goes on as if there were much.
            found.flags = found.flags.wrapping_sub(n);
        }
        geom = (*geom).next;
    }
    (*space).locks -= 1;
}

/// `collideAABBs` without the call at its end
unsafe fn may_touch(g1: *mut Geom, g2: *mut Geom) -> bool {
    if (*g1).body == (*g2).body && !(*g1).body.is_null() {
        return false;
    }
    if (*g1).category & (*g2).collides_with == 0 || (*g2).category & (*g1).collides_with == 0 {
        return false;
    }
    let (a, b) = ((*g1).bounds, (*g2).bounds);
    for i in [0, 2, 4] {
        if a[i] > b[i + 1] || a[i + 1] < b[i] {
            return false;
        }
    }
    true
}

/// `dCollideTransform`: for a moment the shape in it is in its final place, and on the body.
unsafe fn collide_transform(owner: *mut Transform, other: *mut Geom, flags: i32, contact: *mut Contact, skip: i32) -> i32 {
    let object = (*owner).object;
    if object.is_null() {
        return 0;
    }
    if (*owner).geom.flags & OLD_BOUNDS != 0 {
        find_final_place(owner);
    }
    let (pos, r, body) = ((*object).pos, (*object).r, (*object).body);
    (*object).pos = addr_of_mut!((*owner).final_pos);
    (*object).r = addr_of_mut!((*owner).final_r);
    (*object).body = (*owner).geom.body;
    let count = collide(object, other, flags, contact, skip);
    if (*owner).names_itself != 0 {
        for i in 0..count {
            (*contact_at(contact, skip, i)).g1 = owner.cast();
        }
    }
    (*object).pos = pos;
    (*object).r = r;
    (*object).body = body;
    count
}

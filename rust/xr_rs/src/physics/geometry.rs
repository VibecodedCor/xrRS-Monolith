//! The shapes of the parts of an object: a `CODEGeom` (`Geometry.cpp`) and all those of one part, `CPHGeometryOwner`
//! (`PHGeometryOwner.cpp`).
//!
//! A shape is a box, a ball or a cylinder and has a place in its part. From when it is built, it is also a shape of ODE that sits in
//! a holder: the holder has the body of the part and lies in the space of the part.
//!
//! The C++ makes and deletes the shapes, for the game holds pointers to them, and has [`GameShape`] in them. The C interface is
//! `src/xrPhysics/xr_rs_ph_geometry.h`.

#![allow(clippy::missing_safety_doc)] // All of it works on the shapes that the game has.

use super::bodies::{extent, final_pose, largest_side, Shape as Kind};
use super::breaking::{transform, Mass, Matrix3};
use super::objects::GameObject;
use super::ode::objects::Body;
use super::ode::mass;
use super::ode::shapes::*;
use super::ode::spaces::{solid, Geom, Space, Transform};
use super::parts::{ode_matrix, ode_matrix33};
use super::rules::BoxOf;
use super::shapes::{
    dCreateCylinder, dGeomCreateUserData, dGeomCylinderSetParams, dGeomDestroyUserData, dGeomUserDataAddObjectContactCallback,
    dGeomUserDataClearCashedTries, dGeomUserDataRemoveObjectContactCallback, dGeomUserDataResetLastPos,
    dGeomUserDataSetObjectContactCallback, own_data, Callback, LevelCallback,
};
use crate::collide_form::{kind, BoneShape};
use crate::engine_core::memory;
use crate::math::{Cylinder, Matrix, Matrix33, Obb, Sphere, Vec3};
use std::f32::consts::PI;
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null_mut};

/// `XrRsPhGeom`: what a `CODEGeom` has
#[repr(C)]
pub struct GameShape {
    /// The `CODEGeom`
    game: *mut c_void,
    /// `m_geom_transform`. Null: it is not built.
    pub(super) holder: *mut Transform,
    bone: u16,
    flags: u16,
    /// Of `collide_form::kind`
    kind: i32,
    /// An [`Obb`], a [`Sphere`] or a [`Cylinder`]
    form: [f32; 15],
}

const _: () = assert!(size_of::<GameShape>() == 88 && size_of::<Obb>() == 60 && size_of::<Sphere>() == 16 && size_of::<Cylinder>() == 32);

impl GameShape {
    pub(super) fn belong_to_bone(&mut self, bone: u16, shape: &BoneShape) {
        (self.bone, self.flags) = (bone, shape.flags());
    }
    pub(super) fn flags(&self) -> u16 {
        self.flags
    }
    /// Not built yet, in the memory of the engine. `form`: what its kind needs, which may lie anywhere
    pub(super) unsafe fn new(kind: i32, form: *const c_void) -> *mut GameShape {
        let me = memory::alloc_raw(size_of::<GameShape>()).cast::<GameShape>();
        me.write(GameShape { game: me.cast(), holder: null_mut(), bone: u16::MAX, flags: 0, kind, form: [0.0; 15] });
        let size = match kind as u16 {
            kind::BOX => size_of::<Obb>(),
            kind::SPHERE => size_of::<Sphere>(),
            _ => size_of::<Cylinder>(),
        };
        core::ptr::copy_nonoverlapping(form.cast::<u8>(), (&raw mut (*me).form).cast(), size);
        me
    }
}

enum Form<'a> {
    Cuboid(&'a mut Obb),
    Sphere(&'a mut Sphere),
    Cylinder(&'a mut Cylinder),
}

impl Form<'_> {
    fn volume(&self) -> f32 {
        match self {
            Form::Cuboid(b) => b.halfsize.x * b.halfsize.y * b.halfsize.z * 8.0,
            Form::Sphere(s) => 4.0 * PI * s.r * s.r * s.r / 3.0,
            Form::Cylinder(c) => PI * c.radius * c.radius * c.height,
        }
    }

    /// `local_center`
    fn center(&mut self) -> &mut Vec3 {
        match self {
            Form::Cuboid(b) => &mut b.translate,
            Form::Sphere(s) => &mut s.p,
            Form::Cylinder(c) => &mut c.center,
        }
    }

    /// Its rotation: a cylinder lies along the second axis, and a sphere has none.
    fn axes(&self) -> Option<Matrix3> {
        match self {
            Form::Cuboid(b) => Some(ode_matrix33(&b.rotate)),
            Form::Sphere(_) => None,
            Form::Cylinder(c) => {
                let (k, i) = c.direction.orthonormal_basis();
                Some(ode_matrix(i, c.direction, k))
            }
        }
    }

    /// `CODEGeom::get_mass`, relative to `center`
    fn mass(&mut self, center: Vec3, density: f32) -> Mass {
        let mut m = match self {
            Form::Cuboid(b) => mass::cuboid(1.0, b.halfsize.mul(2.0)),
            Form::Sphere(s) => mass::sphere(1.0, s.r),
            Form::Cylinder(c) => mass::cylinder(1.0, 1, c.radius, c.height),
        };
        if let Some(axes) = self.axes() {
            mass::rotate(&mut m, &axes);
        }
        mass::adjust(&mut m, density * self.volume());
        mass::translate(&mut m, self.center().sub(center));
        m
    }

    /// `move_local_basis`: its place and axes as seen from where `way` is the pose of what it was in
    fn shift(self, way: &Matrix) {
        match self {
            Form::Cuboid(b) => {
                let m = way.mul_43(&Matrix::from_axes(b.rotate.i, b.rotate.j, b.rotate.k, b.translate));
                b.rotate = Matrix33 { i: m.i, j: m.j, k: m.k };
                b.translate = m.c;
            }
            Form::Sphere(s) => s.p = way.transform_tiny(s.p),
            Form::Cylinder(c) => {
                c.center = way.transform_tiny(c.center);
                c.direction = way.transform_dir(c.direction);
            }
        }
    }
}

impl GameShape {
    fn form(&mut self) -> Form<'_> {
        let form = addr_of_mut!(self.form);
        // SAFETY: the kind says which it is, and all three are nothing but numbers, no more than there are.
        unsafe {
            match self.kind as u16 {
                kind::BOX => Form::Cuboid(&mut *form.cast()),
                kind::SPHERE => Form::Sphere(&mut *form.cast()),
                _ => Form::Cylinder(&mut *form.cast()),
            }
        }
    }

    /// Its number in its part
    pub(super) unsafe fn number(&self) -> u16 {
        own_data(self.inner()).element
    }

    /// `set_ph_object`, if it is built
    pub(super) unsafe fn belong_to(&self, object: *mut GameObject) {
        if !self.holder.is_null() {
            own_data(self.inner()).object = object;
        }
    }

    /// `geom`: the shape in the holder, which has the data of the game
    /// The shape of ODE. It has to be built.
    pub(super) unsafe fn inner(&self) -> *mut Geom {
        dGeomTransformGetGeom(self.holder)
    }
    pub(super) fn face(&self) -> *mut c_void {
        self.game
    }
    pub(super) fn kind(&self) -> u32 {
        self.kind as u32
    }
    pub(super) fn set_bone(&mut self, bone: u16) {
        self.bone = bone;
    }

    /// `create`, `init`
    unsafe fn build(&mut self, mass_center: Vec3) {
        let shape = match self.form() {
            Form::Cuboid(b) => dCreateBox(null_mut(), b.halfsize.x * 2.0, b.halfsize.y * 2.0, b.halfsize.z * 2.0),
            Form::Sphere(s) => dCreateSphere(null_mut(), s.r),
            Form::Cylinder(c) => dCreateCylinder(null_mut(), c.radius, c.height),
        };
        self.holder = dCreateGeomTransform(null_mut()).cast();
        dGeomTransformSetCleanup(self.holder, 0);
        dGeomTransformSetGeom(self.holder, shape);
        dGeomTransformSetInfo(self.holder, 1);
        dGeomCreateUserData(shape);
        own_data(shape).bone = self.bone;
        self.put(mass_center);
    }

    pub(super) unsafe fn destroy(&mut self) {
        if self.holder.is_null() {
            return;
        }
        let shape = self.inner();
        dGeomDestroyUserData(shape);
        dGeomDestroy(shape);
        dGeomTransformSetGeom(self.holder, null_mut());
        dGeomDestroy(self.holder.cast());
        self.holder = null_mut();
    }

    /// `set_build_position`: to its place in a body whose middle is `mass_center`
    unsafe fn put(&mut self, mass_center: Vec3) {
        let shape = self.inner();
        dGeomUserDataResetLastPos(shape);
        let mut form = self.form();
        let place = form.center().sub(mass_center);
        dGeomSetPosition(shape, place.x, place.y, place.z);
        if let Some(axes) = form.axes() {
            dGeomSetRotation(shape, &axes);
        }
    }

    /// `computeFinalTx`: where it is in the world
    unsafe fn place(&self) -> (Vec3, Matrix3) {
        place_in(self.holder)
    }

    /// `get_xform`
    unsafe fn pose(&self) -> Matrix {
        let (pos, r) = self.place();
        let axis = |i: usize| Vec3::new(r[i], r[i + 4], r[i + 8]);
        Matrix::from_axes(axis(0), axis(1), axis(2), pos)
    }

    /// `get_Extensions`: from where to where it reaches along an axis, seen from `center`
    unsafe fn reach(&self, axis: Vec3, center: f32) -> [f32; 2] {
        let (pos, r) = self.place();
        let kind = match self.kind as u16 {
            kind::BOX => Kind::Box,
            kind::SPHERE => Kind::Sphere,
            _ => Kind::Cylinder,
        };
        let size = solid(self.inner()).size;
        extent(kind, &[size[0], size[1], size[2]], pos, &r, axis, center)
    }

    unsafe fn enter(&mut self, space: *mut Space) {
        if !self.holder.is_null() {
            dSpaceAdd(space, self.holder.cast());
        }
    }

    unsafe fn set_body(&mut self, body: *mut Body) {
        if !self.holder.is_null() {
            dGeomSetBody(self.holder.cast(), body);
        }
    }
}

unsafe fn place_in(holder: *mut Transform) -> (Vec3, Matrix3) {
    let (inner, outer) = (solid(dGeomTransformGetGeom(holder)), solid(holder.cast()));
    let mut r = [0.0; 12];
    let pos = final_pose(*inner.pos, &*inner.rot.cast(), *outer.pos, &*outer.rot.cast(), &mut r);
    (pos, r)
}

const _: () = assert!(std::mem::offset_of!(PartShapes, material) == 48 && std::mem::offset_of!(PartShapes, space) == 16);

/// `XrRsPhGeoms`: what a `CPHGeometryOwner` has. C++ sees all up to `is_built`.
#[repr(C)]
pub struct PartShapes {
    pub(super) mass_center: Vec3,
    pub(super) volume: f32,
    /// `m_group`: the space that all of them are in, as long as there are any
    pub(super) space: *mut Space,
    /// `m_phys_ref_object`
    pub(super) holder: *mut c_void,
    /// For each contact with the level
    level_contact: Option<LevelCallback>,
    contact: Option<Callback>,
    material: u16,
    pub(super) is_built: bool,

    all: Vec<*mut GameShape>,
}

impl PartShapes {
    pub(super) fn count(&self) -> u16 {
        self.all.len() as u16
    }

    pub(super) fn at(&self, i: u16) -> *mut GameShape {
        self.all[usize::from(i)]
    }

    pub(super) fn has(&self, shape: *mut GameShape) -> bool {
        self.all.contains(&shape)
    }

    /// Shape number `i` of those that it has, without its transform
    pub(super) unsafe fn shape(&self, i: u16) -> Option<*mut Geom> {
        self.all.get(i as usize).map(|&shape| (*shape).inner())
    }

    pub(super) fn game_shape(&self, i: u16) -> Option<*mut GameShape> {
        self.all.get(i as usize).copied()
    }

    pub(super) unsafe fn bone(&self, i: u16) -> u16 {
        (*self.all[i as usize]).bone
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// `SetScale`: every shape, and its place in the part, gets another size. The mass center has it already.
    pub(super) unsafe fn scale(&self, before: Vec3, now: Vec3) {
        // `fmaxf`
        let largest = |v: Vec3| v.x.max(v.y.max(v.z));
        self.each(|shape| {
            let mut size = Vec3::ZERO;
            xr_rs_ph_geom_size(shape, &mut size);
            match shape.kind as u16 {
                kind::BOX => {
                    // The other way round for y and z
                    let swap = |v: Vec3| Vec3::new(v.x, v.z, v.y);
                    size = size.div_v(swap(before)).mul_v(swap(now));
                }
                kind::SPHERE => size.x = size.x / largest(before) * largest(now),
                _ => {
                    size.x = size.x / before.x.max(before.y) * now.x.max(now.y);
                    size.y = size.y / before.z * now.z;
                }
            }
            xr_rs_ph_geom_set_size(shape, &size);
            let place = shape.form().center().mul_v(now).sub(self.mass_center);
            dGeomSetPosition(shape.inner(), place.x, place.y, place.z);
        });
    }

    unsafe fn each(&self, mut act: impl FnMut(&mut GameShape)) {
        for &shape in &self.all {
            act(&mut *shape);
        }
    }

    /// `group_add`
    unsafe fn enter(&mut self, shape: *mut GameShape) {
        if self.space.is_null() {
            self.space = dSimpleSpaceCreate(null_mut()).cast();
            dSpaceSetCleanup(self.space, 0);
        }
        (*shape).enter(self.space);
    }

    /// `group_remove`
    unsafe fn leave(&mut self, shape: *mut GameShape) {
        if !(*shape).holder.is_null() {
            dSpaceRemove(self.space, (*shape).holder.cast());
        }
        if dSpaceGetNumGeoms(self.space) == 0 {
            self.destroy_space();
        }
    }

    unsafe fn destroy_space(&mut self) {
        if !self.space.is_null() {
            dGeomDestroy(self.space.cast());
            self.space = null_mut();
        }
    }

    /// `build_Geom`
    unsafe fn build(&mut self, shape: *mut GameShape, position: u16) {
        (*shape).build(self.mass_center);
        let inner = (*shape).inner();
        let data = own_data(inner);
        data.material = self.material;
        data.callback = self.level_contact;
        if self.contact.is_some() {
            dGeomUserDataSetObjectContactCallback(inner, self.contact);
        }
        data.others[0] = self.holder;
        data.element = position;
        self.enter(shape);
    }

    /// `get_mc_vs_transform`: the mass center of the part at `pose`
    pub(super) fn mass_center_at(&self, pose: &Matrix) -> Vec3 {
        pose.transform_tiny(self.mass_center)
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_geometry.h -------------------------------------------

// One shape

pub(crate) unsafe fn xr_rs_ph_geom_build(shape: &mut GameShape, mass_center: &Vec3) {
    shape.build(*mass_center);
}

pub(crate) unsafe fn xr_rs_ph_geom_destroy(shape: &mut GameShape) {
    shape.destroy();
}

pub(crate) unsafe fn xr_rs_ph_geom_set_body(shape: &mut GameShape, body: *mut Body) {
    shape.set_body(body);
}

pub(crate) fn xr_rs_ph_geom_center(shape: &mut GameShape) -> *const Vec3 {
    shape.form().center()
}

/// Half of the sides of a box, or the radius and the height
pub(crate) unsafe fn xr_rs_ph_geom_size(shape: &mut GameShape, out: *mut Vec3) {
    let inner = if shape.holder.is_null() { null_mut() } else { shape.inner() };
    *out = match shape.form() {
        Form::Cuboid(_) if !inner.is_null() => {
            let size = solid(inner).size;
            Vec3::new(size[0], size[1], size[2]).mul(0.5)
        }
        Form::Cuboid(b) => b.halfsize,
        Form::Sphere(s) => Vec3::new(s.r, 0.0, 0.0),
        Form::Cylinder(c) => Vec3::new(c.radius, c.height, 0.0),
    };
}

/// The other way round. The shape has to be built.
pub(crate) unsafe fn xr_rs_ph_geom_set_size(shape: &mut GameShape, size: &Vec3) {
    let inner = shape.inner().cast();
    match shape.form() {
        Form::Cuboid(b) => {
            b.halfsize = *size;
            dGeomBoxSetLengths(inner, size.x * 2.0, size.y * 2.0, size.z * 2.0);
        }
        Form::Sphere(s) => {
            s.r = size.x;
            dGeomSphereSetRadius(inner, size.x);
        }
        Form::Cylinder(c) => {
            (c.radius, c.height) = (size.x, size.y);
            dGeomCylinderSetParams(inner, size.x, size.y);
        }
    }
}

pub(crate) unsafe fn xr_rs_ph_geom_pose(shape: &GameShape, out: *mut Matrix) {
    *out = shape.pose();
}

/// `get_Box`: the pose of the box around it, and the lengths of its sides
pub(crate) unsafe fn xr_rs_ph_geom_box(shape: &GameShape, pose: *mut Matrix, size: *mut Vec3) {
    let mut m = shape.pose();
    let axes = [m.i, m.j, m.k];
    let reach = axes.map(|axis| shape.reach(axis, 0.0));
    let mut around = BoxOf { axes, low: reach.map(|r| r[0]), high: reach.map(|r| r[1]), size: Vec3::ZERO, middle: Vec3::ZERO };
    around.decide();
    m.c = around.middle;
    (*pose, *size) = (m, around.size);
}

/// `set_local_form_bt`: to another place in its body, whatever its own place is
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geom_put(shape: &mut GameShape, pose: &Matrix) {
    let inner = shape.inner();
    dGeomSetRotation(inner, &ode_matrix(pose.i, pose.j, pose.k));
    dGeomSetPosition(inner, pose.c.x, pose.c.y, pose.c.z);
}

/// `CPHPositionsPairs::Positions`: where it was and where it is now
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geom_way(shape: &GameShape, from: *mut *const Vec3, to: *mut *const Vec3) {
    dGeomGetAABB(shape.holder.cast(), &mut [0.0; 6]); // finds its place anew, but only if the holder has moved
    *from = own_data(shape.inner()).last_pos.as_ptr().cast();
    *to = (*shape.holder).final_pos.as_ptr().cast();
}

// All shapes of a part

pub(crate) fn xr_rs_ph_geoms_new(material: u16, level_contact: Option<LevelCallback>) -> *mut PartShapes {
    Box::into_raw(Box::new(PartShapes {
        mass_center: Vec3::ZERO,
        volume: 0.0,
        space: null_mut(),
        holder: null_mut(),
        level_contact,
        contact: None,
        material,
        is_built: false,
        all: Vec::new(),
    }))
}

/// The C++ has deleted the shapes already.
pub(crate) unsafe fn xr_rs_ph_geoms_delete(part: *mut PartShapes) {
    (*part).destroy_space();
    drop(Box::from_raw(part));
}

#[no_mangle]
pub extern "C" fn xr_rs_ph_geoms_count(part: &PartShapes) -> u32 {
    part.all.len() as u32
}

/// The `CODEGeom`. Null: there are not so many.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_at(part: &PartShapes, i: u32) -> *mut c_void {
    part.all.get(i as usize).map_or(null_mut(), |&shape| (*shape).game)
}

/// `GeomByBoneID`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_of_bone(part: &PartShapes, bone: u16) -> *mut c_void {
    part.all.iter().find(|&&shape| (*shape).bone == bone).map_or(null_mut(), |&shape| (*shape).game)
}

/// `add_Shape`, before the part is built. `way`: the pose of the bone that it belongs to in the part, or null. No side of a box is
/// thinner than 1 cm.
pub(crate) unsafe fn xr_rs_ph_geoms_push(part: &mut PartShapes, shape: *mut GameShape, way: *const Matrix) {
    if let Some(way) = way.as_ref() {
        (*shape).form().shift(way);
    }
    if let Form::Cuboid(b) = (*shape).form() {
        for side in [&mut b.halfsize.x, &mut b.halfsize.y, &mut b.halfsize.z] {
            if *side < 0.005 {
                *side = 0.005;
            }
        }
    }
    part.all.push(shape);
}

/// `add_Box`, `add_Sphere`, `add_Cylinder`: see [`GameShape::new`].
pub(crate) unsafe fn xr_rs_ph_geoms_add(part: &mut PartShapes, kind: i32, form: *const c_void) {
    xr_rs_ph_geoms_push(part, GameShape::new(kind, form), core::ptr::null());
}

/// `add_geom`: one that is built already
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_take(part: &mut PartShapes, shape: *mut GameShape) {
    part.all.push(shape);
    part.enter(shape);
}

/// `remove_geom`
pub(crate) unsafe fn xr_rs_ph_geoms_remove(part: &mut PartShapes, shape: *mut GameShape) {
    part.leave(shape);
    part.all.retain(|&other| other != shape);
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_build(part: &mut PartShapes) {
    if part.is_built {
        return;
    }
    for i in 0..part.all.len() {
        part.build(part.all[i], i as u16);
    }
    part.is_built = true;
}

/// The space stays, for it may be in that of the object.
pub(crate) unsafe fn xr_rs_ph_geoms_destroy(part: &mut PartShapes) {
    if part.is_built {
        part.each(|shape| shape.destroy());
        part.is_built = false;
    }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_destroy_space(part: &mut PartShapes) {
    part.destroy_space();
}

pub(crate) unsafe fn xr_rs_ph_geoms_set_body(part: &mut PartShapes, body: *mut Body) {
    part.each(|shape| shape.set_body(body));
}

/// `PassEndGeoms`: the shapes `from..to` go to another part when an object breaks. They get into its space with its body.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_pass(part: &mut PartShapes, from: u16, to: u16, other: &mut PartShapes) {
    let shift = to.wrapping_sub(from);
    for i in from as usize..part.all.len() {
        let shape = part.all[i];
        if i < to as usize {
            part.leave(shape);
            (*shape).set_body(null_mut());
        }
        let data = own_data((*shape).inner());
        data.element = data.element.wrapping_sub(shift);
    }
    other.all.extend(part.all.drain(from as usize..to as usize));
    other.is_built = true;
}

/// `ReInitDynamics`: all of them into a new body and into the space
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_enter(part: &mut PartShapes, body: *mut Body) {
    for i in 0..part.all.len() {
        let shape = part.all[i];
        (*shape).put(part.mass_center);
        (*shape).set_body(body);
        part.enter(shape);
    }
}

/// `move_local_basis`: the part has got another bone.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_shift(part: &mut PartShapes, way: &Matrix) {
    part.each(|shape| shape.form().shift(way));
}

/// `setStaticForm`: without a body
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_put_static(part: &mut PartShapes, pose: &Matrix) {
    if !part.is_built {
        return;
    }
    let (at, r) = (part.mass_center_at(pose), ode_matrix(pose.i, pose.j, pose.k));
    part.each(|shape| {
        dGeomSetPosition(shape.holder.cast(), at.x, at.y, at.z);
        dGeomSetRotation(shape.holder.cast(), &r);
    });
}

/// `calc_volume_data`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_find_volume(part: &mut PartShapes) {
    let mut volume = 0.0;
    part.each(|shape| volume += shape.form().volume());
    part.volume = volume;
}

/// `get_mc_data`: volume and mass center
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_find_center(part: &mut PartShapes) {
    let (mut volume, mut center) = (0.0, Vec3::ZERO);
    part.each(|shape| {
        let mut form = shape.form();
        let own = form.volume();
        volume += own;
        center = center.add(form.center().mul(own));
    });
    part.volume = volume;
    part.mass_center = center.mul(1.0 / volume);
}

/// `calculate_it_data_use_density`: adds the masses of the shapes, relative to `center`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_mass(part: &PartShapes, center: &Vec3, density: f32, sum: &mut Mass) {
    part.each(|shape| mass::add(sum, &shape.form().mass(*center, density)));
}

/// `t_get_extensions`
pub(crate) unsafe fn xr_rs_ph_geoms_reach(part: &PartShapes, axis: &Vec3, center: f32, low: &mut f32, high: &mut f32) {
    (*low, *high) = (f32::INFINITY, f32::NEG_INFINITY);
    part.each(|shape| {
        let [from, to] = shape.reach(*axis, center);
        if *low > from {
            *low = from;
        }
        if *high < to {
            *high = to;
        }
    });
}

/// `get_MaxAreaDir`: where the largest side of the first shape faces. Changes nothing if that is no box.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_largest_side(part: &PartShapes, out: *mut Vec3) {
    let Some(&first) = part.all.first() else { return };
    if (*first).kind as u16 != kind::BOX {
        return;
    }
    let (inner, outer) = (solid((*first).inner()), solid((*first).holder.cast()));
    *out = largest_side(&[inner.size[0], inner.size[1], inner.size[2]], &*inner.rot.cast(), Some(&*outer.rot.cast()));
}

/// `getRadius`: of the last shape
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_radius(part: &PartShapes) -> f32 {
    part.all.last().map_or(0.0, |&shape| match (*shape).form() {
        Form::Cuboid(b) => b.halfsize.x,
        Form::Sphere(s) => s.r,
        Form::Cylinder(c) => c.radius,
    })
}

/// `clear_motion_history`: no shape was anywhere before, or each was where it is now.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_forget_way(part: &PartShapes, was_nowhere: bool) {
    part.each(|shape| {
        let inner = shape.inner();
        dGeomUserDataResetLastPos(inner);
        if !was_nowhere {
            let (inside, outer) = (solid(inner), solid(shape.holder.cast()));
            let at = (*outer.pos).add(transform(&*outer.rot.cast(), *inside.pos));
            own_data(inner).last_pos[..3].copy_from_slice(&[at.x, at.y, at.z]);
        }
    });
}

/// `clear_cashed_tries`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_forget_near(part: &PartShapes) {
    part.each(|shape| {
        if !shape.holder.is_null() {
            dGeomUserDataClearCashedTries(shape.inner());
        }
    });
}

unsafe fn each_built(part: &PartShapes, mut act: impl FnMut(*mut Geom)) {
    if part.is_built {
        part.each(|shape| {
            if !shape.holder.is_null() {
                act(shape.inner());
            }
        });
    }
}

/// `dSpacedGeometry`: the space of all shapes, or null
pub(super) fn shapes_as_one(part: &PartShapes) -> *mut Geom {
    if part.is_built {
        part.space.cast()
    } else {
        null_mut()
    }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_set_material(part: &mut PartShapes, material: u16) {
    part.material = material;
    each_built(part, |shape| own_data(shape).material = material);
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_set_ph_object(part: &PartShapes, object: *mut GameObject) {
    each_built(part, |shape| own_data(shape).object = object);
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_set_ref_object(part: &mut PartShapes, holder: *mut c_void) {
    part.holder = holder;
    each_built(part, |shape| own_data(shape).others[0] = holder);
}

pub(crate) unsafe fn xr_rs_ph_geoms_set_callback_data(part: &PartShapes, data: *mut c_void) {
    each_built(part, |shape| own_data(shape).callback_data = data);
}

pub(crate) unsafe fn xr_rs_ph_geoms_callback_data(part: &PartShapes) -> *mut c_void {
    match part.all.first() {
        Some(&first) if !(*first).holder.is_null() => own_data((*first).inner()).callback_data,
        _ => null_mut(),
    }
}

pub(crate) unsafe fn xr_rs_ph_geoms_set_contact(part: &mut PartShapes, callback: Option<LevelCallback>) {
    part.level_contact = callback;
    each_built(part, |shape| own_data(shape).callback = callback);
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_geoms_set_object_contact(part: &mut PartShapes, callback: Option<Callback>) {
    part.contact = callback;
    each_built(part, |shape| dGeomUserDataSetObjectContactCallback(shape, callback));
}

pub(crate) unsafe fn xr_rs_ph_geoms_add_object_contact(part: &mut PartShapes, callback: Option<Callback>) {
    if part.contact.is_none() {
        part.contact = callback;
    }
    each_built(part, |shape| dGeomUserDataAddObjectContactCallback(shape, callback));
}

pub(crate) unsafe fn xr_rs_ph_geoms_remove_object_contact(part: &mut PartShapes, callback: Option<Callback>) {
    if part.contact.map(|c| c as usize) == callback.map(|c| c as usize) {
        part.contact = None;
    }
    each_built(part, |shape| dGeomUserDataRemoveObjectContactCallback(shape, callback));
}

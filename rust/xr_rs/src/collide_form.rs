//! The shapes of objects that rays and zones test against, ported from
//! `src/xrEngine/xr_collide_form.cpp`: the bones of a model (`CCF_Skeleton`), the spheres and
//! boxes of a zone (`CCF_Shape`).
//!
//! [`Skeleton`] is what this code asks of a model.

use crate::area::{Found, Object, RayDefs};
use crate::cpp_list::List;
use crate::engine_core::lock::GameLock;
use crate::engine_cpp::say;
use crate::engine_device;
use crate::cdb::{OPT_CULL, OPT_ONLYFIRST, OPT_ONLYNEAREST};
use crate::graphics::model::Visual;
use crate::graphics::skeleton::body::{Body, Bones as Bones3d};
use crate::graphics::skin;
use crate::math::{Box3, Cylinder, Matrix, Obb, Pick, Plane, Sphere, Vec3};
use crate::object::{Form as Look, Object as GameObject};
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

/// `SBoneShape::EShapeType`
pub(crate) mod kind {
    pub const NONE: u16 = 0;
    pub const BOX: u16 = 1;
    pub const SPHERE: u16 = 2;
    pub const CYLINDER: u16 = 3;
}
/// `SBoneShape::sfNoPickable`
const NO_PICKABLE: u16 = 1 << 0;
/// The id of an element whose bone cannot be used.
const NO_BONE: u16 = u16::MAX;

/// `SBoneShape`: the shape of a bone, relative to the bone. `kind` says which one counts.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BoneShape {
    pub(crate) kind: u16,
    flags: u16,
    pub(crate) obb: Obb,
    pub(crate) sphere: Sphere,
    pub(crate) cylinder: Cylinder,
}

impl BoneShape {
    /// Rays go through it: `sfNoPickable`
    pub(crate) fn is_no_pickable(&self) -> bool {
        self.flags & NO_PICKABLE != 0
    }

    /// `sfNoPhysics`
    pub(crate) fn is_no_physics(&self) -> bool {
        self.flags & 1 << 2 != 0
    }

    /// It is gone when it has come off: `sfRemoveAfterBreak`
    pub(crate) fn vanishes(&self) -> bool {
        self.flags & 1 << 1 != 0
    }

    pub(crate) fn flags(&self) -> u16 {
        self.flags
    }
}

/// A box placed in the world.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct PlacedBox {
    /// From the world to the box.
    inverse: Matrix,
    half_size: Vec3,
}

/// The union in `CCF_Skeleton::SElement`. Any bits make a valid number, so reading the wrong one
/// gives nonsense but is not undefined.
#[repr(C)]
#[derive(Clone, Copy)]
union Placed {
    obb: PlacedBox,
    sphere: Sphere,
    cylinder: Cylinder,
}

/// `CCF_Skeleton::SElement`: the shape of a bone, placed in the world.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Element {
    placed: Placed,
    kind: u16,
    bone: u16,
}

/// What a bone looks like
#[derive(Clone, Copy)]
pub(crate) enum Solid {
    Box { to_box: Matrix, half_size: Vec3 },
    Sphere(Sphere),
    Cylinder(Cylinder),
}

/// Does a hit count? One from the inside does only if back sides do.
fn counts(pick: Pick, cull: bool) -> bool {
    pick == Pick::OriginOutside || (!cull && pick == Pick::OriginInside)
}

/// `RAYvsOBB`: shortens `range` to the hit, if there is one.
///
/// Most bones are boxes, and a ray tests dozens of them, so this does the work of
/// [`Matrix::transform_tiny`], [`Box3::pick2`] and the distance for x, y and z at the same time. Every
/// number comes out of the same steps in the same order.
fn ray_box(b: &PlacedBox, start: Vec3, dir: Vec3, range: &mut f32, cull: bool) -> bool {
    use core::arch::x86_64::*;
    const XYZ: i32 = 0b111; // the fourth lane has no meaning

    // SAFETY: every x86-64 processor has SSE2, and a row of the matrix has four numbers.
    unsafe {
        let m: *const f32 = core::ptr::from_ref(&b.inverse).cast();
        let [i, j, k, c] = [0, 4, 8, 12].map(|at| _mm_loadu_ps(m.add(at)));
        let turn = |v: Vec3| {
            let xy = _mm_add_ps(_mm_mul_ps(_mm_set1_ps(v.x), i), _mm_mul_ps(_mm_set1_ps(v.y), j));
            _mm_add_ps(xy, _mm_mul_ps(_mm_set1_ps(v.z), k))
        };
        let start = _mm_add_ps(turn(start), c);
        let max = _mm_setr_ps(b.half_size.x, b.half_size.y, b.half_size.z, 0.0);
        let min = _mm_xor_ps(max, _mm_set1_ps(-0.0));

        let below = _mm_cmplt_ps(start, min);
        let outside = _mm_or_ps(below, _mm_cmpgt_ps(start, max));
        if _mm_movemask_ps(outside) & XYZ == 0 {
            // The distance to itself: 0, or NaN if it is nowhere.
            let nowhere = _mm_sub_ps(start, start);
            let somewhere = _mm_movemask_ps(_mm_cmpeq_ps(nowhere, nowhere)) & XYZ == XYZ;
            let hit = !cull && somewhere && 0.0 < *range * *range;
            if hit {
                *range = 0.0;
            }
            return hit;
        }

        // How far it is to the nearer sides. Asked of the bits, so -0 and denormals are a direction.
        let dir = turn(dir);
        let side = _mm_or_ps(_mm_and_ps(below, min), _mm_andnot_ps(below, max));
        let still = _mm_castsi128_ps(_mm_cmpeq_epi32(_mm_castps_si128(dir), _mm_setzero_si128()));
        let reaches = _mm_andnot_ps(still, outside);
        let t = _mm_div_ps(_mm_sub_ps(side, start), dir);
        let t = _mm_or_ps(_mm_and_ps(reaches, t), _mm_andnot_ps(reaches, _mm_set1_ps(-1.0)));
        let mut each = [0.0f32; 4];
        _mm_storeu_ps(each.as_mut_ptr(), t);
        let mut plane = usize::from(each[1] > each[0]);
        if each[2] > each[plane] {
            plane = 2;
        }
        let t = each[plane];
        if t.is_sign_negative() {
            return false;
        }

        // Where it goes through the plane of that side: in the box?
        let point = _mm_add_ps(start, _mm_mul_ps(_mm_set1_ps(t), dir));
        let misses = _mm_movemask_ps(_mm_or_ps(_mm_cmplt_ps(point, min), _mm_cmpgt_ps(point, max)));
        if misses & XYZ & !(1 << plane) != 0 {
            return false;
        }
        let mut way = [0.0f32; 4];
        _mm_storeu_ps(way.as_mut_ptr(), _mm_sub_ps(point, start));
        let mut to_side = [0.0f32; 4];
        _mm_storeu_ps(to_side.as_mut_ptr(), _mm_sub_ps(side, start));
        way[plane] = to_side[plane];
        let d = way[0] * way[0] + way[1] * way[1] + way[2] * way[2];
        if d < *range * *range {
            *range = d.sqrt();
            return true;
        }
        false
    }
}

impl Element {
    fn new(bone: u16, kind: u16) -> Element {
        let placed = Placed { obb: PlacedBox { inverse: Matrix::IDENTITY, half_size: Vec3::ZERO } };
        Element { placed, kind, bone }
    }

    fn valid(&self) -> bool {
        self.bone != NO_BONE && self.kind != kind::NONE
    }

    /// Distance to where the ray enters it, if that is less than the range.
    fn ray(&self, ray: &RayDefs) -> Option<f32> {
        let cull = ray.flags & OPT_CULL != 0;
        let mut range = ray.range;
        let (start, dir) = (ray.start, ray.dir);
        // Safe: see `Placed`.
        let hit = unsafe {
            match self.kind {
                kind::BOX => ray_box(&self.placed.obb, start, dir, &mut range, cull),
                kind::SPHERE => counts(self.placed.sphere.intersect(start, dir, &mut range), cull),
                kind::CYLINDER => counts(self.placed.cylinder.intersect(start, dir, &mut range), cull),
                _ => false,
            }
        };
        hit.then_some(range)
    }

    /// None if it has no shape
    pub(crate) fn solid(&self) -> Option<Solid> {
        // Safe: see `Placed`.
        unsafe {
            match self.kind {
                kind::BOX => Some(Solid::Box { to_box: self.placed.obb.inverse, half_size: self.placed.obb.half_size }),
                kind::SPHERE => Some(Solid::Sphere(self.placed.sphere)),
                kind::CYLINDER => Some(Solid::Cylinder(self.placed.cylinder)),
                _ => None,
            }
        }
    }

    /// `SElement::center`
    pub(crate) fn center(&self) -> Option<Vec3> {
        // Safe: see `Placed`.
        unsafe {
            match self.kind {
                kind::BOX => {
                    let m = &self.placed.obb.inverse;
                    Some(Vec3::new(-m.c.dot(m.i), -m.c.dot(m.j), -m.c.dot(m.k)))
                }
                kind::SPHERE => Some(self.placed.sphere.p),
                kind::CYLINDER => Some(self.placed.cylinder.center),
                _ => None,
            }
        }
    }

    /// Moves it to where the bone is now. A box that cannot be inverted is switched off; then
    /// this returns where it would have been.
    fn place(&mut self, shape: &BoneShape, bone: &Matrix, to_world: &Matrix) -> Result<(), Vec3> {
        match self.kind {
            kind::BOX => {
                let place = to_world.mul_43(&bone.mul_43(&shape.obb.xform()));
                let Some(inverse) = place.try_invert() else {
                    self.bone = NO_BONE;
                    return Err(place.c);
                };
                self.placed.obb = PlacedBox { inverse, half_size: shape.obb.halfsize };
            }
            kind::SPHERE => {
                let p = to_world.transform_tiny(bone.transform_tiny(shape.sphere.p));
                self.placed.sphere = Sphere::new(p, shape.sphere.r);
            }
            kind::CYLINDER => {
                let c = &shape.cylinder;
                self.placed.cylinder = Cylinder {
                    center: to_world.transform_tiny(bone.transform_tiny(c.center)),
                    direction: to_world.transform_dir(bone.transform_dir(c.direction)),
                    ..*c
                };
            }
            _ => {}
        }
        Ok(())
    }
}

/// The model that shapes are made for.
pub trait Skeleton {
    /// One bit per visible bone.
    fn visible_bones(&self) -> u64;
    /// The box around the whole model.
    fn bounds(&self) -> Box3;
    fn bone_count(&self) -> u16;
    /// None if the bone is hidden.
    fn visible_shape(&self, bone: u16) -> Option<&BoneShape>;
    fn shape(&self, bone: u16) -> &BoneShape;
    /// Where the bone is in the model. Another thread may be moving it.
    fn transform(&self, bone: u16) -> Matrix;
}

/// The bones of one model that rays can hit, in the order of the bones.
#[derive(Default)]
pub struct Bones {
    /// The visible bones when the list was made.
    visible: u64,
    /// How many bones the model had
    count: u16,
    elements: Vec<Element>,
}

impl Bones {
    /// The first half of `CCF_Skeleton::BuildState`: makes the list again if other bones have become
    /// visible, or it is another model, and then the bounds are those of the model.
    fn list(&mut self, model: &impl Skeleton, aabb: &mut Box3, sphere: &mut Sphere) {
        let now = (model.visible_bones(), model.bone_count());
        if self.visible == now.0 && (self.count == now.1 || self.elements.is_empty()) {
            return;
        }
        (self.visible, self.count) = now;
        self.elements.clear();
        *aabb = model.bounds();
        let (p, r) = aabb.sphere();
        *sphere = Sphere::new(p, r);
        for bone in 0..model.bone_count() {
            let Some(shape) = model.visible_shape(bone) else { continue };
            if shape.kind != kind::NONE && shape.flags & NO_PICKABLE == 0 {
                self.elements.push(Element::new(bone, shape.kind));
            }
        }
    }

    /// `CCF_Skeleton::BuildState`: moves the shapes to where the bones are. `unusable` hears of a bone whose box
    /// is flat at this place in the world.
    pub fn place(&mut self, model: &impl Skeleton, to_world: &Matrix, aabb: &mut Box3, sphere: &mut Sphere, unusable: &dyn Fn(u16, Vec3)) {
        self.list(model, aabb, sphere);
        for element in self.elements.iter_mut().filter(|e| e.valid()) {
            let bone = element.bone;
            if let Err(at) = element.place(model.shape(bone), &model.transform(bone), to_world) {
                unusable(bone, at);
            }
        }
    }
}

/// `CCF_Skeleton::BuildTopLevel`: the bounds follow those of the model halfway.
pub fn follow_bounds(aabb: &mut Box3, sphere: &mut Sphere, model_box: &Box3, model_sphere: &Sphere) {
    let halfway = Box3 { min: aabb.min.average(model_box.min), max: aabb.max.average(model_box.max) };
    *aabb = halfway.grow(Vec3::splat(0.05));
    *sphere = Sphere::new(sphere.p.average(model_sphere.p), (sphere.r + model_sphere.r) * 0.5);
}

/// The first half of `CCF_Skeleton::_RayQuery`: can the ray hit the object at all?
pub fn ray_bounds(to_world: &Matrix, sphere: &Sphere, ray: &RayDefs) -> bool {
    let world = Sphere::new(to_world.transform_tiny(sphere.p), sphere.r);
    let hits = world.intersect_points(ray.start, ray.dir, ray.range);
    match hits.result {
        Pick::None => false,
        Pick::OriginInside => true,
        // Not `<=`: C++ lets NaN through.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        Pick::OriginOutside => !(hits.at[0] > ray.range),
    }
}

/// The second half: hands `found` the distance and the bone of every hit.
pub fn ray_elements(elements: &[Element], ray: &RayDefs, mut found: impl FnMut(f32, u16)) -> bool {
    let mut hit = false;
    for e in elements.iter().filter(|e| e.valid()) {
        if let Some(range) = e.ray(ray) {
            hit = true;
            found(range, e.bone);
            if ray.flags & OPT_ONLYFIRST != 0 {
                break;
            }
        }
    }
    hit
}

/// `CCF_Skeleton::_ElementCenter`: the middle of a bone's shape in the world.
///
/// The list is in the order of the bones, but for those switched off, which have the highest
/// number wherever they are. So the steps of the search count: they are those of `lower_bound`.
pub fn element_center(elements: &[Element], bone: u16) -> Option<Vec3> {
    let (mut first, mut count) = (0, elements.len());
    while count > 0 {
        let half = count / 2;
        if elements[first + half].bone < bone {
            first += half + 1;
            count -= half + 1;
        } else {
            count = half;
        }
    }
    elements.get(first).filter(|e| e.bone == bone)?.center()
}

// ---- zones -------------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ZoneBox {
    /// From the box, which is one unit wide, to the zone.
    pub(crate) place: Matrix,
    inverse: Matrix,
}

/// `CCF_Shape::shape_data`. As with [`Placed`], reading the wrong one is not undefined.
#[repr(C)]
#[derive(Clone, Copy)]
union ZoneData {
    sphere: Sphere,
    unit_box: ZoneBox,
}

/// `CCF_Shape::shape_def`: a sphere or a box, relative to the zone.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ZoneShape {
    kind: i32,
    data: ZoneData,
}

pub(crate) enum Zone<'a> {
    Sphere(&'a Sphere),
    Box(&'a ZoneBox),
}

impl ZoneShape {
    fn new_box(place: &Matrix) -> ZoneShape {
        ZoneShape { kind: 1, data: ZoneData { unit_box: ZoneBox { place: *place, inverse: place.invert() } } }
    }

    pub(crate) fn get(&self) -> Option<Zone<'_>> {
        // Safe: see `ZoneData`.
        unsafe {
            match self.kind {
                0 => Some(Zone::Sphere(&self.data.sphere)),
                1 => Some(Zone::Box(&self.data.unit_box)),
                _ => None,
            }
        }
    }
}

/// The corners of a box one unit wide that is moved by `m`, in the order of C++.
pub(crate) fn corners(m: &Matrix) -> [Vec3; 8] {
    const H: f32 = 0.5;
    [
        Vec3::new(-H, -H, -H),
        Vec3::new(-H, -H, H),
        Vec3::new(-H, H, H),
        Vec3::new(-H, H, -H),
        Vec3::new(H, H, H),
        Vec3::new(H, H, -H),
        Vec3::new(H, -H, H),
        Vec3::new(H, -H, -H),
    ]
    .map(|corner| m.transform_tiny(corner))
}

/// The planes of its sides, made one at a time.
pub(crate) fn sides(corners: &[Vec3; 8]) -> impl Iterator<Item = Plane> + '_ {
    const SIDES: [[usize; 3]; 6] = [[0, 3, 5], [1, 2, 3], [6, 5, 4], [4, 2, 1], [3, 2, 4], [1, 0, 6]];
    SIDES.iter().map(|&[a, b, c]| Plane::from_points(corners[a], corners[b], corners[c]))
}

/// `CCF_Shape::_RayQuery`: hands `found` the distance and the number of every shape that is hit.
pub fn ray_zone(
    to_world: &Matrix,
    bounds: &Sphere,
    shapes: &[ZoneShape],
    ray: &RayDefs,
    mut found: impl FnMut(f32, u32),
) -> bool {
    let cull = ray.flags & OPT_CULL != 0;
    let from_world = to_world.invert();
    let start = from_world.transform_tiny(ray.start);
    let dir = from_world.transform_dir(ray.dir);
    if !bounds.intersect_line(start, dir) {
        return false;
    }
    let mut any = false;
    for (i, shape) in shapes.iter().enumerate() {
        let mut range = ray.range;
        let hit = match shape.get() {
            Some(Zone::Sphere(s)) => counts(s.intersect(start, dir, &mut range), cull),
            Some(Zone::Box(b)) => {
                let unit = Box3 { min: Vec3::splat(-0.5), max: Vec3::splat(0.5) };
                let (pick, at) = unit.pick2(b.inverse.transform_tiny(start), b.inverse.transform_dir(dir));
                // From a point in the box's own space to one in the zone's, as in C++.
                let d = at.distance_to_sqr(start);
                let hit = counts(pick, cull) && d < range * range;
                if hit {
                    range = d.sqrt();
                }
                hit
            }
            None => false,
        };
        if hit {
            any = true;
            found(range, i as u32);
            if ray.flags & OPT_ONLYFIRST != 0 {
                break;
            }
        }
    }
    any
}

/// `CCF_Shape::ComputeBounds`. A zone without shapes keeps its sphere.
pub fn zone_bounds(shapes: &[ZoneShape], aabb: &mut Box3, sphere: &mut Sphere) {
    let mut bounds = Box3 { min: Vec3::splat(f32::MAX), max: Vec3::splat(-f32::MAX) };
    let mut around_box = shapes.len() > 1;
    for shape in shapes {
        match shape.get() {
            Some(Zone::Sphere(s)) => {
                bounds = bounds.modify(s.p.sub_s(s.r)).modify(s.p.add_s(s.r));
                *sphere = *s;
            }
            Some(Zone::Box(b)) => {
                bounds = corners(&b.place).iter().fold(bounds, |bounds, &p| bounds.modify(p));
                around_box = true;
            }
            None => {}
        }
    }
    *aabb = bounds;
    if around_box {
        let (p, r) = bounds.sphere();
        *sphere = Sphere::new(p, r);
    }
}

/// `CCF_Shape::Contact`: does the sphere touch any of the shapes?
pub fn zone_contact(to_world: &Matrix, shapes: &[ZoneShape], sphere: &Sphere) -> bool {
    shapes.iter().any(|shape| match shape.get() {
        Some(Zone::Sphere(s)) => {
            sphere.intersect_sphere(&Sphere::new(to_world.transform_tiny(s.p), s.r))
        }
        Some(Zone::Box(b)) => inside(sides(&corners(&to_world.mul_43(&b.place))), sphere),
        None => false,
    })
}

/// No plane has the whole sphere in front of it.
fn inside(mut planes: impl Iterator<Item = Plane>, sphere: &Sphere) -> bool {
    !planes.any(|p| p.classify(sphere.p) > sphere.r)
}

// ---- the shapes that the game has ---------------------------------------------------------

/// `ICollisionForm`: what rays hit of an object. C++ reads the first half, and the shapes of a zone.
#[repr(C)]
pub struct Form {
    /// `CObject`. Null for that of an attachment, whose hits are like those of the level
    owner: Object,
    /// `IRenderable::renderable` of the owner: where it is, and its model
    look: *const Look,
    /// Around it, in its own space
    bounds: UnsafeCell<(Box3, Sphere)>,
    /// `ECollisionFormType`: 0 for a model, 1 for a zone
    kind: i32,
    /// Only what is seen of the model is hit, not all of the shape of a bone.
    is_exact: bool,
    /// Of a zone
    shapes: List<ZoneShape>,
    /// Of a model
    placed: Option<Box<Placing>>,
    face: *const Face,
}

const _: () = {
    assert!(offset_of!(Form, bounds) == 16 && offset_of!(Form, kind) == 56 && offset_of!(Form, is_exact) == 60);
    assert!(offset_of!(Form, shapes) == 64 && size_of::<Form>() == 104);
    assert!(size_of::<(Box3, Sphere)>() == 40 && offset_of!((Box3, Sphere), 1) == 24);
};

/// `XrRsFormFace`: what is special about a kind of owners
#[repr(C)]
pub struct Face {
    /// Its bones have to be calculated before they are asked.
    pub(crate) calculates: bool,
    /// The bone's box is flat at this place in the world, so it was switched off. For the log
    pub(crate) unusable: unsafe extern "C" fn(form: *const Form, bone: u32, at: *const Vec3),
    /// The bones have been placed. May be null
    pub(crate) placed: Option<unsafe extern "C" fn(form: *const Form)>,
}

/// The bones of a model where they were last
#[derive(Default)]
pub struct Placing {
    lock: RwLock<()>,
    /// Changed under the lock, as the bounds of the form
    bones: UnsafeCell<Bones>,
    /// The frames in which they, and the bounds, were placed last
    frame: AtomicU32,
    bounds_frame: AtomicU32,
}

/// Keeps other threads from calculating the bones of a model while this exists. They are calculated in place, and
/// until a bone's callback has turned it, its matrix is that of a bone at rest: the barrel of a mounted gun, for one.
///
/// Waits for a moment only, and goes on without. Whoever asks may hold the lock of another model, whose callback
/// shoots a ray, and the thread it waits for may want just that lock.
struct Still<'a>(Option<&'a GameLock>);

impl Still<'_> {
    const PATIENCE: Duration = Duration::from_micros(100);

    unsafe fn of<'a>(lock: *mut c_void) -> Still<'a> {
        let lock = &*lock.cast::<GameLock>();
        if lock.try_enter() {
            return Still(Some(lock));
        }
        let start = Instant::now();
        loop {
            (0..32).for_each(|_| core::hint::spin_loop());
            if lock.try_enter() {
                return Still(Some(lock));
            }
            if start.elapsed() >= Still::PATIENCE {
                return Still(None);
            }
        }
    }
}

impl Drop for Still<'_> {
    fn drop(&mut self) {
        if let Some(lock) = self.0 {
            // SAFETY: this thread has it.
            unsafe { lock.leave() };
        }
    }
}

/// What a form asks of a model besides its bones
trait Model: Skeleton {
    fn sphere(&self) -> Sphere;
    fn lock(&self) -> *mut c_void;
    /// # Safety
    /// Callbacks of the game are called.
    unsafe fn calculate(&self);
    /// How far away the ray hits what is seen of the bone
    fn pick(&self, place: &Matrix, ray: &RayDefs, bone: u16) -> Option<f32>;
}

/// One of the engine
struct Real<'a> {
    visual: &'a Visual,
    body: &'a Body,
}

impl Skeleton for Real<'_> {
    fn visible_bones(&self) -> u64 {
        self.body.seen()
    }
    fn bounds(&self) -> Box3 {
        self.visual.around().0
    }
    fn bone_count(&self) -> u16 {
        Bones3d::count(self.body)
    }
    fn visible_shape(&self, bone: u16) -> Option<&BoneShape> {
        Bones3d::is_seen(self.body, bone).then(|| self.shape(bone))
    }
    fn shape(&self, bone: u16) -> &BoneShape {
        self.body.shape_of(bone)
    }
    fn transform(&self, bone: u16) -> Matrix {
        self.body.place_of(bone)
    }
}

impl Model for Real<'_> {
    fn sphere(&self) -> Sphere {
        self.visual.around().1
    }
    fn lock(&self) -> *mut c_void {
        self.body.critical_section()
    }
    unsafe fn calculate(&self) {
        self.body.calculate(false);
    }
    fn pick(&self, place: &Matrix, ray: &RayDefs, bone: u16) -> Option<f32> {
        let mut hit = skin::Picked::default();
        // SAFETY: the model of this body
        let is_hit = unsafe { skin::xr_rs_skin_pick(self.body, bone, place, &ray.start, &ray.dir, ray.range, &mut hit) } != 0;
        is_hit.then_some(hit.dist)
    }
}

impl Form {
    /// Of an `ICollisionForm` that is not null
    ///
    /// # Safety
    /// It stays as long as it is used.
    pub unsafe fn of<'a>(form: *const c_void) -> Option<&'a Form> {
        form.cast::<Form>().as_ref()
    }

    pub fn kind(&self) -> Option<crate::area::Form> {
        match self.kind {
            0 => Some(crate::area::Form::Object),
            1 => Some(crate::area::Form::Shape),
            _ => None,
        }
    }

    /// `getBBox`: around all of it, on the owner
    pub(crate) fn around(&self) -> Box3 {
        // SAFETY: as below
        unsafe { (&raw const (*self.bounds.get()).0).read() }
    }

    /// `getSphere`: around all of it, on the owner. It may be a frame old.
    pub fn sphere(&self) -> Sphere {
        // SAFETY: as C++ reads it, which takes no lock either
        unsafe { (&raw const (*self.bounds.get()).1).read() }
    }

    pub(crate) fn look(&self) -> *const Look {
        self.look
    }

    /// The shapes of all bones that have one, without the lock: for who hears that they have been placed
    pub(crate) unsafe fn each_solid(&self, each: impl FnMut(Solid)) {
        if let Some(placed) = &self.placed {
            (*placed.bones.get()).elements.iter().filter(|it| it.bone != u16::MAX).filter_map(Element::solid).for_each(each);
        }
    }

    /// The bones where they were placed last. None of a zone
    ///
    /// # Safety
    /// For the main thread, and only until something may place them again: as C++ has always read them, without the lock
    pub(crate) unsafe fn elements(&self) -> &[Element] {
        self.placed.as_ref().map_or(&[], |placed| &(*placed.bones.get()).elements)
    }

    /// `_ElementCenter`: the middle of a bone's shape. None if this is not the form of a model, and in it none if the bone has no shape
    pub fn element_center(&self, bone: u16) -> Option<Option<Vec3>> {
        // SAFETY: the bones are only changed under the lock.
        unsafe {
            let placed = self.placed.as_ref()?;
            let _guard = placed.read();
            Some(element_center(&(*placed.bones.get()).elements, bone))
        }
    }

    /// The ball around it, in the world
    pub fn ball_in_world(&self) -> Sphere {
        // SAFETY: as in C++, they are changed only when it is made or its bones are placed.
        let ball = unsafe { (*self.bounds.get()).1 };
        Sphere::new(self.place().transform_tiny(ball.p), ball.r)
    }

    /// `CCF_Shape::Contact`. Of a zone
    ///
    /// # Safety
    /// Both are there.
    pub unsafe fn is_touched_by(&self, thing: crate::object::Object) -> bool {
        let ball = match (thing.center(), thing.radius()) {
            (Some(center), Some(radius)) => Sphere::new(center, radius),
            _ => match Form::of(thing.shape()) {
                Some(form) => form.ball_in_world(),
                None => return false,
            },
        };
        zone_contact(&self.place(), &self.shapes, &ball)
    }

    /// Of a zone, in its own space
    pub(crate) fn zone_shapes(&self) -> &[ZoneShape] {
        &self.shapes
    }

    fn place(&self) -> Matrix {
        // SAFETY: the owner is there. It may be moving.
        unsafe { (&raw const (*self.look).place).read_unaligned() }
    }

    /// `_RayQuery`: adds what the ray hits. Of the nearest there is only one in the end, also of those that were there before.
    ///
    /// # Safety
    /// The owner is there. Of an attachment, callbacks of the game may be called.
    pub unsafe fn ray(&self, ray: &RayDefs, hits: &mut Vec<Found>) -> bool {
        let nearest = ray.flags & OPT_ONLYNEAREST != 0;
        let owner = self.owner;
        let before = hits.len();
        let mut add = |range: f32, element: i32| match hits.last_mut().filter(|_| nearest) {
            Some(last) if range < last.range => *last = Found { object: owner, range, element },
            Some(_) => {}
            None => hits.push(Found { object: owner, range, element }),
        };
        let Some(placed) = &self.placed else {
            let bounds = (*self.bounds.get()).1;
            return ray_zone(&self.place(), &bounds, &self.shapes, ray, |range, i| add(range, i as i32));
        };
        let visual = (&raw const (*self.look).visual).read_unaligned();
        if visual.is_null() {
            return false;
        }
        let visual = &*visual.cast::<Visual>();
        let Some(body) = visual.body() else { return false };
        let model = Real { visual, body };
        self.ray_model(placed, &model, ray, &mut add) && (!self.is_exact || self.keep_seen(&model, ray, hits, before))
    }

    unsafe fn ray_model(&self, placed: &Placing, model: &impl Model, ray: &RayDefs, add: &mut dyn FnMut(f32, i32)) -> bool {
        let frame = (&raw const (*engine_device::data()).frame).read_volatile();
        if placed.bounds_frame.load(Relaxed) != frame {
            let _guard = placed.write();
            placed.bounds_frame.store(frame, Relaxed);
            let (aabb, sphere) = &mut *self.bounds.get();
            follow_bounds(aabb, sphere, &model.bounds(), &model.sphere());
        }
        {
            let _guard = placed.read();
            if !ray_bounds(&self.place(), &(*self.bounds.get()).1, ray) {
                return false;
            }
        }
        // Or if the model changed between rays. Another thread may be placing them, but does so for this model.
        if placed.frame.load(Relaxed) != frame || (&raw const (*placed.bones.get()).visible).read_volatile() != model.visible_bones() {
            self.place_bones(placed, model, frame);
        }
        let _guard = placed.read();
        ray_elements(&(*placed.bones.get()).elements, ray, |range, bone| add(range, bone.into()))
    }

    unsafe fn place_bones(&self, placed: &Placing, model: &impl Model, frame: u32) {
        let face = &*self.face;
        if face.calculates {
            model.calculate();
        }
        // Before the lock: a callback of these bones may want that one for a ray.
        let _still = Still::of(model.lock());
        let _guard = placed.write();
        placed.frame.store(frame, Relaxed);
        let (aabb, sphere) = &mut *self.bounds.get();
        (*placed.bones.get()).place(model, &self.place(), aabb, sphere, &|bone, at| (face.unusable)(self, bone.into(), &at));
        if let Some(tell) = face.placed {
            tell(self);
        }
    }

    /// `CCF_DynamicMesh`: of the new hits only those of what is seen stay
    fn keep_seen(&self, model: &impl Model, ray: &RayDefs, hits: &mut Vec<Found>, before: usize) -> bool {
        let place = self.place();
        let mut i = 0;
        hits.retain_mut(|hit| {
            i += 1;
            if i <= before {
                return true;
            }
            let seen = model.pick(&place, ray, hit.element as u16);
            hit.range = seen.unwrap_or(hit.range);
            seen.is_some()
        });
        hits.len() > before
    }
}

/// `PickBone`: how far away the ray hits what is seen of this bone, on a model that is at `place`
///
/// # Safety
/// The model is there.
pub unsafe fn pick_bone(visual: *const c_void, place: &Matrix, bone: u16, start: Vec3, dir: Vec3, range: f32) -> Option<f32> {
    let body = visual.cast::<Visual>().as_ref()?.body()?;
    let mut hit = skin::Picked::default();
    (skin::xr_rs_skin_pick(body, bone, place, &start, &dir, range, &mut hit) != 0).then_some(hit.dist)
}

/// The same, with the normal of the triangle there
pub(crate) unsafe fn pick_bone_and_normal(visual: *const c_void, place: &Matrix, bone: u16, start: Vec3, dir: Vec3, range: f32) -> Option<(f32, Vec3)> {
    let body = visual.cast::<Visual>().as_ref()?.body()?;
    let mut hit = skin::Picked::default();
    (skin::xr_rs_skin_pick(body, bone, place, &start, &dir, range, &mut hit) != 0).then_some((hit.dist, hit.normal))
}

impl Placing {
    fn read(&self) -> RwLockReadGuard<'_, ()> {
        self.lock.read().unwrap_or_else(|e| e.into_inner())
    }
    fn write(&self) -> RwLockWriteGuard<'_, ()> {
        self.lock.write().unwrap_or_else(|e| e.into_inner())
    }
}

// ---- C interface, declared for C++ in src/xrEngine/xr_collide_form.h -----------------------
//
// Safety, for all of these: pointers must be to live objects of the type named in the header.

/// An object of the game says whose bone it was.
unsafe extern "C" fn unusable(form: *const Form, bone: u32, at: *const Vec3) {
    let Vec3 { x, y, z } = *at;
    say("! ERROR: invalid bone xform . Bone disabled.");
    say(format!("! ERROR: bone_id=[{bone}], world_pos[{x:.6},{y:.6},{z:.6}]"));
    if let Some(owner) = GameObject::new((*form).owner) {
        say([b"visual name ", owner.visual_name().text()].concat());
        say([b"object name ", owner.name().text()].concat());
    }
}
static OF_OBJECTS: Face = Face { calculates: false, unusable, placed: None };

unsafe fn new(owner: Object, look: *const Look, is_exact: bool, face: Option<&'static Face>) -> *mut Form {
    // What `identity` makes them
    let mut bounds = (Box3 { min: Vec3::splat(-0.5), max: Vec3::splat(0.5) }, Sphere::new(Vec3::ZERO, 1.0));
    if face.is_some() {
        let visual = &*(&raw const (*look).visual).read_unaligned().cast::<Visual>();
        bounds.0 = visual.around().0;
        let (p, r) = bounds.0.sphere();
        bounds.1 = Sphere::new(p, r);
    }
    let placed = face.map(|_| Box::default());
    let face = face.map_or(core::ptr::null(), core::ptr::from_ref);
    let kind = placed.is_none().into();
    Box::into_raw(Box::new(Form { owner, look, bounds: UnsafeCell::new(bounds), kind, is_exact, shapes: List::default(), placed, face }))
}

/// The bones of an object's model
///
/// # Safety
/// The object has a model with bones, and stays as long as the form.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_form_of_model(owner: Object, is_exact: bool) -> *mut Form {
    let look = GameObject::new(owner).map_or(core::ptr::null(), |object| object.form().cast_const());
    new(owner, look, is_exact, Some(&OF_OBJECTS))
}

/// # Safety
/// As above, for an attachment, which has no object.
pub(crate) unsafe fn of_attachment(look: *const Look, face: &'static Face) -> *mut Form {
    new(null_mut(), look, false, Some(face))
}

/// Shapes come with [`add_shape`].
///
/// # Safety
/// The object stays as long as the form.
pub unsafe fn of_zone(owner: Object) -> *mut Form {
    let look = GameObject::new(owner).map_or(core::ptr::null(), |object| object.form().cast_const());
    new(owner, look, false, None)
}

/// # Safety
/// Nobody uses it any more. Null: nothing happens
#[no_mangle]
pub unsafe extern "C" fn xr_rs_form_free(form: *mut Form) {
    if !form.is_null() {
        let mut form = Box::from_raw(form);
        form.shapes.free();
    }
}

/// A ball, or a box one unit wide at this place, of a zone
///
/// # Safety
/// `data` is a `Sphere`, or a `Matrix` if it is a box, and nobody shoots at the zone yet.
pub unsafe fn add_shape(form: &mut Form, is_box: bool, data: *const c_void) {
    form.shapes.push(if is_box {
        ZoneShape::new_box(&data.cast::<Matrix>().read_unaligned())
    } else {
        ZoneShape { kind: 0, data: ZoneData { sphere: data.cast::<Sphere>().read_unaligned() } }
    });
    let (aabb, sphere) = form.bounds.get_mut();
    zone_bounds(&form.shapes, aabb, sphere);
}

/// Does the ball touch the zone?
#[no_mangle]
pub extern "C" fn xr_rs_form_zone_contact(form: &Form, sphere: &Sphere) -> bool {
    zone_contact(&form.place(), &form.shapes, sphere)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout() {
        assert_eq!(size_of::<BoneShape>(), 112);
        assert_eq!(size_of::<Element>(), 80);
        assert_eq!(size_of::<ZoneShape>(), 132);
    }

    fn ball(bone: u16, at: f32) -> Element {
        let sphere = Sphere::new(Vec3::new(0.0, 0.0, at), 1.0);
        Element { placed: Placed { sphere }, kind: kind::SPHERE, bone }
    }

    /// [`ray_box`] against the same thing without SSE. The rig cannot ask about a ray of no length:
    /// the bounds of the model turn it away.
    #[test]
    fn box_one_number_at_a_time() {
        let mut random = 1u32;
        let mut number = || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let some = [0.0, -0.0, 1.0, -1.0, 1e-40, f32::INFINITY, f32::NAN, 1e19];
            match random >> 28 {
                0 => some[(random >> 20) as usize % some.len()],
                1..=8 => ((random >> 16) % 9) as f32 * 0.5 - 2.0,
                _ => (random >> 8) as f32 / (1 << 22) as f32 - 2.0,
            }
        };
        let mut hits = 0;
        for i in 0..200_000 {
            let mut vec = || Vec3::new(number(), number(), number());
            let mut inverse = Matrix::from_axes(vec(), vec(), vec(), vec());
            if i % 2 == 0 {
                inverse = Matrix::IDENTITY;
            }
            let (half_size, start, dir) = (vec(), vec(), vec());
            let (mut range, cull) = (if i % 5 == 0 { 0.0 } else { number() }, i % 3 == 0);

            let to = (inverse.transform_tiny(start), inverse.transform_dir(dir));
            let (pick, at) = Box3 { min: half_size.neg(), max: half_size }.pick2(to.0, to.1);
            let d = at.distance_to_sqr(to.0);
            let hit = counts(pick, cull) && d < range * range;
            let expected = if hit { d.sqrt() } else { range };
            let result = ray_box(&PlacedBox { inverse, half_size }, start, dir, &mut range, cull);
            assert_eq!((result, range.to_bits()), (hit, expected.to_bits()), "case {i}");
            hits += u32::from(hit);
        }
        assert!(hits > 5_000, "{hits}");
    }

    #[test]
    fn nearest_side_of_every_bone() {
        let ray = RayDefs { start: Vec3::ZERO, dir: Vec3::new(0.0, 0.0, 1.0), range: 10.0, flags: 0, target: 0 };
        let mut off = ball(1, 5.0);
        off.bone = NO_BONE;
        let elements = [ball(0, 3.0), off, ball(2, 0.0), ball(3, 20.0)];
        let mut hits = Vec::new();
        assert!(ray_elements(&elements, &ray, |range, bone| hits.push((range, bone))));
        assert_eq!(hits, [(2.0, 0), (1.0, 2)]);
        // From inside only if back sides count.
        hits.clear();
        ray_elements(&elements, &RayDefs { flags: OPT_CULL, ..ray }, |range, bone| hits.push((range, bone)));
        assert_eq!(hits, [(2.0, 0)]);
        assert_eq!(element_center(&elements, 3), Some(Vec3::new(0.0, 0.0, 20.0)));
        assert_eq!(element_center(&elements, 1), None);
    }

    #[test]
    fn zone_with_a_box() {
        let shapes = [ZoneShape::new_box(&Matrix::translate(Vec3::new(5.0, 0.0, 0.0)))];
        let touches = |x, r| zone_contact(&Matrix::IDENTITY, &shapes, &Sphere::new(Vec3::new(x, 0.0, 0.0), r));
        assert!(touches(5.0, 0.1) && touches(4.0, 0.5) && !touches(4.0, 0.4));
        let (mut aabb, mut sphere) = (Box3 { min: Vec3::ZERO, max: Vec3::ZERO }, Sphere::UNIT);
        zone_bounds(&shapes, &mut aabb, &mut sphere);
        assert_eq!((aabb.min.x, aabb.max.x, sphere.p.x), (4.5, 5.5, 5.0));
    }
}

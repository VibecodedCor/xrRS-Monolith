//! Ray picking through the static level and the objects in it, ported from
//! `src/xrCDB/xr_area_raypick.cpp`: what `CObjectSpace::RayTest`, `RayPick`, `RayQuery` and
//! `BoxQuery` do.
//!
//! [`test`], [`pick`] and [`query`] shoot a ray through the level that is loaded. [`Space`] is everything the queries themselves
//! ask of a level: which objects are near the ray, and what a ray hits on one of them or on the level.

#![allow(clippy::too_many_arguments)]

use crate::cdb::{self, ray_tri, Hit, LevelModel, OPT_CULL, OPT_FULL_TEST, OPT_ONLYFIRST, OPT_ONLYNEAREST};
use crate::frustum::Frustum;
use crate::math::{Plane, Vec3, EPS, EPS_L};
use crate::collide_form;
use crate::spatial::{self, Shared};
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, Ordering::Acquire, Ordering::Release};

/// `CObject*`. Only compared and handed back, never followed.
pub type Object = *mut c_void;

/// `collide::rq_target`.
pub mod target {
    pub const OBJECT: u32 = 1 << 0;
    pub const STATIC: u32 = 1 << 1;
    pub const SHAPE: u32 = 1 << 2;
    pub const OBSTACLE: u32 = 1 << 3;
    pub const DYNAMIC: u32 = OBJECT | SHAPE | OBSTACLE;
}

/// The `STYPE_*` flags used here.
const STYPE_COLLIDEABLE: u32 = 1 << 2;
const STYPE_OBSTACLE: u32 = 1 << 6;
const STYPE_SHAPE: u32 = 1 << 7;

/// `collide::ray_defs`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RayDefs {
    pub start: Vec3,
    pub dir: Vec3,
    pub range: f32,
    pub flags: u32,
    pub target: u32,
}

/// `collide::rq_result`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// Null for the static level.
    pub object: Object,
    pub range: f32,
    /// Number of the bone, or of the triangle.
    pub element: i32,
}

impl Found {
    fn on_static(hit: &Hit) -> Found {
        Found { object: core::ptr::null_mut(), range: hit.range, element: hit.id }
    }

    fn set_if_less(&mut self, other: Found) {
        if other.range < self.range {
            *self = other;
        }
    }
}

/// `collide::ray_cache`: the last answer of [`ray_test`] and the triangle that was in the way.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RayCache {
    pub start: Vec3,
    pub dir: Vec3,
    pub range: f32,
    pub result: i32,
    pub verts: [Vec3; 3],
}

impl RayCache {
    pub(crate) fn set(&mut self, start: Vec3, dir: Vec3, range: f32, result: bool) {
        (self.start, self.dir, self.range, self.result) = (start, dir, range, result as i32);
    }

    pub(crate) fn similar(&self, start: Vec3, dir: Vec3, range: f32) -> bool {
        start.similar(self.start, EPS_L)
            && (1.0 - self.dir.dot(dir)).abs() < EPS
            && (range - self.range).abs() < EPS
    }
}

/// `ECollisionFormType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Object,
    Shape,
}

/// One entry of the list made by [`Space::gather`].
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub object: Object,
    /// None if it cannot be hit.
    pub form: Option<Form>,
}

/// What a query goes through.
pub trait Space {
    /// Ray against the static level. A start that is not finite leaves the results of the query
    /// before in place, as `COLLIDER::ray_query` does.
    fn static_ray(&mut self, start: Vec3, dir: Vec3, range: f32, mode: u32) -> &[Hit];
    /// Lists the objects near the ray (`ISpatial_DB::q_ray`).
    fn gather(&mut self, flags: u32, start: Vec3, dir: Vec3, range: f32);
    /// Entry `i` of that list; None after the last.
    fn candidate(&mut self, i: u32) -> Option<Candidate>;
    /// `_RayQuery` on the form of the entry asked for last. Adds to [`Self::form_hits`].
    fn form_ray(&mut self, ray: &RayDefs) -> bool;
    /// Everything the forms have found in this query.
    fn form_hits(&self) -> &[Found];
    /// The caller's filter for objects.
    fn wanted(&mut self, _ray: &RayDefs, _object: Object) -> bool {
        true
    }
    /// Takes a result of [`ray_query`]. False stops the query.
    fn found(&mut self, _found: &Found) -> bool {
        true
    }
}

fn spatial_flags(tgt: u32) -> u32 {
    let mut flags = STYPE_COLLIDEABLE;
    if tgt & target::OBSTACLE != 0 {
        flags |= STYPE_OBSTACLE;
    }
    if tgt & target::SHAPE != 0 {
        flags |= STYPE_SHAPE;
    }
    flags
}

fn form_wanted(tgt: u32, form: Form) -> bool {
    match form {
        Form::Object => tgt & (target::OBJECT | target::OBSTACLE) != 0,
        Form::Shape => tgt & target::SHAPE != 0,
    }
}

/// `RayTest`: is anything in the way? Objects count before the static level does. Returns what
/// C++ returns, which is not always 0 or 1: for the static level it is the number of hits.
pub fn ray_test(
    space: &mut impl Space,
    start: Vec3,
    dir: Vec3,
    range: f32,
    tgt: u32,
    cache: Option<&mut RayCache>,
    ignore: Object,
) -> i32 {
    if tgt & target::DYNAMIC != 0 {
        let ray = RayDefs { start, dir, range, flags: OPT_ONLYFIRST, target: tgt };
        space.gather(spatial_flags(tgt), start, dir, range);
        let mut i = 0;
        while let Some(c) = space.candidate(i) {
            i += 1;
            if !c.object.is_null() && c.object == ignore {
                continue;
            }
            if c.form.is_some_and(|f| form_wanted(tgt, f)) && space.form_ray(&ray) {
                return 1;
            }
        }
    }
    if tgt & target::STATIC == 0 {
        return 0;
    }
    let Some(cache) = cache else {
        return space.static_ray(start, dir, range, OPT_ONLYFIRST).len() as i32;
    };
    cached_ray_test(space, start, dir, range, cache)
}

/// The part of [`ray_test`] for the static level, with what is known from the last time.
fn cached_ray_test(space: &mut impl Space, start: Vec3, dir: Vec3, range: f32, cache: &mut RayCache) -> i32 {
    if cache.similar(start, dir, range) {
        return cache.result;
    }
    // The triangle that was in the way last time often still is.
    let [a, b, c] = &cache.verts;
    if let Some(hit) = ray_tri(start, dir, [a, b, c], false) {
        if hit.range > 0.0 && hit.range < range {
            return 1;
        }
    }
    let hit = space.static_ray(start, dir, range, OPT_ONLYFIRST).first();
    cache.set(start, dir, range, hit.is_some());
    if let Some(hit) = hit {
        cache.verts = hit.verts;
    }
    hit.is_some() as i32
}

/// `RayPick`: the nearest thing the ray hits. When there is none, `element` is -1 and `range`
/// the one asked for.
pub fn ray_pick(
    space: &mut impl Space,
    start: Vec3,
    dir: Vec3,
    range: f32,
    tgt: u32,
    ignore: &[Object],
) -> Found {
    let mut best = Found { object: core::ptr::null_mut(), range, element: -1 };
    let flags = OPT_ONLYNEAREST | OPT_CULL;
    if tgt & target::STATIC != 0 {
        if let Some(hit) = space.static_ray(start, dir, range, flags).first() {
            best.set_if_less(Found::on_static(hit));
        }
    }
    if tgt & target::DYNAMIC != 0 {
        space.gather(spatial_flags(tgt), start, dir, range);
        let mut i = 0;
        while let Some(c) = space.candidate(i) {
            i += 1;
            if ignore.contains(&c.object) || !c.form.is_some_and(|f| form_wanted(tgt, f)) {
                continue;
            }
            // Only what is nearer than the best so far matters.
            let ray = RayDefs { start, dir, range: best.range, flags, target: tgt };
            if space.form_ray(&ray) {
                if let Some(&first) = space.form_hits().first() {
                    best.set_if_less(first);
                }
            }
        }
    }
    best
}

/// `RayQuery`: hands every hit to [`Space::found`], the nearest first, until it says stop.
/// Returns how many it handed over.
///
/// C++ walks its shared list while it calls the caller back, so a callback that starts another
/// query pulls the list from under it. Here the hits are copied first.
pub fn ray_query(space: &mut impl Space, ray: &RayDefs, ignore: Object) -> i32 {
    thread_local!(static HITS: Cell<Vec<Found>> = const { Cell::new(Vec::new()) });
    let mut hits = HITS.take();
    hits.clear();
    if ray.target & target::STATIC != 0 {
        let found = space.static_ray(ray.start, ray.dir, ray.range, ray.flags);
        hits.extend(found.iter().map(Found::on_static));
    }
    if ray.target & target::DYNAMIC != 0 {
        space.gather(spatial_flags(ray.target), ray.start, ray.dir, ray.range);
        let mut i = 0;
        while let Some(c) = space.candidate(i) {
            i += 1;
            if !c.object.is_null() && c.object == ignore {
                continue;
            }
            if c.form.is_some_and(|f| form_wanted(ray.target, f)) && space.wanted(ray, c.object) {
                space.form_ray(ray);
            }
        }
        hits.extend_from_slice(space.form_hits());
    }
    sort_by_range(&mut hits);
    let mut count = 0;
    for hit in &hits {
        count += 1;
        if !space.found(hit) || ray.flags & (OPT_ONLYNEAREST | OPT_ONLYFIRST) != 0 {
            break;
        }
    }
    HITS.set(hits);
    count
}

/// `rq_results::r_sort`, a stable sort. Microsoft's sorts lists of up to 32 by insertion, and so does
/// this, because with NaN in the list the way matters. In longer lists this puts NaN last.
fn sort_by_range(hits: &mut [Found]) {
    if hits.len() > 32 {
        let key = |f: &Found| if f.range.is_nan() { f32::INFINITY } else { f.range + 0.0 };
        hits.sort_by(|a, b| {
            a.range.is_nan().cmp(&b.range.is_nan()).then(key(a).total_cmp(&key(b)))
        });
        return;
    }
    for i in 1..hits.len() {
        let hit = hits[i];
        // Compared with the first one before all others: with NaN in the list it matters.
        let mut to = i;
        if hit.range < hits[0].range {
            to = 0;
        } else {
            while hit.range < hits[to - 1].range {
                to -= 1;
            }
        }
        hits.copy_within(to..i, to + 1);
        hits[to] = hit;
    }
}

/// The planes `BoxQuery` makes of a box given by its centre, two of its axes and its full sizes.
/// The planes face outwards.
pub fn box_frustum(center: Vec3, z_axis: Vec3, y_axis: Vec3, sizes: Vec3) -> Frustum {
    // From the axes as they came, before they are normalized.
    let x = y_axis.cross(z_axis).normalize();
    let y = y_axis.normalize();
    let z = z_axis.normalize();
    let (hx, hy, hz) = (x.mul(sizes.x * 0.5), y.mul(sizes.y * 0.5), z.mul(sizes.z * 0.5));
    let mut f = Frustum::default();
    f.create_from_planes(&[
        Plane::from_point_normal(center.sub(hx), x.neg()),
        Plane::from_point_normal(center.add(hx), x),
        Plane::from_point_normal(center.add(hy), y),
        Plane::from_point_normal(center.sub(hy), y.neg()),
        Plane::from_point_normal(center.sub(hz), z.neg()),
        Plane::from_point_normal(center.add(hz), z),
    ]);
    f
}

// ---- the level that is loaded, for Rust and C++ -------------------------------------------

static LEVEL: AtomicPtr<LevelModel> = AtomicPtr::new(core::ptr::null_mut());

/// The level that is loaded from now on. Null: none
///
/// # Safety
/// It stays until this is called again.
pub(crate) unsafe fn set_level(level: *const LevelModel) {
    LEVEL.store(level.cast_mut(), Release);
}

/// The same as [`level`], but perhaps without its tree yet
pub(crate) fn level_so_far() -> *const LevelModel {
    LEVEL.load(Acquire)
}

/// The static level. Waits for its tree. None without a level. It must not be kept longer than the level.
pub fn level<'a>() -> Option<&'a LevelModel> {
    #[cfg(any(not(windows), feature = "rigs"))]
    if let Some(host) = rigs::host() {
        // SAFETY: as in `Host`
        return unsafe { (host.model)().as_ref() };
    }
    // SAFETY: as in `set_level`
    let level = unsafe { level_so_far().as_ref() }?;
    level.wait();
    Some(level)
}

/// The list of everything that has a place in the level: `g_SpatialSpace`
pub fn things<'a>() -> Option<&'a spatial::Space> {
    #[cfg(any(not(windows), feature = "rigs"))]
    if let Some(host) = rigs::host() {
        // SAFETY: as in `Host`
        return unsafe { host.things.read_volatile().as_ref()?.as_ref() };
    }
    crate::level_space::things()
}

/// The corners of a triangle of the level, and the number of its material
pub fn triangle(id: i32) -> Option<([Vec3; 3], u16)> {
    let level = level()?;
    let tri = level.tris().get(usize::try_from(id).ok()?)?;
    let verts = level.verts();
    Some((tri.verts.map(|i| verts[i as usize]), tri.material()))
}

thread_local!(static LEVEL_HITS: UnsafeCell<Vec<Hit>> = const { UnsafeCell::new(Vec::new()) });

/// The results of the last query of the level on this thread, after `query` has changed them.
///
/// # Safety
/// `query` must not come back here, and the result must be gone before the next call on this thread.
unsafe fn level_hits<'a>(query: impl FnOnce(&mut Vec<Hit>)) -> &'a [Hit] {
    LEVEL_HITS.with(|hits| {
        let hits = hits.get();
        query(&mut *hits);
        &*hits
    })
}

/// # Safety
/// As for [`level_hits`]; `level` must be a model with its tree, or null.
unsafe fn level_ray<'a>(level: *const LevelModel, start: Vec3, dir: Vec3, range: f32, mode: u32) -> &'a [Hit] {
    level_hits(|hits| {
        if !(start.x.is_finite() && start.y.is_finite() && start.z.is_finite()) {
            return;
        }
        hits.clear();
        if let Some(level) = level.as_ref().and_then(LevelModel::view) {
            cdb::ray_query(level, start, dir, range, mode, &mut |hit| hits.push(*hit));
        }
    })
}

/// Everything of the level that a ray goes through, the nearest first
pub(crate) fn level_hits_on(start: Vec3, dir: Vec3, range: f32) -> Vec<Found> {
    // SAFETY: nobody comes back here meanwhile.
    let mut hits: Vec<Found> = unsafe { level_ray(level().map_or(core::ptr::null(), core::ptr::from_ref), start, dir, range, 0) }.iter().map(Found::on_static).collect();
    sort_by_range(&mut hits);
    hits
}

/// A level without anything that moves.
struct LevelOnly(*const LevelModel);

impl Space for LevelOnly {
    fn static_ray(&mut self, start: Vec3, dir: Vec3, range: f32, mode: u32) -> &[Hit] {
        // SAFETY: as for `CSpace`.
        unsafe { level_ray(self.0, start, dir, range, mode) }
    }
    fn gather(&mut self, _: u32, _: Vec3, _: Vec3, _: f32) {}
    fn candidate(&mut self, _: u32) -> Option<Candidate> {
        None
    }
    fn form_ray(&mut self, _: &RayDefs) -> bool {
        false
    }
    fn form_hits(&self) -> &[Found] {
        &[]
    }
}

/// `RayTest` against the static level alone, for what is Rust itself.
///
/// # Safety
/// `level` must be a model with its tree, or null.
pub(crate) unsafe fn level_ray_test(level: *const LevelModel, start: Vec3, dir: Vec3, range: f32, cache: &mut RayCache) -> bool {
    cached_ray_test(&mut LevelOnly(level), start, dir, range, cache) != 0
}

/// What a query needs and what is kept for the next one of this thread
#[derive(Default)]
struct Room {
    things: Vec<Shared>,
    hits: Vec<Found>,
}

/// A query of the level that is loaded and of the things in it
struct Loaded<'a> {
    level: *const LevelModel,
    room: Room,
    form: *const c_void,
    wanted: &'a mut dyn FnMut(&RayDefs, Object) -> bool,
    found: &'a mut dyn FnMut(&Found) -> bool,
}

impl Space for Loaded<'_> {
    fn static_ray(&mut self, start: Vec3, dir: Vec3, range: f32, mode: u32) -> &[Hit] {
        // SAFETY: the result borrows `self`, without which nothing on this thread gets here again.
        unsafe { level_ray(self.level, start, dir, range, mode) }
    }
    fn gather(&mut self, flags: u32, start: Vec3, dir: Vec3, range: f32) {
        if let Some(things) = things() {
            things.ray(flags, start, dir, range, &mut self.room.things);
        }
    }
    fn candidate(&mut self, i: u32) -> Option<Candidate> {
        let thing = self.room.things.get(i as usize)?;
        self.form = thing.form();
        // SAFETY: as in C++, the owner stays while something looks at it.
        let form = unsafe { collide_form::Form::of(self.form) }.and_then(collide_form::Form::kind);
        Some(Candidate { object: thing.object(), form })
    }
    fn form_ray(&mut self, ray: &RayDefs) -> bool {
        // SAFETY: as above
        unsafe { collide_form::Form::of(self.form).is_some_and(|form| form.ray(ray, &mut self.room.hits)) }
    }
    fn form_hits(&self) -> &[Found] {
        &self.room.hits
    }
    fn wanted(&mut self, ray: &RayDefs, object: Object) -> bool {
        (self.wanted)(ray, object)
    }
    fn found(&mut self, found: &Found) -> bool {
        (self.found)(found)
    }
}

fn ask<R>(
    target: u32,
    wanted: &mut dyn FnMut(&RayDefs, Object) -> bool,
    found: &mut dyn FnMut(&Found) -> bool,
    ask: impl FnOnce(&mut Loaded) -> R,
) -> R {
    thread_local!(static ROOM: Cell<Room> = const { Cell::new(Room { things: Vec::new(), hits: Vec::new() }) });
    let level = if target & self::target::STATIC != 0 { level() } else { None };
    let level = level.map_or(core::ptr::null(), core::ptr::from_ref);
    let mut space = Loaded { level, room: ROOM.take(), form: core::ptr::null(), wanted, found };
    let result = ask(&mut space);
    // What was found is let go here.
    space.room.things.clear();
    space.room.hits.clear();
    ROOM.set(space.room);
    result
}

/// `CObjectSpace::RayTest`, see [`ray_test`]
pub fn test(start: Vec3, dir: Vec3, range: f32, target: u32, cache: Option<&mut RayCache>, ignore: Object) -> i32 {
    ask(target, &mut |_, _| true, &mut |_| true, |space| ray_test(space, start, dir, range, target, cache, ignore))
}

/// `CObjectSpace::RayPick`, see [`ray_pick`]
pub fn pick(start: Vec3, dir: Vec3, range: f32, target: u32, ignore: &[Object]) -> Option<Found> {
    let found = ask(target, &mut |_, _| true, &mut |_| true, |space| ray_pick(space, start, dir, range, target, ignore));
    (found.element >= 0).then_some(found)
}

/// `CObjectSpace::RayQuery`, see [`ray_query`]
pub fn query(ray: &RayDefs, ignore: Object, wanted: &mut dyn FnMut(&RayDefs, Object) -> bool, found: &mut dyn FnMut(&Found) -> bool) -> i32 {
    ask(ray.target, wanted, found, |space| ray_query(space, ray, ignore))
}

type Take<T> = unsafe extern "C-unwind" fn(*mut c_void, T) -> bool;

crate::hands! {
    xr_rs_area_rig_hand
    fn hits(ray: *const RayDefs, ignore: Object, take: Take<*const Found>, whom: *mut c_void) {
        query(&*ray, ignore, &mut |_, _| true, &mut |hit| take(whom, hit));
    }
    fn near(kind: u32, center: *const Vec3, reach: f32, take: Take<Object>, whom: *mut c_void) {
        let mut found = Vec::new();
        if let Some(things) = things() {
            things.in_box(kind, *center, Vec3::splat(reach), &mut found);
        }
        for thing in found {
            take(whom, thing.object());
        }
    }
    /// Its number. 65535 if there is no such triangle
    fn wall_material(id: i32) -> u16 { triangle(id).map_or(u16::MAX, |(_, material)| material) }
}

/// Every hit of a ray, the nearest first, until `take` says no: [`query`] for what has a rig with made-up hits
pub fn each_hit(ray: &RayDefs, ignore: Object, mut take: impl FnMut(&Found) -> bool) {
    unsafe extern "C-unwind" fn give<F: FnMut(&Found) -> bool>(take: *mut c_void, hit: *const Found) -> bool {
        (*take.cast::<F>())(&*hit)
    }
    fn of<F: FnMut(&Found) -> bool>(_: &F) -> Take<*const Found> {
        give::<F>
    }
    // SAFETY: `take` is what `give` is told, and is not used elsewhere meanwhile.
    unsafe { hits(ray, ignore, of(&take), (&raw mut take).cast()) }
}

/// `q_sphere`: every object that can be hit and may be so near. They are in the list as long as `take` is called.
pub fn each_near(center: Vec3, reach: f32, mut take: impl FnMut(crate::object::Object)) {
    unsafe extern "C-unwind" fn give<F: FnMut(crate::object::Object)>(take: *mut c_void, object: Object) -> bool {
        if let Some(object) = crate::object::Object::new(object) {
            (*take.cast::<F>())(object);
        }
        true
    }
    fn of<F: FnMut(crate::object::Object)>(_: &F) -> Take<Object> {
        give::<F>
    }
    // SAFETY: as above
    unsafe { near(STYPE_COLLIDEABLE, &center, reach, of(&take), (&raw mut take).cast()) }
}

/// `GetNearest`: every object that can be hit and touches that ball
pub fn touching(center: Vec3, reach: f32) -> Vec<crate::object::Object> {
    let mut found = Vec::new();
    if let Some(things) = things() {
        things.in_box(STYPE_COLLIDEABLE, center, Vec3::splat(reach), &mut found);
    }
    let touches = |thing: &spatial::Shared| {
        let ball = thing.body().sphere;
        center.distance_to_sqr(ball.p) < (reach + ball.r) * (reach + ball.r)
    };
    found.iter().filter(|thing| touches(thing)).filter_map(|thing| crate::object::Object::new(thing.object())).collect()
}

/// How much of a shot, or of a splinter, stays in what was hit: `fShootFactor` of the material there
///
/// # Safety
/// The object is there.
pub unsafe fn stops_shots(hit: &Found) -> f32 {
    use crate::graphics::hands as models;
    let material = match crate::object::Object::new(hit.object) {
        None => wall_material(hit.element),
        Some(object) if object.visual().is_null() => return 1.0,
        Some(object) => match models::bones(object.visual().cast()) {
            bones if bones.is_null() => return 1.0,
            bones => models::material(bones, hit.element as u16),
        },
    };
    crate::physics::hands::stops_shots(material)
}

fn in_box<'a>(center: Vec3, z_axis: Vec3, y_axis: Vec3, sizes: Vec3) -> &'a [Hit] {
    let planes = box_frustum(center, z_axis, y_axis, sizes);
    // SAFETY: nobody asks the level again while these are looked at.
    unsafe {
        level_hits(|hits| {
            hits.clear();
            if let Some(level) = level().and_then(LevelModel::view) {
                cdb::frustum_query(level, &planes, OPT_FULL_TEST, &mut |hit| hits.push(*hit));
            }
        })
    }
}

/// Does the level touch a box?
pub fn touches_box(center: Vec3, z_axis: Vec3, y_axis: Vec3, sizes: Vec3) -> bool {
    !in_box(center, z_axis, y_axis, sizes).is_empty()
}

/// `BoxQuery`: the triangles of the level that touch a box given by its centre, two of its axes and its full sizes. Returns how many.
pub fn box_query(center: Vec3, z_axis: Vec3, y_axis: Vec3, sizes: Vec3, take: &mut dyn FnMut(&Hit)) -> u32 {
    let hits = in_box(center, z_axis, y_axis, sizes);
    hits.iter().for_each(take);
    hits.len() as u32
}

/// For the test rigs, which bring a level of their own
#[cfg(any(not(windows), feature = "rigs"))]
pub mod rigs {
    use super::*;
    use crate::cdb::CEmit;

    /// `XrRsRaysHost`: where the level is
    #[repr(C)]
    pub struct Host {
        /// `g_SpatialSpace`, an `ISpatial_DB` that begins with the address of its list
        pub(super) things: *const *const *const spatial::Space,
        /// The static level as soon as its tree is there. Null if there is no level
        pub(super) model: unsafe extern "C" fn() -> *const LevelModel,
    }

    static HOST: AtomicPtr<Host> = AtomicPtr::new(core::ptr::null_mut());

    pub(super) fn host() -> Option<&'static Host> {
        // SAFETY: C++ gives one that stays.
        unsafe { HOST.load(Acquire).as_ref() }
    }

    // Safety, for all of these: pointers are to live objects of the type named in the header.
    unsafe fn slice<'a, T>(p: *const T, count: u32) -> &'a [T] {
        if p.is_null() || count == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(p, count as usize)
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
    const O: Vec3 = Vec3::new(0.0, 0.0, 0.0);

    fn object(n: usize) -> Object {
        core::ptr::without_provenance_mut(n * 16)
    }

    /// Objects with one hit each, at the given distance.
    #[derive(Default)]
    struct Fake {
        level: Vec<Hit>,
        objects: Vec<(Candidate, f32)>,
        current: usize,
        hits: Vec<Found>,
        out: Vec<Found>,
        static_rays: u32,
    }

    impl Space for Fake {
        fn static_ray(&mut self, _: Vec3, _: Vec3, _: f32, _: u32) -> &[Hit] {
            self.static_rays += 1;
            &self.level
        }
        fn gather(&mut self, _: u32, _: Vec3, _: Vec3, _: f32) {}
        fn candidate(&mut self, i: u32) -> Option<Candidate> {
            self.current = i as usize;
            self.objects.get(i as usize).map(|o| o.0)
        }
        fn form_ray(&mut self, ray: &RayDefs) -> bool {
            let (c, range) = self.objects[self.current];
            if range < ray.range {
                self.hits.insert(0, Found { object: c.object, range, element: 7 });
            }
            range < ray.range
        }
        fn form_hits(&self) -> &[Found] {
            &self.hits
        }
        fn found(&mut self, found: &Found) -> bool {
            self.out.push(*found);
            true
        }
    }

    fn fake() -> Fake {
        let add = |n, form, range| (Candidate { object: object(n), form }, range);
        Fake {
            level: vec![Hit { range: 5.0, id: 3, ..Hit::default() }],
            objects: vec![
                add(1, Some(Form::Object), 6.0),
                add(2, Some(Form::Shape), 2.0),
                add(3, None, 1.0),
                add(4, Some(Form::Object), 4.0),
            ],
            ..Fake::default()
        }
    }

    #[test]
    fn picks_the_nearest_that_is_asked_for() {
        let pick = |tgt, ignore: &[Object]| ray_pick(&mut fake(), O, X, 10.0, tgt, ignore).range;
        assert_eq!(pick(target::STATIC, &[]), 5.0);
        assert_eq!(pick(target::STATIC | target::OBJECT, &[]), 4.0);
        assert_eq!(pick(target::STATIC | target::OBJECT, &[object(4)]), 5.0);
        assert_eq!(pick(target::STATIC | target::DYNAMIC, &[]), 2.0);
        assert_eq!(pick(target::STATIC | target::DYNAMIC, &[object(9), object(2)]), 4.0);
        assert_eq!(ray_pick(&mut fake(), O, X, 1.0, target::DYNAMIC, &[]).element, -1);
    }

    #[test]
    fn query_goes_from_near_to_far() {
        let ray = RayDefs { start: O, dir: X, range: 10.0, flags: 0, target: 15 };
        let mut f = fake();
        assert_eq!(ray_query(&mut f, &ray, object(1)), 3);
        assert_eq!(f.out.iter().map(|h| h.range).collect::<Vec<_>>(), [2.0, 4.0, 5.0]);
        assert_eq!(f.out[2].element, 3);
        let mut f = fake();
        assert_eq!(ray_query(&mut f, &RayDefs { flags: OPT_ONLYFIRST, ..ray }, object(0)), 1);
        assert_eq!(f.out[0].range, 2.0);
    }

    #[test]
    fn test_remembers_the_answer() {
        let zero = RayCache { start: O, dir: O, range: 0.0, result: 0, verts: [O; 3] };
        let (mut f, mut cache) = (fake(), zero);
        let mut test = |start| {
            let hit = ray_test(&mut f, start, X, 10.0, target::STATIC, Some(&mut cache), object(0));
            (hit, f.static_rays)
        };
        assert_eq!(test(O), (1, 1));
        assert_eq!(test(O), (1, 1));
        assert_eq!(test(Vec3::new(0.0, 1.0, 0.0)), (1, 2));
    }

    #[test]
    fn sorting_is_stable_and_survives_nan() {
        for n in [5, 40] {
            let range = |i: i32| if i == 2 { f32::NAN } else { (i % 2) as f32 };
            let mut hits: Vec<Found> =
                (0..n).map(|i| Found { object: object(0), range: range(i), element: i }).collect();
            sort_by_range(&mut hits);
            assert_eq!(hits.len(), n as usize);
            if n > 32 {
                assert!(hits[..39].windows(2).all(|w| {
                    (w[0].range, w[0].element) < (w[1].range, w[1].element)
                }));
                assert_eq!(hits[39].element, 2);
            }
        }
    }

    #[test]
    fn box_planes_face_outwards() {
        let c = Vec3::new(1.0, 2.0, 3.0);
        let (z, y) = (Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 3.0, 0.0));
        let f = box_frustum(c, z, y, Vec3::new(2.0, 4.0, 6.0));
        assert_eq!(f.planes().len(), 6);
        let d: Vec<f32> = f.planes().iter().map(|p| p.plane.classify(c)).collect();
        assert_eq!(d, [-1.0, -1.0, -2.0, -2.0, -3.0, -3.0]);
    }
}

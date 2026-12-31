//! Wallmarks on the level: bullet holes, blood, burnt ground. X-Ray had
//! this in `CWallmarksEngine`.
//!
//! A mark is a flat picture that is pressed onto the level: it starts on the triangle that was hit
//! and goes on over its neighbours, as long as they face the same way. What sticks out of the
//! picture is cut off.
//!
//! [`Marks`] has all marks that can be drawn, by picture and, on the level, by sector. Marks on
//! characters are made in [`skin`](super::skin) and come here when they are first seen.

use super::backend::{State, Transform};
use super::painter::{self, ShaderRef, Shape, Stream};
use super::passes::canvas::CULL_CCW;
use super::settings::{ps_r__WallmarkSHIFT, ps_r__WallmarkSHIFT_V, ps_r__WallmarkTTL, r_ssaDISCARD};
use super::shaders::Shader;
use super::skeleton::body::Body;
use super::skin::OnModel;
use crate::cdb::{self, LevelModel, Tri, OPT_FULL_TEST};
use crate::engine_settings::{r_wallmarks_dynamic, r_wallmarks_ssa_k, r_wallmarks_static};
use crate::collector::{calc_adjacency, NO_NEIGHBOUR};
use crate::frustum::{Frustum, Poly, P_BOTTOM, P_LEFT, P_RIGHT, P_TOP};
use crate::math::scalar::{deg2rad, i_floor};
use crate::math::{color, Box3, Matrix, Sphere, Vec2, Vec3, EPS};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

/// `FVF::LIT`: a corner of a triangle as the graphics card gets it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub(super) p: Vec3,
    pub(super) color: u32,
    pub(super) uv: Vec2,
}

// ---- making a mark -----------------------------------------------------------------------

/// Corners of triangles, where corners in the same place are one. Finds the same ones as
/// `Collector::VPack`, which looks through all of them every time.
#[derive(Default)]
struct Corners {
    verts: Vec<Vec3>,
    /// The numbers of the corners in each cell of a grid. Not used for the first few.
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl Corners {
    /// So many are looked through faster than the grid is asked.
    const FEW: usize = 64;

    /// The cell that holds `v` when it is moved by `side` along every axis.
    fn cell(v: Vec3, side: f64) -> [i32; 3] {
        const CELLS_PER_METRE: f64 = 16.0;
        [v.x, v.y, v.z].map(|x| ((x as f64 + side) * CELLS_PER_METRE).floor() as i32)
    }

    fn find(&self, v: Vec3) -> Option<u32> {
        if self.verts.len() <= Self::FEW {
            return self.verts.iter().position(|p| p.similar(v, EPS)).map(|i| i as u32);
        }
        // Nearly always a single cell. A bit more than the distance, for the rounding.
        const REACH: f64 = EPS as f64 * 1.1;
        let (from, to) = (Self::cell(v, -REACH), Self::cell(v, REACH));
        let mut first = None;
        for x in from[0]..=to[0] {
            for y in from[1]..=to[1] {
                for z in from[2]..=to[2] {
                    let Some(list) = self.cells.get(&[x, y, z]) else { continue };
                    let found = list.iter().copied().find(|&i| self.verts[i as usize].similar(v, EPS));
                    first = match (first, found) {
                        (Some(a), Some(b)) => Some(u32::min(a, b)),
                        (a, b) => a.or(b),
                    };
                }
            }
        }
        first
    }

    /// `VPack`
    fn add(&mut self, v: Vec3) -> u32 {
        if let Some(i) = self.find(v) {
            return i;
        }
        let index = self.verts.len();
        self.verts.push(v);
        if index == Self::FEW {
            for (i, &v) in self.verts.iter().enumerate() {
                self.cells.entry(Self::cell(v, 0.0)).or_default().push(i as u32);
            }
        } else if index > Self::FEW {
            self.cells.entry(Self::cell(v, 0.0)).or_default().push(index as u32);
        }
        index as u32
    }
}

/// A mark to make on the level.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shot {
    /// The number of the triangle that was hit
    pub(crate) first: u32,
    pub(crate) contact: Vec3,
    /// Half of the width, in metres
    pub(crate) size: f32,
    /// In degrees
    pub(crate) rotation: f32,
}

/// `BuildMatrix` and the turn after it: from the surface to the picture, where the mark goes from -1
/// to 1. `scale` is one through half its width, `angle` in radians.
pub(super) fn view_of(normal: Vec3, contact: Vec3, scale: f32, angle: f32) -> Matrix {
    let up = if normal.y.abs() > 0.99 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let right = up.cross(normal);
    let up = normal.cross(right);
    let view = Matrix::camera(contact, contact.sub(normal), up);
    let view = Matrix::scale(Vec3::splat(scale)).mul_43(&view);
    Matrix::rotate_z(angle).mul_43(&view)
}

/// Where on the picture a point is that went through [`view_of`].
pub(super) fn uv_of(view: &Matrix, p: Vec3) -> Vec2 {
    let uv = view.transform_tiny(p);
    Vec2::new((1.0 + uv.x) * 0.5, (1.0 - uv.y) * 0.5)
}

impl Shot {
    /// The triangles around the point, the one that was hit first, and where their corners are.
    fn around(&self, level: &LevelModel) -> Option<(Vec<Tri>, Vec<Vec3>)> {
        let corners = |tri: &Tri| {
            let [a, b, c] = tri.verts.map(|v| level.verts().get(v as usize));
            Some([*a?, *b?, *c?])
        };
        let first = corners(level.tris().get(self.first as usize)?)?;
        let bounds = Box3 { min: self.contact, max: self.contact }.grow(Vec3::splat(self.size * 2.5));
        let (center, half) = bounds.center_half_size();
        let mut verts = Corners::default();
        let mut faces = Vec::new();
        let mut add = |corners: [Vec3; 3]| faces.push(Tri { verts: corners.map(|v| verts.add(v)), dummy: 0 });
        add(first);
        let mut near = false;
        cdb::box_query(level.view()?, center, half, OPT_FULL_TEST, &mut |hit| {
            near = true;
            if hit.id as u32 != self.first {
                add(hit.verts);
            }
        });
        near.then_some((faces, verts.verts))
    }

    /// `AddWallmark_internal`, up to the sphere around the mark. `None` if nothing of it is on the level.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn cut_out(&self, level: &LevelModel) -> Option<(Vec<Corner>, Sphere)> {
        let (faces, verts) = self.around(level)?;
        let mut near = vec![0; faces.len() * 3];
        calc_adjacency(&faces, &mut near);
        let normal_of = |t: usize| {
            let [a, b, c] = faces[t].verts.map(|v| verts[v as usize]);
            Vec3::normal_of(a, b, c)
        };
        let [a, b, c] = level.tris()[self.first as usize].verts.map(|v| level.verts()[v as usize]);
        let normal = Vec3::normal_of(a, b, c);
        let view = view_of(normal, self.contact, 1.0 / self.size, deg2rad(self.rotation));
        let mut clip = Frustum::default();
        clip.create_from_matrix(&view, P_LEFT | P_RIGHT | P_TOP | P_BOTTOM);

        // `RecurseTri`: goes over the neighbours in the order of the C++, which calls itself.
        let mut mark = Vec::new();
        let mut bounds = Box3::EMPTY;
        let mut seen = vec![false; faces.len()];
        let mut waiting = vec![0];
        while let Some(t) = waiting.pop() {
            if core::mem::replace(&mut seen[t], true) {
                continue;
            }
            let mut whole = Poly::new(&faces[t].verts.map(|v| verts[v as usize]));
            let mut rest = Poly::default();
            let Some(cut) = clip.clip_poly(&mut whole, &mut rest) else { continue };
            let corner = |p: Vec3| Corner { p, color: 0, uv: uv_of(&view, p) };
            let points = cut.points();
            for pair in points[1..].windows(2) {
                mark.extend([points[0], pair[0], pair[1]].map(corner));
            }
            for &next in near[t * 3..t * 3 + 3].iter().rev() {
                // Not around corners of more than 88 degrees.
                if next != NO_NEIGHBOUR && !(normal_of(next as usize).dot(normal) < 0.034899) {
                    waiting.push(next as usize);
                }
            }
        }
        for corner in &mark {
            bounds = bounds.modify(corner.p);
        }
        let (center, radius) = bounds.sphere();
        (mark.len() >= 3).then_some((mark, Sphere::new(center, radius)))
    }
}

// ---- marks in their lists ----------------------------------------------------------------

/// The colour of a mark: it gets fainter until its time is over.
pub(super) fn color_at(start: f32, lasts: f32, now: f32) -> u32 {
    let gone = if lasts == -1.0 { 0.0 } else { (now - start) / lasts };
    color::rgba(128, 128, 128, i_floor(gone * 255.0).clamp(0, 255) as u32)
}

/// How long something is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Time {
    pub(super) start: f32,
    /// Seconds, or -1: for ever
    pub(super) lasts: f32,
}

impl Time {
    fn is_over(self, now: f32) -> bool {
        self.lasts != -1.0 && now > self.start + self.lasts
    }
    /// `Deadline`
    pub(super) fn end(self) -> f32 {
        if self.lasts == -1.0 { f32::MAX } else { self.start + self.lasts }
    }
}

/// The number of a sector, or `u32::MAX`
type Sector = u32;

/// `static_wallmark`
struct OnLevel {
    bounds: Sphere,
    time: Time,
    corners: Vec<Corner>,
}

/// `wm_slot`: all marks with the same picture.
struct Slot {
    picture: ShaderRef,
    level: Vec<(Sector, Vec<OnLevel>)>,
    models: Vec<OnModel>,
}

/// `XrRsMarksCamera`: from where marks are drawn
#[repr(C)]
pub struct Camera<'a> {
    pub(super) frustum: &'a Frustum,
    /// Those of the engine, which are others until all is drawn
    pub(super) project: &'a mut Matrix,
    pub(super) view: &'a mut Matrix,
    pub(super) eye: Vec3,
    pub(super) direction: Vec3,
    pub(super) top: Vec3,
    pub(super) now: f32,
    /// The number of the picture
    pub(super) frame: u32,
    pub(super) is_sector_visible: unsafe extern "C" fn(Sector) -> bool,
    /// Draws the parts of the level and of things that are marks themselves.
    pub(super) level: unsafe extern "C-unwind" fn(),
}

/// What is large enough to be drawn
struct Sight<'a> {
    frustum: &'a Frustum,
    eye: Vec3,
    smallest: f32,
}
impl Sight<'_> {
    /// `None` out of view, otherwise whether it is large enough.
    #[inline]
    fn sees(&self, bounds: &Sphere) -> Option<bool> {
        let seen = self.frustum.test_sphere_dirty(bounds.p, bounds.r);
        seen.then(|| bounds.r * bounds.r / self.eye.distance_to_sqr(bounds.p) >= self.smallest)
    }
}

/// How many marks were in view, also those too small to draw, and how many triangles were drawn.
#[repr(C)]
#[derive(Default)]
pub struct InView {
    pub(crate) level: u32,
    pub(crate) models: u32,
    pub(crate) triangles: u32,
}

/// So many corners are drawn at once at most.
static ROOM: AtomicU32 = AtomicU32::new(1024 * 16 * 3);

/// Corners on their way to the graphics card
struct Pen<'a> {
    shader: &'a ShaderRef,
    /// Null before the first corner
    to: *mut Corner,
    /// The number of the first one there
    start: u32,
    count: u32,
    triangles: u32,
}

impl Pen<'_> {
    /// Writes `total` corners in pieces that fit. `write` gets the first one, how many, and where to.
    /// If it writes fewer, that was the last piece.
    fn write(&mut self, total: u32, on_model: bool, mut write: impl FnMut(u32, u32, *mut Corner) -> u32) {
        let room = ROOM.load(Relaxed);
        let mut first = 0;
        while first < total {
            let count = (total - first).min(room);
            if self.count + count > room {
                self.end(on_model);
            }
            if self.to.is_null() {
                let (to, start) = Stream::World.room(room);
                (self.to, self.start) = (to.0, start);
            }
            // SAFETY: there is this much room.
            let written = write(first, count, unsafe { self.to.add(self.count as usize) });
            self.count += written;
            if written < count {
                break;
            }
            first += count;
        }
    }
    /// Marks on models are drawn from both sides.
    fn end(&mut self, on_model: bool) {
        if !self.to.is_null() {
            Stream::World.done(self.count);
            if self.count != 0 && (!on_model || r_wallmarks_dynamic.get() != 0) {
                self.shader.set(0);
                if on_model {
                    painter::state(State::Cull, CULL_NONE);
                }
                Stream::World.draw(Shape::Triangles, self.start, self.count, 0, self.count / 3);
                if on_model {
                    painter::state(State::Cull, CULL_CCW);
                }
                self.triangles += self.count / 3;
            }
        }
        self.to = core::ptr::null_mut();
        self.count = 0;
    }
}
const CULL_NONE: u32 = 1;

/// Marks come from the game and from physics while others are drawn.
#[derive(Default)]
pub struct Marks {
    slots: Mutex<Vec<Slot>>,
}

/// The slot for a picture. New ones are at the end.
fn slot_of(slots: &mut Vec<Slot>, picture: ShaderRef) -> &mut Slot {
    let at = slots.iter().position(|s| s.picture == picture).unwrap_or_else(|| {
        slots.push(Slot { picture, level: Vec::new(), models: Vec::new() });
        slots.len() - 1
    });
    &mut slots[at]
}

impl Marks {
    fn slots(&self) -> MutexGuard<'_, Vec<Slot>> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `clear`
    pub fn clear(&self) {
        self.slots().clear();
    }

    /// `AddStaticWallmark`. `sector_of` finds the sector of a point.
    pub(super) fn add(&self, level: &LevelModel, shot: &Shot, picture: ShaderRef, time: Time, sector_of: impl FnOnce(Vec3) -> Sector) {
        let Some((corners, bounds)) = shot.cut_out(level) else { return };
        let sector = sector_of(bounds.p);
        let mark = OnLevel { bounds, time, corners };
        let mut slots = self.slots();
        let slot = slot_of(&mut slots, picture);
        let Some((_, marks)) = slot.level.iter_mut().find(|(s, _)| *s == sector) else {
            slot.level.push((sector, vec![mark]));
            return;
        };
        // In the same place as another: it goes.
        match marks.iter_mut().find(|m| m.bounds.p.similar(bounds.p, 0.02)) {
            Some(old) => *old = mark,
            None => marks.push(mark),
        }
    }

    /// `AddSkeletonWallmark`, for a mark that is seen. In the same place as another: it goes.
    pub(super) fn add_on_model(&self, mark: OnModel, picture: ShaderRef) {
        let mut slots = self.slots();
        let models = &mut slot_of(&mut slots, picture).models;
        match models.iter_mut().find(|old| old.is_like(&mark)) {
            Some(old) => *old = mark,
            None => models.push(mark),
        }
    }

    /// `RemoveSkeletonWallmarksFromObject`: of what stands there, whichever model it had
    pub fn forget(&self, place: *const Matrix) {
        for slot in self.slots().iter_mut() {
            slot.models.retain(|m| !m.is_at(place));
        }
    }
    /// `RemoveSkeletonWallmarksFromModel`, before the model goes
    pub(super) fn forget_model(&self, body: *const Body) {
        for slot in self.slots().iter_mut() {
            slot.models.retain(|m| !core::ptr::eq(m.body, body));
        }
    }
    /// `MoveSkeletonWallmarks`: what stands at `place` has the model `new` now. Returns when the last mark on it goes.
    ///
    /// # Safety
    /// The models of the marks are still there.
    pub(super) unsafe fn change_model(&self, place: *const Matrix, new: &Body) -> f32 {
        let mut until = 0.0f32;
        for mark in self.slots().iter_mut().flat_map(|slot| &mut slot.models).filter(|m| m.is_at(place)) {
            // The old model may belong to something else already.
            mark.hidden = !core::ptr::eq((*mark.body).skeleton(), new.skeleton());
            if !mark.hidden {
                mark.body = new;
                until = until.max(mark.mark.time.end());
            }
        }
        until
    }

    /// `UpdateWallmarks`: takes out marks whose time is over.
    pub fn update(&self, now: f32) {
        for slot in self.slots().iter_mut() {
            slot.level.retain_mut(|(_, marks)| {
                let mut i = 0;
                while i < marks.len() {
                    if marks[i].time.is_over(now) {
                        marks.swap_remove(i);
                    } else {
                        i += 1;
                    }
                }
                !marks.is_empty()
            });
            slot.models.retain(|m| !m.mark.time.is_over(now));
        }
    }

    /// The marks themselves
    ///
    /// # Safety
    /// The models of the marks are still there.
    unsafe fn draw_all(&self, sight: &Sight, now: f32, frame: u32, is_sector_visible: impl Fn(Sector) -> bool) -> InView {
        let mut seen = InView::default();
        let on_level = r_wallmarks_static.get() != 0;
        let mut room = Vec::new();
        for slot in self.slots().iter_mut() {
            let mut pen = Pen { shader: &slot.picture, to: core::ptr::null_mut(), start: 0, count: 0, triangles: 0 };
            for (sector, marks) in &slot.level {
                if !on_level || !is_sector_visible(*sector) {
                    continue;
                }
                for mark in marks {
                    let Some(large) = sight.sees(&mark.bounds) else { continue };
                    seen.level += 1;
                    if large {
                        let color = color_at(mark.time.start, mark.time.lasts, now);
                        pen.write(mark.corners.len() as u32, false, |first, count, to| {
                            for (i, corner) in mark.corners[first as usize..][..count as usize].iter().enumerate() {
                                to.add(i).write_unaligned(Corner { color, ..*corner });
                            }
                            count
                        });
                    }
                }
            }
            pen.end(false);
            for OnModel { body, mark, hidden } in &mut slot.models {
                if *hidden {
                    continue;
                }
                mark.move_bounds();
                let Some(large) = sight.sees(&mark.bounds) else { continue };
                seen.models += 1;
                // The bones are only those of now if the model is in this picture.
                if large && (**body).unseen().frame == frame {
                    let moved = mark.moved(&**body, now, &mut room);
                    pen.write(mark.corner_count(), true, |first, count, to| {
                        mark.write(moved, first, count, to);
                        count
                    });
                }
            }
            pen.end(true);
            seen.triangles += pen.triangles;
        }
        seen
    }

    /// `Render`: a bit nearer than all else, so that they lie on it
    ///
    /// # Safety
    /// The models of the marks are still there, and this is the thread that draws.
    pub unsafe fn draw(&self, c: &mut Camera) -> InView {
        let (depth, view) = (c.project.c.z, *c.view);
        c.project.c.z -= ps_r__WallmarkSHIFT.get();
        painter::world(&Matrix::IDENTITY);
        painter::transform(Transform::Project, c.project);
        *c.view = Matrix::camera_dir(c.eye.mad(c.direction, ps_r__WallmarkSHIFT_V.get()), c.direction, c.top);
        painter::transform(Transform::View, c.view);

        let sight = Sight { frustum: c.frustum, eye: c.eye, smallest: r_ssaDISCARD.get() * r_wallmarks_ssa_k.get() };
        let seen = self.draw_all(&sight, c.now, c.frame, |sector| (c.is_sector_visible)(sector));
        (c.level)();

        *c.view = view;
        c.project.c.z = depth;
        painter::transform(Transform::View, c.view);
        painter::transform(Transform::Project, c.project);
        seen
    }
}

// ---- C interface, only for rigs: xr_rs_wallmark.h of oracle/common/last_layers.sh ----

#[no_mangle]
pub extern "C" fn xr_rs_wm_clear(marks: &Marks) {
    marks.clear();
}

/// `lasts`: 0 for as long as the player set
///
/// # Safety
/// `level` is a `CDB::MODEL::handle`, or null, and `picture` a living shader.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_wm_add(
    marks: &Marks, level: *const LevelModel, shot: &Shot, picture: *mut Shader, start: f32, lasts: f32, sector_of: unsafe extern "C" fn(&Vec3) -> Sector,
) {
    let (Some(level), Some(picture)) = (level.as_ref(), ShaderRef::hold(picture)) else { return };
    if r_wallmarks_static.get() != 0 {
        let lasts = if lasts != 0.0 { lasts } else { ps_r__WallmarkTTL.get() * 15.0 };
        marks.add(level, shot, picture, Time { start, lasts }, |p| sector_of(&p));
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_wm_update(marks: &Marks, now: f32) {
    marks.update(now);
}

/// For the rigs: a mark, wherever it is.
#[repr(C)]
pub struct Listed {
    shader: *mut Shader,
    /// Null for a mark on the level
    body: *const Body,
    sector: Sector,
    bounds: Sphere,
    start: f32,
    lasts: f32,
    /// Of a mark on a model: where the shot hit
    at: Vec3,
    count: u32,
    corners: *const Corner,
}

#[cfg(not(windows))]
impl Listed {
    fn on_model(shader: *mut Shader, body: *const Body, m: &super::skin::Mark) -> Listed {
        let (Time { start, lasts }, corners) = (m.time, core::ptr::null());
        Listed { shader, body, sector: Sector::MAX, bounds: m.bounds, start, lasts, at: m.at, count: m.corner_count(), corners }
    }
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// # Safety
/// The models of the marks are still there, and this is the thread that draws.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_wm_draw(marks: &Marks, camera: &mut Camera) -> InView {
    marks.draw(camera)
}

/// # Safety
/// `marks` comes from [`xr_rs_wm_new`]. Nothing uses it during or after this.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_wm_free(marks: *mut Marks) {
    if !marks.is_null() {
        drop(Box::from_raw(marks));
    }
}

/// For the rigs: all marks, in their order.
///
/// # Safety
/// `give` takes what it gets.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_wm_list(marks: &Marks, ctx: *mut core::ffi::c_void, give: unsafe extern "C" fn(*mut core::ffi::c_void, &Listed)) {
    for slot in marks.slots().iter() {
        let shader = slot.picture.address();
        for (sector, list) in &slot.level {
            for m in list {
                let (corners, count) = (m.corners.as_ptr(), m.corners.len() as u32);
                let Time { start, lasts } = m.time;
                give(ctx, &Listed { shader, body: core::ptr::null(), sector: *sector, bounds: m.bounds, start, lasts, at: Vec3::ZERO, count, corners });
            }
        }
        for m in &slot.models {
            give(ctx, &Listed::on_model(shader, m.body, &m.mark));
        }
    }
}

#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_wm_new() -> *mut Marks {
    Box::into_raw(Box::default())
}

/// For the rigs, so that a few marks do not fit at once
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_wm_room_for_rigs(corners: u32) {
    ROOM.store(corners, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collector::find_similar;
    use crate::math::Random;

    #[test]
    fn layouts() {
        assert_eq!(size_of::<Corner>(), 24);
        assert_eq!([size_of::<Shot>(), size_of::<Camera>(), size_of::<InView>(), size_of::<Listed>()], [24, 88, 12, 72]);
    }

    #[test]
    fn corners_as_by_looking_through_all() {
        let mut r = Random::new(1);
        let (mut fast, mut slow) = (Corners::default(), Vec::new());
        for _ in 0..20_000 {
            // Many in nearly the same places, also at the borders of cells.
            let mut near = || r.rand_i_max(12) as f32 / 16.0 - 0.25 + r.rand_i_max(7) as f32 * 0.4 * EPS - 1.2 * EPS;
            let v = Vec3::new(near(), near(), near());
            let expected = find_similar(&slow, v, EPS).unwrap_or(slow.len());
            if expected == slow.len() {
                slow.push(v);
            }
            assert_eq!(fast.add(v) as usize, expected);
        }
        assert!(slow.len() > 1000);
    }

    #[test]
    fn colors() {
        assert_eq!(color_at(5.0, -1.0, 100.0), 0x0080_8080);
        assert_eq!(color_at(5.0, 10.0, 10.0), 0x7F80_8080);
        assert_eq!(color_at(5.0, 10.0, 100.0), 0xFF80_8080);
    }
}

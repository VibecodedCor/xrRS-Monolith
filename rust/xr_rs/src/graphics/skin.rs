//! Triangles of characters and other models with bones, on the CPU: which one a ray hits, and marks
//! on them (blood, bullet holes). Ported from the wallmark parts of
//! `src/Layers/xrRender/SkeletonCustom.cpp` and `SkeletonX.cpp`.
//!
//! The graphics card moves the vertices with the bones when it draws. Here the same is done for the
//! few triangles in question. A model has several parts ("children"). All models of a kind share a
//! [`Surface`] for each, which knows the triangles that every bone moves.
//!
//! Only the parts that are drawn count, and so does their order: the first
//! part with a hit wins, and it is the order of the triangles of a mark.

use super::animation::walk::Instance;
use super::model::Visual;
use super::model_part::Part;
use super::model_verts::{by_links, faces_of_bones, SIZES};
use super::skeleton::body::Body;
use super::painter::ShaderRef;
use super::settings::ps_r__WallmarkTTL;
use super::shaders::Shader;
use super::wallmark::{color_at, uv_of, view_of, Corner, Marks, Time};
use crate::cdb::ray_tri;
use crate::frustum::Frustum;
use crate::intersect::{ray_obb, sphere_obb, sphere_tri, SphereTri};
use crate::engine_settings::r_wallmarks_dynamic;
use crate::math::random::Shared;
use crate::math::scalar::deg2rad;
use crate::math::{Matrix, Obb, Sphere, Vec2, Vec3, EPS};
use core::ffi::c_void;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The matrices that move vertices, `CBoneInstance::mRenderTransform`. Another thread may be making them: a triangle
/// that was hit just then can be off by a frame, as it always could.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bones {
    /// The matrix of the first bone.
    first: *const u8,
    /// Bytes from one bone to the next.
    stride: u32,
    count: u32,
}

impl Bones {
    pub(super) fn of(body: &Body) -> Bones {
        let first = body.instances();
        let count = if first.is_null() { 0 } else { body.count() as u32 };
        Bones { first: first.wrapping_byte_add(Instance::RENDER).cast(), stride: size_of::<Instance>() as u32, count }
    }
    #[inline(always)]
    pub(super) unsafe fn get(&self, i: u16) -> Option<&Matrix> {
        ((i as u32) < self.count).then(|| &*self.first.add(i as usize * self.stride as usize).cast())
    }
    /// `p` moved by each of the bones.
    unsafe fn moved<const N: usize>(&self, bones: [u16; N], p: Vec3) -> Option<[Vec3; N]> {
        let mut all = [p; N];
        for (p, bone) in all.iter_mut().zip(bones) {
            *p = self.get(bone)?.transform_tiny(*p);
        }
        Some(all)
    }
}

/// Where a vertex (`vertBoned1W` to `vertBoned4W`) has what matters here. `N` is how many bones move it.
pub(super) unsafe fn position<const N: usize>(v: *const u8) -> Vec3 {
    v.add(if N == 1 { 0 } else { N * 2 }).cast::<Vec3>().read_unaligned()
}
pub(super) unsafe fn bone<const N: usize>(v: *const u8, i: usize) -> u16 {
    if N == 1 {
        v.add(56).cast::<u32>().read_unaligned() as u16
    } else {
        v.cast::<u16>().add(i).read_unaligned()
    }
}
/// Of all bones but the last.
pub(super) unsafe fn weight<const N: usize>(v: *const u8, i: usize) -> f32 {
    v.add(N * 2 + 48).cast::<f32>().add(i).read_unaligned()
}

/// `get_pos_bones`: where the bones move the vertex.
#[inline(always)]
unsafe fn place<const N: usize>(bones: &Bones, v: *const u8) -> Option<Vec3> {
    let p = position::<N>(v);
    let moved = |i| Some(bones.get(bone::<N>(v, i))?.transform_tiny(p));
    let w = |i| weight::<N>(v, i);
    Some(match N {
        1 => moved(0)?,
        2 => blend2([moved(0)?, moved(1)?], w(0)),
        3 => blend3([moved(0)?, moved(1)?, moved(2)?], w(0), w(1)),
        _ => blend4([moved(0)?, moved(1)?, moved(2)?, moved(3)?], [w(0), w(1), w(2)], 1.0 - w(0) - w(1) - w(2)),
    })
}

/// The triangles of one part of a model, as all models of the kind have them.
pub struct Surface {
    part: Arc<Part>,
    /// Among the indices of the part
    first: usize,
    /// Numbers of triangles, bone after bone. Those of a bone are in order, and each is there once.
    faces: Vec<u16>,
    /// For each bone, where its triangles end in `faces`
    ends: Vec<u32>,
}

impl Surface {
    pub(super) fn new(part: Arc<Part>, first: u32, count: u32, bones: usize) -> Surface {
        let first = first as usize;
        let indices = part.indices().get(first..).unwrap_or(&[]);
        let indices = &indices[..indices.len().min(count as usize)];
        // SAFETY: the part has as many vertices as it says, with as many bones each.
        let of_bones = unsafe { by_links!(part.links, faces_of_bones)(part.verts, part.vert_count, 0, indices, bones as u32) };
        let mut faces = Vec::new();
        let mut ends = Vec::with_capacity(bones);
        for mut list in of_bones {
            list.sort_unstable();
            list.dedup();
            faces.extend(list);
            ends.push(faces.len() as u32);
        }
        faces.shrink_to_fit();
        Surface { part, first, faces, ends }
    }

    fn faces(&self, bone: u16) -> &[u16] {
        let bone = usize::from(bone);
        let Some(&end) = self.ends.get(bone) else { return &[] };
        let start = if bone == 0 { 0 } else { self.ends[bone - 1] };
        &self.faces[start as usize..end as usize]
    }

    /// Those with triangles here
    pub(super) fn bones(&self) -> impl Iterator<Item = u16> + '_ {
        (0..self.ends.len() as u16).filter(|&bone| !self.faces(bone).is_empty())
    }

    /// The vertex, if there is one with this number. `N` is `links`.
    unsafe fn vertex<const N: usize>(&self, i: u16) -> Option<*const u8> {
        (u32::from(i) < self.part.vert_count).then(|| self.part.verts.add(usize::from(i) * SIZES[N - 1]))
    }

    /// The corners of a triangle. `None` if a number is out of range.
    #[inline(always)]
    unsafe fn corners<const N: usize>(&self, face: u16) -> Option<[*const u8; 3]> {
        let at = self.first + usize::from(face) * 3;
        let &[a, b, c] = self.part.indices().get(at..at + 3)? else { return None };
        Some([self.vertex::<N>(a)?, self.vertex::<N>(b)?, self.vertex::<N>(c)?])
    }

    /// And where they are now
    #[inline(always)]
    unsafe fn triangle<const N: usize>(&self, bones: &Bones, face: u16) -> Option<([*const u8; 3], [Vec3; 3])> {
        let verts = self.corners::<N>(face)?;
        let place = |v| place::<N>(bones, v);
        Some((verts, [place(verts[0])?, place(verts[1])?, place(verts[2])?]))
    }
}

/// The parts of a model that are drawn.
#[derive(Clone, Copy)]
struct Drawn<'a> {
    surfaces: &'a [Surface],
    v: &'a Visual,
}

impl<'a> Drawn<'a> {
    /// The parts stay as long as this is used.
    unsafe fn new(body: &'a Body, v: &'a Visual) -> Self {
        Drawn { surfaces: body.skeleton().surfaces(), v }
    }
    unsafe fn iter(self) -> impl Iterator<Item = &'a Surface> {
        self.v.places().filter_map(move |i| self.surfaces.get(i))
    }
}

pub(super) fn blend2([p0, p1]: [Vec3; 2], w: f32) -> Vec3 {
    p0.lerp(p1, w)
}
pub(super) fn blend3([p0, p1, p2]: [Vec3; 3], w0: f32, w1: f32) -> Vec3 {
    p0.mul(w0).add(p1.mul(w1)).add(p2.mul(1.0 - w0 - w1))
}
/// `last` is the weight that is left for the last bone.
pub(super) fn blend4([p0, p1, p2, p3]: [Vec3; 4], [w0, w1, w2]: [f32; 3], last: f32) -> Vec3 {
    p0.mul(w0).add(p1.mul(w1)).add(p2.mul(w2)).add(p3.mul(last))
}

// ---- hitting a triangle ------------------------------------------------------------------

/// `IKinematics::pick_result`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picked {
    pub(crate) normal: Vec3,
    pub(crate) dist: f32,
    tri: [Vec3; 3],
}

/// `pick_bone`: the first triangle of the bone closer than `dist`. Not the closest one. Without
/// a hit, `out` has the last triangle that was looked at.
unsafe fn pick<const N: usize>(surface: &Surface, bones: &Bones, bone: u16, start: Vec3, dir: Vec3, dist: f32, out: &mut Picked) -> bool {
    for &face in surface.faces(bone) {
        let Some((_, tri)) = surface.triangle::<N>(bones, face) else { continue };
        out.tri = tri;
        let hit = ray_tri(start, dir, tri.each_ref(), true);
        out.dist = hit.map_or(f32::MAX, |hit| hit.range);
        if hit.is_some() && out.dist < dist {
            out.normal = Vec3::normal_of(tri[0], tri[1], tri[2]);
            return true;
        }
    }
    false
}

/// The ray in the space of the model.
fn to_model(model: &Matrix, start: Vec3, dir: Vec3) -> (Vec3, Vec3) {
    let inverse = model.invert();
    (inverse.transform_tiny(start), inverse.transform_dir(dir))
}

// ---- marks -------------------------------------------------------------------------------

/// `CSkeletonWallmark::WMFace`: a triangle of a mark. It moves with the bones.
#[derive(Clone, Copy)]
struct Face {
    verts: [Vec3; 3],
    uv: [Vec2; 3],
    bones: [[u16; 4]; 3],
    weights: [[f32; 3]; 3],
}

/// Where a shot hit a model, in the model's space.
struct Contact {
    p: Vec3,
    /// Halfway between that of the surface and the way back to the shooter.
    normal: Vec3,
}

/// The first half of `CKinematics::AddWallmark`: where the shot hits, and which bones are near.
unsafe fn hit(body: &Body, drawn: Drawn, model: &Matrix, start: Vec3, dir: Vec3, size: f32) -> Option<(Contact, Vec<u16>)> {
    let (start, dir) = to_model(model, start, dir);
    let skeleton = body.skeleton();
    let bones = Bones::of(body);
    let shapes: Vec<(u16, Obb)> = (0..bones.count as usize)
        .filter(|&i| body.is_seen(i) && skeleton.can_be_hit(i))
        .map(|i| (i as u16, skeleton.bounds()[i].transform((*body.instances().add(i)).transform())))
        .collect();

    let mut best = None;
    let mut dist = f32::MAX;
    let mut result = Picked { normal: Vec3::ZERO, dist, tri: [Vec3::ZERO; 3] };
    for (bone, shape) in &shapes {
        if ray_obb(start, dir, shape) {
            for surface in drawn.iter() {
                if by_links!(surface.part.links, pick)(surface, &bones, *bone, start, dir, dist, &mut result) {
                    dist = result.dist;
                    best = Some(result.normal);
                }
            }
        }
    }
    let normal = best?.add(dir.neg()).normalize();
    let p = start.mad(dir, dist);
    let around = Sphere::new(p, size);
    let near = shapes.iter().filter(|(_, shape)| sphere_obb(around, shape)).map(|&(bone, _)| bone).collect();
    Some((Contact { p, normal }, near))
}

/// `_FillVerticesSoft1W` to `4W`: the triangles of a bone near the mark that face the same way.
unsafe fn cut<const N: usize>(surface: &Surface, bones: &Bones, bone_id: u16, view: &Matrix, at: &Contact, size: f32, faces: &mut Vec<Face>) {
    let around = Sphere::new(at.p, size);
    for &face in surface.faces(bone_id) {
        let Some((verts, tri)) = surface.triangle::<N>(bones, face) else { continue };
        if Vec3::normal_of(tri[0], tri[1], tri[2]).dot(at.normal) < EPS || sphere_tri(around, tri.each_ref()) == SphereTri::None {
            continue;
        }
        faces.push(Face {
            verts: verts.map(|v| position::<N>(v)),
            uv: tri.map(|p| uv_of(view, p)),
            // Bones that are not used are the same as the last one that is.
            bones: verts.map(|v| [0, 1, 2, 3].map(|i| bone::<N>(v, i.min(N - 1)))),
            weights: verts.map(|v| [0, 1, 2].map(|i| if i + 1 < N { weight::<N>(v, i) } else { 0.0 })),
        });
    }
}

/// `CSkeletonWallmark`: a mark on a model.
pub(super) struct Mark {
    /// In the world, when it was drawn last
    pub(super) bounds: Sphere,
    /// Where the shot hit, in the model's space
    pub(super) at: Vec3,
    pub(super) time: Time,
    /// Where the model is. The game changes it.
    model: *const Matrix,
    size: f32,
    /// Each corner once, although several triangles have it
    corners: Vec<Bound>,
    /// Three for each triangle
    indices: Vec<u32>,
}

/// `WMVertex`: a corner of a mark, which moves with up to four bones
#[derive(Clone, Copy)]
struct Bound {
    p: Vec3,
    uv: Vec2,
    bones: [u16; 4],
    weights: [f32; 3],
}
impl Bound {
    /// Those that are the same to the last bit are one.
    fn key(&self) -> [u32; 10] {
        let [b0, b1, b2, b3] = self.bones.map(u32::from);
        let [x, y, z, u, v, w0, w1, w2] =
            [self.p.x, self.p.y, self.p.z, self.uv.x, self.uv.y, self.weights[0], self.weights[1], self.weights[2]].map(f32::to_bits);
        [x, y, z, u, v, w0, w1, w2, b0 | b1 << 16, b2 | b3 << 16]
    }
}
/// `WeldFaces`: every corner and every triangle once. One that moves with several bones was found once for each of them.
fn weld(faces: &[Face]) -> (Vec<Bound>, Vec<u32>) {
    let (mut corners, mut indices) = (Vec::new(), Vec::new());
    let (mut known, mut seen) = (HashMap::new(), HashSet::new());
    for face in faces {
        let triangle = [0, 1, 2].map(|k| {
            let corner = Bound { p: face.verts[k], uv: face.uv[k], bones: face.bones[k], weights: face.weights[k] };
            *known.entry(corner.key()).or_insert_with(|| {
                corners.push(corner);
                corners.len() as u32 - 1
            })
        });
        if seen.insert(triangle) {
            indices.extend(triangle);
        }
    }
    corners.shrink_to_fit();
    indices.shrink_to_fit();
    (corners, indices)
}

/// A mark that is drawn, and the bones that move it. They have to be there as long as the mark.
pub(super) struct OnModel {
    pub(super) body: *const Body,
    pub(super) mark: Mark,
    /// The object has another model now, which the mark is not for.
    pub(super) hidden: bool,
}
impl OnModel {
    /// Whether the two are nearly in the same place of the same thing. Then the newer one takes the place of the other.
    pub(super) fn is_like(&self, other: &OnModel) -> bool {
        self.body == other.body && self.mark.model == other.mark.model && self.mark.at.similar(other.mark.at, 0.02)
    }
    /// Whether it is on what stands there
    pub(super) fn is_at(&self, place: *const Matrix) -> bool {
        self.mark.model == place
    }
}
// SAFETY: C++ takes care that the model, whose place and bones these point to, is there.
unsafe impl Send for OnModel {}

impl Mark {
    /// How much of its time is over
    fn gone(&self, now: f32) -> f32 {
        if self.time.lasts == -1.0 {
            0.0
        } else {
            (now - self.time.start) / self.time.lasts
        }
    }
    /// `UpdateBounds`
    pub(super) unsafe fn move_bounds(&mut self) {
        self.bounds = Sphere::new((*self.model).transform_tiny(self.at), self.size * 2.0);
    }
    pub(super) fn corner_count(&self) -> u32 {
        self.indices.len() as u32
    }

    /// `RenderWallmark`: where its corners are now
    pub(super) unsafe fn moved<'a>(&self, body: &Body, now: f32, room: &'a mut Vec<Corner>) -> &'a [Corner] {
        let bones = Bones::of(body);
        let color = color_at(self.time.start, self.time.lasts, now);
        room.clear();
        room.extend(self.corners.iter().map(|c| {
            // A bone that the model does not have: the corner stays where it was made.
            let p = corner(&bones, c.p, c.bones, c.weights).unwrap_or(c.p);
            Corner { p: (*self.model).transform_tiny(p), color, uv: c.uv }
        }));
        room
    }
    /// Writes `count` corners of triangles from `first` on to where the graphics card reads them. Only writes there.
    pub(super) unsafe fn write(&self, moved: &[Corner], first: u32, count: u32, to: *mut Corner) {
        for (i, &index) in self.indices[first as usize..][..count as usize].iter().enumerate() {
            to.add(i).write_unaligned(moved[index as usize]);
        }
    }
}

/// `CKinematics::wallmarks`: the marks of a model that have not been seen yet. From then on [`Marks`] has them.
#[derive(Default)]
pub(super) struct Unseen {
    list: Vec<(ShaderRef, Mark)>,
    /// `wm_frame`: when they were last looked through, which is once in each picture that the model is in
    pub(super) frame: u32,
    /// `wm_end_time`: when the last mark goes, also of those that are drawn
    until: f32,
}
// SAFETY: as for `OnModel`.
unsafe impl Send for Unseen {}

impl Unseen {
    pub(super) fn clear(&mut self) {
        self.list.clear();
        self.until = 0.0;
    }
    /// `CalculateWallmarks`: gives away marks that are in view, and forgets those whose time is over.
    unsafe fn look(&mut self, frame: u32, now: f32, view: &Frustum) -> Vec<(ShaderRef, Mark)> {
        let mut seen = Vec::new();
        if self.frame == frame {
            return seen;
        }
        self.frame = frame;
        for (picture, mut mark) in core::mem::take(&mut self.list) {
            // Not a number is over too.
            #[allow(clippy::neg_cmp_op_on_partial_ord)]
            if !(mark.gone(now) < 1.0) {
                continue;
            }
            mark.move_bounds();
            if view.test_sphere_dirty(mark.bounds.p, mark.bounds.r) {
                seen.push((picture, mark));
            } else {
                self.list.push((picture, mark));
            }
        }
        seen
    }
}

/// Where the bones move a corner of a mark. How many bones it has shows in those that are the same.
unsafe fn corner(bones: &Bones, p: Vec3, [b0, b1, b2, b3]: [u16; 4], w: [f32; 3]) -> Option<Vec3> {
    Some(if b0 == b1 {
        bones.get(b0)?.transform_tiny(p)
    } else if b1 == b2 {
        blend2(bones.moved([b0, b1], p)?, w[0])
    } else if b2 == b3 {
        blend3(bones.moved([b0, b1, b2], p)?, w[0], w[1])
    } else {
        // Added up first, unlike in `place`.
        blend4(bones.moved([b0, b1, b2, b3], p)?, w, 1.0 - (w[0] + w[1] + w[2]))
    })
}

// ---- C interface, only for rigs: xr_rs_skin.h of oracle/common/last_layers.sh ----
//
// Safety, for all of these: pointers must be to live objects of the type named in the header, the model is that of
// this body, and so are marks.

/// `CKinematics::PickBone`: the first part of the model with a hit. `out` is in the world's space then. Without a hit it
/// has the last triangle that was looked at, in the model's.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_skin_pick(
    body: &Body,
    bone: u16,
    model: &Matrix,
    start: &Vec3,
    dir: &Vec3,
    dist: f32,
    out: &mut Picked,
) -> i32 {
    let (start, dir) = to_model(model, *start, *dir);
    let bones = Bones::of(body);
    let found = Drawn::new(body, body.visual()).iter().any(|s| by_links!(s.part.links, pick)(s, &bones, bone, start, dir, dist, out));
    if found {
        out.normal = model.transform_dir(out.normal);
        out.tri = out.tri.map(|p| model.transform_tiny(p));
    }
    found as i32
}

/// `EnumBoneVertices`: the corners of all triangles that a bone moves, where they are in the file.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_skin_corners(body: &Body, bone: u16, give: unsafe extern "C-unwind" fn(*mut c_void, *const Vec3), ctx: *mut c_void) {
    unsafe fn corners<const N: usize>(s: &Surface, bone: u16, give: &dyn Fn(Vec3)) {
        for verts in s.faces(bone).iter().filter_map(|&face| s.corners::<N>(face)) {
            verts.iter().for_each(|&v| give(position::<N>(v)));
        }
    }
    for s in Drawn::new(body, body.visual()).iter() {
        by_links!(s.part.links, corners)(s, bone, &|p| give(ctx, &p));
    }
}

/// A new mark: the picture and its size, how long it stays.
#[repr(C)]
pub struct New<'a> {
    /// Where the model is. Stays as long as the mark.
    pub(crate) model: *const Matrix,
    pub(crate) start: Vec3,
    pub(crate) dir: Vec3,
    pub(crate) size: f32,
    pub(crate) now: f32,
    pub(crate) lasts: f32,
    pub(crate) random: &'a Shared,
}

/// `CKinematics::AddWallmark`. `lasts` 0: as long as the player set
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_skin_mark(body: &Body, new: &New, picture: *mut Shader) {
    if r_wallmarks_dynamic.get() == 0 {
        return;
    }
    let Some(picture) = ShaderRef::hold(picture) else { return };
    let drawn = Drawn::new(body, body.visual());
    let Some((at, near)) = hit(body, drawn, &*new.model, new.start, new.dir, new.size) else { return };
    let angle = new.random.rand_f_range(deg2rad(-20.0), deg2rad(20.0));
    let view = view_of(at.normal, at.p, 1.0 / (0.9 * new.size), angle);
    let bones = Bones::of(body);
    let mut faces = Vec::new();
    for s in Drawn::new(body, body.visual()).iter() {
        for &bone in &near {
            by_links!(s.part.links, cut)(s, &bones, bone, &view, &at, new.size, &mut faces);
        }
    }
    let (corners, indices) = weld(&faces);
    let time = Time { start: new.now, lasts: if new.lasts != 0.0 { new.lasts } else { ps_r__WallmarkTTL.get() } };
    let mut mark = Mark { bounds: Sphere::new(at.p, 0.0), at: at.p, time, model: new.model, size: new.size, corners, indices };
    mark.move_bounds();
    let mut unseen = body.unseen();
    // In nearly the same place as another: it goes.
    if let Some(old) = unseen.list.iter().position(|(p, m)| *p == picture && m.at.similar(at.p, 0.02)) {
        unseen.list.swap_remove(old);
    }
    unseen.until = unseen.until.max(mark.time.end());
    unseen.list.push((picture, mark));
}

/// `CalculateWallmarks`, once in a frame: marks that are in `view` go to those that are drawn.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_skin_marks_look(body: &Body, frame: u32, now: f32, view: &Frustum, drawn: &Marks) {
    // Marks are moved after the model is drawn, so the bones have to be those of this moment for both.
    let until = body.unseen().until;
    if until > now {
        body.calculate(true);
    }
    let seen = body.unseen().look(frame, now, view);
    for (picture, mark) in seen {
        drawn.add_on_model(OnModel { body, mark, hidden: false }, picture);
    }
}

/// `TakeWallmarks`: what stands at `place` changes its model from `old` to `new`. Its marks go on if the new one is of the same
/// kind, and else are not seen until it has such a model again.
///
/// # Safety
/// See the note above.
pub(super) unsafe fn take_marks(new: &Body, old: &Body, place: *const Matrix, drawn: &Marks) {
    // Those that were never seen are still with the old one.
    let waiting = core::mem::take(&mut old.unseen().list);
    for (picture, mark) in waiting {
        drawn.add_on_model(OnModel { body: old, mark, hidden: false }, picture);
    }
    let until = drawn.change_model(place, new);
    let mut unseen = new.unseen();
    unseen.until = unseen.until.max(until);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!([size_of::<Picked>(), size_of::<New>()], [52, 56]);
    }

    #[test]
    fn a_triangle_of_two_bones_once() {
        let v = |x: f32| Vec3::new(x, 0.0, 1.0);
        let face = |a: f32| Face { verts: [v(a), v(a + 1.0), v(a + 2.0)], uv: [Vec2::new(a, 0.0), Vec2::new(a + 1.0, 0.0), Vec2::new(a + 2.0, 0.0)], bones: [[1, 2, 2, 2]; 3], weights: [[0.5, 0.0, 0.0]; 3] };
        let (corners, indices) = weld(&[face(0.0), face(1.0), face(0.0)]);
        assert_eq!((corners.len(), indices), (4, vec![0, 1, 2, 1, 2, 3]));
    }

    #[test]
    fn numbers_out_of_range() {
        let vertex = [0u8; 60]; // all by bone 0
        let still = Matrix::scale(Vec3::splat(1.0));
        let part = unsafe { Part::read(1, vertex.as_ptr(), 1, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0], 77) }.unwrap();
        let surface = Surface::new(Arc::new(part), 0, 6, 1);
        assert_eq!((surface.faces(0), surface.faces(1)), (&[0, 1][..], &[][..]));
        let bones = |count| Bones { first: (&raw const still).cast(), stride: 0, count };
        unsafe {
            assert!(surface.triangle::<1>(&bones(1), 0).is_some());
            assert!(surface.triangle::<1>(&bones(0), 0).is_none());
            assert!(surface.triangle::<1>(&bones(1), 1).is_none());
            assert!(surface.triangle::<1>(&bones(1), 2).is_none());
            assert!(surface.triangle::<1>(&bones(1), u16::MAX).is_none());
        }
    }
}

//! Draws a part of a model with bones: tells the shaders where its bones are now and where they were in the picture before,
//! or moves the vertices here if the graphics card has no room for so many bones. Ported from `CSkeletonX::_Render` and
//! `_Render_soft`.

use super::animation::walk::Instance;
use super::constants::{Constant, Transforms};
use super::drawing::{Drawing, Sum};
use super::model::{Shape, Visual};
use super::skeleton::body::Body;
use super::skin::Bones;
use crate::gpu::dx11::buffers::{self, Stream};
use crate::math::matrix::WideRows;
use crate::math::Matrix;

/// `RM_SKINNING_SOFT` and `RM_SINGLE`; all others are for as many bones as the vertex shader mixes
const ON_CPU: u32 = 0;
const ONE_BONE: u32 = 1;

/// What is the same for many of them
pub struct Skins {
    pub(super) transforms: *mut Transforms,
    pub(super) stream: *mut Stream,
    /// `R_statistics::s_dynamic` and those behind it: all, then by [`Part::way`]
    pub(super) sums: *mut [Sum; 7],
    /// `m_wvp_prev`, `sbones_array` and `sbones_array_prev` of the shaders in use, or null. The last is only for the picture
    /// itself, not for maps of shadows and the like.
    pub(super) full_before: Constant,
    pub(super) bones: Constant,
    pub(super) bones_before: Constant,
    /// Whether the shaders want to know what moved
    pub(super) motion: u32,
}
/// Where the vertices of a part were written last
#[derive(Clone, Copy, Default)]
pub(super) struct Written {
    discards: u32,
    count: u32,
    offset: u32,
}

/// Where a model was, for the thread that draws. Part of a [`Body`].
pub struct History {
    /// The last frame in which it was drawn, 0 for never
    frame: u32,
    before: Matrix,
    now: Matrix,
}
impl Default for History {
    fn default() -> Self {
        Self { frame: 0, before: Matrix::IDENTITY, now: Matrix::IDENTITY }
    }
}
impl History {
    /// For the first part that is drawn in a frame: what was new is old now.
    ///
    /// # Safety
    /// Nobody else uses the bones meanwhile.
    unsafe fn step(&mut self, frame: u32, world: &Matrix, bones: *mut Instance, count: usize) {
        if frame <= self.frame {
            return;
        }
        // The first time it has not moved. C++ took whatever was in the memory for the place it came from.
        let is_new = self.frame == 0;
        self.frame = frame;
        self.before = if is_new { *world } else { self.now };
        self.now = *world;
        for i in 0..count {
            (*bones.add(i)).remember(is_new);
        }
    }
}

/// `detail`: 1 is all of it, below 0 as much as last time.
unsafe fn draw(d: &Drawing, s: &Skins, v: &Visual, body: &Body, detail: f32) {
    let Shape::Skin { part, levels } = v.shape() else { return };
    let (mut vertex_count, mut first_index, mut triangles) = (v.mesh.vertex_count, 0, v.mesh.triangles);
    if let Some(levels) = levels {
        let level = levels.pick_or(detail, true, &v.last_level);
        (vertex_count, first_index, triangles) = (level.vertex_count.into(), level.first_index, level.triangles.into());
    }
    let (geometry, transforms) = (v.mesh.geometry, &mut *s.transforms);
    let (to, context) = d.targets();
    let bones = body.instances();
    let count = if bones.is_null() { 0 } else { body.count() };
    let bone = part.way_bones as usize;

    if s.motion != 0 {
        let history = &mut *body.history();
        history.step(d.frame(), transforms.world(), bones, count);
        let mut world = WideRows::of(&history.before);
        if part.way == ONE_BONE && bone < count {
            world = world.mul_43(&WideRows::of((*bones.add(bone)).render_before()));
        }
        let (view, project) = transforms.camera_before();
        let view = WideRows::of(view).mul_43(&world);
        to.set(s.full_before, &WideRows::of(project).mul(&view));
    }

    let mut first_vertex = 0;
    match part.way {
        ON_CPU => {
            let (stream, w) = (&mut *s.stream, v.written());
            let mut at = w.get();
            if at.discards != stream.discards || at.count != vertex_count {
                let stride = d.stride(geometry);
                assert!(vertex_count.checked_mul(stride).is_some_and(|size| size <= stream.size), "a model with too many vertices");
                let mut offset = 0;
                let room = buffers::lock(stream, context, vertex_count, stride, &mut offset);
                if room.is_null() {
                    return; // the graphics card is gone
                }
                at = Written { discards: stream.discards, count: vertex_count, offset };
                w.set(at);
                part.move_to(vertex_count, &Bones::of(body), room.cast());
                buffers::unlock(stream, context, vertex_count, stride);
            }
            first_vertex = at.offset;
        }
        ONE_BONE => {
            if bone < count {
                let world = WideRows::of(transforms.world()).mul_43(&WideRows::of((*bones.add(bone)).render()));
                transforms.set_world(&world, to);
            }
        }
        _ => {
            let (first, count) = (bones.cast::<u8>(), bone.min(count) as u32);
            to.set_bones(s.bones, first.wrapping_add(Instance::RENDER), size_of::<Instance>(), count);
            to.set_bones(s.bones_before, first.wrapping_add(Instance::RENDER_BEFORE), size_of::<Instance>(), count);
        }
    }
    let sums = &mut *s.sums;
    sums[0].add(vertex_count);
    d.draw(geometry, first_vertex, vertex_count, first_index, triangles, &mut sums[part.way as usize + 1]);
}

/// # Safety
/// Only for the thread that draws. Everything must be that of the game, and the model a part of one with bones.
pub(super) unsafe fn part(d: &Drawing, s: &Skins, v: &Visual, detail: f32) {
    let body = &*(*v.whole).bones;
    let _held = body.hold();
    draw(d, s, v, body, detail);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size_of::<Written>(), 12);
    }
    #[test]
    fn steps() {
        let place = |x| Matrix::from_xyz(crate::math::Vec3::new(x, 0.0, 0.0));
        let mut h = History::default();
        let mut go = |frame, x| {
            unsafe { h.step(frame, &place(x), core::ptr::null_mut(), 0) };
            (h.before == place(1.0), h.before == place(2.0), h.now == place(2.0))
        };
        assert_eq!(go(5, 1.0), (true, false, false));
        assert_eq!(go(5, 3.0), (true, false, false));
        assert_eq!(go(6, 2.0), (true, false, true));
        assert_eq!(go(9, 2.0), (false, true, true));
    }
}

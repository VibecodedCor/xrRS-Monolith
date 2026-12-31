//! A collision model that belongs to Rust, `CDB::MODEL` for whoever needs no C++ for it.

use super::{build, ray_query, Hit, Model, RayTree, Tri};
use crate::math::Vec3;

pub struct Solid {
    verts: Vec<Vec3>,
    tris: Vec<Tri>,
    tree: RayTree,
}

impl Solid {
    /// `None` if there are fewer than two triangles, or one has a corner that is not there.
    pub fn new(verts: Vec<Vec3>, tris: Vec<Tri>) -> Option<Solid> {
        let tree = build::build(&verts, &tris)?;
        Some(Solid { verts, tris, tree })
    }

    /// `COLLIDER::ray_query`. Nothing is hit from a place that is not finite.
    pub fn ray_query(&self, start: Vec3, dir: Vec3, range: f32, mode: u32, emit: &mut dyn FnMut(&Hit)) {
        let model = Model { tree: &self.tree, verts: &self.verts, tris: &self.tris };
        ray_query(model, start, dir, range, mode, emit);
    }
}

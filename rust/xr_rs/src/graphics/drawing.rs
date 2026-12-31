//! Draws the lists of a frame that are sorted by what the graphics card has to change between two things, and the models of
//! the level: buildings and terrain, those with levels of detail, and trees. Ported from
//! `CDSGraphManager::r_dsgraph_render_graph` and from the `Render` of `Fvisual`, `FProgressive`, `FTreeVisual_ST` and
//! `FTreeVisual_PM`, for the renderer for DirectX 11.
//!
//! What only [`Drawer`](super::scene::draw::Drawer) knows is done there: states, tables of constants, textures, moving things and models of all other
//! kinds. All of that binds here again, so nothing here keeps a reference to what is bound.

use super::bus_mask::{Paint, Walk};
use super::constants::{Constant, Constants};
use super::draw_list::VisualPtr;
use super::geometry::Geometry;
use super::model::{kind, Mesh, Shape, Visual};
use super::model_file::{pick_level, tree_shader, TreeLook};
use super::scene::draw::Pen;
use super::shader_code::Code;
use crate::gpu::dx11::binding::{self, Binding, Card, Draw, DOMAIN, GEOMETRY, HULL, INDEXED, PIXEL, VERTEX};
use crate::gpu::dx11::context::Object;
use crate::math::matrix::WideRows;
use crate::math::scalar::clamp;
use crate::math::{Matrix, Vec3};
use core::arch::x86_64::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `FSlideWindowItem`
#[repr(C)]
pub struct Levels {
    windows: *const Level,
    count: u32,
    _reserved: [u32; 4],
}
/// `FSlideWindow`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Level {
    pub(super) first_index: u32,
    pub(super) triangles: u16,
    pub(super) vertex_count: u16,
}
impl Levels {
    /// `windows` has to stay where it is as long as this is used.
    pub(super) fn new(windows: &[Level], reserved: [u32; 4]) -> Self {
        Self { windows: windows.as_ptr(), count: windows.len() as u32, _reserved: reserved }
    }
}
/// `R_tree`
#[repr(C)]
pub struct TreeConstants {
    xform_v: Constant,
    xform: Constant,
    shared: [Constant; 3],
    scale: Constant,
    bias: Constant,
    sun: Constant,
    /// For which frame the shaders in use have what all trees share, 0 for none
    shared_frame: u32,
}
impl TreeConstants {
    /// Scale, wave and wind, which the shaders are told now
    pub(super) fn shares(&mut self, frame: u32) -> [Constant; 3] {
        self.shared_frame = frame;
        self.shared
    }
}
/// The first members of `CBackend::stat`
#[repr(C)]
pub struct Counts {
    triangles: u32,
    vertices: u32,
    draws: u32,
    vertex_shaders: u32,
    pixel_shaders: u32,
}
/// `R_statistics_element`
#[repr(C)]
pub struct Sum {
    vertices: u32,
    draws: u32,
}
impl Sum {
    pub(super) fn add(&mut self, vertices: u32) {
        self.vertices = self.vertices.wrapping_add(vertices);
        self.draws = self.draws.wrapping_add(1);
    }
}

/// What is the same for many draws
pub struct Drawing {
    pub(super) card: Card,
    pub(super) b: *mut Binding,
    pub(super) constants: *const Constants,
    /// `R_LOD::c_LOD`
    pub(super) detail: *const Constant,
    pub(super) tree: *const TreeConstants,
    pub(super) view: *const Matrix,
    pub(super) counts: *mut Counts,
    pub(super) level_sum: *mut Sum,
    pub(super) tree_sum: *mut Sum,
    pub(super) now: DrawingNow,
    /// Whether the card can make triangles finer
    pub(super) can_tessellate: bool,
}
/// What the renderer knows of it
#[derive(Clone, Copy)]
pub(super) struct DrawingNow {
    pub camera: *const Vec3,
    /// From where the shaders in use have what all trees share
    pub shared_camera: *const Vec3,
    /// Tells the shaders what all trees share
    pub share: unsafe fn(),
    pub frame: u32,
    /// Whether the maps of shadows are drawn
    pub shadows: bool,
    /// `ps_r__Tree_SBC`
    pub tree_light: f32,
}

impl Levels {
    /// The one to draw, with its number
    unsafe fn pick(&self, detail: f32) -> (&Level, u32) {
        // No level if `detail` is not a number: the C++ read anywhere then.
        let i = (pick_level(detail, self.count) as u32).min(self.count.wrapping_sub(1));
        (&*self.windows.add(i as usize), i)
    }
    /// `last`: the one from before, which a detail below 0 asks for
    pub(super) unsafe fn pick_or(&self, detail: f32, limit: bool, last: &AtomicU32) -> &Level {
        if detail >= 0.0 {
            let (level, i) = self.pick(if limit { clamp(detail, 0.0, 1.0) } else { detail });
            last.store(i, Relaxed);
            level
        } else {
            &*self.windows.add(last.load(Relaxed) as usize)
        }
    }
}

/// Every bit
fn is_same(a: &Vec3, b: &Vec3) -> bool {
    [a.x, a.y, a.z].map(f32::to_bits) == [b.x, b.y, b.z].map(f32::to_bits)
}

impl Drawing {
    /// `R_LOD::set_LOD`
    #[inline(always)]
    pub(super) unsafe fn tell_detail(&self, detail: f32) {
        if !(*self.detail).is_null() {
            (*self.constants).set_number(*self.detail, detail_factor(detail));
        }
    }
    #[inline(always)]
    unsafe fn is_finer(&self) -> bool {
        self.can_tessellate && !((*self.b).shaders[DOMAIN].is_null() && (*self.b).shaders[HULL].is_null())
    }
    /// `CBackend::set_Geometry`
    #[inline(always)]
    unsafe fn set_geometry(&self, geometry: *const u8) {
        let g = &*geometry.cast::<Geometry>();
        (*self.b).layouts = g.declaration.get().map_or(null_mut(), |d| d.layouts);
        binding::vertices(self.b, &self.card, g.vertices, g.stride);
        binding::indices(self.b, &self.card, g.indices);
    }
    /// What the numbers for shaders are written into, and the graphics card
    pub(super) fn targets(&self) -> (&Constants, Object) {
        // SAFETY: that of the game, as everything here.
        (unsafe { &*self.constants }, self.card.context)
    }
    pub(super) fn frame(&self) -> u32 {
        self.now.frame
    }
    /// Bytes of a vertex
    pub(super) unsafe fn stride(&self, geometry: *const u8) -> u32 {
        (*geometry.cast::<Geometry>()).stride
    }
    /// `CBackend::set_Geometry` and `Render` with triangles
    pub(super) unsafe fn draw(&self, geometry: *const u8, first_vertex: u32, vertex_count: u32, first_index: u32, triangles: u32, sum: *mut Sum) {
        self.set_geometry(geometry);
        let n = &mut *self.counts;
        n.draws = n.draws.wrapping_add(1);
        n.vertices = n.vertices.wrapping_add(vertex_count);
        n.triangles = n.triangles.wrapping_add(triangles);
        (*sum).add(vertex_count);
        let what = Draw { how: INDEXED, primitive: 4, primitives: triangles, start: first_index, base: first_vertex as i32, instances: 0, first_instance: 0 };
        binding::draw(self.b, &self.card, &what);
    }
    #[inline(always)]
    unsafe fn draw_all(&self, mesh: &Mesh, sum: *mut Sum) {
        self.draw(mesh.geometry, mesh.first_vertex, mesh.vertex_count, mesh.first_index, mesh.triangles, sum);
    }
    unsafe fn draw_level(&self, mesh: &Mesh, level: &Level, sum: *mut Sum) {
        self.draw(mesh.geometry, mesh.first_vertex, level.vertex_count as u32, mesh.first_index.wrapping_add(level.first_index), level.triangles as u32, sum);
    }
    /// `FTreeVisual::Render`
    unsafe fn tell_tree(&self, tree: &TreeLook) {
        let shade = tree_shader(&*self.view, tree, self.now.tree_light);
        let (to, c) = (&*self.constants, &*self.tree);
        to.set(c.xform_v, &WideRows::of(&shade.xform_v));
        to.set(c.xform, &WideRows::of(&tree.xform));
        to.set_row(c.scale, shade.scale);
        to.set_row(c.bias, shade.bias);
        to.set_row(c.sun, shade.sun);
        // The rest is the same for all trees of a picture. It is in the buffers of these shaders until they change, which
        // clears `shared_frame`.
        if c.shared_frame != self.now.frame || self.now.frame == 0 || !is_same(&*self.now.camera, &*self.now.shared_camera) {
            (self.now.share)();
        }
    }
    /// Draws it if it has a mesh and no bones. False: it is of another kind.
    #[inline(always)]
    unsafe fn model(&self, v: &Visual, detail: f32) -> bool {
        // What a mesh for shadows would be needed for; only then it is looked for.
        let shadows = self.now.shadows;
        match v.kind {
            kind::PLAIN => {
                let mesh = match () {
                    _ if !shadows || self.is_finer() => &v.mesh,
                    _ => if let Shape::Fast(fast) = v.shape() { fast } else { &v.mesh },
                };
                self.draw_all(mesh, self.level_sum);
            }
            kind::LEVELS => {
                let Shape::Levels { levels, fast } = v.shape() else { return true };
                match fast {
                    Some((mesh, levels)) if shadows => self.draw_level(mesh, levels.pick(clamp(detail, 0.0, 1.0)).0, self.level_sum),
                    _ => self.draw_level(&v.mesh, levels.pick_or(detail, true, &v.last_level), self.level_sum),
                }
            }
            kind::TREE | kind::TREE_LEVELS => {
                let Shape::Tree { look, levels } = v.shape() else { return true };
                self.tell_tree(look);
                match levels.as_ref() {
                    None => self.draw_all(&v.mesh, self.tree_sum),
                    Some(levels) => self.draw_level(&v.mesh, levels.pick_or(detail, false, &v.last_level), self.tree_sum),
                }
            }
            _ => return false,
        }
        true
    }
    /// The same for a model of whatever kind
    pub(super) unsafe fn any_model(&self, v: VisualPtr, detail: f32) -> bool {
        self.model(&*v, detail)
    }
    /// Whether it is another one than now
    #[inline(always)]
    unsafe fn set_shader(&self, kind: usize, to: Object) -> bool {
        binding::shader(self.b, &self.card, kind, to)
    }
}

// ---- Lists ---------------------------------------------------------------------------------------

/// `R_dsgraph::DSGraphItem`, whatever the key is
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Item {
    /// What its list is sorted by; a number only in those that are not queues
    pub(super) key: f32,
    /// How large it looks
    pub(super) size: f32,
    pub(super) object: *mut c_void,
    pub(super) visual: VisualPtr,
    pub(super) matrix: *const c_void,
    pub(super) element: *const c_void,
    /// Its own field of view, 0 for that of the scene
    pub(super) fov: f32,
    pub(super) tag: u32,
}
/// `R_dsgraph::RenderPacket`
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Packet {
    /// Made of the next four
    pub(super) key: u64,
    pub(super) key_low: u64,
    pub(super) item: Item,
    pub(super) state: *mut c_void,
    pub(super) geometry_shader: Object,
    pub(super) hull_shader: Object,
    pub(super) domain_shader: Object,
    pub(super) vertex_shader: *const Code,
    pub(super) pixel_shader: Object,
    pub(super) constants: *mut c_void,
    pub(super) textures: *mut c_void,
}
/// So many things ahead the memory is fetched: the models lie all over it.
const AHEAD: usize = 3;

/// `R_LOD::set_LOD`
fn detail_factor(detail: f32) -> f32 {
    clamp((detail * detail * detail * detail * detail * 8.0).ceil(), 1.0, 7.0)
}

/// Draws a list that is sorted by its keys. `is_static`: nothing in it moves. `mask`: what is written into the mask of objects, with a
/// pixel shader of its own
///
/// # Safety
/// Only for the thread that draws. The packets must be of this picture.
pub(super) unsafe fn queue(pen: &Pen, packets: &[Packet], is_static: bool, mask: Option<Walk>) {
    let (d, q) = (pen.drawing, pen.with);
    let (mut key, mut state, mut gs, mut hs, mut ds) = (0, null_mut(), null_mut(), null_mut(), null_mut());
    let (mut vs, mut ps, mut constants, mut textures) = (core::ptr::null(), null_mut(), null_mut(), null_mut());
    for (i, p) in packets.iter().enumerate() {
        if let Some(ahead) = packets.get(i + AHEAD) {
            let v = ahead.item.visual;
            _mm_prefetch::<_MM_HINT_T0>(v.cast());
            _mm_prefetch::<_MM_HINT_T0>(v.wrapping_add(64).cast());
            _mm_prefetch::<_MM_HINT_T0>(v.wrapping_add(128).cast());
            if !is_static {
                _mm_prefetch::<_MM_HINT_T0>(ahead.item.matrix.cast());
            }
        }
        let item = &p.item;
        let mut value = 0;
        if let Some(mask) = mask {
            value = mask.value(item.tag, || (q.object_id)(item.object));
            if value == 0 {
                continue;
            }
        }
        if p.key != key {
            key = p.key;
            if p.state != state {
                state = p.state;
                (q.states)(state);
            }
            if p.geometry_shader != gs {
                gs = p.geometry_shader;
                d.set_shader(GEOMETRY, gs);
            }
            if p.hull_shader != hs {
                hs = p.hull_shader;
                d.set_shader(HULL, hs);
            }
            if p.domain_shader != ds {
                ds = p.domain_shader;
                d.set_shader(DOMAIN, ds);
            }
        }
        // These whatever the key says, which can be the same by chance
        if p.vertex_shader != vs {
            vs = p.vertex_shader;
            (*d.b).signature = (*vs).signature.get().map_or(null_mut(), |s| s.blob);
            if d.set_shader(VERTEX, (*vs).object) {
                (*d.counts).vertex_shaders += 1;
            }
        }
        if mask.is_none() && p.pixel_shader != ps {
            ps = p.pixel_shader;
            if d.set_shader(PIXEL, ps) {
                (*d.counts).pixel_shaders += 1;
            }
        }
        if p.constants != constants {
            constants = p.constants;
            (q.constants)(constants);
        }
        if p.textures != textures {
            textures = p.textures;
            (q.textures)(textures);
        }
        if item.fov != 0.0 {
            (q.fov_begin)(item.fov, true);
        }
        if !is_static {
            (q.thing)(item);
        }
        let detail = pen.detail(item.size);
        d.tell_detail(detail);
        if mask.is_some() {
            (q.paint)(Paint::Seen, value, core::ptr::null());
        }
        let v = item.visual;
        if !d.any_model(v, detail) {
            (q.render)(v, detail);
        }
        if item.fov != 0.0 {
            (q.fov_end)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_detail() {
        assert_eq!([size_of::<Mesh>(), size_of::<Levels>(), size_of::<Level>(), size_of::<TreeConstants>()], [24, 32, 8, 72]);
        assert_eq!([size_of::<Item>(), size_of::<Packet>()], [48, 128]);
        assert_eq!([0.0, 0.7, 0.8, 1.0].map(detail_factor), [1.0, 2.0, 3.0, 7.0]);
    }
}

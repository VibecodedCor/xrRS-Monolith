//! The state of the graphics card as the renderer sets it: what is drawn to, shaders with their textures and numbers, geometry, where
//! things are seen from, how they are drawn, and drawing itself. X-Ray had this in `CBackend` (`R_Backend*`, `R_DStreams`,
//! `dx10R_Backend_Runtime.h`), in the constants beside it (`R_xforms`, `R_hemi`, `R_tree`, `R_LOD`, `R_bus_object`) and in
//! `dx10StateManager`.
//!
//! [`Renderer`] is for everything that draws, also from Rust. It tells the graphics card nothing itself: that is all in
//! [`gpu::dx11`](crate::gpu::dx11).
//!
//! Textures that are not loaded yet or that are films, and constants when a shader comes into use, call back into the engine, which
//! sets something here again. So nothing here keeps a reference to the state across such a call.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub(super) mod recorder;

use super::constant_table::{Name, Table};
use super::constants::{Constant, Constants, Transforms};
use super::drawing::{Drawing, DrawingNow, TreeConstants};
use super::engine::engine;
use super::geometry::Geometry;
use super::shader_code::Code;
use super::shaders::{Element, Pass, TextureList};
use super::model::Visual;
use super::skin_draw::Skins;
use super::textures;
use crate::gpu::dx11::binding::{self, Binding, Card, Draw, Layouts, TextureRecord};
use crate::gpu::dx11::bound::Bound;
use crate::gpu::dx11::buffers::{self, functions, Kind, Stream};
use crate::gpu::dx11::card_orders::Orders;
use crate::gpu::dx11::card_memory::{self, xr_rs_card_memory_add, xr_rs_card_memory_remove};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::drawing_states::{self as states, Now, ShaderStates};
use crate::gpu::dx11::objects::{Answer, Any, QueryDesc};
use crate::gpu::dx11::screen::Screen;
use crate::math::matrix::WideRows;
use crate::math::Matrix;
use crate::shader_bus_lanes::{Lane, ObjectValue, ObjectValues};
use core::arch::x86_64::*;
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::mem::{size_of, zeroed, MaybeUninit};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};

type Row = [f32; 4];
/// A `CTexture`
type Texture = *mut textures::Texture;
/// Objects of the engine: `SVS`, `SGeometry`
type Thing = *const u8;

/// `ShaderBus::max_object_lanes`
const LANES: usize = 16;

/// `R_hemi`: what the shaders in use are told about the light on a thing
#[repr(C)]
struct LightConstants {
    /// How bright it is from each side of the world: three sides each
    ahead: Constant,
    behind: Constant,
    material: Constant,
    /// For pictures of heat, and silencers that glow
    hot: Constant,
    glowing: Constant,
    /// Their base texture, and whether it was looked up since they changed
    base: Constant,
    base_known: bool,
}
/// `R_bus_object`: numbers of mods that each thing can have its own of. The constants of the shaders in use with their lanes
#[repr(C)]
struct ObjectLanes {
    constants: [Constant; LANES],
    lanes: [*const Lane; LANES],
    count: u32,
    /// They are those of the thing itself
    of_object: bool,
    /// The `IRenderable` that is drawn
    drawn: *mut c_void,
    /// It is drawn into the mask of mods. Particles stay as they were in the picture then.
    redraw: bool,
}
/// How the thing is lit that is drawn now
#[repr(C)]
struct Lit {
    light: Light,
    /// It says itself how hot it is, whatever its texture says.
    own_heat: bool,
}
/// `LightTrackSeen`, the begin of it
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Light {
    /// To the three sides ahead, then behind
    sides: [f32; 6],
    hemi: f32,
    sun: f32,
}
/// `_VertexStream` and `_IndexStream`: a buffer that is filled anew all the time
#[repr(C)]
struct Filled {
    now: Stream,
    /// Before the screen was made anew
    before: Object,
}
/// `R_statistics_element`
#[repr(C)]
struct Sum {
    vertices: u32,
    draws: u32,
}
/// `CBackend::_stats`
#[repr(C)]
struct Counts {
    triangles: u32,
    vertices: u32,
    draws: u32,
    vertex_shaders: u32,
    pixel_shaders: u32,
    transforms: u32,
    targets: u32,
    depths: u32,
    /// `R_statistics`: those who draw count here, for the picture and for the maps of shadows
    of_kinds: [[Sum; 12]; 2],
}
/// Places in there: buildings, trees, their pictures from far away, and things with bones, with those behind it by the way they move
const LEVEL_SUM: usize = 0;
const TREE_SUM: usize = 1;
const FAR_TREE_SUM: usize = 2;
const GRASS_SUM: usize = 3;
const THING_SUM: usize = 5;

impl Counts {
    /// Lines of `rs_stats`. Part 1: all that was drawn, 3: how often a place was set, 4: what kinds of things
    fn lines(&self, part: u32) -> Vec<String> {
        let each = |sum: u32| sum.checked_div(self.draws).unwrap_or(0) as i32;
        match part {
            1 => vec![
                format!("VERT:        {}/{}", self.vertices as i32, each(self.vertices)),
                format!("POLY:        {}/{}", self.triangles as i32, each(self.triangles)),
                format!("DIP/DP:      {}", self.draws as i32),
            ],
            3 => vec![format!("xforms:      {}", self.transforms as i32)],
            4 => ["Geometry                Scene     Shadow maps           Total".into(), "Verts/1024 and draw calls".into()]
            .into_iter()
            .chain([
                ("static:", 0),
                ("flora:", 1),
                ("  flora_lods:", 2),
                ("dynamic:", 5),
                ("  dynamic_sw:", 6),
                ("  dynamic_inst:", 7),
                ("  dynamic_1B:", 8),
                ("  dynamic_2B:", 9),
                ("  dynamic_3B:", 10),
                ("  dynamic_4B:", 11),
                ("details:", 3),
            ]
            .map(|(name, kind)| {
                let [scene, shadows] = [0, 1].map(|of| (self.of_kinds[of][kind].vertices, self.of_kinds[of][kind].draws));
                let show = |(vertices, draws): (u32, u32)| format!("{:8.1}/{draws:5}", vertices as f32 / 1024.0);
                format!("{name:15}{}  {}  {}", show(scene), show(shadows), show((scene.0.wrapping_add(shadows.0), scene.1.wrapping_add(shadows.1))))
            }))
            .collect(),
            _ => Vec::new(),
        }
    }
}

/// `CBackend`
#[repr(C)]
pub struct Backend {
    vertices: Filled,
    indices: Filled,
    /// Two triangles for every four vertices
    quads: Object,
    quads_before: Object,
    transforms: Transforms,
    light: LightConstants,
    lanes: ObjectLanes,
    tree: TreeConstants,
    /// `R_LOD`: how finely a thing is drawn
    detail: Constant,
    constants: Constants,
    binding: Binding,
    states: Now,
    /// Below which alpha a pixel is left out
    alpha: Constant,
    lit: Lit,
    /// `R_constant_table`
    table: *const Table,
    /// The list of textures that is bound
    list: *const c_void,
    counts: Counts,
    host: *const Host,
}
/// `XrRsBackendHost`: what the engine has and does for this
#[repr(C)]
pub struct Host {
    pub(crate) screen: *const Screen,
    pub(crate) samplers: *mut Bound,
    pub(crate) frame: *const u32,
    /// Not before the options are there
    pub(crate) textures: extern "C" fn() -> &'static textures::Host,
    /// Tells the constants of a table their values
    pub(crate) tell: unsafe extern "C-unwind" fn(*const Table),
    /// Nobody has this buffer of numbers any more.
    pub(crate) delete_buffer: unsafe extern "C-unwind" fn(*mut u8),
    /// Finds a constant by its name.
    pub(crate) find: unsafe extern "C-unwind" fn(*const Table, *const c_char) -> *const super::constant_table::Constant,
    /// The entry of the name `s_base` in the store of all names
    pub(crate) base_name: unsafe extern "C-unwind" fn() -> *const u8,
}

/// Where things are in a constant, in bytes
mod at {
    use crate::graphics::constant_table::Constant;
    use core::mem::offset_of;
    /// The entry of its name, the place of a picture, and who gives it its value
    pub const NAME: usize = offset_of!(Constant, name);
    pub const PICTURE: usize = offset_of!(Constant, sampler);
    pub const HANDLER: usize = offset_of!(Constant, handler);
}

/// Reads a member
#[inline(always)]
unsafe fn read<T>(thing: Thing, at: usize) -> T {
    thing.add(at).cast::<T>().read()
}
/// Those of a shader, or nothing
unsafe fn object_of(shader: *const Code) -> Object {
    shader.as_ref().map_or(null_mut(), |s| s.object)
}

/// Primitives of DirectX 9
pub const TRIANGLES: u32 = 4;
/// `D3DPT_TRIANGLEFAN`, which there is no more
const FAN: u32 = 6;

/// `CBackend::set_xform_...`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Transform {
    World,
    View,
    Project,
    /// Of the picture before
    WorldBefore,
    ViewBefore,
    ProjectBefore,
}
/// `XrRsBackendState`, with numbers of DirectX 9
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum State {
    /// Which sides of triangles are left out
    Cull,
    Fill,
    DepthTest,
    DepthFunc,
    DepthWrite,
    /// Which colours are written
    Colors,
    StencilRef,
    Samples,
    /// Shaders leave the rectangle on (1), off (0), or decide themselves (2).
    KeepRectangle,
}
/// Depth against a stencil: `CBackend::set_Stencil`, with numbers of DirectX 9
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stencil {
    pub enable: u32,
    pub compare: u32,
    pub reference: u32,
    pub mask: u32,
    pub write_mask: u32,
    pub fail: u32,
    pub pass: u32,
    pub depth_fail: u32,
}
impl Stencil {
    /// `D3DCMP_ALWAYS`, `D3DSTENCILOP_KEEP`
    pub const OFF: Stencil = Stencil { enable: 0, compare: 8, reference: 0, mask: 0, write_mask: 0, fail: 1, pass: 1, depth_fail: 1 };
}

/// `XrRsBoundStates::Pixel`
const PIXEL_SAMPLERS: usize = 1;

/// `D3D11_QUERY_OCCLUSION`
const OCCLUSION: u32 = 1;
/// `D3D11_ASYNC_GETDATA_DONOTFLUSH`
const DO_NOT_FLUSH: u32 = 1;

/// The state of the graphics card, for all who draw. Only for the thread that draws.
#[derive(Clone, Copy)]
pub struct Renderer(*mut Backend);

/// SAFETY of all: only the thread that draws may call them. What they are given must be living objects of the engine or of Direct3D,
/// or null where that means none.
#[allow(clippy::missing_safety_doc)]
impl Renderer {
    /// The one of the game, or on a thread that [records](recorder) its own
    #[inline]
    pub fn game() -> Self {
        let own = recorder::backend_now();
        Self(if own.is_null() { (&raw const xr_rs_backend).cast_mut().cast() } else { own })
    }
    unsafe fn host<'a>(self) -> &'a Host {
        &*(*self.0).host
    }
    /// Those that are filled anew all the time, and the indices of quads
    pub(super) unsafe fn own_buffers(self) -> (Object, Object) {
        ((*self.0).vertices.now.buffer, (*self.0).quads)
    }
    pub(super) unsafe fn orders(self) -> Orders {
        Orders::new(self.context())
    }
    pub(super) unsafe fn screen(self) -> *const Screen {
        self.host().screen
    }
    unsafe fn context(self) -> Object {
        (*self.host().screen).context.0
    }
    #[inline(always)]
    unsafe fn card(self) -> Card {
        let h = self.host();
        Card {
            device: (*h.screen).device,
            context: (*h.screen).context.0,
            states: &raw mut (*self.0).states,
            samplers: h.samplers,
        }
    }
    pub(super) fn binding(self) -> *mut Binding {
        // SAFETY: only an address
        unsafe { &raw mut (*self.0).binding }
    }

    // ---- what is drawn to ----

    pub unsafe fn target(self, which: u32, to: Object) {
        if (*self.0).binding.targets[which as usize] != to {
            (*self.0).counts.targets += 1;
            binding::target(self.binding(), self.context(), which, to);
        }
    }
    pub unsafe fn depth(self, to: Object) {
        if (*self.0).binding.depth != to {
            (*self.0).counts.depths += 1;
            binding::target(self.binding(), self.context(), 4, to);
        }
    }
    /// Draws to the window itself. `with_depth`: against its own depth
    pub unsafe fn window(self, with_depth: bool) {
        let screen = self.host().screen;
        self.target(0, (*screen).base_rt.0);
        if with_depth {
            self.depth((*screen).base_zb.0);
        }
    }
    /// All of what is drawn to
    pub unsafe fn clear(self, color: [f32; 4]) {
        let to = (*self.0).binding.targets[0];
        Orders::new(self.context()).clear_colours(to, color);
    }
    pub unsafe fn targets_now(self) -> ([Object; 4], Object) {
        ((*self.0).binding.targets, (*self.0).binding.depth)
    }

    // ---- shaders ----

    /// `kind`: one of `binding`
    pub unsafe fn shader(self, kind: usize, to: Object) {
        if binding::shader(self.binding(), &self.card(), kind, to) {
            let n = &mut (*self.0).counts;
            match kind {
                binding::PIXEL => n.pixel_shaders += 1,
                binding::VERTEX => n.vertex_shaders += 1,
                _ => {}
            }
        }
    }
    /// Vertices have to fit to its signature.
    pub unsafe fn vertex_shader(self, shader: *const Code) {
        let shader = &*shader;
        (*self.0).binding.signature = shader.signature.get().map_or(null_mut(), |s| s.blob);
        self.shader(binding::VERTEX, shader.object);
    }
    /// How what the shader draws is drawn
    pub unsafe fn states(self, to: &ShaderStates) {
        let now = &raw mut (*self.0).states;
        let alpha = (*now).alpha_ref();
        states::shader(&mut *now, to, &mut *self.host().samplers, self.context());
        if (*now).alpha_ref() != alpha {
            self.tell_alpha();
        }
    }
    unsafe fn tell_alpha(self) {
        if !(*self.0).alpha.is_null() {
            self.number((*self.0).alpha, (*self.0).states.alpha_ref() as f32 / 255.0);
        }
    }
    /// The shaders in use are told below which alpha a pixel is left out, and whenever that changes.
    pub(super) unsafe fn keep_alpha(self, constant: Constant) {
        (*self.0).alpha = constant;
        self.tell_alpha();
    }
    /// The buffers of numbers that the shaders in use have, and who gives those numbers their values
    pub unsafe fn constants(self, table: *const Table) {
        let b = self.0;
        if (*b).table == table {
            return;
        }
        (*b).table = table;
        self.forget_constants();
        if table.is_null() {
            return;
        }
        let card = self.card();
        {
            // What is needed of these right after this is fetched meanwhile.
            for c in (*table).constants().iter().map(|c| c.cast::<u8>()) {
                _mm_prefetch::<_MM_HINT_T0>(c.wrapping_add(at::HANDLER).cast());
            }
            let own = self.own_buffers_of(table);
            let all = own.as_deref().unwrap_or_else(|| (*table).buffers());
            binding::buffers(self.binding(), &raw mut (*b).constants.0, card.context, all, self.host().delete_buffer);
            (self.host().tell)(table);
        };
    }
    /// The shaders in use have none of these any more.
    unsafe fn forget_constants(self) {
        let b = &mut *self.0;
        b.transforms.forget();
        b.light = zeroed();
        (b.lanes.count, b.lanes.of_object) = (0, false);
        b.tree = zeroed();
        b.detail = null();
        b.alpha = null();
    }
    /// A `STextureList`
    pub unsafe fn textures(self, list: *const TextureList) {
        let (first, count) = (*list).stages();
        self.texture_records(list.cast(), first.cast(), count);
    }
    /// `list`: only to know it again
    pub(super) unsafe fn texture_records(self, list: *const c_void, first: *const TextureRecord, count: u32) {
        if (*self.0).list == list {
            return;
        }
        (*self.0).list = list;
        let h = self.host();
        binding::textures(self.binding(), binding::list(first, count), (h.textures)(), *h.frame);
    }
    /// A picture for a stage, without a word about the texture it is of
    pub unsafe fn view(self, stage: u32, to: Object) {
        binding::view(self.binding(), stage, to);
    }
    /// The texture that is bound to a stage, once it is loaded. Null also if there is no such stage.
    pub unsafe fn texture(self, stage: u32) -> Texture {
        let texture = binding::texture(&*self.binding(), stage);
        while !texture.is_null() && !(*texture).loaded() {
            std::thread::yield_now();
        }
        texture
    }
    /// Takes a texture away from wherever it is bound, as something will write to it.
    pub unsafe fn unbind(self, texture: Texture) {
        if !texture.is_null() {
            binding::unbind(self.binding(), &self.card(), texture);
        }
        // The next list is bound whether it is the same or not.
        (*self.0).list = null();
    }
    /// Compute shaders read nothing any more.
    pub unsafe fn no_compute_textures(self) {
        binding::unbind(self.binding(), &self.card(), null_mut());
        (*self.0).list = null();
    }
    /// All that a pass has
    pub unsafe fn pass(self, p: &Pass) {
        self.states(&*p.states());
        self.shader(binding::PIXEL, object_of(p.shader(binding::PIXEL)));
        self.vertex_shader(p.shader(binding::VERTEX));
        for kind in [binding::GEOMETRY, binding::HULL, binding::DOMAIN, binding::COMPUTE] {
            self.shader(kind, object_of(p.shader(kind)));
        }
        self.constants(p.constants());
        self.textures(p.textures());
    }
    /// Nothing changes if it has no such pass.
    pub unsafe fn element(self, element: &Element, pass: u32) {
        if let Some(p) = element.pass(pass).as_ref() {
            self.pass(p);
        }
    }
    /// The part of an element for a compute shader
    pub unsafe fn compute_pass(self, p: &Pass) {
        self.states(&*p.states());
        self.constants(p.constants());
        self.textures(p.textures());
        self.shader(binding::COMPUTE, object_of(p.shader(binding::COMPUTE)));
    }

    // ---- numbers for shaders ----

    /// The constant of the shaders in use with this name, or null. For those that are asked for often, keep it until the shader changes.
    pub unsafe fn named(self, name: &CStr) -> Constant {
        let table = (*self.0).table;
        if table.is_null() { null() } else { (self.host().find)(table, name.as_ptr()).cast() }
    }
    /// The same for those that are asked for in every draw. `name`: one of [`QuickName`]
    pub(super) unsafe fn quick(self, name: &QuickName) -> Constant {
        find_entry((*self.0).table, name.entry())
    }
    pub unsafe fn number(self, constant: Constant, number: f32) {
        (*self.0).constants.set_number(constant, number);
    }
    /// Also for constants that are whole numbers
    pub(super) unsafe fn bits(self, constant: Constant, bits: u32) {
        self.number(constant, f32::from_bits(bits));
    }
    /// As many of the four as the constant has
    pub unsafe fn row(self, constant: Constant, row: &Row) {
        (*self.0).constants.set_row(constant, *row);
    }
    /// Of an array
    pub unsafe fn row_at(self, constant: Constant, at: u32, row: &Row) {
        (*self.0).constants.set_row_at(constant, at, *row);
    }
    pub unsafe fn matrix(self, constant: Constant, m: &Matrix) {
        (*self.0).constants.set(constant, &WideRows::of(m));
    }
    /// Where to write `bytes` until the next draw, or null if the shaders have it not. `kind`: one of `binding`
    pub unsafe fn memory(self, constant: Constant, kind: usize, bytes: u32) -> *mut u8 {
        (*self.0).constants.memory(constant, kind, bytes)
    }
    /// From where to where things are seen. The shaders are told, also those that come later.
    pub unsafe fn transform(self, which: Transform, m: &Matrix) {
        // It may be one of those in here.
        let m = WideRows::of(m);
        let b = self.0;
        if matches!(which, Transform::World | Transform::View | Transform::Project) {
            (*b).counts.transforms += 1;
        }
        (*b).transforms.change(which, &m, &(*b).constants);
    }

    /// See [`transform`](Self::transform)
    pub(super) unsafe fn transform_now(self, which: Transform) -> Matrix {
        *(*self.0).transforms.now(which)
    }
    /// From the thing to the picture
    pub(super) unsafe fn full_transform(self) -> Matrix {
        *(*self.0).transforms.full()
    }

    // ---- models and lists of them ----

    pub(super) unsafe fn drawing(self, now: &DrawingNow) -> Drawing {
        let b = self.0;
        let sums = &raw mut (*b).counts.of_kinds[now.shadows as usize];
        Drawing {
            card: self.card(),
            b: self.binding(),
            constants: &raw const (*b).constants,
            detail: &raw const (*b).detail,
            tree: &raw const (*b).tree,
            view: (*b).transforms.now(Transform::View),
            counts: (&raw mut (*b).counts).cast(),
            level_sum: (&raw mut (*sums)[LEVEL_SUM]).cast(),
            tree_sum: (&raw mut (*sums)[TREE_SUM]).cast(),
            now: *now,
            can_tessellate: (*self.screen()).can_tessellate(),
        }
    }
    pub(super) unsafe fn skins(self, motion: bool, in_picture: bool, shadows: bool, v: &Visual) -> Skins {
        static FULL_BEFORE: QuickName = QuickName::new(c"m_wvp_prev");
        static BONES: QuickName = QuickName::new(c"sbones_array");
        static BONES_BEFORE: QuickName = QuickName::new(c"sbones_array_prev");
        let b = self.0;
        let by_bones = v.skinning > 0;
        if v.skinning == 0 {
            (*b).counts.transforms += 1; // by one bone alone
        }
        let sums = &raw mut (*b).counts.of_kinds[shadows as usize];
        Skins {
            transforms: &raw mut (*b).transforms,
            stream: self.stream(1),
            sums: (&raw mut (*sums)[THING_SUM]).cast(),
            full_before: if motion { self.quick(&FULL_BEFORE) } else { null() },
            bones: if by_bones { self.quick(&BONES) } else { null() },
            bones_before: if by_bones && motion && in_picture { self.quick(&BONES_BEFORE) } else { null() },
            motion: motion as u32,
        }
    }
    /// What all trees share is told now: where that is wanted, and that it is there for this frame
    pub(super) unsafe fn trees_share(self, frame: u32) -> [Constant; 3] {
        (*self.0).tree.shares(frame)
    }
    pub(super) unsafe fn count_far_trees(self, vertices: u32, shadows: bool) {
        self.count(FAR_TREE_SUM, vertices, shadows);
    }
    pub(super) unsafe fn count_grass(self, vertices: u32, shadows: bool) {
        self.count(GRASS_SUM, vertices, shadows);
    }
    unsafe fn count(self, kind: usize, vertices: u32, shadows: bool) {
        let sum = &mut (*self.0).counts.of_kinds[shadows as usize][kind];
        sum.vertices += vertices;
        sum.draws += 1;
    }
    /// Bytes of the buffer of vertices that is filled anew all the time
    pub(super) unsafe fn stream_size(self) -> u32 {
        (*self.0).vertices.now.size
    }
    /// The thing that is drawn, and whether it is drawn into the mask of mods
    pub(super) unsafe fn thing_now(self) -> (*mut c_void, bool) {
        ((*self.0).lanes.drawn, (*self.0).lanes.redraw)
    }
    pub(super) unsafe fn draws_mask(self, on: bool) {
        (*self.0).lanes.redraw = on;
    }
    /// The next sampler of a pixel shader is bound whatever is known.
    pub(super) unsafe fn forget_pixel_samplers(self) {
        (*self.host().samplers).forget(1 << PIXEL_SAMPLERS);
    }

    // ---- what is told about each thing ----

    /// The shaders in use have a constant for a lane of the shader bus that each thing can have its own value of.
    pub(super) unsafe fn lane(self, constant: Constant, lane: &Lane) {
        self.row(constant, &lane.bound_row());
        let l = &mut (*self.0).lanes;
        if l.count < LANES as u32 {
            (l.constants[l.count as usize], l.lanes[l.count as usize]) = (constant, lane);
            l.count += 1;
        }
    }
    /// A thing is drawn now.
    pub(super) unsafe fn object(self, o: &Drawn) {
        let l = &raw mut (*self.0).lanes;
        (*l).drawn = o.object;
        if (*l).count != 0 {
            let own = o.values.as_ref().map_or(&[][..], |v| v.all());
            for i in 0..(*l).count as usize {
                self.row((*l).constants[i], &own_value(&*(*l).lanes[i], own));
            }
            (*l).of_object = true;
        }
        let Some(light) = o.light.as_ref() else { return };
        (*self.0).lit = Lit { light: Light { sides: light.sides, hemi: 0.75 * light.hemi, sun: 0.75 * light.sun }, own_heat: o.own_heat };
        let c = &(*self.0).light;
        self.row(c.hot, &[o.heat, o.transparency, 0.0, 0.0]);
        self.row(c.glowing, &o.glow);
    }
    /// What the textures are made of, and how the last thing is lit
    pub(super) unsafe fn material(self) {
        let l = &raw mut (*self.0).lanes;
        // Right after a thing they are still its own.
        if !core::mem::take(&mut (*l).of_object) {
            for i in 0..(*l).count as usize {
                self.row((*l).constants[i], &(*(*l).lanes[i]).bound_row());
            }
        }
        // Only for the draw right after the thing
        let own_heat = core::mem::take(&mut (*self.0).lit.own_heat);
        let c = &raw mut (*self.0).light;
        if !(*c).base_known {
            (*c).base_known = true;
            (*c).base = find_entry((*self.0).table, (self.host().base_name)());
        }
        if (*c).base.is_null() {
            return;
        }
        let texture = self.texture(read::<u16>((*c).base, at::PICTURE).into());
        let (hot, glowing, of) = texture.as_ref().map_or((false, false, 0.0), |t| (t.hot, t.glowing, t.material));
        if !own_heat && !hot {
            self.row((*c).hot, &[0.0; 4]);
        }
        if !glowing {
            self.row((*c).glowing, &[0.0; 4]);
        }
        let Light { sides: [a, b, d, e, g, h], hemi, sun } = (*self.0).lit.light;
        self.row((*c).material, &[hemi, sun, 0.0, if of < 5.0 { (of + 0.5) / 4.0 } else { of }]);
        self.row((*c).ahead, &[a, b, d, 0.0]);
        self.row((*c).behind, &[e, g, h, 0.0]);
    }

    // ---- how it is drawn ----

    pub unsafe fn state(self, what: State, to: u32) {
        let now = &mut (*self.0).states;
        match what {
            State::Cull => states::cull_mode(now, to),
            State::Fill => states::fill_mode(now, to),
            State::DepthTest => states::depth(now, to),
            State::DepthFunc => states::depth_func(now, to),
            State::DepthWrite => states::depth_write(now, to),
            State::Colors => states::colors(now, to),
            State::StencilRef => states::stencil_ref(now, to),
            State::Samples => states::sample_mask(now, to),
            State::KeepRectangle => states::keep_scissor(now, to < 2, (to == 1) as u32),
        }
    }
    pub unsafe fn stencil(self, s: &Stencil) {
        states::stencil(&mut (*self.0).states, s.enable, s.compare, s.reference, s.mask, s.write_mask, s.fail, s.pass, s.depth_fail);
    }
    /// Blending without a shader
    pub unsafe fn blending(self, to: *const states::Blending, factor: f32) {
        let now = &mut (*self.0).states;
        if !to.is_null() {
            states::blend(now, to);
        }
        states::blend_factor(now, factor);
    }
    /// Only what is in this rectangle of the picture is drawn: left, top, right, bottom.
    pub unsafe fn rectangle(self, to: Option<&[i32; 4]>) {
        states::scissor(&mut (*self.0).states, to.is_some() as u32);
        self.card().rectangle(to);
    }

    // ---- geometry ----

    pub unsafe fn vertices(self, buffer: Object, stride: u32) {
        binding::vertices(self.binding(), &self.card(), buffer, stride);
    }
    pub unsafe fn indices(self, buffer: Object) {
        binding::indices(self.binding(), &self.card(), buffer);
    }
    pub unsafe fn geometry(self, geometry: *const Geometry) {
        let g = &*geometry;
        (*self.0).binding.layouts = g.declaration.get().map_or(null_mut(), |d| d.layouts);
        let card = self.card();
        binding::vertices(self.binding(), &card, g.vertices, g.stride);
        binding::indices(self.binding(), &card, g.indices);
    }
    /// The buffer that is filled anew all the time, with these vertices. `quads`: every four of them are two triangles, otherwise the
    /// indices are those that are filled anew too.
    pub(super) unsafe fn frame_vertices(self, layouts: *mut Layouts, stride: u32, quads: bool) {
        let b = self.0;
        (*b).binding.layouts = layouts;
        self.vertices((*b).vertices.now.buffer, stride);
        self.indices(if quads { (*b).quads } else { (*b).indices.now.buffer });
    }
    /// A mesh with buffers of its own
    pub(super) unsafe fn mesh(self, layouts: *mut Layouts, vertices: Object, stride: u32, indices: Object) {
        (*self.0).binding.layouts = layouts;
        self.vertices(vertices, stride);
        self.indices(indices);
    }
    fn stream(self, stride: u32) -> *mut Stream {
        // SAFETY: only an address
        unsafe { if stride == 0 { &raw mut (*self.0).indices.now } else { &raw mut (*self.0).vertices.now } }
    }
    /// Room for so many vertices of `stride` bytes, or indices if that is 0, in the buffer that is filled anew all the time. Null if
    /// Direct3D refuses. `first`: the number of the first one there. The memory must only be written, and be given back with [`filled`](Self::filled).
    pub unsafe fn fill(self, count: u32, stride: u32, first: &mut u32) -> *mut u8 {
        buffers::lock(&mut *self.stream(stride), self.context(), count, stride, first)
    }
    pub unsafe fn filled(self, count: u32, stride: u32) {
        buffers::unlock(&mut *self.stream(stride), self.context(), count, stride);
    }
    /// Copies vertices there. Gives the number of the first.
    pub unsafe fn fill_with<T>(self, vertices: &[T]) -> u32 {
        let (mut first, count, stride) = (0, vertices.len() as u32, size_of::<T>() as u32);
        let to = self.fill(count, stride, &mut first);
        if !to.is_null() {
            core::ptr::copy_nonoverlapping(vertices.as_ptr().cast(), to, size_of_val(vertices));
            self.filled(count, stride);
        }
        first
    }
    /// The next ones go to the begin of both.
    pub unsafe fn start_anew(self) {
        for s in [self.stream(0), self.stream(1)] {
            (*s).position = (*s).size;
        }
    }

    // ---- drawing ----

    /// `vertex_count`: only to count them
    pub unsafe fn draw(self, vertex_count: u32, what: &Draw) -> Answer {
        if what.primitive == FAN {
            return 0;
        }
        let n = &mut (*self.0).counts;
        n.draws = n.draws.wrapping_add(1);
        n.vertices = n.vertices.wrapping_add(vertex_count);
        n.triangles = n.triangles.wrapping_add(what.primitives);
        binding::draw(self.binding(), &self.card(), what)
    }
    /// Of the geometry that is set
    pub unsafe fn triangles(self, first_vertex: u32, vertex_count: u32, first_index: u32, triangles: u32) {
        let what = Draw { how: binding::INDEXED, primitive: TRIANGLES, primitives: triangles, start: first_index, base: first_vertex as i32, instances: 0, first_instance: 0 };
        self.draw(vertex_count, &what);
    }
    pub unsafe fn compute(self, x: u32, y: u32, z: u32) -> Answer {
        self.compute_from(x, y, z, null_mut())
    }
    /// With a buffer in as many groups as it says at the offset `x`
    pub(super) unsafe fn compute_from(self, x: u32, y: u32, z: u32, buffer: Object) -> Answer {
        (*self.0).counts.draws += 1;
        binding::compute(self.binding(), &self.card(), x, y, z, buffer)
    }

    // ---- questions: how much of what is drawn can be seen ----

    /// Null if Direct3D has none, or in a test without it
    pub unsafe fn make_question(self) -> Object {
        let mut question = null_mut();
        if !(*self.0).host.is_null() {
            let device = (*self.host().screen).device;
            device.CreateQuery(&QueryDesc { kind: OCCLUSION, misc: 0 }, &mut question);
        }
        question
    }
    pub unsafe fn release_question(question: Object) {
        if !question.is_null() {
            Any(question).Release();
        }
    }
    /// About all that is drawn until [`Renderer::end_question`]
    pub unsafe fn begin_question(self, question: Object) {
        (functions(self.context()).Begin)(self.context(), question);
    }
    pub unsafe fn end_question(self, question: Object) {
        (functions(self.context()).End)(self.context(), question);
    }
    /// How many samples were seen. `Ok(None)`: not known yet. It does not hurry the card.
    pub unsafe fn answer(self, question: Object) -> Result<Option<u64>, Answer> {
        let mut pixels = 0u64;
        match (functions(self.context()).GetData)(self.context(), question, (&raw mut pixels).cast(), 8, DO_NOT_FLUSH) {
            0 => Ok(Some(pixels)),
            1 => Ok(None),
            error => Err(error),
        }
    }

    // ---- for who tells the shaders their numbers ----

    /// Where the constants are, the matrices, and what trees, things and their finest detail are told with
    pub(super) fn told(self) -> (*const Constants, *mut Transforms, *mut [Constant; 8], *mut [Constant; 5], *mut Constant) {
        // SAFETY: only addresses
        unsafe {
            let b = self.0;
            (&raw const (*b).constants, &raw mut (*b).transforms, (&raw mut (*b).tree).cast(), (&raw mut (*b).light).cast(), &raw mut (*b).detail)
        }
    }

    // ---- frames, and the device ----

    /// Before anything is drawn
    pub(super) unsafe fn begins(self, host: &'static Host) {
        (*self.0).host = host;
    }
    /// Draws, triangles and vertices of this frame
    pub(crate) unsafe fn drawn(self) -> [u32; 3] {
        let c = &(*self.0).counts;
        [c.draws, c.triangles, c.vertices]
    }

    /// In this frame
    pub(crate) unsafe fn triangles_drawn(self) -> u32 {
        (*self.0).counts.triangles
    }

    /// Nothing is bound, as after `ClearState`.
    pub unsafe fn forget(self, msaa: bool) {
        let b = self.0;
        self.binding().write_bytes(0, 1);
        (*b).table = null();
        (*b).list = null();
        // The buffers go, so nothing may write to them.
        self.forget_constants();
        binding::forget_buffers(&raw mut (*b).constants.0, self.host().delete_buffer);
        states::reset(&raw mut (*b).states, msaa);
        (*self.host().samplers).forget(!0);
    }
    /// All states are released.
    pub(super) unsafe fn device_goes(self, msaa: bool) {
        (*self.0).alpha = null();
        states::reset(&raw mut (*self.0).states, msaa);
        (*self.host().samplers).forget(!0);
        states::xr_rs_states_clear();
    }
    /// After [`forget`](Self::forget)
    pub(super) unsafe fn begin(self) {
        let screen = &*self.host().screen;
        self.target(0, screen.base_rt.0);
        self.depth(screen.base_zb.0);
        (*self.0).counts = zeroed();
        self.start_anew();
        self.stencil(&Stencil::OFF);
    }
    /// The buffers that are filled anew all the time, of these sizes in bytes, and the indices of quads
    pub(super) unsafe fn make_buffers(self, vertices: u32, indices: u32) -> Answer {
        let b = self.0;
        let device = (*self.host().screen).device;
        for (to, kind, size) in [(&raw mut (*b).vertices.now, Kind::FrameVertices, vertices), (&raw mut (*b).indices.now, Kind::FrameIndices, indices)] {
            to.write(Stream { buffer: null_mut(), size, position: 0, discards: 0 });
            let answer = buffers::xr_rs_buffers_make(device, kind, size, null(), &mut (*to).buffer);
            if answer < 0 {
                return answer;
            }
        }
        let answer = buffers::make_quads(device, &mut (*b).quads);
        if answer >= 0 {
            for (kind, buffer) in self.buffers() {
                xr_rs_card_memory_add(kind, *buffer);
            }
        }
        answer
    }
    fn buffers(self) -> [(card_memory::Kind, *mut Object); 3] {
        // SAFETY: only addresses
        unsafe {
            [
                (card_memory::Kind::Vertices, &raw mut (*self.0).vertices.now.buffer),
                (card_memory::Kind::Indices, &raw mut (*self.0).indices.now.buffer),
                (card_memory::Kind::Indices, &raw mut (*self.0).quads),
            ]
        }
    }
    /// Their addresses are kept for [`buffer_now`](Self::buffer_now).
    pub(super) unsafe fn free_buffers(self) {
        recorder::forget_all();
        let b = &mut *self.0;
        (b.vertices.before, b.indices.before, b.quads_before) = (b.vertices.now.buffer, b.indices.now.buffer, b.quads);
        for (kind, buffer) in self.buffers() {
            let object = core::mem::replace(&mut *buffer, null_mut());
            if !object.is_null() {
                xr_rs_card_memory_remove(kind, object);
                Any(object).Release();
            }
        }
        (b.vertices.now.size, b.indices.now.size) = (0, 0);
    }
    /// What a buffer from before is now
    pub(super) unsafe fn buffer_now(self, before: Object) -> Object {
        let b = &*self.0;
        match before {
            o if o.is_null() => o,
            o if o == b.vertices.before => b.vertices.now.buffer,
            o if o == b.indices.before => b.indices.now.buffer,
            o if o == b.quads_before => b.quads,
            o => o,
        }
    }
}

/// `R_constant_table::get(shared_str&)`: the constants are sorted by the entries of their names.
unsafe fn find_entry(table: *const Table, name: *const u8) -> Constant {
    if table.is_null() {
        return null();
    }
    let all = (*table).constants();
    let entry = |c: *const super::constant_table::Constant| read::<*const u8>(c.cast(), at::NAME);
    match all.get(all.partition_point(|&c| entry(c) < name)) {
        Some(&c) if entry(c) == name => c.cast(),
        _ => null(),
    }
}
/// `ShaderBus::object_bound`: what a draw of a thing with these values gets on a lane
fn own_value(lane: &Lane, own: &[ObjectValue]) -> Row {
    let own = if lane.bound_forced { &[] } else { own };
    own.iter().find_map(|v| v.on(lane)).unwrap_or_else(|| lane.bound_row())
}

/// The name of a constant that is asked for in every draw
pub(super) struct QuickName {
    text: &'static CStr,
    entry: AtomicPtr<u8>,
}
impl QuickName {
    pub const fn new(text: &'static CStr) -> Self {
        Self { text, entry: AtomicPtr::new(null_mut()) }
    }
    /// In the store of all names. It stays there.
    fn entry(&self) -> *const u8 {
        let entry = self.entry.load(Relaxed);
        if !entry.is_null() {
            return entry;
        }
        let mut name = MaybeUninit::<Name>::uninit();
        // SAFETY: a text, and room for the name, which is counted from then on
        let entry = unsafe {
            (engine().name)(self.text.as_ptr(), name.as_mut_ptr());
            name.assume_init_ref().entry
        };
        self.entry.store(entry.cast_mut(), Relaxed);
        entry
    }
}

/// `XrRsDrawn`: a thing that is drawn now
#[repr(C)]
pub struct Drawn {
    /// `IRenderable`, or null for none
    pub(super) object: *mut c_void,
    /// Its own values for lanes of the shader bus, or null
    pub(super) values: *const ObjectValues,
    /// How it is lit, or null: then what follows does not count either
    pub(super) light: *const Light,
    /// For pictures of heat, and silencers that glow
    pub(super) heat: f32,
    pub(super) transparency: f32,
    pub(super) glow: Row,
    pub(super) own_heat: bool,
}

/// The one of the game, `RCache` of C++
#[repr(transparent)]
pub struct Shared(UnsafeCell<Backend>);
// SAFETY: only the thread that draws uses it.
unsafe impl Sync for Shared {}
// SAFETY: of everything in it, all zeros is a value.
#[allow(non_upper_case_globals)]
#[no_mangle]
pub static xr_rs_backend: Shared = Shared(UnsafeCell::new(Backend { transforms: Transforms::NONE, ..unsafe { zeroed() } }));

// ---- C interface, only for rigs: xr_rs_binding.h of oracle/common/last_layers.sh ----
//
// SAFETY of all: as for `Renderer`. C++ calls them through `CBackend`.

/// Functions that only hand on what they are given
macro_rules! hand_on {
    ($($name:ident = $of:ident($($arg:ident: $type:ty),*) $(-> $result:ty)?;)*) => {$(
        #[allow(clippy::missing_safety_doc)]
        #[no_mangle]
        pub unsafe extern "C-unwind" fn $name(b: *mut Backend, $($arg: $type),*) $(-> $result)? {
            Renderer(b).$of($($arg),*)
        }
    )*};
}
hand_on! {
    xr_rs_backend_target = target(which: u32, to: Object);
    xr_rs_backend_depth = depth(to: Object);
    xr_rs_backend_shader = shader(kind: usize, to: Object);
    xr_rs_backend_vertex_shader = vertex_shader(shader: *const Code);
    xr_rs_backend_states = states(to: &ShaderStates);
    xr_rs_backend_constants = constants(table: *const Table);
    xr_rs_backend_textures = texture_records(list: *const c_void, first: *const TextureRecord, count: u32);
    xr_rs_backend_view = view(stage: u32, to: Object);
    xr_rs_backend_texture = texture(stage: u32) -> Texture;
    xr_rs_backend_unbind = unbind(texture: Texture);
    xr_rs_backend_no_compute_textures = no_compute_textures();
    xr_rs_backend_element = element(element: &Element, pass: u32);
    xr_rs_backend_compute_pass = compute_pass(pass: &Pass);
    xr_rs_backend_number = bits(constant: Constant, bits: u32);
    xr_rs_backend_row = row(constant: Constant, row: &Row);
    xr_rs_backend_row_at = row_at(constant: Constant, at: u32, row: &Row);
    xr_rs_backend_matrix = matrix(constant: Constant, m: &Matrix);
    xr_rs_backend_memory = memory(constant: Constant, kind: usize, bytes: u32) -> *mut u8;
    xr_rs_backend_transform = transform(which: Transform, m: &Matrix);
    xr_rs_backend_lane = lane(constant: Constant, lane: &Lane);
    xr_rs_backend_object = object(o: &Drawn);
    xr_rs_backend_material = material();
    xr_rs_backend_alpha = keep_alpha(constant: Constant);
    xr_rs_backend_state = state(what: State, to: u32);
    xr_rs_backend_stencil = stencil(s: &Stencil);
    xr_rs_backend_blending = blending(to: *const states::Blending, factor: f32);
    xr_rs_backend_rectangle = rectangle(to: Option<&[i32; 4]>);
    xr_rs_backend_vertices = vertices(buffer: Object, stride: u32);
    xr_rs_backend_indices = indices(buffer: Object);
    xr_rs_backend_geometry = geometry(geometry: *const Geometry);
    xr_rs_backend_fill = fill(count: u32, stride: u32, first: &mut u32) -> *mut u8;
    xr_rs_backend_filled = filled(count: u32, stride: u32);
    xr_rs_backend_start_anew = start_anew();
    xr_rs_backend_draw = draw(vertex_count: u32, what: &Draw) -> Answer;
    xr_rs_backend_compute = compute_from(x: u32, y: u32, z: u32, buffer: Object) -> Answer;
    xr_rs_backend_forget = forget(msaa: bool);
    xr_rs_backend_begin = begin();
    xr_rs_backend_device_goes = device_goes(msaa: bool);
    xr_rs_backend_make_buffers = make_buffers(vertices: u32, indices: u32) -> Answer;
    xr_rs_backend_free_buffers = free_buffers();
    xr_rs_backend_buffer_now = buffer_now(before: Object) -> Object;
}

/// What was drawn in this picture, for `rs_stats`. See [`Counts::lines`]
/// # Safety
/// Only the thread that draws. `line` can be called with `to`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_drawn_stats(part: u32, to: *mut c_void, line: unsafe extern "C-unwind" fn(*mut c_void, *const c_char)) {
    let lines = (*Renderer::game().0).counts.lines(part);
    for text in lines {
        line(to, std::ffi::CString::new(text).unwrap_or_default().as_ptr());
    }
    if part == 4 {
        super::scene::stats::xr_rs_scene_stats(to, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    #[test]
    fn lines_of_statistics() {
        let mut c: Counts = unsafe { core::mem::zeroed() };
        assert_eq!(c.lines(1)[0], "VERT:        0/0");
        (c.vertices, c.draws, c.of_kinds[0][7], c.of_kinds[1][7]) = (7, 2, Sum { vertices: 1536, draws: 3 }, Sum { vertices: 512, draws: 1 });
        assert_eq!(c.lines(1)[0], "VERT:        7/3");
        assert_eq!(c.lines(4)[7], "  dynamic_inst:     1.5/    3       0.5/    1       2.0/    4");
        assert_eq!((c.lines(2).len(), c.lines(4).len()), (0, 13));
    }

    #[test]
    fn places() {
        assert_eq!([size_of::<Filled>(), size_of::<Transforms>(), size_of::<LightConstants>(), size_of::<ObjectLanes>()], [32, 944, 56, 280]);
        assert_eq!([size_of::<Constants>(), size_of::<Lit>(), size_of::<Counts>(), size_of::<Drawn>()], [672, 36, 224, 56]);
        assert_eq!([size_of::<Host>(), size_of::<Backend>(), offset_of!(Backend, host)], [64, 8848, 8840]);
    }
}

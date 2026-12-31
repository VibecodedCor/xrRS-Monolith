//! Reading models: that of a file, and those of the level.

use super::*;
use crate::core_code::stream::{Chunk, Reader};
use crate::gpu::dx11::buffers::{describe, Kind};
use crate::gpu::dx11::card_memory::xr_rs_card_memory_add;
use crate::gpu::dx11::objects::Contents;
use crate::graphics::model_file::{self, find, numbered, open, u32s, Container};
use crate::graphics::model_verts::SIZES;
use crate::graphics::{model_pool, skin};
use crate::graphics::skeleton::Skeleton;
use std::sync::{Mutex, PoisonError};

// `OGF_Chuncks`
const HEADER: u32 = 1;
const TEXTURE: u32 = 2;
const CHILDREN: u32 = 9;
const LINKS: u32 = 10;
/// `xrOGF_FormatVersion`
const VERSION: u8 = 4;
const HEADER_SIZE: i32 = 44;
/// The highest number of a bone that the graphics card takes: what 256 numbers of a vertex shader have room for, besides
/// 25 others
const MOST_BONES: u32 = 77;
/// `D3DFVF_XYZ | D3DFVF_NORMAL | D3DFVF_TEX1`: the vertices that [`super::super::skin_draw`] writes
const MOVED: u32 = 0x112;

const fn part(offset: u16, kind: u8, usage: u8, usage_index: u8) -> Element9 {
    Element9::new(offset, kind, usage, usage_index)
}
// `D3DDECLTYPE_` and `D3DDECLUSAGE_`
const FLOAT2: u8 = 1;
const FLOAT3: u8 = 2;
const FLOAT4: u8 = 3;
const COLOR: u8 = 4;
const AT: u8 = 0;
const NORMAL: u8 = 3;
const UV: u8 = 5;
const TANGENT: u8 = 6;
const BINORMAL: u8 = 7;
const TINT: u8 = 10;
/// What `model_verts::pack` writes: where, normal, tangent and binormal, each with another number, and the place on the
/// texture, for two or three bones with numbers of bones behind it
const fn packed(uv: u8, last: Element9) -> [Element9; 7] {
    [part(0, FLOAT4, AT, 0), part(16, COLOR, NORMAL, 0), part(20, COLOR, TANGENT, 0), part(24, COLOR, BINORMAL, 0), part(28, uv, UV, 0), last, Element9::END]
}
static PACKED: [[Element9; 7]; 4] =
    [packed(FLOAT2, Element9::END), packed(FLOAT4, Element9::END), packed(FLOAT4, Element9::END), packed(FLOAT2, part(36, COLOR, UV, 1))];
/// Pictures of things far away, each vertex between those of two sides
static FAR_VERTICES: [Element9; 10] = [
    part(0, FLOAT3, AT, 0),
    part(12, FLOAT3, AT, 1),
    part(24, FLOAT3, NORMAL, 0),
    part(36, FLOAT3, NORMAL, 1),
    part(48, COLOR, TINT, 0),
    part(52, FLOAT2, UV, 0),
    part(60, FLOAT2, UV, 1),
    part(68, COLOR, UV, 2),
    part(72, COLOR, UV, 3),
    Element9::END,
];

/// The models of the level, by their numbers
static LEVEL: Mutex<Vec<Address>> = Mutex::new(Vec::new());
type Address = usize;

pub(super) fn of_level(number: u32) -> *mut Visual {
    let all = LEVEL.lock().unwrap_or_else(PoisonError::into_inner);
    let found = all.get(number as usize).copied();
    found.unwrap_or_else(|| panic!("The level has no part {number}, only {}", all.len())) as *mut Visual
}
/// `CRender::LoadVisuals`
///
/// # Safety
/// The geometry and the shaders of the level are there, and nobody draws.
pub(in crate::graphics) unsafe fn load_level(data: &[u8]) {
    let data = Reader::new(data).expect("a level larger than 2 GB");
    for one in numbered(&data) {
        let v = load(None, &one.reader());
        LEVEL.lock().unwrap_or_else(PoisonError::into_inner).push(v as Address);
    }
}
/// # Safety
/// Nobody draws them any more.
pub(in crate::graphics) unsafe fn unload_level() {
    let all = std::mem::take(&mut *LEVEL.lock().unwrap_or_else(PoisonError::into_inner));
    for v in all {
        remove(v as *mut Visual);
    }
}
/// Another part for one of them, which goes with the level
pub(in crate::graphics) unsafe fn add_to_level(root: *mut Visual, part: *mut Visual) {
    (*root).add_part(part);
    LEVEL.lock().unwrap_or_else(PoisonError::into_inner).push(part as Address);
}

/// Of a file
struct File<'a> {
    name: Option<&'a CStr>,
    data: &'a Reader<'a>,
}
impl File<'_> {
    /// What is there, or the end of the game
    fn need<T>(&self, what: Option<T>) -> T {
        what.unwrap_or_else(|| match self.name {
            Some(name) => panic!("This model file is damaged: {}", name.to_string_lossy()),
            None => panic!("The file of the level is damaged: a part of it makes no sense"),
        })
    }
}

/// Reads one, from the file of a model, of the level or of a model that it is a part of.
///
/// # Safety
/// Graphics are there.
pub(in crate::graphics) unsafe fn load(name: Option<&CStr>, data: &Reader) -> *mut Visual {
    let file = File { name, data };
    let mut header = file.need(find(data, HEADER));
    let header = file.need(header.r(HEADER_SIZE).ok());
    let bounds: [f32; 10] = core::array::from_fn(|i| f32::from_le_bytes(core::array::from_fn(|b| header[4 + i * 4 + b])));
    let [ax, ay, az, bx, by, bz, x, y, z, radius] = bounds;
    if header[0] != VERSION {
        panic!("Invalid visual version: {} in {}", header[0], name.unwrap_or(c"the level").to_string_lossy());
    }

    let this = (host().make)(header[1].into());
    let v = &mut *this;
    v.kind = header[1].into();
    v.vis.bounds = Box3 { min: Vec3::new(ax, ay, az), max: Vec3::new(bx, by, bz) };
    v.vis.sphere = Sphere::new(Vec3::new(x, y, z), radius);
    v.is_hud = (host().hud_loading)();
    v.was_hud = v.is_hud;
    let mut shared = Shared::default();
    shared.name = name.map(Into::into);

    // Which shaders a part of a model with bones gets depends on its bones.
    let skin = matches!(v.kind, SKIN | SKIN_LEVELS).then(|| {
        let (vertices, indices) = file.need(model_file::own_mesh(data));
        let room = file.need(vertices.links()).1.checked_mul(vertices.count as usize);
        file.need(room.filter(|&n| n <= vertices.bytes.len()));
        let part = file.need(Part::read(vertices.format, vertices.bytes.as_ptr(), vertices.count, indices, MOST_BONES));
        v.skinning = part.skinning();
        (part, indices)
    });
    match u16::from_le_bytes([header[2], header[3]]) {
        0 => {}
        number => v.shader = (host().level_shader)(number.into()),
    }
    if let Some(mut r) = find(data, TEXTURE) {
        // Texture first
        let mut name = || CString::new(file.need(r.any_string_z_buf(256))).unwrap_or_default();
        shared.texture = Some(name());
        shared.shader = Some(name());
    }

    match v.kind {
        PLAIN => {
            let fast = v.load_mesh(&file, &mut shared.buffers);
            shared.shape = fast.map_or(Shape::Simple, Shape::Fast);
        }
        LEVELS => {
            let fast = v.load_mesh(&file, &mut shared.buffers);
            let levels = |fast| own_levels(&file, fast);
            shared.shape = Shape::Levels { levels: levels(false), fast: fast.map(|mesh| (mesh, levels(true))) };
        }
        TREE | TREE_LEVELS => {
            let (place, look) = file.need(model_file::tree(data));
            let geometry = level_geometry(false);
            v.mesh = mesh_of_level(&file, geometry, &place, &mut shared.buffers);
            let levels = if v.kind == TREE { null() } else { file.need(model_file::tree_levels(data).and_then(|i| geometry.levels(i))) };
            shared.shape = Shape::Tree { look, levels };
        }
        SKIN | SKIN_LEVELS => {
            let (part, indices) = file.need(skin);
            v.mesh = skin_mesh(&part, indices, &mut shared.buffers);
            let levels = (v.kind == SKIN_LEVELS).then(|| own_levels(&file, false));
            shared.shape = Shape::Skin { part: Arc::new(part), levels };
        }
        _ => {}
    }
    v.shared = Some(Arc::new(shared));
    v.reset_shader();
    if v.has_parts() {
        v.load_parts(&file);
    }
    if v.kind == FAR {
        let (pictures, factor) = file.need(model_file::pictures(data, &v.vis.bounds, v.vis.sphere.r));
        let geometry = (host().geometry)(FAR_VERTICES.as_ptr(), null_mut(), null_mut());
        v.far_factor = factor;
        v.change_shared(|shared| {
            shared.buffers.push(Owned::Geometry(geometry));
            shared.shape = Shape::Far { pictures: Box::new(pictures), geometry };
        });
    } else if v.has_bones() {
        super::super::skeleton::loading::load(this, &data.memory()[..data.length() as usize]);
    }
    this
}

/// Reads the file of a model. None if there is none, which only may be if `may_miss`.
///
/// # Safety
/// Graphics are there.
pub(in crate::graphics) unsafe fn from_file(name: &CStr, may_miss: bool) -> Option<*mut Visual> {
    struct Read<'a> {
        name: &'a CStr,
        model: *mut Visual,
    }
    unsafe extern "C-unwind" fn read(to: *mut c_void, data: *const u8, size: u32) {
        let to = &mut *to.cast::<Read>();
        let data = if size == 0 { &[] } else { core::slice::from_raw_parts(data, size as usize) };
        to.model = load(Some(to.name), &Reader::new(data).expect("a model larger than 2 GB"));
    }
    let mut to = Read { name, model: null_mut() };
    if (host().file)(name.as_ptr(), (&raw mut to).cast(), read) {
        (host().know)(to.model);
        return Some(to.model);
    }
    if !may_miss {
        panic!("Can't find model file '{}'.", name.to_string_lossy());
    }
    None
}

unsafe fn level_geometry(positions: bool) -> &'static LevelGeometry {
    (host().level)(positions).as_ref().expect("a part of a level without one")
}
fn own_levels(file: &File, fast: bool) -> OwnLevels {
    let (levels, reserved) = file.need(model_file::levels(file.data, fast));
    OwnLevels::new(levels, reserved)
}
/// Counts what it takes.
unsafe fn mesh_of_level(file: &File, level: &LevelGeometry, place: &Container, owned: &mut Vec<Owned>) -> Mesh {
    let (format, vertices) = file.need(level.vertices(place.vertex_buffer));
    let indices = file.need(level.indices(place.index_buffer));
    for buffer in [vertices, indices] {
        if !buffer.is_null() {
            Any(buffer).AddRef();
            owned.push(Owned::Buffer(buffer));
        }
    }
    let geometry = (host().geometry)(format.as_ptr(), vertices, indices);
    owned.push(Owned::Geometry(geometry));
    let &Container { first_vertex, vertices: vertex_count, first_index, indices, .. } = place;
    Mesh { geometry, first_vertex, vertex_count, first_index, triangles: indices / 3 }
}
/// Sends it to the graphics card.
unsafe fn make_buffer(kind: Kind, bytes: &[u8], owned: &mut Vec<Owned>) -> Object {
    let mut buffer = null_mut();
    let contents = Contents { data: bytes.as_ptr().cast(), row: 0, slice: 0 };
    let answer = (host().device)().CreateBuffer(&describe(kind, bytes.len() as u32), &contents, &mut buffer);
    assert!(answer >= 0, "The graphics card has no room for a model of {} bytes: {answer:x}", bytes.len());
    let counted = if kind == Kind::Vertices { card_memory::Kind::Vertices } else { card_memory::Kind::Indices };
    xr_rs_card_memory_add(counted, buffer);
    owned.push(Owned::Made(counted, buffer));
    buffer
}
unsafe fn skin_mesh(part: &Part, indices: &[u8], owned: &mut Vec<Owned>) -> Mesh {
    let mut format = [Element9::END; 65];
    let indices = make_buffer(Kind::Indices, indices, owned);
    let geometry = if part.is_moved_here() {
        (host().format)(MOVED, format.as_mut_ptr());
        (host().geometry)(format.as_ptr(), null_mut(), indices)
    } else {
        let vertices = make_buffer(Kind::Vertices, &part.packed(), owned);
        (host().geometry)(PACKED[part.links as usize - 1].as_ptr(), vertices, indices)
    };
    owned.push(Owned::Geometry(geometry));
    Mesh { geometry, first_vertex: 0, vertex_count: part.vert_count, first_index: 0, triangles: part.index_count / 3 }
}

impl Visual {
    /// While nobody else has it
    fn change_shared(&mut self, change: impl FnOnce(&mut Shared)) {
        change(self.shared.as_mut().and_then(Arc::get_mut).expect("a model that is just being read"));
    }
    /// Gives the one for shadows if there is one.
    unsafe fn load_mesh(&mut self, file: &File, owned: &mut Vec<Owned>) -> Option<Mesh> {
        match file.need(model_file::mesh(file.data)) {
            model_file::Mesh::OfLevel { main, fast } => {
                self.mesh = mesh_of_level(file, level_geometry(false), &main, owned);
                fast.map(|fast| mesh_of_level(file, level_geometry(true), &fast, owned))
            }
            model_file::Mesh::Own { vertices, indices } => {
                let mut format = [Element9::END; 65];
                (host().format)(vertices.format, format.as_mut_ptr());
                let size = Element9::size_together(&format, 0) as usize;
                let bytes = file.need(size.checked_mul(vertices.count as usize).and_then(|size| vertices.bytes.get(..size)));
                let vertex_buffer = make_buffer(Kind::Vertices, bytes, owned);
                let index_buffer = make_buffer(Kind::Indices, indices, owned);
                let geometry = (host().geometry)(format.as_ptr(), vertex_buffer, index_buffer);
                owned.push(Owned::Geometry(geometry));
                self.mesh = Mesh { geometry, first_vertex: 0, vertex_count: vertices.count, first_index: 0, triangles: (indices.len() / 6) as u32 };
                None
            }
        }
    }
    unsafe fn load_parts(&mut self, file: &File) {
        let mut parts = Vec::new();
        if let Some(mut r) = find(file.data, LINKS) {
            let [count] = file.need(u32s(&mut r));
            for i in 0..count {
                let [number] = file.need(u32s(&mut r));
                let part = of_level(number);
                (*part).number = i + 1;
                parts.push(part);
            }
            self.own().borrows_parts = true;
        } else {
            file.need(file.data.clone().find_chunk(CHILDREN).filter(|found| found.size != 0));
            let all = open(file.data, CHILDREN);
            let all = all.as_ref().map(Chunk::reader);
            let name = file.name.unwrap_or(c"").to_bytes();
            let name = &name[..name.iter().rposition(|&c| c == b'.').unwrap_or(name.len())];
            for i in 0.. {
                let Some(one) = all.as_ref().and_then(|all| open(all, i)) else { break };
                let name = CString::new([name, format!(":{}", i + 1).as_bytes()].concat()).unwrap_or_default();
                let part = model_pool::create_child(&name, Some(&one.reader()));
                (*part).number = i + 1;
                parts.push(part);
            }
        }
        self.set_parts(&parts, &[]);
    }
    /// The parts belong to this, and move with its bones: only for the model that was read from the file. True if it is a
    /// thing that breaks, but a part would have to be torn.
    pub(in crate::graphics) unsafe fn dress(this: *mut Visual, skeleton: &Skeleton) -> bool {
        let bones = skeleton.parents().len();
        let mut surfaces = Vec::new();
        for (i, &v) in (*this).parts.all().iter().enumerate() {
            let v = &mut *v;
            v.whole = this;
            v.own().place = i as u16;
            let Shape::Skin { part, levels } = v.shape() else { panic!("A part of a model with bones that has none: {}", CStr::from_ptr(v.name()).to_string_lossy()) };
            // The finest of its levels
            let (first, count) = match levels {
                Some(levels) => levels.finest(),
                None => (0, part.index_count),
            };
            surfaces.push(skin::Surface::new(part.clone(), first, count, bones));
        }
        skeleton.dress(surfaces)
    }
}

impl model_file::Vertices<'_> {
    /// How many bones move one of these, and the bytes of one
    fn links(&self) -> Option<(u32, usize)> {
        crate::graphics::model_part::links_of(self.format).map(|links| (links, SIZES[links as usize - 1]))
    }
}

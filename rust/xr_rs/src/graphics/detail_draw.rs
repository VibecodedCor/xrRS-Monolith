//! The grass of a level as it is drawn: its models, their shaders, and buffers for the blades. As many blades are drawn at once as a
//! buffer has room for. X-Ray had this in `CDetailManager`; C++ side: `src/Layers/xrRender/xr_rs_detail.h`.

use super::backend::{Renderer, State, Transform, TRIANGLES};
use super::constants;
use super::detail::{self, clear, count, fill, fill_rows, first, Field, Frame, Grass, Instance, Kind as Known, Level, Picture};
use super::detail_model::{Corner, Model, Numbered, CACHE, IN_ARRAY, WHOLE};
use super::detail_wind::{Swing, Wave};
use super::painter::{self, Format, ShaderRef};
use super::passes::canvas::{CULL_CCW, CULL_NONE};
use super::settings::{
    dm_current_fade, dm_current_size, dm_fade, dm_size, flags, ps_current_detail_density, ps_current_detail_height, ps_r__Detail_density, ps_r__Detail_height, ps_r__Detail_l_ambient,
    ps_r__Detail_l_aniso, ps_ssfx_grass_shadows, ps_ssfx_terrain_grass_align, psDeviceFlags2, r2_detail_instancing_buffer_size,
};
use crate::core_code::stream::Reader;
use crate::gpu::dx11::binding::{self, Draw};
use crate::gpu::dx11::buffers::{map_anew, xr_rs_buffers_make, Kind};
use crate::gpu::dx11::card::Owned;
use crate::gpu::dx11::context::{Functions, Object};
use crate::gpu::dx11::objects::{Answer, BufferDesc, Device1, ViewDesc};
use crate::math::random::Shared;
use crate::math::{Matrix, Vec4};
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};
use core::cell::{Ref, RefCell};
use core::sync::atomic::{
    AtomicPtr,
    Ordering::Acquire,
};

/// Room for blades on the graphics card, which is quicker with those that are not much larger than what is in them
struct Buffer {
    /// Blades it has room for
    room: u32,
    view: Owned,
    buffer: Owned,
}
unsafe fn make(device: Device1, room: u32) -> Option<Buffer> {
    // D3D11_USAGE_DYNAMIC, _BIND_SHADER_RESOURCE, _CPU_ACCESS_WRITE and _RESOURCE_MISC_BUFFER_STRUCTURED
    let stride = size_of::<Instance>() as u32;
    let desc = BufferDesc { size: room * stride, usage: 2, bind: 8, cpu_access: 0x1_0000, misc: 0x40, stride };
    let buffer = Owned::make(|to| device.CreateBuffer(&desc, null(), to))?;
    // D3D11_SRV_DIMENSION_BUFFER, from the first one on
    let desc = ViewDesc { format: 0, dimension: 1, place: [0, room, 0, 0] };
    let view = Owned::make(|to| device.CreateShaderResourceView(buffer.0, &desc, to))?;
    Some(Buffer { room, view, buffer })
}

/// So many blades fit into each
const ROOMS: [u32; 8] = [64, 128, 256, 512, 1024, 2048, 4096, 8192];

/// How it is drawn. A table, so that a comparison outside the game can note it
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Drawer {
    /// What the thing is made of, for the shader in use
    material: unsafe extern "C-unwind" fn(),
    row: unsafe extern "C-unwind" fn(name: *const c_char, &Vec4),
    whole_number: unsafe extern "C-unwind" fn(name: *const c_char, i32),
    matrix: unsafe extern "C-unwind" fn(name: *const c_char, &Matrix),
    /// Whether the vertex shader has the array `array`, how many rows each blade has there, and how large it is in bytes
    array: unsafe extern "C-unwind" fn(rows: &mut u32, bytes: &mut u32) -> bool,
    /// Where to write numbers for the vertex shader until the next draw. Null if it has them not
    memory: unsafe extern "C-unwind" fn(name: *const c_char, bytes: u32) -> *mut Vec4,
    mesh: unsafe extern "C-unwind" fn(&Format, vertices: Object, indices: Object),
    /// The blades, for the vertex shader
    blades: unsafe extern "C-unwind" fn(view: Object),
    /// `blades` 0: without instances
    draw: unsafe extern "C-unwind" fn(vertices: u32, triangles: u32, blades: u32),
}
const _: () = assert!(size_of::<Drawer>() == 72);
static WATCHED: AtomicPtr<(Drawer, Vec<u32>)> = AtomicPtr::new(null_mut());
fn watched() -> Option<&'static (Drawer, Vec<u32>)> {
    // SAFETY: null, or one that stays
    unsafe { WATCHED.load(Acquire).as_ref() }
}
fn drawer() -> &'static Drawer {
    watched().map_or(&real::ALL, |w| &w.0)
}

/// With the graphics card. SAFETY of all: only the thread that draws
mod real {
    use super::*;

    pub static ALL: Drawer = Drawer { material, row, whole_number, matrix, array, memory, mesh, blades, draw };

    unsafe extern "C-unwind" fn material() {
        Renderer::game().material();
    }
    unsafe extern "C-unwind" fn row(name: *const c_char, v: &Vec4) {
        let r = Renderer::game();
        r.row(r.named(CStr::from_ptr(name)), &[v.x, v.y, v.z, v.w]);
    }
    unsafe extern "C-unwind" fn whole_number(name: *const c_char, n: i32) {
        let r = Renderer::game();
        r.bits(r.named(CStr::from_ptr(name)), n as u32);
    }
    unsafe extern "C-unwind" fn matrix(name: *const c_char, m: &Matrix) {
        let r = Renderer::game();
        r.matrix(r.named(CStr::from_ptr(name)), m);
    }
    unsafe extern "C-unwind" fn array(rows: &mut u32, bytes: &mut u32) -> bool {
        let r = Renderer::game();
        let Some(is) = constants::array(r.named(c"array"), binding::VERTEX) else { return false };
        (*rows, *bytes) = is;
        // The array for the ground's normals may have room for fewer blades.
        if let Some((_, normals)) = constants::array(r.named(c"exdata"), binding::VERTEX) {
            *bytes = (*bytes).min(normals.saturating_mul(*rows));
        }
        true
    }
    unsafe extern "C-unwind" fn memory(name: *const c_char, bytes: u32) -> *mut Vec4 {
        let r = Renderer::game();
        r.memory(r.named(CStr::from_ptr(name)), binding::VERTEX, bytes).cast()
    }
    unsafe extern "C-unwind" fn mesh(format: &Format, vertices: Object, indices: Object) {
        Renderer::game().mesh(format.layouts(), vertices, format.stride, indices);
    }
    unsafe extern "C-unwind" fn blades(view: Object) {
        const FIRST_OF_VERTEX_SHADER: u32 = 257; // CTexture::rstVertex
        Renderer::game().view(FIRST_OF_VERTEX_SHADER, view);
    }
    unsafe extern "C-unwind" fn draw(vertices: u32, triangles: u32, blades: u32) {
        let how = if blades == 0 { binding::INDEXED } else { binding::INSTANCED };
        let what = Draw { how, primitive: TRIANGLES, primitives: triangles, start: 0, base: 0, instances: blades, first_instance: 0 };
        Renderer::game().draw(vertices, &what);
    }
}

struct Mesh {
    vertices: Owned,
    indices: Owned,
}
impl Mesh {
    /// # Safety
    /// `device` is the one of the engine, and `T` only numbers.
    unsafe fn new<T>(device: Device1, vertices: &[T], indices: &[u16]) -> Option<Mesh> {
        let buffer = |kind, data: *const u8, bytes| Owned::make(|to| xr_rs_buffers_make(device, kind, bytes as u32, data, &mut *to));
        let vertices = buffer(Kind::Vertices, vertices.as_ptr().cast(), size_of_val(vertices))?;
        Some(Mesh { vertices, indices: buffer(Kind::Indices, indices.as_ptr().cast(), size_of_val(indices))? })
    }
}
/// For shaders of grass from before instancing, which find a blade in an array of constants
struct InArray {
    mesh: Mesh,
    blades: u32,
    step: u32,
}
/// `CDetail`: one kind of grass
struct Plant {
    model: Model,
    shader: Option<ShaderRef>,
    mesh: Mesh,
    /// Only for the thread that draws
    in_array: RefCell<Option<InArray>>,
}
impl Plant {
    unsafe fn read(device: Device1, file: &[u8]) -> Result<Plant, Failure> {
        let (model, [shader, texture]) = Model::read(file, CACHE).ok_or(c"a model of grass is broken")?;
        let shader = ShaderRef::make(shader, texture);
        let mesh = Mesh::new::<Corner>(device, &model.corners, &model.indices).ok_or(NO_MEMORY)?;
        Ok(Plant { model, shader, mesh, in_array: RefCell::new(None) })
    }
    fn known(&self) -> Known {
        const DO_NO_WAVING: u32 = 1;
        let (m, (_, radius)) = (&self.model, self.model.bounds.sphere());
        Known { bounds: m.bounds, radius, min_scale: m.scales[0], max_scale: m.scales[1], stiff: (m.flags & DO_NO_WAVING != 0) as u32 }
    }
    /// The model once for each blade. `fit`: so many at most. `None` if there is no memory for it
    unsafe fn in_array(&self, device: Device1, fit: u32, step: u32) -> Option<Ref<'_, InArray>> {
        let blades = fit.min(0x1_0000 / (self.model.vertices.len() as u32).max(1)).max(1); // indices have 16 bits
        if !self.in_array.borrow().as_ref().is_some_and(|a| a.blades == blades && a.step == step) {
            let vertices: Vec<Numbered> = self.model.numbered(blades, step).collect();
            let indices: Vec<u16> = self.model.numbered_indices(blades).collect();
            self.in_array.replace(Mesh::new(device, &vertices, &indices).map(|mesh| InArray { mesh, blades, step }));
        }
        Ref::filter_map(self.in_array.borrow(), Option::as_ref).ok()
    }
}

pub(super) type Failure = &'static CStr;
const NO_MEMORY: Failure = c"the graphics card has no memory for grass";

/// `XrRsMeadow`: the grass of a level
pub struct Meadow {
    device: Device1,
    grass: Grass,
    plants: Vec<Plant>,
    buffers: Vec<Buffer>,
}
/// `XrRsMeadowFile`
#[repr(C)]
pub struct File {
    pub(super) device: Device1,
    pub(super) random: &'static Shared,
    /// `level.details`
    pub(super) data: *const u8,
    pub(super) size: u32,
    /// For normal and for fast wind
    pub(super) swings: [Swing; 2],
}
const _: () = assert!(size_of::<File>() == 72 && size_of::<Drawing>() == 88);
impl Meadow {
    pub(super) fn kinds(&self) -> usize {
        self.plants.len()
    }
    pub(super) unsafe fn read(file: &File) -> Result<Meadow, Failure> {
        const BROKEN: Failure = c"level.details is broken";
        const MOST_KINDS: u32 = 16383; // numbers of 14 bits, and the last one says that there is none
        let mut file_reader = Reader::new(core::slice::from_raw_parts(file.data, file.size as usize)).map_err(|_| BROKEN)?;
        let mut chunk = |number| file_reader.open_chunk(number).ok().flatten().ok_or(BROKEN);

        let header = chunk(0)?;
        let numbers = header.data().get(..24).ok_or(BROKEN)?;
        let number = |i: usize| u32::from_le_bytes([0, 1, 2, 3].map(|b| numbers[4 * i + b]));
        let (version, count) = (number(0), number(1));
        let field = Field { offs_x: number(2) as i32, offs_z: number(3) as i32, size_x: number(4), size_z: number(5) };
        if !(3..=4).contains(&version) || count > MOST_KINDS {
            return Err(c"level.details is of a version that is not known");
        }

        let models = chunk(1)?;
        let mut models = models.reader();
        let mut plants = Vec::with_capacity(count as usize);
        for n in 0..count {
            let model = models.open_chunk(n).ok().flatten().ok_or(BROKEN)?;
            plants.push(Plant::read(file.device, model.memory())?);
        }

        let slots = chunk(2)?;
        let kinds = plants.iter().map(Plant::known).collect();
        let level = Level {
            random: file.random,
            version,
            field,
            slots: slots.data(),
            kinds,
            half: dm_size.get(),
            density: ps_r__Detail_density.get(),
            swings: file.swings,
        };
        let grass = Grass::new(level).ok_or(BROKEN)?;
        let rooms = watched().map_or(&ROOMS[..], |w| &w.1);
        let buffers = rooms.iter().map(|&room| make(file.device, room)).collect::<Option<_>>().ok_or(NO_MEMORY)?;
        Ok(Meadow { device: file.device, grass, plants, buffers })
    }
}

/// `XrRsMeadowDrawing`: a picture that grass is drawn into
#[repr(C)]
pub struct Drawing<'a> {
    /// `ID3D11DeviceContext*`
    pub(super) context: Object,
    /// From the world to the screen
    pub(super) full: &'a Matrix,
    pub(super) time: f32,
    pub(super) frame: u32,
    pub(super) what: Picture,
    /// It is the picture itself, no map of a light and nothing else.
    pub(super) normal: u32,
    /// The camera, and the lamp, see where it grows.
    pub(super) in_sight: u32,
    /// Tells the shader in use of those who bend it.
    pub(super) benders: unsafe extern "C-unwind" fn(),
    /// The card has no memory to write to.
    pub(super) failed: unsafe extern "C-unwind" fn(Answer),
}

impl Meadow {
    /// `hw_Render`
    unsafe fn draw(&self, d: &Drawing) {
        let waves = detail::waves(&self.grass, d.time, d.frame);
        painter::state(State::Cull, CULL_NONE);
        painter::transform(Transform::World, &Matrix::IDENTITY);
        const SCALE: f32 = 1.0 / 16384.0;
        let waving = Vec4::new(SCALE, SCALE, ps_r__Detail_l_aniso.get(), ps_r__Detail_l_ambient.get());
        let still = Vec4::new(SCALE, SCALE, SCALE, 1.0);
        self.draw_wave(d, 1, 0, &waving, &waves[1]);
        self.draw_wave(d, 2, 0, &waving, &waves[2]);
        self.draw_wave(d, 0, 1, &still, &waves[0]);
        painter::state(State::Cull, CULL_CCW);
    }
    /// `number`: 0 for grass that does not move. `element`: of the shader
    unsafe fn draw_wave(&self, d: &Drawing, number: u32, element: u32, consts: &Vec4, wave: &Wave) {
        if d.what.shadow != 0 && number == 0 {
            return;
        }
        if d.in_sight != 0 {
            self.draw_all(d, number, element, consts, wave);
        }
        // What is seen is added in each frame, also if nothing is drawn. If grass throws shadows, it is forgotten after all pictures.
        if ps_ssfx_grass_shadows.get()[0] <= 0.0 && (psDeviceFlags2.get() & flags::rsGrassShadow == 0 || d.normal != 0) {
            clear(&self.grass, number);
        }
    }
    unsafe fn draw_all(&self, d: &Drawing, number: u32, element: u32, consts: &Vec4, wave: &Wave) {
        let Some(shader) = self.plants.first().and_then(|p| p.shader.as_ref()) else { return };
        let to = drawer();
        shader.set(element);
        (to.material)();
        let row = |name: &'static CStr, v| (to.row)(name.as_ptr(), v);
        row(c"consts", consts);
        row(c"wave", &wave.wave);
        row(c"dir2D", &wave.dir);
        (to.matrix)(c"xform".as_ptr(), d.full);
        (to.whole_number)(c"grass_align".as_ptr(), ps_ssfx_terrain_grass_align.get());
        row(c"wave_prev", &wave.wave_before);
        row(c"dir2D_prev", &wave.dir_before);
        (d.benders)();

        // The shader decides how it gets its blades, whichever mod it is from.
        let (mut rows, mut bytes) = (0, 0);
        if (to.array)(&mut rows, &mut bytes) {
            return self.draw_from_array(d, number, rows, bytes);
        }
        for (kind, plant) in (0..).zip(&self.plants) {
            draw_blades(&self.buffers, &self.grass, plant, d, number, kind);
        }
    }

    /// Shaders from before instancing, such as those of Screen Space Shaders 23: they have the blades in an array of constants, so
    /// only so many can be drawn at once.
    unsafe fn draw_from_array(&self, d: &Drawing, number: u32, rows: u32, bytes: u32) {
        const ROW: u32 = size_of::<Vec4>() as u32;
        let to = drawer();
        let fit = (bytes / (rows * ROW)).min(64);
        if fit == 0 {
            return;
        }
        for (kind, plant) in (0..).zip(&self.plants) {
            if count(&self.grass, number, kind) == 0 {
                continue;
            }
            let (vertices, triangles) = (plant.model.vertices.len() as u32, plant.model.indices.len() as u32 / 3);
            let Some(all) = plant.in_array(self.device, fit, if rows == 4 { 4 } else { 1 }) else { return };
            (to.mesh)(&IN_ARRAY, all.mesh.vertices.0, all.mesh.indices.0);
            let mut at = 0;
            loop {
                // Drawing gives them to the card, so they are asked for again each time.
                let blades = (to.memory)(c"array".as_ptr(), all.blades * rows * ROW);
                if blades.is_null() {
                    return;
                }
                let normals = (to.memory)(c"exdata".as_ptr(), all.blades * ROW);
                let count = fill_rows(&self.grass, &d.what, number, kind, &mut at, blades, rows, normals, all.blades);
                if count != 0 {
                    (to.draw)(count * vertices, count * triangles, 0);
                    note(count * vertices, d);
                }
                if count < all.blades {
                    break;
                }
            }
        }
    }
}

/// For `rs_stats`
unsafe fn note(vertices: u32, d: &Drawing) {
    if watched().is_none() {
        Renderer::game().count_grass(vertices, d.what.shadow != 0);
    }
}

/// All blades of one kind that are in the picture
unsafe fn draw_blades(buffers: &[Buffer], grass: &Grass, plant: &Plant, d: &Drawing, wave: u32, kind: u32) {
    let most = count(grass, wave, kind);
    let wanted = r2_detail_instancing_buffer_size.get() as u32;
    let Some(largest) = buffers.iter().find(|b| b.room >= wanted).or(buffers.last()).filter(|_| most != 0) else { return };
    let buffer = buffers.iter().find(|b| b.room >= most.min(largest.room)).unwrap_or(largest);
    let to = drawer();
    (to.blades)(buffer.view.0);
    (to.mesh)(&WHOLE, plant.mesh.vertices.0, plant.mesh.indices.0);
    let mut at = 0;
    // Without blades nothing is mapped.
    while first(grass, &d.what, wave, kind, &mut at) {
        let memory = match map_anew(d.context, buffer.buffer.0) {
            Ok(memory) => memory,
            Err(answer) => return (d.failed)(answer), // the rest of the kind is left out
        };
        let count = fill(grass, &d.what, wave, kind, &mut at, memory.cast(), buffer.room);
        let functions = &**d.context.cast::<*const Functions>();
        (functions.Unmap)(d.context, buffer.buffer.0, 0);
        (to.draw)(plant.model.vertices.len() as u32, plant.model.indices.len() as u32 / 3, count);
        note(plant.model.vertices.len() as u32 * count, d);
        if count < buffer.room {
            return;
        }
    }
}

// ---- C interface, only for rigs: xr_rs_detail.h of oracle/common/last_layers.sh ----

/// The settings that need the grass to be made anew are those of now from here on.
#[no_mangle]
pub extern "C" fn xr_rs_meadow_take_settings() {
    dm_size.set(dm_current_size.get());
    dm_fade.set(dm_current_fade.get());
    ps_r__Detail_density.set(ps_current_detail_density.get());
    ps_r__Detail_height.set(ps_current_detail_height.get());
}
/// Whether they are others now
#[no_mangle]
pub extern "C" fn xr_rs_meadow_is_old() -> bool {
    dm_current_size.get() != dm_size.get()
        || ps_r__Detail_density.get() != ps_current_detail_density.get()
        || ps_r__Detail_height.get() != ps_current_detail_height.get()
}
/// Finds what is seen. Once in each frame after one in which grass was drawn. Whoever comes second waits for the first; so this may
/// be called by another thread than the rest.
/// # Safety
/// As [`detail::look`]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_meadow_look(meadow: &Meadow, frame: &Frame) {
    detail::look(&meadow.grass, frame);
}
/// `CDetailManager::Render`: with the wind of now
/// # Safety
/// Only the thread that draws
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_meadow_render(meadow: &Meadow, d: &Drawing, wind: f32, delta: f32) {
    detail::blow(&meadow.grass, wind, delta);
    meadow.draw(d);
    detail::drawn(&meadow.grass, d.frame);
}
/// Only draws, for the map of a lamp
/// # Safety
/// Only the thread that draws
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_meadow_draw(meadow: &Meadow, d: &Drawing) {
    meadow.draw(d);
}
/// `details_clear`: after all pictures of a frame, if grass throws shadows
#[no_mangle]
pub extern "C" fn xr_rs_meadow_clear(meadow: &Meadow) {
    if ps_ssfx_grass_shadows.get()[0] > 0.0 {
        (0..3).for_each(|wave| clear(&meadow.grass, wave));
    }
}

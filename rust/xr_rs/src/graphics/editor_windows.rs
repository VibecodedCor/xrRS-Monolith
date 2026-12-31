//! Draws the windows of Dear ImGui (editor, timeline, those of scripts) with Direct3D 11. The library makes lists of triangles
//! in C++, and this brings them to the graphics card and puts back everything that was set before.
//!
//! Ported from `imgui_impl_dx11.cpp` of Dear ImGui 1.91.8 (MIT license, Omar Cornut), without what only windows of their own
//! outside of the game's need.

pub(super) use super::shader_compile::Blob;
use super::shader_compile::Owned as Compiled;
use super::states::{Blend, DepthStencil, Face, Rasterizer, Sampler, Target};
use crate::gpu::dx11::card::{Card, Owned};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Any, Answer, BufferDesc, Contents, Device1, Texture2dDesc, ViewDesc};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use std::sync::{Mutex, PoisonError};

/// `ImVector`
#[repr(C)]
struct Vector<T> {
    size: i32,
    capacity: i32,
    data: *const T,
}
impl<T> Vector<T> {
    fn all(&self) -> &[T] {
        // SAFETY: the library's own, which stays while it is drawn
        if self.size <= 0 { &[] } else { unsafe { core::slice::from_raw_parts(self.data, self.size as usize) } }
    }
}
/// `ImDrawVert`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    at: [f32; 2],
    texture: [f32; 2],
    color: u32,
}
/// `ImDrawCmd`
#[repr(C)]
pub struct Command {
    /// Left, top, right, bottom
    clip: [f32; 4],
    texture: Object,
    first_vertex: u32,
    first_index: u32,
    count: u32,
    /// `ImDrawCallback`: is called instead of drawing. -8: everything is to be set again
    callback: Option<unsafe extern "C-unwind" fn(*const List, *const Command)>,
    _data: *const c_void,
    _data_size: i32,
    _data_offset: i32,
}
/// `ImDrawList`, the begin of it
#[repr(C)]
pub struct List {
    commands: Vector<Command>,
    indices: Vector<u16>,
    vertices: Vector<Vertex>,
}
/// `ImDrawData`
#[repr(C)]
pub struct Data {
    _valid: bool,
    list_count: i32,
    index_count: i32,
    vertex_count: i32,
    lists: Vector<*const List>,
    at: [f32; 2],
    size: [f32; 2],
    _scale: [f32; 2],
    _viewport: *const c_void,
}
const _: () = assert!(size_of::<Vertex>() == 20 && size_of::<Command>() == 64 && size_of::<List>() == 48 && size_of::<Data>() == 64);

/// `XrRsImGuiHost`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
    /// `D3DCompile`
    pub(crate) compile: unsafe extern "system" fn(
        text: *const u8,
        size: usize,
        name: *const c_char,
        macros: *const c_void,
        includes: *const c_void,
        entry: *const c_char,
        target: *const c_char,
        flags: u32,
        more_flags: u32,
        to: *mut Blob,
        errors: *mut Blob,
    ) -> Answer,
    /// The picture with all letters, 4 bytes for each pixel
    pub(crate) letters: unsafe extern "C-unwind" fn(size: &mut [u32; 2]) -> *const u8,
    /// What this picture is called from now on in the commands, null: it is gone
    pub(crate) named: unsafe extern "C-unwind" fn(Object),
}

const VERTEX_SHADER: &str = "cbuffer vertexBuffer : register(b0) { float4x4 ProjectionMatrix; };
struct VS_INPUT { float2 pos : POSITION; float4 col : COLOR0; float2 uv : TEXCOORD0; };
struct PS_INPUT { float4 pos : SV_POSITION; float4 col : COLOR0; float2 uv : TEXCOORD0; };
PS_INPUT main(VS_INPUT input)
{
	PS_INPUT output;
	output.pos = mul(ProjectionMatrix, float4(input.pos.xy, 0.f, 1.f));
	output.col = input.col;
	output.uv = input.uv;
	return output;
}";
const PIXEL_SHADER: &str = "struct PS_INPUT { float4 pos : SV_POSITION; float4 col : COLOR0; float2 uv : TEXCOORD0; };
sampler sampler0;
Texture2D texture0;
float4 main(PS_INPUT input) : SV_Target { return input.col * texture0.Sample(sampler0, input.uv); }";

// Numbers of Direct3D 11
const DYNAMIC: u32 = 2; // D3D11_USAGE_DYNAMIC
const CPU_WRITE: u32 = 0x10000; // D3D11_CPU_ACCESS_WRITE
const WRITE_DISCARD: u32 = 4; // D3D11_MAP_WRITE_DISCARD
const VERTICES: u32 = 1; // D3D11_BIND_VERTEX_BUFFER
const INDICES: u32 = 2; // D3D11_BIND_INDEX_BUFFER
const NUMBERS: u32 = 4; // D3D11_BIND_CONSTANT_BUFFER
const FOR_SHADERS: u32 = 8; // D3D11_BIND_SHADER_RESOURCE
const RGBA8: u32 = 28; // DXGI_FORMAT_R8G8B8A8_UNORM
const TWO_FLOATS: u32 = 16; // DXGI_FORMAT_R32G32_FLOAT
const HALF_INDICES: u32 = 57; // DXGI_FORMAT_R16_UINT
const TRIANGLES: u32 = 4; // D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST
const FLAT: u32 = 4; // D3D11_SRV_DIMENSION_TEXTURE2D
const LINEAR: u32 = 0x15; // D3D11_FILTER_MIN_MAG_MIP_LINEAR
const CLAMP: u32 = 3; // D3D11_TEXTURE_ADDRESS_CLAMP
const ALWAYS: u32 = 8; // D3D11_COMPARISON_ALWAYS
const KEEP: u32 = 1; // D3D11_STENCIL_OP_KEEP
const MOST: usize = 16; // D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE

/// `D3D11_INPUT_ELEMENT_DESC`
#[repr(C)]
struct Element {
    name: *const c_char,
    number: u32,
    format: u32,
    slot: u32,
    offset: u32,
    class: u32,
    step: u32,
}

/// What stays from picture to picture, until the screen is made anew
struct Made {
    vertex_shader: Owned,
    layout: Owned,
    pixel_shader: Owned,
    numbers: Owned,
    blend: Owned,
    sides: Owned,
    depth: Owned,
    sampler: Owned,
    letters: Owned,
}
impl Made {
    unsafe fn new(device: Device1, host: &Host) -> Option<Self> {
        let compile = |text: &str, target: &CStr| {
            let mut code = Compiled::NONE;
            let answer = (host.compile)(text.as_ptr(), text.len(), null(), null(), null(), c"main".as_ptr(), target.as_ptr(), 0, 0, &mut code.0, null_mut());
            (answer >= 0 && code.is_some()).then_some(code)
        };
        let code = compile(VERTEX_SHADER, c"vs_4_0")?;
        let code = code.bytes();
        let element = |name: &'static CStr, format, offset: usize| Element { name: name.as_ptr(), number: 0, format, slot: 0, offset: offset as u32, class: 0, step: 0 };
        let elements = [
            element(c"POSITION", TWO_FLOATS, core::mem::offset_of!(Vertex, at)),
            element(c"TEXCOORD", TWO_FLOATS, core::mem::offset_of!(Vertex, texture)),
            element(c"COLOR", RGBA8, core::mem::offset_of!(Vertex, color)),
        ];
        let pixel_code = compile(PIXEL_SHADER, c"ps_4_0")?;
        let pixel_code = pixel_code.bytes();

        let off = Target { enable: 0, src: 0, dest: 0, op: 0, src_alpha: 0, dest_alpha: 0, op_alpha: 0, write_mask: 0, _unused: [0; 3] };
        let mut blend = Blend { alpha_to_coverage: 0, independent: 0, targets: [off; 8] };
        // By alpha. The alpha of the picture stays right for who lays it over something.
        blend.targets[0] = Target { enable: 1, src: 5, dest: 6, op: 1, src_alpha: 2, dest_alpha: 6, op_alpha: 1, write_mask: 15, ..off };
        let sides = Rasterizer {
            fill: 3,
            cull: 1,
            front_counter_clockwise: 0,
            depth_bias: 0,
            depth_bias_clamp: 0.0,
            slope_scaled_depth_bias: 0.0,
            depth_clip: 1,
            scissor: 1,
            multisample: 0,
            antialiased_lines: 0,
        };
        let face = Face { fail: KEEP, depth_fail: KEEP, pass: KEEP, func: ALWAYS };
        let depth = DepthStencil { depth: 0, depth_write: 1, depth_func: ALWAYS, stencil: 0, read_mask: 0, write_mask: 0, _unused: [0; 2], front: face, back: face };
        let sampler =
            Sampler { filter: LINEAR, address: [CLAMP; 3], mip_bias: 0.0, max_anisotropy: 0, comparison: ALWAYS, border: [0.0; 4], min_lod: 0.0, max_lod: 0.0 };
        Some(Self {
            vertex_shader: Owned::make(|to| device.CreateVertexShader(code.as_ptr().cast(), code.len(), null_mut(), to))?,
            layout: Owned::make(|to| device.CreateInputLayout(elements.as_ptr().cast(), 3, code.as_ptr().cast(), code.len(), to))?,
            pixel_shader: Owned::make(|to| device.CreatePixelShader(pixel_code.as_ptr().cast(), pixel_code.len(), null_mut(), to))?,
            numbers: buffer(device, 64, NUMBERS)?,
            blend: Owned::make(|to| device.CreateBlendState(&blend, to))?,
            sides: Owned::make(|to| device.CreateRasterizerState(&sides, to))?,
            depth: Owned::make(|to| device.CreateDepthStencilState(&depth, to))?,
            sampler: Owned::make(|to| device.CreateSamplerState(&sampler, to))?,
            letters: Self::letters(device, host)?,
        })
    }
    unsafe fn letters(device: Device1, host: &Host) -> Option<Owned> {
        let mut size = [0; 2];
        let pixels = (host.letters)(&mut size);
        let [width, height] = size;
        let desc = Texture2dDesc { width, height, mips: 1, slices: 1, format: RGBA8, samples: [1, 0], bind: FOR_SHADERS, ..Default::default() };
        let data = Contents { data: pixels.cast(), row: width * 4, slice: 0 };
        let picture = Owned::make(|to| device.CreateTexture2D(&desc, (&raw const data).cast(), to))?;
        let desc = ViewDesc { format: RGBA8, dimension: FLAT, place: [0, 1, 0, 0] };
        Owned::make(|to| device.CreateShaderResourceView(picture.0, &desc, to))
    }
}
unsafe fn buffer(device: Device1, size: u32, bind: u32) -> Option<Owned> {
    let desc = BufferDesc { size, usage: DYNAMIC, bind, cpu_access: CPU_WRITE, ..Default::default() };
    Owned::make(|to| device.CreateBuffer(&desc, null(), to))
}

/// A buffer that grows, and for how many things it has room
#[derive(Default)]
struct Growing(Option<Owned>, usize);
impl Growing {
    unsafe fn with_room(&mut self, device: Device1, bind: u32, each: usize, count: usize, spare: usize) -> Option<Object> {
        if self.0.is_none() || self.1 < count {
            self.0 = None; // first, so that there is room for the new one
            self.1 = count + spare;
            self.0 = buffer(device, (self.1 * each) as u32, bind);
        }
        self.0.as_ref().map(|b| b.0)
    }
}

/// What the graphics card has set, to be put back
struct Before {
    parts: ([[i32; 4]; MOST], u32),
    views: ([[f32; 6]; MOST], u32),
    sides: Owned,
    blend: (Owned, [f32; 4], u32),
    depth: (Owned, u32),
    texture: Owned,
    sampler: Owned,
    /// For pixels, corners and geometry
    shaders: [Owned; 3],
    numbers: Owned,
    topology: u32,
    indices: (Owned, u32, u32),
    vertices: (Owned, u32, u32),
    layout: Owned,
}
/// One object that the context hands out counted
fn got(what: impl FnOnce(*mut Object)) -> Owned {
    let mut object = null_mut();
    what(&mut object);
    Owned(object)
}
impl Before {
    unsafe fn new(card: &Card) -> Self {
        let (f, c) = (card.functions(), card.context);
        let mut b = Self {
            parts: ([[0; 4]; MOST], MOST as u32),
            views: ([[0.0; 6]; MOST], MOST as u32),
            sides: got(|to| (f.RSGetState)(c, to)),
            blend: (Owned(null_mut()), [0.0; 4], 0),
            depth: (Owned(null_mut()), 0),
            texture: got(|to| (f.PSGetShaderResources)(c, 0, 1, to)),
            sampler: got(|to| (f.PSGetSamplers)(c, 0, 1, to)),
            // Nobody here has instances of classes.
            shaders: [f.PSGetShader, f.VSGetShader, f.GSGetShader].map(|get| got(|to| get(c, to, null_mut(), null_mut()))),
            numbers: got(|to| (f.VSGetConstantBuffers)(c, 0, 1, to)),
            topology: 0,
            indices: (Owned(null_mut()), 0, 0),
            vertices: (Owned(null_mut()), 0, 0),
            layout: got(|to| (f.IAGetInputLayout)(c, to)),
        };
        (f.RSGetScissorRects)(c, (&raw mut b.parts.1).cast(), (&raw mut b.parts.0).cast());
        (f.RSGetViewports)(c, (&raw mut b.views.1).cast(), (&raw mut b.views.0).cast());
        (f.OMGetBlendState)(c, &mut b.blend.0 .0, (&raw mut b.blend.1).cast(), (&raw mut b.blend.2).cast());
        (f.OMGetDepthStencilState)(c, &mut b.depth.0 .0, (&raw mut b.depth.1).cast());
        (f.IAGetPrimitiveTopology)(c, (&raw mut b.topology).cast());
        (f.IAGetIndexBuffer)(c, &mut b.indices.0 .0, (&raw mut b.indices.1).cast(), (&raw mut b.indices.2).cast());
        (f.IAGetVertexBuffers)(c, 0, 1, &mut b.vertices.0 .0, (&raw mut b.vertices.1).cast(), (&raw mut b.vertices.2).cast());
        b
    }
    unsafe fn put_back(self, card: &Card) {
        let (f, c) = (card.functions(), card.context);
        (f.RSSetScissorRects)(c, self.parts.1, self.parts.0.as_ptr().cast());
        (f.RSSetViewports)(c, self.views.1, self.views.0.as_ptr().cast());
        (f.RSSetState)(c, self.sides.0);
        (f.OMSetBlendState)(c, self.blend.0 .0, (&raw const self.blend.1).cast(), self.blend.2);
        (f.OMSetDepthStencilState)(c, self.depth.0 .0, self.depth.1);
        (f.PSSetShaderResources)(c, 0, 1, &self.texture.0);
        (f.PSSetSamplers)(c, 0, 1, &self.sampler.0);
        for (set, shader) in [f.PSSetShader, f.VSSetShader, f.GSSetShader].into_iter().zip(&self.shaders) {
            set(c, shader.0, null(), 0);
        }
        (f.VSSetConstantBuffers)(c, 0, 1, &self.numbers.0);
        (f.IASetPrimitiveTopology)(c, self.topology);
        (f.IASetIndexBuffer)(c, self.indices.0 .0, self.indices.1, self.indices.2);
        (f.IASetVertexBuffers)(c, 0, 1, &self.vertices.0 .0, &self.vertices.1, &self.vertices.2);
        (f.IASetInputLayout)(c, self.layout.0);
    }
}

struct Windows {
    card: Card,
    host: Host,
    made: Option<Made>,
    vertices: Growing,
    indices: Growing,
}
// SAFETY: only the thread that draws comes here.
unsafe impl Send for Windows {}
static WINDOWS: Mutex<Option<Windows>> = Mutex::new(None);

impl Windows {
    unsafe fn make(&mut self) {
        self.forget();
        self.made = Made::new(self.card.device, &self.host);
        if let Some(made) = &self.made {
            (self.host.named)(made.letters.0);
        }
    }
    unsafe fn forget(&mut self) {
        if self.made.is_some() {
            (self.host.named)(null_mut());
        }
        self.made = None;
        (self.vertices, self.indices) = Default::default();
    }
    /// Writes to a buffer of the card, whose old contents nobody needs any more.
    unsafe fn write<T: Copy>(&self, buffer: Object, parts: impl Iterator<Item = *const [T]>) -> bool {
        let mut place = Contents { data: null(), row: 0, slice: 0 };
        let f = self.card.functions();
        if (f.Map)(self.card.context, buffer, 0, WRITE_DISCARD, 0, (&raw mut place).cast()) < 0 {
            return false;
        }
        let mut to = place.data.cast_mut().cast::<T>();
        for part in parts {
            core::ptr::copy_nonoverlapping(part.cast::<T>(), to, part.len());
            to = to.add(part.len());
        }
        (f.Unmap)(self.card.context, buffer, 0);
        true
    }
    unsafe fn set(&self, made: &Made, data: &Data, vertices: Object, indices: Object) {
        let (f, c) = (self.card.functions(), self.card.context);
        let [left, top] = data.at;
        let [right, bottom] = [left + data.size[0], top + data.size[1]];
        self.card.set_viewport(1, &[0.0, 0.0, data.size[0], data.size[1], 0.0, 1.0]);
        let matrix = [
            [2.0 / (right - left), 0.0, 0.0, 0.0],
            [0.0, 2.0 / (top - bottom), 0.0, 0.0],
            [0.0, 0.0, 0.5, 0.0],
            [(right + left) / (left - right), (top + bottom) / (bottom - top), 0.5, 1.0],
        ];
        self.write(made.numbers.0, [&raw const matrix[..]].into_iter());
        (f.IASetInputLayout)(c, made.layout.0);
        (f.IASetVertexBuffers)(c, 0, 1, &vertices, &(size_of::<Vertex>() as u32), &0);
        (f.IASetIndexBuffer)(c, indices, HALF_INDICES, 0);
        (f.IASetPrimitiveTopology)(c, TRIANGLES);
        (f.VSSetShader)(c, made.vertex_shader.0, null(), 0);
        (f.VSSetConstantBuffers)(c, 0, 1, &made.numbers.0);
        (f.PSSetShader)(c, made.pixel_shader.0, null(), 0);
        (f.PSSetSamplers)(c, 0, 1, &made.sampler.0);
        for off in [f.GSSetShader, f.HSSetShader, f.DSSetShader, f.CSSetShader] {
            off(c, null_mut(), null(), 0);
        }
        (f.OMSetBlendState)(c, made.blend.0, &[0; 4], u32::MAX);
        (f.OMSetDepthStencilState)(c, made.depth.0, 0);
        (f.RSSetState)(c, made.sides.0);
    }
    unsafe fn draw(&mut self, data: &Data) {
        // The window of the game is minimized.
        if data.size[0] <= 0.0 || data.size[1] <= 0.0 {
            return;
        }
        let device = self.card.device;
        let Some(vertices) = self.vertices.with_room(device, VERTICES, size_of::<Vertex>(), data.vertex_count as usize, 5000) else { return };
        let Some(indices) = self.indices.with_room(device, INDICES, size_of::<u16>(), data.index_count as usize, 10000) else { return };
        let Some(made) = &self.made else { return };
        let lists = || data.lists.all()[..data.list_count as usize].iter().map(|&list| &*list);
        if !self.write(vertices, lists().map(|l| &raw const *l.vertices.all())) || !self.write(indices, lists().map(|l| &raw const *l.indices.all())) {
            return;
        }

        let before = Before::new(&self.card);
        self.set(made, data, vertices, indices);
        let (f, c) = (self.card.functions(), self.card.context);
        let [mut first_index, mut first_vertex] = [0u32; 2];
        for list in lists() {
            for command in list.commands.all() {
                match command.callback {
                    Some(call) if call as usize as isize == -8 => self.set(made, data, vertices, indices),
                    Some(call) => call(list, command),
                    None => {
                        let clip: [f32; 4] = core::array::from_fn(|i| command.clip[i] - data.at[i % 2]);
                        if clip[2] <= clip[0] || clip[3] <= clip[1] {
                            continue;
                        }
                        (f.RSSetScissorRects)(c, 1, &clip.map(|x| x as i32 as u32));
                        (f.PSSetShaderResources)(c, 0, 1, &command.texture);
                        (f.DrawIndexed)(c, command.count, command.first_index + first_index, (command.first_vertex + first_vertex) as i32);
                    }
                }
            }
            first_index += list.indices.all().len() as u32;
            first_vertex += list.vertices.all().len() as u32;
        }
        before.put_back(&self.card);
    }
}

// ---- C interface, only for rigs: xr_rs_editor_windows.h of oracle/common/last_layers.sh ----

fn with(what: impl FnOnce(&mut Windows)) {
    if let Some(windows) = WINDOWS.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        what(windows);
    }
}
/// # Safety
/// For all of these: only the thread that draws. The card stays until `xr_rs_windows_free`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_windows_new(device: Device1, context: Object, host: &Host) {
    device.AddRef();
    Any(context).AddRef();
    let new = Windows { card: Card { device, context }, host: *host, made: None, vertices: Default::default(), indices: Default::default() };
    *WINDOWS.lock().unwrap_or_else(PoisonError::into_inner) = Some(new);
}
#[no_mangle]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C-unwind" fn xr_rs_windows_free() {
    with(|w| {
        w.forget();
        Any(w.card.context).Release();
        w.card.device.Release();
    });
    *WINDOWS.lock().unwrap_or_else(PoisonError::into_inner) = None;
}
/// Makes what is needed to draw. `anew`: also if it is there
#[no_mangle]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C-unwind" fn xr_rs_windows_make(anew: bool) {
    with(|w| {
        if anew || w.made.is_none() {
            w.make();
        }
    });
}
/// The screen is about to be made anew.
#[no_mangle]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C-unwind" fn xr_rs_windows_forget() {
    with(|w| w.forget());
}
/// `data`: `ImGui::GetDrawData()`
#[no_mangle]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C-unwind" fn xr_rs_windows_draw(data: &Data) {
    with(|w| w.draw(data));
}

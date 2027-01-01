//! Draws the windows of Dear ImGui (editor, timeline, those of scripts) with Direct3D 12. The library makes lists of triangles
//! in C++, and this brings them to the graphics card and puts back everything that was set before.

use super::buffers::{map_anew, xr_rs_buffers_make, Kind};
use super::card::Owned;
use super::card_pictures::of_view;
use super::line::line;
use super::making::{flat, sampler};
use super::objects::{Any, Device1, Object};
use super::picture;
use super::shaders;
use super::thing::{self, Body, Element};
use crate::graphics::editor_windows::{Data, Host, Vertex, PIXEL_SHADER, VERTEX_SHADER};
use crate::graphics::shader_compile::Owned as Compiled;
use crate::graphics::states::{Blend, DepthStencil, Rasterizer, Sampler, Target};
use core::ffi::CStr;
use core::ptr::{null, null_mut};
use std::sync::{Mutex, PoisonError};

const RGBA8: u32 = 28; // DXGI_FORMAT_R8G8B8A8_UNORM
const TWO_FLOATS: u32 = 16; // DXGI_FORMAT_R32G32_FLOAT
const TRIANGLES: u32 = 4; // D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST
const PIXEL: usize = 0;
const VERTEX: usize = 1;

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
            if answer < 0 || !code.is_some() {
                return None;
            }
            Owned::make(|to| shaders::make(device, 0, code.bytes(), &mut *to))
        };
        let element = |name: &CStr, format, offset: usize| Element { name: name.into(), number: 0, format, slot: 0, offset: offset as u32, per_instance: false, step: 0 };
        let elements = vec![
            element(c"POSITION", TWO_FLOATS, core::mem::offset_of!(Vertex, at)),
            element(c"TEXCOORD", TWO_FLOATS, core::mem::offset_of!(Vertex, texture)),
            element(c"COLOR", RGBA8, core::mem::offset_of!(Vertex, color)),
        ];
        // By alpha. The alpha of the picture stays right for who lays it over something.
        let mut blend = Blend::usual();
        blend.targets[0] = Target { enable: 1, src: 5, dest: 6, op: 1, src_alpha: 2, dest_alpha: 6, op_alpha: 1, ..blend.targets[0] };
        let mut size = [0; 2];
        let pixels = (host.letters)(&mut size);
        let pixels = core::slice::from_raw_parts(pixels.cast::<u32>(), (size[0] * size[1]) as usize);
        let letters = flat(device, size, 1, RGBA8, Some(pixels)).ok()?;
        Some(Self {
            vertex_shader: compile(VERTEX_SHADER, c"vs_4_0")?,
            layout: Owned(thing::new(Body::Layout(elements))),
            pixel_shader: compile(PIXEL_SHADER, c"ps_4_0")?,
            numbers: buffer(device, 64, Kind::Numbers)?,
            blend: Owned(thing::new(Body::Blend(blend))),
            sides: Owned(thing::new(Body::Sides(Rasterizer { cull: 1, scissor: 1, ..Rasterizer::usual(false) }))),
            depth: Owned(thing::new(Body::Depth(DepthStencil { depth: 0, stencil: 0, ..DepthStencil::usual(false) }))),
            sampler: Owned(thing::new(Body::Sampler(sampler(&Sampler { min_lod: 0.0, max_lod: 0.0, ..Sampler::USUAL })))),
            letters: Owned(of_view(picture::seen(letters.0))),
        })
    }
}
unsafe fn buffer(device: Device1, size: u32, kind: Kind) -> Option<Owned> {
    Owned::make(|to| xr_rs_buffers_make(device, kind, size, null(), &mut *to))
}

/// A buffer that grows, and for how many things it has room
#[derive(Default)]
struct Growing(Option<Owned>, usize);
impl Growing {
    unsafe fn with_room(&mut self, device: Device1, kind: Kind, each: usize, count: usize, spare: usize) -> Option<Object> {
        if self.0.is_none() || self.1 < count {
            self.1 = count + spare;
            self.0 = buffer(device, (self.1 * each) as u32, kind);
        }
        self.0.as_ref().map(|b| b.0)
    }
}

struct Windows {
    device: Device1,
    context: Object,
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
        self.made = Made::new(self.device, &self.host);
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
    /// Writes to a buffer, whose old contents nobody needs any more.
    unsafe fn write<T: Copy>(&self, buffer: Object, parts: impl Iterator<Item = *const [T]>) -> bool {
        let Ok(to) = map_anew(self.context, buffer) else { return false };
        let mut to = to.cast::<T>();
        for part in parts {
            core::ptr::copy_nonoverlapping(part.cast::<T>(), to, part.len());
            to = to.add(part.len());
        }
        true
    }
    unsafe fn set(&self, made: &Made, data: &Data, vertices: Object, indices: Object) {
        let to = line(self.context);
        let [left, top] = data.at;
        let [right, bottom] = [left + data.size[0], top + data.size[1]];
        to.viewport(Some([0.0, 0.0, data.size[0], data.size[1], 0.0, 1.0]));
        let matrix = [
            [2.0 / (right - left), 0.0, 0.0, 0.0],
            [0.0, 2.0 / (top - bottom), 0.0, 0.0],
            [0.0, 0.0, 0.5, 0.0],
            [(right + left) / (left - right), (top + bottom) / (bottom - top), 0.5, 1.0],
        ];
        self.write(made.numbers.0, [&raw const matrix[..]].into_iter());
        to.layout(made.layout.0);
        to.vertices(vertices, size_of::<Vertex>() as u32);
        to.indices(indices);
        to.topology(TRIANGLES);
        (0..5).for_each(|kind| to.shader(kind, null_mut()));
        to.shader(VERTEX, made.vertex_shader.0);
        to.shader(PIXEL, made.pixel_shader.0);
        to.numbers(VERTEX, 0, made.numbers.0);
        to.sampler(PIXEL, 0, made.sampler.0);
        to.blending(made.blend.0, &[0.0; 4], u32::MAX);
        to.depth_state(made.depth.0, 0);
        to.sides(made.sides.0);
    }
    unsafe fn draw(&mut self, data: &Data) {
        // The window of the game is minimized.
        if data.size[0] <= 0.0 || data.size[1] <= 0.0 {
            return;
        }
        let device = self.device;
        let Some(vertices) = self.vertices.with_room(device, Kind::FrameVertices, size_of::<Vertex>(), data.vertex_count as usize, 5000) else { return };
        let Some(indices) = self.indices.with_room(device, Kind::FrameIndices, size_of::<u16>(), data.index_count as usize, 10000) else { return };
        let Some(made) = &self.made else { return };
        let lists = || data.lists.all()[..data.list_count as usize].iter().map(|&list| &*list);
        if !self.write(vertices, lists().map(|l| &raw const *l.vertices.all())) || !self.write(indices, lists().map(|l| &raw const *l.indices.all())) {
            return;
        }

        let before = line(self.context).bound();
        self.set(made, data, vertices, indices);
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
                        let to = line(self.context);
                        to.rectangle(Some(clip.map(|x| x as i32)));
                        to.view(PIXEL, 0, command.texture);
                        to.draw_indexed(command.count, 1, command.first_index + first_index, (command.first_vertex + first_vertex) as i32, 0);
                    }
                }
            }
            first_index += list.indices.all().len() as u32;
            first_vertex += list.vertices.all().len() as u32;
        }
        line(self.context).bind(before);
    }
}

fn with(what: impl FnOnce(&mut Windows)) {
    if let Some(windows) = WINDOWS.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        what(windows);
    }
}
/// # Safety
/// For all of these: only the thread that draws. The card stays until `xr_rs_windows_free`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_windows_new(device: Device1, context: Object, host: &Host) {
    Any(context).AddRef();
    let new = Windows { device, context, host: *host, made: None, vertices: Default::default(), indices: Default::default() };
    *WINDOWS.lock().unwrap_or_else(PoisonError::into_inner) = Some(new);
}
#[no_mangle]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C-unwind" fn xr_rs_windows_free() {
    with(|w| {
        w.forget();
        Any(w.context).Release();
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

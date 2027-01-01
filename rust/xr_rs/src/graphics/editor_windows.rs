//! What the windows of Dear ImGui (editor, timeline, those of scripts) are drawn from: the lists of triangles that the library makes in
//! C++, and the shaders for them. The graphics card's side is `gpu::dx11::editor_windows`.

pub(crate) use super::shader_compile::Blob;
use crate::gpu::api::{Answer, Object};
use core::ffi::{c_char, c_void};

/// `ImVector`
#[repr(C)]
pub(crate) struct Vector<T> {
    size: i32,
    capacity: i32,
    data: *const T,
}
impl<T> Vector<T> {
    pub(crate) fn all(&self) -> &[T] {
        // SAFETY: the library's own, which stays while it is drawn
        if self.size <= 0 { &[] } else { unsafe { core::slice::from_raw_parts(self.data, self.size as usize) } }
    }
}
/// `ImDrawVert`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub(crate) at: [f32; 2],
    pub(crate) texture: [f32; 2],
    pub(crate) color: u32,
}
/// `ImDrawCmd`
#[repr(C)]
pub struct Command {
    /// Left, top, right, bottom
    pub(crate) clip: [f32; 4],
    pub(crate) texture: Object,
    pub(crate) first_vertex: u32,
    pub(crate) first_index: u32,
    pub(crate) count: u32,
    /// `ImDrawCallback`: is called instead of drawing. -8: everything is to be set again
    pub(crate) callback: Option<unsafe extern "C-unwind" fn(*const List, *const Command)>,
    _data: *const c_void,
    _data_size: i32,
    _data_offset: i32,
}
/// `ImDrawList`, the begin of it
#[repr(C)]
pub struct List {
    pub(crate) commands: Vector<Command>,
    pub(crate) indices: Vector<u16>,
    pub(crate) vertices: Vector<Vertex>,
}
/// `ImDrawData`
#[repr(C)]
pub struct Data {
    _valid: bool,
    pub(crate) list_count: i32,
    pub(crate) index_count: i32,
    pub(crate) vertex_count: i32,
    pub(crate) lists: Vector<*const List>,
    pub(crate) at: [f32; 2],
    pub(crate) size: [f32; 2],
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

pub(crate) const VERTEX_SHADER: &str = "cbuffer vertexBuffer : register(b0) { float4x4 ProjectionMatrix; };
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
pub(crate) const PIXEL_SHADER: &str = "struct PS_INPUT { float4 pos : SV_POSITION; float4 col : COLOR0; float2 uv : TEXCOORD0; };
sampler sampler0;
Texture2D texture0;
float4 main(PS_INPUT input) : SV_Target { return input.col * texture0.Sample(sampler0, input.uv); }";

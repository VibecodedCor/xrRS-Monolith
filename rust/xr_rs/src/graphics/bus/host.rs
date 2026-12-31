//! What passes of mods need of the rest of the renderer and of the bus, and the graphics card.

pub use crate::gpu::dx11::card::Owned;
use crate::gpu::dx11::card::Card;
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{BufferDesc, Contents, SwapChain3, Texture2d, Texture2dDesc};
use crate::graphics::blenders::bus::Pass as Drawing;
use crate::graphics::made_pictures::Vertex;
use crate::math::half::from_half;
use crate::math::Vec4;
use core::ffi::{c_char, c_void, CStr};

pub type Text = *const c_char;
/// `ShaderBus::lane*`. They live as long as the game.
pub type Lane = *const c_void;

/// `XrRsBusNow`: Direct3D and the frame
#[repr(C)]
pub struct Now {
    pub card: Card,
    pub chain: SwapChain3,
    pub frame: u32,
    /// How many levels have been loaded
    pub epoch: u32,
    pub screen: [u32; 2],
    /// Seconds since the last frame
    pub time: f32,
    /// This is the picture for the scope, and it will be used
    pub second: u32,
    pub second_ready: u32,
    pub msaa: u32,
    /// Light can be blended
    pub blends_light: u32,
    pub(super) unused: u32,
}

/// `XrRsBusTarget`: `ShaderBus::target_spec`
#[repr(C)]
pub struct TargetSpec {
    pub id: Text,
    pub owner: Text,
    pub clear: Vec4,
    pub size: u32,
    pub fixed: [u32; 2],
    pub format: u32,
    pub history: u32,
    pub mips: u32,
    pub released: u32,
    pub generation: u32,
}
/// `XrRsBusWish`: `ShaderBus::pass_spec`. Texts that are not there are empty.
#[repr(C)]
pub struct PassSpec {
    pub id: Text,
    pub owner: Text,
    pub pixel: Text,
    pub compute: Text,
    pub outputs: [Text; OUTPUTS],
    pub pingpong: Text,
    pub indirect: Text,
    /// Names in the shader and pictures
    pub inputs: *const [Text; 2],
    pub rect: Vec4,
    pub input_count: u32,
    pub stage: u32,
    pub order: i32,
    pub output_count: u32,
    pub blend: u32,
    pub group: [u32; 2],
    pub grid: u32,
    pub grid_size: u32,
    pub grid_fixed: [u32; 2],
    pub indirect_row: u32,
    pub svp: u32,
    pub runs: u32,
    pub enabled: u32,
    pub released: u32,
    pub enables: u32,
}
impl PassSpec {
    /// # Safety
    /// They are strings.
    pub unsafe fn outputs(&self) -> impl Iterator<Item = &CStr> {
        self.outputs[..(self.output_count as usize).min(OUTPUTS)].iter().map(|&o| text(o))
    }
}
/// `ShaderBus::max_pass_outputs`, and as many targets can be bound here
pub const OUTPUTS: usize = 4;

/// `XrRsBusLane`: what the bus knows of a lane
#[repr(C)]
pub struct LaneNow {
    pub id: Text,
    pub owner: Text,
    pub rows: *const Vec4,
    pub row_count: u32,
    /// The kind of the last writer, and of the buffer
    pub kind: u32,
    pub buffer_kind: u32,
    /// Rows that were asked for, and those from the last update on
    pub buffer_rows: u32,
    pub buffer_bound: u32,
    pub buffer_gpu: u32,
    pub buffer_args: u32,
    pub changes: u32,
}
/// `ShaderBus::kind_uint`
pub const WHOLE: u32 = 1;

/// `XrRsBusRequest`: what a lane reads back
#[repr(C)]
pub struct Request {
    pub id: Text,
    /// The lane of the target or buffer that it reads from
    pub from: Text,
    pub source: u32,
    pub reduce: u32,
    pub size: [u32; 2],
    pub middle: [f32; 2],
    pub first: u32,
    pub count: u32,
    pub generation: u32,
    pub(super) unused: u32,
}

/// `XrRsBusPicture`: a target of the engine or one that was made here
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Picture {
    /// Null for those of the engine
    pub owner: *mut c_void,
    pub surface: Object,
    pub target: Object,
    pub written: Object,
    pub view: Object,
    pub texture: *mut c_void,
    pub size: [u32; 2],
    /// `D3DFORMAT`
    pub format: u32,
    pub(super) unused: u32,
}
impl Picture {
    const NONE: Self = {
        const NULL: *mut c_void = core::ptr::null_mut();
        Self { owner: NULL, surface: NULL, target: NULL, written: NULL, view: NULL, texture: NULL, size: [0; 2], format: 0, unused: 0 }
    };
}
/// Targets of the engine that passes of mods draw into or read
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Engine {
    Albedo,
    Light,
    Scene,
    Generic,
    Heat,
}

/// `XrRsBusStatus`: `ShaderBus::gpu_status`
#[repr(C)]
pub struct Status {
    pub state: u32,
    pub size: [u32; 2],
    pub bytes: u32,
    pub reason: Text,
}
/// `ShaderBus::gpu_state`
impl Status {
    pub const READY: u32 = 1;
    pub const FAILED: u32 = 2;
    pub const RELEASED: u32 = 3;
    pub const OFF: u32 = 4;

    pub fn only(state: u32) -> Self {
        Self { state, size: [0; 2], bytes: 0, reason: c"".as_ptr() }
    }
}

/// What passes ask of the rest of the engine: [`game`](super::game)
#[repr(C)]
pub struct Host {
    // The bus
    pub(super) lane: extern "C-unwind" fn(Lane, &mut LaneNow),
    /// Null if there is none
    pub(super) find_lane: extern "C-unwind" fn(Text) -> Lane,
    pub(super) request: extern "C-unwind" fn(Lane, &mut Request),
    pub(super) land: extern "C-unwind" fn(Lane, state: u32, frame: u32, values: *const Vec4, count: u32),
    pub(super) in_flight: extern "C-unwind" fn(Lane, count: u32),
    pub(super) status: extern "C-unwind" fn(id: Text, &Status),
    pub(super) time: extern "C-unwind" fn(id: Text, &Vec4, frame: u32),
    pub(super) say: extern "C-unwind" fn(Text),

    // Things by name
    /// The file of a shader. False if it is not there.
    pub(super) shader_file: extern "C-unwind" fn(name: Text, compute: bool, file: &mut [u8; 520]) -> bool,
    pub(super) engine: extern "C-unwind" fn(Engine, &mut Picture),
    pub(super) make_picture: extern "C-unwind" fn(name: Text, width: u32, height: u32, format: u32, written: bool, mips: bool, &mut Picture),
    pub(super) drop_picture: extern "C-unwind" fn(*mut c_void),
    /// The texture through which shaders see a buffer
    pub(super) make_alias: extern "C-unwind" fn(name: Text, texture: &mut *mut c_void) -> *mut c_void,
    pub(super) show: extern "C-unwind" fn(texture: *mut c_void, buffer: Object, view: Object),
    pub(super) show_surface: extern "C-unwind" fn(texture: *mut c_void, surface: Object),
    pub(super) drop_alias: extern "C-unwind" fn(*mut c_void),
    /// The name of a lane by its number, and of its texture, which may be empty. False after the last.
    pub(super) lane_texture: extern "C-unwind" fn(u32, id: &mut Text, name: &mut Text) -> bool,
    /// A texture that is loaded, or will be. Null if there is none. Goes with `drop_alias`.
    pub(super) find_texture: extern "C-unwind" fn(name: Text, texture: &mut *mut c_void) -> *mut c_void,
    /// What it shows now. It counts as used in this frame.
    pub(super) look: extern "C-unwind" fn(texture: *mut c_void, frame: u32) -> Object,
    pub(super) make_shader: extern "C-unwind" fn(&mut Drawing, name: Text) -> *mut c_void,
    pub(super) computes: extern "C-unwind" fn(shader: *mut c_void) -> bool,
    pub(super) drop_shader: extern "C-unwind" fn(*mut c_void),

    // Drawing
    pub(super) bound: extern "C-unwind" fn(&mut [Object; OUTPUTS + 1]),
    pub(super) set_target: extern "C-unwind" fn(which: u32, Object),
    pub(super) set_depth: extern "C-unwind" fn(Object),
    pub(super) unbind: extern "C-unwind" fn(texture: *mut c_void),
    pub(super) no_compute_pictures: extern "C-unwind" fn(),
    pub(super) compute_shader: extern "C-unwind" fn(shader: *mut c_void),
    pub(super) element: extern "C-unwind" fn(shader: *mut c_void, number: u32),
    /// `pass_time` of the shader
    pub(super) pass_time: extern "C-unwind" fn(&Vec4),
    pub(super) compute: extern "C-unwind" fn(x: u32, y: u32),
    pub(super) compute_from: extern "C-unwind" fn(buffer: Object, at: u32),
    /// Four corners, which later calls of `draw` use
    pub(super) corners: extern "C-unwind" fn(&[Vertex; 4]),
    pub(super) draw: extern "C-unwind" fn(),

}
const _: () = assert!(
    size_of::<Now>() == 64 && size_of::<TargetSpec>() == 64 && size_of::<PassSpec>() == 176 && size_of::<LaneNow>() == 56 && size_of::<Request>() == 56 && size_of::<Picture>() == 64
);
const _: () = assert!(size_of::<Status>() == 24 && size_of::<Host>() == 272);

impl Host {
    pub fn lane_now(&self, lane: Lane) -> LaneNow {
        let null = core::ptr::null();
        let mut out = LaneNow { id: null, owner: null, rows: core::ptr::null(), row_count: 0, kind: 0, buffer_kind: 0, buffer_rows: 0, buffer_bound: 0, buffer_gpu: 0, buffer_args: 0, changes: 0 };
        (self.lane)(lane, &mut out);
        out
    }
    pub fn lane_of(&self, id: &CStr) -> Option<LaneNow> {
        let lane = (self.find_lane)(id.as_ptr());
        (!lane.is_null()).then(|| self.lane_now(lane))
    }
    pub fn lane_texture(&self, i: u32) -> Option<(Text, Text)> {
        let (mut id, mut name) = (core::ptr::null(), core::ptr::null());
        (self.lane_texture)(i, &mut id, &mut name).then_some((id, name))
    }
    pub fn request_of(&self, lane: Lane) -> Request {
        let null = core::ptr::null();
        let mut out = Request { id: null, from: null, source: 0, reduce: 0, size: [0; 2], middle: [0.0; 2], first: 0, count: 0, generation: 0, unused: 0 };
        (self.request)(lane, &mut out);
        out
    }
    pub fn landed(&self, lane: Lane, state: u32, frame: u32, values: &[Vec4]) {
        (self.land)(lane, state, frame, values.as_ptr(), values.len() as u32);
    }
    pub fn set_status(&self, id: &CStr, status: &Status) {
        (self.status)(id.as_ptr(), status);
    }
    pub fn note_time(&self, id: &CStr, time: &Vec4, frame: u32) {
        (self.time)(id.as_ptr(), time, frame);
    }
    pub fn log(&self, parts: &[&[u8]]) {
        (self.say)(string(parts).as_ptr());
    }
    /// Its file if it is not there
    pub fn missing_shader(&self, name: &CStr, compute: bool) -> Option<Vec<u8>> {
        let mut file = [0; 520];
        let is_there = (self.shader_file)(name.as_ptr(), compute, &mut file);
        (!is_there).then(|| CStr::from_bytes_until_nul(&file).map_or(Vec::new(), |f| f.to_bytes().to_vec()))
    }
    pub fn engine(&self, which: Engine) -> Picture {
        let mut out = Picture::NONE;
        (self.engine)(which, &mut out);
        out
    }
    pub fn bound(&self) -> [Object; OUTPUTS + 1] {
        let mut out = [core::ptr::null_mut(); OUTPUTS + 1];
        (self.bound)(&mut out);
        out
    }
    /// Takes a texture away from all shaders, as it is written to next
    pub fn unbind(&self, texture: *mut c_void) {
        (self.unbind)(texture);
    }
    pub fn no_targets(&self) {
        (0..OUTPUTS as u32).for_each(|i| (self.set_target)(i, core::ptr::null_mut()));
    }
    /// # Safety
    /// So many of them, at any address
    pub unsafe fn read_halves(&self, to: *mut f32, from: *const u8, count: u32) {
        for i in 0..count as usize {
            to.add(i).write_unaligned(from_half(from.cast::<u16>().add(i).read_unaligned()));
        }
    }
}

/// A target that was made here
pub struct Made {
    host: &'static Host,
    pub is: Picture,
}
impl Made {
    pub fn new(host: &'static Host, name: &CStr, size: [u32; 2], format: u32, written: bool, mips: bool) -> Self {
        let mut is = Picture::NONE;
        (host.make_picture)(name.as_ptr(), size[0], size[1], format, written, mips, &mut is);
        Self { host, is }
    }
}
impl Drop for Made {
    fn drop(&mut self) {
        (self.host.drop_picture)(self.is.owner);
    }
}
/// The texture through which shaders see a buffer
pub struct Alias {
    host: &'static Host,
    owner: *mut c_void,
    pub texture: *mut c_void,
}
impl Alias {
    pub fn new(host: &'static Host, name: &CStr) -> Self {
        let mut texture = core::ptr::null_mut();
        let owner = (host.make_alias)(name.as_ptr(), &mut texture);
        Self { host, owner, texture }
    }
    pub fn show(&self, buffer: Object, view: Object) {
        (self.host.show)(self.texture, buffer, view);
    }
    pub fn show_surface(&self, surface: Object) {
        (self.host.show_surface)(self.texture, surface);
    }
    pub fn show_nothing(&self) {
        self.show(core::ptr::null_mut(), core::ptr::null_mut());
    }
}
impl Drop for Alias {
    fn drop(&mut self) {
        (self.host.drop_alias)(self.owner);
    }
}
/// A texture whose surface another one shows
pub struct Shown(Alias);
impl Shown {
    pub fn new(host: &'static Host, name: &CStr) -> Option<Self> {
        let mut texture = core::ptr::null_mut();
        let owner = (host.find_texture)(name.as_ptr(), &mut texture);
        (!owner.is_null()).then(|| Self(Alias { host, owner, texture }))
    }
    pub fn look(&self, frame: u32) -> Object {
        (self.0.host.look)(self.0.texture, frame)
    }
}
pub struct Shader {
    host: &'static Host,
    pub is: *mut c_void,
}
impl Shader {
    pub fn new(host: &'static Host, drawing: &mut Drawing, name: &CStr) -> Self {
        Self { host, is: (host.make_shader)(drawing, name.as_ptr()) }
    }
    pub fn computes(&self) -> bool {
        (self.host.computes)(self.is)
    }
}
impl Drop for Shader {
    fn drop(&mut self) {
        (self.host.drop_shader)(self.is);
    }
}

/// `DXGI_ERROR_WAS_STILL_DRAWING`
const STILL_DRAWING: i32 = 0x887A_000A_u32 as i32;
/// What reading a copy gives
pub enum Read {
    NotYet,
    Lost,
    There(Contents),
}
const NULL: Object = core::ptr::null_mut();

// All objects are alive: those of the engine are asked for right before, the others are owned here.
impl Now {
    pub fn copy(&self, to: Object, from: Object) {
        unsafe { (self.card.functions().CopyResource)(self.card.context, to, from) }
    }
    /// Left, top, front, right, bottom, back
    pub fn copy_part(&self, to: Object, from: Object, part: &[u32; 6]) {
        unsafe { (self.card.functions().CopySubresourceRegion)(self.card.context, to, 0, 0, 0, 0, from, 0, part) }
    }
    pub fn make_mips(&self, view: Object) {
        unsafe { (self.card.functions().GenerateMips)(self.card.context, view) }
    }
    pub fn clear_written(&self, view: Object) {
        unsafe { (self.card.functions().ClearUnorderedAccessViewUint)(self.card.context, view, &[0; 4]) }
    }
    pub fn upload(&self, buffer: Object, rows: &[Vec4]) {
        let part = [0, 0, 0, size_of_val(rows) as u32, 1, 1];
        unsafe { (self.card.functions().UpdateSubresource)(self.card.context, buffer, 0, &part, rows.as_ptr().cast(), 0, 0) }
    }
    /// Where a compute shader writes to
    pub fn set_written(&self, place: u32, view: Object) {
        unsafe { (self.card.functions().CSSetUnorderedAccessViews)(self.card.context, place, 1, &view, core::ptr::null()) }
    }
    /// Left, top, width, height, and the range of depths. None at all if nothing was set
    pub fn viewport(&self) -> (u32, [f32; 6]) {
        let (mut count, mut v) = (1u32, [0.0f32; 6]);
        unsafe { (self.card.functions().RSGetViewports)(self.card.context, (&raw mut count).cast(), (&raw mut v).cast()) }
        (count, v)
    }
    /// Memory to read from, if the graphics card is done with it
    pub fn map(&self, copy: Object) -> Read {
        const READ: u32 = 1;
        const DO_NOT_WAIT: u32 = 0x10_0000;
        let mut to = Contents { data: core::ptr::null(), row: 0, slice: 0 };
        match unsafe { (self.card.functions().Map)(self.card.context, copy, 0, READ, DO_NOT_WAIT, (&raw mut to).cast()) } {
            STILL_DRAWING => Read::NotYet,
            failed if failed < 0 => Read::Lost,
            _ => Read::There(to),
        }
    }
    pub fn unmap(&self, copy: Object) {
        unsafe { (self.card.functions().Unmap)(self.card.context, copy, 0) }
    }
    pub fn describe(&self, picture: Object) -> Texture2dDesc {
        let mut desc = Texture2dDesc::default();
        unsafe { Texture2d(picture).GetDesc(&mut desc) };
        desc
    }
    pub fn make_buffer(&self, desc: &BufferDesc) -> Option<Owned> {
        Owned::make(|to| unsafe { self.card.device.CreateBuffer(desc, core::ptr::null(), to) })
    }
    pub fn make_texture(&self, desc: &Texture2dDesc) -> Option<Owned> {
        Owned::make(|to| unsafe { self.card.device.CreateTexture2D(desc, core::ptr::null(), to) })
    }
    /// The picture that is shown next
    pub fn screen_picture(&self) -> Option<Owned> {
        use crate::gpu::dx11::objects::id::TEXTURE_2D;
        Owned::make(|to| unsafe { self.chain.GetBuffer(0, &TEXTURE_2D, to) })
    }
}
pub const NOTHING: Object = NULL;

/// # Safety
/// It must be a string.
pub unsafe fn text<'a>(s: Text) -> &'a CStr {
    CStr::from_ptr(s)
}
/// Texts of the engine in a row, for the engine
pub fn string(parts: &[&[u8]]) -> std::ffi::CString {
    std::ffi::CString::new(parts.concat()).unwrap_or_default()
}

//! What the sky, rain, lightning, the interface, grass, marks on walls and fog are drawn with: buffers that are filled anew in each
//! frame, shaders and pictures by their names, and the few settings that these need.
//!
//! X-Ray had a class of C++ for each of them (`dx*Render`). All of it goes to [`Renderer`] and to [`textures`], but through a
//! [`Painter`]: a table of functions, so that what is drawn can be compared without a graphics card.
//!
//! X-Ray engine source code by GSC Game World, for non-commercial use only.

use super::backend::{Renderer, State, Stencil, Transform};
use super::shader_make::{xr_rs_shader_vertices, Element11, Element9};
use super::engine::engine;
use super::library::{xr_rs_shader_effect, xr_rs_shader_get};
use super::shaders::{xr_rs_shader_drop, Shader, Stage};
use super::textures::{self, xr_rs_texture_drop, xr_rs_texture_get, Texture};
use crate::gpu::dx11::binding::{self, xr_rs_layouts_delete, xr_rs_layouts_forget, xr_rs_layouts_new, Draw, Layouts};
use crate::gpu::dx11::context::Object;
use crate::math::random::Shared;
use crate::math::{Matrix, Vec2, Vec4};
use core::ffi::{c_char, c_void, CStr};
use core::mem::ManuallyDrop;
use core::ptr::{null, null_mut, NonNull};
use core::sync::atomic::{
    AtomicPtr,
    Ordering::{Acquire, Release},
};

/// What the vertices are like that are written anew in each frame, and whether they come with indices
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stream {
    /// On the screen or in the world, without indices
    Screen,
    World,
    /// The same in fours, each of which are two triangles
    ScreenQuads,
    WorldQuads,
    /// In the world, with indices
    Models,
    Sky,
    Clouds,
    /// Lines of one colour each, with indices
    Lines,
}
/// Primitives of DirectX 9
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Lines = 2,
    LineStrip = 3,
    Triangles = 4,
    TriangleStrip = 5,
}
/// Where in depth something is drawn
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Range {
    All,
    Near,
    /// Behind everything else
    Far,
}

/// `FVF::TL`: on the screen
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OnScreen {
    pub p: Vec4,
    pub color: u32,
    pub uv: Vec2,
}

/// `XrRsPainter`. With the graphics card this is [`REAL`].
#[repr(C)]
pub struct Painter {
    /// Room for so many vertices of a stream. `first`: the number of the first one there. It is slow to read: only write there.
    vertices: unsafe extern "C-unwind" fn(Stream, count: u32, first: &mut u32) -> *mut u8,
    vertices_done: unsafe extern "C-unwind" fn(Stream, count: u32),
    indices: unsafe extern "C-unwind" fn(count: u32, first: &mut u32) -> *mut u16,
    indices_done: unsafe extern "C-unwind" fn(count: u32),
    /// `vertices`: how many. Of a stream without indices `first_index` says nothing.
    draw: unsafe extern "C-unwind" fn(Stream, Shape, first: u32, vertices: u32, first_index: u32, shapes: u32),
    shader: unsafe extern "C-unwind" fn(*mut Shader, element: u32),
    /// Instead of those of the shader. They are only bound if it is another list than the last one, by its address.
    pictures: unsafe extern "C-unwind" fn(list: *const Stage, count: u32),
    transform: unsafe extern "C-unwind" fn(Transform, &Matrix),
    state: unsafe extern "C-unwind" fn(State, u32),
    number: unsafe extern "C-unwind" fn(name: *const c_char, &Vec4),
    range: unsafe extern "C-unwind" fn(Range),
    /// The texture that the shader has first
    picture_now: unsafe extern "C-unwind" fn() -> *mut Texture,

    /// Counted for the caller. The texture may be null.
    make_shader: unsafe extern "C-unwind" fn(name: *const c_char, texture: *const c_char) -> *mut Shader,
    /// One of the renderer's own: `RenderEffect`
    make_effect: unsafe extern "C-unwind" fn(effect: u32, name: *const c_char) -> *mut Shader,
    hold_shader: unsafe extern "C-unwind" fn(*mut Shader),
    drop_shader: unsafe extern "C-unwind" fn(*mut Shader),
    /// Whether it draws the same if it is set later: its pictures are there, and none of them is a film
    can_wait: unsafe extern "C-unwind" fn(*mut Shader) -> bool,
    /// Counted for the caller. Null for the name `null`. `stays`: it is never unloaded because nobody shows it.
    make_texture: unsafe extern "C-unwind" fn(name: *const c_char, stays: bool) -> *mut Texture,
    hold_texture: unsafe extern "C-unwind" fn(*mut Texture),
    drop_texture: unsafe extern "C-unwind" fn(*mut Texture),
    /// `to` shows what `from` shows, or nothing
    share: unsafe extern "C-unwind" fn(to: *mut Texture, from: *mut Texture),
    /// Only what is in here is drawn: left, top, right, bottom. Nothing: all is
    rectangle: unsafe extern "C-unwind" fn(Option<&[i32; 4]>),
    /// Draws to the window itself, and with its depth
    window: unsafe extern "C-unwind" fn(with_depth: bool),
    /// What is drawn to becomes black.
    clear: unsafe extern "C-unwind" fn(),
    no_stencil: unsafe extern "C-unwind" fn(),
    /// The one that the shader has first. Null if there is none
    first_picture: unsafe extern "C-unwind" fn(*mut Shader) -> *mut Texture,
    size: unsafe extern "C-unwind" fn(*mut Texture, &mut [u32; 2]),
    /// `::Random`
    random: *const Shared,
}
const _: () = assert!(size_of::<Painter>() == 224);
// SAFETY: functions, and the generator that all threads draw from
unsafe impl Sync for Painter {}

/// `CRender::rmNormal` and the like, of C++
static RANGE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static PAINTER: AtomicPtr<Painter> = AtomicPtr::new(null_mut());

/// Whether the player has the blood of Screen Space Shaders
pub fn wants_blood() -> bool {
    engine().options().ssfx.blood
}
/// What textures need of the engine: for fog, and the films of the interface. Not for those who are watched
pub fn texture_host() -> &'static textures::Host {
    (engine().textures)()
}

/// The one that draws
fn painter() -> &'static Painter {
    // SAFETY: null, or one that was given for good
    unsafe { &*PAINTER.load(Acquire) }
}

// ---- for those who draw ----------------------------------------------------------------------
// SAFETY of all: only the thread that draws, while it draws. The making of shaders and textures: any thread.

/// Vertices or indices that are written from the front. Whoever asked for them makes sure that everything fits.
pub struct Out<T>(pub *mut T);
impl<T> Out<T> {
    /// # Safety
    /// There is room for one more.
    #[inline(always)]
    pub unsafe fn put(&mut self, value: T) {
        self.0.write_unaligned(value);
        self.0 = self.0.add(1);
    }
}

impl Stream {
    /// Room for `count` vertices, and the number of the first one
    pub fn room<T>(self, count: u32) -> (Out<T>, u32) {
        let mut first = 0;
        debug_assert_eq!(size_of::<T>() % self.format().stride as usize, 0);
        let to = unsafe { (painter().vertices)(self, count, &mut first) };
        (Out(to.cast()), first)
    }
    pub fn done(self, count: u32) {
        unsafe { (painter().vertices_done)(self, count) };
    }
    pub fn draw(self, shape: Shape, first: u32, vertices: u32, first_index: u32, shapes: u32) {
        unsafe { (painter().draw)(self, shape, first, vertices, first_index, shapes) };
    }
    /// Two triangles for each four vertices from `first` on
    pub fn quads(self, first: u32, count: u32) {
        self.draw(Shape::Triangles, first, count * 4, 0, count * 2);
    }
}
/// Room for `count` indices, and where the first one is
pub fn indices(count: u32) -> (Out<u16>, u32) {
    let mut first = 0;
    let to = unsafe { (painter().indices)(count, &mut first) };
    (Out(to), first)
}
pub fn indices_done(count: u32) {
    unsafe { (painter().indices_done)(count) };
}
pub fn world(m: &Matrix) {
    transform(Transform::World, m);
}
pub fn transform(which: Transform, m: &Matrix) {
    unsafe { (painter().transform)(which, m) };
}
pub fn state(what: State, to: u32) {
    unsafe { (painter().state)(what, to) };
}
/// Nothing happens if the shaders in use do not have it.
pub fn number(name: &CStr, v: &Vec4) {
    unsafe { (painter().number)(name.as_ptr(), v) };
}
pub fn range(range: Range) {
    unsafe { (painter().range)(range) };
}
pub fn pictures(list: &[ManuallyDrop<Stage>]) {
    unsafe { (painter().pictures)(list.as_ptr().cast(), list.len() as u32) };
}
/// Null if nothing is bound there
pub fn picture_now() -> *mut Texture {
    unsafe { (painter().picture_now)() }
}
/// Only what is in here is drawn, also with the next shaders. Nothing: all is
pub fn rectangle(to: Option<&[i32; 4]>) {
    unsafe { (painter().rectangle)(to) };
    state(State::KeepRectangle, if to.is_some() { 1 } else { 2 });
}
/// Draws to the window itself, and with its depth
pub fn window(with_depth: bool) {
    unsafe { (painter().window)(with_depth) };
}
/// What is drawn to becomes black.
pub fn clear() {
    unsafe { (painter().clear)() };
}
pub fn no_stencil() {
    unsafe { (painter().no_stencil)() };
}
/// # Safety
/// A living shader
pub unsafe fn first_picture(shader: *mut Shader) -> *mut Texture {
    (painter().first_picture)(shader)
}
/// 0 for null
/// # Safety
/// A living texture or null
pub unsafe fn size(texture: *mut Texture) -> [u32; 2] {
    let mut size = [0; 2];
    if !texture.is_null() {
        (painter().size)(texture, &mut size);
    }
    size
}
/// Uses this shader, which somebody else has. Nothing happens with null.
/// # Safety
/// A living one or null
pub unsafe fn shader(shader: *mut Shader) {
    if !shader.is_null() {
        (painter().shader)(shader, 0);
    }
}
pub fn random() -> &'static Shared {
    unsafe { &*painter().random }
}

/// A shader that is held
#[repr(transparent)]
#[derive(Debug, PartialEq)]
pub struct ShaderRef(NonNull<Shader>);
// SAFETY: counted with atomics
unsafe impl Send for ShaderRef {}
unsafe impl Sync for ShaderRef {}
impl ShaderRef {
    pub fn make(name: &CStr, texture: &CStr) -> Option<Self> {
        Self::make_with(name, Some(texture))
    }
    pub fn make_with(name: &CStr, texture: Option<&CStr>) -> Option<Self> {
        NonNull::new(unsafe { (painter().make_shader)(name.as_ptr(), texture.map_or(null(), CStr::as_ptr)) }).map(Self)
    }
    /// `effect`: of `RenderEffect`
    pub fn effect(effect: u32, name: &CStr) -> Option<Self> {
        NonNull::new(unsafe { (painter().make_effect)(effect, name.as_ptr()) }).map(Self)
    }
    /// One that somebody else has
    /// # Safety
    /// A living one or null
    pub unsafe fn hold(shader: *mut Shader) -> Option<Self> {
        let shader = NonNull::new(shader)?;
        (painter().hold_shader)(shader.as_ptr());
        Some(Self(shader))
    }
    /// Its count goes to the caller, for [`taken`](Self::taken)
    pub fn give(self) -> *mut Shader {
        core::mem::ManuallyDrop::new(self).address()
    }
    /// # Safety
    /// Null, or one that is counted for the caller
    pub unsafe fn taken(shader: *mut Shader) -> Option<Self> {
        NonNull::new(shader).map(Self)
    }
    /// Uses it, with the element of this number
    pub fn set(&self, element: u32) {
        unsafe { (painter().shader)(self.0.as_ptr(), element) };
    }
    pub fn can_wait(&self) -> bool {
        unsafe { (painter().can_wait)(self.0.as_ptr()) }
    }
    pub fn address(&self) -> *mut Shader {
        self.0.as_ptr()
    }
    /// For somebody who drops it with `xr_rs_painter_drop_shader`
    pub fn into_address(self) -> *mut Shader {
        core::mem::ManuallyDrop::new(self).address()
    }
}
impl Clone for ShaderRef {
    fn clone(&self) -> Self {
        unsafe { (painter().hold_shader)(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for ShaderRef {
    fn drop(&mut self) {
        unsafe { (painter().drop_shader)(self.0.as_ptr()) };
    }
}

/// A texture that is held
#[repr(transparent)]
#[derive(Debug, PartialEq)]
pub struct TextureRef(NonNull<Texture>);
// SAFETY: counted with atomics
unsafe impl Send for TextureRef {}
unsafe impl Sync for TextureRef {}
impl TextureRef {
    /// `stays`: it is never unloaded because nobody shows it.
    pub fn make(name: &CStr, stays: bool) -> Option<Self> {
        NonNull::new(unsafe { (painter().make_texture)(name.as_ptr(), stays) }).map(Self)
    }
    /// It is loaded when this comes back, and stays.
    pub(super) fn make_now(name: &CStr) -> Option<Self> {
        // SAFETY: the engine is there, and the count goes to this.
        unsafe { Self::taken(super::textures::acquire((super::engine::engine().textures)(), name).give()) }
    }
    pub fn address(&self) -> *mut Texture {
        self.0.as_ptr()
    }
    /// Its count goes to the caller, for [`taken`](Self::taken)
    pub fn give(self) -> *mut Texture {
        core::mem::ManuallyDrop::new(self).address()
    }
    /// # Safety
    /// Null, or one that is counted for the caller
    pub unsafe fn taken(texture: *mut Texture) -> Option<Self> {
        NonNull::new(texture).map(Self)
    }
    /// It shows what the other one shows, or nothing.
    pub fn show(&self, what: Option<&TextureRef>) {
        unsafe { (painter().share)(self.address(), address_of(what)) };
    }
}
/// Null for none
pub fn address_of(texture: Option<&TextureRef>) -> *mut Texture {
    texture.map_or(null_mut(), TextureRef::address)
}
impl Clone for TextureRef {
    fn clone(&self) -> Self {
        unsafe { (painter().hold_texture)(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for TextureRef {
    fn drop(&mut self) {
        unsafe { (painter().drop_texture)(self.0.as_ptr()) };
    }
}

// ---- vertices --------------------------------------------------------------------------------

/// How vertices lie in memory. The graphics card needs it anew for each kind of vertex shader that reads them.
pub struct Format {
    elements: &'static [Element9],
    pub stride: u32,
    layouts: AtomicPtr<Layouts>,
}
impl Format {
    pub const fn new(elements: &'static [Element9], stride: u32) -> Self {
        Format { elements, stride, layouts: AtomicPtr::new(null_mut()) }
    }
    /// For the one thread that draws
    pub fn layouts(&self) -> *mut Layouts {
        let there = self.layouts.load(Acquire);
        if !there.is_null() {
            return there;
        }
        let mut all = Vec::with_capacity(self.elements.len());
        // SAFETY: there is room for all. They stay for good, as the layouts need.
        let made = unsafe {
            xr_rs_shader_vertices(self.elements.as_ptr(), self.elements.len() as u32, all.as_mut_ptr());
            all.set_len(self.elements.len());
            let all: &'static [Element11] = all.leak();
            xr_rs_layouts_new(all.as_ptr().cast(), all.len() as u32)
        };
        self.layouts.store(made, Release);
        made
    }
}

// D3DDECLUSAGE_ and D3DDECLTYPE_
pub const POSITION: u8 = 0;
pub const TEXCOORD: u8 = 5;
pub const POSITION_ON_SCREEN: u8 = 9;
pub const COLOR: u8 = 10;
pub const FLOAT2: u8 = 1;
pub const FLOAT3: u8 = 2;
pub const FLOAT4: u8 = 3;
pub const BYTES: u8 = 4;
pub const SHORT4: u8 = 7;

/// `FVF::TL`, `FVF::LIT`, and the same with two directions or two colours
static ON_SCREEN: Format =
    Format::new(&[Element9::new(0, FLOAT4, POSITION_ON_SCREEN, 0), Element9::new(16, BYTES, COLOR, 0), Element9::new(20, FLOAT2, TEXCOORD, 0)], 28);
static IN_WORLD: Format = Format::new(&[Element9::new(0, FLOAT3, POSITION, 0), Element9::new(12, BYTES, COLOR, 0), Element9::new(16, FLOAT2, TEXCOORD, 0)], 24);
static OF_SKY: Format = Format::new(
    &[Element9::new(0, FLOAT3, POSITION, 0), Element9::new(12, BYTES, COLOR, 0), Element9::new(16, FLOAT3, TEXCOORD, 0), Element9::new(28, FLOAT3, TEXCOORD, 1)],
    40,
);
static OF_CLOUDS: Format = Format::new(&[Element9::new(0, FLOAT3, POSITION, 0), Element9::new(12, BYTES, COLOR, 0), Element9::new(16, BYTES, COLOR, 1)], 20);
/// `FVF::L`
static OF_LINES: Format = Format::new(&[Element9::new(0, FLOAT3, POSITION, 0), Element9::new(12, BYTES, COLOR, 0)], 16);
/// All there are: those of grass and fog too
static FORMATS: [&Format; 9] =
    [&OF_LINES, &ON_SCREEN, &IN_WORLD, &OF_SKY, &OF_CLOUDS, &super::detail_model::WHOLE, &super::detail_model::IN_ARRAY, &super::fog::host::PLACES, &super::fog::host::PLACES_AND_CELLS];

impl Stream {
    pub fn format(self) -> &'static Format {
        match self {
            Stream::Screen | Stream::ScreenQuads => &ON_SCREEN,
            Stream::World | Stream::WorldQuads | Stream::Models => &IN_WORLD,
            Stream::Sky => &OF_SKY,
            Stream::Clouds => &OF_CLOUDS,
            Stream::Lines => &OF_LINES,
        }
    }
}

// ---- with the graphics card ------------------------------------------------------------------

mod real {
    use super::*;

    pub unsafe extern "C-unwind" fn vertices(stream: Stream, count: u32, first: &mut u32) -> *mut u8 {
        Renderer::game().fill(count, stream.format().stride, first)
    }
    pub unsafe extern "C-unwind" fn vertices_done(stream: Stream, count: u32) {
        Renderer::game().filled(count, stream.format().stride);
    }
    pub unsafe extern "C-unwind" fn indices(count: u32, first: &mut u32) -> *mut u16 {
        Renderer::game().fill(count, 0, first).cast()
    }
    pub unsafe extern "C-unwind" fn indices_done(count: u32) {
        Renderer::game().filled(count, 0);
    }
    pub unsafe extern "C-unwind" fn draw(stream: Stream, shape: Shape, first: u32, vertices: u32, first_index: u32, shapes: u32) {
        let r = Renderer::game();
        let (how, start, base) = match stream {
            Stream::Screen | Stream::World => (binding::PLAIN, first, 0),
            Stream::ScreenQuads | Stream::WorldQuads => (binding::INDEXED, 0, first as i32),
            Stream::Models | Stream::Sky | Stream::Clouds | Stream::Lines => (binding::INDEXED, first_index, first as i32),
        };
        r.frame_vertices(stream.format().layouts(), stream.format().stride, matches!(stream, Stream::ScreenQuads | Stream::WorldQuads));
        let what = Draw { how, primitive: shape as u32, primitives: shapes, start, base, instances: 0, first_instance: 0 };
        r.draw(vertices, &what);
    }
    pub unsafe extern "C-unwind" fn shader(shader: *mut Shader, element: u32) {
        if let Some(element) = (*shader).element(element).as_ref() {
            Renderer::game().element(element, 0);
        }
    }
    pub unsafe extern "C-unwind" fn pictures(list: *const Stage, count: u32) {
        Renderer::game().texture_records(list.cast(), list.cast(), count);
    }
    pub unsafe extern "C-unwind" fn transform(which: Transform, m: &Matrix) {
        Renderer::game().transform(which, m);
    }
    pub unsafe extern "C-unwind" fn state(what: State, to: u32) {
        Renderer::game().state(what, to);
    }
    pub unsafe extern "C-unwind" fn number(name: *const c_char, v: &Vec4) {
        let r = Renderer::game();
        r.row(r.named(CStr::from_ptr(name)), &[v.x, v.y, v.z, v.w]);
    }
    pub unsafe extern "C-unwind" fn range(range: Range) {
        // SAFETY: C++ gave this function before anything was drawn.
        core::mem::transmute::<*mut c_void, unsafe extern "C-unwind" fn(Range)>(RANGE.load(Acquire))(range);
    }
    pub unsafe extern "C-unwind" fn picture_now() -> *mut Texture {
        Renderer::game().texture(0)
    }
    pub unsafe extern "C-unwind" fn make_shader(name: *const c_char, texture: *const c_char) -> *mut Shader {
        xr_rs_shader_get(name, texture)
    }
    pub unsafe extern "C-unwind" fn make_effect(effect: u32, _name: *const c_char) -> *mut Shader {
        xr_rs_shader_effect(effect, -1, null())
    }
    pub unsafe extern "C-unwind" fn hold_shader(shader: *mut Shader) {
        (*shader).hold();
    }
    pub unsafe extern "C-unwind" fn drop_shader(shader: *mut Shader) {
        xr_rs_shader_drop(shader);
    }
    pub unsafe extern "C-unwind" fn can_wait(shader: *mut Shader) -> bool {
        // A texture that is not loaded, or a film, does something each time it is set. Without a first one the size of the texture
        // is that of an older one.
        let Some(pass) = (*shader).element(0).as_ref().and_then(|e| e.pass(0).as_ref()) else { return false };
        let Some(list) = pass.textures().as_ref() else { return false };
        let all = list.all();
        all.iter().all(|s| s.texture().as_ref().is_some_and(|t| t.is_plain_picture())) && all.iter().any(|s| s.place() == 0)
    }
    pub unsafe extern "C-unwind" fn make_texture(name: *const c_char, stays: bool) -> *mut Texture {
        let texture = xr_rs_texture_get((engine().textures)(), name);
        if let Some(texture) = texture.as_mut().filter(|_| stays) {
            texture.keep();
        }
        texture
    }
    pub unsafe extern "C-unwind" fn hold_texture(texture: *mut Texture) {
        (*texture).hold();
    }
    pub unsafe extern "C-unwind" fn drop_texture(texture: *mut Texture) {
        xr_rs_texture_drop(texture);
    }
    pub unsafe extern "C-unwind" fn rectangle(to: Option<&[i32; 4]>) {
        Renderer::game().rectangle(to);
    }
    pub unsafe extern "C-unwind" fn window(with_depth: bool) {
        Renderer::game().window(with_depth);
    }
    pub unsafe extern "C-unwind" fn clear() {
        Renderer::game().clear([0.0; 4]);
    }
    pub unsafe extern "C-unwind" fn no_stencil() {
        Renderer::game().stencil(&Stencil::OFF);
    }
    pub unsafe extern "C-unwind" fn first_picture(shader: *mut Shader) -> *mut Texture {
        let pass = (*shader).element(0).as_ref().and_then(|e| e.pass(0).as_ref());
        let list = pass.and_then(|p| p.textures().as_ref());
        list.and_then(|l| l.all().iter().rfind(|s| s.place() == 0)).map_or(null_mut(), |s| s.texture())
    }
    pub unsafe extern "C-unwind" fn size(texture: *mut Texture, size: &mut [u32; 2]) {
        textures::xr_rs_texture_size(&mut *texture, size);
    }
    pub unsafe extern "C-unwind" fn share(to: *mut Texture, from: *mut Texture) {
        let host = (engine().textures)();
        let shown = if from.is_null() { null_mut() } else { textures::xr_rs_texture_picture(host, &mut *from) };
        textures::xr_rs_texture_show(host, &mut *to, shown);
        if !shown.is_null() {
            crate::gpu::dx11::objects::Any(shown).Release();
        }
    }
}

// ---- C interface, only for rigs: xr_rs_painter.h of oracle/common/last_layers.sh ----

/// Before anything is drawn. Both stay.
#[no_mangle]
pub extern "C" fn xr_rs_painter_engine(range: unsafe extern "C-unwind" fn(Range), random: *const Shared) {
    RANGE.store(range as *mut c_void, Release);
    let table = Painter {
        vertices: real::vertices,
        vertices_done: real::vertices_done,
        indices: real::indices,
        indices_done: real::indices_done,
        draw: real::draw,
        shader: real::shader,
        pictures: real::pictures,
        transform: real::transform,
        state: real::state,
        number: real::number,
        range: real::range,
        picture_now: real::picture_now,
        make_shader: real::make_shader,
        make_effect: real::make_effect,
        hold_shader: real::hold_shader,
        drop_shader: real::drop_shader,
        can_wait: real::can_wait,
        make_texture: real::make_texture,
        hold_texture: real::hold_texture,
        drop_texture: real::drop_texture,
        share: real::share,
        rectangle: real::rectangle,
        window: real::window,
        clear: real::clear,
        no_stencil: real::no_stencil,
        first_picture: real::first_picture,
        size: real::size,
        random,
    };
    PAINTER.store(Box::leak(Box::new(table)), Release);
}
/// A signature of vertex shaders goes: also what the graphics card made for it
/// # Safety
/// Nothing is drawn now.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_painter_forget_signature(signature: Object) {
    for format in FORMATS.iter().chain(&super::renderer::FORMATS) {
        if let Some(layouts) = format.layouts.load(Acquire).as_mut() {
            xr_rs_layouts_forget(layouts, signature);
        }
    }
}
/// The device goes.
/// # Safety
/// Nothing is drawn now.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_painter_device_goes() {
    for format in FORMATS.iter().chain(&super::renderer::FORMATS) {
        xr_rs_layouts_delete(format.layouts.swap(null_mut(), Release));
    }
}
/// Those of the engine who keep a shader or a texture count it here.
/// # Safety
/// A living one
#[no_mangle]
pub unsafe extern "C" fn xr_rs_painter_hold_shader(shader: *mut Shader) {
    (painter().hold_shader)(shader);
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_painter_drop_shader(shader: *mut Shader) {
    (painter().drop_shader)(shader);
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// Another one, which writes down what is drawn. For comparisons outside the game (`rust/xr_rs/oracle`)
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_painter_watched(painter: &'static Painter) {
    PAINTER.store((&raw const *painter).cast_mut(), Release);
}

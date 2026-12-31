//! What volumes of fog use of the rest: the things and lamps near them ([`crate::physics::owned::fog`]), and textures,
//! shaders and the graphics card.

use super::numbers::{Lamp, Vertex};
use crate::gpu::dx11::card::{Card, Owned};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::binding::{self, Draw};
use crate::gpu::dx11::buffers::{xr_rs_buffers_make, Kind};
use crate::graphics::backend::{Renderer, Transform};
use crate::graphics::blenders::effects::Effect;
use crate::graphics::painter::{self, Format, Range, ShaderRef, Shape as Primitive, TextureRef, FLOAT3, POSITION, TEXCOORD};
use crate::graphics::passes::canvas::Target as Scene;
use crate::graphics::shader_make::Element9;
use crate::graphics::shaders::{self, Stage};
use crate::graphics::target::{self, Wish};
use crate::graphics::targets::{Kept, MoreTarget};
use crate::graphics::textures;
use crate::math::{Matrix, Vec3, Vec4};
use core::ffi::{c_char, c_void, CStr};
use core::mem::MaybeUninit;
use core::ptr::null_mut;
use std::sync::OnceLock;

type Text = *const c_char;
type Thing = *mut c_void;

/// `XrRsFogNow`: Direct3D, the camera and the weather
#[repr(C)]
pub struct Now {
    pub card: Card,
    pub view: Matrix,
    pub projection: Matrix,
    pub sky: Vec3,
    pub ambient: Vec3,
    pub near: f32,
    pub far: f32,
    /// Seconds since the start of the game
    pub time: f32,
    pub screen: [u32; 2],
    /// The scene is drawn with MSAA
    pub msaa: u32,
    /// Null while volumes are made
    pub kept: *mut Kept,
    /// The depth of the scene without MSAA
    pub screen_depth: Object,
}
/// `XrRsFogBody`: a part of a thing or person, with so many of the boxes
#[repr(C)]
pub struct Body {
    pub center: Vec3,
    pub turn: Vec3,
    pub flow: Vec3,
    pub boxes: u32,
}
/// `XrRsFogBox`
#[repr(C)]
pub struct Shape {
    pub place: Matrix,
    pub size: Vec3,
}
/// `XrRsFogBodies`
#[repr(C)]
pub struct Bodies {
    bodies: *const Body,
    boxes: *const Shape,
    body_count: u32,
    box_count: u32,
}
impl Bodies {
    pub(crate) fn of(bodies: &[Body], boxes: &[Shape]) -> Bodies {
        Bodies { bodies: bodies.as_ptr(), boxes: boxes.as_ptr(), body_count: bodies.len() as u32, box_count: boxes.len() as u32 }
    }
}

/// Those that stir the fog at a place, until the next call
pub type BodiesNear = extern "C-unwind" fn(center: &Vec3, size: &Vec3, &mut Bodies);

/// `XrRsFogWorld`: what is near a volume, and what C++ has for making targets
#[repr(C)]
#[derive(Clone, Copy)]
pub struct World {
    pub bodies: BodiesNear,
    /// Those that are not fixed to the level
    pub lamps: extern "C-unwind" fn(center: &Vec3, size: &Vec3, count: &mut u32) -> *const Lamp,
    /// Between 0 and 1
    pub chance: extern "C-unwind" fn() -> f32,
    /// Fills it in, with the device of now
    pub targets: extern "C-unwind" fn(&mut MaybeUninit<target::Host>),
}
/// Things by name, and drawing. A table, so that a comparison outside the game can note what is drawn
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Drawer {
    make_texture: unsafe extern "C-unwind" fn(name: Text, texture: &mut Thing) -> Thing,
    show: unsafe extern "C-unwind" fn(texture: Thing, surface: Object, view: Object),
    drop_texture: unsafe extern "C-unwind" fn(Thing),
    /// Also gives its `ID3D11RenderTargetView`
    make_picture: unsafe extern "C-unwind" fn(name: Text, width: u32, height: u32, format: u32, target: &mut Object) -> Thing,
    drop_picture: unsafe extern "C-unwind" fn(Thing),
    make_shader: unsafe extern "C-unwind" fn(effect: u32) -> Thing,
    /// Where an element of it reads a texture
    place_of: unsafe extern "C-unwind" fn(shader: Thing, element: u32, texture: Text) -> u32,
    drop_shader: unsafe extern "C-unwind" fn(Thing),
    /// Corners of this many bytes, which begin with a place and may have another three numbers. `indices` may be null.
    make_mesh: unsafe extern "C-unwind" fn(corners: *const c_void, size: u32, count: u32, indices: *const u16, index_count: u32) -> Thing,
    drop_mesh: unsafe extern "C-unwind" fn(Thing),

    set_target: unsafe extern "C-unwind" fn(which: u32, Object),
    no_depth: unsafe extern "C-unwind" fn(),
    into_picture: unsafe extern "C-unwind" fn(&Now, Thing),
    into_scene: unsafe extern "C-unwind" fn(&Now),
    whole_view: unsafe extern "C-unwind" fn(),
    element: unsafe extern "C-unwind" fn(shader: Thing, number: u32),
    /// Right now, in place of what the shader has there
    bind: unsafe extern "C-unwind" fn(texture: Thing, place: u32),
    number: unsafe extern "C-unwind" fn(name: Text, f32),
    vector: unsafe extern "C-unwind" fn(name: Text, &Vec4),
    vector_at: unsafe extern "C-unwind" fn(name: Text, at: u32, &Vec4),
    matrix: unsafe extern "C-unwind" fn(name: Text, &Matrix),
    world: unsafe extern "C-unwind" fn(&Matrix),
    /// With indices if it has some. A strip is two triangles.
    draw: unsafe extern "C-unwind" fn(mesh: Thing, strip: bool, triangles: u32),
}
const _: () = assert!(size_of::<Now>() == 208 && size_of::<Body>() == 40 && size_of::<Shape>() == 76 && size_of::<Bodies>() == 24);
const _: () = assert!(size_of::<World>() == 32 && size_of::<Drawer>() == 184);

/// What volumes use of the engine
pub struct Host {
    world: World,
    drawer: Drawer,
}
static HOST: OnceLock<Host> = OnceLock::new();
static WATCHED: OnceLock<Drawer> = OnceLock::new();
pub fn host(world: &World) -> &'static Host {
    HOST.get_or_init(|| Host { world: *world, drawer: WATCHED.get().copied().unwrap_or(real::ALL) })
}
/// Another one, which writes down what is drawn. For comparisons outside the game, before the first volumes
#[no_mangle]
pub extern "C" fn xr_rs_fog_watched(drawer: &Drawer) {
    let _ = WATCHED.set(*drawer);
}

// Vertices: a place, and maybe which cell it is in
pub static PLACES: Format = Format::new(&[Element9::new(0, FLOAT3, POSITION, 0)], 12);
pub static PLACES_AND_CELLS: Format = Format::new(&[Element9::new(0, FLOAT3, POSITION, 0), Element9::new(12, FLOAT3, TEXCOORD, 0)], 24);

/// With the graphics card
// SAFETY of all: only the thread that draws, with what was made here and is not gone yet
mod real {
    use super::*;

    pub const ALL: Drawer = Drawer {
        make_texture,
        show,
        drop_texture,
        make_picture,
        drop_picture,
        make_shader,
        place_of,
        drop_shader,
        make_mesh,
        drop_mesh,
        set_target,
        no_depth,
        into_picture,
        into_scene,
        whole_view,
        element,
        bind,
        number,
        vector,
        vector_at,
        matrix,
        world,
        draw,
    };

    unsafe extern "C-unwind" fn make_texture(name: Text, texture: &mut Thing) -> Thing {
        let made = TextureRef::make(CStr::from_ptr(name), false).map_or(null_mut(), TextureRef::give);
        *texture = made.cast();
        *texture
    }
    unsafe extern "C-unwind" fn show(texture: Thing, surface: Object, view: Object) {
        let texture = &mut *texture.cast::<textures::Texture>();
        if surface.is_null() {
            textures::xr_rs_texture_show(painter::texture_host(), texture, null_mut());
        } else {
            textures::xr_rs_texture_show_view(texture, surface, view);
        }
    }
    unsafe extern "C-unwind" fn drop_texture(texture: Thing) {
        drop(TextureRef::taken(texture.cast()));
    }
    fn with_targets<T>(call: impl FnOnce(&target::Host) -> T) -> T {
        let mut host = MaybeUninit::uninit();
        (HOST.get().expect("volumes of fog before there is a renderer").world.targets)(&mut host);
        // SAFETY: C++ has filled it in.
        call(unsafe { host.assume_init_ref() })
    }
    unsafe extern "C-unwind" fn make_picture(name: Text, width: u32, height: u32, format: u32, target: &mut Object) -> Thing {
        let wish = Wish { size: [width, height], format, samples: 1, unordered: false, mips: false };
        let made = with_targets(|host| target::make(host, CStr::from_ptr(name), &wish));
        *target = (*made).is.colours;
        made.cast()
    }
    unsafe extern "C-unwind" fn drop_picture(picture: Thing) {
        with_targets(|host| target::drop_one(host, picture.cast()));
    }
    unsafe extern "C-unwind" fn make_shader(effect: u32) -> Thing {
        ShaderRef::effect(effect, c"null").map_or(null_mut(), ShaderRef::give).cast()
    }
    unsafe fn element_of<'a>(shader: Thing, number: u32) -> Option<&'a shaders::Element> {
        shader.cast::<shaders::Shader>().as_ref()?.element(number).as_ref()
    }
    unsafe extern "C-unwind" fn place_of(shader: Thing, element: u32, texture: Text) -> u32 {
        let name = CStr::from_ptr(texture).to_bytes();
        let list = element_of(shader, element).and_then(|e| e.pass(0).as_ref()).and_then(|p| p.textures().as_ref());
        let stage = list.and_then(|l| l.all().iter().find(|s| s.texture().as_ref().is_some_and(|t| CStr::from_ptr(t.name).to_bytes() == name)));
        stage.map_or(0, Stage::place)
    }
    unsafe extern "C-unwind" fn drop_shader(shader: Thing) {
        drop(ShaderRef::taken(shader.cast()));
    }

    struct Mesh {
        format: &'static Format,
        corners: Owned,
        indices: Option<Owned>,
        count: u32,
    }
    unsafe extern "C-unwind" fn make_mesh(corners: *const c_void, size: u32, count: u32, indices: *const u16, index_count: u32) -> Thing {
        let device = with_targets(target::Host::device);
        let buffer = |kind, bytes, data: *const u8| Owned::make(|to| xr_rs_buffers_make(device, kind, bytes, data, &mut *to));
        let format = if size == PLACES.stride { &PLACES } else { &PLACES_AND_CELLS };
        let corners = buffer(Kind::Vertices, size * count, corners.cast()).expect("no memory on the graphics card for corners of fog");
        let indices = (!indices.is_null()).then(|| buffer(Kind::Indices, index_count * 2, indices.cast()).expect("no memory on the graphics card for corners of fog"));
        Box::into_raw(Box::new(Mesh { format, corners, indices, count })).cast()
    }
    unsafe extern "C-unwind" fn drop_mesh(mesh: Thing) {
        drop(Box::from_raw(mesh.cast::<Mesh>()));
    }

    unsafe extern "C-unwind" fn set_target(which: u32, view: Object) {
        Renderer::game().target(which, view);
    }
    unsafe extern "C-unwind" fn no_depth() {
        Renderer::game().depth(null_mut());
    }
    /// `CRenderTarget::u_setrt`
    unsafe fn draw_to(now: &Now, target: &target::Target, depth: Object) {
        (*now.kept).size = target.size;
        let r = Renderer::game();
        r.target(0, target.is.colours);
        r.target(1, null_mut());
        r.target(2, null_mut());
        r.depth(depth);
    }
    unsafe extern "C-unwind" fn into_picture(now: &Now, picture: Thing) {
        draw_to(now, &*picture.cast(), null_mut());
    }
    unsafe extern "C-unwind" fn into_scene(now: &Now) {
        let kept = |number| unsafe { (*now.kept).target(number) };
        let (scene, depth) = if now.msaa != 0 {
            (kept(Scene::Generic0Msaa as u32), kept(MoreTarget::MsaaDepth as u32).map_or(null_mut(), |t| t.is.depth))
        } else {
            (kept(Scene::Generic0 as u32), now.screen_depth)
        };
        if let Some(scene) = scene {
            draw_to(now, scene, depth);
        }
    }
    unsafe extern "C-unwind" fn whole_view() {
        painter::range(Range::All);
    }
    unsafe extern "C-unwind" fn element(shader: Thing, number: u32) {
        if let Some(element) = element_of(shader, number) {
            Renderer::game().element(element, 0);
        }
    }
    unsafe extern "C-unwind" fn bind(texture: Thing, place: u32) {
        (*texture.cast::<textures::Texture>()).bind(painter::texture_host(), place);
    }
    unsafe extern "C-unwind" fn number(name: Text, v: f32) {
        let r = Renderer::game();
        r.number(r.named(CStr::from_ptr(name)), v);
    }
    unsafe extern "C-unwind" fn vector(name: Text, v: &Vec4) {
        let r = Renderer::game();
        r.row(r.named(CStr::from_ptr(name)), &[v.x, v.y, v.z, v.w]);
    }
    unsafe extern "C-unwind" fn vector_at(name: Text, at: u32, v: &Vec4) {
        let r = Renderer::game();
        r.row_at(r.named(CStr::from_ptr(name)), at, &[v.x, v.y, v.z, v.w]);
    }
    unsafe extern "C-unwind" fn matrix(name: Text, m: &Matrix) {
        let r = Renderer::game();
        r.matrix(r.named(CStr::from_ptr(name)), m);
    }
    unsafe extern "C-unwind" fn world(m: &Matrix) {
        Renderer::game().transform(Transform::World, m);
    }
    unsafe extern "C-unwind" fn draw(mesh: Thing, strip: bool, triangles: u32) {
        let mesh = &*mesh.cast::<Mesh>();
        let r = Renderer::game();
        r.mesh(mesh.format.layouts(), mesh.corners.0, mesh.format.stride, mesh.indices.as_ref().map_or(null_mut(), |i| i.0));
        let how = if mesh.indices.is_some() { binding::INDEXED } else { binding::PLAIN };
        let primitive = if strip { Primitive::TriangleStrip } else { Primitive::Triangles } as u32;
        r.draw(mesh.count, &Draw { how, primitive, primitives: triangles, start: 0, base: 0, instances: 0, first_instance: 0 });
    }
}

// SAFETY of the calls: only the thread that draws has volumes
impl Host {
    /// The parts of things and people that touch this place, each with its boxes
    pub fn bodies(&self, (center, size): (Vec3, Vec3), mut each: impl FnMut(&Body, &[Shape])) {
        let mut all = Bodies { bodies: core::ptr::null(), boxes: core::ptr::null(), body_count: 0, box_count: 0 };
        (self.world.bodies)(&center, &size, &mut all);
        // Safe: C++ keeps them until it is asked again, and has counted the boxes.
        let mut boxes = unsafe { list(all.boxes, all.box_count) };
        for body in unsafe { list(all.bodies, all.body_count) } {
            let (own, rest) = boxes.split_at(body.boxes as usize);
            boxes = rest;
            each(body, own);
        }
    }
    pub fn lamps(&self, (center, size): (Vec3, Vec3)) -> &[Lamp] {
        let mut count = 0;
        let lamps = (self.world.lamps)(&center, &size, &mut count);
        // Safe: as above
        unsafe { list(lamps, count) }
    }

    pub fn chance(&self) -> f32 {
        (self.world.chance)()
    }

    pub fn set_target(&self, which: u32, to: Object) {
        unsafe { (self.drawer.set_target)(which, to) };
    }
    pub fn no_depth(&self) {
        unsafe { (self.drawer.no_depth)() };
    }
    /// Draws into the scene, with its depth
    pub fn into_scene(&self, now: &Now) {
        unsafe { (self.drawer.into_scene)(now) };
    }
    /// All of what is drawn into
    pub fn whole_view(&self) {
        unsafe { (self.drawer.whole_view)() };
    }
    pub fn set_world(&self, m: &Matrix) {
        unsafe { (self.drawer.world)(m) };
    }
    pub fn set_number(&self, name: &'static CStr, v: f32) {
        unsafe { (self.drawer.number)(name.as_ptr(), v) };
    }
    pub fn set_vector(&self, name: &'static CStr, v: &Vec4) {
        unsafe { (self.drawer.vector)(name.as_ptr(), v) };
    }
    pub fn set_vectors(&self, name: &'static CStr, all: &[Vec4]) {
        (0..).zip(all).for_each(|(i, v)| unsafe { (self.drawer.vector_at)(name.as_ptr(), i, v) });
    }
    pub fn set_matrix(&self, name: &'static CStr, m: &Matrix) {
        unsafe { (self.drawer.matrix)(name.as_ptr(), m) };
    }
}
/// A list of the engine, which may be empty
unsafe fn list<'a, T>(data: *const T, count: u32) -> &'a [T] {
    if count == 0 { &[] } else { core::slice::from_raw_parts(data, count as usize) }
}

/// Something of the renderer that was made for us
struct Made {
    is: Thing,
    drop: unsafe extern "C-unwind" fn(Thing),
}
impl Drop for Made {
    fn drop(&mut self) {
        unsafe { (self.drop)(self.is) };
    }
}

/// A name under which shaders find a texture
pub struct Texture {
    host: &'static Host,
    _kept: Made,
    is: Thing,
}
impl Texture {
    pub fn new(host: &'static Host, name: &CStr) -> Self {
        let mut is = core::ptr::null_mut();
        let kept = Made { is: unsafe { (host.drawer.make_texture)(name.as_ptr(), &mut is) }, drop: host.drawer.drop_texture };
        Self { host, _kept: kept, is }
    }
    pub fn show(&self, surface: &Owned, view: &Owned) {
        unsafe { (self.host.drawer.show)(self.is, surface.0, view.0) };
    }
    pub fn show_nothing(&self) {
        unsafe { (self.host.drawer.show)(self.is, null_mut(), null_mut()) };
    }
    pub fn bind(&self, place: u32) {
        unsafe { (self.host.drawer.bind)(self.is, place) };
    }
}
/// A flat picture to draw into
pub struct Picture {
    kept: Made,
    pub target: Object,
}
impl Picture {
    pub fn new(host: &Host, name: &CStr, [width, height]: [u32; 2], format: u32) -> Self {
        let mut target = core::ptr::null_mut();
        let is = unsafe { (host.drawer.make_picture)(name.as_ptr(), width, height, format, &mut target) };
        Self { kept: Made { is, drop: host.drawer.drop_picture }, target }
    }
    /// Draws into it. The part of the screen stays as it was.
    pub fn draw_into(&self, host: &Host, now: &Now) {
        unsafe { (host.drawer.into_picture)(now, self.kept.is) };
    }
}
pub struct Shader(Made);
impl Shader {
    pub fn new(host: &Host, effect: Effect) -> Self {
        Self(Made { is: unsafe { (host.drawer.make_shader)(effect as u32) }, drop: host.drawer.drop_shader })
    }
    pub fn set(&self, host: &Host, element: u32) {
        unsafe { (host.drawer.element)(self.0.is, element) };
    }
    pub fn place_of(&self, host: &Host, element: u32, texture: &CStr) -> u32 {
        unsafe { (host.drawer.place_of)(self.0.is, element, texture.as_ptr()) }
    }
}
pub struct Mesh {
    kept: Made,
    strip: bool,
    triangles: u32,
}
impl Mesh {
    fn new<T>(host: &Host, corners: &[T], indices: &[u16], strip: bool, triangles: usize) -> Self {
        let first = if indices.is_empty() { core::ptr::null() } else { indices.as_ptr() };
        let is = unsafe { (host.drawer.make_mesh)(corners.as_ptr().cast(), size_of::<T>() as u32, corners.len() as u32, first, indices.len() as u32) };
        Self { kept: Made { is, drop: host.drawer.drop_mesh }, strip, triangles: triangles as u32 }
    }
    pub fn slices(host: &Host, corners: &[Vertex]) -> Self {
        Self::new(host, corners, &[], false, corners.len() / 3)
    }
    pub fn solid(host: &Host, corners: &[Vec3], indices: &[u16]) -> Self {
        Self::new(host, corners, indices, false, indices.len() / 3)
    }
    pub fn strip(host: &Host, corners: &[Vec3]) -> Self {
        Self::new(host, corners, &[], true, corners.len() - 2)
    }
    pub fn draw(&self, host: &Host) {
        unsafe { (host.drawer.draw)(self.kept.is, self.strip, self.triangles) };
    }
}

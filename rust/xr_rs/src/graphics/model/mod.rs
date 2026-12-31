//! The models that are drawn: parts of the level, trees, things and people with bones, and what they are made of. Ported
//! from `FBasicVisual.cpp`, `FHierrarhyVisual.cpp`, `FVisual.cpp`, `FProgressive.cpp`, `FTreeVisual.cpp`, `FLOD.cpp`,
//! `FSkinned.cpp` and `SkeletonX.cpp`.
//!
//! A [`Visual`] is what the rest of the engine knows as `IRenderVisual`: one plain record for all kinds, with what drawing
//! needs in it. C++ makes the object, since the game asks some of them for a class of their own, and Rust all that is in it.
//! What all copies of a model have in common is a [`Shared`]. Reading files is in [`load`], and which models there are is
//! known by [`super::model_pool`].

use super::animation::plays::Plays;
use super::animation::Blend;
use super::choice;
use super::draw_list::LodFace;
use super::drawing::Levels;
use super::fog::volume::Volume as Fog;
use super::hom::Seen;
use super::level_geometry::Geometry as LevelGeometry;
use super::model_file::TreeLook;
use super::model_part::Part;
use super::painter::ShaderRef;
use super::particle_model::ParticleModel;
use super::shader_make::Element9;
use super::shaders::Shader;
use super::skeleton::body::Body;
use super::skin_draw::Written;
use crate::gpu::dx11::card_memory::{self, xr_rs_card_memory_remove};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Any, Device1};
use crate::math::{Box3, Sphere, Vec3};
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;

pub(super) mod ffi;
pub(super) mod real;
pub(super) mod load;

/// `MT_`
pub(crate) use ffi::xr_rs_model_mark;

pub mod kind {
    pub const PLAIN: u32 = 0;
    /// Has parts, as all with bones and [`FAR`]
    pub const GROUP: u32 = 1;
    /// With levels of detail
    pub const LEVELS: u32 = 2;
    pub const MOVING_BONES: u32 = 3;
    /// Parts of a model with bones
    pub const SKIN_LEVELS: u32 = 4;
    pub const SKIN: u32 = 5;
    /// Has pictures of itself for far away
    pub const FAR: u32 = 6;
    pub const TREE: u32 = 7;
    pub const EFFECT: u32 = 8;
    pub const EFFECTS: u32 = 9;
    pub const BONES: u32 = 10;
    pub const TREE_LEVELS: u32 = 11;
    /// `MT_3DFLUIDVOLUME`: a volume of fog
    pub const FOG: u32 = 12;
}
use kind::*;

/// `IRenderVisualFlags`
pub const IGNORE_OPTIMIZATION: u16 = 1 << 0;
pub const NO_SHADOW: u16 = 1 << 1;

/// `XrRsParts`. Parts change places while other threads look, but the list stays where it is, and has no null in it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Parts {
    first: *const *mut Visual,
    count: u32,
}
impl Parts {
    const NONE: Self = Self { first: null(), count: 0 };
    /// # Safety
    /// The model stays meanwhile.
    #[inline(always)]
    pub unsafe fn all<'a>(self) -> &'a [*mut Visual] {
        if self.count == 0 { &[] } else { core::slice::from_raw_parts(self.first, self.count as usize) }
    }
}

/// `XrRsMesh`: a part of two buffers
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mesh {
    /// `SGeometry`, null for none
    pub(super) geometry: *const u8,
    pub(super) first_vertex: u32,
    pub(super) vertex_count: u32,
    pub(super) first_index: u32,
    pub(super) triangles: u32,
}
impl Mesh {
    const NONE: Self = Self { geometry: null(), first_vertex: 0, vertex_count: 0, first_index: 0, triangles: 0 };
}

/// `IRenderVisual`
#[repr(C)]
pub struct Visual {
    /// Those of C++
    _functions: *const c_void,
    pub(super) flags: u16,
    /// Its shaders are those for things in the hand
    is_hud: bool,
    /// When it was read
    was_hud: bool,
    /// See [`kind`]
    pub(super) kind: u32,
    pub(super) vis: Seen,
    /// Among the parts of a model, from 1 on
    pub(super) number: u32,
    pub(super) shader: *mut Shader,
    pub(super) parts: Parts,
    /// Those whose bones are all hidden
    pub(super) hidden: Parts,
    pub(super) mesh: Mesh,
    /// The level of detail that was drawn last
    pub(super) last_level: AtomicU32,
    /// Of [`FAR`]: how much of its bounding sphere it fills, about
    pub(super) far_factor: f32,
    /// Which shaders it gets: -1 for those without bones, else how many bones move a vertex, 0 for a single one for all
    pub(super) skinning: i32,
    /// The model with bones that it is a part of
    pub(super) whole: *mut Visual,
    /// Of one with bones: the model that is drawn instead far away, or null
    pub(super) far_model: *mut Visual,
    /// `IKinematics`, its bones. Null for one without
    pub(super) bones: *mut Body,
    /// `IParticleCustom`. Null for all others
    pub(crate) particles: *mut ParticleModel,
    // From here on only for Rust
    shared: Option<Arc<Shared>>,
    own: Option<Box<Own>>,
}

/// What only this one has, and what is rarely asked for
#[derive(Default)]
struct Own {
    /// `dbg_shader` and `dbg_texture`: those in use
    shader: Option<CString>,
    texture: Option<CString>,
    /// The parts belong to the level.
    borrows_parts: bool,
    /// Where [`Visual::parts`] and [`Visual::hidden`] point to. Each has room for all.
    rooms: [Vec<*mut Visual>; 2],
    /// Of a part of a model with bones: its number in the file
    place: u16,
    /// Of one whose vertices are moved by the processor
    written: Cell<Written>,
    /// Of a volume of fog
    fog: Option<Box<Fog>>,
}

/// What all copies of a model have in common
#[derive(Default)]
pub struct Shared {
    name: Option<CString>,
    /// As in the file
    shader: Option<CString>,
    texture: Option<CString>,
    pub(super) shape: Shape,
    buffers: Vec<Owned>,
}
#[derive(Default)]
pub(super) enum Shape {
    /// Nothing but the mesh in the [`Visual`], or not even that
    #[default]
    Simple,
    /// With another mesh for shadows
    Fast(Mesh),
    Levels { levels: OwnLevels, fast: Option<(Mesh, OwnLevels)> },
    /// `levels` are those of the level, or null
    Tree { look: TreeLook, levels: *const Levels },
    Far { pictures: Box<[LodFace; 8]>, geometry: *const u8 },
    Skin { part: Arc<Part>, levels: Option<OwnLevels> },
}
// SAFETY: nobody changes what the pointers point to as long as the model is there.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

/// [`Levels`] of a model itself
pub struct OwnLevels {
    all: Levels,
    _windows: Box<[super::drawing::Level]>,
}
impl OwnLevels {
    fn new(windows: Box<[super::drawing::Level]>, reserved: [u32; 4]) -> Self {
        Self { all: Levels::new(&windows, reserved), _windows: windows }
    }
}
impl OwnLevels {
    /// Where its indices begin, and how many there are
    fn finest(&self) -> (u32, u32) {
        self._windows.first().map_or((0, 0), |level| (level.first_index, u32::from(level.triangles) * 3))
    }
}
impl core::ops::Deref for OwnLevels {
    type Target = Levels;
    fn deref(&self) -> &Levels {
        &self.all
    }
}

impl Shared {
    /// For all sprites: `FVF::F_LIT`, a place, a colour and a place in the picture
    pub(super) unsafe fn of_sprites() -> Arc<Shared> {
        let mut format = [Element9::END; 65];
        (host().format)(0x142, format.as_mut_ptr());
        let geometry = (host().geometry)(format.as_ptr(), null_mut(), null_mut());
        let mut shared = Shared::default();
        shared.buffers.push(Owned::Geometry(geometry));
        Arc::new(shared)
    }
}

/// Something with a count of ours
enum Owned {
    /// `SGeometry`
    Geometry(*const u8),
    /// Of the level
    Buffer(Object),
    /// Made for this model
    Made(card_memory::Kind, Object),
}
impl Drop for Shared {
    fn drop(&mut self) {
        // The geometry first, for others are found by the addresses of their buffers.
        for thing in self.buffers.iter().rev() {
            // SAFETY: each count is given back once.
            unsafe {
                match *thing {
                    Owned::Geometry(geometry) => (host().drop_geometry)(geometry),
                    Owned::Buffer(buffer) => drop(Any(buffer).Release()),
                    Owned::Made(kind, buffer) => {
                        xr_rs_card_memory_remove(kind, buffer);
                        Any(buffer).Release();
                    }
                }
            }
        }
    }
}

/// What models ask of the rest of the engine: `real`, or another one for the rigs in `oracle` (`XrRsModelHost` in
/// `oracle/common/model_host.h`). Counted things are counted for the caller.
#[repr(C)]
pub struct Host {
    /// A new object of the class for this kind. It calls [`Visual::begin`].
    pub(super) make: unsafe extern "C-unwind" fn(kind: u32) -> *mut Visual,
    /// Deletes one. It calls [`Visual::end`].
    remove: unsafe extern "C-unwind" fn(v: *mut Visual),
    /// Whether what is loaded now will be in the hand
    hud_loading: unsafe extern "C" fn() -> bool,
    /// Null if there are no graphics
    pub(super) shader: unsafe extern "C-unwind" fn(name: *const c_char, textures: *const c_char, skinning: i32, is_hud: bool) -> *mut Shader,
    /// One of the level, by its number
    level_shader: unsafe extern "C" fn(number: u32) -> *mut Shader,
    pub(super) drop_shader: unsafe extern "C" fn(shader: *mut Shader),
    /// It stays until the end of the level, for somebody may draw with it right now.
    pin_shader: unsafe extern "C" fn(shader: *mut Shader),
    /// Without vertices: those that are written anew in every frame. Without indices: those for quads.
    geometry: unsafe extern "C" fn(format: *const Element9, vertices: Object, indices: Object) -> *const u8,
    drop_geometry: unsafe extern "C" fn(geometry: *const u8),
    /// What `D3DFVF_` says a vertex has, with the element that ends it. Room for 65
    format: unsafe extern "C" fn(fvf: u32, to: *mut Element9),
    device: unsafe extern "C" fn() -> Device1,
    /// The buffers of the level, or those of positions only
    level: unsafe extern "C" fn(positions: bool) -> *const LevelGeometry,
    /// Marks the first texture of a shader: 0 as hot, 1 as glowing
    mark: unsafe extern "C" fn(shader: *mut Shader, which: u32, on: bool),
    /// Gives all that is in the file of a model to `read`, once. False if there is none.
    file: unsafe extern "C-unwind" fn(name: *const c_char, to: *mut c_void, read: unsafe extern "C-unwind" fn(to: *mut c_void, data: *const u8, size: u32)) -> bool,
    /// The game gets to know one that was read from its file.
    know: unsafe extern "C-unwind" fn(v: *mut Visual),
    // Of those with bones
    /// A `CInifile` of this text
    pub(super) settings: unsafe extern "C-unwind" fn(text: *const u8, size: u32) -> *mut c_void,
    pub(super) drop_settings: unsafe extern "C" fn(settings: *mut c_void),
    /// An `xrCriticalSection`
    pub(super) new_lock: unsafe extern "C" fn() -> *mut c_void,
    pub(super) drop_lock: unsafe extern "C" fn(lock: *mut c_void),
    pub(super) enter: unsafe extern "C" fn(lock: *mut c_void),
    pub(super) leave: unsafe extern "C" fn(lock: *mut c_void),
    /// The game's own `IUpdateTracksCallback` moves the motions on, so many seconds. False: not now
    pub(super) instead: unsafe extern "C-unwind" fn(callback: *mut c_void, seconds: f32, plays: *mut Plays) -> bool,
    /// `IBlendDestroyCallback`
    pub(super) ended: unsafe extern "C-unwind" fn(callback: *mut c_void, blend: *mut Blend),
    /// `::Random`
    pub(super) random: unsafe extern "C" fn() -> *const crate::math::random::Shared,
    now: unsafe extern "C" fn() -> Moment,
    pub(super) hands: unsafe extern "C" fn() -> Hands,
    pub(super) is_drawing: unsafe extern "C" fn() -> bool,
}
/// `XrRsMoment`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Moment {
    /// `Device.dwTimeGlobal`
    pub(super) time: u32,
    /// `Device.dwFrame`
    pub(super) frame: u32,
}
impl Moment {
    pub(super) fn now() -> Moment {
        // SAFETY: it only looks at the clock.
        unsafe { (host().now)() }
    }
}
/// What the game says while it loads something for the hands
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Hands {
    /// `current_player_hud_sect`, or null
    pub(super) section: *const c_char,
    /// `force_hands_bone_parts`: all hands have the same parts of the body.
    pub(super) share_parts: bool,
}
impl Hands {
    pub(super) fn section(&self) -> &[u8] {
        // SAFETY: C++ keeps such names.
        if self.section.is_null() { b"" } else { unsafe { CStr::from_ptr(self.section) }.to_bytes() }
    }
}
static HOST: AtomicPtr<Host> = AtomicPtr::new(null_mut());
pub(super) fn host() -> &'static Host {
    // SAFETY: it is set once, with one that stays, before the first model is made.
    unsafe { HOST.load(Relaxed).as_ref() }.expect("models before the renderer is there")
}

fn text(name: &Option<CString>) -> *const c_char {
    name.as_ref().map_or(null(), |n| n.as_ptr())
}
/// None for null and for nothing in it
unsafe fn given<'a>(name: *const c_char) -> Option<&'a CStr> {
    (!name.is_null()).then(|| CStr::from_ptr(name)).filter(|n| !n.is_empty())
}
/// The name of a shader ends where this begins, which only says that there is no shadow.
const NO_SHADOWS: &[u8] = b"$no_shadows";
fn shader_name(name: &CStr) -> (CString, bool) {
    let name = name.to_bytes();
    let mark = name.windows(NO_SHADOWS.len()).position(|w| w == NO_SHADOWS);
    (CString::new(&name[..mark.unwrap_or(name.len())]).unwrap_or_default(), mark.is_some())
}

// Safety, for all of these: the model is a living one. Its shaders and parts change only while nobody else changes them.
impl Visual {
    /// What runs if this shows particles, or null
    pub(crate) fn particles(&self) -> *mut ParticleModel {
        self.particles
    }
    /// The ball around it, as it says itself
    pub fn sphere(&self) -> Sphere {
        self.vis.sphere
    }
    /// An empty one, in the memory of a C++ object. Its table of functions stays.
    pub(super) unsafe fn begin(this: *mut Visual) {
        let functions = (*this)._functions;
        this.write(Visual {
            _functions: functions,
            flags: 0,
            is_hud: false,
            was_hud: false,
            kind: 0,
            vis: NOWHERE,
            number: 1,
            shader: null_mut(),
            parts: Parts::NONE,
            hidden: Parts::NONE,
            mesh: Mesh::NONE,
            last_level: AtomicU32::new(0),
            far_factor: 0.0,
            skinning: -1,
            whole: null_mut(),
            far_model: null_mut(),
            bones: null_mut(),
            particles: null_mut(),
            shared: None,
            own: None,
        });
    }
    /// Before the C++ object goes
    pub(super) unsafe fn end(&mut self) {
        if !self.particles.is_null() {
            ParticleModel::free(core::mem::replace(&mut self.particles, null_mut()));
        }
        if self.own.as_ref().is_some_and(|own| !own.borrows_parts) {
            for list in [self.parts, self.hidden] {
                for &part in list.all() {
                    super::model_pool::give_back(part);
                }
            }
        }
        (self.parts, self.hidden) = (Parts::NONE, Parts::NONE);
        self.set_shader(null_mut());
        self.own = None;
        if !self.bones.is_null() {
            Body::free(core::mem::replace(&mut self.bones, null_mut()));
        }
        if !self.far_model.is_null() {
            remove(core::mem::replace(&mut self.far_model, null_mut()));
        }
        self.shared = None;
    }
    /// A volume of fog, which draws itself
    pub(super) fn set_fog(&mut self, fog: Box<Fog>, bounds: Box3) {
        (self.vis.bounds, self.vis.sphere) = (bounds, Sphere::new(bounds.center(), bounds.radius()));
        self.own().fog = Some(fog);
    }
    /// Of the ball around it
    pub(super) fn middle(&self) -> Vec3 {
        self.vis.sphere.p
    }
    pub(super) fn fog(&mut self) -> Option<&mut Fog> {
        self.own.as_mut()?.fog.as_deref_mut()
    }
    fn own(&mut self) -> &mut Own {
        self.own.get_or_insert_default()
    }
    fn name(&self) -> *const c_char {
        self.shared.as_ref().map_or(null(), |s| text(&s.name))
    }
    pub(super) fn name_or_nothing(&self) -> &CStr {
        self.shared.as_ref().and_then(|s| s.name.as_deref()).unwrap_or_default()
    }
    /// The box and sphere around it, which another thread may be changing
    pub(crate) fn around(&self) -> (Box3, Sphere) {
        // SAFETY: of this
        unsafe { ((&raw const self.vis.bounds).read_volatile(), (&raw const self.vis.sphere).read_volatile()) }
    }
    /// `dcast_PKinematics`: its bones. None for a model without
    pub(crate) fn body(&self) -> Option<&Body> {
        // SAFETY: they stay as long as this.
        unsafe { self.bones.as_ref() }
    }
    pub(super) fn bounds(&self) -> (Box3, Sphere) {
        (self.vis.bounds, self.vis.sphere)
    }
    pub(super) fn set_bounds(&mut self, bounds: Box3, sphere: Sphere) {
        (self.vis.bounds, self.vis.sphere) = (bounds, sphere);
    }
    #[inline(always)]
    pub(super) fn shape(&self) -> &Shape {
        self.shared.as_ref().map_or(&Shape::Simple, |s| &s.shape)
    }
    /// What is drawn has one.
    #[inline(always)]
    pub(super) fn shader(&self) -> &choice::Shader {
        // SAFETY: it is counted for this.
        unsafe { (*self.shader).drawn() }
    }
    /// Of [`FAR`]
    pub(super) fn pictures(&self) -> Option<&[LodFace; 8]> {
        if let Shape::Far { pictures, .. } = self.shape() { Some(pictures) } else { None }
    }
    /// A new one becomes sprites whose corners are written anew in every picture. `shader` may be null.
    pub(super) unsafe fn dress_as_sprites(v: *mut Visual, shader: *mut Shader, sprites: Arc<Shared>) {
        if let Some(shader) = shader.as_ref() {
            shader.count_up();
        }
        (*v).set_shader(shader);
        (*v).mesh.geometry = sprites.buffers.iter().find_map(|thing| if let Owned::Geometry(geometry) = *thing { Some(geometry) } else { None }).unwrap_or(null());
        (*v).shared = Some(sprites);
    }
    /// Another copy of the same model
    pub(super) unsafe fn copy(from: *mut Visual) -> *mut Visual {
        let from = &mut *from;
        let to = (host().make)(from.kind);
        let v = &mut *to;
        (v.kind, v.flags, v.number, v.vis) = (from.kind, from.flags, from.number, from.vis);
        (v.is_hud, v.was_hud) = (from.is_hud, from.was_hud);
        (v.mesh, v.far_factor, v.skinning) = (from.mesh, from.far_factor, from.skinning);
        v.shader = from.shader;
        if let Some(shader) = v.shader.as_ref() {
            shader.count_up();
        }
        v.shared = from.shared.clone();
        if let Some(own) = &from.own {
            let own = Own { shader: own.shader.clone(), texture: own.texture.clone(), place: own.place, written: own.written.clone(), ..Own::default() };
            v.own = Some(Box::new(own));
        }
        if from.has_parts() {
            let parts: Vec<_> = from.parts.all().iter().map(|&part| super::model_pool::copy(part)).collect();
            v.set_parts(&parts, &[]);
            for &part in &parts {
                (*part).whole = to;
            }
        }
        if let Some(bones) = from.bones.as_ref() {
            v.bones = Body::copy(bones, to);
            if !from.far_model.is_null() {
                v.far_model = Visual::copy(from.far_model);
            }
        }
        spawn(to);
        to
    }

    // ---- parts

    pub(super) fn has_bones(&self) -> bool {
        matches!(self.kind, MOVING_BONES | BONES)
    }
    fn has_parts(&self) -> bool {
        matches!(self.kind, GROUP | FAR) || self.has_bones()
    }
    /// All that are given here were there before, or there were none.
    unsafe fn set_parts(&mut self, drawn: &[*mut Visual], hidden: &[*mut Visual]) {
        let all = drawn.len() + hidden.len();
        let own = self.own();
        if own.rooms[0].len() < all {
            own.rooms = [vec![null_mut(); all], vec![null_mut(); all]];
        }
        let [first, second] = own.rooms.each_mut().map(|room| room.as_mut_ptr());
        for (list, room, parts) in [(&mut self.parts, first, drawn), (&mut self.hidden, second, hidden)] {
            for (i, &part) in parts.iter().enumerate() {
                room.add(i).write_volatile(part);
            }
            list.first = room;
            (&raw mut list.count).write_volatile(parts.len() as u32);
        }
    }
    /// The level gets another one, while nobody looks.
    unsafe fn add_part(&mut self, part: *mut Visual) {
        let mut parts = self.parts.all().to_vec();
        parts.push(part);
        self.set_parts(&parts, &[]);
    }
    /// The numbers in the file of the parts that are drawn, in their order
    pub(super) unsafe fn places(&self) -> impl Iterator<Item = usize> + '_ {
        self.parts.all().iter().map(|&part| (*part).own.as_ref().map_or(usize::MAX, |own| own.place.into()))
    }
    pub(super) unsafe fn part(&self) -> Option<&Arc<Part>> {
        match self.shape() {
            Shape::Skin { part, .. } => Some(part),
            _ => None,
        }
    }
    /// Of a part of a model with bones: the first index of all its detail, and how many
    pub(super) unsafe fn finest_of_skin(&self) -> [u32; 2] {
        match self.shape() {
            Shape::Skin { levels: Some(levels), .. } => {
                let (first, count) = levels.finest();
                [first, count]
            }
            Shape::Skin { part, .. } => [0, part.index_count],
            _ => [0; 2],
        }
    }
    /// The part that a bone moves
    pub(super) unsafe fn part_of_bone(&self, bone: u16) -> *mut Visual {
        let moves = |&&v: &&*mut Visual| (*v).part().is_some_and(|part| part.bones().contains(&bone));
        self.parts.all().iter().find(moves).copied().unwrap_or(null_mut())
    }
    /// Draws only the parts of which some bone is in `mask`. Returns whether any changed places.
    pub(super) unsafe fn sort_parts(&mut self, mask: u64) -> bool {
        let (drawn, hidden) = (self.parts.all(), self.hidden.all());
        let mut parts = [drawn, hidden].concat();
        let is_seen = |&v: &*mut Visual| (*v).part().is_some_and(|part| part.bones().iter().any(|&b| mask & super::skeleton::bit(b as usize) != 0));
        let (now, moved) = super::skeleton::sort_parts(&mut parts, drawn.len(), is_seen);
        if moved {
            self.set_parts(&parts[..now], &parts[now..]);
        }
        moved
    }
    /// All parts are drawn again.
    unsafe fn show_parts(&mut self) {
        if !self.hidden.all().is_empty() {
            let all = [self.parts.all(), self.hidden.all()].concat();
            self.set_parts(&all, &[]);
        }
    }

    // ---- shaders

    /// Takes over the count of `shader`.
    unsafe fn set_shader(&mut self, shader: *mut Shader) {
        let old = core::mem::replace(&mut self.shader, shader);
        if !old.is_null() {
            (host().drop_shader)(old);
        }
    }
    /// Makes the shader of the names it has now.
    unsafe fn make_shader(&mut self) {
        let (skinning, is_hud) = (self.skinning, self.is_hud);
        let own = self.own();
        let shader = (host().shader)(text(&own.shader), text(&own.texture), skinning, is_hud);
        if !self.shader.is_null() && self.shader != shader {
            (host().pin_shader)(self.shader);
        }
        self.set_shader(shader);
    }
    /// `SetShaderTexture`: a name that is null or empty stays as it is.
    unsafe fn change_shader(&mut self, shader: Option<&CStr>, texture: Option<&CStr>) {
        if let Some((name, no_shadow)) = shader.map(shader_name) {
            self.flags = if no_shadow { self.flags | NO_SHADOW } else { self.flags & !NO_SHADOW };
            self.own().shader = Some(name);
        }
        if let Some(texture) = texture {
            self.own().texture = Some(texture.into());
        }
        self.make_shader();
    }
    /// Those of the file again
    unsafe fn reset_shader(&mut self) {
        let Some(shared) = self.shared.clone() else { return };
        let own = self.own();
        let name = shared.shader.as_deref().map(shader_name);
        // Whether it has a shadow is not in the names it has now, so that one is made again to be sure.
        let marked = name.as_ref().is_some_and(|name| name.1);
        if marked || own.shader != name.map(|name| name.0) || own.texture != shared.texture {
            self.change_shader(shared.shader.as_deref().filter(|n| !n.is_empty()), shared.texture.as_deref().filter(|n| !n.is_empty()));
        }
    }
    /// With its parts
    unsafe fn set_hud(&mut self, on: bool) {
        // Parts always are as the whole.
        if self.is_hud == on {
            return;
        }
        self.is_hud = on;
        if self.own.as_ref().is_some_and(|own| own.shader.as_ref().is_some_and(|n| !n.is_empty())) {
            self.make_shader();
        }
        for &part in self.parts.all().iter().chain(self.hidden.all()) {
            (*part).set_hud(on);
        }
    }
    /// `MarkAsHot`: heat vision shows it, with its parts.
    pub(crate) unsafe fn is_hot(&self, on: bool) {
        self.mark(0, on, true);
    }
    unsafe fn mark(&self, which: u32, on: bool, with_parts: bool) {
        if !self.shader.is_null() {
            (host().mark)(self.shader, which, on);
        }
        if with_parts {
            for &part in self.parts.all().iter().chain(self.hidden.all()) {
                (*part).mark(which, on, true);
            }
        }
    }
    pub(in crate::graphics) fn is_always_drawn(&self) -> bool {
        self.flags & IGNORE_OPTIMIZATION != 0
    }
    unsafe fn ignore_optimization(&mut self, on: bool) {
        self.flags = if on { self.flags | IGNORE_OPTIMIZATION } else { self.flags & !IGNORE_OPTIMIZATION };
        for &part in self.parts.all() {
            (*part).ignore_optimization(on);
        }
    }
    /// Only parts of a model that was read have it.
    pub(super) fn written(&self) -> &Cell<Written> {
        &self.own.as_ref().expect("a part without a place in its model").written
    }
}

/// Around nothing
const NOWHERE: Seen = {
    let far = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
    let bounds = Box3 { min: far, max: Vec3::new(-f32::MAX, -f32::MAX, -f32::MAX) };
    Seen { sphere: Sphere { p: Vec3::ZERO, r: 0.0 }, bounds, hom_frame: 0, hom_tested: 0, skip_marker: false }
};

// ---- for the pool of models. Safety: as above ------------------------------------------------------

/// Ready to use
pub(super) unsafe fn spawn(v: *mut Visual) {
    if let Some(bones) = (*v).bones.as_ref() {
        bones.spawn();
    }
}
/// The game does not need it any more.
pub(super) unsafe fn depart(v: *mut Visual) {
    if let Some(bones) = (*v).bones.as_ref() {
        bones.depart();
        (*v).show_parts();
    }
}
/// Its own shaders and textures again
pub(super) unsafe fn reset(v: *mut Visual) {
    let v = &mut *v;
    v.set_hud(v.was_hud);
    if v.has_parts() {
        for &part in v.parts.all() {
            (*part).reset_shader();
        }
    } else {
        v.reset_shader();
    }
}
/// An empty one with a shader
pub(super) unsafe fn new_one(kind: u32, shader: Option<ShaderRef>) -> *mut Visual {
    let v = (host().make)(kind);
    (*v).kind = kind;
    (*v).set_shader(shader.map_or(null_mut(), ShaderRef::give));
    v
}
pub(super) use load::add_to_level;
pub(super) unsafe fn remove(v: *mut Visual) {
    (host().remove)(v);
}
/// Whether it has bones
pub(super) fn has_body(v: *mut Visual) -> bool {
    // SAFETY: as above
    unsafe { !(*v).bones.is_null() }
}
/// That its bones take
pub(super) fn memory(v: *mut Visual) -> u32 {
    // SAFETY: as above, and it has some.
    unsafe { super::skeleton::body::xr_rs_bones_memory(&*(*v).bones) }
}

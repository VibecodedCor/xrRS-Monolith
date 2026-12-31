//! A lamp: what the game tells it, the space it reaches, which rooms it shines into, and what the renderer keeps of it from
//! one picture to the next. Was the class `light` in `light.h`, `light.cpp` and `light_GI.cpp`; C++'s one only hands on what the
//! game calls.
//!
//! The lamps of a level and the sun are in [`level`], and where lamps are in [`place`]. Whether a lamp is seen and how it is drawn is in `frame/lamps.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub(crate) mod game;
pub mod level;
pub mod place;
#[cfg(not(windows))]
mod rig;

use super::backend::Renderer;
use super::blenders::effects::Effect;
use super::engine::engine;
use super::library::xr_rs_shader_effect;
use super::light::{self, Bounce, Light};
use super::light_track;
use super::lighting::Kind;
use super::scene::{for_lamps, Scene};
use super::sector::{self, NONE};
use super::shaders::Shader;
use super::shared::Held;
use super::settings::{flags::R2FLAG_GI, *};
use crate::cdb::LevelModel;
use crate::frame_numbers::FrameNumbers;
use crate::frustum::Frustum;
use crate::gpu::dx11::context::Object;
use crate::math::color::Color;
use crate::math::scalar::{deg2rad, max, similar};
use crate::math::{Matrix, Sphere, Vec3, EPS, PI_DIV_2};
use core::ffi::{c_char, c_void};
use core::ops::{Deref, DerefMut};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;

/// `light*`
pub type Handle = *mut c_void;
/// `CObject*`
pub type Thing = *mut c_void;
/// `SMAP_adapt_max`: pixels along a side
pub const LARGEST_MAP: u32 = 1536;

/// What the game says about a place and two directions
#[repr(C)]
#[derive(Clone, Copy)]
struct Told {
    position: Vec3,
    direction: Vec3,
    right: Vec3,
}

/// `IRender_Light`: a lamp for the game, which counts who has it
#[repr(C)]
pub struct Owner {
    pub(super) count: AtomicU32,
    pub own: *mut Lamp,
    /// What its shadow map shows. Only for Rust
    pub(super) map: *mut Scene,
}

#[repr(C)]
pub struct Lamp {
    // ---- What C++ reads: `XrRsLamp` in src/xrEngine/xr_rs_lamp.h
    pub owner: Handle,
    /// What its shadow map shows
    pub scene: *mut Scene,
    /// Throws no shadow of this lamp
    pub ignore: Thing,
    /// If there are any, only these throw shadows
    pub decor: [Thing; 6],
    /// As it is drawn
    pub light: Light,
    /// As the game says. In hands that is another space.
    told: Told,
    pub color: Vec3,
    alpha: f32,
    attenuation: [f32; 3],
    falloff: f32,
    /// A ball around all that it reaches
    pub bounds: Sphere,
    /// The beam as a part of the light
    pub beam_quality: f32,
    pub beam_strength: f32,
    pub beam_length: f32,
    /// Part of the level
    pub fixed: bool,
    pub active: bool,
    pub shadow: bool,
    pub beam: bool,
    /// In the player's hands
    pub hud: bool,
    /// `bOccq`: the graphics card may be asked whether it is seen.
    pub asked: bool,
    /// It is the player's.
    pub player: bool,

    // ---- Only here
    /// The shaders of one with a cone that throws a picture: for all of a pixel, then for each sample
    pub(super) thrown: [Held<Shader>; 9],
    pub seen: Seen,
    pub map: Map,
    pub mark: Mark,
    /// Of its body
    pub place: Matrix,
    placed: u32,
    spot: place::Spot,
    /// The picture for which it was put into the lists
    pub(super) listed: u32,
    /// 1, or less when it is far away; and the distance squared, with which that was found
    pub fade: f32,
    pub distance: f32,
    /// How often its shadow map was drawn since it moved, counted up to [`STILL`], since `Lamp::maps_are_empty` was called for the
    /// so manieth time
    drawn: u8,
    drawn_since: u32,
    /// The lamp that this one is a side of, its number there, and the first of the six
    pub whole: *mut Lamp,
    pub number: i32,
    pub first: *mut Lamp,
    /// Its own six sides, or null
    pub sides: [*mut Lamp; 6],
    /// What it shines on, and how many places were looked for
    pub walls: Vec<Bounce>,
    walls_wanted: u32,
    /// The rooms that it reaches. Another thread can move a lamp while it is looked for.
    rooms: Mutex<Vec<u32>>,
}

const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Lamp, light) == 72 && size_of::<Light>() == 56 && offset_of!(Lamp, color) == 164 && offset_of!(Lamp, bounds) == 196 && offset_of!(Lamp, player) == 230);
    assert!(size_of::<Host>() == 8 * 8);
};

/// What is known about whether it is seen
pub struct Seen {
    /// The picture for which the graphics card is asked again
    pub next_test: u32,
    /// `ID3D11Query`
    pub question: Object,
    pub visible: bool,
    /// The card has not answered yet.
    pub pending: bool,
    /// Which filling of the picture for shadow maps it is in
    pub map: u16,
    /// From the camera to the middle of the lamp
    pub distance: f32,
}
/// Its shadow map
#[derive(Default)]
pub struct Map {
    pub view: Matrix,
    pub project: Matrix,
    pub combine: Matrix,
    /// Its place in the picture that lamps share
    pub size: u32,
    pub x: u32,
    pub y: u32,
    /// Something that is seen through throws a colored shadow.
    pub translucent: bool,
    pub frustum: Frustum,
}
/// Of the small shadows of Screen Space Shaders. Its shader finds the shadow by the slot.
pub struct Mark {
    /// From the eye, when it was last looked at
    pub distance: f32,
    /// Or -1
    pub slot: i8,
    /// The eye is outside of what it lights.
    pub outside: bool,
    /// The other five of a lamp that shines everywhere do not know its slot yet.
    pub tell: bool,
}

/// `XrRsLampHost`: what C++ does
#[repr(C)]
pub struct Host {
    /// `Device`, from `vCameraPosition` on, `Device.dwFrame`, `mInvView` and `mInvProject`
    pub(super) numbers: *const FrameNumbers,
    pub(super) frame: *const u32,
    pub(crate) from_view: *const Matrix,
    pub(crate) from_project: *const Matrix,
    pub(crate) make: unsafe extern "C-unwind" fn() -> *mut Lamp,
    pub(crate) free: unsafe extern "C-unwind" fn(Handle),
    /// Whether the thing is still in the game
    pub(crate) stands: unsafe extern "C-unwind" fn(Thing) -> bool,
    /// The level, for rays, or null
    pub(crate) level: unsafe extern "C-unwind" fn() -> *const LevelModel,
}
static HOST: AtomicPtr<Host> = AtomicPtr::new(null_mut());
/// Only for lamps that there are
pub(super) unsafe fn host<'a>() -> &'a Host {
    &*HOST.load(Ordering::Relaxed)
}

/// So many times the parts of the level in a shadow map are looked for after the lamp has moved.
const STILL: u8 = 32;
/// How often `maps_are_empty` was called
static EMPTIED: AtomicU32 = AtomicU32::new(0);

impl Deref for Lamp {
    type Target = Light;
    fn deref(&self) -> &Light {
        &self.light
    }
}
impl DerefMut for Lamp {
    fn deref_mut(&mut self) -> &mut Light {
        &mut self.light
    }
}

/// Where C++ is asked, it can read the lamp. So these have no reference to it, only its address.
impl Lamp {
    /// Where the game has put it, where it shines to and what is right of that
    pub fn told(&self) -> [Vec3; 3] {
        [self.told.position, self.told.direction, self.told.right]
    }

    fn new(owner: Handle, scene: *mut Scene, question: Object) -> Self {
        let told = Told { position: Vec3::new(0.0, -1000.0, 0.0), direction: Vec3::new(0.0, -1.0, 0.0), right: Vec3::ZERO };
        let Told { position, direction, right } = told;
        Lamp {
            owner,
            scene,
            ignore: null_mut(),
            decor: [null_mut(); 6],
            light: Light { kind: Kind::Point, ortho: false, position, direction, right, range: 8.0, cone: deg2rad(60.0), nearest: 0.1 },
            told,
            color: Vec3::splat(1.0),
            alpha: 1.0,
            attenuation: [0.0; 3],
            falloff: 0.0,
            bounds: Sphere::new(Vec3::ZERO, 0.0),
            beam_quality: 1.0,
            beam_strength: 1.0,
            beam_length: 1.0,
            fixed: false,
            active: false,
            shadow: false,
            beam: false,
            hud: false,
            asked: true,
            player: false,
            thrown: Default::default(),
            seen: Seen { next_test: 0, question, visible: true, pending: false, map: 0, distance: 0.0 },
            map: Map { size: LARGEST_MAP, ..Map::default() },
            mark: Mark { distance: 0.0, slot: -1, outside: false, tell: false },
            place: Matrix::IDENTITY,
            placed: 0,
            spot: Default::default(),
            listed: 0,
            fade: 1.0,
            distance: 0.0,
            drawn: 0,
            drawn_since: 0,
            whole: null_mut(),
            number: 0,
            first: null_mut(),
            sides: [null_mut(); 6],
            walls: Vec::new(),
            walls_wanted: 0,
            rooms: Mutex::default(),
        }
    }

    /// How it lights things
    pub(super) fn of_sky(&self) -> light_track::Light {
        let (light, position, range, attenuation) = ((self as *const Lamp).cast(), self.light.position, self.light.range, self.attenuation);
        light_track::Light { light, position, color: self.color, range, attenuation, falloff: self.falloff }
    }

    // ---- What the game says ----

    /// `set_active`
    unsafe fn activate(l: *mut Lamp, on: bool) {
        if (*l).active == on {
            return;
        }
        (*l).active = on;
        Self::appear(l, on);
        if on {
            Self::moved(l);
        }
    }
    unsafe fn move_to(l: *mut Lamp, to: Vec3, eps: f32) {
        if (*l).told.position.similar(to, eps) {
            return;
        }
        (*l).told.position = to;
        (*l).light.position = if (*l).hud { in_world(to) } else { to };
        Self::moved(l);
    }
    unsafe fn turn(l: *mut Lamp, direction: Vec3, right: Vec3, eps: f32) {
        let before = (*l).told.direction;
        let to = Told { direction: direction.normalize(), right: right.normalize(), ..(*l).told };
        (*l).told = to;
        ((*l).light.direction, (*l).light.right) = if (*l).hud { (turned_in_world(to.direction), turned_in_world(to.right)) } else { (to.direction, to.right) };
        if !similar(1.0, before.dot(direction), eps) {
            Self::moved(l);
        }
    }
    unsafe fn reach(l: *mut Lamp, range: f32) {
        let before = (*l).light.range;
        if similar(before, range, max(before * 0.1, EPS)) {
            return;
        }
        (*l).light.range = range;
        Self::moved(l);
    }
    unsafe fn open(l: *mut Lamp, cone: f32) {
        if similar((*l).light.cone, cone, EPS) {
            return;
        }
        (*l).light.cone = cone;
        Self::moved(l);
    }
    /// `set_hud_mode`
    unsafe fn take(l: *mut Lamp, in_hands: bool) {
        if (*l).hud == in_hands {
            return;
        }
        (*l).hud = in_hands;
        let light = &mut (*l).light;
        if in_hands {
            (light.position, light.direction, light.right) = (in_world(light.position), turned_in_world(light.direction), turned_in_world(light.right));
        } else {
            let told = (*l).told;
            (light.position, light.direction, light.right) = (told.position, told.direction, told.right);
        }
    }
    /// `set_texture`: the picture that a lamp with a cone throws. Null or empty: none
    unsafe fn throw(&mut self, picture: *const c_char) {
        self.thrown = Default::default();
        if picture.is_null() || *picture == 0 {
            return;
        }
        let shader = |sample| Held::over(xr_rs_shader_effect(Effect::LampSpot as u32, sample, picture));
        self.thrown[0] = shader(-1);
        let o = engine().options();
        if o.dx10_msaa {
            for i in 0..if o.dx10_msaa_opt { 1 } else { o.dx10_msaa_samples } {
                self.thrown[1 + i as usize] = shader(i as i32);
            }
        }
    }
    /// `set_color`
    pub(crate) fn paint(&mut self, color: Color) {
        (self.color, self.alpha) = (Vec3::new(color.r, color.g, color.b), color.a);
    }
    /// Its place, the direction it shines to and the one right of that, as the game says
    pub(crate) fn was_told(&self) -> [Vec3; 3] {
        [self.told.position, self.told.direction, self.told.right]
    }
    /// `set_volumetric`
    fn give_beam(&mut self, on: bool) {
        self.beam = on || ps_ssfx_volumetric.get()[0] > 0.0;
    }
    /// `set_shadow`: one that shines everywhere has six lamps for them.
    unsafe fn give_shadow(l: *mut Lamp, on: bool) {
        (*l).shadow = on;
        if (*l).light.kind != Kind::Point || on != (*l).sides[0].is_null() {
            return;
        }
        if !on {
            return Self::drop_sides(l);
        }
        Self::make_sides(l);
    }
    /// One that got its kind after its shadow has none yet.
    pub(super) unsafe fn need_sides(l: *mut Lamp) {
        if (*l).sides[0].is_null() {
            Self::make_sides(l);
        }
    }
    unsafe fn make_sides(l: *mut Lamp) {
        for (i, (up, direction)) in SIDES.into_iter().enumerate() {
            let [up, direction] = [up, direction].map(Vec3::from);
            let side = (host().make)();
            (*l).sides[i] = side;
            (*side).whole = l;
            (*side).light.kind = Kind::Side;
            (*side).shadow = true;
            (*side).light.nearest = (*l).light.nearest;
            Self::open(side, PI_DIV_2);
            Self::turn(side, direction, up.cross(direction), EPS);
        }
    }
    unsafe fn drop_sides(l: *mut Lamp) {
        for side in core::mem::replace(&mut (*l).sides, [null_mut(); 6]) {
            if !side.is_null() {
                (host().free)((*side).owner);
            }
        }
    }

    /// It reaches something else now.
    unsafe fn moved(l: *mut Lamp) {
        let Some(bounds) = (*l).light.bounds() else { return };
        (*l).bounds = bounds;
        Self::stand(l, bounds);
        if (*l).active {
            Self::look_for_walls(l);
        }
        Self::look_for_rooms(l);
        (*l).drawn = 0;
    }

    // ---- What it reaches ----

    /// `gi_generate`
    unsafe fn look_for_walls(l: *mut Lamp) {
        let wanted = if ps_r2_ls_flags.get() & R2FLAG_GI != 0 { ps_r2_GI_photons.get() as u32 } else { 0 };
        (*l).walls_wanted = wanted;
        let level = if wanted == 0 { core::ptr::null() } else { (host().level)() };
        (*l).walls = level.as_ref().map_or_else(Vec::new, |level| light::bounce(&(*l).light, level, wanted, ps_r2_GI_clip.get(), ps_r2_GI_refl.get()));
    }
    /// The same, if the setting is another one now
    pub(super) unsafe fn renew_walls(l: *mut Lamp) {
        if (*l).walls_wanted as i32 != ps_r2_GI_photons.get() {
            Self::look_for_walls(l);
        }
    }

    /// `get_sectors`. Only cones and those that shine everywhere ask for them.
    unsafe fn look_for_rooms(l: *mut Lamp) {
        let light = (*l).light;
        if !matches!(light.kind, Kind::Spot | Kind::Point) {
            return;
        }
        let Some(rooms) = sector::game().filter(|rooms| rooms.sector_count() > 1) else { return };
        let room = Self::room(l);
        if room == NONE {
            return;
        }
        let mut found = lock(&(*l).rooms);
        found.clear();
        found.push(room);
        let mut add = |room| {
            if !found.contains(&room) {
                found.push(room);
            }
        };
        if light.kind == Kind::Spot {
            rooms.within(&(*l).map.frustum, &mut add);
        } else {
            rooms.around(light.position, Vec3::splat(light.range), &mut add);
        }
    }
    /// `has_light_visible_from_sectors`: whether the scene shows a room that it reaches
    pub(super) unsafe fn is_in_rooms_of(l: *mut Lamp, scene: *mut Scene) -> bool {
        if sector::game().map_or(0, |rooms| rooms.sector_count()) <= 1 {
            return true;
        }
        if lock(&(*l).rooms).is_empty() {
            Self::look_for_rooms(l);
        }
        let rooms = lock(&(*l).rooms);
        rooms.iter().any(|&room| for_lamps::sees(scene, room))
    }

    // ---- For a picture ----

    /// `get_LOD`: how strong it still is, far away: 0 to 1. Only those with shadows fade.
    pub(super) unsafe fn fade_for(l: *mut Lamp, camera: Vec3) -> f32 {
        (*l).fade = 1.0;
        if (*l).shadow {
            let fade = light::fade(camera, &(*l).bounds, ps_r2_slight_fade.get(), r_ssaGLOD_start.get(), r_ssaGLOD_end.get());
            ((*l).fade, (*l).distance) = (fade.lod, fade.distance);
        }
        (*l).fade
    }
    /// `xform_calc`: where its body is, and what its shadow map shows. Once for each picture
    pub(super) fn put(&mut self, frame: u32) {
        if self.placed == frame {
            return;
        }
        self.placed = frame;
        self.place = self.light.place();
        self.light.look(&mut self.map);
    }
    /// Before the shadow maps of a side are drawn: all that `export_` takes from the whole lamp, but for whether it is seen
    pub(super) unsafe fn follow(side: *mut Lamp, whole: *mut Lamp, number: i32, frame: u32) {
        Self::move_to(side, (*whole).light.position, EPS);
        Self::share_room(side, whole);
        Self::reach(side, (*whole).light.range);
        {
            let (side, whole) = (&mut *side, &*whole);
            (side.color, side.alpha) = (whole.color, whole.alpha);
            (side.number, side.first) = (number, whole.sides[0]);
            side.active = whole.active;
            side.give_beam(whole.beam);
            (side.beam_quality, side.beam_length) = (whole.beam_quality, 1.0);
            side.beam_strength = ps_ssfx_volumetric.get()[1];
            (side.ignore, side.decor, side.asked) = (whole.ignore, whole.decor, whole.asked);
        }
        Self::take(side, (*whole).hud);
        (*side).put(frame);
    }

    /// There is nothing in the shadow maps of any lamp.
    pub(super) fn maps_are_empty() {
        EMPTIED.fetch_add(1, Ordering::Relaxed);
    }
    fn times_drawn(&self) -> u8 {
        if self.drawn_since == EMPTIED.load(Ordering::Relaxed) { self.drawn } else { 0 }
    }
    /// Whether what of the level is in its shadow map is to be looked for once more
    pub(super) fn is_new(&self) -> bool {
        self.times_drawn() < STILL
    }
    pub(super) fn count_drawn(&mut self) {
        self.drawn = self.times_drawn() + 1;
        self.drawn_since = EMPTIED.load(Ordering::Relaxed);
    }
    /// The things that alone throw shadows of it
    pub(super) unsafe fn decor<'a>(l: *mut Lamp) -> impl Iterator<Item = Thing> + 'a {
        (*l).decor.into_iter().filter(|&thing| !thing.is_null() && (host().stands)(thing))
    }
}

/// `cmNorm` and `cmDir`: what is up for each side, and where it shines to
const SIDES: [([f32; 3], [f32; 3]); 6] = [
    ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
    ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]),
    ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
    ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, 1.0, 0.0], [0.0, 0.0, -1.0]),
];

/// `hud_to_world`: things in hands are drawn as if by another camera.
unsafe fn in_world(v: Vec3) -> Vec3 {
    let (h, n) = (host(), &*host().numbers);
    let mut v = n.project_hud.transform_tiny(n.view.transform_tiny(v));
    v.z -= n.near;
    (*h.from_view).transform_tiny((*h.from_project).transform_tiny(v))
}
/// `hud_to_world_dir`
unsafe fn turned_in_world(v: Vec3) -> Vec3 {
    let (h, n) = (host(), &*host().numbers);
    let v = n.project_hud.transform_dir(n.view.transform_dir(v));
    (*h.from_view).transform_dir((*h.from_project).transform_dir(v))
}

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

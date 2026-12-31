//! What is seen of the weather: the sky and its clouds, rain with its splashes, the sun with its reflections in the lens, and
//! lightning. X-Ray had this in `CLensFlare`, `CEffect_Thunderbolt` and `CEffect_Rain` of the engine, and in `dxEnvironmentRender`,
//! `dxLensFlareRender`, `dxThunderboltRender` and `dxRainRender` of the renderer. How drops fly is in [`crate::rain`], where the sun
//! is seen in [`crate::sun_flare`], when lightning strikes in [`crate::thunderbolt`], what the weather is like in
//! [`crate::weather`] and [`crate::environment`].
//!
//! X-Ray engine source code by GSC Game World, for non-commercial use only.

mod lightning;
mod rain;
mod sky;
mod sun;

use super::detail_model::Small;
use super::engine::engine;
use super::painter::Out;
use crate::configs::Config;
use crate::file_system::game;
use crate::frustum::Frustum;
use crate::math::color::rgba;
use crate::math::scalar::i_floor;
use crate::math::{Matrix, Vec2, Vec3, Vec4};
use crate::rain::Rays;
use crate::stop::{if_thrown, until_thrown};
use crate::area::RayCache;
use crate::weather::Look;
use crate::weather_config;
use core::ffi::{c_char, c_void, CStr};
use core::mem::replace;
use core::ptr::null_mut;

use lightning::Storm;
use rain::Rain;
pub use sky::{SkyMix, SkyPictures};
use sky::SkyDrawer;
use sun::Suns;

/// `ref_sound` of the engine
type Sound = *mut c_void;

/// `XrRsOutdoorGame`: what the game does. All of it gets what the function was called with first. Below 0: the game threw.
#[repr(C)]
pub struct Game {
    pub(crate) rays: Rays,
    /// How much light comes from the sun along ray `i`. May remember in `cache` what hid it.
    pub(crate) sun_ray: unsafe extern "C" fn(*mut c_void, dir: &Vec3, cache: &mut RayCache) -> f32,
    /// Never null. `for_minds`: those who hear it know what kind of sound it is.
    pub(crate) sound: unsafe extern "C" fn(name: *const c_char, for_minds: bool) -> Sound,
    pub(crate) sound_delete: unsafe extern "C" fn(Sound),
    /// So far away, after so many seconds, from there. Scripts may have a word in it.
    pub(crate) thunder: unsafe extern "C" fn(*mut c_void, Sound, distance: f32, delay: f32, from: &Vec3) -> i32,
    /// Plays until it ends. How loud, as scripts want it; it is silent if they want nothing
    pub(crate) rain_begins: unsafe extern "C" fn(*mut c_void, Sound) -> f32,
    pub(crate) rain_volume: unsafe extern "C" fn(Sound, f32),
    /// Whether it plays
    pub(crate) rain_playing: unsafe extern "C" fn(Sound) -> bool,
    pub(crate) rain_ends: unsafe extern "C" fn(Sound),
    /// Stops the game.
    pub(crate) stop: unsafe extern "C" fn(what: *const c_char, which: *const c_char),
    /// Where the player looks from, and the clocks
    pub(crate) place: unsafe extern "C" fn(to: &mut Place),
    /// Null if there is no level
    pub(crate) level: unsafe extern "C" fn() -> *const c_char,
    /// Is something in the way? 1 if it is. There is a level that can be asked for rays.
    pub(crate) blocked: unsafe extern "C" fn(*mut c_void, start: &Vec3, dir: &Vec3, range: f32, cache: &mut RayCache) -> i32,
    /// The clock of the game goes on from here, as fast as said.
    pub(crate) clock: unsafe extern "C" fn(milliseconds: i32, factor: f32),
}
impl Game {
    pub(crate) fn sound(&self, name: &CStr, for_minds: bool) -> Sound {
        // SAFETY: a text
        unsafe { (self.sound)(name.as_ptr(), for_minds) }
    }
    pub(crate) fn place(&self) -> Place {
        let mut place = core::mem::MaybeUninit::zeroed();
        // SAFETY: C++ writes all of it, and nothing but numbers and addresses is in it.
        unsafe {
            (self.place)(&mut *place.as_mut_ptr());
            place.assume_init()
        }
    }
    /// The name of the level, if there is one
    pub(crate) fn level(&self) -> Option<&CStr> {
        // SAFETY: a text or null
        unsafe {
            let name = (self.level)();
            (!name.is_null()).then(|| CStr::from_ptr(name))
        }
    }
    /// # Safety
    /// `ctx` is what the function was called with first.
    pub(crate) unsafe fn blocked(&self, ctx: *mut c_void, start: &Vec3, dir: &Vec3, range: f32, cache: &mut RayCache) -> bool {
        let answer = (self.blocked)(ctx, start, dir, range, cache);
        if_thrown(answer < 0);
        answer != 0
    }
    pub(crate) fn set_clock(&self, milliseconds: i32, factor: f32) {
        // SAFETY: what it is for
        unsafe { (self.clock)(milliseconds, factor) }
    }
    /// A config of the weather
    fn config(&self, name: &CStr) -> Config {
        Config::of_file(&game::files().path_in(c"$game_config$", name.to_bytes()))
    }
    /// A small model of the game
    fn model(&self, name: &CStr) -> Small {
        let files = game::files();
        let read = files.open(&files.path_in(c"$game_meshes$", name.to_bytes())).and_then(|file| Small::read(&file));
        read.unwrap_or_else(|| {
            // SAFETY: texts
            unsafe { (self.stop)(c"A small model is not there or broken".as_ptr(), name.as_ptr()) };
            Small::none()
        })
    }
}

/// `XrRsOutdoorPlace`: from where all is seen, and when
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Place {
    pub full_transform: Matrix,
    pub eye: Vec3,
    pub right: Vec3,
    pub top: Vec3,
    pub dir: Vec3,
    /// The light that reaches the player from each side, or null
    pub light: *const [f32; 6],
    pub seen: *const Frustum,
    /// `Device.dwFrame`, `dwTimeGlobal`, `dwTimeDelta`, `fTimeGlobal` and `fTimeDelta`
    pub number: u32,
    pub time: u32,
    pub time_delta: u32,
    pub clock: f32,
    pub dt: f32,
    /// The level can be asked for rays.
    pub level: bool,
    /// Screen Space Shaders have their own rain.
    pub sss_rain: bool,
    pub spare: [u8; 2],
}
impl Place {
    /// `look`, `sun` and `storm`: the weather that is on
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame<'a>(
        &self, game: &'a Game, ctx: *mut c_void, look: *mut Look, sun: &'a CStr, storm: &'a CStr, time_factor: f32, paused: bool,
    ) -> Frame<'a> {
        let Place { full_transform, eye, right, top, dir, light, number, time, time_delta, clock, dt, level, sss_rain, .. } = *self;
        let (sun, storm) = (sun.as_ptr(), storm.as_ptr());
        Frame { game, ctx, look, sun, storm, light, full_transform, eye, right, top, dir, number, time, time_delta, clock, dt, time_factor, paused, level, sss_rain, spare: 0 }
    }
    /// # Safety
    /// `seen` is there.
    pub(crate) unsafe fn view<'a>(&self, look: &'a Look, weight: f32) -> View<'a> {
        let Place { eye, right, top, dt, seen, sss_rain, .. } = *self;
        View { look, weight, eye, right, top, step: dt, seen: &*seen, sss_rain }
    }
}

/// What is told of a frame
#[repr(C)]
pub struct Frame<'a> {
    game: &'a Game,
    ctx: *mut c_void,
    /// `CurrentEnv`. Lightning changes it.
    look: *mut Look,
    /// Kinds of sun and lightning of the weather. They may be empty.
    sun: *const c_char,
    storm: *const c_char,
    /// The light that reaches the player from each side, or null
    light: *const [f32; 6],
    full_transform: Matrix,
    eye: Vec3,
    right: Vec3,
    top: Vec3,
    dir: Vec3,
    /// `Device.dwFrame`, `dwTimeGlobal`, `dwTimeDelta`, `fTimeGlobal` and `fTimeDelta`
    number: u32,
    time: u32,
    time_delta: u32,
    clock: f32,
    dt: f32,
    /// How fast the time of the day goes
    time_factor: f32,
    paused: bool,
    /// The level can be asked for rays
    level: bool,
    /// Screen Space Shaders have their own rain
    sss_rain: bool,
    spare: u8,
}
/// From where it is drawn
#[repr(C)]
pub struct View<'a> {
    look: &'a Look,
    /// Weight of the second one of two weathers
    weight: f32,
    eye: Vec3,
    right: Vec3,
    top: Vec3,
    /// Seconds since the last picture
    step: f32,
    seen: &'a Frustum,
    sss_rain: bool,
}
const _: () = assert!(size_of::<Game>() == 144 && size_of::<Frame>() == 192 && size_of::<View>() == 72 && size_of::<Place>() == 152);

/// Screen Space Shaders have their own rain.
pub(crate) fn sss_rain() -> bool {
    engine().options().ssfx.rain
}

/// `XrRsOutdoors`
pub struct Outdoors {
    sky: SkyDrawer,
    /// Null, or a `Box`: rain falls on another thread
    effects: *mut Effects,
}
/// While there are weathers
struct Effects {
    sun: Suns,
    storm: Storm,
    rain: Rain,
}

/// `FVF::LIT`
#[repr(C)]
pub(super) struct Corner {
    pub p: Vec3,
    pub color: u32,
    pub uv: Vec2,
}
/// Four corners of a picture
type Flat = [Corner; 4];

/// A picture around a place, with half its size to the right and up
fn flat(center: Vec3, x: Vec3, y: Vec3, color: u32) -> Flat {
    let at = |p: Vec3, u: f32, v: f32| Corner { p, color, uv: Vec2::new(u, v) };
    [
        at(center.add(x).sub(y), 0.0, 0.0),
        at(center.add(x).add(y), 0.0, 1.0),
        at(center.sub(x).sub(y), 1.0, 0.0),
        at(center.sub(x).add(y), 1.0, 1.0),
    ]
}

/// A color with parts from 0 to 1
fn packed(c: Vec4) -> u32 {
    let byte = |x: f32| i_floor(x * 255.0).clamp(0, 255) as u32; // brighter than 1 would change the other colours
    rgba(byte(c.x), byte(c.y), byte(c.z), byte(c.w))
}

/// Writes the model at that place. `moved`: its picture is moved. `first`: how many vertices are in the buffer already.
///
/// # Safety
/// There is room for all of it.
unsafe fn put(model: &Small, place: &Matrix, color: u32, moved: Option<Vec2>, first: u32, vertices: &mut Out<Corner>, indices: &mut Out<u16>) {
    for v in model.vertices() {
        // Adding 0 is not the same as adding nothing: it makes 0 of -0.
        let uv = moved.map_or(v.uv, |m| Vec2::new(v.uv.x + m.x, v.uv.y + m.y));
        vertices.put(Corner { p: place.transform_tiny(v.p), color, uv });
    }
    for &i in model.indices() {
        indices.put(i.wrapping_add(first as u16));
    }
}

/// The section of a config that has to be there
fn section<'a>(config: &'a weather_config::Config, name: &'a CStr) -> weather_config::Section<'a> {
    weather_config::Section::new(config, name)
}

// ---- What `crate::environment` calls. ------------------
// Only the thread that draws calls these, but for `xr_rs_outdoors_drops`. So nothing here borrows all of `Outdoors`.

pub fn xr_rs_outdoors_new() -> *mut Outdoors {
    Box::into_raw(Box::new(Outdoors { sky: SkyDrawer::new(), effects: null_mut() }))
}
/// # Safety
/// `o` is from [`xr_rs_outdoors_new`] and gone afterwards.
pub unsafe fn xr_rs_outdoors_free(o: *mut Outdoors) {
    xr_rs_outdoors_unload(o);
    drop(Box::from_raw(o));
}
/// There are weathers now.
/// # Safety
/// `o` is a living one, here and below. What `Frame` and `View` point to is there.
pub unsafe fn xr_rs_outdoors_load(o: *mut Outdoors, game: &'static Game) {
    (*o).sky.use_brightness(true);
    if (*o).effects.is_null() {
        // The renderer knows already whether Screen Space Shaders have their own rain, `IGame_Persistent::ssfx_rain` only from the
        // first frame on. Rain first: it draws a random number.
        let rain = Rain::new(game, engine().options().ssfx.rain);
        (*o).effects = Box::into_raw(Box::new(Effects { sun: Suns::new(game), storm: Storm::new(game), rain }));
    }
}
/// While no other thread is in here
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_unload(o: *mut Outdoors) {
    let effects = replace(&mut (*o).effects, null_mut());
    if !effects.is_null() {
        drop(Box::from_raw(effects));
    }
    (*o).sky.use_brightness(false);
}
/// Whether there are weathers
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_loaded(o: *const Outdoors) -> bool {
    !(*o).effects.is_null()
}
/// Rain is heard and flares are seen as if they had just begun.
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_begin_anew(o: *mut Outdoors) {
    if !(*o).effects.is_null() {
        (*(*o).effects).rain.sound.stop();
        (*(*o).effects).sun.forget();
    }
}
/// The rain is heard as if it had just begun.
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_rain_anew(o: *mut Outdoors) {
    if !(*o).effects.is_null() {
        (*(*o).effects).rain.sound.stop();
    }
}
/// Reads this kind of sun flares if nobody has yet.
/// # Safety
/// See above. There are weathers.
pub unsafe fn xr_rs_outdoors_sun_kind(o: *mut Outdoors, name: *const c_char) {
    (*(*o).effects).sun.kind(CStr::from_ptr(name));
}
/// The same for lightning
/// # Safety
/// See above. There are weathers.
pub unsafe fn xr_rs_outdoors_storm_kind(o: *mut Outdoors, name: *const c_char) {
    (*(*o).effects).storm.kind(CStr::from_ptr(name));
}
/// A script wants a bolt of this collection. False if there is none, or another one is wanted already
/// # Safety
/// See above. There are weathers.
pub unsafe fn xr_rs_outdoors_want_bolt(o: *mut Outdoors, name: *const c_char, wanted: &crate::thunderbolt::Wanted) -> bool {
    (*(*o).effects).storm.want(CStr::from_ptr(name), wanted)
}
/// `OnFrame` of all three. Leaves early if the game threw.
/// # Safety
/// See above. There are weathers.
pub unsafe fn xr_rs_outdoors_frame(o: *mut Outdoors, frame: &Frame) {
    let effects = (*o).effects;
    until_thrown(|| {
        (*effects).sun.frame(frame);
        (*effects).storm.frame(frame);
        (*effects).rain.sound.frame(frame);
    });
}
/// The drops fall. On any thread, also while the others are called, but for `load`, `unload` and `free`
/// # Safety
/// See above. There are weathers.
pub unsafe fn xr_rs_outdoors_drops(o: *const Outdoors, frame: &Frame) {
    let rain = &raw const (*(*o).effects).rain;
    until_thrown(|| (*rain).falling.frame(frame));
}
/// How much of the sky is seen from where the player is, and how loud the rain is
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_rain(o: *const Outdoors, open: &mut f32, volume: &mut f32) {
    (*open, *volume) = if (*o).effects.is_null() { (0.0, 0.0) } else { (*(*o).effects).rain.sound.now() };
}

/// The device was reset.
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_make_shaders(o: *mut Outdoors) {
    (*o).sky.make_shaders();
}
/// Other shaders use the sky too.
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_show_sky(o: *mut Outdoors, mix: &SkyMix) {
    (*o).sky.show(mix);
}
/// `motion`: only how it moves over the picture. Otherwise with the sun
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_draw_sky(o: *mut Outdoors, view: &View, mix: &SkyMix, motion: bool) {
    let effects = (*o).effects;
    (*o).sky.draw(view, mix, motion, || {
        if !effects.is_null() {
            (*effects).sun.draw(view, sun::Parts::SUN);
        }
    });
}
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_draw_clouds(o: *mut Outdoors, view: &View, mix: &SkyMix) {
    (*o).sky.draw_clouds(view, mix);
}
/// The reflections of the sun in the lens, and the light around it
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_draw_flares(o: *mut Outdoors, view: &View) {
    if !(*o).effects.is_null() {
        (*(*o).effects).sun.draw(view, sun::Parts::FLARES_AND_LIGHT);
    }
}
/// Rain and lightning
/// # Safety
/// See above.
pub unsafe fn xr_rs_outdoors_draw_last(o: *mut Outdoors, view: &View) {
    if !(*o).effects.is_null() {
        (*(*o).effects).rain.falling.draw(view);
        (*(*o).effects).storm.draw(view);
    }
}

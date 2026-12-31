//! The weather and the time of day as a whole: `CEnvironment` and its descriptions, from `src/xrEngine/Environment.cpp` and
//! `Environment_misc.cpp`. What it is made of is read in [`load`], which part of it is on is in [`crate::weather_lists`], the
//! arithmetic in [`crate::weather`], and what is seen and heard of it in [`crate::graphics::outdoors`].
//!
//! C++ reads and writes the beginning of [`Environment`] and of [`Description`], and nothing else:
//! `src/xrEngine/Environment.h`. Scripts and sounds may ask the game for anything while a frame goes on, so that nothing here
//! borrows all of an [`Environment`] meanwhile.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

mod load;
mod sky;
mod world;
pub(crate) use world::seen;

use crate::ambients::Ambient;
use crate::configs::{self, Config};
use crate::engine_cpp::{during, During};
use crate::engine_settings::{ps_r2_sun_shafts_min, ps_r2_sun_shafts_value, psVisDistance, ssfx_wetness_multiplier};
use crate::graphics::outdoors::{Game, Outdoors, SkyMix, SkyPictures, View};
use crate::graphics::painter::{self, TextureRef};
use crate::graphics::textures::Texture;
use crate::graphics::settings::ps_ssfx_wind_trees;
use crate::math::scalar::{clamp, i_floor};
use crate::math::{Vec2, Vec3, Vec4};
use crate::shader_bus_ffi::{self as bus, Texts};
use crate::stop::until_thrown;
use crate::area::RayCache;
use crate::weather::{config_sun_dir, mix, move_wind, normalize_time, Boost, Curve, Env, Look, MixerExtra, Settings};
use crate::weather_lists::{Lists, Now, Status};
use core::ffi::{c_char, c_void, CStr};
use core::mem::offset_of;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::{Acquire, Relaxed, Release}};
use std::ffi::CString;

/// How fast the wind changes at most
const MAX_NOISE_FREQ: f32 = 0.03;

/// The begin of `CEnvDescriptor`
#[repr(C)]
#[derive(Clone)]
struct Shown {
    env: Env,
    look: Look,
    /// Of the [`Lists`]
    ambient: *const Ambient,
}

/// What the weather is like at one time of the day: `CEnvDescriptor`. The [`Lists`] have it by its [`Env`].
#[repr(C)]
#[derive(Clone)]
struct Description {
    shown: Shown,
    pictures: SkyPictures,
    names: Names,
}
/// Each may be empty.
#[derive(Clone, Default)]
struct Names {
    sky: CString,
    reflected: CString,
    clouds: CString,
    sun: CString,
    storm: CString,
}

/// What is on now, between two descriptions: `CEnvDescriptorMixer`
#[repr(C)]
pub(crate) struct Mixed {
    shown: Shown,
    extra: MixerExtra,
    /// What is drawn
    pictures: SkyMix,
    /// What scripts have chosen themselves
    names: Names,
}

/// `CEnvironment`. C++ knows it up to `sun`.
#[repr(C)]
pub struct Environment {
    now: *const Now,
    /// Null until there are weathers for the first time
    current: *mut Mixed,
    /// The device was reset, so shaders are made anew before the next picture.
    shaders_are_old: i32,
    wind_strength: f32,
    /// `wind_gust_factor`: the sounds and effects around the player set it, as they do `blast`.
    wind_gust: f32,
    wetness: f32,
    wind_anim: Vec4,
    blast: Vec3,
    /// Scripts may stop the weather, and change it by hand.
    paused: bool,
    boost: Boost,
    /// Where the sun is at each hour, in degrees
    sun: [Vec2; 24],

    game: &'static Game,
    lists: Lists,
    sky: *mut Outdoors,
    wind: Curve,
    ambients: Source,
    channels: Config,
    effects: Config,
    suns: Config,
    lanes: Lanes,
}
const _: () = assert!(size_of::<Shown>() == 200 && core::mem::offset_of!(Mixed, pictures) == 216);
const _: () = assert!(core::mem::offset_of!(Environment, boost) == 64 && core::mem::offset_of!(Environment, sun) == 92);

/// `wind_strength_factor`, which anomalies change for a while. There is a weather as long as there are objects.
pub(crate) fn wind() -> *mut f32 {
    let e = OF_GAME.load(Acquire);
    assert!(!e.is_null(), "there is no weather");
    // SAFETY: it stays until no object is left.
    unsafe { &raw mut (*e).wind_strength }
}

/// Where the wind blows, as a speed
pub(crate) fn gust() -> Vec3 {
    // SAFETY: as above
    unsafe { (*OF_GAME.load(Acquire)).blast.mul(*wind()) }
}

/// What the renderer reads of it
impl Environment {
    /// Seconds of the day
    pub(crate) fn game_time(&self) -> f32 {
        // SAFETY: the lists have it as long as this.
        unsafe { (*self.now).game_time }
    }
    /// What is on now. None until there are weathers
    pub(crate) fn look(&self) -> Option<&Look> {
        // SAFETY: only the main thread changes it, between pictures.
        unsafe { self.current.as_ref() }.map(|now| &now.shown.look)
    }
    /// How much of the second description there is in it
    pub(crate) fn weight(&self) -> f32 {
        // SAFETY: as above
        unsafe { self.current.as_ref() }.map_or(0.0, |now| now.extra.weight)
    }
    pub(crate) fn wetness(&self) -> &f32 {
        &self.wetness
    }
    /// How strong it is for grass
    pub(crate) fn wind_strength(&self) -> f32 {
        self.wind_strength
    }
    /// How far it has blown
    pub(crate) fn wind_anim(&self) -> &Vec4 {
        &self.wind_anim
    }
    /// The two small pictures of the sky that light everything
    pub(crate) fn reflected(&self) -> [*mut Texture; 2] {
        // SAFETY: as above
        let Some(now) = (unsafe { self.current.as_ref() }) else { return [null_mut(); 2] };
        [&now.pictures.from, &now.pictures.to].map(|sky| sky.reflected.as_ref().map_or(null_mut(), TextureRef::address))
    }
    /// For shaders: where [`Environment::current`] is, and where in it the look and the weight are
    pub(crate) fn for_shaders(&self) -> (*const *const u8, [usize; 2]) {
        ((&raw const self.current).cast(), [offset_of!(Mixed, shown) + offset_of!(Shown, look), offset_of!(Mixed, extra)])
    }
}

/// A config of sounds and effects around the player
struct Source {
    path: CString,
    config: Config,
}

/// What shaders of mods read of the weather, once one of them declares it
struct Lanes {
    sun_is_seen: u32,
    sky_is_open: u32,
    /// What hid the sun last, and in which level
    cache: RayCache,
    level: CString,
}
impl Lanes {
    fn new() -> Self {
        let lane = |id: &CStr, description: &CStr| {
            let texts = Texts { id: id.as_ptr(), owner: c"engine".as_ptr(), description: description.as_ptr(), source: c"engine".as_ptr() };
            // SAFETY: these texts stay.
            unsafe { bus::xr_rs_sb_register(bus::game(), &texts, 0) }
        };
        Lanes {
            sun_is_seen: lane(c"engine_sun_los", c"1 when nothing blocks the ray from the camera toward the sun, else 0"),
            sky_is_open: lane(c"engine_sky_open", c"open sky over the view entity from 0 to 1, the value level.rain_hemi returns"),
            cache: RayCache::NONE,
            level: CString::default(),
        }
    }
}
fn is_declared(lane: u32) -> bool {
    // SAFETY: the bus of the game stays.
    unsafe { bus::xr_rs_sb_declared(bus::game(), lane) }
}
fn tell(lane: u32, x: f32) {
    let value = Vec4 { x, y: 0.0, z: 0.0, w: 0.0 };
    // SAFETY: a value has the layout of a vector.
    unsafe { bus::xr_rs_sb_set(bus::game(), lane, (&raw const value).cast()) };
}

/// Says in the log why the weather is not the one that was asked for.
fn report(status: Status, name: &[u8]) {
    match status {
        Status::Unknown => configs::log(&[b"! Invalid weather name: ", name].concat()),
        Status::NoName => configs::log(b"! Empty weather name"),
        _ => {}
    }
}
const BEFORE: &[u8] = b"the one before the effect";

impl Description {
    /// The one of a list, which are the only ones that have an [`Env`] there
    unsafe fn of<'a>(env: *mut Env) -> &'a mut Description {
        &mut *env.cast()
    }
    /// All but its times
    fn copy(&mut self, from: &Description) {
        let env = self.shown.env;
        *self = from.clone();
        self.shown.env = env;
    }
}

impl Environment {
    /// Drawn anew: rain and flares begin again.
    unsafe fn invalidate_effects(&mut self) {
        sky::begin_anew(self.sky);
    }

    unsafe fn invalidate(&mut self) {
        self.lists.invalidate();
        self.invalidate_effects();
    }

    /// False if there is no weather of that name
    unsafe fn set_weather(&mut self, name: &CStr, forced: bool) -> bool {
        let status = self.lists.set_weather(name, forced);
        report(status, name.to_bytes());
        if status == Status::Done && forced {
            self.invalidate_effects();
        }
        status == Status::Done
    }

    unsafe fn start_effect(&mut self, name: &CStr) -> bool {
        let started = self.lists.start_effect(name);
        match started.status {
            Status::Done => {}
            Status::Busy => return false,
            Status::NoName => {
                configs::stop(b"! Empty weather effect name");
                return true;
            }
            Status::Unknown => {
                configs::stop(&[b"Invalid weather effect name. ", name.to_bytes()].concat());
                return false;
            }
            Status::NoEntries => {
                let name = name.to_bytes();
                configs::log(&[b"! Weather effect '", name, b"' or the weather before it has no entries: goes on without the effect"].concat());
                return false;
            }
        }
        for [to, from] in started.copies {
            // The last one can be the first one too.
            if to != from {
                let from = Description::of(from).clone();
                Description::of(to).copy(&from);
            }
        }
        true
    }

    fn stop_effect(&mut self) {
        let status = self.lists.stop_effect();
        report(status, BEFORE);
    }

    /// `lerp`: ends an effect whose time is over, moves on with the clock, and mixes. The description that is nearer
    unsafe fn mix(&mut self, eye: Vec3, dt: f32) -> *mut Env {
        let now = self.lists.frame(eye);
        report(now.status, BEFORE);
        let [a, b] = now.from;
        if a.is_null() || b.is_null() {
            configs::stop(b"There is no weather");
            return a;
        }
        if !self.paused {
            let current = &mut *self.current;
            let [from, to] = [a, b].map(|env| &*Description::of(env));
            current.pictures.change(&from.pictures, &to.pictures);
            let [wetting, drying, _] = ssfx_wetness_multiplier.get();
            let settings = Settings {
                vis_distance: psVisDistance.get(),
                sun_shafts_min: ps_r2_sun_shafts_min.get(),
                sun_shafts_value: ps_r2_sun_shafts_value.get(),
                wetting,
                drying,
                time_delta: dt,
                boost: self.boost,
            };
            let (look, wetness) = (&mut current.shown.look, &mut self.wetness);
            mix(&from.shown.look, &to.shown.look, now.weight, &now.modifier, now.power, &settings, look, &mut current.extra, wetness);
        }
        if now.weight < 0.5 { a } else { b }
    }

    unsafe fn move_sun(&mut self) {
        let dir = config_sun_dir(self.lists.now.game_time, &self.sun);
        (*self.current).shown.look.sun_dir = dir;
        if ![dir.x, dir.y, dir.z].iter().all(|v| *v == 0.0 || v.is_normal()) {
            configs::stop(b"_valid(CurrentEnv->sun_dir)");
        }
    }

    /// `OnFrame`. Leaves early if the game threw.
    unsafe fn frame(e: *mut Environment, ctx: *mut c_void) {
        let game = (*e).game;
        if game.level().is_none() {
            return;
        }
        let place = game.place();
        let look = &raw mut (*(*e).current).shown.look;
        (*e).wind_anim = move_wind((*e).wind_anim, (*look).wind_velocity, (*look).wind_direction, ps_ssfx_wind_trees.get()[3], place.dt);
        let nearer = (*e).mix(place.eye, place.dt);
        (*e).wind.frequency = (*e).wind_gust * MAX_NOISE_FREQ;
        (*e).wind_strength = clamp((*e).wind.go_on(place.clock) + 0.5, 0.0, 1.0);

        // Its names, kept while scripts can change them
        let names = if (*e).paused {
            (*(*e).current).names.clone()
        } else {
            (*e).move_sun();
            Description::of(nearer).names.clone()
        };
        let time_factor = (*e).lists.now.time_factor;
        sky::frame((*e).sky, &place.frame(game, ctx, look, &names.sun, &names.storm, time_factor, (*e).paused));

        let lanes = &raw mut (*e).lanes;
        if is_declared((*lanes).sun_is_seen) && place.level {
            // What hid the sun in another level is not here.
            let level = game.level().unwrap_or_default();
            if (*lanes).level.as_c_str() != level {
                ((*lanes).level, (*lanes).cache) = (level.into(), RayCache::NONE);
            }
            let to_sun = (*look).sun_dir.neg().normalize();
            let blocked = game.blocked(ctx, &place.eye, &to_sun, 500.0, &mut (*lanes).cache);
            tell((*lanes).sun_is_seen, if blocked { 0.0 } else { 1.0 });
        }
        if is_declared((*lanes).sky_is_open) {
            let (mut open, mut volume) = (0.0, 0.0);
            sky::rain((*e).sky, &mut open, &mut volume);
            tell((*lanes).sky_is_open, open);
        }
        sky::show_sky((*e).sky, &(*(*e).current).pictures);
    }

    /// Of the pictures `names`, those that have a name. While the weather is stopped they are seen at once.
    unsafe fn load_pictures(&mut self, names: &Names, to: &mut SkyPictures) {
        let all = [&*names.sky, &*names.reflected, &*names.clouds];
        sky::load_pictures(to, &all);
        if self.paused {
            to.load_sky();
            let shown = &mut (*self.current).pictures;
            for at in [&mut shown.from, &mut shown.to] {
                for (name, at, new) in [
                    (all[0], &mut at.sky, &to.sky),
                    (all[1], &mut at.reflected, &to.reflected),
                    (all[2], &mut at.clouds, &to.clouds),
                ] {
                    if !name.is_empty() {
                        at.clone_from(new);
                    }
                }
            }
        }
    }

    /// Reads this kind of sun if it is new
    unsafe fn sun_kind(&mut self, name: &CStr) -> CString {
        if !name.is_empty() {
            sky::sun_kind(self.sky, name.as_ptr());
        }
        name.into()
    }
    /// The same for lightning
    unsafe fn storm_kind(&mut self, name: &CStr) -> CString {
        if !name.is_empty() {
            sky::storm_kind(self.sky, name.as_ptr());
        }
        name.into()
    }

    /// `set_weather_value_string`: scripts choose something for the weather that is on now. False if there is no such thing.
    unsafe fn set_text(&mut self, what: &[u8], value: &CStr) -> bool {
        let current = self.current;
        let names = &raw mut (*current).names;
        match what {
            b"clouds_texture" if (*names).clouds.as_c_str() != value => (*names).clouds = value.into(),
            b"sky_texture" if (*names).sky.as_c_str() != value => {
                (*names).sky = value.into();
                (*names).reflected = load::small(value);
            }
            b"clouds_texture" | b"sky_texture" => return true,
            b"sun" => {
                (*names).sun = self.sun_kind(value);
                return true;
            }
            b"thunderbolt_collection" => {
                (*names).storm = self.storm_kind(value);
                return true;
            }
            b"ambient" => {
                (*current).shown.ambient = self.ambient_of(value);
                return true;
            }
            _ => return false,
        }
        // Another weather takes the place of these pictures with the next frame, unless it is stopped.
        self.load_pictures(&(*names).clone(), &mut SkyPictures::default());
        true
    }

    /// `get_weather_value_string`
    unsafe fn text(&self, what: &[u8]) -> &CStr {
        let current = &*self.current;
        match what {
            b"clouds_texture" => &current.names.clouds,
            b"sky_texture" => &current.names.sky,
            b"ambient" => current.shown.ambient.as_ref().map_or(c"", |a| &a.name),
            _ => c"",
        }
    }

    /// Draws if there is a level.
    unsafe fn draw(&self, what: impl FnOnce(*mut Outdoors, &View, &SkyMix)) {
        if self.game.level().is_some() {
            let current = &*self.current;
            what(self.sky, &self.game.place().view(&current.shown.look, current.extra.weight), &current.pictures);
        }
    }
}

// ---- C interface, declared in src/xrEngine/Environment.h ---------------------------------------------

unsafe fn name<'a>(text: *const c_char) -> &'a CStr {
    if text.is_null() { c"" } else { CStr::from_ptr(text) }
}

// ---- for the game around the level ----

impl Environment {
    /// How strong the wind is, how much of it is a gust, and from where it comes. Whoever plays gusts changes it.
    pub(crate) fn blows(&mut self) -> (&mut f32, &mut f32, &mut Vec3) {
        (&mut self.wind_strength, &mut self.wind_gust, &mut self.blast)
    }
    /// The sounds and effects of one of the two descriptions, or null
    ///
    /// # Safety
    /// There are weathers.
    pub(crate) unsafe fn around(&self, which: usize) -> *const Ambient {
        if self.paused { (*self.current).shown.ambient } else { (*self.lists.now.current[which].cast::<Shown>()).ambient }
    }
}

/// The one that the game has
static OF_GAME: AtomicPtr<Environment> = AtomicPtr::new(null_mut());

/// How far one can see, how far away the fog hides everything, and how the wind moves things. Any thread
pub(crate) fn seen_from_afar() -> Option<(f32, f32, Vec4)> {
    // SAFETY: it stays until the game has ended.
    unsafe {
        let e = OF_GAME.load(Acquire);
        if e.is_null() || (*e).current.is_null() {
            return None;
        }
        let look = &raw const (*(*e).current).shown.look;
        Some(((*look).far_plane, (*look).fog_distance, (*e).wind_anim))
    }
}
/// The drops of the rain fall. Any thread
pub(crate) unsafe fn rain_falls() {
    let e = OF_GAME.load(Acquire);
    if !e.is_null() {
        during(During::RainFalls, || xr_rs_environment_drops(e, null_mut()));
    }
}
/// The picture has started anew.
pub(crate) unsafe fn renew_shaders() {
    let e = OF_GAME.load(Acquire);
    if !e.is_null() {
        (*e).shaders_are_old = 1;
    }
}
/// Reads the changes inside the level again. How many there are
pub(crate) unsafe fn reload_modifiers() -> Option<u32> {
    let e = OF_GAME.load(Acquire);
    (!e.is_null()).then(|| xr_rs_environment_reload_modifiers(e))
}

/// The shader bus is there already.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_environment_new(game: Option<&'static Game>) -> *mut Environment {
    let is_of_game = game.is_none();
    let game = game.unwrap_or(&world::GAME);
    // SAFETY: the renderer is there.
    unsafe {
        let sky = sky::new();
        let lanes = Lanes::new();
        let wind = Curve::new(painter::random().rand_i_range(0, 0xffff), 2, 0.66666);
        let config = |name| Source::of(name).config;
        let e = Box::into_raw(Box::new(Environment {
            now: null(),
            current: null_mut(),
            shaders_are_old: 0,
            wind_strength: 0.0,
            wind_gust: 0.0,
            wetness: 0.0,
            wind_anim: Vec4::default(),
            blast: Vec3::new(1.0, 0.0, 0.0),
            paused: false,
            boost: Boost::default(),
            sun: [Vec2::default(); 24],
            game,
            lists: Lists::new(),
            sky,
            wind,
            ambients: Source::of(b"environment\\ambients.ltx"),
            channels: config(b"environment\\sound_channels.ltx"),
            effects: config(b"environment\\effects.ltx"),
            suns: config(b"environment\\sun_positions.ltx"),
            lanes,
        }));
        (*e).now = &raw const (*e).lists.now;
        if is_of_game {
            OF_GAME.store(e, Release);
        }
        e
    }
}

/// The weather of the game, from its start to its end. Only the main thread changes it.
pub(crate) fn now() -> *mut Environment {
    OF_GAME.load(Relaxed)
}

/// What scripts ask and change. SAFETY of all: there is weather, see [`now`], and nobody else has it meanwhile.
impl Environment {
    /// Null before there are weathers
    pub(crate) unsafe fn mixed(e: *mut Environment) -> *mut Mixed {
        (*e).current
    }
    /// What a weather that scripts hold looks like
    pub(crate) unsafe fn look_of<'a>(it: *mut Mixed) -> &'a Look {
        &(*it).shown.look
    }
    pub(crate) unsafe fn look_now<'a>() -> &'a mut Look {
        &mut (*(*now()).current).shown.look
    }
    pub(crate) unsafe fn extra<'a>() -> &'a mut MixerExtra {
        &mut (*(*now()).current).extra
    }
    pub(crate) unsafe fn boost<'a>() -> &'a mut Boost {
        &mut (*now()).boost
    }
    pub(crate) unsafe fn wetness_now<'a>() -> &'a mut f32 {
        &mut (*now()).wetness
    }
    pub(crate) unsafe fn paused<'a>() -> &'a mut bool {
        &mut (*now()).paused
    }
    /// Where the sun is at each hour, in degrees
    pub(crate) unsafe fn suns<'a>() -> &'a [Vec2; 24] {
        &(*now()).sun
    }
    /// How many seconds are left of the effect that is on. None without one
    pub(crate) unsafe fn effect_left() -> (bool, f32) {
        let now = &(*now()).lists.now;
        (now.effect != 0, now.effect_left)
    }
    /// A script wants a bolt from this collection. False if there cannot be one
    pub(crate) unsafe fn wants_bolt(collection: &CStr, wanted: &crate::thunderbolt::Wanted) -> bool {
        let e = now();
        let eye = (*crate::engine_device::data()).numbers.position;
        let is_there = !(*e).current.is_null() && sky::loaded((*e).sky) && crate::navigation::here::has_level();
        is_there && wanted.is_possible(eye, (*(*e).current).shown.look.far_plane) && sky::want_bolt((*e).sky, collection.as_ptr(), wanted)
    }
}

/// # Safety
/// Here and below, `e` is of [`xr_rs_environment_new`]; now nobody uses it any more. Null is fine here.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_free(e: *mut Environment) {
    if e.is_null() {
        return;
    }
    let _ = OF_GAME.compare_exchange(e, null_mut(), Relaxed, Relaxed);
    let mut e = Box::from_raw(e);
    sky::free(e.sky);
    e.delete_weathers();
    if !e.current.is_null() {
        drop(Box::from_raw(e.current));
    }
}

/// Reads the weathers if there are none.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_load(e: *mut Environment) {
    (*e).load();
}
/// The game ends.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_unload(e: *mut Environment) {
    (*e).delete_weathers();
    sky::unload((*e).sky);
    (*(*e).current).pictures = SkyMix::default();
    (*e).invalidate();
}
/// For the script function `weather.reload`: the files are read again, the same weather goes on.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_reload(e: *mut Environment) {
    (*e).reload();
}
/// The changes inside a level, and its sounds
/// # Safety
/// See above. There is a level.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_enter_level(e: *mut Environment) {
    (*e).load_modifiers();
    (*e).load_level_ambients();
}
/// Reads the changes inside the level again. How many there are
/// # Safety
/// See above. There is a level.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_reload_modifiers(e: *mut Environment) -> u32 {
    (*e).load_modifiers();
    (*e).lists.modifiers().len() as u32
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_invalidate(e: *mut Environment) {
    (*e).invalidate();
}

/// # Safety
/// See above. `ctx` is for the functions of the game.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_frame(e: *mut Environment, ctx: *mut c_void) {
    until_thrown(|| Environment::frame(e, ctx));
}
/// The drops of the rain fall. On any thread, also while the others are called, but for loading and unloading
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_drops(e: *const Environment, ctx: *mut c_void) {
    if sky::loaded((*e).sky) {
        let look = &raw mut (*(*e).current).shown.look;
        let game = (*e).game;
        sky::drops((*e).sky, &game.place().frame(game, ctx, look, c"", c"", (*e).lists.now.time_factor, (*e).paused));
    }
}
/// How much of the sky is seen from where the player is, and how loud the rain is. False if there is no weather
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_rain(e: *const Environment, open: &mut f32, volume: &mut f32) -> bool {
    sky::rain((*e).sky, open, volume);
    sky::loaded((*e).sky)
}
/// The rain is heard as if it had just begun.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_rain_anew(e: *mut Environment) {
    sky::rain_anew((*e).sky);
}

/// `XrRsSkyPart`
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Part {
    /// Only how it moves over the picture
    SkyMoves,
    SkyAndClouds,
    Flares,
    /// Rain and lightning
    Last,
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_draw(e: *mut Environment, part: Part) {
    if matches!(part, Part::SkyMoves | Part::SkyAndClouds) && (*e).shaders_are_old != 0 && (*e).game.level().is_some() {
        sky::make_shaders((*e).sky);
        (*e).shaders_are_old = 0;
    }
    (*e).draw(|o, view, mix| match part {
        Part::SkyMoves => sky::draw_sky(o, view, mix, true),
        Part::SkyAndClouds => {
            sky::draw_sky(o, view, mix, false);
            sky::draw_clouds(o, view, mix);
        }
        Part::Flares => sky::draw_flares(o, view),
        Part::Last => sky::draw_last(o, view),
    });
}

/// `forced`: at once, not from the next description on
/// # Safety
/// See above. `weather` is null or a text, here and below.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_set_weather(e: *mut Environment, weather: *const c_char, forced: bool) {
    (*e).set_weather(name(weather), forced);
}
/// The description of the weather that is set for this time becomes the next one.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_select_next(e: *mut Environment) {
    (*e).lists.select_next();
}
/// The name of the weather or the effect that is on, or null
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_weather(e: *const Environment) -> *const c_char {
    (*e).lists.name().map_or(null(), CStr::as_ptr)
}
/// `left`: how many seconds are left of the effect. Below 0: all of them. False if it did not begin
/// # Safety
/// See above. `left` is null or a number.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_start_effect(e: *mut Environment, effect: *const c_char, left: *const f32) -> bool {
    let begins = (*e).start_effect(name(effect));
    if let (true, Some(left)) = (begins, left.as_ref()) {
        (*e).lists.shift_effect(*left);
    }
    begins
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_stop_effect(e: *mut Environment) {
    (*e).stop_effect();
}
/// Changes the times of the two descriptions that are on, so that this is the weight of the second one.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_set_weight(e: *mut Environment, weight: f32) {
    (*e).lists.set_weight(weight);
}
/// The clock of the game says so. While the weather is stopped, it says so to the clock.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_set_time(e: *mut Environment, time: f32, factor: f32) {
    if (*e).paused {
        let now = (*e).lists.now;
        (*e).game.set_clock(i_floor(now.game_time * 1000.0), now.time_factor);
    } else {
        (*e).lists.set_time(time, factor);
    }
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_change_time(e: *mut Environment, by: f32) {
    let now = &mut (*e).lists.now;
    now.game_time = normalize_time(now.game_time + by);
}

/// A part of the weather that is on now which is a name. Empty if there is no such part. For now
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_text(e: *const Environment, what: *const c_char) -> *const c_char {
    (*e).text(name(what).to_bytes()).as_ptr()
}
/// False if there is no such part
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_environment_set_text(e: *mut Environment, what: *const c_char, value: *const c_char) -> bool {
    (*e).set_text(name(what).to_bytes(), name(value))
}

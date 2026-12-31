//! What the weather asks of the level and the game: rays, who looks from where, sounds and what scripts say about them

use crate::area::{self, target, Found, RayCache, RayDefs};
use crate::cdb::{self, Hit, LevelModel, OPT_CULL};
use crate::collide_form::Form;
use crate::graphics::outdoors::{Game, Place};
use crate::math::{Sphere, Vec3};
use crate::object::Object;
use crate::rain::Rays;
use crate::scripts::{calls::{Function, Kept}, engine, lua};
use crate::sound::held::{Held, Once, AS_THE_FILE_SAYS, NOT_FOR_AI};
use crate::spatial::Shared;
use crate::{configs, engine_device, engine_cpp, materials, things};
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use core::sync::atomic::Ordering::Relaxed;

/// What the camera sees of the world
pub(crate) fn seen() -> &'static crate::frustum::Frustum {
    // SAFETY: the renderer has it as long as there is a game.
    unsafe { &*engine_device::card::view_seen() }
}

/// Whose eyes the level is seen through
fn viewer() -> *mut c_void {
    things::xr_rs_players[1].load(Relaxed)
}

unsafe extern "C" fn ray(_: *mut c_void, start: *const Vec3, dir: *const Vec3, range: *mut f32) -> i32 {
    if !engine_device::is_level_ready() {
        return 0;
    }
    let hit = area::pick(*start, *dir, *range, target::OBJECT | target::STATIC, &[viewer()]);
    if let Some(hit) = &hit {
        *range = hit.range;
    }
    hit.is_some().into()
}

// ---- drops ----

/// `STYPE_RENDERABLE`, `STYPE_COLLIDEABLE` and `STYPE_VISIBLEFORAI`
const DRAWN: u32 = 1 << 0;
const SOLID: u32 = 1 << 2;
const SEEN_BY_AI: u32 = 1 << 3;

/// The objects near the rays of a frame, for all of them together. Other threads go on meanwhile, so an object that a ray passes is asked
/// again whether it can still be hit. Mutants that think about a jump even turn themselves and their victim off for a moment, so those that
/// are off now are listed too: they may be back for the next ray.
struct Near {
    /// Keep the places alive, not the objects
    found: Vec<Shared>,
    /// As they were
    spheres: Vec<Sphere>,
    level: Vec<Hit>,
    hits: Vec<Found>,
}
struct OfDrops(UnsafeCell<Near>);
// SAFETY: only the falling drops use it, under a lock of the rain.
unsafe impl Sync for OfDrops {}
static NEAR: OfDrops = OfDrops(UnsafeCell::new(Near { found: Vec::new(), spheres: Vec::new(), level: Vec::new(), hits: Vec::new() }));

unsafe extern "C" fn near(_: *mut c_void, center: *const Vec3, half_size: *const Vec3, spheres: *mut *const Sphere) -> i32 {
    let near = &mut *NEAR.0.get();
    near.found.clear();
    if let Some(things) = area::things() {
        things.in_box(SOLID | DRAWN | SEEN_BY_AI, *center, *half_size, &mut near.found);
    }
    let viewer = viewer();
    near.found.retain(|thing| (viewer.is_null() || thing.object() != viewer) && !thing.form().is_null());
    near.spheres.clear();
    near.spheres.extend(near.found.iter().map(|thing| thing.body().sphere));
    *spheres = near.spheres.as_ptr();
    near.spheres.len() as i32
}
unsafe extern "C" fn level_ray(_: *mut c_void, start: *const Vec3, dir: *const Vec3, range: f32, mode: u32, hits: *mut *const Hit) -> i32 {
    let near = &mut *NEAR.0.get();
    near.hits.clear();
    near.level.clear();
    if let Some(level) = area::level().and_then(LevelModel::view) {
        cdb::ray_query(level, *start, *dir, range, mode, &mut |hit| near.level.push(*hit));
    }
    *hits = near.level.as_ptr();
    near.level.len() as i32
}
/// As the tree of objects and `CObjectSpace::RayPick` with `rqtBoth`
unsafe extern "C" fn body_ray(_: *mut c_void, i: u32, ray: *const RayDefs, hits: *mut *const Found) -> i32 {
    let near = &mut *NEAR.0.get();
    let (thing, ray) = (&near.found[i as usize], &*ray);
    let now = thing.body();
    if now.kind & SOLID == 0 || !area::things().is_some_and(|things| thing.is_in(things)) {
        return 0;
    }
    if now.sphere != near.spheres[i as usize] && !crate::rain::passes(&now.sphere, ray.start, ray.dir, crate::rain::MAX_DISTANCE) {
        return 0;
    }
    let Some(form) = Form::of(thing.form()).filter(|form| form.kind() == Some(area::Form::Object)) else { return 0 };
    let hit = form.ray(ray, &mut near.hits);
    *hits = near.hits.as_ptr();
    hit.into()
}
unsafe extern "C" fn done() {
    let near = &mut *NEAR.0.get();
    near.found.clear();
    near.spheres.clear();
}

// ---- the sun ----

unsafe extern "C" fn sun_ray(_: *mut c_void, dir: &Vec3, cache: &mut RayCache) -> f32 {
    const RANGE: f32 = 1000.0;
    use crate::math::EPS_L as DARK;
    let start = (*engine_device::data()).numbers.position;
    let mut light = 1.0;
    let ray = RayDefs { start, dir: *dir, range: RANGE, flags: OPT_CULL, target: target::OBJECT | target::STATIC };
    let mut pass = |hit: &Found| {
        let here = match Object::new(hit.object) {
            Some(object) if hit.element > 0 => match object.visual() {
                visual if visual.is_null() => 0.0,
                visual => match crate::graphics::hands::bones(visual.cast()) {
                    bones if bones.is_null() => 0.0,
                    bones => materials::transparency(crate::graphics::hands::material(bones, hit.element as u16)),
                },
            },
            Some(_) => 0.0,
            None => {
                let (corners, material) = area::triangle(hit.element).unwrap_or_default();
                let here = materials::transparency(material);
                if here.abs() < crate::math::EPS_S {
                    cache.set(start, *dir, RANGE, true);
                    cache.verts = corners;
                }
                here
            }
        };
        light *= here;
        light > DARK
    };
    if area::query(&ray, viewer(), &mut |_, _| true, &mut pass) != 0 {
        cache.result = 0;
    }
    light
}
unsafe extern "C" fn blocked(_: *mut c_void, start: &Vec3, dir: &Vec3, range: f32, cache: &mut RayCache) -> i32 {
    area::test(*start, *dir, range, target::OBJECT | target::STATIC, Some(cache), viewer())
}

// ---- sounds ----

/// Around the player
const RAIN_RANGE: [f32; 2] = [20.0, 40.0];

unsafe extern "C" fn sound(name: *const c_char, for_minds: bool) -> *mut c_void {
    let kind = if for_minds { AS_THE_FILE_SAYS } else { NOT_FOR_AI };
    Box::into_raw(Box::new(Held::new(CStr::from_ptr(name), kind))).cast()
}
unsafe extern "C" fn sound_delete(sound: *mut c_void) {
    if !sound.is_null() {
        drop(Box::from_raw(sound.cast::<Held>()));
    }
}
/// How loud a script wants it, from what it answered: `{ volume_mult = number }`. 1 for anything else
unsafe fn share(answer: Kept) -> f32 {
    answer.field(b"volume_mult").filter(|it| it.kind() == lua::NUMBER).and_then(|it| it.get()).unwrap_or(1.0)
}
unsafe fn script(name: &[u8]) -> Option<Function> {
    engine::is_there().then(|| Function::find(name)).flatten()
}
/// No louder than this is silence.
use crate::math::EPS_S as SILENT;

unsafe extern "C" fn thunder(_: *mut c_void, sound: *mut c_void, distance: f32, from: &Vec3) -> i32 {
    let sound = &*sound.cast::<Held>();
    let volume = script(b"_G.COnThunderboltSound").map_or(1.0, |ask| share(ask.answer((sound.name().to_bytes(), distance))));
    if volume > SILENT {
        let volume = (volume < 1.0).then_some(volume);
        sound.play_once(&Once { at: *from, delay: distance / 300.0, volume, range: [distance / 2.0, distance * 2.0] });
    }
    0
}
unsafe extern "C" fn rain_begins(_: *mut c_void, sound: *mut c_void) -> f32 {
    let sound = &mut *sound.cast::<Held>();
    let share = script(b"_G.COnRainSound").map_or(1.0, |ask| share(ask.answer((sound.name().to_bytes(),))));
    if share > SILENT {
        sound.play_looped(Vec3::ZERO, RAIN_RANGE);
    }
    share
}
unsafe extern "C" fn rain_volume(sound: *mut c_void, volume: f32) {
    (*sound.cast::<Held>()).set_volume(volume);
}
unsafe extern "C" fn rain_playing(sound: *mut c_void) -> bool {
    (*sound.cast::<Held>()).is_playing()
}
unsafe extern "C" fn rain_ends(sound: *mut c_void) {
    (*sound.cast::<Held>()).stop();
}

// ---- where and when ----

unsafe extern "C" fn stop(what: *const c_char, which: *const c_char) {
    configs::stop(&[CStr::from_ptr(what).to_bytes(), b": ", CStr::from_ptr(which).to_bytes()].concat());
}
unsafe extern "C" fn level() -> *const c_char {
    crate::the_level::name()
}
unsafe extern "C" fn place(to: &mut Place) {
    let device = &*engine_device::data();
    let light = Object::new(viewer()).map_or(null(), |object| (&raw const (*object.form()).light).read_unaligned().cast_const().cast());
    let numbers = &device.numbers;
    *to = Place {
        full_transform: numbers.full,
        eye: numbers.position,
        right: numbers.right,
        top: numbers.top,
        dir: numbers.direction,
        light,
        seen: engine_device::card::view_seen(),
        number: device.frame,
        time: device.time.global_ms,
        time_delta: device.time.delta_ms,
        clock: device.time.global,
        dt: device.time.delta,
        level: engine_device::is_level_ready(),
        sss_rain: crate::graphics::outdoors::sss_rain(),
        spare: [0; 2],
    };
}
unsafe extern "C" fn clock(milliseconds: i32, factor: f32) {
    crate::the_level::set_weather_clock(milliseconds, factor);
}

pub(super) static GAME: Game = Game {
    rays: Rays { ray, near, level_ray, body_ray, done },
    sun_ray,
    sound,
    sound_delete,
    thunder,
    rain_begins,
    rain_volume,
    rain_playing,
    rain_ends,
    stop,
    place,
    level,
    blocked,
    clock,
};

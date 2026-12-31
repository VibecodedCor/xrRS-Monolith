//! How brightly an object is lit, was `CROS_impl` in `LightTrack.cpp`. C++ sees it as `IRender_ObjectSpecific`, in `xrEngine/Render.h`.
//!
//! Every object looks from its middle at the sun, in a few of 26 directions at the sky, and at the
//! lights near it, a little in each frame. Out of what it can see come one colour, the light from
//! above, and the light from each of six sides. All of that follows slowly, so that nothing blinks.
//!
//! The engine is asked for the weather, and whether the sun is behind another object.

use super::lamp;
use super::settings::*;
use crate::area::{level_ray_test, RayCache};
use crate::cdb::LevelModel;
use crate::math::random::Shared;
use crate::math::scalar::{clamp, max};
use crate::math::{Vec3, EPS};
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

/// `lt_hemisamples`
pub const SAMPLES: usize = 26;
/// `lt_inc` and `lt_dec`: how fast a light appears and disappears.
const APPEARING: f32 = 4.0;
const DISAPPEARING: f32 = 2.0;
/// `NUM_FACES`: +x, +y, +z, -x, -y, -z.
const FACES: usize = 6;

/// `IRender_ObjectSpecific::mode`
const TRACE_LIGHTS: u32 = 1 << 0;
const TRACE_SUN: u32 = 1 << 1;
const TRACE_HEMI: u32 = 1 << 2;

/// `hdir`
const SKY: [[f32; 3]; SAMPLES] = [
    [-0.26287, 0.52573, 0.80902],
    [0.27639, 0.44721, 0.85065],
    [-0.95106, 0.00000, 0.30902],
    [-0.95106, 0.00000, -0.30902],
    [0.58779, 0.00000, -0.80902],
    [0.58779, 0.00000, 0.80902],
    [-0.00000, 0.00000, 1.00000],
    [0.52573, 0.85065, 0.00000],
    [-0.26287, 0.52573, -0.80902],
    [-0.42533, 0.85065, 0.30902],
    [0.95106, 0.00000, 0.30902],
    [0.95106, 0.00000, -0.30902],
    [0.00000, 1.00000, 0.00000],
    [-0.58779, 0.00000, 0.80902],
    [-0.72361, 0.44721, 0.52573],
    [-0.72361, 0.44721, -0.52573],
    [-0.58779, 0.00000, -0.80902],
    [0.16246, 0.85065, -0.50000],
    [0.89443, 0.44721, 0.00000],
    [-0.85065, 0.52573, -0.00000],
    [0.16246, 0.85065, 0.50000],
    [0.68819, 0.52573, -0.50000],
    [0.27639, 0.44721, -0.85065],
    [0.00000, 0.00000, -1.00000],
    [-0.42533, 0.85065, -0.30902],
    [0.68819, 0.52573, 0.50000],
];

fn sky(i: usize) -> Vec3 {
    let [x, y, z] = SKY[i];
    Vec3::new(x, y, z)
}

/// What others read: the members of `IRender_ObjectSpecific`. Everything here follows slowly, except `approximate`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// The light from each side.
    hemi_cube: [f32; FACES],
    hemi: f32,
    sun: f32,
    approximate: Vec3,
    /// `dwFrameSmooth`: the frame in which it was brought up to date.
    frame: u32,
}

/// What an object remembers. The rig reads it as far as `lights`.
#[repr(C)]
pub struct Track {
    seen: Seen,
    /// What to look at: `TRACE_...`
    mode: u32,
    /// `dwFrame`: the frame of the last update.
    frame: u32,
    /// `result`: whether the sky is free in each direction.
    free: [bool; SAMPLES],
    /// `result_count`: how many directions have been looked at.
    known: i32,
    /// `result_iterator`: the next one, once all are known.
    next: u32,
    /// `result_sun`: updates until the next look at the sun.
    sun_wait: i32,
    hemi_cube: [f32; FACES],
    hemi: f32,
    sun: f32,
    last_position: Vec3,
    /// `ticks_to_update`: frames until the next update of an object that does not move.
    wait: i32,
    /// `sky_rays_uptodate`: directions looked at since it moved.
    fresh: i32,
    sky_rays: [RayCache; SAMPLES],
    sun_ray: RayCache,
    /// Those near it.
    lights: Vec<Known>,
    /// Those of them that reach it, the strongest first.
    chosen: Vec<Chosen>,
    /// Several threads draw objects. Whoever comes while another is at it takes the light as it is.
    busy: AtomicBool,
}

/// `XrRsTrackObject`: a thing that has something to show
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Object {
    /// The middle of its sphere.
    pub(crate) position: Vec3,
    pub(crate) radius: f32,
    /// Throws shadows or gets them. Without that the lights are not looked at, and those chosen before stay.
    pub(crate) shadows: i32,
    pub(crate) object: *const c_void,
}

/// The time
#[derive(Clone, Copy, Debug)]
struct Now {
    /// `Device.dwFrame`, `Device.fTimeDelta`
    frame: u32,
    dt: f32,
    /// `r2_dhemi_smooth`
    speed: f32,
}

/// `XrRsTrackWeather`: the colors of the weather
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Weather {
    pub(crate) ambient: Vec3,
    pub(crate) hemi: Vec3,
    pub(crate) sun: Vec3,
}

/// What is around an object
struct World {
    level: *const LevelModel,
    weather: Weather,
    /// Of the light that is the sun
    sun_direction: Vec3,
    /// `r2_dhemi_count`, `r2_dhemi_sky_scale`, `r2_dhemi_light_scale`, `r2_dhemi_light_flow`
    looks: i32,
    sky_scale: f32,
    light_scale: f32,
    light_flow: f32,
}

/// A light of the sky
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// Only which one it is
    pub light: *const c_void,
    pub position: Vec3,
    pub color: Vec3,
    pub range: f32,
    pub attenuation: [f32; 3],
    pub falloff: f32,
}

/// `CROS_impl::Item`: a light near the object.
#[derive(Clone, Debug)]
struct Known {
    light: Light,
    /// The last time it was near.
    frame: u32,
    ray: RayCache,
    /// `test`: rises while it can be seen, falls while not.
    test: f32,
    /// `energy`: `test`, smoother.
    energy: f32,
}

/// `CROS_impl::Light`: a light that reaches the object. It has what it needs of the light, which may be gone.
#[derive(Clone, Copy, Debug)]
struct Chosen {
    position: Vec3,
    attenuation: [f32; 3],
    falloff: f32,
    energy: f32,
    color: Vec3,
}

/// `XrRsTrackHost`: what C++ has and does
#[repr(C)]
pub struct Host {
    /// `::Random`, `Device.dwFrame`, `Device.fTimeDelta`
    pub(crate) random: *const Shared,
    pub(crate) frame: *const u32,
    pub(crate) dt: *const f32,
    pub(crate) weather: unsafe extern "C-unwind" fn(to: &mut Weather),
    /// The level that is loaded, for rays
    pub(crate) level: unsafe extern "C-unwind" fn() -> *const LevelModel,
    /// `thing` is an `IRenderable`. False if there is nothing to be lit.
    pub(crate) look: unsafe extern "C-unwind" fn(thing: *mut c_void, to: &mut Object) -> bool,
    /// `RayTest` against the level and what moves on it, but not `ignore`.
    pub(crate) ray: unsafe extern "C-unwind" fn(from: &Vec3, dir: &Vec3, range: f32, cache: &mut RayCache, ignore: *const c_void) -> i32,
}
const _: () = assert!(size_of::<Host>() == 56 && size_of::<Seen>() == 48 && size_of::<Object>() == 32 && size_of::<Weather>() == 36 && size_of::<Light>() == 56);
static HOST: AtomicPtr<Host> = AtomicPtr::new(core::ptr::null_mut());

/// In tests on the other system there are no lamps, so these come from here.
#[repr(C)]
pub struct StandIn {
    lights: unsafe extern "C" fn(count: &mut u32) -> *const Light,
    sun: unsafe extern "C" fn() -> Vec3,
}
static STAND_IN: AtomicPtr<StandIn> = AtomicPtr::new(core::ptr::null_mut());
/// Never in the game
#[inline(always)]
fn stand_in() -> Option<&'static StandIn> {
    // SAFETY: it was given to stay.
    if cfg!(windows) { None } else { unsafe { STAND_IN.load(Ordering::Relaxed).as_ref() } }
}

impl Host {
    // SAFETY of these: whoever gave the host promised that they can be called.
    fn random(&self, min: i32, max: i32) -> i32 {
        unsafe { (*self.random).rand_i_range(min, max) }
    }
    fn now(&self) -> Now {
        unsafe { Now { frame: *self.frame, dt: *self.dt, speed: ps_r2_lt_smooth.get() } }
    }
    fn world(&self) -> World {
        let mut weather = Weather { ambient: Vec3::ZERO, hemi: Vec3::ZERO, sun: Vec3::ZERO };
        unsafe { (self.weather)(&mut weather) };
        World {
            level: unsafe { (self.level)() },
            weather,
            sun_direction: stand_in().map_or_else(lamp::level::sun_direction, |with| unsafe { (with.sun)() }),
            looks: ps_r2_dhemi_count.get(),
            sky_scale: ps_r2_dhemi_sky_scale.get(),
            light_scale: ps_r2_dhemi_light_scale.get(),
            light_flow: ps_r2_dhemi_light_flow.get(),
        }
    }
    fn blocked(&self, from: Vec3, dir: Vec3, range: f32, cache: &mut RayCache, ignore: *const c_void) -> bool {
        unsafe { (self.ray)(&from, &dir, range, cache, ignore) != 0 }
    }
}

/// The lights of the sky around a place
fn lights_around(position: Vec3, radius: f32, mut each: impl FnMut(&Light)) {
    match stand_in() {
        Some(with) => {
            let mut count = 0;
            // SAFETY: the test keeps them.
            let all = unsafe { (with.lights)(&mut count) };
            (0..count as usize).for_each(|i| each(unsafe { &*all.add(i) }));
        }
        None => lamp::place::sky_around(position, radius, |l| each(&l.of_sky())),
    }
}

impl World {
    /// Whether the level is in the way.
    fn blocked(&self, from: Vec3, dir: Vec3, range: f32, cache: &mut RayCache) -> bool {
        // SAFETY: the engine gives the level that is loaded, and waits for its tree.
        unsafe { level_ray_test(self.level, from, dir, range, cache) }
    }
}

/// `accum_hemi`: adds light from a direction to the sides it reaches.
fn add_light(cube: &mut [f32; FACES], dir: Vec3, scale: f32) {
    for (axis, d) in [dir.x, dir.y, dir.z].into_iter().enumerate() {
        if d > 0.0 {
            cube[axis] += d * scale;
        } else {
            cube[axis + 3] -= d * scale;
        }
    }
}

/// `std::max(v, low)`: a NaN stays.
fn at_least(v: f32, low: f32) -> f32 {
    if v < low {
        low
    } else {
        v
    }
}

fn sum(v: Vec3) -> f32 {
    v.x + v.y + v.z
}

impl Track {
    fn new() -> Track {
        let ray = RayCache { start: Vec3::ZERO, dir: Vec3::ZERO, range: 0.0, result: 0, verts: [Vec3::ZERO; 3] };
        Track {
            seen: Seen { hemi_cube: [0.0; FACES], hemi: 0.5, sun: 0.2, approximate: Vec3::ZERO, frame: u32::MAX },
            mode: TRACE_LIGHTS | TRACE_SUN | TRACE_HEMI,
            frame: u32::MAX,
            free: [false; SAMPLES],
            known: 0,
            next: 0,
            sun_wait: 0,
            hemi_cube: [0.0; FACES],
            hemi: 0.5,
            sun: 0.2,
            last_position: Vec3::ZERO,
            wait: 0,
            fresh: 0,
            sky_rays: [ray; SAMPLES],
            sun_ray: ray,
            lights: Vec::new(),
            chosen: Vec::new(),
            busy: AtomicBool::new(false),
        }
    }

    /// `update`: looks around, once a frame.
    fn update(&mut self, object: Option<&Object>, now: &Now, host: &Host) {
        if self.frame == now.frame {
            return;
        }
        self.frame = now.frame;
        let Some(object) = object else { return };
        let mut position = object.position;
        position.y += 0.3 * object.radius;

        let with_lights = self.mode & TRACE_LIGHTS != 0 && object.shadows != 0;
        let world = host.world();
        if with_lights {
            self.find_lights(position, object.radius);
        }
        self.hemi_cube = [0.0; FACES];
        let first_time = self.known == 0;
        self.look_at_sun(position, object.object, &world, host);
        self.look_at_sky(position, &world);
        if with_lights {
            self.look_at_lights(position, now.dt, &world);
        }

        let part = |traced: u32, smooth: f32| if self.mode & traced != 0 { smooth } else { 0.2 };
        let mut all = world.weather.ambient;
        all = all.add(world.weather.hemi.mul(part(TRACE_HEMI, self.seen.hemi)));
        all = all.add(world.weather.sun.mul(part(TRACE_SUN, self.seen.sun)));
        if self.mode & TRACE_LIGHTS != 0 {
            all = all.add(self.add_lights(position, &world));
        } else {
            all = Vec3::splat(0.1);
        }

        if first_time {
            self.seen.hemi = self.hemi;
            self.seen.hemi_cube = self.hemi_cube;
        }
        self.seen.approximate = all;
        self.smooth(None, now, host);
    }

    /// `find_lights`: keeps those that are still near, and adds the new ones at the end.
    fn find_lights(&mut self, position: Vec3, radius: f32) {
        lights_around(position, radius, |light| {
            if !(position.distance_to(light.position) < radius + light.range) {
                return;
            }
            if let Some(known) = self.lights.iter_mut().find(|k| k.light.light == light.light) {
                known.light = *light;
                known.frame = self.frame;
            } else {
                let ray = RayCache { start: Vec3::ZERO, dir: Vec3::ZERO, range: 0.0, result: 0, verts: [Vec3::ZERO; 3] };
                self.lights.push(Known { light: *light, frame: self.frame, ray, test: 0.0, energy: 0.0 });
            }
        });
        let frame = self.frame;
        self.lights.retain(|k| k.frame == frame);
    }

    /// `calc_sun_value`
    fn look_at_sun(&mut self, position: Vec3, object: *const c_void, world: &World, host: &Host) {
        if self.mode & TRACE_SUN == 0 {
            return;
        }
        self.sun_wait = self.sun_wait.wrapping_sub(1);
        if self.sun_wait >= 0 {
            return;
        }
        self.sun_wait = self.sun_wait.wrapping_add(host.random(SAMPLES as i32 / 4, SAMPLES as i32 / 2));
        let dir = world.sun_direction.neg().normalize();
        self.sun = if host.blocked(position, dir, 500.0, &mut self.sun_ray, object) { 0.0 } else { 1.0 };
    }

    /// `calc_sky_hemi_value`
    fn look_at_sky(&mut self, position: Vec3, world: &World) {
        const ALL: i32 = SAMPLES as i32;
        if self.mode & TRACE_HEMI != 0 {
            self.fresh = self.fresh.wrapping_add(world.looks).min(ALL);
            for _ in 0..world.looks {
                let i = if self.known < ALL {
                    self.known += 1;
                    self.known as usize - 1
                } else {
                    let i = self.next as usize % SAMPLES;
                    self.next = self.next.wrapping_add(1);
                    i
                };
                self.free[i] = !world.blocked(position, sky(i).normalize(), 50.0, &mut self.sky_rays[i]);
            }
        }
        let known = self.known as usize;
        let free = self.free[..known].iter().filter(|&&f| f).count();
        self.hemi = free as f32 / known.max(1) as f32;
        self.hemi *= world.sky_scale;
        for i in (0..known).filter(|&i| self.free[i]) {
            add_light(&mut self.hemi_cube, sky(i), world.sky_scale);
        }
    }

    /// `prepare_lights`: looks at every light near and chooses those that count, the strongest first.
    /// Equally strong ones stay in order.
    fn look_at_lights(&mut self, position: Vec3, dt: f32, world: &World) {
        self.chosen.clear();
        for known in &mut self.lights {
            let l = &known.light;
            let dir = position.sub(l.position);
            let far = dir.magnitude();
            let mut amount = 0.0;
            if world.blocked(l.position, dir.div(far), far, &mut known.ray) {
                amount -= DISAPPEARING;
            } else {
                amount += APPEARING;
            }
            known.test = clamp(known.test + amount * dt, -0.5, 1.0);
            known.energy = 0.9 * known.energy + 0.1 * known.test;
            if known.energy * (sum(l.color) / 3.0) > EPS {
                let energy = known.energy * 0.5;
                let color = l.color.mul(energy);
                self.chosen.push(Chosen { position: l.position, attenuation: l.attenuation, falloff: l.falloff, energy, color });
            }
        }
        self.chosen.sort_by(|a, b| b.energy.partial_cmp(&a.energy).unwrap_or(core::cmp::Ordering::Equal));
    }

    /// The sum of the lights, which also adds them to the light from above and from the sides.
    fn add_lights(&mut self, position: Vec3, world: &World) -> Vec3 {
        let mut all = Vec3::ZERO;
        let mut cube = [0.0; FACES];
        for l in &self.chosen {
            let d = l.position.distance_to(position);
            let [a0, a1, a2] = l.attenuation;
            let a = 1.0 / (a0 + a1 * d + a2 * d * d) - d * l.falloff;
            let a = if a > 0.0 { a } else { 0.0 };
            let dir = l.position.sub(position).normalize_safe();
            add_light(&mut cube, dir, sum(l.color) / 3.0 * a * world.light_scale);
            all = all.add(l.color.mul(a));
        }
        const LEAST: f32 = 1.0 / 255.0;
        self.hemi += sum(all) / 3.0 * world.light_scale;
        self.hemi = at_least(self.hemi, LEAST);
        let flow = world.light_flow;
        for (i, side) in self.hemi_cube.iter_mut().enumerate() {
            *side += cube[i] * (1.0 - flow) + flow * cube[(i + FACES / 2) % FACES];
            *side = at_least(*side, LEAST);
        }
        all
    }

    /// `update_smooth`: once a frame, what others read follows. With the object it looks around first if that is due.
    fn smooth(&mut self, object: Option<&Object>, now: &Now, host: &Host) {
        if self.seen.frame == now.frame {
            return;
        }
        self.seen.frame = now.frame;
        if let Some(object) = object {
            self.smart_update(object, now, host);
        }
        let new = clamp(now.dt * now.speed, 0.0, 1.0);
        let old = 1.0 - new;
        self.seen.hemi = self.hemi * new + self.seen.hemi * old;
        self.seen.sun = self.sun * new + self.seen.sun * old;
        for (smooth, side) in self.seen.hemi_cube.iter_mut().zip(self.hemi_cube) {
            *smooth = side * new + *smooth * old;
        }
    }

    /// `smart_update`: often while the object moves or has not seen the whole sky yet, else rarely.
    fn smart_update(&mut self, object: &Object, now: &Now, host: &Host) {
        const ALL: i32 = SAMPLES as i32;
        self.wait = self.wait.wrapping_sub(1);
        let mut moved = false;
        if self.wait > 0 {
            if self.last_position.similar(object.position, 0.15) {
                return;
            }
            self.fresh = 0;
            moved = true;
        }
        self.update(Some(object), now, host);
        self.last_position = object.position;
        self.wait = if self.known < ALL {
            host.random(1, 1 + 1)
        } else if moved || self.fresh < ALL {
            host.random(3, 6 + 1)
        } else {
            host.random(1000, 2000 + 1)
        };
    }
}

// ---- C interface, declared for C++ in src/xrEngine/Render.h ----
//
// Safety, for all of these: `track` comes from [`xr_rs_light_of`], and a thing is an `IRenderable` or null.

/// Runs `job` with the time and what the thing shows now, unless another thread is at this object.
unsafe fn alone(track: *mut Track, thing: *mut c_void, job: impl FnOnce(&mut Track, Option<&Object>, &Now, &Host)) {
    struct Busy(*const AtomicBool);
    impl Drop for Busy {
        fn drop(&mut self) {
            // SAFETY: of the track, which stays meanwhile.
            unsafe { (*self.0).store(false, Ordering::Release) }
        }
    }
    let Some(host) = HOST.load(Ordering::Acquire).as_ref() else { return };
    let busy = &raw const (*track).busy;
    if (*busy).swap(true, Ordering::Acquire) {
        return;
    }
    let _busy = Busy(busy);
    let mut object = Object { position: Vec3::ZERO, radius: 0.0, shadows: 0, object: core::ptr::null() };
    let is_there = !thing.is_null() && (host.look)(thing, &mut object);
    job(&mut *track, is_there.then_some(&object), &host.now(), host);
}

/// Before anything is drawn. It stays.
#[no_mangle]
pub extern "C" fn xr_rs_track_host(host: &'static Host) {
    HOST.store((host as *const Host).cast_mut(), Ordering::Release);
}
#[cfg_attr(not(windows), no_mangle)] // for the test programs
extern "C" fn xr_rs_track_new() -> *mut Track {
    Box::into_raw(Box::new(Track::new()))
}
/// `renderable_ROS`: of what is drawn, made when it is first asked for. Null if it is not to have one
#[no_mangle]
pub unsafe extern "C" fn xr_rs_light_of(form: *mut crate::object::Form) -> *mut Track {
    let light = (&raw const (*form).light).read_unaligned();
    if !light.is_null() || (&raw const (*form).may_have_light).read_unaligned() == 0 {
        return light.cast();
    }
    let light = xr_rs_track_new();
    (&raw mut (*form).light).write_unaligned(light.cast());
    light
}
/// # Safety
/// See the note above. `track` is gone afterwards. Null: nothing happens.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_track_free(track: *mut Track) {
    if !track.is_null() {
        drop(Box::from_raw(track));
    }
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_track_mode(track: *mut Track, mode: u32) {
    (*track).mode = mode;
}
/// Looks around, once a frame.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_update(track: *mut Track, thing: *mut c_void) {
    alone(track, thing, |t, object, now, host| t.update(object, now, host));
}
/// What others read follows, once a frame. With the thing it looks around first if that is due.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_smooth(track: *mut Track, thing: *mut c_void) {
    if HOST.load(Ordering::Acquire).as_ref().is_none_or(|host| (*track).seen.frame == *host.frame) {
        return;
    }
    alone(track, thing, |t, object, now, host| t.smooth(object, now, host));
}
/// `get_luminocity_hemi`: how much light of the sky this gets
pub(crate) unsafe fn sky_on(object: crate::object::Object) -> f32 {
    let track = xr_rs_light_of(object.form());
    if track.is_null() {
        return 0.0;
    }
    xr_rs_track_smooth(track, core::ptr::null_mut());
    (*track).seen.hemi
}
/// `get_luminocity`: how much light this gets
pub(crate) unsafe fn brightness_of(object: crate::object::Object) -> f32 {
    let track = xr_rs_light_of(object.form());
    if track.is_null() {
        return 0.0;
    }
    let all = (*track).seen.approximate;
    clamp(max(all.x, max(all.y, all.z)), 0.0, 1.0)
}
/// An object that has just come into the world is lit like another one.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_copy(track: *mut Track, from: *const Track) {
    let (seen, hemi_cube, hemi, sun) = ((*from).seen, (*from).hemi_cube, (*from).hemi, (*from).sun);
    alone(track, core::ptr::null_mut(), |t, _, _, _| (t.seen, t.hemi_cube, t.hemi, t.sun) = (seen, hemi_cube, hemi, sun));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_reaches_the_sides_that_face_it() {
        let mut cube = [0.0; FACES];
        add_light(&mut cube, Vec3::new(0.5, -1.0, 0.0), 2.0);
        assert_eq!(cube, [1.0, 0.0, 0.0, 0.0, 2.0, 0.0]);
    }
}

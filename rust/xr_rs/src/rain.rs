//! Rain: where drops start, how they fly, where they hit, and the splashes. From
//! `src/xrEngine/Rain.cpp`. Drawing stays with the renderer, which reads the same drops and
//! splashes.
//!
//! The ray tests go through the game, because it knows what to look through. The random numbers
//! are the engine's `::Random`, drawn in the same order as in C++.

use crate::area::{ray_pick, target, Candidate, Form, Found, RayDefs, Space};
use crate::cdb::Hit;
use crate::math::random::Shared;
use crate::stop::if_thrown;
use crate::weather::Curve;
use core::cell::{Cell, OnceCell, RefCell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::math::scalar::{clamp, i_floor, max};
use crate::math::{crt, Matrix, Pick, Plane, Sphere, Vec3, PI, PI_DIV_2, PI_MUL_2};

/// Height above the eye at which drops start.
const SOURCE_OFFSET: f32 = 20.0;
/// The way a drop goes if it hits nothing.
pub(crate) const MAX_DISTANCE: f32 = SOURCE_OFFSET * 1.5;
const SINK_OFFSET: f32 = -(MAX_DISTANCE - SOURCE_OFFSET);
const DROP_ANGLE: f32 = 15.0 * PI / 180.0;
const DROP_MAX_ANGLE: f32 = 35.0 * PI / 180.0;
const DROP_SPEED: (f32, f32) = (40.0, 80.0);
/// How long a splash lasts, in seconds.
const SPLASH_TIME: f32 = 0.3;
/// Farther out than this, squared, a drop comes back in on the other side. It does not follow the
/// console's radius.
const WRAP_RADIUS_SQR: f32 = (12.5 * 1.5) * (12.5 * 1.5);
/// So many new drops in a frame make it worth looking for the objects near all of them together.
const MANY: usize = 6;

/// `CEffect_Rain::Item`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drop {
    pub at: Vec3,
    /// Where it will hit
    pub hit: Vec3,
    pub dir: Vec3,
    pub speed: f32,
    /// `dwTime_Life`, `dwTime_Hit`
    pub ends: u32,
    pub hits: u32,
    /// Which half of the texture
    pub uv_set: u32,
}

/// `CEffect_Rain::Particle`: a splash. In one of two lists: those to be seen, and spare ones.
#[repr(C)]
pub struct Splash {
    pub(crate) next: *mut Splash,
    prev: *mut Splash,
    pub(crate) xform: Matrix,
    pub(crate) bounds: Sphere,
    pub(crate) time: f32,
}

/// `p_remove`
///
/// # Safety
/// `p` must be in the list.
unsafe fn unlink(p: *mut Splash, list: &mut *mut Splash) {
    let prev = core::mem::replace(&mut (*p).prev, null_mut());
    let next = core::mem::replace(&mut (*p).next, null_mut());
    if !prev.is_null() {
        (*prev).next = next;
    }
    if !next.is_null() {
        (*next).prev = prev;
    }
    if *list == p {
        *list = next;
    }
}

/// `p_insert`
///
/// # Safety
/// `p` must be in no list, and `list` null or the head of a list.
unsafe fn link(p: *mut Splash, list: &mut *mut Splash) {
    (*p).prev = null_mut();
    (*p).next = *list;
    if !list.is_null() {
        (**list).prev = p;
    }
    *list = p;
}

/// What the drops of a frame depend on
pub struct Fall<'a> {
    pub eye: Vec3,
    pub look: Vec3,
    /// `Device.dwTimeGlobal`, `dwTimeDelta`, `fTimeDelta` and `fTimeGlobal`
    pub time: u32,
    pub time_delta: u32,
    pub dt: f32,
    pub clock: f32,
    /// `wind_velocity` (0 to 1000) and `wind_direction` of the weather
    pub wind_velocity: f32,
    pub wind_direction: f32,
    /// Of the area with drops
    pub radius: f32,
    /// Factor for the speed of the drops
    pub speed: f32,
    /// How big a splash is
    pub bounds: Sphere,
    pub splashes: &'a Splashes,
    pub random: &'a Shared,
    /// How many drops are drawn
    pub shown: &'a AtomicU32,
    pub gust: &'a RefCell<Curve>,
    pub rays: &'a Rays,
    /// The level is there: objects near many drops are looked for once
    pub together: bool,
    pub ctx: *mut c_void,
}
/// `XrRsRainRays`: what drops ask the level. Below 0: the game threw.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rays {
    /// Shortens the range and returns 1 if the ray hits something.
    pub(crate) ray: unsafe extern "C" fn(*mut c_void, *const Vec3, *const Vec3, *mut f32) -> i32,
    /// Lists the objects that touch a box, given by its centre and half size, and that a ray can hit: how
    /// many, and their spheres
    pub(crate) near: unsafe extern "C" fn(*mut c_void, *const Vec3, *const Vec3, *mut *const Sphere) -> i32,
    /// Ray against the static level: how many hits there are, and where. Forgets what `body_ray` has found.
    pub(crate) level_ray: unsafe extern "C" fn(*mut c_void, *const Vec3, *const Vec3, f32, u32, *mut *const Hit) -> i32,
    /// Ray against one of the objects in that list. If it hits: what the objects have been hit at.
    pub(crate) body_ray: unsafe extern "C" fn(*mut c_void, u32, *const RayDefs, *mut *const Found) -> i32,
    /// The objects of that list are forgotten.
    pub(crate) done: unsafe extern "C" fn(),
}
impl Rays {
    /// How far away the first thing is
    /// # Safety
    /// `ctx` is what the functions want.
    pub unsafe fn ray(&self, ctx: *mut c_void, start: Vec3, dir: Vec3, mut range: f32) -> Option<f32> {
        let hit = (self.ray)(ctx, &start, &dir, &mut range);
        if_thrown(hit < 0);
        (hit != 0).then_some(range)
    }
}
/// Those that are seen, and spare ones. As many as there ever are, so none is made while it rains.
pub struct Splashes {
    /// Where they stay
    _all: Vec<UnsafeCell<Splash>>,
    seen: Cell<*mut Splash>,
    spare: Cell<*mut Splash>,
}
// SAFETY: the pointers are into its own list.
unsafe impl Send for Splashes {}
impl Splashes {
    pub fn new(count: usize) -> Self {
        let none = || UnsafeCell::new(Splash { next: null_mut(), prev: null_mut(), xform: Matrix::default(), bounds: Sphere { p: Vec3::ZERO, r: 0.0 }, time: 0.0 });
        let all: Vec<_> = (0..count).map(|_| none()).collect();
        let at = |i: usize| all.get(i).map_or(null_mut(), UnsafeCell::get);
        for i in 0..count {
            // SAFETY: only this function knows them.
            unsafe {
                (*at(i)).prev = at(i.wrapping_sub(1));
                (*at(i)).next = at(i + 1);
            }
        }
        Splashes { seen: Cell::new(null_mut()), spare: Cell::new(at(0)), _all: all }
    }
    fn change(list: &Cell<*mut Splash>, change: impl FnOnce(&mut *mut Splash)) {
        let mut first = list.get();
        change(&mut first);
        list.set(first);
    }
    /// A new one to be seen, unless there are too many
    fn take(&self) -> Option<&mut Splash> {
        let p = self.spare.get();
        // SAFETY: those in the lists are in `_all`.
        unsafe {
            if p.is_null() {
                return None;
            }
            Self::change(&self.spare, |list| unlink(p, list));
            Self::change(&self.seen, |list| link(p, list));
            Some(&mut *p)
        }
    }
    /// All that are seen, the newest first. Those for which it says false are over.
    pub fn retain(&self, mut stays: impl FnMut(&mut Splash) -> bool) {
        let mut p = self.seen.get();
        // SAFETY: as in `take`
        unsafe {
            while let Some(splash) = p.as_mut() {
                let this = p;
                p = splash.next;
                if !stays(splash) {
                    Self::change(&self.seen, |list| unlink(this, list));
                    Self::change(&self.spare, |list| link(this, list));
                }
            }
        }
    }
    pub fn is_empty(&self) -> bool {
        self.seen.get().is_null()
    }
}

/// All the rays of a frame start 20 m above the player and end in the same box, so the objects near them
/// are looked for once, and not for each drop. The answers are those of `CObjectSpace::RayPick`.
struct Near<'a> {
    rain: &'a Fall<'a>,
    min: Vec3,
    max: Vec3,
    /// In the order in which the tree of objects lists them, also for a ray
    spheres: &'a [Sphere],
    /// Those that the ray in question passes
    list: Vec<u32>,
    now: u32,
    hits: *const Found,
}

impl Near<'_> {
    fn contains(&self, p: Vec3) -> bool {
        let inside = |p, min, max| p >= min && p <= max;
        inside(p.x, self.min.x, self.max.x) && inside(p.y, self.min.y, self.max.y) && inside(p.z, self.min.z, self.max.z)
    }
}

/// Whether the tree of objects would list it for this ray (`query_ray`)
pub(crate) fn passes(sphere: &Sphere, start: Vec3, dir: Vec3, range: f32) -> bool {
    let hits = sphere.intersect_points(start, dir, range);
    hits.result == Pick::OriginInside || (hits.result == Pick::OriginOutside && hits.at[0] < range)
}

impl Space for Near<'_> {
    fn static_ray(&mut self, start: Vec3, dir: Vec3, range: f32, mode: u32) -> &[Hit] {
        self.hits = core::ptr::null();
        let mut hits = core::ptr::null();
        // SAFETY: the C++ gave the function and its context, and keeps the hits until the next ray.
        unsafe {
            let count = (self.rain.rays.level_ray)(self.rain.ctx, &start, &dir, range, mode, &mut hits);
            if_thrown(count < 0);
            if count == 0 { &[] } else { core::slice::from_raw_parts(hits, count as usize) }
        }
    }

    /// Passes the spheres as the tree of objects does in `query_ray`.
    fn gather(&mut self, _flags: u32, start: Vec3, dir: Vec3, range: f32) {
        self.list.clear();
        for (i, sphere) in self.spheres.iter().enumerate() {
            if passes(sphere, start, dir, range) {
                self.list.push(i as u32);
            }
        }
    }

    fn candidate(&mut self, i: u32) -> Option<Candidate> {
        self.now = *self.list.get(i as usize)?;
        // Others are not in the list.
        Some(Candidate { object: null_mut(), form: Some(Form::Object) })
    }

    fn form_ray(&mut self, ray: &RayDefs) -> bool {
        // SAFETY: as in `static_ray`.
        let hit = unsafe { (self.rain.rays.body_ray)(self.rain.ctx, self.now, ray, &mut self.hits) };
        if_thrown(hit < 0);
        hit != 0
    }

    fn form_hits(&self) -> &[Found] {
        // SAFETY: as in `static_ray`. Only the first one is asked for.
        unsafe { self.hits.as_ref() }.map_or(&[], core::slice::from_ref)
    }
}

/// What all drops of a frame have in common
struct Frame<'a> {
    /// The wind only moves on with the clock.
    lean: OnceCell<((f32, f32), Vec3)>,
    near: Option<Near<'a>>,
}

impl Fall<'_> {
    /// `RayPick`
    fn pick(&self, frame: &mut Frame, start: Vec3, dir: Vec3) -> Option<f32> {
        if let Some(near) = frame.near.as_mut().filter(|n| n.contains(start) && n.contains(start.mad(dir, MAX_DISTANCE))) {
            let found = ray_pick(near, start, dir, MAX_DISTANCE, target::OBJECT | target::STATIC, &[]);
            return (found.element >= 0).then_some(found.range);
        }
        // SAFETY: the C++ gave the function and its context.
        unsafe { self.rays.ray(self.ctx, start, dir, MAX_DISTANCE) }
    }

    /// Looks for the objects near the rays of all new drops.
    fn near(&self, frame: &Frame) -> Near<'_> {
        let (offset, axis) = *self.lean_now(frame);
        let center = self.eye.mad(self.look, 5.0);
        let top = Vec3::new(offset.0 + center.x, SOURCE_OFFSET + self.eye.y, offset.1 + center.z);
        let end = top.mad(axis, MAX_DISTANCE);
        // Drops start up to half the radius away, and leave the way of the wind by up to 1.5 times the angle.
        let start_room = self.radius.abs() * 0.5;
        let end_room = start_room + MAX_DISTANCE * 0.4;
        let low = |a: f32, b: f32| (a - start_room).min(b - end_room);
        let high = |a: f32, b: f32| (a + start_room).max(b + end_room);
        // A bit more, so that rounding puts no drop outside
        let min = Vec3::new(low(top.x, end.x), top.y - MAX_DISTANCE - 0.1, low(top.z, end.z));
        let max = Vec3::new(high(top.x, end.x), top.y + 0.1, high(top.z, end.z));
        let (center, size) = (min.add(max).mul(0.5), max.sub(min).mul(0.5));
        let mut spheres = core::ptr::null();
        // SAFETY: the C++ gave the function and its context, and keeps the list until the drops are done.
        let spheres = unsafe {
            let count = (self.rays.near)(self.ctx, &center, &size, &mut spheres);
            if_thrown(count < 0);
            if count == 0 { &[] } else { core::slice::from_raw_parts(spheres, count as usize) }
        };
        Near { rain: self, min, max, spheres, list: Vec::new(), now: 0, hits: core::ptr::null() }
    }

    fn wind(&self) -> f32 {
        clamp(self.wind_velocity * 0.001, 0.0, 1.0)
    }

    /// [`lean`](Self::lean) of this frame. The C++ works it out again for each drop.
    fn lean_now<'f>(&self, frame: &'f Frame) -> &'f ((f32, f32), Vec3) {
        frame.lean.get_or_init(|| self.lean(self.wind(), -self.wind_direction))
    }

    /// `Prepare`: how far to the side drops start, and the way they fall.
    fn lean(&self, velocity: f32, direction: f32) -> ((f32, f32), Vec3) {
        let gust = self.gust.borrow_mut().go_on(self.clock * 0.3) * 2.0;
        let velocity = clamp(velocity + gust, 0.0, 1.0);
        let pitch = DROP_MAX_ANGLE * velocity;
        let axis = Vec3::from_hp(direction, pitch - PI_DIV_2);
        let mut dist = crt::sinf(pitch) * SOURCE_OFFSET;
        dist /= crt::sinf(PI_DIV_2 - pitch);
        // 0 is north
        let north = direction - PI_DIV_2;
        ((dist * crt::cosf(north), dist * crt::sinf(north)), axis)
    }

    /// `Born`
    fn born(&self, drop: &mut Drop, frame: &mut Frame) {
        let velocity = self.wind();
        let (offset, axis) = *self.lean_now(frame);
        let r = self.radius * 0.5;
        // Ahead of the player
        let center = self.eye.mad(self.look, 5.0);
        self.random.draw(|random| {
            let x = random.rand_f_range(-r, r);
            let z = random.rand_f_range(-r, r);
            let angle = random.rand_f_range(-DROP_ANGLE, DROP_ANGLE) * (1.5 - velocity);
            drop.dir = Vec3::random_dir_in_cone(axis, angle, random);
            drop.at = Vec3::new(offset.0 + center.x + x, SOURCE_OFFSET + self.eye.y, offset.1 + center.z + z);
            drop.speed =
                random.rand_f_range(DROP_SPEED.0, DROP_SPEED.1) * self.speed * clamp(velocity * 1.5, 0.5, 1.0);
        });
        match self.pick(frame, drop.at, drop.dir) {
            Some(height) => self.renew(drop, height, true),
            None => self.renew(drop, MAX_DISTANCE, false),
        }
    }

    /// `RenewItem`: when the drop ends, after `height` more metres.
    fn renew(&self, drop: &mut Drop, height: f32, hit: bool) {
        drop.uv_set = self.random.draw(|r| r.rand_i_max(2)) as u32;
        let after = |ms: f32| self.time.wrapping_add(i_floor(ms / drop.speed) as u32).wrapping_sub(self.time_delta);
        let ends = after(1000.0 * height);
        let hits = if hit { ends } else { after(2.0 * 1000.0 * height) };
        drop.ends = ends;
        drop.hits = hits;
        drop.hit = if hit { drop.at.mad(drop.dir, height) } else { drop.at };
    }

    /// `Hit`: every other drop that lands makes a splash.
    fn splash(&self, at: Vec3) {
        if self.random.draw(|r| r.rand_i_max(2)) != 0 {
            return;
        }
        if let Some(p) = self.splashes.take() {
            let mut xform = Matrix::rotate_y(self.random.draw(|r| r.rand_f_max(PI_MUL_2)));
            xform.c = at;
            p.time = SPLASH_TIME;
            p.bounds = Sphere { p: xform.transform_tiny(self.bounds.p), r: self.bounds.r };
            p.xform = xform;
        }
    }

    /// One more drop has come round; the renderer shows fewer again if it showed too many.
    fn one_less(&self, wanted: u32) {
        if self.shown.load(Relaxed) > wanted {
            self.shown.fetch_sub(1, Relaxed);
        }
    }

    /// The rest of `UpdateItems`. The drops from `old` on are new.
    /// Leaves by [`if_thrown`] if the game threw.
    pub fn update(&self, drops: &mut [Drop], old: usize) {
        /// Also when the game threw
        struct Done(unsafe extern "C" fn());
        impl core::ops::Drop for Done {
            fn drop(&mut self) {
                // SAFETY: nobody looks at what it had any more.
                unsafe { (self.0)() };
            }
        }
        let _done = Done(self.rays.done);
        let mut frame = Frame { lean: OnceCell::new(), near: None };
        if self.together && drops.len() - old + drops[..old].iter().filter(|d| d.ends < self.time).count() >= MANY {
            frame.near = Some(self.near(&frame));
        }
        for drop in &mut drops[old..] {
            self.born(drop, &mut frame);
        }
        let wanted = drops.len() as u32;
        self.shown.store(wanted, Relaxed);

        let eye = self.eye;
        let source = Vec3::new(eye.x, eye.y + SOURCE_OFFSET, eye.z);
        let source = Plane::from_point_normal(source, Vec3::new(0.0, -1.0, 0.0));
        for drop in drops {
            if drop.hits < self.time {
                self.splash(drop.hit);
                self.one_less(wanted);
            }
            if drop.ends < self.time {
                self.born(drop, &mut frame);
                self.one_less(wanted);
            }
            drop.at = drop.at.mad(drop.dir, drop.speed * self.dt);

            let away = Vec3::new(drop.at.x - eye.x, 0.0, drop.at.z - eye.z);
            let len = away.square_magnitude();
            if len > WRAP_RADIUS_SQR {
                self.wrap(drop, away, len.sqrt(), &source, &mut frame);
            }
        }
    }

    /// The drop is too far away: lets it go on at the opposite side, or start anew.
    fn wrap(&self, drop: &mut Drop, away: Vec3, len: f32, source: &Plane, frame: &mut Frame) {
        if drop.at.y - self.eye.y < SINK_OFFSET {
            drop.ends = 0;
            return;
        }
        drop.at = drop.at.mad(away.div(len), -(len + self.radius));
        let Some(start) = source.intersect_ray_point(drop.at, drop.dir.neg()) else {
            drop.ends = 0;
            return;
        };
        let gone_sqr = drop.at.distance_to_sqr(start);
        match self.pick(frame, start, drop.dir) {
            // It would already have hit something.
            Some(height) if height * height <= gone_sqr => drop.ends = 0,
            Some(height) => self.renew(drop, height - gone_sqr.sqrt(), true),
            None => self.renew(drop, MAX_DISTANCE - gone_sqr.sqrt(), false),
        }
    }
}

/// How many drops there are to be for `rain_density`. The other numbers are from the console.
pub fn wanted(density: f32, exponent: f32, k: f32, most: i32) -> u32 {
    let factor = crt::powf(density, exponent);
    i_floor(0.01 * (1.0 + factor * k) * most as f32) as u32
}

/// How strong the rain sounds: half by its density, half by the wind.
pub fn strength(density: f32, wind_velocity: f32) -> f32 {
    let wind = clamp(wind_velocity * 0.001, 0.0, 1.0) * if density > 0.0 { 1.0 } else { 0.0 };
    density * 0.5 + wind * 0.5
}

/// How open the sky is above the player: the brightest side, without that from below.
pub fn openness(hemi_cube: &[f32; 6]) -> f32 {
    [1, 2, 3, 5].iter().fold(hemi_cube[0], |m, &i| max(m, hemi_cube[i]))
}

/// `hemi_factor` follows the openness within about a second.
pub fn follow(factor: f32, openness: f32, dt: f32) -> f32 {
    let t = clamp(dt, 0.001, 1.0);
    factor * (1.0 - t) + openness * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Drop>(), size_of::<Splash>(), size_of::<Rays>()], [52, 104, 40]);
    }

    #[test]
    fn amounts() {
        assert_eq!(wanted(1.0, 1.0, 99.0, 2500), 2500);
        assert_eq!(strength(0.5, 2000.0), 0.75);
        assert_eq!(strength(0.0, 2000.0), 0.0);
        assert_eq!(openness(&[0.1, 0.2, 0.3, 0.2, 0.9, 0.1]), 0.3);
    }

    // Objects of all sizes in the real tree, and rays as those of drops
    fn scene(count: usize, seed: u32) -> (crate::spatial::Tree, Vec<Box<crate::spatial::Body>>, Vec<(Vec3, Vec3)>) {
        let mut state = seed;
        let mut any = |min: f32, max: f32| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            min + (state >> 8) as f32 / 16777216.0 * (max - min)
        };
        let mut tree = crate::spatial::Tree::new();
        let bodies: Vec<_> = (0..count)
            .map(|i| {
                let p = Vec3::new(any(-150.0, 150.0), any(-20.0, 30.0), any(-150.0, 150.0));
                let r = if i % 20 == 0 { any(0.0, 40.0) } else { any(0.0, 2.0) };
                Box::new(crate::spatial::Body { kind: 4, sphere: Sphere { p, r } })
            })
            .collect();
        for (i, b) in bodies.iter().enumerate() {
            unsafe { tree.insert(core::ptr::without_provenance_mut(i + 1), &**b) };
        }
        let rays = (0..200)
            .map(|_| {
                let dir = Vec3::new(any(-0.6, 0.6), -1.0, any(-0.6, 0.6));
                (Vec3::new(any(-15.0, 15.0), 20.0, any(-15.0, 15.0)), dir.div(dir.square_magnitude().sqrt()))
            })
            .collect();
        (tree, bodies, rays)
    }

    fn by_box(tree: &crate::spatial::Tree) -> Vec<usize> {
        let mut near = Vec::new();
        tree.query_box(0, 4, Vec3::new(0.0, 5.0, 0.0), Vec3::new(32.0, 15.1, 32.0), &mut |o| near.push(o.addr() - 1));
        near
    }

    #[test]
    fn the_list_has_what_the_tree_finds_for_each_ray() {
        let mut found = 0;
        for seed in 0..200 {
            let (tree, bodies, rays) = scene(1 + seed as usize * 10, seed);
            let near = by_box(&tree);
            for (start, dir) in rays {
                let mut wanted = Vec::new();
                tree.query_ray(0, 4, start, dir, MAX_DISTANCE, &mut |o| wanted.push(o.addr() - 1));
                let mut list = near.clone();
                list.retain(|&i| passes(&bodies[i].sphere, start, dir, MAX_DISTANCE));
                assert_eq!(list, wanted); // in the same order
                found += list.len();
            }
        }
        assert!(found > 25_000, "{found}");
    }

    /// `cargo test --release --lib rain -- --ignored --nocapture`
    #[test]
    #[ignore = "only measures"]
    fn time_of_looking_for_objects() {
        for count in [300, 1000, 3000] {
            let (tree, bodies, rays) = scene(count, 1);
            let time = |f: &mut dyn FnMut() -> usize| {
                let best = (0..200).map(|_| {
                    let start = std::time::Instant::now();
                    core::hint::black_box(f());
                    start.elapsed()
                });
                best.min().unwrap().as_secs_f64() * 1e6
            };
            let tree_each = time(&mut || {
                let mut n = 0;
                rays.iter().for_each(|&(s, d)| tree.query_ray(0, 4, s, d, MAX_DISTANCE, &mut |_| n += 1));
                n
            });
            let look = time(&mut || by_box(&tree).len());
            let near: Vec<_> = by_box(&tree).iter().map(|&i| bodies[i].sphere).collect();
            let list_each = time(&mut || rays.iter().map(|&(s, d)| near.iter().filter(|b| passes(b, s, d, MAX_DISTANCE)).count()).sum());
            println!("{count} objects, {} near: tree {:.3} us a ray; one look {look:.3} us, then {:.3} us a ray", near.len(), tree_each / 200.0, list_each / 200.0);
        }
    }
}

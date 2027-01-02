//! Bullets, ported from `src/xrGame/Level_Bullet_Manager.cpp` and
//! `Level_bullet_manager_firetrace.cpp`: how they fly, whom they hit and what is left of them
//! afterwards.
//!
//! The bullets themselves and what they did are in [`crate::bullet_list`]. The ray query, the objects, scripts, sounds
//! and marks stay in C++; [`Game`] asks for them.

use crate::area::{target, Found, Object, RayDefs};
use crate::cdb::{Tri, OPT_FULL_TEST};
use crate::math::crt;
use crate::math::random::Random;
use crate::math::scalar::{clamp, deg2rad, i_floor, is_zero, max, min, similar};
use crate::math::sphere::Sphere;
use crate::math::{Matrix, Pick, Vec3, EPS, EPS_S, PI};
use core::ffi::c_char;

/// `parent_ignore_distance`: a bullet flies this far before it can hit the one who fired it.
const LEAVES_SHOOTER: f32 = 3.0;
/// `air_resistance_epsilon`: air slows a bullet down until this long before it would stand still.
/// From then on it only falls.
const BEFORE_STANDSTILL: f32 = 0.1;
/// A path may be this far from a straight line.
const BEND: f32 = 0.1;

pub mod flags {
    pub const RICOCHET_WAS: u16 = 1 << 0;
    pub const EXPLOSIVE: u16 = 1 << 1;
    pub const ALLOW_TRACER: u16 = 1 << 2;
    pub const ALLOW_RICOCHET: u16 = 1 << 3;
    pub const ALLOW_SENDHIT: u16 = 1 << 4;
    pub const AIM_BULLET: u16 = 1 << 5;
    pub const MAGNETIC_BEAM: u16 = 1 << 6;
}

/// `SBullet_Hit`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Force {
    pub power: f32,
    pub impulse: f32,
}

/// `SBullet`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Bullet {
    pub init_frame: u32,
    pub flags: u16,
    pub material: u16,
    pub pos: Vec3,
    pub dir: Vec3,
    pub speed: f32,
    pub parent: u16,
    pub weapon: u16,
    /// The section of the cartridge, a shared text of the game
    pub cartridge: *const c_char,
    pub id: u32,
    pub fly_dist: f32,
    pub tracer_start: Vec3,
    /// Where it was fired or last changed its direction. The path since then is a formula.
    pub start: Vec3,
    pub start_velocity: Vec3,
    pub born: u32,
    /// Seconds since then.
    pub life: f32,
    /// `change_rajectory_count`: how often it changed direction in this update.
    pub turns: u32,
    pub force: Force,
    pub air_resistance: f32,
    pub max_speed: f32,
    pub max_dist: f32,
    pub armor_piercing: f32,
    pub wallmark_size: f32,
    pub color: u8,
    pub hit_type: u32,
    /// `m_whine_snd`: which of the sounds of a near miss it made last, or -1
    pub whine: i32,
    pub target: u16,
    /// Not zero while it is inside a material of the level that slows it down.
    pub density_mode: u8,
    pub density: f32,
    pub density_begin: Vec3,
    /// The number that says whether it misses the actor, or [`NOT_DRAWN`]
    pub luck: f32,
}

/// The luck of a bullet that has not come near the actor yet
pub const NOT_DRAWN: f32 = -1.0;

/// The numbers of the config, section `bullet_manager`
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    pub gravity: f32,
    pub air_resistance: f32,
    pub collision_energy_min: f32,
    pub collision_energy_max: f32,
    /// `m_fHPMaxDist`: from here on the chance to hit is the shooter's.
    pub aim_distance: f32,
}

/// `XrRsBulletLevel`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub min: Vec3,
    pub max: Vec3,
    pub verts: *const Vec3,
    pub tris: *const Tri,
}

/// What does not change while the bullets fly.
#[derive(Clone, Copy, Debug)]
pub struct World {
    pub settings: Settings,
    pub level: Level,
}

/// What a bullet meets.
pub enum Meeting<'a> {
    /// Does the ray have to be tested against this object?
    Object(&'a RayDefs, Object),
    /// The ray hits this. Does it go on?
    Hit(&'a Found),
}

/// The part of `SGameMtl` that matters to a bullet.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Material {
    /// `fShootFactor`: the armour piercing it takes to get through. 0 does not stop anything.
    pub armor: f32,
    pub density: f32,
    pub no_ricochet: u32,
}

/// A living actor or stalker.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Person {
    /// 0: not one of them.
    pub kind: u32,
    /// Bounds, relative to the object.
    pub bounds: Sphere,
    pub place: Matrix,
}
const ACTOR: u32 = 1;

/// How well the shooter shoots.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Odds {
    /// `hit_probability_factor` of a stalker, 1 for others.
    pub skill: f32,
    /// `HitProbability` of the actor, or `hit_probability` of the weapon if there is one.
    pub chance: f32,
    pub has_weapon: u32,
}

/// Where the ray meets the drawn surface of a model.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Surface {
    /// 0: this object does without that test, 1: it does at `range`, 2: it misses.
    pub result: u32,
    pub range: f32,
}

/// The middle of a bone's collision form.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Center {
    /// 0: the object has no such form, 1: the form has no such bone, 2: here it is.
    pub result: u32,
    pub center: Vec3,
}

/// What a hit does
#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub force: Force,
    pub normal: Vec3,
    /// The last thing this bullet hit was the same object.
    pub repeated: bool,
}

/// What the bullets ask of the game, always in the same order.
pub trait Game {
    /// `CObjectSpace::RayQuery`: tells about everything on the way. First come the objects nearby,
    /// then the hits, the nearest first. Returns whether something was hit, and the range of the
    /// first hit.
    fn ray_query(&mut self, ray: &RayDefs, meet: &mut dyn FnMut(&mut Self, Meeting) -> bool) -> (bool, Option<f32>);
    fn id(&mut self, o: Object) -> u16;
    fn person(&mut self, o: Object) -> Person;
    fn odds(&mut self, o: Object, b: &Bullet) -> Odds;
    /// Does the ray hit the object?
    fn form_ray(&mut self, o: Object, ray: &RayDefs) -> bool;
    /// The bullet passes somebody by.
    fn whine(&mut self, b: &mut Bullet, at: Vec3);
    /// The engine's random numbers: `::Random` itself, from which other threads draw meanwhile.
    fn random(&mut self) -> &mut Random;
    /// `rand()` of the C library.
    fn c_rand(&mut self) -> i32;
    fn material(&mut self, index: u16) -> Material;
    /// The material of a bone. None if the object is not a model with bones.
    fn bone_material(&mut self, o: Object, bone: i32) -> Option<u16>;
    fn surface(&mut self, o: Object, bone: i32, start: Vec3, dir: Vec3, range: f32) -> Surface;
    fn bone_center(&mut self, o: Object, bone: i32) -> Center;
    /// Adds a hit to the events, with the bullet as it is now, and tells the scripts.
    fn hit_begins(&mut self, b: &mut Bullet, at: Vec3, hit: &Found, material: u16);
    /// Fills in what it did.
    fn hit_ends(&mut self, impact: &Impact);
    /// Tells the scripts that the bullet moved.
    fn moved(&mut self, b: &Bullet);
    /// Adds the end of the bullet with this place in the list to the events.
    fn gone(&mut self, b: &mut Bullet, place: u16);
}

// ---- the path ----------------------------------------------------------------------------

/// The path of a bullet: slowed down by the air, then falling.
#[derive(Clone, Copy)]
struct Path {
    start: Vec3,
    velocity: Vec3,
    gravity: Vec3,
    air: f32,
}

impl Path {
    /// It goes straight up or down.
    fn vertical(&self) -> bool {
        is_zero(Vec3::new(self.velocity.x, 0.0, self.velocity.z).square_magnitude(), EPS_S)
    }
    /// The formula with air resistance does not work for vertical paths; they do without.
    fn vertical_velocity(&self, time: f32) -> Vec3 {
        self.velocity.mad(self.gravity, time)
    }
    fn slowed_velocity(&self, time: f32) -> Vec3 {
        self.velocity.mul(max(0.0, 1.0 - self.air * time)).mad(self.gravity, time)
    }
    fn slowed_position(&self, time: f32) -> Vec3 {
        let half_sqr = time * time * 0.5;
        self.start.mad(self.velocity, time).mad(self.velocity.mul(-self.air), half_sqr).mad(self.gravity, half_sqr)
    }

    /// `trajectory_velocity`
    fn velocity(&self, time: f32) -> Vec3 {
        // Twice as long as in `position`.
        let slowed = max(0.0, 2.0 / self.air - BEFORE_STANDSTILL);
        let falling = time - slowed;
        if falling < 0.0 {
            return if self.vertical() { self.vertical_velocity(time) } else { self.slowed_velocity(time) };
        }
        self.slowed_velocity(slowed).mad(self.gravity, falling)
    }

    /// `trajectory_position`
    fn position(&self, time: f32) -> Vec3 {
        let slowed = self.fall_time();
        let falling = time - slowed;
        if falling < 0.0 {
            return if self.vertical() {
                self.start.mad(self.velocity, time).mad(self.gravity, time * time * 0.5)
            } else {
                self.slowed_position(time)
            };
        }
        self.slowed_position(slowed).mad(self.slowed_velocity(slowed), falling).mad(self.gravity, falling * falling * 0.5)
    }

    /// When it starts to fall.
    fn fall_time(&self) -> f32 {
        max(0.0, 1.0 / self.air - BEFORE_STANDSTILL)
    }
    fn falls(&self, time: f32) -> bool {
        self.air * (time + BEFORE_STANDSTILL) >= 1.0
    }

    /// `trajectory_pick_error`: how far the path between two times is from a straight line.
    fn bend(&self, low: f32, high: f32) -> f32 {
        let start = self.position(low);
        let target = self.position(high);
        let middle = self.position((high + low) * 0.5);
        let to_middle = middle.sub(start);
        let magnitude = to_middle.magnitude();
        let to_middle = to_middle.mul(1.0 / magnitude);
        let to_target = target.sub(start).normalize();
        let cosine = max(-1.0, min(to_middle.dot(to_target), 1.0));
        magnitude * (1.0 - cosine * cosine).sqrt()
    }
}

/// Halves the time between `low` and `high` until it is clear how long `good` holds.
fn longest(mut low: f32, mut high: f32, mut good: impl FnMut(f32) -> bool) -> f32 {
    let mut time = high;
    while !similar(low, high, EPS) {
        if good(time) {
            low = time;
        } else {
            high = time;
        }
        time = (low + high) * 0.5;
    }
    low
}

impl Bullet {
    fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }
    fn path(&self, w: &World) -> Path {
        Path {
            start: self.start,
            velocity: self.start_velocity,
            gravity: Vec3::new(0.0, -w.settings.gravity, 0.0),
            air: w.settings.air_resistance,
        }
    }
    fn set_velocity(&mut self, v: Vec3) {
        self.speed = v.magnitude();
        self.dir = v.normalize_safe();
    }

    // How long can it fly until it has come as far as it may?

    /// `trajectory_select_pick_gravity`
    fn range_falling(&self, p: &Path, low: f32, high: f32) -> f32 {
        let distance = self.max_dist - self.fly_dist;
        let time = high - low;
        if p.velocity.mul(time).mad(p.gravity, time * time * 0.5).magnitude() <= distance {
            return high;
        }
        let gravity = -p.gravity.y;
        let time = ((self.speed * self.speed + 2.0 * distance * gravity).sqrt() - self.speed) / gravity;
        clamp(low + time, low, high)
    }
    /// `trajectory_select_pick_parabolic`
    fn range_slowed(&self, p: &Path, low: f32, high: f32) -> f32 {
        let distance = self.max_dist - self.fly_dist;
        let start = p.position(low);
        longest(low, high, |time| {
            let middle = p.position(low + (time - low) * 0.5);
            let target = p.position(time);
            start.distance_to(middle) + middle.distance_to(target) < distance
        })
    }

    /// `trajectory_select_pick_time`: until when it flies almost straight.
    fn straight_until(&self, p: &Path, low: f32, high: f32) -> f32 {
        let reach = if p.falls(low) {
            let reach = self.range_falling(p, low, high);
            return if reach <= high { reach } else { high };
        } else if p.air * (high + BEFORE_STANDSTILL) < 1.0 {
            self.range_slowed(p, low, high)
        } else {
            let fall = p.fall_time();
            if !similar(fall, low, EPS) {
                self.range_slowed(p, low, fall)
            } else {
                self.range_falling(p, fall, high)
            }
        };
        longest(low, reach, |time| p.bend(low, time) < BEND)
    }
}

// ---- a hit -------------------------------------------------------------------------------

/// A flight along a straight line: `bullet_test_callback_data`.
struct Leg {
    collide_position: Vec3,
    collide_time: f32,
    high: f32,
    distance: f32,
}

/// `update_bullet`: moves the bullet to the time when it reaches the place of the hit.
fn arrive(b: &mut Bullet, leg: &mut Leg, p: &Path) {
    let falls = p.falls(b.life);
    let vertical = p.vertical();
    if falls || vertical {
        let fall = if falls { p.fall_time() } else { 0.0 };
        let from = p.position(fall);
        let velocity = p.velocity(fall);
        let level_speed = Vec3::new(velocity.x, 0.0, velocity.z).magnitude();
        leg.collide_time = if !is_zero(level_speed, EPS_S) {
            let mut way = leg.collide_position.sub(from);
            way.y = 0.0;
            fall + way.magnitude() / level_speed
        } else {
            let speed = velocity.magnitude();
            let gravity = -p.gravity.y;
            let distance = from.distance_to(leg.collide_position);
            fall + ((speed * speed + 2.0 * distance * gravity).sqrt() - speed) / gravity
        };
        leg.collide_time = clamp(leg.collide_time, b.life, leg.high);
    } else {
        let mut way = leg.collide_position.sub(b.start);
        way.y = 0.0;
        let way = way.magnitude();
        let level_speed = Vec3::new(p.velocity.x, 0.0, p.velocity.z).magnitude();
        leg.collide_time = if p.air > 0.0 {
            let value = clamp(2.0 * p.air * way / level_speed, 0.0, 1.0);
            (1.0 - (1.0 - value).sqrt()) / p.air
        } else {
            way / level_speed
        };
        leg.collide_time = clamp(leg.collide_time, b.life, leg.high);
        leg.collide_position = p.position(leg.collide_time);
    }
    b.set_velocity(p.velocity(leg.collide_time));
}

/// `test_callback`: does the ray have to be tested against this object? Those who are well aimed
/// at may still be lucky.
fn wanted(g: &mut impl Game, w: &World, b: &mut Bullet, ray: &RayDefs, o: Object) -> bool {
    if o.is_null() {
        return true;
    }
    if g.id(o) == b.parent {
        return !(b.fly_dist < LEAVES_SHOOTER && !b.has(flags::RICOCHET_WAS));
    }
    let person = g.person(o);
    if person.kind == 0 {
        return true;
    }
    let around = Sphere { p: person.place.transform_tiny(person.bounds.p), r: person.bounds.r };
    let mut range = ray.range;
    if around.intersect_full(b.pos, b.dir, &mut range) == Pick::None {
        return false;
    }
    if person.kind == ACTOR {
        let odds = g.odds(o, b);
        let far = if odds.has_weapon != 0 { min(1.0, (b.fly_dist + range) / w.settings.aim_distance) } else { 1.0 };
        let chance = far * odds.chance + (1.0 - far) * 1.0;
        // One number for the whole flight. C++ draws a new one in every step that meets the actor's bounds, so a bullet that
        // had missed got another chance, and more of them at a high frame rate.
        if b.luck == NOT_DRAWN {
            b.luck = g.random().rand_f_range(0.0, 1.0);
        }
        let luck = b.luck;
        // Not `<=`: NaN hits, as in C++.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        if !(luck > chance * odds.skill) && g.form_ray(o, ray) {
            return true;
        }
    }
    g.whine(b, b.pos.mad(b.dir, range));
    // The ray query tests a stalker's bones itself. For the actor that was just done.
    person.kind != ACTOR
}

/// `_nrand`: a random number, most often close to 0. Draws one number or more.
fn normal_random(sigma: f32, r: &mut Random, c_rand: i32) -> f32 {
    if sigma == 0.0 {
        return 0.0;
    }
    let mut y;
    loop {
        y = -crt::logf(r.rand_f());
        let off = y - 1.0;
        // Not `<=`: NaN ends it, as in C++.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        if !(r.rand_f() > crt::expf(-(off * off) * 0.5)) {
            break;
        }
    }
    let y = if c_rand & 1 != 0 { y } else { -y };
    y * sigma * (1.0 / 0.7975)
}

/// `random_dir` in `WeaponFire.cpp`: a direction close to `dir`.
pub fn random_dir(dir: Vec3, dispersion: f32, r: &mut Random, c_rand: i32) -> Vec3 {
    let alpha = clamp(normal_random(dispersion / 3.0, r, c_rand), -dispersion, dispersion);
    let theta = r.rand_f_range(0.0, PI);
    let away = crt::tanf(alpha);
    let (u, v) = dir.orthonormal_basis();
    let t = u.mul(away * crt::sinf(theta)).add(v.mul(away * crt::cosf(theta)));
    dir.add(t).normalize()
}

/// `ObjectHit`: what the hit does to the target, and to the bullet.
fn strike(g: &mut impl Game, w: &World, b: &mut Bullet, at: Vec3, hit: &Found, material: u16) -> (Force, Vec3) {
    let mtl = g.material(material);
    let mut normal = Vec3::ZERO;
    if !hit.object.is_null() {
        let bone = g.bone_center(hit.object, hit.element);
        if bone.result != 0 {
            if bone.result == 2 {
                normal = at.sub(bone.center);
            }
            let len = normal.square_magnitude();
            normal = if !is_zero(len, EPS_S) { normal.div(len.sqrt()) } else { b.dir.neg() };
        }
    } else {
        // SAFETY: the ray query found this triangle in the level.
        let [p0, p1, p2] = unsafe { (*w.level.tris.offset(hit.element as isize)).verts.map(|v| *w.level.verts.add(v as usize)) };
        normal = Vec3::normal_of(p0, p1, p2);
        let place = b.pos.mad(b.dir, hit.range);
        if b.density_mode != 0 {
            b.speed -= b.density_begin.distance_to(place) * b.density;
            if b.speed < 0.0 {
                b.speed = 0.0;
            }
        }
        b.density_mode = (normal.dot(b.dir) < 0.0).into();
        if b.density_mode != 0 {
            b.density = mtl.density;
            b.density_begin = place;
        }
    }

    let old_speed = b.speed;
    let speed_factor = b.speed / b.max_speed;
    let mut force = Force { power: b.force.power * speed_factor, impulse: 0.0 };

    let ap = b.armor_piercing;
    // Above 0 if the bullet gets through.
    let through = if ap > EPS && ap >= mtl.armor { (ap - mtl.armor) / ap } else { 0.0 };
    if similar(mtl.armor, 0.0, EPS) {
        return (force, normal);
    }
    if b.has(flags::MAGNETIC_BEAM) && through > EPS {
        b.armor_piercing -= mtl.armor * b.air_resistance;
        return (force, normal);
    }

    let c_rand = g.c_rand();
    let random = g.random();
    let bounced = random_dir(b.dir.reflect(normal), deg2rad(10.0), random, c_rand);
    let graze = b.dir.dot(bounced);
    let limit = random.rand_f_range(0.2, 0.6);
    let scale;
    if limit < graze && mtl.no_ricochet == 0 && b.has(flags::ALLOW_RICOCHET) {
        b.flags = b.flags & !flags::ALLOW_RICOCHET | flags::RICOCHET_WAS;
        // The steeper it hits, the more it loses.
        let left = 1.0 - b.dir.dot(normal).abs() * w.settings.collision_energy_min;
        scale = clamp(left, 0.0, w.settings.collision_energy_max);
        b.dir = bounced;
        b.pos = at;
    } else if through < EPS {
        scale = 0.0;
    } else {
        scale = through;
        b.pos = b.pos.mad(b.dir, EPS);
        b.dir = Vec3::random_dir_in_cone(b.dir, deg2rad(2.0), random);
    }

    b.speed *= scale;
    let energy_lost = 1.0 - b.speed / old_speed;
    force.impulse = b.force.impulse * speed_factor * energy_lost;
    (force, normal)
}

/// `RegisterEvent` for a hit.
fn register(g: &mut impl Game, w: &World, b: &mut Bullet, at: Vec3, hit: &Found, material: u16) {
    g.hit_begins(b, at, hit, material);
    let (force, normal) = strike(g, w, b, at, hit, material);
    let mut repeated = false;
    if !hit.object.is_null() {
        let id = g.id(hit.object);
        repeated = id == b.target;
        b.target = id;
    }
    g.hit_ends(&Impact { force, normal, repeated });
}

/// `firetrace_callback`: the ray hits something. Does it go on?
fn meet(g: &mut impl Game, w: &World, b: &mut Bullet, leg: &mut Leg, hit: &Found) -> bool {
    leg.collide_position = b.pos.mad(b.dir, hit.range);
    arrive(b, leg, &b.path(w));
    if is_zero(b.speed, EPS_S) {
        return false;
    }
    if is_zero(leg.collide_time, EPS_S) {
        return true;
    }
    let material = if hit.object.is_null() {
        // SAFETY: the ray query found this triangle in the level.
        let tri = unsafe { &*w.level.tris.offset(hit.element as isize) };
        (tri.dummy & 0x3FFF) as u16
    } else {
        let Some(material) = g.bone_material(hit.object, hit.element) else { return false };
        let surface = g.surface(hit.object, hit.element, b.pos, b.dir, leg.distance);
        match surface.result {
            0 => {}
            1 => leg.collide_position = b.pos.mad(b.dir, surface.range),
            _ => return true,
        }
        material
    };
    register(g, w, b, leg.collide_position, hit, material);
    false
}

// ---- the flight --------------------------------------------------------------------------

/// `trajectory_check_error`: flies straight from where the bullet is at `low` to where it is at
/// `high`. None if nothing was in the way; otherwise the time of the hit, where the bullet now
/// starts anew.
fn fly_straight(g: &mut impl Game, w: &World, b: &mut Bullet, low: f32, high: f32) -> Option<f32> {
    let p = b.path(w);
    let start = p.position(low);
    let way = p.position(high).sub(start);
    let distance = way.magnitude();
    if is_zero(distance, EPS_S) {
        return None;
    }
    let dir = way.mul(1.0 / distance);
    let mut leg = Leg { collide_position: Vec3::ZERO, collide_time: 0.0, high, distance };
    b.flags &= !flags::RICOCHET_WAS;
    b.dir = dir;

    let ray = RayDefs { start, dir, range: distance, flags: OPT_FULL_TEST, target: target::OBJECT | target::STATIC };
    let (any, first) = g.ray_query(&ray, &mut |g, meeting| match meeting {
        Meeting::Object(ray, o) => wanted(g, w, b, ray, o),
        Meeting::Hit(hit) => meet(g, w, b, &mut leg, hit),
    });
    if !any || leg.collide_time == 0.0 {
        return None;
    }

    b.turns = b.turns.wrapping_add(1);
    b.start = leg.collide_position;
    b.tracer_start = b.pos;
    b.pos = leg.collide_position;
    b.start_velocity = b.dir.mul(b.speed);
    b.born = b.born.wrapping_add(i_floor(leg.collide_time * 1000.0) as u32);
    b.life = 0.0;
    if let Some(range) = first {
        b.fly_dist += range;
    }
    Some(leg.collide_time)
}

/// `try_update_bullet`: moves the bullet to where it is at `time`. False if that is its end.
fn advance(g: &mut impl Game, w: &World, b: &mut Bullet, time: f32) -> bool {
    let p = b.path(w);
    let pos = p.position(time);
    b.fly_dist += b.pos.distance_to(pos);
    if b.fly_dist >= b.max_dist {
        return false;
    }
    let (low, high) = (w.level.min, w.level.max);
    if b.pos.x < low.x || b.pos.x > high.x || b.pos.y < low.y || b.pos.z < low.z || b.pos.z > high.z {
        return false;
    }
    // At the time before, as in C++.
    let velocity = p.velocity(b.life);
    let speed = velocity.magnitude();
    b.speed = speed;
    if is_zero(speed, EPS_S) {
        return false;
    }
    b.pos = pos;
    b.dir = velocity.normalize_safe();
    b.life = time;
    g.moved(b);
    true
}

/// `process_bullet`: moves a bullet on by `delta` milliseconds. False if it is gone.
pub fn fly(g: &mut impl Game, w: &World, b: &mut Bullet, delta: u32) -> bool {
    b.tracer_start = b.pos;
    let mut low = b.life;
    let mut high = b.life + delta as f32 / 1000.0;
    b.turns = 0;
    loop {
        if b.speed < 1.0 || b.turns >= 32 {
            return false;
        }
        let time = b.straight_until(&b.path(w), low, high);
        if time == low {
            return false;
        }
        if let Some(hit) = fly_straight(g, w, b, low, time) {
            low = 0.0;
            high = high - time + (time - hit);
            if similar(low, high, EPS) || is_zero(b.speed, EPS_S) {
                return !is_zero(b.speed, EPS_S);
            }
            continue;
        }
        if !advance(g, w, b, time) {
            return false;
        }
        if similar(time, high, EPS) {
            return true;
        }
        low = time;
    }
}

/// `UpdateWorkload`: moves all bullets, the last one first. That way the list keeps its order up to
/// the places of those that are gone, when these are removed one after the other.
pub fn fly_all(g: &mut impl Game, w: &World, bullets: &mut [Bullet], delta: u32) {
    for (i, b) in bullets.iter_mut().enumerate().rev() {
        if !fly(g, w, b, delta) {
            g.gone(b, i as u16);
        }
    }
}

// ---- after the flight --------------------------------------------------------------------

/// `DynamicObjectHit`: a point of the world relative to the bone that was hit, or to the object if
/// it has no bones.
pub fn place_on_bone(object: &Matrix, bone: Option<&Matrix>, point: Vec3) -> Vec3 {
    let p = object.invert().transform_tiny(point);
    match bone {
        Some(bone) => bone.invert().transform_tiny(p),
        None => p,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(velocity: Vec3, air: f32) -> Path {
        Path { start: Vec3::ZERO, velocity, gravity: Vec3::new(0.0, -10.0, 0.0), air }
    }

    #[test]
    fn a_path_starts_with_its_velocity_and_ends_falling() {
        let p = path(Vec3::new(100.0, 0.0, 0.0), 0.5);
        assert_eq!(p.velocity(0.0), p.velocity);
        assert_eq!(p.position(0.0), p.start);
        let late = p.position(p.fall_time() + 5.0).sub(p.position(p.fall_time() + 4.0));
        assert!(late.x < 10.0 && late.y < -40.0, "{late:?}");
    }

    #[test]
    fn straight_parts_are_short_where_the_path_bends() {
        let fast = path(Vec3::new(800.0, 0.0, 0.0), 0.01);
        let slow = path(Vec3::new(20.0, 0.0, 0.0), 0.01);
        let until = |p: &Path| longest(0.0, 1.0, |time| p.bend(0.0, time) < BEND);
        let (fast, slow) = (until(&fast), until(&slow));
        assert!(fast > slow && slow > 0.0 && fast < 1.0, "{fast} {slow}");
    }

    #[test]
    fn a_point_on_a_bone() {
        let object = Matrix::translate(Vec3::new(1.0, 2.0, 3.0));
        let bone = Matrix::translate(Vec3::new(0.0, 1.0, 0.0));
        let point = Vec3::new(1.0, 4.0, 3.0);
        assert_eq!(place_on_bone(&object, Some(&bone), point), Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(place_on_bone(&object, None, point), Vec3::new(0.0, 2.0, 0.0));
    }

    /// The actor stands in the way of every ray, and every ray meets the body.
    struct Range(Random);
    impl Game for Range {
        fn ray_query(&mut self, _: &RayDefs, _: &mut dyn FnMut(&mut Self, Meeting) -> bool) -> (bool, Option<f32>) {
            unreachable!()
        }
        fn id(&mut self, _: Object) -> u16 {
            7
        }
        fn person(&mut self, _: Object) -> Person {
            Person { kind: ACTOR, bounds: Sphere { p: Vec3::ZERO, r: 1.0 }, place: Matrix::translate(Vec3::new(5.0, 0.0, 0.0)) }
        }
        fn odds(&mut self, _: Object, _: &Bullet) -> Odds {
            Odds { skill: 1.0, chance: 0.5, has_weapon: 0 }
        }
        fn form_ray(&mut self, _: Object, _: &RayDefs) -> bool {
            true
        }
        fn whine(&mut self, _: &mut Bullet, _: Vec3) {}
        fn random(&mut self) -> &mut Random {
            &mut self.0
        }
        fn c_rand(&mut self) -> i32 {
            0
        }
        fn material(&mut self, _: u16) -> Material {
            unreachable!()
        }
        fn bone_material(&mut self, _: Object, _: i32) -> Option<u16> {
            unreachable!()
        }
        fn surface(&mut self, _: Object, _: i32, _: Vec3, _: Vec3, _: f32) -> Surface {
            unreachable!()
        }
        fn bone_center(&mut self, _: Object, _: i32) -> Center {
            unreachable!()
        }
        fn hit_begins(&mut self, _: &mut Bullet, _: Vec3, _: &Found, _: u16) {}
        fn hit_ends(&mut self, _: &Impact) {}
        fn moved(&mut self, _: &Bullet) {}
        fn gone(&mut self, _: &mut Bullet, _: u16) {}
    }

    /// A bullet that misses the actor misses in every later step too, and half of all bullets hit at a chance of one half.
    #[test]
    fn a_bullet_is_lucky_once() {
        // SAFETY: numbers, and null for the text.
        let new = || Bullet { dir: Vec3::new(1.0, 0.0, 0.0), luck: NOT_DRAWN, parent: 1, ..unsafe { core::mem::zeroed() } };
        let level = Level { min: Vec3::ZERO, max: Vec3::ZERO, verts: core::ptr::null(), tris: core::ptr::null() };
        let w = World { settings: Settings { aim_distance: 1.0, ..Settings::default() }, level };
        let ray = RayDefs { start: Vec3::ZERO, dir: Vec3::new(1.0, 0.0, 0.0), range: 10.0, flags: 0, target: 0 };
        let (mut g, mut hits) = (Range(Random::new(1)), 0);
        let actor = core::ptr::dangling_mut::<u64>().cast();
        for _ in 0..2000 {
            let mut b = new();
            let first = wanted(&mut g, &w, &mut b, &ray, actor);
            assert!((0..6).all(|_| wanted(&mut g, &w, &mut b, &ray, actor) == first));
            hits += i32::from(first);
        }
        assert!((900..1100).contains(&hits), "{hits}");
    }
}

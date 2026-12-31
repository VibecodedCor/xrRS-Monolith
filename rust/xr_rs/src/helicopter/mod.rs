//! The helicopter: `CHelicopter`. How it flies is in [`flight`], its weapons are in [`guns`]. Here is its life: what it is told to do,
//! whom it shoots at, how it is hit, falls and explodes.
//!
//! A [`Heli`] is a whole object, see [`crate::whole`]: what happens to it is in [`life`]. The C interface is in
//! `src/xrGame/xr_rs_vehicles.h`. What is asked of the game may come back here or throw, so nothing keeps a reference to the helicopter
//! while it asks.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on an object of the game, and the game keeps it as long as it is used.

pub mod flight;
pub mod guns;
pub mod life;
pub mod scripts;

use crate::solids::skeleton::Skeleton;
use crate::solids::pieces::Pieces;
use crate::items::explosive::Charge;
use crate::scripts::bind::offer::New;
use crate::scripts::listeners::Event;
use crate::area;
use crate::cars::{names, vec3, yes};
use crate::gear::optics;
use crate::graphics::hands::{self as models, Bones};
use crate::handles::{kind as light_kind, Colors, Light, Particles, Sound, LOOPED};
use crate::hit::Sizes;
use crate::items::launcher::{self, LauncherKept};
use crate::math::color::Color;
use crate::math::{scalar, Matrix, Vec2, Vec3};
use crate::navigation::paths::Way;
use crate::navigation::paths_ffi::find_mended;
use crate::num;
use crate::object::Object;
use crate::physics::hands::{self, Shell};
use crate::solids::{lines, pieces};
use crate::vehicles::ride;
use crate::vehicles::trigger::Trigger;
use crate::vehicles::world::Shot;
use crate::weather_config::Section;
use crate::whole::Me;
use core::ffi::CStr;
use core::ptr::{null, null_mut};
use flight::{kind, Body, Movement};
use guns::{Burst, Joints};
use std::ffi::CString;
use std::sync::OnceLock;

/// `CPatrolPath`, or null
type Path = *const Way;

#[derive(Clone, Copy)]
struct Now {
    /// Milliseconds
    time: u32,
    seconds: f32,
    /// Seconds since the last frame
    passed: f32,
}

/// `EHeliHuntState`
mod hunt {
    pub const NONE: u32 = 0;
    pub const POINT: u32 = 1;
    pub const OBJECT: u32 = 2;
}

/// `CHelicopter::EHeliState`
const ALIVE: u32 = 0;
const DEAD: u32 = 1;

/// `SHeliEnemy`
struct Enemy {
    kind: u32,
    place: Vec3,
    /// How long the line of bullets is that come up to it: this time, and at most
    trail: f32,
    longest_trail: f32,
    /// Since when it shoots, -1 if it does not
    since: f32,
    id: u16,
    has_trail: bool,
}

/// `CHelicopter`
pub struct Heli {
    me: Me,
    /// What breaks off it, and what is left of it once it is destroyed
    skeleton: Skeleton,
    pieces: Pieces,
    /// How it explodes. The game has it.
    pub(crate) blast: Charge,
    trigger: Trigger,
    immunities: Sizes,
    rocket: CString,
    launcher: LauncherKept,
    path_name: Vec<u8>,
    movement: Movement,
    body: Body,
    enemy: Enemy,
    state: u32,

    rocket_range: Vec2,
    gun_range: Vec2,
    rocket_pause: u32,
    /// Degrees
    gun_tolerance: f32,
    /// How the gun is turned
    gun: Vec2,
    muzzle_at: Vec3,
    muzzle: Matrix,
    gun_bones: [u16; 2],
    uses_rockets: bool,
    uses_gun: bool,
    /// Rockets from both sides at once
    both_sides: bool,
    is_smoking: bool,
    has_light: bool,
    has_exploded: bool,
    is_dead: bool,
    ready_to_explode: bool,

    /// A path of the level
    path: Path,
    /// A path of its own instead
    circle: Vec<Vec3>,
    /// Flies to the first point of the circle, where it stops
    is_first: bool,
    /// Time that was too short for a step
    left: f32,

    muzzle_bone: u16,
    rocket_bones: [u16; 2],
    smoke_bone: u16,
    light_bone: u16,
    light_brightness: f32,
    light_range: f32,
    light_color: Color,
    /// If its color changes
    light_colors: Option<Colors>,
    light: Option<Light>,
    smoke_name: CString,
    smoke: Option<Particles>,
    engine: Option<Sound>,
    /// That of a broken one
    broken_engine: Option<Sound>,
    joints: Joints,
    gun_target: Vec2,
    gun_dir: Vec3,
    is_ready: bool,
    burst: Burst,
    last_rocket: u32,
    /// 1 or 2
    last_side: usize,

    /// Bones where bullets do more, and how much more
    weak_spots: Vec<(i16, f32)>,
    /// Bones that are gone once it falls
    lost_bones: Vec<u16>,
    fall_turn: Vec3,
    fall_part: f32,
    smoke_place: Matrix,
}


unsafe fn model(h: *mut Heli) -> Bones {
    (*h).me.model()
}

/// Null if it has none
unsafe fn shell(h: *mut Heli) -> Shell {
    (*h).me.shell()
}

/// Where it is
unsafe fn stands(h: *mut Heli) -> Matrix {
    (*h).me.object.place()
}

unsafe fn now(h: *mut Heli) -> Now {
    let (seconds, passed) = (*h).me.now();
    Now { time: crate::creatures::time(), seconds, passed }
}

unsafe fn health(h: *mut Heli) -> f32 {
    crate::creatures::health((*h).me.object)
}

unsafe fn set_health(h: *mut Heli, to: f32) {
    crate::creatures::set_health((*h).me.object, to);
}

/// Where it was and when, the oldest that is known or the last
unsafe fn before(h: *mut Heli, oldest: bool) -> (u32, Vec3) {
    let state = (*h).me.object.state();
    let count = (*state).moments_count as usize;
    let was = (*state).moments[if oldest { 0 } else { count.clamp(1, 4) - 1 }];
    (was.time, was.place)
}

/// The place of a point of a path
unsafe fn point_of(path: Path, id: u32) -> Option<Vec3> {
    let way = path.as_ref()?;
    way.index(id).map(|i| way.points()[i].position)
}

/// Which point comes after one. None: the path ends there
unsafe fn next_of(path: Path, id: u32) -> Option<u32> {
    let way = path.as_ref()?;
    let point = &way.points()[way.index(id)?];
    (point.link_count != 0).then(|| way.path().links[point.first_link as usize].to)
}

/// A sound that is there goes on from here.
fn move_sound(sound: &Option<Sound>, to: Vec3) {
    if let Some(sound) = sound.as_ref().filter(|sound| sound.plays()) {
        sound.move_to(&to);
    }
}

/// Reads its section of the config of the game.
unsafe fn read<T>(h: *mut Heli, what: impl FnOnce(&Section) -> T) -> T {
    (*h).me.with_section(what)
}

/// A bone in the world
unsafe fn bone_now(h: *mut Heli, bone: u16) -> Matrix {
    let of_model = *models::bone(model(h), bone);
    stands(h).mul_43(&of_model)
}

// ---- its way -----------------------------------------------------------------------------

/// `goByRoundPath`: once more turns it round.
pub(crate) unsafe fn fly_circle(h: *mut Heli, center: Vec3, radius: f32, is_clockwise: bool) {
    let (h, m) = (&mut *h, &mut (*h).movement);
    let is_clockwise = is_clockwise != (m.kind == kind::CIRCLE);
    if !m.can_circle(radius) {
        return;
    }
    let circle = flight::circle(center, radius, is_clockwise);
    if circle.is_empty() {
        return;
    }
    (m.center, m.radius, m.is_reversed) = (center, radius, !is_clockwise);
    let first = m.nearest(&circle);
    (m.vertex, m.target, m.kind) = (first as i32, circle[first], kind::CIRCLE);
    (h.circle, h.path, h.is_first) = (circle, null(), true);
}

/// `goPatrolByPatrolPath`
unsafe fn patrol(h: *mut Heli, path: Path, first: i32) {
    let Some(target) = point_of(path, first as u32) else {
        crate::configs::log(b"! a helicopter shall fly along a path or from a point that is not there");
        return;
    };
    let h = &mut *h;
    h.circle.clear();
    h.path = path;
    let m = &mut h.movement;
    (m.first, m.vertex, m.target, m.kind) = (first, first, target, kind::PATROL);
}

/// `GetSpeedInDestPoint`
pub(crate) unsafe fn speed_there(h: *mut Heli) -> f32 {
    if (*h).is_first && !(&(*h).circle).is_empty() {
        0.0
    } else {
        (*h).movement.speed_there
    }
}

/// `SHeliMovementState::Update`: what follows once it is at a point. The script that is told may send it somewhere else.
unsafe fn reach_point(h: *mut Heli) {
    let m = &raw mut (*h).movement;
    let is_on_path = matches!((*m).kind, kind::PATROL | kind::CIRCLE);
    if !is_on_path && (*m).kind != kind::TO_POINT || !(*m).is_there() {
        return;
    }
    let (distance, place) = ((*m).target.distance_to((*m).place), (*m).place);
    let vertex = if is_on_path { (*m).vertex } else { -1 };
    (*h).me.object.tell(Event::HelicopterAtPoint, (distance, New(place), f64::from(vertex)));
    if !is_on_path {
        (*m).kind = kind::NONE;
        return;
    }
    let count = (&(*h).circle).len();
    if count != 0 {
        (*h).is_first = false;
        let next = ((*m).vertex as usize + 1) % count;
        ((*m).vertex, (*m).target) = (next as i32, (&(*h).circle)[next]);
        return;
    }
    let path = (*h).path;
    if path.is_null() {
        // There was no circle that it could fly, or the script has taken it away.
        if (*m).kind == kind::CIRCLE {
            (*m).kind = kind::NONE;
        }
    } else if let Some(next) = next_of(path, (*m).vertex as u32) {
        (*m).vertex = next as i32;
        (*m).target = point_of(path, next).unwrap_or((*m).target);
    } else {
        (*m).kind = kind::NONE;
    }
}

/// `Fly`
unsafe fn fly(h: *mut Heli, passed: f32) {
    /// That of the first helicopter that flies
    static SHARP_TURN: OnceLock<f32> = OnceLock::new();
    let sharp_turn = *SHARP_TURN.get_or_init(|| read(h, |from| from.float(c"magic_angle")));
    let speed_there = speed_there(h);
    let place = {
        let h = &mut *h;
        h.movement.fly(&mut h.body, &mut h.left, passed, speed_there, sharp_turn)
    };
    if let Some(place) = place {
        (*h).me.object.set_place(place);
    }
}

// ---- its weapons -------------------------------------------------------------------------

/// `UseFireTrail`
pub(crate) unsafe fn use_trail(h: *mut Heli, on: bool) {
    (*h).enemy.has_trail = on;
    let spread = read(h, |from| from.float(if on { c"fire_dispersion_null" } else { c"fire_dispersion_base" }));
    (*h).trigger.set_spread(scalar::deg2rad(spread));
}

/// `MGunFireStart`
unsafe fn start_gun(h: *mut Heli, now: Now) {
    if !(*h).uses_gun {
        return;
    }
    if !(*h).trigger.works() && (*h).enemy.has_trail {
        let h = &mut *h;
        h.enemy.since = now.seconds;
        h.enemy.trail = guns::trail_length(h.muzzle_at, h.enemy.place, h.joints.limits[0].y, h.enemy.longest_trail);
    }
    (*h).trigger.work(true);
}

/// `MGunFireEnd`
unsafe fn stop_gun(h: *mut Heli) {
    (*h).trigger.work(false);
    (*h).enemy.since = -1.0;
}

/// `OnShot`
unsafe fn shoot(h: *mut Heli, now: Now) {
    /// That of the first helicopter that shoots
    static WIDTH: OnceLock<f32> = OnceLock::new();
    let random = crate::whole::everybody().random();
    let (from, mut dir) = ((*h).muzzle_at, (*h).gun_dir);
    if (*h).enemy.has_trail {
        let width = *WIDTH.get_or_init(|| read(h, |from| from.float(c"fire_trace_width")));
        let (e, speed) = (&(*h).enemy, (*h).movement.speed);
        match guns::bullet_of_trail(random, from, e.place, e.trail, width, now.seconds - e.since, speed) {
            Some(to) => dir = to,
            None => return stop_gun(h),
        }
    }
    let (owner, number) = ((*h).me.object.id(), random.rand_i_range(0, 30));
    (*h).trigger.shoot(&Shot { from, dir, owner, has_shells: true, number });
    (*h).trigger.play(Some(c"sndShoot"), &from);
}

/// `startRocket`: from one of the sides
unsafe fn launch(h: *mut Heli, side: usize) {
    if (*h).launcher.launcher.count == 0 || !(*h).uses_rockets {
        return;
    }
    let mut from = bone_now(h, (*h).rocket_bones[side - 1]).c;
    from.y += 1.0;
    let (place, speed) = guns::rocket(from, (*h).enemy.place, (*h).launcher.launcher.speed);
    let me = (*h).me.object;
    launcher::fire(&raw mut (*h).launcher, &place, speed, me.id());
    launcher::tell(&raw mut (*h).launcher, me);
    (*h).launcher.drop_last();
    (*h).last_side = side;
    (*h).trigger.play(Some(c"sndRocket"), &place.c);
}

/// `UpdateWeapons`
unsafe fn use_weapons(h: *mut Heli, now: Now) {
    let attacks = (*h).enemy.kind != hunt::NONE;
    let place = stands(h);
    if attacks {
        let muzzle = bone_now(h, (*h).muzzle_bone);
        let h = &mut *h;
        h.muzzle = muzzle;
        let aim = guns::aim(&h.joints, &place, &muzzle, h.enemy.place, h.gun, h.gun_tolerance);
        (h.muzzle_at, h.gun_dir, h.gun_target, h.is_ready) = (aim.from, aim.dir, aim.target, aim.is_ready);
    } else {
        (*h).gun_target = Vec2::ZERO;
    }
    guns::turn(&mut (*h).gun, (*h).gun_target, now.passed);

    if attacks && (*h).is_ready {
        let distance = place.c.distance_to_xz((*h).enemy.place);
        let is_in = |range: Vec2| distance > range.x && distance < range.y;
        let may_launch = is_in((*h).rocket_range) && now.time.wrapping_sub((*h).last_rocket) > (*h).rocket_pause;
        if is_in((*h).gun_range) {
            start_gun(h, now);
        }
        if may_launch {
            if (*h).both_sides {
                launch(h, 1);
                launch(h, 2);
            } else {
                launch(h, if (*h).last_side == 1 { 2 } else { 1 });
            }
            (*h).last_rocket = now.time;
        }
    } else {
        stop_gun(h);
    }

    (*h).trigger.glow();
    let works = (*h).trigger.works();
    let next = (*h).trigger.next();
    if (&mut (*h).burst).shoots(&mut *next, works, now.passed, now.seconds) {
        shoot(h, now);
        *next += (*h).trigger.pause();
    }
}

// ---- its life ----------------------------------------------------------------------------

/// `UpdateHeliParticles`: its smoke and its light
unsafe fn move_smoke(h: *mut Heli, now: Now) {
    (*h).smoke_place = bone_now(h, (*h).smoke_bone);
    if (*h).smoke.is_some() {
        let speed = stands(h).c.sub(before(h, false).1).mul(5.0);
        if let Some(smoke) = &(*h).smoke {
            smoke.move_to(&(*h).smoke_place, &speed);
        }
    }
    if (*h).light.as_ref().is_some_and(Light::shines) {
        let lamp = stands(h).mul(&*models::bone(model(h), (*h).light_bone));
        let Some(light) = &(*h).light else { return };
        light.turn(&lamp);
        light.move_to(&lamp.c);
        if let Some(colors) = (*h).light_colors {
            let Vec3 { x, y, z } = optics::glow(colors.at(now.seconds), (*h).light_brightness);
            light.set_color(&Color { r: x, g: y, b: z, a: 1.0 });
        }
    }
}

/// `UpdateCL`
unsafe fn frame(h: *mut Heli) {
    let now = now(h);
    let shell = shell(h);
    if !shell.is_null() && (*h).state == DEAD {
        (*h).me.follow_shell();
        models::calculate(model(h), false);
        move_smoke(h, now);
        let place = stands(h).c;
        move_sound(&(*h).broken_engine, place);
        return;
    }
    if !shell.is_null() {
        hands::lead(shell, &stands(h));
    }
    reach_point(h);
    fly(h, now.passed);
    let place = stands(h).c;
    move_sound(&(*h).engine, place);

    if (*h).enemy.kind == hunt::OBJECT {
        match (*h).me.find((*h).enemy.id) {
            Some(enemy) => (*h).enemy.place = enemy.bounds_now().p,
            None => (*h).enemy.kind = hunt::NONE,
        }
    }
    use_weapons(h, now);
    move_smoke(h, now);
    models::calculate(model(h), false);
}

/// `ExplodeHelicopter`
pub(crate) unsafe fn explode(h: *mut Heli) {
    ((*h).ready_to_explode, (*h).has_exploded) = (false, true);
    if let Some(smoke) = (*h).smoke.take() {
        smoke.fade();
    }
    let me = (*h).me;
    pieces::destroy(me.pieces(), me.solid, me.object.id(), c"physic_destroyable_object");
    (*me.explosion()).blast.by = me.object.id();
    me.blast();
    if let Some(sound) = &(*h).broken_engine {
        sound.stop();
    }
    (*h).trigger.play(Some(c"sndExplode"), &stands(h).c);
}

/// `DieHelicopter`: it falls.
pub(crate) unsafe fn die(h: *mut Heli) {
    if (*h).state == DEAD {
        return;
    }
    (*h).me.die();
    if let Some(sound) = &(*h).engine {
        sound.stop();
    }
    let place = stands(h).c;
    let sound = read(h, |from| Sound::new(from.ask_text(c"broken_snd", true).unwrap_or_default()));
    sound.play_at(&place, LOOPED);
    (*h).broken_engine = Some(sound);
    for i in 0..(&(*h).lost_bones).len() {
        models::show(model(h), (&(*h).lost_bones)[i], false, true);
    }
    let shell = shell(h);
    if !shell.is_null() {
        life::free_shell(h);
        let (time, from) = before(h, true);
        let since = now(h).time.wrapping_sub(time);
        let mut way = stands(h).c.sub(from);
        if since != 0 {
            way = way.div(since as f32 / 1000.0);
        }
        hands::set_speed(shell, &way.mul((*h).fall_part));
        hands::set_spin(shell, &(*h).fall_turn);
        hands::wake(shell, true);
    }
    models::calculate_anew(model(h));
    (*h).state = DEAD;
    (*h).me.work(false);
    (*h).is_dead = true;
}

// ---- what happens to it, and for C++ -----------------------------------------------------

impl Heli {
    /// `LaunchSpeed`
    pub(crate) fn rocket_speed(&self) -> f32 {
        self.launcher.launcher.speed
    }

    unsafe fn make(me: Me) -> Heli {
        let joints = Joints { at: [Vec3::ZERO; 2], to: [Matrix::IDENTITY; 2], angles: Vec2::ZERO, limits: [Vec2::ZERO; 2] };
        Heli {
            me,
            skeleton: Skeleton::default(),
            pieces: Pieces::default(),
            blast: Charge::new(true),
            trigger: Trigger::new(me, false),
            immunities: [1.0; crate::hit::kind::COUNT],
            rocket: CString::default(),
            launcher: LauncherKept::default(),
            path_name: Vec::new(),
            movement: Movement { vertex: -1, ..Default::default() },
            body: Body::default(),
            enemy: Enemy { kind: hunt::NONE, place: Vec3::ZERO, trail: 0.0, longest_trail: 0.0, since: -1.0, id: u16::MAX, has_trail: false },
            state: ALIVE,
            rocket_range: Vec2::new(20.0, 200.0),
            gun_range: Vec2::ZERO,
            rocket_pause: 0,
            gun_tolerance: 0.0,
            gun: Vec2::ZERO,
            muzzle_at: Vec3::ZERO,
            muzzle: Matrix::IDENTITY,
            gun_bones: [0; 2],
            uses_rockets: true,
            uses_gun: true,
            both_sides: true,
            is_smoking: false,
            has_light: false,
            has_exploded: false,
            is_dead: false,
            ready_to_explode: false,
            path: null(),
            circle: Vec::new(),
            is_first: false,
            left: 0.0,
            muzzle_bone: 0,
            rocket_bones: [0; 2],
            smoke_bone: 0,
            light_bone: 0,
            light_brightness: 0.0,
            light_range: 0.0,
            light_color: Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
            light_colors: None,
            light: None,
            smoke_name: CString::default(),
            smoke: None,
            engine: None,
            broken_engine: None,
            joints,
            gun_target: Vec2::ZERO,
            gun_dir: Vec3::ZERO,
            is_ready: false,
            burst: Burst { fires_for: -1.0, waits_for: -1.0, since: -1.0, fires: false },
            last_rocket: crate::creatures::time(),
            last_side: 0,
            weak_spots: Vec::new(),
            lost_bones: Vec::new(),
            fall_turn: Vec3::ZERO,
            fall_part: 0.0,
            smoke_place: Matrix::IDENTITY,
        }
    }
}

/// `Load`
unsafe fn load(h: *mut Heli) {
    read(h, |from| {
        let h = &mut *h;
        let slope = |full: f32, still: f32, speed: f32| Vec2::new((full - still) / speed, still);
        let m = &mut h.movement;
        m.speeds_up = from.float(c"path_linear_acc_fw");
        m.slows_down = from.float(c"path_linear_acc_bk");
        m.range = from.float(c"on_point_range_dist");
        m.max_speed = from.float(c"velocity");
        m.safe_height = from.float(c"safe_altitude");
        let turns = from.float(c"path_angular_sp_heading");
        m.pitch_speed = slope(from.float(c"path_angular_sp_pitch"), from.float(c"path_angular_sp_pitch_0"), m.max_speed);
        m.heading_speed = slope(turns, from.float(c"path_angular_sp_heading_0"), m.max_speed);
        m.other_heading_speed = if from.float_if(c"flag_by_new_acc").unwrap_or(0.0) == 0.0 { 0.0 } else { turns };

        h.body.bank_speed = from.float(c"model_angular_sp_bank");
        h.body.nod_speed = from.float(c"model_angular_sp_pitch");
        h.body.nods = from.float(c"model_pitch_koef");
        h.body.banks = from.float(c"model_bank_koef");

        h.enemy.longest_trail = from.float(c"fire_trail_length");
        h.enemy.has_trail = yes(from, c"use_fire_trail");
        h.uses_rockets = yes(from, c"use_rocket");
        h.uses_gun = yes(from, c"use_mgun");
        h.rocket_range = Vec2::new(from.float(c"min_rocket_attack_dist"), from.float(c"max_rocket_attack_dist"));
        h.gun_range = Vec2::new(from.float(c"min_mgun_attack_dist"), from.float(c"max_mgun_attack_dist"));
        h.rocket_pause = num::atoi(from.text(c"time_between_rocket_attack")) as u32;
        h.both_sides = yes(from, c"syncronize_rocket");
        h.gun_tolerance = from.float(c"barrel_dir_tolerance");
        h.burst.fires_for = from.float_if(c"fire_time").unwrap_or(-1.0);
        h.burst.waits_for = from.float_if(c"no_fire_time").unwrap_or(-1.0);

        h.fall_turn = vec3(from, c"death_angular_vel");
        h.fall_part = from.float(c"death_lin_vel_koeff");
        h.light_range = from.float(c"light_range");
        h.light_brightness = from.float(c"light_brightness");
        let color = vec3(from, c"light_color").mul(h.light_brightness);
        h.light_color = Color { r: color.x, g: color.y, b: color.z, a: 1.0 };
        h.light_colors = Colors::find(from.ask_text(c"light_color_animmator", true).unwrap_or_default());
        h.smoke_name = from.ask_text(c"smoke_particle", true).unwrap_or_default().to_owned();
    });
}

/// `reinit`
unsafe fn reset(h: *mut Heli) {
    let place = stands(h);
    let (heading, pitch, bank) = place.hpb();
    let h = &mut *h;
    (h.circle, h.path) = (Vec::new(), null());
    let m = &mut h.movement;
    (m.kind, m.first, m.vertex) = (kind::NONE, 0, -1);
    (m.speed, m.acceleration, m.speed_there) = (0.0, 0.0, 0.0);
    (m.center, m.radius, m.is_reversed) = (Vec3::ZERO, 0.0, false);
    (m.target, m.place, m.heading, m.pitch) = (place.c, place.c, heading, pitch);
    let b = &mut h.body;
    (b.kind, b.looks, b.looks_at, b.turned) = (0, false, Vec3::ZERO, Vec3::new(heading, pitch, bank));
    let e = &mut h.enemy;
    (e.kind, e.place, e.id, e.since) = (hunt::NONE, Vec3::ZERO, u16::MAX, -1.0);
}

/// `net_Spawn`, before anything that a saved game knows of it is read
unsafe fn begin(h: *mut Heli) {
    set_health(h, 100.0);
    let h = &mut *h;
    h.state = ALIVE;
    (h.is_smoking, h.has_light, h.has_exploded, h.ready_to_explode, h.is_dead) = (false, false, false, false, false);
}

/// `net_Spawn`: finds its bones, which the config names that comes with the model.
unsafe fn find_bones(h: *mut Heli) {
    let ini = models::settings(model(h));
    let config = (*h).me.config_at(ini);
    let from = Section::new(&config, c"helicopter_definition");
    let text = |key: &CStr| from.ask_text(key, true).unwrap_or_default().as_ptr();
    let model = model(h);
    let bone = |key: &CStr| models::find(model, text(key));
    (*h).gun_bones = [bone(c"wpn_rotate_x_bone"), bone(c"wpn_rotate_y_bone")];
    (*h).muzzle_bone = bone(c"wpn_fire_bone");
    (*h).rocket_bones = [bone(c"left_rocket_bone"), bone(c"right_rocket_bone")];
    (*h).smoke_bone = bone(c"smoke_bone");
    (*h).light_bone = bone(c"light_bone");

    let lost = names(from.other(c"on_death_mode").ask_text(c"scale_bone", true)).map(|name| models::find(model, name.as_ptr())).collect();
    (*h).lost_bones = lost;

    let section = from.ask_text(c"hit_section", true).unwrap_or_default();
    let weak_spots = lines(ini, section).iter();
    let weak_spots = weak_spots.map(|line| (models::find(model, line.first.c_text()) as i16, num::atof(line.second.text()) as f32)).collect();
    (*h).weak_spots = weak_spots;

    let [up, round] = (*h).gun_bones.map(|bone| {
        let mut limits = [Vec2::ZERO; 3];
        models::limits(model, bone, &mut limits);
        (models::all_binds(model)[usize::from(bone)], limits)
    });
    (*h).joints = Joints {
        at: [up.0.c, round.0.c],
        to: [up.0.invert(), round.0.invert()],
        angles: Vec2::new(up.0.k.p(), round.0.k.h()),
        limits: [up.1[0], round.1[1]],
    };
    (*h).left = 0.0;
}

/// `net_Spawn`, once it is there: its sound, which nobody hears yet, and its light
unsafe fn be_heard(h: *mut Heli, engine_sound: &CStr) {
    let place = stands(h).c;
    let h = &mut *h;
    let engine = Sound::new(engine_sound);
    engine.play_at(&place, LOOPED);
    let light = Light::new();
    light.set_shadow(false);
    light.set_kind(light_kind::POINT);
    light.set_range(h.light_range);
    light.set_color(&h.light_color);
    h.light = Some(light);
    engine.set_volume(0.0);
    h.engine = Some(engine);
}

/// `net_Destroy`
unsafe fn leave(h: *mut Heli) {
    let h = &mut *h;
    (h.engine, h.broken_engine) = (None, None);
    (h.smoke, h.light) = (None, None);
}

/// `load`, once the game has read what it reads itself: goes on with its path.
unsafe fn go_on_with(h: *mut Heli, path: Path) {
    let m = &(*h).movement;
    let (center, radius, is_reversed) = (m.center, m.radius, m.is_reversed);
    match m.kind {
        kind::PATROL => (*h).path = path,
        kind::CIRCLE => fly_circle(h, center, radius, !is_reversed),
        _ => {}
    }
    use_trail(h, (*h).enemy.has_trail);
}

/// `shedule_Update`
unsafe fn ready_weapons(h: *mut Heli) {
    const ROCKETS: u32 = 4;
    if (*h).state != DEAD {
        for _ in (*h).launcher.launcher.count..ROCKETS {
            launcher::spawn((*h).me.object, &(*h).rocket);
        }
    }
    if (*h).ready_to_explode {
        explode(h);
    }
}

/// `SetDestPosition`
pub(crate) unsafe fn fly_to(h: *mut Heli, target: Vec3) {
    (&mut (*h).circle).clear();
    ((*h).movement.target, (*h).movement.kind) = (target, kind::TO_POINT);
}

/// `goPatrolByPatrolPath`
pub(crate) unsafe fn fly_along(h: *mut Heli, path: &[u8], first: i32) {
    (*h).path_name = path.to_vec();
    patrol(h, find_mended(path, true), first);
}

/// `LookAtPoint`
pub(crate) unsafe fn look_at(h: *mut Heli, at: Vec3, on: bool) {
    let b = &mut (*h).body;
    (b.kind, b.looks_at, b.looks) = (on.into(), at, on);
}

/// `SetEnemy`
pub(crate) unsafe fn hunt(h: *mut Heli, id: u16) {
    ((*h).enemy.kind, (*h).enemy.id) = (hunt::OBJECT, id);
}
pub(crate) unsafe fn shoot_at(h: *mut Heli, place: Vec3) {
    ((*h).enemy.kind, (*h).enemy.place) = (hunt::POINT, place);
}
pub(crate) unsafe fn hunt_nobody(h: *mut Heli) {
    (*h).enemy.kind = hunt::NONE;
}

/// `Hit`. False if it does not count
unsafe fn is_hit(h: *mut Heli, damage: f32, bone: i16, kind: u32, is_own: bool) -> bool {
    let health = health(h);
    if health < 0.005 || (*h).state == DEAD || is_own {
        return false;
    }
    let weak_spot = (&(*h).weak_spots).iter().find(|spot| spot.0 == bone).map(|spot| spot.1);
    let health = match weak_spot.filter(|_| kind == crate::hit::kind::FIRE_WOUND) {
        Some(0.0) => health,
        Some(weakness) => health - damage * weakness * 1000.0,
        None => health - damage * (&(*h).immunities)[kind as usize],
    };
    set_health(h, health);
    true
}

/// `StartFlame`
pub(crate) unsafe fn burn(h: *mut Heli) {
    let h = &mut *h;
    if h.smoke.is_none() {
        let smoke = Particles::new(&h.smoke_name, false);
        smoke.move_to(&h.smoke_place, &Vec3::ZERO);
        smoke.play();
        (h.smoke, h.is_smoking) = (Some(smoke), true);
    }
}

/// `TurnLighting`
pub(crate) unsafe fn shine(h: *mut Heli, on: bool) {
    if let Some(light) = &(*h).light {
        light.shine(on);
    }
    (*h).has_light = on;
}

/// `TurnEngineSound`
pub(crate) unsafe fn hum(h: *mut Heli, on: bool) {
    if let Some(engine) = &(*h).engine {
        engine.set_volume(if on { 1.0 } else { 0.0 });
    }
}

impl Heli {
    pub(crate) fn has_exploded(&self) -> bool {
        self.has_exploded
    }
}

/// `GetRealAltitude`: over what is below
pub(crate) unsafe fn altitude(h: *mut Heli) -> f32 {
    const FAR: f32 = 1000.0;
    area::pick(stands(h).c, Vec3::new(0.0, -1.0, 0.0), FAR, area::target::STATIC, &[]).map_or(FAR, |found| found.range)
}

/// `isVisible`: nothing of the level is between them.
pub(crate) unsafe fn sees(h: *mut Heli, whom: Object) -> bool {
    let from = stands(h).c;
    let (dir, range) = ride::sight(from, whom.bounds_now().p);
    area::test(from, dir, range, area::target::STATIC, None, null_mut()) == 0
}


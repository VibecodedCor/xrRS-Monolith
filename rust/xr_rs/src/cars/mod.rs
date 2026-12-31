//! The cars of the game, `CCar`: engine, gears, wheels, steering, brakes, fuel, doors, lights, exhausts, the sound of the engine, the
//! keys that drive it, and what happens when parts of it break.
//!
//! A [`Car`] is a whole object, see [`crate::whole`]: what happens to it is in [`life`]. C++ reads its first fields, `XrRsCar` in
//! `src/xrGame/xr_rs_vehicles.h`. How it computes is in [`rules`] and [`doors`]. What keys do is in [`keys`], and through what somebody
//! looks in [`sight`]. The gun on a car is [`crate::vehicles::car_gun`], and a car that flies [`crate::vehicles::drones`].
//!
//! What a car asks the game may come back here. So nothing keeps a reference to a car while it asks.

#![allow(clippy::missing_safety_doc)] // All of it works on cars and joints of C++.

pub mod doors;
pub mod keys;
pub mod life;
pub mod rules;
pub mod scripts;
pub mod sight;

use crate::solids::skeleton::Skeleton;
use crate::solids::pieces::Pieces;
use crate::items::bag::BagKept;
use crate::items::explosive::Charge;
use crate::vehicles::seats::Place;
use crate::scripts::ordered::Ordered;
use crate::npc_memory::watcher::Watcher;
use crate::game_sound::{item, item_count};
use crate::graphics::hands::{self as models, Bones, Tie};
use crate::handles::{kind, Light, Particles, Sound, LOOPED, ONCE};
use crate::materials::is_true;
use crate::math::color::Color;
use crate::math::scalar::i_floor;
use crate::math::{Matrix, Vec2, Vec3, EPS, PI};
use crate::num;
use crate::physics::hands::{self, Grip, Joint, Part as Body, Shell};
use crate::hit::Sizes;
use crate::object::Object;
use crate::physics::objects::Updated;
use crate::solids::receiver::Receiver;
use crate::vehicles::car_gun::Gun;
use crate::vehicles::drones::Drone;
use crate::vehicles::ride::Turret;
use crate::vehicles::world::{Camera, View};
use crate::weather_config::Section;
use crate::whole::Me;
use core::ffi::CStr;
use core::mem::{offset_of, take};
use core::ptr::null_mut;
use doors::Follows;
use rules::*;
use sight::Sight;
use std::ffi::CString;

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;
/// Axes of the joint of a wheel. The joint of a door has only the first.
const STEERS: i32 = 0;
const DRIVES: i32 = 1;

/// Which way wheels turn on their joints: `pos_fvd` and `pos_right`
const SIDE: f32 = -1.0;

const CAR: &CStr = c"car_definition";

// ---- what the game does for a car --------------------------------------------------------

/// Which of its sounds
#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Engine,
    Gear,
    Stop,
    Start,
}

/// Which of its particles
#[derive(Clone, Copy)]
enum Effect {
    Exhaust,
    Car1,
    Car2,
    Wheel1,
    Wheel2,
}

#[derive(Clone, Copy)]
struct Now {
    /// Milliseconds
    time: u32,
    seconds: f32,
    health: f32,
}

const _: () = assert!(offset_of!(Car, nearest) == 44 && offset_of!(Car, pose) == 48 && offset_of!(Car, has_exploded) == 53);

/// Asks its physics for something that is written to a place.
macro_rules! ask {
    ($what:ident $(, $arg:expr)*) => {{
        let mut answer = Default::default();
        hands::$what($($arg,)* &mut answer);
        answer
    }};
}

unsafe fn model(c: *mut Car) -> Bones {
    (*c).me.model()
}

/// Null if it has none
unsafe fn shell(c: *mut Car) -> Shell {
    (*c).me.shell()
}

/// Where the car is
unsafe fn stands(c: *mut Car) -> Matrix {
    (*c).me.object.place()
}


/// Of the config that its model brings
unsafe fn has(c: *mut Car, section: &CStr) -> bool {
    let ini = models::settings(model(c));
    (*c).me.has_section(ini, section)
}

/// `ChangeCondition`: takes so much health away, or gives it.
unsafe fn hurt(c: *mut Car, change: f32) {
    let me = (*c).me;
    let life = me.object.as_living();
    life.loses(-change);
    show_damage(c);
    if me.object.is_local() && now(c).health <= 0.0 && !life.is_known_dead() {
        life.is_killed(life::initiator(c), false);
    }
}

/// What a bone became in the physics. Null: nothing
unsafe fn part_of(c: *mut Car, bone: u16) -> Body {
    hands::built_part(shell(c), bone)
}

unsafe fn joint_of(c: *mut Car, bone: u16) -> Joint {
    hands::joint_of_bone(shell(c), bone)
}

unsafe fn wake(c: *mut Car) {
    hands::wake(shell(c), true);
}

// ---- its state ---------------------------------------------------------------------------

/// `CDamagableItem`: something that gets worse in steps
#[derive(Clone, Copy, Default)]
struct Wear {
    max: f32,
    levels: u16,
    /// The step it has taken
    level: u16,
    /// Of a part. The car has its own.
    health: f32,
}

impl Wear {
    fn new(max: f32, levels: u16) -> Wear {
        Wear { max, levels, level: 0, health: max }
    }

    fn level_at(&self, health: f32) -> u16 {
        damage_level(health, self.max, self.levels.into()) as u16
    }
}

struct Wheel {
    bone: u16,
    is_ready: bool,
    radius: f32,
    joint: Joint,
    grip: Grip,
    wear: Wear,
}

/// The wheels that the engine turns, that steer, and that have brakes, by their place in the list of all
struct Driver {
    wheel: usize,
    /// As many times as large as the usual wheel
    size: f32,
}

struct Steerer {
    wheel: usize,
    limits: Vec2,
    /// `limited`: it needs no more limits.
    is_limited: bool,
}

struct Brake {
    wheel: usize,
    torque: f32,
    hand_torque: f32,
}

struct Door {
    bone: u16,
    /// None if it is only painted on, or has fallen off
    joint: Joint,
    state: doors::State,
    is_watched: bool,
    open_since: u32,
    swing: doors::Swing,
    /// Away from the axis, in the door
    dir: Vec3,
    /// The closed door in the car
    closed: Matrix,
    wear: Wear,
}

struct Exhaust {
    bone: u16,
    body: Body,
    place: Matrix,
    /// Once the physics is there
    particles: Option<Particles>,
}

struct Lamp {
    light: Light,
    bone: u16,
    shines: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Hum {
    Off,
    /// The engine dies down
    Stops,
    Starts,
    Drives,
}

/// `SCarSound`
struct Noise {
    hum: Hum,
    since: u32,
    /// So long after the start the engine is heard.
    delay: u32,
    at: Vec3,
}

/// `CDelayedActionFuse`: the car burns until it explodes.
#[derive(Default)]
struct Fire {
    is_lit: bool,
    is_ready: bool,
    /// Only the time counts.
    is_plain: bool,
    /// Seconds
    time: f32,
    speed: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Turned {
    Right,
    No,
    Left,
}

/// `XrRsCar`: a car. Everything after `has_exploded` is for Rust alone.
#[repr(C)]
pub struct Car {
    fuel: f32,
    tank: f32,
    consumption: f32,
    rpm: f32,
    power: f32,
    /// Of the gear that is in
    ratio: f32,
    max_rpm: f32,
    /// `m_target_speed`: what a script wants, in m/s
    target: f32,
    throttle: f32,
    /// How far the steering wheel is turned
    steering: f32,
    gear: u32,
    /// `m_viewport_near`: what is nearer to its cameras is not seen. Below 0: as usual
    nearest: f32,
    /// `m_driver_anim_type`
    pub(crate) pose: u16,
    is_on: bool,
    /// `m_speed_governed`
    keeps_speed: bool,
    /// `m_remote_control`: whoever drives it is not in it.
    pub(crate) goes_by_itself: bool,
    has_exploded: bool,

    me: Me,
    /// What breaks off it, and what is left of it once it is destroyed
    skeleton: Skeleton,
    pieces: Pieces,
    /// `m_camera_position`, on the car
    seat: Vec3,

    // Who sits in it, and what they see
    rider: Option<Object>,
    /// The rider is a player.
    has_player: bool,
    /// `m_sits_transforms`: where the first one sat, on the car. All others sit there too.
    sits: Option<Matrix>,
    cameras: [Camera; 3],
    /// Which of them
    watches: u32,
    sight: Sight,
    turret: Turret,
    /// The gun, and through what it sees. Both stay where they are.
    gun: Option<Box<Gun>>,
    view: Box<View>,
    /// What it remembers to have seen. Null: nothing, it does not look
    memory: *mut Watcher,
    /// How it explodes. The game has it.
    pub(crate) blast: Charge,
    /// What scripts have told it. The game has it.
    orders: *const Ordered,
    pub(crate) place: Place,
    bag: Box<BagKept>,
    drone: Option<Drone>,
    /// Functions of the scripts
    before_hit: Option<CString>,
    before_use: Option<CString>,

    immunities: Sizes,
    receiver: Receiver,
    /// `m_bone_steer`
    steering_bone: u16,
    steps: Updated,

    /// The keys that are down
    forward: bool,
    back: bool,
    right: bool,
    left: bool,
    space: bool,

    /// `e_state_drive`
    drives: bool,
    turned: Turned,
    clutch: bool,
    starts: bool,
    started: u32,
    changes_gear: bool,
    brakes: bool,
    brakes_since: f32,
    /// No wheel needs a limit.
    is_limited: bool,

    // What the config says of the engine. The C++ kept most of it from one life of a car to the next.
    setup: Setup,
    gears: Vec<Vec3>,
    changes_itself: bool,
    rpm_up: f32,
    rpm_down: f32,
    power_up: f32,
    power_down: f32,
    neutral_part: f32,
    brakes_after: f32,
    friction: f32,
    steering_speed: f32,
    steering_torque: f32,
    door_torque: f32,
    usual_radius: f32,
    /// Of the car's body, in the car
    root: Matrix,

    wheels: Vec<Wheel>,
    drivers: Vec<Driver>,
    steerers: Vec<Steerer>,
    brakers: Vec<Brake>,
    doors: Vec<Door>,
    watched: Vec<usize>,
    lamps: Vec<Lamp>,
    exhausts: Vec<Exhaust>,
    smokes: [Vec<u16>; 2],
    /// Names of particles
    effects: [Option<CString>; 5],
    sounds: [Option<Sound>; 4],

    sound: Noise,
    /// `async_calls`: what is done in the next frame, because sounds and particles cannot be touched in a step of physics
    gear_sounds: bool,
    engine_sounds_off: bool,
    exhausts_off: bool,

    wear: Wear,
    fire: Fire,
}

unsafe fn now(c: *mut Car) -> Now {
    let me = (*c).me;
    Now { time: crate::creatures::time(), seconds: me.now().0, health: crate::creatures::health(me.object) }
}

// ---- its config --------------------------------------------------------------------------

pub(crate) fn yes(from: &Section, key: &CStr) -> bool {
    is_true(from.text(key))
}

pub(crate) fn vec3(from: &Section, key: &CStr) -> Vec3 {
    let mut v = [0.0; 3];
    num::scan_floats(from.text(key), &mut v);
    Vec3::new(v[0], v[1], v[2])
}

/// Every name in a list that may be missing, ended with 0 for the game
pub(crate) fn names(list: Option<&CStr>) -> impl Iterator<Item = std::ffi::CString> + '_ {
    let list = list.map_or(&b""[..], CStr::to_bytes);
    (0..item_count(list)).map(|i| std::ffi::CString::new(item(list, i, 64)).unwrap_or_default())
}

/// `SWheel::Load`
unsafe fn read_grip(c: *mut Car, from: &Section, name: &CStr) -> Grip {
    let usual = Grip { spring: 1.0, damping: 1.0, friction: 1.0 };
    let (own, all) = (from.other(name), from.other(c"wheels_params"));
    if has(c, &name) {
        let read = |key, usual| own.float_if(key).unwrap_or(usual);
        Grip {
            damping: read(c"damping_factor", usual.damping),
            spring: read(c"spring_factor", usual.spring),
            friction: read(c"friction_factor", usual.friction),
        }
    } else if has(c, c"wheels_params") {
        Grip { damping: all.float(c"damping_factor"), spring: all.float(c"spring_factor"), friction: all.float(c"friction_factor") }
    } else {
        usual
    }
}

/// `fill_wheel_vector`: the bones of the wheels in a list, which join the list of all wheels
unsafe fn read_wheels(c: *mut Car, from: &Section, key: &CStr) -> Vec<(u16, std::ffi::CString)> {
    let mut bones = Vec::new();
    for name in names(from.ask_text(key, false)) {
        let bone = models::find(model(c), name.as_ptr());
        if !(&(*c).wheels).iter().any(|w| w.bone == bone) {
            let grip = read_grip(c, from, &name);
            (&mut (*c).wheels).push(Wheel { bone, is_ready: false, radius: 0.0, joint: null_mut(), grip, wear: Wear::default() });
        }
        bones.push((bone, name));
    }
    bones
}

/// `SWheelBreak::Load`
unsafe fn read_brake(c: *mut Car, from: &Section, wheel: usize, name: &CStr) -> Brake {
    let torque = from.float(c"break_torque");
    let hand_torque = from.float_if(c"hand_break_torque").unwrap_or(torque);
    let (mut brake, own) = (Brake { wheel, torque, hand_torque }, from.other(name));
    if has(c, &name) {
        brake.torque = own.float_if(c"break_torque").unwrap_or(torque);
        brake.hand_torque = own.float_if(c"hand_break_torque").unwrap_or(hand_torque);
    }
    brake
}

/// `ParseDefinitions`: before the physics is made
unsafe fn load(c: *mut Car, from: &Section) {
    (*c).seat = vec3(from, c"camera_pos");
    let drivers = read_wheels(c, from, c"driving_wheels");
    let steerers = read_wheels(c, from, c"steering_wheels");
    let brakers = read_wheels(c, from, c"breaking_wheels");
    (&mut (*c).wheels).sort_by_key(|w| w.bone);
    let bones: Vec<u16> = (&(*c).wheels).iter().map(|w| w.bone).collect();
    let place = |bone: u16| bones.iter().position(|&b| b == bone).unwrap_or(0);
    (*c).drivers = drivers.iter().map(|w| Driver { wheel: place(w.0), size: 1.0 }).collect();
    (*c).steerers = steerers.iter().map(|w| Steerer { wheel: place(w.0), limits: Vec2::default(), is_limited: false }).collect();
    (*c).brakers = brakers.iter().map(|w| read_brake(c, from, place(w.0), &w.1)).collect();
    for name in names(from.ask_text(c"exhausts", false)) {
        let bone = models::find(model(c), name.as_ptr());
        (&mut (*c).exhausts).push(Exhaust { bone, body: null_mut(), place: Matrix::IDENTITY, particles: None });
    }
    for name in names(from.ask_text(c"doors", false)) {
        let bone = models::find(model(c), name.as_ptr());
        if !(&(*c).doors).iter().any(|d| d.bone == bone) {
            (&mut (*c).doors).push(Door::new(bone));
        }
    }
    (&mut (*c).doors).sort_by_key(|d| d.bone);
    load_engine(c, from);
    load_sounds(c, &from.other(c"car_sound"));

    (*c).tank = from.float(c"fuel_tank");
    (*c).fuel = (*c).tank;
    if from.ask_text(c"exhaust_particles", false).is_some() {
        (&mut (*c).effects)[Effect::Exhaust as usize] = from.ask_name(c"exhaust_particles", false).map(CStr::to_owned);
    }
    if has(c, c"lights") {
        for name in names(from.other(c"lights").ask_text(c"headlights", true)) {
            load_lamp(c, &from.other(&name));
        }
    }
    if has(c, c"doors") {
        (*c).door_torque = num::atoi(from.other(c"doors").text(c"open_torque_factor")) as u16 as f32;
    }
    if has(c, c"damage_particles") {
        load_smoke(c, &from.other(c"damage_particles"));
    }
}

unsafe fn load_engine(c: *mut Car, from: &Section) {
    let mut setup = Setup {
        max_power: from.float(c"engine_power"),
        max_rpm: from.float(c"max_engine_rpm"),
        min_rpm: from.float(c"idling_engine_rpm"),
        power_rpm: from.float(c"max_power_rpm"),
        torque_rpm: from.float(c"max_torque_rpm"),
        consumption: from.float(c"fuel_consumption"),
        curve: Vec3::ZERO,
    };
    setup.decide();
    (*c).setup = setup;
    (*c).max_rpm = setup.max_rpm;
    (*c).consumption = setup.consumption;

    let read = |key, usual| from.float_if(key).unwrap_or(usual);
    (*c).power_up = read(c"power_increment_factor", (*c).power_up);
    (*c).rpm_up = read(c"rpm_increment_factor", (*c).rpm_up);
    (*c).power_down = read(c"power_decrement_factor", (*c).power_up);
    (*c).rpm_down = read(c"rpm_decrement_factor", (*c).rpm_up);
    (*c).neutral_part = read(c"power_neutral_factor", (*c).neutral_part);
    assert!((*c).neutral_part > 0.1 && (*c).neutral_part < 1.0, "power_neutral_factor must be 0 - 1 !!");
    (*c).changes_itself = yes(from, c"auto_transmission");
    (*c).friction = from.float(c"axle_friction");
    (*c).steering_speed = from.float(c"steering_speed");
    (*c).brakes_after = read(c"break_time", (*c).brakes_after);

    let main_ratio = from.float(c"main_gear_ratio");
    let gears = from.other(c"transmission_gear_ratio");
    let list = &mut (*c).gears;
    list.push(gear(vec3(&gears, c"R"), main_ratio, true));
    for i in 1.. {
        let name = std::ffi::CString::new(format!("N{i}")).unwrap_or_default();
        if gears.ask_text(&name, false).is_none() {
            break;
        }
        list.push(gear(vec3(&gears, &name), main_ratio, false));
    }
}

/// `SCarSound::Init`
unsafe fn load_sounds(c: *mut Car, from: &Section) {
    (*c).sound.hum = Hum::Off;
    if from.ask_text(c"snd_volume", false).is_none() {
        return;
    }
    let sounds = &mut (*c).sounds;
    let mut load = |tone: Tone, name: &CStr| sounds[tone as usize] = Some(Sound::new(name));
    load(Tone::Engine, from.ask_text(c"snd_name", true).unwrap_or_default());
    let start = Sound::new(from.ask_text(c"engine_start", false).unwrap_or(c"car\\test_car_start"));
    load(Tone::Stop, from.ask_text(c"engine_stop", false).unwrap_or(c"car\\test_car_stop"));
    if let Some(name) = from.ask_name(c"transmission_switch", false) {
        load(Tone::Gear, name);
    }
    let part = from.float_if(c"engine_sound_start_dellay").unwrap_or(0.25);
    let length = if start.exists() { i_floor(start.length() * 1000.0) as f32 } else { 1.0 };
    (*c).sound.delay = i_floor(length * part) as u32;
    (&mut (*c).sounds)[Tone::Start as usize] = Some(start);
    if from.ask_text(c"relative_pos", false).is_some() {
        (*c).sound.at = vec3(from, c"relative_pos");
    }
}

/// `SCarLight::ParseDefinitions`
unsafe fn load_lamp(c: *mut Car, from: &Section) {
    let mut color = [0.0; 4];
    num::scan_floats(from.text(c"color"), &mut color);
    let [r, g, b, a] = color;
    let color = Color::new(r, g, b, a);
    let bone = models::find(model(c), from.ask_text(c"bone", true).unwrap_or_default().as_ptr());
    let light = Light::new();
    light.set_kind(kind::SPOT);
    light.set_shadow(true);
    light.set_range(from.float(c"range"));
    light.set_color(&color);
    light.set_cone(from.float(c"cone_angle") * PI / 180.0);
    light.set_texture(from.ask_text(c"spot_texture", true).unwrap_or_default());
    light.shine(false);
    (&mut (*c).lamps).push(Lamp { light, bone, shines: false });
    models::show(model(c), bone, false, true);
}

/// `CCarDamageParticles::Init`
unsafe fn load_smoke(c: *mut Car, from: &Section) {
    for (effect, key) in [
        (Effect::Car1, c"car_damage_particles1"),
        (Effect::Car2, c"car_damage_particles2"),
        (Effect::Wheel1, c"wheels_damage_particles1"),
        (Effect::Wheel2, c"wheels_damage_particles2"),
    ] {
        (&mut (*c).effects)[effect as usize] = from.ask_name(key, true).map(CStr::to_owned);
    }
    for (i, key) in [c"particle_bones1", c"particle_bones2"].into_iter().enumerate() {
        for name in names(from.ask_text(key, true)) {
            let bone = models::find(model(c), name.as_ptr());
            assert!(bone != NO_BONE, "wrong bone {name:?}");
            let bones = &mut (&mut (*c).smokes)[i];
            assert!(!bones.contains(&bone), "double bone {name:?}");
            bones.push(bone);
        }
    }
}

// ---- it is put together ------------------------------------------------------------------

/// `Init`: the physics is there.
unsafe fn init(c: *mut Car, from: &Section) {
    (*c).steering = 0.0;
    (*c).usual_radius = from.float(c"reference_radius");
    ((*c).is_on, (*c).clutch, (*c).starts, (*c).changes_gear) = (false, false, false, false);
    (*c).root = *hands::part_frame(part_of(c, models::root(model(c))));
    (*c).gear = 0;
    (*c).wear = Wear::new(now(c).health, 3);
    let burns = from.float_if(c"time_to_explosion").unwrap_or(120.0);
    (*c).fire.prepare(burns, critical_health(c));

    for i in 0..(*c).wheels.len() {
        init_wheel(c, i);
        (&mut (*c).wheels)[i].wear = Wear::new(100.0, 2);
    }
    for driver in &mut (*c).drivers {
        driver.size = (&(*c).wheels)[driver.wheel].radius / (*c).usual_radius;
    }
    for brake in &mut (*c).brakers {
        let size = (&(*c).wheels)[brake.wheel].radius / (*c).usual_radius;
        brake.torque *= size;
        brake.hand_torque *= size;
    }
    if !(&(*c).steerers).is_empty() {
        (*c).steering_torque = from.float(c"steering_torque");
    }
    for i in 0..(*c).steerers.len() {
        let joint = (&(*c).wheels)[(&(*c).steerers)[i].wheel].joint;
        let limits = ask!(limits, joint);
        let steerer = &mut (&mut (*c).steerers)[i];
        (steerer.limits, steerer.is_limited) = (limits, false);
        hands::set_force(joint, STEERS, (*c).steering_torque);
        hands::set_leaving(joint, 0.005 / (*c).steering_torque);
        hands::set_joint_speed(joint, STEERS, 0.0);
    }
    for i in 0..(*c).exhausts.len() {
        let exhaust = &mut (&mut (*c).exhausts)[i];
        exhaust.body = part_of(c, exhaust.bone);
        exhaust.place = *models::bind(model(c), exhaust.bone);
        exhaust.particles = (&(*c).effects)[Effect::Exhaust as usize].as_deref().map(|name| {
            let particles = Particles::new(name, false);
            particles.move_to(&stands(c), &Vec3::ZERO);
            particles
        });
    }
    for i in 0..(*c).doors.len() {
        init_door(c, i);
        (&mut (*c).doors)[i].wear = Wear::new(100.0, 1);
    }
}

/// `SWheel::Init`
unsafe fn init_wheel(c: *mut Car, i: usize) {
    let wheel = &raw mut (&mut (*c).wheels)[i];
    if (*wheel).is_ready {
        return;
    }
    let body = part_of(c, (*wheel).bone);
    (*wheel).joint = joint_of(c, (*wheel).bone);
    assert!(!body.is_null(), "No Element was created for wheel. Check collision is set");
    assert!(!(*wheel).joint.is_null(), "No wheel joint was set for a wheel");
    assert!(hands::is_wheel((*wheel).joint), "No wheel join was set for a wheel, only wheel-joint valid!!!");
    (*wheel).radius = hands::radius(body);
    hands::tell_when_gone((*wheel).joint, &raw mut (*wheel).joint);
    turn_wheel(c, i, 0.0, 0.0);
    hands::roll(body, &raw mut (*wheel).grip);
    (*wheel).is_ready = true;
}

/// `SDoor::Init`
unsafe fn init_door(c: *mut Car, i: usize) {
    let door = &raw mut (&mut (*c).doors)[i];
    (*door).is_watched = false;
    (*door).joint = joint_of(c, (*door).bone);
    let joint = (*door).joint;
    if joint.is_null() {
        return;
    }
    assert!(
        hands::is_hinge(joint),
        "Wrong door joint!!! Only simple joint valid for a door and only one axis can be active, check other axes are zerro limited !!!"
    );
    hands::tell_when_gone(joint, &raw mut (*door).joint);
    let (car, body) = (hands::first_part(joint), hands::second_part(joint));
    (*door).closed = *hands::part_frame(body);

    let place: Matrix = ask!(part_shown, body);
    let axis: Vec3 = ask!(axis, joint, 0);
    let anchor: Vec3 = ask!(anchor, joint);
    let reach = |of: Body, dir: Vec3, at: f32| -> Vec2 { ask!(reach, of, &dir, at) };
    let shape = doors::Shape::new(&place, axis, [place.i, place.j, place.k].map(|dir| reach(body, dir, anchor.dot(dir))));
    (*door).dir = shape.dir;
    let car_reach = reach(car, shape.across, shape.across_at);
    let (mass, center) = (hands::mass(body), *hands::center(body));
    let limits = ask!(limits, joint);
    (*door).swing = doors::Swing::new(car_reach, limits, place.c.sub(center).magnitude(), mass, (*c).door_torque);
    (*door).state = doors::State::Opened;
}

// ---- wheels ------------------------------------------------------------------------------

/// `ApplyDriveAxisVelTorque`
unsafe fn turn_wheel(c: *mut Car, wheel: usize, speed: f32, torque: f32) {
    speed_wheel(c, wheel, speed);
    let joint = (&(*c).wheels)[wheel].joint;
    if !joint.is_null() {
        hands::set_force(joint, DRIVES, torque);
    }
}

unsafe fn speed_wheel(c: *mut Car, wheel: usize, speed: f32) {
    let joint = (&(*c).wheels)[wheel].joint;
    if !joint.is_null() {
        hands::set_joint_speed(joint, DRIVES, speed);
    }
}

/// `SWheelSteer::Steer`: -1 is all the way to the left, 1 to the right, 0 back to the middle.
unsafe fn steer_wheel(c: *mut Car, i: usize, to: f32) {
    let steerer = &mut (&mut (*c).steerers)[i];
    steerer.is_limited = to != 0.0;
    let turn = Steer::new(to, (*c).turned == Turned::Right, SIDE, steerer.limits, (*c).steering_speed);
    let joint = (&(*c).wheels)[steerer.wheel].joint;
    if !joint.is_null() {
        hands::set_end(joint, turn.is_high, turn.limit);
        hands::set_joint_speed(joint, STEERS, turn.speed);
    }
}

/// `LimitWheels`: wheels that are straight again are held there.
unsafe fn limit_wheels(c: *mut Car) {
    if (*c).is_limited {
        return;
    }
    (*c).is_limited = true;
    for i in 0..(*c).steerers.len() {
        let steerer = &raw mut (&mut (*c).steerers)[i];
        let joint = (&(*c).wheels)[(*steerer).wheel].joint;
        if joint.is_null() {
            continue;
        }
        if !(*steerer).is_limited && is_straight(hands::angle(joint)) {
            hands::set_end(joint, true, 0.0);
            hands::set_end(joint, false, 0.0);
            hands::set_joint_speed(joint, STEERS, 0.0);
            (*steerer).is_limited = true;
        }
        (*c).is_limited = (*c).is_limited && (*steerer).is_limited;
    }
}

/// `SteerRight`, `SteerLeft`, `SteerIdle` and `SetSteer`
pub(crate) unsafe fn steer(c: *mut Car, to: f32) {
    (*c).is_limited = to != 0.0;
    wake(c);
    for i in 0..(*c).steerers.len() {
        steer_wheel(c, i, to);
    }
    (*c).turned = if to == 0.0 {
        Turned::No
    } else if to > 0.0 {
        Turned::Right
    } else {
        Turned::Left
    };
}

/// All brakes, with a part of their torque
unsafe fn brake_wheels(c: *mut Car, part: f32) {
    for i in 0..(*c).brakers.len() {
        let brake = &(&(*c).brakers)[i];
        turn_wheel(c, brake.wheel, 0.0, brake_torque(brake.torque, part));
    }
}

unsafe fn hand_brake(c: *mut Car) {
    for i in 0..(*c).brakers.len() {
        let brake = &(&(*c).brakers)[i];
        turn_wheel(c, brake.wheel, 0.0, brake_torque(brake.hand_torque, 1.0));
    }
}

/// `ReleaseHandBreak`, `StopBreaking`
unsafe fn let_wheels_go(c: *mut Car) {
    for i in 0..(*c).brakers.len() {
        turn_wheel(c, (&(*c).brakers)[i].wheel, 0.0, (*c).friction);
    }
    if (*c).drives {
        drive(c);
    }
}

// ---- engine ------------------------------------------------------------------------------

/// `DriveWheelsMeanAngleRate`
unsafe fn wheels_speed(c: *mut Car) -> f32 {
    let mut sum = 0.0;
    for i in 0..(*c).drivers.len() {
        let joint = (&(*c).wheels)[(&(*c).drivers)[i].wheel].joint;
        sum += if joint.is_null() { 0.0 } else { hands::rate(joint) * SIDE };
    }
    sum / (*c).drivers.len() as f32
}

/// `EngineState`
unsafe fn engine(c: *mut Car) -> Engine {
    let car = &*c;
    Engine {
        curve: car.setup.curve,
        max_rpm: car.max_rpm,
        min_rpm: car.setup.min_rpm,
        power_rpm: car.setup.power_rpm,
        neutral_part: car.neutral_part,
        rpm_up: car.rpm_up,
        rpm_down: car.rpm_down,
        power_up: car.power_up,
        power_down: car.power_down,
        wheels: 0.0,
        ratio: car.ratio,
        is_neutral: !car.drives,
        clutch: car.clutch,
        now: 0,
        start: car.started,
        rpm: car.rpm,
        power: car.power,
        changes_gear: car.changes_gear,
        starts: car.starts,
    }
}

unsafe fn run_engine(c: *mut Car) {
    let mut engine = engine(c);
    engine.now = now(c).time;
    if !engine.changes_gear {
        engine.wheels = wheels_speed(c);
    }
    engine.decide();
    ((*c).rpm, (*c).power) = (engine.rpm, engine.power);
    ((*c).changes_gear, (*c).starts) = (engine.changes_gear, engine.starts);
}

/// `DriveRefSpeed`: how fast a wheel of the usual size turns
unsafe fn usual_speed(c: *mut Car) -> f32 {
    drive_speed((*c).max_rpm, (*c).ratio, (*c).keeps_speed.then_some((*c).target), (*c).usual_radius)
}

/// `Drive`
unsafe fn drive(c: *mut Car) {
    if !(*c).clutch || !(*c).is_on {
        return;
    }
    wake(c);
    run_engine(c);
    speed_drivers(c);
    (*c).drives = true;
}

unsafe fn speed_drivers(c: *mut Car) {
    for i in 0..(*c).drivers.len() {
        speed_driver(c, i);
    }
}

unsafe fn speed_driver(c: *mut Car, i: usize) {
    let driver = &(&(*c).drivers)[i];
    speed_wheel(c, driver.wheel, wheel_speed(usual_speed(c), driver.size, SIDE));
}

/// `NeutralDrive`
unsafe fn roll(c: *mut Car) {
    for i in 0..(*c).drivers.len() {
        turn_wheel(c, (&(*c).drivers)[i].wheel, 0.0, (*c).friction);
    }
    (*c).drives = false;
}

/// `UpdatePower`
unsafe fn update_power(c: *mut Car) {
    run_engine(c);
    if (*c).changes_itself && !(*c).changes_gear {
        let is_beyond =
            |c: *mut Car, beyond: fn(f32, Vec3) -> bool| (&(*c).gears).get((*c).gear as usize).is_some_and(|&gear| beyond((*c).rpm, gear));
        if is_beyond(c, |rpm, gear| rpm < gear.y) {
            change_gear(c, next_gear(Way::Down, (*c).gear, (*c).gears.len() as u32));
        }
        if is_beyond(c, |rpm, gear| rpm > gear.z) {
            change_gear(c, next_gear(Way::Up, (*c).gear, (*c).gears.len() as u32));
        }
    }
    for i in 0..(*c).drivers.len() {
        if (*c).keeps_speed && (*c).drives {
            speed_driver(c, i);
        }
        let driver = &(&(*c).drivers)[i];
        let torque = drive_torque((*c).power, (*c).rpm, (*c).ratio, (*c).changes_gear);
        let joint = (&(*c).wheels)[driver.wheel].joint;
        if !joint.is_null() {
            hands::set_force(joint, DRIVES, wheel_torque(torque, driver.size, (*c).throttle));
        }
    }
}

/// `StartEngine`
unsafe fn start_engine(c: *mut Car) {
    if (*c).fuel < EPS || (*c).is_on {
        return;
    }
    run_exhausts(c, true);
    start_sound(c);
    ((*c).is_on, (*c).starts) = (true, true);
    (*c).rpm = 0.0;
}

/// `Stall`: the engine dies.
unsafe fn stall(c: *mut Car) {
    ((*c).engine_sounds_off, (*c).exhausts_off) = (true, true);
    roll(c);
    (*c).is_on = false;
    update_power(c);
    (*c).rpm = 0.0;
}

unsafe fn stop_engine(c: *mut Car) {
    if (*c).is_on {
        stall(c);
    }
}

/// `Transmission`
pub(crate) unsafe fn change_gear(c: *mut Car, to: u32) {
    if to as usize >= (*c).gears.len() || to == (*c).gear {
        return;
    }
    (*c).gear_sounds = true;
    (*c).gear = to;
    (*c).ratio = (&(*c).gears)[to as usize].x;
    (*c).changes_gear = true;
    drive(c);
}

/// `UpdateFuel`
unsafe fn burn_fuel(c: *mut Car, time: f32) {
    if (*c).is_on {
        let (fuel, is_empty) = burn((*c).fuel, time, (*c).rpm, (*c).setup.min_rpm, (*c).consumption);
        (*c).fuel = fuel;
        if is_empty {
            stop_engine(c);
        }
    }
}

// ---- keys --------------------------------------------------------------------------------

/// `DriveForward`, `DriveBack`
unsafe fn drive_to(c: *mut Car, is_back: bool) {
    (*c).clutch = true;
    if is_back {
        change_gear(c, 0);
    } else if (*c).gear == 0 {
        change_gear(c, 1);
    }
    if (*c).gear <= 1 {
        (*c).starts = true;
        (*c).started = now(c).time;
    }
    drive(c);
}

/// `DriveKey`
unsafe fn turn_key(c: *mut Car, key: Key, is_pressed: bool, is_other: bool) {
    match key.doing(is_pressed, is_other, (*c).forward) {
        Doing::Nothing => {}
        Doing::Forward => drive_to(c, false),
        Doing::Back => drive_to(c, true),
        what @ (Doing::Roll | Doing::Brake) => {
            (*c).clutch = false;
            roll(c);
            if what == Doing::Brake && !(*c).brakes {
                (*c).brakes = true;
                (*c).brakes_since = now(c).seconds;
            }
        }
        Doing::Right => steer(c, 1.0),
        Doing::Left => steer(c, -1.0),
        Doing::Straight => steer(c, 0.0),
    }
}

unsafe fn stop_braking(c: *mut Car) {
    let_wheels_go(c);
    (*c).brakes = false;
}

/// `UpdateBack`: brakes first, and drives back once it stands
unsafe fn update_back(c: *mut Car) {
    if !(*c).brakes {
        return;
    }
    brake_wheels(c, brake(now(c).seconds - (*c).brakes_since, (*c).brakes_after));
    if is_stopped(ask!(speed, shell(c)), stands(c).k) {
        stop_braking(c);
        drive_to(c, true);
    }
}

// ---- sounds, exhausts and lights ---------------------------------------------------------

unsafe fn play(c: *mut Car, tone: Tone, flags: u32) {
    if let Some(sound) = &(&(*c).sounds)[tone as usize] {
        sound.play_by((*c).me.object.address(), flags);
    }
}

/// The sound, if it is heard now
unsafe fn heard<'a>(c: *mut Car, tone: Tone) -> Option<&'a Sound> {
    let sounds = &(*c).sounds;
    sounds[tone as usize].as_ref().filter(|s| s.plays())
}

unsafe fn place_sound(c: *mut Car, tone: Tone) {
    if let Some(sound) = heard(c, tone) {
        sound.move_to(&stands(c).transform_tiny((*c).sound.at));
    }
}

unsafe fn hum(c: *mut Car, state: Hum) {
    (*c).sound.hum = state;
    (*c).sound.since = now(c).time;
}

/// `SCarSound::SwitchOff`
unsafe fn sound_off(c: *mut Car) {
    (*c).sound.hum = Hum::Off;
    (*c).me.work(false);
}

unsafe fn sound_on(c: *mut Car) {
    if (*c).sound.hum == Hum::Off {
        (*c).me.work(true);
    }
}

unsafe fn start_sound(c: *mut Car) {
    sound_on(c);
    hum(c, Hum::Starts);
    play(c, Tone::Start, ONCE);
    place_sound(c, Tone::Start);
}

unsafe fn stop_sound(c: *mut Car) {
    if (*c).sound.hum == Hum::Off {
        return;
    }
    hum(c, Hum::Stops);
    if let Some(engine) = heard(c, Tone::Engine) {
        engine.fade();
    }
    play(c, Tone::Stop, ONCE);
    place_sound(c, Tone::Stop);
}

/// `SCarSound::UpdateDrive`
unsafe fn tune_sound(c: *mut Car) {
    if let Some(engine) = heard(c, Tone::Engine) {
        engine.set_pitch(if (*c).drone.is_some() { 1.0 } else { pitch((*c).rpm, (*c).setup.torque_rpm) });
    }
    place_sound(c, Tone::Engine);
}

/// `SCarSound::Update`
unsafe fn update_sound(c: *mut Car) {
    match (*c).sound.hum {
        Hum::Off => {}
        Hum::Drives => tune_sound(c),
        Hum::Stops => {
            place_sound(c, Tone::Stop);
            if heard(c, Tone::Stop).is_none() {
                sound_off(c);
            }
        }
        Hum::Starts => {
            place_sound(c, Tone::Start);
            if heard(c, Tone::Engine).is_some() {
                tune_sound(c);
            } else if (*c).sound.since.wrapping_add((*c).sound.delay) < now(c).time {
                play(c, Tone::Engine, LOOPED);
                tune_sound(c);
            }
            if heard(c, Tone::Start).is_none() {
                hum(c, Hum::Drives);
                if heard(c, Tone::Engine).is_none() {
                    play(c, Tone::Engine, LOOPED);
                }
                place_sound(c, Tone::Engine);
            }
        }
    }
}

unsafe fn run_exhausts(c: *mut Car, on: bool) {
    for i in 0..(*c).exhausts.len() {
        let Some(particles) = &(&(*c).exhausts)[i].particles else { continue };
        if on {
            particles.play();
            move_exhaust(c, i);
        } else {
            particles.fade();
        }
    }
}

/// `SExhaust::Update`
unsafe fn move_exhaust(c: *mut Car, i: usize) {
    let exhaust = &(&(*c).exhausts)[i];
    let body: Matrix = ask!(part_shown, exhaust.body);
    let place = body.mul_43(&exhaust.place);
    let speed = ask!(speed_at, exhaust.body, &place.c);
    if let Some(particles) = &exhaust.particles {
        particles.move_to(&place, &speed);
    }
}

/// Smoke from the car, after its first or second damage
unsafe fn smoke(c: *mut Car, i: usize, on: bool) {
    let effect = [Effect::Car1, Effect::Car2][i];
    if let Some(name) = &(&(*c).effects)[effect as usize] {
        for &bone in &(&(*c).smokes)[i] {
            (*c).me.puff(on.then_some(name), bone);
        }
    }
}

unsafe fn smoke_wheel(c: *mut Car, effect: Effect, bone: u16) {
    if let Some(name) = &(&(*c).effects)[effect as usize] {
        (*c).me.puff(Some(name), bone);
    }
}

/// `SCarLight::TurnOn`, `TurnOff`
unsafe fn light(c: *mut Car, i: usize, on: bool) {
    let lamp = &mut (&mut (*c).lamps)[i];
    if lamp.shines == on {
        return;
    }
    lamp.shines = on;
    let bone = lamp.bone;
    if on {
        models::show(model(c), bone, true, true);
        models::calculate_anew(model(c));
        shine(c, i, true);
        place_light(c, i);
    } else {
        shine(c, i, false);
        models::show(model(c), bone, false, true);
    }
}

unsafe fn shine(c: *mut Car, i: usize, on: bool) {
    let lamp = &(&(*c).lamps)[i];
    lamp.light.shine(on);
}

unsafe fn place_light(c: *mut Car, i: usize) {
    let bone = (&(*c).lamps)[i].bone;
    let place = stands(c).mul(&*models::bone_now(model(c), bone));
    let lamp = &(&(*c).lamps)[i];
    lamp.light.turn(&place);
    lamp.light.move_to(&place.c);
}

// ---- doors -------------------------------------------------------------------------------

impl Door {
    fn new(bone: u16) -> Door {
        Door {
            bone,
            joint: null_mut(),
            state: doors::State::Closed,
            is_watched: false,
            open_since: 0,
            swing: doors::Swing::default(),
            dir: Vec3::ZERO,
            closed: Matrix::IDENTITY,
            wear: Wear::default(),
        }
    }
}

unsafe fn is_loose(joint: Joint) -> bool {
    !joint.is_null() && hands::is_joint_active(joint)
}

/// The joint of a door begins to work. Until then the door is a part of the car.
unsafe fn free_door(c: *mut Car, joint: Joint, bone: u16) {
    let (model, shell, door) = (model(c), shell(c), hands::second_part(joint));
    models::tie(model, bone, hands::LEADS, hands::bones_call(shell), door, false);
    *hands::part_frame(door) = *models::bone_now(model, bone);
    hands::start_part(door, &ask!(place, shell));
    hands::wake(shell, true);
    hands::start_joint(joint);
    models::calculate(model, false);
}

unsafe fn hold_door(c: *mut Car, joint: Joint, bone: u16) {
    let model = model(c);
    models::calculate(model, false);
    models::tie_as(model, bone, &Tie { kind: hands::LEADS, call: None, whom: hands::first_part(joint), overwrites: false });
    hands::stop_part(hands::second_part(joint));
    hands::stop_joint(joint);
}

/// `Open`, `Close`, `Use`, `Switch`, `Update` and `Break`
unsafe fn turn_door(c: *mut Car, i: usize, what: doors::What) {
    let door = &raw mut (&mut (*c).doors)[i];
    let joint = (*door).joint;
    let angle = if is_loose(joint) { hands::angle(joint) } else { 0.0 };
    let time = now(c).time;
    let turn = (*door).swing.turn(what, (*door).state, !joint.is_null(), angle, time.wrapping_sub((*door).open_since));
    (*door).state = turn.state;
    if turn.settles {
        (*door).open_since = time;
    }
    if turn.comes_loose && !joint.is_null() && !hands::is_joint_active(joint) {
        free_door(c, joint, (*door).bone);
    }
    if turn.is_watched && !(*door).is_watched {
        (&mut (*c).watched).push(i);
        (*door).is_watched = true;
    }
    if turn.locks {
        lock_door(c, i);
    }
    if turn.follows != Follows::Nothing && is_loose(joint) {
        if turn.follows == Follows::Push {
            hands::wake_part(hands::second_part(joint));
        }
        hands::set_force(joint, 0, turn.force);
        hands::set_joint_speed(joint, 0, turn.speed);
    }
    if turn.is_left {
        (*door).is_watched = false;
    }
}

/// `ClosingToClosed`
unsafe fn lock_door(c: *mut Car, i: usize) {
    let door = &raw mut (&mut (*c).doors)[i];
    (*door).state = doors::State::Closed;
    if !(*door).joint.is_null() {
        hold_door(c, (*door).joint, (*door).bone);
        (*door).is_watched = false;
    }
}

/// `Break`
unsafe fn break_door(c: *mut Car, i: usize) {
    turn_door(c, i, doors::What::Break);
    let door = &(&(*c).doors)[i];
    let joint = door.joint;
    if joint.is_null() {
        return;
    }
    let mut bent = doors::Bent {
        axis: ask!(axis, joint, 0),
        joint: ask!(springs, joint),
        hinge: ask!(axis_springs, joint),
        limits: ask!(limits, joint),
    };
    bent.bend(door.swing.opens);
    hands::set_axis(joint, 0, &bent.axis);
    hands::set_springs(joint, &bent.joint);
    hands::set_axis_springs(joint, &bent.hinge);
    hands::set_limits(joint, &bent.limits);
}

/// What a door that is only painted on, or any door seen from the outside, is asked about
unsafe fn painted(c: *mut Car, i: usize) -> doors::Painted {
    let (model, bone) = (model(c), (&(*c).doors)[i].bone);
    let shape = *models::cube(model, bone);
    let bone = models::all_binds(model)[usize::from(bone)];
    doors::Painted { car: stands(c), center: (*c).me.object.bounds_now().p, bone, shape }
}

unsafe fn hanging(c: *mut Car, i: usize, is_area: bool) -> doors::Hanging {
    let door = &(&(*c).doors)[i];
    let body = hands::second_part(door.joint);
    let axis = ask!(axis, door.joint, 0);
    let mut hanging = doors::Hanging::new(
        &stands(c),
        &(*c).root,
        &ask!(part_shown, body),
        &door.closed,
        door.dir,
        axis,
        ask!(anchor, door.joint),
        is_area,
    );
    hanging.reach = ask!(reach, body, &hanging.open_dir, hanging.open_at);
    if !is_area {
        hanging.height = ask!(reach, body, &hanging.axis, hanging.axis_at);
    }
    hanging
}

/// `TestPass`: whether somebody looks through the door
unsafe fn goes_through(c: *mut Car, i: usize, pos: Vec3, dir: Vec3) -> bool {
    if (&(*c).doors)[i].joint.is_null() {
        painted(c, i).goes_through(pos, dir)
    } else {
        hanging(c, i, false).goes_through(pos, dir)
    }
}

unsafe fn is_in_area(c: *mut Car, i: usize, pos: Vec3, dir: Vec3) -> bool {
    if (&(*c).doors)[i].joint.is_null() {
        painted(c, i).is_in_area(pos, dir)
    } else {
        hanging(c, i, true).is_in_area(pos)
    }
}

/// `GetExitPosition`
unsafe fn way_out(c: *mut Car, i: usize) -> Vec3 {
    if (&(*c).doors)[i].joint.is_null() {
        painted(c, i).way_out()
    } else {
        hanging(c, i, false).way_out()
    }
}

unsafe fn can_enter(c: *mut Car, i: usize, pos: Vec3, dir: Vec3, middle: Vec3) -> bool {
    let door = &(&(*c).doors)[i];
    (matches!(door.state, doors::State::Opened | doors::State::Broken) || door.joint.is_null())
        && goes_through(c, i, middle, dir)
        && is_in_area(c, i, pos, dir)
}

unsafe fn can_leave(c: *mut Car, i: usize, pos: Vec3, dir: Vec3) -> bool {
    let door = &(&(*c).doors)[i];
    !(door.state == doors::State::Closed && !door.joint.is_null()) && goes_through(c, i, pos, dir)
}

/// The place of a door in the list. `hangs`: only if it is on a joint
unsafe fn find_door(c: *mut Car, bone: u16, hangs: bool) -> Option<usize> {
    (&(*c).doors).iter().position(|d| d.bone == bone && !(hangs && d.joint.is_null()))
}

// ---- damage ------------------------------------------------------------------------------

/// `DamageLevelToHealth(2)`: when it begins to burn
unsafe fn critical_health(c: *mut Car) -> f32 {
    health_at(2, (*c).wear.max, (*c).wear.levels.into())
}

/// `ApplyDamage` of the car
unsafe fn worsen(c: *mut Car, level: u16) {
    (*c).wear.level = level;
    match level {
        1 => smoke(c, 0, true),
        2 => {
            check_fire(c);
            smoke(c, 1, true);
        }
        3 => (*c).fuel = 0.0,
        _ => {}
    }
}

/// `HitEffect`
unsafe fn show_damage(c: *mut Car) {
    let level = (*c).wear.level_at(now(c).health);
    for level in u32::from((*c).wear.level) + 1..=level.into() {
        worsen(c, level as u16);
    }
}

#[derive(Clone, Copy)]
enum Part {
    Wheel(usize),
    Door(usize),
}

unsafe fn wear_of(c: *mut Car, part: Part) -> *mut Wear {
    match part {
        Part::Wheel(i) => &raw mut (&mut (*c).wheels)[i].wear,
        Part::Door(i) => &raw mut (&mut (*c).doors)[i].wear,
    }
}

/// `CDamagableHealthItem::Hit`
unsafe fn hit_part(c: *mut Car, part: Part, power: f32) {
    let wear = wear_of(c, part);
    if (*wear).level == (*wear).levels {
        return;
    }
    (*wear).health = part_health((*wear).health, power);
    for level in (*wear).level + 1..=(*wear).level_at((*wear).health) {
        worsen_part(c, part, level);
    }
}

/// From a save. `RestoreEffect`
unsafe fn restore_part(c: *mut Car, part: Part, health: f32) {
    let wear = wear_of(c, part);
    (*wear).health = health;
    for level in 1..=(*wear).level_at(health) {
        worsen_part(c, part, level);
    }
}

unsafe fn worsen_part(c: *mut Car, part: Part, level: u16) {
    (*wear_of(c, part)).level = level;
    match part {
        Part::Door(i) if level == 1 => break_door(c, i),
        Part::Door(_) => {}
        Part::Wheel(i) => {
            let Wheel { joint, bone, .. } = (&(*c).wheels)[i];
            if joint.is_null() {
                return;
            }
            if level == 2 {
                hands::set_axis(joint, DRIVES, &bend(ask!(axis, joint, DRIVES)));
            }
            hands::set_springs(joint, &loosen(level.into(), ask!(springs, joint)));
            smoke_wheel(c, if level == 1 { Effect::Wheel1 } else { Effect::Wheel2 }, bone);
        }
    }
}

impl Fire {
    /// `Initialize`: it will burn for so long if its health falls below that.
    fn prepare(&mut self, time: f32, critical_health: f32) {
        if self.is_lit {
            return;
        }
        (self.speed, self.time) = if is_zero(time) { (0.0, 0.0) } else { (critical_health, time) };
        self.is_plain |= is_zero(self.speed);
        self.is_ready = true;
    }

    fn fuse(&self, now: &Now, begins: bool) -> Fuse {
        Fuse {
            now: now.seconds,
            health: now.health,
            is_plain: self.is_plain.into(),
            begins: begins.into(),
            speed: self.speed,
            end: self.time,
            ..Default::default()
        }
    }
}

/// `CheckCondition`
unsafe fn check_fire(c: *mut Car) {
    let now = now(c);
    let fire = &raw mut (*c).fire;
    if (*fire).is_lit || !(*fire).is_ready || !((*fire).speed >= now.health) {
        return;
    }
    (*fire).is_lit = true;
    let mut fuse = (*fire).fuse(&now, true);
    fuse.decide();
    hurt(c, fuse.change);
    ((*fire).speed, (*fire).time) = (fuse.speed, fuse.end);
}

// ---- what happens to it, and for C++ -----------------------------------------------------

impl Car {
    fn new(me: Me, cameras: [Camera; 3], steps: Updated) -> Car {
        Car {
            fuel: 0.0,
            tank: 0.0,
            consumption: 0.0,
            rpm: 0.0,
            power: 0.0,
            ratio: f32::MAX,
            max_rpm: 0.0,
            target: 0.0,
            throttle: 1.0,
            steering: 0.0,
            gear: 0,
            nearest: -1.0,
            pose: 0,
            is_on: false,
            keeps_speed: false,
            goes_by_itself: false,
            has_exploded: false,
            me,
            seat: Vec3::ZERO,
            rider: None,
            has_player: false,
            sits: None,
            cameras,
            watches: 0,
            sight: Sight::default(),
            turret: Turret::default(),
            gun: None,
            view: Box::new(View { at: Vec3::ZERO, dir: Vec3::new(0.0, 0.0, 1.0), up: Vec3::new(0.0, 1.0, 0.0), fov: 0.0, aspect: 0.0, range: 1.0 }),
            memory: null_mut(),
            blast: Charge::new(true),
            orders: core::ptr::null(),
            place: Place::default(),
            skeleton: Skeleton::default(),
            pieces: Pieces::default(),
            bag: BagKept::without_slots(),
            drone: None,
            before_hit: None,
            before_use: None,
            immunities: [1.0; crate::hit::kind::COUNT],
            receiver: Receiver::default(),
            steering_bone: NO_BONE,
            steps,
            forward: false,
            back: false,
            right: false,
            left: false,
            space: false,
            drives: false,
            turned: Turned::No,
            clutch: false,
            starts: false,
            started: 0,
            changes_gear: false,
            brakes: false,
            brakes_since: 0.0,
            is_limited: false,
            setup: Setup::default(),
            gears: Vec::new(),
            changes_itself: false,
            rpm_up: 0.5,
            rpm_down: 0.5,
            power_up: 0.5,
            power_down: 0.5,
            neutral_part: 0.25,
            brakes_after: 1.0,
            friction: 0.0,
            steering_speed: 0.0,
            steering_torque: 0.0,
            door_torque: 2.0,
            usual_radius: 0.0,
            root: Matrix::IDENTITY,
            wheels: Vec::new(),
            drivers: Vec::new(),
            steerers: Vec::new(),
            brakers: Vec::new(),
            doors: Vec::new(),
            watched: Vec::new(),
            lamps: Vec::new(),
            exhausts: Vec::new(),
            smokes: [Vec::new(), Vec::new()],
            effects: [Some(c"vehiclefx\\exhaust_1".to_owned()), None, None, None, None],
            sounds: [const { None }; 4],
            sound: Noise { hum: Hum::Off, since: 0, delay: 0, at: Vec3::new(0.0, 0.5, -1.0) },
            gear_sounds: false,
            engine_sounds_off: false,
            exhausts_off: false,
            wear: Wear::default(),
            fire: Fire::default(),
    }
    }
}

/// `damage_items`: how much a wheel or a door bears. False if this is neither
unsafe fn harden(c: *mut Car, bone: u16, health: f32) -> bool {
    if let Some(wheel) = (&mut (*c).wheels).iter_mut().find(|w| w.bone == bone) {
        wheel.wear = Wear::new(health, 2);
    } else if let Some(i) = find_door(c, bone, false) {
        (&mut (*c).doors)[i].wear = Wear::new(health, 1);
    } else {
        return false;
    }
    true
}

/// `net_Destroy`: it leaves the world.
unsafe fn leave(c: *mut Car) {
    let car = &mut *c;
    car.wheels.clear();
    car.steerers.clear();
    car.drivers.clear();
    car.brakers.clear();
    car.exhausts.clear();
    car.doors.clear();
    car.watched.clear();
    car.gears.clear();
    car.lamps.clear();
    car.smokes = [Vec::new(), Vec::new()];
    car.brakes = false;
    sound_off(c);
    (*c).sounds = [const { None }; 4];
}

/// `XrRsCar::What`
#[repr(C)]
pub enum What {
    StartEngine,
    StopEngine,
    SwitchEngine,
    HandBrake,
    ReleaseHandBrake,
    GearDown,
    GearUp,
    /// `Init`: ready to be driven
    Stand,
    /// `detach_Actor`: nobody drives it any more.
    Rest,
    /// `ASCUpdate`: in every frame
    CatchUp,
    Smoke,
    NoSmoke,
    LightsOn,
    LightsOff,
    SwitchLights,
}

pub(crate) unsafe fn act(c: *mut Car, what: What) {
    let all_lights = |on: Option<bool>| {
        for i in 0..(*c).lamps.len() {
            light(c, i, on.unwrap_or(!(&(*c).lamps)[i].shines));
        }
    };
    let gear = |way| change_gear(c, next_gear(way, (*c).gear, (*c).gears.len() as u32));
    match what {
        What::StartEngine => start_engine(c),
        What::StopEngine => stop_engine(c),
        What::SwitchEngine if (*c).is_on => stop_engine(c),
        What::SwitchEngine => start_engine(c),
        What::HandBrake => hand_brake(c),
        What::ReleaseHandBrake => let_wheels_go(c),
        What::GearDown => gear(Way::Down),
        What::GearUp => gear(Way::Up),
        What::Stand => {
            hand_brake(c);
            change_gear(c, 1);
        }
        What::Rest => {
            roll(c);
            (*c).clutch = false;
            ((*c).back, (*c).forward, (*c).left, (*c).right) = (false, false, false, false);
            (*c).rpm = (*c).setup.min_rpm;
            hand_brake(c);
        }
        What::CatchUp => {
            if take(&mut (*c).gear_sounds) && (&(*c).sounds)[Tone::Gear as usize].as_ref().is_some_and(Sound::exists) && (*c).sound.hum != Hum::Off {
                play(c, Tone::Gear, ONCE);
                place_sound(c, Tone::Gear);
            }
            if take(&mut (*c).engine_sounds_off) {
                stop_sound(c);
            }
            if take(&mut (*c).exhausts_off) {
                run_exhausts(c, false);
            }
        }
        What::Smoke | What::NoSmoke => {
            for i in 0..2 {
                smoke(c, i, matches!(what, What::Smoke));
            }
        }
        What::LightsOn => all_lights(Some(true)),
        What::LightsOff => all_lights(Some(false)),
        What::SwitchLights => all_lights(None),
    }
}

/// `PressForward`, `ReleaseForward` and so on
unsafe fn press(c: *mut Car, key: Key, down: bool) {
    let car = &mut *c;
    let (is_down, other) = match key {
        Key::Forward => (&raw mut car.forward, car.back),
        Key::Back => (&raw mut car.back, car.forward),
        Key::Right => (&raw mut car.right, car.left),
        Key::Left => (&raw mut car.left, car.right),
        Key::Space => {
            if down {
                hand_brake(c);
            } else {
                let_wheels_go(c);
            }
            (*c).space = down;
            return;
        }
    };
    if key == Key::Back && !down && (*c).brakes {
        stop_braking(c);
    }
    turn_key(c, key, down, other);
    *is_down = down;
}

/// `EnginePower`: the power of the next update if the engine keeps turning as fast as now, for scripts. They can end the start of it.
pub(crate) unsafe fn power_now(c: *mut Car) -> f32 {
    let mut engine = engine(c);
    engine.now = now(c).time;
    (engine.wheels, engine.ratio, engine.rpm_up, engine.rpm_down) = (0.0, 0.0, 0.0, 0.0);
    engine.decide();
    (*c).starts = engine.starts;
    engine.power
}

/// `PhTune`: before a step of physics
unsafe fn before_step(c: *mut Car) {
    let (shell, pull) = (shell(c), hands::gravity() - own_gravity(c));
    for part in (0..hands::part_count(shell)).rev().map(|i| hands::part(shell, i)) {
        if hands::is_part_active(part) && hands::is_part_awake(part) {
            hands::part_force(part, &Vec3::new(0.0, hands::mass(part) * pull, 0.0));
        }
    }
}

/// `EffectiveGravity`: a car that works is lighter.
unsafe fn own_gravity(c: *mut Car) -> f32 {
    if (*c).steps.is_active() && (*c).drone.is_none() {
        hands::gravity() * 0.5
    } else {
        hands::gravity()
    }
}

/// `PhDataUpdate`: after a step of physics
unsafe fn after_step(c: *mut Car, time: f32) {
    limit_wheels(c);
    burn_fuel(c, time);
    update_power(c);
    if stalls((*c).is_on, (*c).starts, (*c).keeps_speed, (*c).rpm, (*c).setup.min_rpm) {
        stall(c);
    }
    if (*c).back {
        update_back(c);
    }
    if (*c).space {
        hand_brake(c);
    }
    let mut k = 0;
    while let Some(&door) = (&(*c).watched).get(k) {
        if (&(*c).doors)[door].is_watched {
            turn_door(c, door, doors::What::Wait);
            k += 1;
        } else {
            (&mut (*c).watched).swap_remove(k);
        }
    }
    if let Some(steerer) = (&(*c).steerers).first() {
        let joint = (&(*c).wheels)[steerer.wheel].joint;
        if !joint.is_null() {
            (*c).steering = steering_wheel((*c).steering, hands::angle(joint), SIDE);
        }
    }
}

/// `VisualUpdate`: in every frame, after the car has moved
unsafe fn go_on(c: *mut Car) {
    update_sound(c);
    if (*c).is_on {
        for i in 0..(*c).exhausts.len() {
            move_exhaust(c, i);
        }
    }
    for i in 0..(*c).lamps.len() {
        if (&(*c).lamps)[i].shines {
            place_light(c, i);
        }
    }
}

/// `shedule_Update`: a car that burns gets worse.
unsafe fn smoulder(c: *mut Car) {
    if !(*c).fire.is_lit {
        return;
    }
    let mut fuse = (*c).fire.fuse(&now(c), false);
    fuse.decide();
    if fuse.is_plain == 0 {
        hurt(c, fuse.change);
    }
    if fuse.ends != 0 {
        ((*c).fire.is_lit, (*c).fire.is_ready) = (false, false);
    }
}

/// `WheelHit` and `DoorHit`
unsafe fn take_hit(c: *mut Car, bone: u16, power: f32, is_strike: bool) {
    if let Some(i) = (&(*c).wheels).iter().position(|w| w.bone == bone) {
        hit_part(c, Part::Wheel(i), power);
    }
    if doors::springs_open(power, is_strike) {
        for i in 0..(*c).doors.len() {
            turn_door(c, i, doors::What::Open);
        }
    }
    if let Some(i) = find_door(c, bone, false) {
        hit_part(c, Part::Door(i), power);
    }
}

/// The health of the car is another. `may_burn`: after a hit, it can catch fire at once.
unsafe fn be_hurt(c: *mut Car, may_burn: bool) {
    if may_burn {
        check_fire(c);
    }
    show_damage(c);
}

/// `RestoreEffect`: when it comes into the world
unsafe fn look_hurt(c: *mut Car) {
    for level in 1..=(*c).wear.level_at(now(c).health) {
        worsen(c, level);
    }
}

/// `PHHit`: a push by a bullet or a blast. None if it is too weak
unsafe fn push_by(c: *mut Car, dir: Vec3, impulse: f32) -> Option<(Vec3, f32)> {
    push(dir, impulse, hands::gravity(), own_gravity(c))
}

/// `SetExplodeTime`: how long it burns, in milliseconds
pub(crate) unsafe fn set_fire(c: *mut Car, time: u32) {
    let health = critical_health(c);
    (*c).fire.prepare(time as f32 / 1000.0, health);
}

/// `ExplodeTime`
pub(crate) unsafe fn fire(c: *mut Car) -> u32 {
    let fire = &(*c).fire;
    if !fire.is_ready {
        return 0;
    }
    let left = if fire.is_lit { fire.time - now(c).seconds } else { fire.time };
    (left as i64 as u32).wrapping_mul(1000)
}

/// `DoorOpen` and so on. False if there is no such door on a joint
pub(crate) unsafe fn turn_found_door(c: *mut Car, bone: u16, what: doors::What) -> bool {
    let door = find_door(c, bone, true);
    if let Some(i) = door {
        turn_door(c, i, what);
    }
    door.is_some()
}

pub(crate) unsafe fn is_door(c: *mut Car, bone: u16) -> bool {
    find_door(c, bone, false).is_some()
}

/// `Use`: somebody looks at a part of the car. 0 if it is no door, 1 if the door is broken, 2 if they have done with it what they could.
unsafe fn use_door(c: *mut Car, bone: u16, pos: Vec3, dir: Vec3, is_inside: bool) -> u32 {
    let Some(i) = find_door(c, bone, true) else { return 0 };
    if painted(c, i).is_in_front(pos, dir) != is_inside {
        turn_door(c, i, doors::What::Use);
    }
    if (&(*c).doors)[i].state == doors::State::Broken {
        1
    } else {
        2
    }
}

/// `Enter`: whether somebody can get in there. `feet`: where they stand
unsafe fn lets_in(c: *mut Car, pos: Vec3, dir: Vec3, feet: Vec3) -> bool {
    let middle = pos.add(feet).mul(0.5);
    (0..(*c).doors.len()).any(|i| can_enter(c, i, pos, dir, middle))
}

/// `Exit`: whether somebody can get out through the door they look at
unsafe fn lets_out(c: *mut Car, pos: Vec3, dir: Vec3) -> bool {
    (0..(*c).doors.len()).any(|i| can_leave(c, i, pos, dir))
}

/// `ExitPosition`: by the first door
unsafe fn first_way_out(c: *mut Car) -> Vec3 {
    if (&(*c).doors).is_empty() { (*c).me.object.position() } else { way_out(c, 0) }
}

/// A light by its bone: 0 turns it off, 1 on, 2 switches it, and 3 does nothing. False if there is none
unsafe fn turn_light(c: *mut Car, bone: u16, how: u32) -> bool {
    let Some(i) = (&(*c).lamps).iter().position(|l| l.bone == bone) else { return false };
    if how < 3 {
        light(c, i, how == 1 || (how == 2 && !(&(*c).lamps)[i].shines));
    }
    true
}

/// How a door was when it was saved
unsafe fn restore_door(c: *mut Car, i: usize, state: u8, health: f32) {
    let state = doors::State::from_save(state);
    if state == doors::State::Closed {
        lock_door(c, i);
    }
    (&mut (*c).doors)[i].state = state;
    restore_part(c, Part::Door(i), health);
}

/// `SetDefaultNetState`: a car that is in no save has its doors shut.
unsafe fn lock_doors(c: *mut Car) {
    for i in 0..(*c).doors.len() {
        lock_door(c, i);
    }
}


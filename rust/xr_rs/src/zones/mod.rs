//! The zones of the game, anomalies most of all: `CCustomZone` and every kind of zone built on it. A zone waits, wakes up when something
//! comes in, strikes, pulls, throws, gathers strength and starts over; it burns, sounds, blows the wind and bends the grass meanwhile.
//!
//! An [`Anomaly`] is a thing of [`crate::whole`], and C++ reads its first fields. The rules are in [`rules`]. What it asks of the game
//! is in `src/xrGame/xr_rs_zones.h`.
//!
//! What a zone asks the game may come back here, or throw out of a script. So nothing keeps a reference to a zone while it asks, and
//! every step of a loop looks at the list again.

#![allow(clippy::missing_safety_doc)] // All of it works on zones and objects of C++.

mod felt;
pub mod restrictor;
pub mod rules;

use crate::scripts::bind::offer::{offer};
use crate::scripts::game_class::{done, functions, game_class, GameClass};
use crate::area;
use crate::camera_lists::{hide_from_player, show_player};
use crate::collide_form::{xr_rs_form_zone_contact, Form as Shape, Zone, ZoneShape};
use crate::crews::is_alive;
use crate::engine_device::data;
use crate::entities::fields::{ALifeCustomZoneFields, ALifeZoneVisualFields, MotionFields, VisualFields};
use crate::entities::made::needed_hit_kind;
use crate::environment;
use crate::game_around::focus_follows;
use crate::game_server::events::ev;
use crate::grass;
use crate::graphics::hands as models;
use crate::graphics::settings::ps_ssfx_int_grass_params_1;
use crate::handles::{kind, Colors, Light, Particles, Sound, LOOPED, ONCE};
use crate::items::bag::OUTFIT_SLOT;
use crate::items::device::is_modern;
use crate::items::owner::Owner;
use crate::items::small::Dressed;
use crate::materials::is_true;
use crate::math::color::Color;
use crate::math::scalar::{clamp, is_zero};
use crate::math::{Matrix, Sphere, Vec3, EPS_S, PI_DIV_2, PI_MUL_2};
use crate::motion::{xr_rs_animator_open, xr_rs_animator_play, xr_rs_animator_update, Animator};
use crate::mutants::powers::telekinesis::Telekinesis;
use crate::num;
use crate::object::{self, Kind as Part};
use crate::physics::hands;
use crate::physics::mover::{self, xr_rs_mover_push, Mover};
use crate::physics::objects::{Own, Updated};
use crate::physics::walker::{xr_rs_mover_falls, xr_rs_mover_ground, xr_rs_mover_limit_speed, xr_rs_mover_only_moves};
use crate::reactions::bone_effects;
use crate::reactions::effects::FOREVER;
use crate::rules::ffi::exports;
use crate::scripts::calls::Function;
use crate::senses::{Touch, Touching};
use crate::things;
use crate::view_effects::ffi::StrengthOf;
use crate::view_effects::parts::{Change, Nearby};
use crate::weather_config::Section;
use crate::hit::Blow;
use crate::whole::{self, everybody, Deed, Me, What, Whole};
use core::ffi::{c_char, c_void, CStr};
use core::mem::take;
use core::ptr::null_mut;
use restrictor::Restrictor;
use rules::*;
use std::ffi::CString;

/// `SMALL_OBJECT_RADIUS`
const SMALL: f32 = 0.6;
/// Less than this is no hit.
const LEAST_POWER: f32 = 0.01;
/// From here on a zone is only updated now and then.
const FAR: f32 = 100.0;
/// How long a campfire takes to light or to go out, in milliseconds
const LIGHTING: u32 = 3000;
/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;

/// `XrRsAnomaly::Kind`, in the order of [`whole::Kind`]
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Does nothing by itself
    Plain,
    /// Pulls people and things, and throws them
    Mincer,
    Mosquito,
    /// Flies along a path
    Torrid,
    Campfire,
    Ameba,
    Hairs,
    Radioactive,
    NoGravity,
}

impl Kind {
    fn of(kind: whole::Kind) -> Kind {
        const ALL: [Kind; 9] = [
            Kind::Plain,
            Kind::Mincer,
            Kind::Mosquito,
            Kind::Torrid,
            Kind::Campfire,
            Kind::Ameba,
            Kind::Hairs,
            Kind::Radioactive,
            Kind::NoGravity,
        ];
        ALL[kind as usize - whole::Kind::Zone as usize]
    }
    /// `CMosquitoBald`
    fn stings(self) -> bool {
        matches!(self, Kind::Mosquito | Kind::Torrid | Kind::Campfire)
    }
    /// `CVisualZone`: has a model
    fn is_seen(self) -> bool {
        matches!(self, Kind::Ameba | Kind::Hairs)
    }
}

/// Something in a zone, as the game says it. It may be on its way out of the world.
type Object = *mut c_void;

/// What there is to know about an object
#[derive(Clone, Copy, Default)]
struct Thing {
    place: Vec3,
    radius: f32,
    mass: f32,
    /// Bits of [`is`]
    is: u32,
    id: u16,
}

mod is {
    /// `CPhysicsShellHolder`, and whether it has a shell
    pub const HOLDER: u32 = 1;
    pub const SHELL: u32 = 2;
    /// `CEntityAlive`, and whether it is alive
    pub const CREATURE: u32 = 4;
    pub const ALIVE: u32 = 8;
    pub const PLAYER: u32 = 16;
    pub const ARTEFACT: u32 = 32;
    pub const BOLT: u32 = 64;
    /// `CParticlesPlayer`
    pub const EFFECTS: u32 = 128;
    /// `getDestroy`
    pub const GONE: u32 = 256;
    /// This computer moves it.
    pub const LOCAL: u32 = 512;
}

impl Thing {
    fn is(&self, what: u32) -> bool {
        self.is & what != 0
    }
    fn is_small(&self) -> bool {
        self.radius < SMALL
    }
}

/// Where a zone is
struct Form {
    place: Matrix,
    /// In its own space, as its shapes
    sphere: Sphere,
    shapes: *const [ZoneShape],
}

impl Form {
    fn at(&self) -> Vec3 {
        self.place.c
    }
    /// The middle of its sphere
    fn center(&self) -> Vec3 {
        self.place.transform_tiny(self.sphere.p)
    }
    /// They stay as long as the zone is in the level.
    unsafe fn shapes(&self) -> &[ZoneShape] {
        &*self.shapes
    }
}

#[derive(Default)]
struct Now {
    time: u32,
    seconds: f32,
    passed: u32,
    frame: u32,
    /// The level is only being loaded.
    is_loading: bool,
    /// The renderer can light campfires.
    can_light: bool,
    /// `Level().CurrentEntity()`
    entity: Option<object::Object>,
    /// `Level().CurrentControlEntity()`: there is none before the player spawns.
    player: Option<Vec3>,
    /// How far away grass bends
    grass_distance: f32,
}

/// Which particles
#[derive(Clone, Copy)]
enum Name {
    Idle,
    Blowout,
    Accumulate,
    Awake,
    EnterSmall,
    EnterBig,
    HitSmall,
    HitBig,
    OnSmall,
    OnBig,
    Bolt,
    LiftSmall,
    LiftBig,
    Torn,
    Lighting,
    Out,
}
const NAMES: usize = 16;

/// Which of its sounds
#[derive(Clone, Copy)]
enum Noise {
    Idle,
    Awake,
    Accumulate,
    Blowout,
    Hit,
    Enter,
    Out,
}
const NOISES: usize = 7;

/// Which of its lights
#[derive(Clone, Copy)]
enum Lamp {
    Idle,
    Flash,
}

/// Which of its particles that stay
#[derive(Clone, Copy)]
enum Glow {
    Idle,
    Lighting,
    Out,
}


    /// Zones feel such a thing at all.
/// How the light of a zone is made
#[derive(Clone, Copy, Default)]
struct Beam {
    /// See [`Light::set_volume`].
    volume: Option<Vec3>,
    has_shadow: bool,
}

/// `SZoneObjectInfo`: something in the zone
struct Inside {
    object: Object,
    is_small: bool,
    /// When it came in
    was_alive: bool,
    is_ignored: bool,
    time: u32,
    /// `f_time_affected`: until when it has had its radiation
    done: f32,
}

/// What a config says about a zone
#[derive(Default)]
struct Settings {
    /// `disable_time` and so on: after how long the zone loses interest in what is not alive, -1 for never
    bored: i32,
    bored_of_small: i32,
    undressed: i32,
    impulse: f32,
    ignores_dead: bool,
    ignores_small: bool,
    ignores_artefacts: bool,
    awaking: i32,
    blowout: i32,
    accumulate: i32,

    grass: Grass,

    strikes_once: bool,
    keeps_dressed: bool,
    has_bolt: bool,
    /// When a blowout shows, flashes, sounds and strikes
    burst_at: u32,
    flash_at: u32,
    sound_at: u32,
    strike_at: u32,
    has_wind: bool,
    wind: Wind,
    hides_idle: bool,

    has_flash: bool,
    flash_color: [f32; 3],
    flash_range: f32,
    flash_time: f32,
    flash_height: f32,
    has_light: bool,
    light_range: f32,
    light_height: f32,
    light: Beam,
    lights_old_renderer: bool,

    has_second_hit: bool,
    second_power: f32,
    focuses: bool,

    /// `CVisualZone`: when its model strikes and rests again
    model_from: u32,
    model_to: u32,
    /// `CAmebaZone`, `CHairsZone`
    speed_limit: f32,
    least_speed: f32,
    /// `CBaseGraviZone`
    lift_force: f32,
    pull_alive: f32,
    throw_part: f32,
    throw_part_player: f32,
    lift_height: f32,
    lift_time: u32,
    lift_pause: u32,
}

/// How it bends grass. The kinds of movement are -1 for none.
#[derive(Default)]
struct Grass {
    idle: i8,
    idle_strength: f32,
    idle_radius: f32,
    idle_speed: f32,
    active: i8,
    active_speed: f32,
    active_strength: f32,
    /// How long a blowout moves it, -1 to go by the state
    time: i32,
    blows: bool,
    blow_speed: f32,
    blow_radius: f32,
}

/// A zone
#[repr(C)]
pub struct Anomaly {
    restrictor: Box<Restrictor>,
    me: Me,
    kind: Kind,
    /// `m_eZoneState`, `m_iStateTime`, `m_iPreviousStateTime`
    state: State,
    time: i32,
    before: i32,
    strength: Strength,
    /// `m_eHitTypeBlowout`
    hit_kind: u32,
    anomaly_kind: u32,
    weapon_kind: u32,
    /// `m_fDistanceToCurEntity`
    distance: f32,

    /// `m_owner_id`: who gets the blame, or all bits set
    owner: u32,
    has_timetable: bool,
    timetable: Timetable,
    /// `eZoneIsActive`: something in it counts.
    is_busy: bool,
    is_fast: bool,
    always_fast: bool,
    names: [Option<CString>; NAMES],
    sounds: [Option<Sound>; NOISES],
    glows: [Option<Particles>; 3],
    lights: [Option<Light>; 2],
    /// How they flicker
    colors: [Option<Colors>; 2],
    shines: [bool; 2],
    is_windy: bool,
    wind_before: f32,
    flash_end: f32,
    /// `m_dwAffectFrameNum`
    struck_in: u32,
    moved_from: Vec3,
    moved_at: u32,
    grass_until: f32,
    /// Its place in the list of what bends grass, 0 for none
    grass: u8,
    grass_frame: u32,

    /// `m_bLastBlowoutUpdate`
    had_last_update: bool,
    /// `m_dwTeleTime`
    lift_clock: u32,
    /// What the meat grinder whirls around
    lifts: Option<Box<Telekinesis>>,
    /// `CZoneCampfire`: whether it is lit, and when that is done, 0 if nothing is going on
    is_lit: bool,
    lit_at: u32,
    /// `CVisualZone`: how its model waits and strikes
    motions: [CString; 2],
    picture: Picture,
    /// `CTorridZone`: how it flies
    flight: Option<Box<Animator>>,
    /// `CAmebaZone`: whether it is told of every step of the physics
    steps: Updated,

    /// What it touches, whether that counts or not
    touched: Touching,
    inside: Vec<Inside>,
    set: Settings,
}

/// `CZoneEffector`: what the player sees in front of him near a zone
#[derive(Default)]
struct Picture {
    name: Option<CString>,
    how: Nearby,
    is_shown: bool,
    /// Who sees it
    by: Option<object::Object>,
}

/// Of those where nobody walks fast
static LISTENS: Own = Own { tune: |z| unsafe { slow_down(z.cast()) }, update: |_| {}, forget: |_, _| {} };

/// What a meat grinder holds in the air
unsafe fn lifts<'a>(z: *mut Anomaly) -> &'a Telekinesis {
    (*(&raw const (*z).lifts)).as_deref().expect("only a meat grinder lifts things")
}

unsafe fn object_of(object: Object) -> object::Object {
    object::Object::new(object).unwrap_unchecked()
}

unsafe fn now() -> Now {
    let data = data();
    let time = &(*data).time;
    Now {
        time: time.global_ms,
        seconds: time.global,
        passed: time.delta_ms,
        frame: (*data).frame,
        is_loading: (*data).hidden_left != 0,
        can_light: is_modern(),
        entity: things::owner(),
        player: things::controlled().map(|player| player.position()),
        grass_distance: ps_ssfx_int_grass_params_1.get()[3],
    }
}

unsafe fn form(z: *mut Anomaly) -> Form {
    let object = (*z).me.object;
    // None: it is leaving the world.
    let (sphere, shapes) = match Shape::of(object.shape()) {
        Some(form) => (form.sphere(), form.zone_shapes()),
        None => (Sphere::default(), &[][..]),
    };
    Form { place: object.place(), sphere, shapes }
}

unsafe fn look(object: Object) -> Thing {
    let object = object_of(object);
    let is_holder = object.is(Part::PhysicsShellHolder);
    let is_creature = object.is(Part::EntityAlive);
    let bits = [
        (is::HOLDER, is_holder),
        (is::SHELL, is_holder && object.body().is_some()),
        (is::CREATURE, is_creature),
        (is::ALIVE, is_creature && is_alive(object)),
        (is::PLAYER, object.is(Part::Actor)),
        (is::ARTEFACT, object.is(Part::Artefact)),
        (is::BOLT, crate::items::missile::is_bolt(object)),
        (is::EFFECTS, object.is(Part::PhysicsShellHolder)),
        (is::GONE, object.goes()),
        (is::LOCAL, object.is_local()),
    ];
    let is = bits.iter().filter(|bit| bit.1).fold(0, |all, bit| all | bit.0);
    Thing { place: object.position(), radius: object.bounds_now().r, mass: object.mass(), is, id: object.id() }
}

/// `PHGetLinearVell`: how fast something is that can have a body
pub(crate) unsafe fn speed_of(object: object::Object) -> Vec3 {
    crate::game_object::body::how_fast(object)
}

/// Every object in a zone, one after the other. What is done with one may change the list.
unsafe fn each(z: *mut Anomaly, mut work: impl FnMut(usize, Object)) {
    let mut i = 0;
    while let Some(inside) = (&(*z).inside).get(i) {
        let object = inside.object;
        work(i, object);
        i += 1;
    }
}

/// `CLAItem::CalculateBGR` as a colour, `scale` times as bright
fn bright(color: u32, scale: f32) -> Color {
    let part = |shift: u32| ((color >> shift) & 0xff) as f32 / 255.0 * scale;
    Color::new(part(0), part(8), part(16), 1.0)
}

// ---- its config --------------------------------------------------------------------------

fn int(from: &Section, key: &CStr) -> i32 {
    num::atoi(from.text(key))
}

fn yes(from: &Section, key: &CStr) -> bool {
    is_true(from.text(key))
}

fn has(from: &Section, key: &CStr) -> bool {
    from.ask_text(key, false).is_some()
}

fn yes_if(from: &Section, key: &CStr) -> bool {
    from.ask_text(key, false).is_some_and(|text| is_true(text.to_bytes()))
}

impl Grass {
    fn read(from: &Section) -> Grass {
        let kind = |key| from.ask_text(key, false).map_or(-1, |text| num::atoi(text.to_bytes()) as i8);
        let number = |key, default| from.float_if(key).unwrap_or(default);
        Grass {
            idle: kind(c"bend_grass_idle_anim"),
            idle_strength: number(c"bend_grass_idle_str", 1.0),
            idle_radius: number(c"bend_grass_idle_radius", 1.0),
            idle_speed: number(c"bend_grass_idle_speed", 1.0),
            active: kind(c"bend_grass_whenactive_anim"),
            active_speed: number(c"bend_grass_whenactive_speed", -1.0),
            active_strength: number(c"bend_grass_whenactive_str", -1.0),
            time: from.ask_text(c"bend_grass_blowout_duration", false).map_or(-1, |text| num::atoi(text.to_bytes())),
            blows: yes_if(from, c"bend_grass_blowout"),
            // the C++ left these two as they were in memory
            blow_speed: number(c"bend_grass_blowout_speed", 1.0),
            blow_radius: number(c"bend_grass_blowout_radius", 1.0),
        }
    }
}

impl Settings {
    fn read(from: &Section, kind: Kind) -> Settings {
        let blowout = int(from, c"blowout_time");
        // not later than the blowout ends
        let moment = |key| from.ask_text(key, false).map_or(0, |text| num::atoi(text.to_bytes()).min(blowout) as u32);
        let mut s = Settings {
            bored: int(from, c"disable_time"),
            bored_of_small: int(from, c"disable_time_small"),
            undressed: int(from, c"disable_idle_time"),
            impulse: from.float(c"hit_impulse_scale"),
            ignores_dead: yes(from, c"ignore_nonalive"),
            ignores_small: yes(from, c"ignore_small"),
            ignores_artefacts: yes(from, c"ignore_artefacts"),
            awaking: int(from, c"awaking_time"),
            blowout,
            accumulate: int(from, c"accamulate_time"),
            grass: Grass::read(from),
            strikes_once: yes_if(from, c"blowout_once"),
            keeps_dressed: yes_if(from, c"idle_particles_dont_stop"),
            burst_at: moment(c"blowout_particles_time"),
            flash_at: moment(c"blowout_light_time"),
            sound_at: moment(c"blowout_sound_time"),
            strike_at: moment(c"blowout_explosion_time"),
            has_wind: yes(from, c"blowout_wind"),
            hides_idle: yes_if(from, c"blowout_disable_idle"),
            has_flash: yes(from, c"blowout_light"),
            has_light: yes(from, c"idle_light"),
            has_second_hit: yes_if(from, c"use_secondary_hit"),
            focuses: yes(from, c"pick_dof_effector"),
            ..Default::default()
        };
        if s.has_wind {
            let end = int(from, c"blowout_wind_time_end");
            s.wind = Wind {
                start: int(from, c"blowout_wind_time_start") as u32,
                peak: int(from, c"blowout_wind_time_peak") as u32,
                end: (if end < blowout { blowout - 1 } else { end }) as u32, // as in C++
                max: from.float(c"blowout_wind_power"),
            };
        }
        if s.has_flash {
            num::scan_floats(from.text(c"light_color"), &mut s.flash_color);
            s.flash_range = from.float(c"light_range");
            s.flash_time = from.float(c"light_time");
            s.flash_height = from.float(c"light_height");
        }
        if s.has_light {
            let half = |key| from.float_if(key).unwrap_or(0.5);
            s.light_range = from.float(c"idle_light_range");
            s.light_height = from.float(c"idle_light_height");
            let is_volumetric = yes(from, c"idle_light_volumetric");
            s.light = Beam {
                volume: is_volumetric.then(|| {
                    let [quality, intensity, distance] =
                        [c"idle_light_volumetric_quality", c"idle_light_volumetric_intensity", c"idle_light_volumetric_distance"].map(half);
                    Vec3::new(quality, intensity, distance)
                }),
                has_shadow: yes(from, c"idle_light_shadow"),
            };
            s.lights_old_renderer = yes(from, c"idle_light_r1");
        }
        if s.has_second_hit {
            s.second_power = from.float(c"secondary_hit_power");
        }
        if kind.is_seen() {
            s.model_from = int(from, c"attack_animation_start") as u32;
            s.model_to = int(from, c"attack_animation_end") as u32;
        }
        match kind {
            Kind::Ameba => s.speed_limit = from.float(c"max_velocity_in_zone"),
            Kind::Hairs => s.least_speed = from.float(c"min_speed_to_react"),
            _ => {}
        }
        if kind == Kind::Mincer {
            s.lift_force = from.float(c"throw_in_impulse");
            s.pull_alive = from.float(c"throw_in_impulse_alive");
            s.throw_part = from.float(c"blowout_radius_percent");
            s.throw_part_player = from.float(c"actor_blowout_radius_percent");
            s.lift_height = from.float(c"tele_height");
            s.lift_time = int(from, c"time_to_tele") as u32;
            s.lift_pause = int(from, c"tele_pause") as u32;
        }
        s
    }
}

/// `Load`
unsafe fn load(z: *mut Anomaly, from: &Section) {
    (*z).set = Settings::read(from, (*z).kind);
    let kind = (*z).kind;
    let names = &mut (*z).names;
    let mut name = |to: Name, key: &CStr, needed: bool| names[to as usize] = from.ask_name(key, needed).map(CStr::to_owned);
    for (to, key) in [
        (Name::Idle, c"idle_particles"),
        (Name::Blowout, c"blowout_particles"),
        (Name::Accumulate, c"accum_particles"),
        (Name::Awake, c"awake_particles"),
        (Name::EnterSmall, c"entrance_small_particles"),
        (Name::EnterBig, c"entrance_big_particles"),
        (Name::HitSmall, c"hit_small_particles"),
        (Name::HitBig, c"hit_big_particles"),
        (Name::Bolt, c"bolt_entrance_particles"),
    ] {
        name(to, key, false);
    }
    // the C++ mixed up what it looks for, and stops if there is only one of the two
    for (to, if_there, key) in
        [(Name::OnBig, c"idle_small_particles", c"idle_big_particles"), (Name::OnSmall, c"idle_big_particles", c"idle_small_particles")]
    {
        if has(from, if_there) {
            name(to, key, true);
        }
    }
    let kinds_own: &[(Name, &CStr)] = match kind {
        Kind::Mincer => {
            &[(Name::LiftBig, c"tele_particles_big"), (Name::LiftSmall, c"tele_particles_small"), (Name::Torn, c"torn_particles")]
        }
        Kind::Campfire => &[(Name::Lighting, c"enabling_particles"), (Name::Out, c"disabled_particles")],
        _ => &[],
    };
    for &(to, key) in kinds_own {
        name(to, key, false);
    }
    (*z).set.has_bolt = text(z, Name::Bolt) == Text::Some;

    for (to, key) in [
        (Noise::Idle, c"idle_sound"),
        (Noise::Accumulate, c"accum_sound"),
        (Noise::Awake, c"awake_sound"),
        (Noise::Blowout, c"blowout_sound"),
        (Noise::Hit, c"hit_sound"),
        (Noise::Enter, c"entrance_sound"),
        (Noise::Out, c"disabled_sound"),
    ] {
        if !matches!(to, Noise::Out) || kind == Kind::Campfire {
            (&mut (*z).sounds)[to as usize] = from.ask_name(key, false).map(|name| Sound::new(name));
        }
    }
    let colors = |name: Option<&CStr>| name.and_then(|name| Colors::find(name));
    (*z).colors = [
        colors(if (*z).set.has_light { from.ask_name(c"idle_light_anim", true) } else { None }),
        colors(if (*z).set.has_flash { from.ask_name(c"blowout_light_anim", false) } else { None }),
    ];
    (*z).hit_kind = needed_hit_kind(&from.ask_text(c"hit_type", true).unwrap_or_default());
    (*z).strength.reach = from.float(c"effective_radius");
    if let Some(section) = from.ask_text(c"postprocess", false) {
        let from = from.other(section);
        (*z).picture.name = from.ask_name(c"pp_eff_name", true).map(CStr::to_owned);
        ((*z).picture.how.near, (*z).picture.how.far) = (from.float(c"radius_min"), from.float(c"radius_max"));
    }
    (*z).anomaly_kind = int(from, c"ef_anomaly_type") as u32;
    (*z).weapon_kind = int(from, c"ef_weapon_type") as u32;
}

// ---- what is to be seen and heard of it --------------------------------------------------

/// What is there of a name
#[derive(Clone, Copy, PartialEq, Eq)]
enum Text {
    None,
    Empty,
    Some,
}

unsafe fn text(z: *mut Anomaly, name: Name) -> Text {
    match &(&(*z).names)[name as usize] {
        None => Text::None,
        Some(text) if text.is_empty() => Text::Empty,
        Some(_) => Text::Some,
    }
}

/// The name for a small or a large thing, if there is any
unsafe fn sized(z: *mut Anomaly, thing: &Thing, small: Name, big: Name) -> Option<Name> {
    let name = if thing.is_small() { small } else { big };
    (text(z, name) != Text::None).then_some(name)
}

/// Particles that play once
unsafe fn burst_at(z: *mut Anomaly, name: Name, place: &Matrix, speed: &Vec3) {
    if let Some(name) = &(&(*z).names)[name as usize] {
        Particles::burst(name, (*z).me.object.address(), place, speed);
    }
}

unsafe fn burst(z: *mut Anomaly, name: Name) {
    burst_at(z, name, &form(z).place, &Vec3::ZERO);
}

unsafe fn end_glow(z: *mut Anomaly, which: Glow) {
    if let Some(glow) = (&mut (*z).glows)[which as usize].take() {
        glow.stop();
    }
}

unsafe fn glow(z: *mut Anomaly, which: Glow, name: Name) {
    let Some(name) = &(&(*z).names)[name as usize] else { return };
    let glow = Particles::new(name, false);
    glow.mask((*z).me.object.address());
    glow.move_to(&form(z).place, &Vec3::ZERO);
    glow.play();
    // as in C++: what is there already goes on, but not with the mask of the zone
    if let Some(old) = (&mut (*z).glows)[which as usize].replace(glow) {
        old.mask(null_mut());
        old.leave();
    }
}

unsafe fn play(z: *mut Anomaly, which: Noise, at: &Vec3, flags: u32) {
    if let Some(sound) = &(&(*z).sounds)[which as usize] {
        sound.play_at(at, flags);
    }
}

unsafe fn plays(z: *mut Anomaly, which: Noise) -> bool {
    (&(*z).sounds)[which as usize].as_ref().is_some_and(Sound::plays)
}

unsafe fn stop(z: *mut Anomaly, which: Noise) {
    if let Some(sound) = &(&(*z).sounds)[which as usize] {
        sound.stop();
    }
}

unsafe fn shine(z: *mut Anomaly, which: Lamp, on: bool) {
    if let Some(light) = &(&(*z).lights)[which as usize] {
        (&mut (*z).shines)[which as usize] = on;
        light.shine(on);
    }
}

unsafe fn put_light(z: *mut Anomaly, which: Lamp, height: f32) {
    if let Some(light) = &(&(*z).lights)[which as usize] {
        let mut at = form(z).at();
        at.y += height;
        light.move_to(&at);
    }
}

/// How far a campfire is with being lit or put out: from 0 to 1, and None if nothing is going on
unsafe fn turning(z: *mut Anomaly, time: u32) -> Option<f32> {
    let left = (*z).lit_at.wrapping_sub(time);
    let k = left as f32 / LIGHTING as f32;
    ((*z).lit_at > time).then_some(if (*z).is_lit { 1.0 - k } else { k })
}

/// `PlayIdleParticles`
unsafe fn show_idle(z: *mut Anomaly, with_light: bool) {
    let is_fire = (*z).kind == Kind::Campfire;
    if is_fire && (*z).lit_at != 0 && (*z).lit_at.wrapping_sub(now().time) >= LIGHTING - 2000 {
        return;
    }
    if (*z).is_fast {
        if !plays(z, Noise::Idle) {
            play(z, Noise::Idle, &form(z).at(), LOOPED);
        }
        if (&(*z).glows)[Glow::Idle as usize].is_none() {
            glow(z, Glow::Idle, Name::Idle);
        }
        if with_light {
            light_up(z);
        }
    }
    if is_fire {
        end_glow(z, Glow::Lighting);
    }
}

/// `StopIdleParticles`
unsafe fn hide_idle(z: *mut Anomaly, with_light: bool) {
    if (*z).kind == Kind::Campfire && (*z).lit_at != 0 && (*z).lit_at.wrapping_sub(now().time) >= LIGHTING - 500 {
        return;
    }
    stop(z, Noise::Idle);
    end_glow(z, Glow::Idle);
    if with_light {
        shine(z, Lamp::Idle, false);
    }
}

/// `StartIdleLight`
unsafe fn light_up(z: *mut Anomaly) {
    let Some(light) = &(&(*z).lights)[Lamp::Idle as usize] else { return };
    if (*z).is_fast {
        light.set_range((*z).set.light_range);
        put_light(z, Lamp::Idle, (*z).set.light_height);
        shine(z, Lamp::Idle, true);
    }
}

/// The light of a zone flickers. `scale`: how bright it is
unsafe fn flicker(z: *mut Anomaly, scale: f32) {
    let Some(light) = &(&(*z).lights)[Lamp::Idle as usize] else { return };
    let range = (*z).set.light_range + 0.25 * everybody().random().rand_f_range(-1.0, 1.0);
    light.set_range(range * scale);
    // without colors to change to, the C++ crashed
    if let Some(colors) = (&(*z).colors)[Lamp::Idle as usize] {
        light.set_color(&bright(colors.at(now().seconds), scale));
    }
}

/// `UpdateBlowoutLight`
unsafe fn update_flash(z: *mut Anomaly) {
    if !(*z).is_fast {
        return;
    }
    let Some(scale) = flash(now().time, (*z).flash_end, (*z).set.flash_time) else {
        (*z).flash_end = 0.0;
        return shine(z, Lamp::Flash, false);
    };
    let Some(light) = &(&(*z).lights)[Lamp::Flash as usize] else { return };
    let color = match (&(*z).colors)[Lamp::Flash as usize] {
        Some(colors) => bright(colors.at(now().seconds), 1.0),
        None => {
            let [r, g, b] = (*z).set.flash_color.map(|c| c * scale);
            Color::new(r, g, b, 1.0)
        }
    };
    light.set_color(&color);
    light.set_range((*z).set.flash_range * scale);
    put_light(z, Lamp::Flash, (*z).set.flash_height);
}

/// `StartBlowoutLight`
unsafe fn start_flash(z: *mut Anomaly) {
    let length = (*z).set.flash_time;
    let Some(light) = &(&(*z).lights)[Lamp::Flash as usize] else { return };
    if !(*z).is_fast || length <= 0.0 {
        return;
    }
    (*z).flash_end = now().time as f32 + length * 1000.0;
    let [r, g, b] = (*z).set.flash_color;
    light.set_color(&Color::new(r, g, b, 1.0));
    light.set_range((*z).set.flash_range);
    put_light(z, Lamp::Flash, (*z).set.flash_height);
    shine(z, Lamp::Flash, true);
}

/// `PlayAccumParticles`, `PlayAwakingParticles`
unsafe fn announce(z: *mut Anomaly, name: Name, sound: Noise) {
    if !(*z).is_fast {
        return;
    }
    if text(z, name) == Text::Some {
        burst(z, name);
    }
    play(z, sound, &form(z).at(), ONCE);
}

/// `PlayHitParticles`
unsafe fn show_hit(z: *mut Anomaly, object: Object) {
    if !(*z).is_fast {
        return;
    }
    let thing = look(object);
    play(z, Noise::Hit, &thing.place, ONCE);
    let Some(name) = sized(z, &thing, Name::HitSmall, Name::HitBig) else { return };
    if text(z, name) == Text::Some && thing.is(is::EFFECTS) {
        if let Some(bone) = bone_effects::some_bone(object_of(object)) {
            put_on(z, object, name, bone);
        }
    }
}

/// `PlayEntranceParticles`
unsafe fn show_entrance(z: *mut Anomaly, object: Object) {
    if !(*z).is_fast {
        return;
    }
    let thing = look(object);
    play(z, Noise::Enter, &thing.place, ONCE);
    let Some(name) = sized(z, &thing, Name::EnterSmall, Name::EnterBig) else { return };
    let speed = if thing.is(is::HOLDER) { speed_of(object_of(object)) } else { Vec3::ZERO };
    if thing.is(is::EFFECTS) {
        if let Some(bone) = bone_effects::some_bone(object_of(object)) {
            let dir = if is_zero(speed.magnitude(), EPS_S) { Vec3::new(0.0, 1.0, 0.0) } else { speed.normalize() };
            let mut place = Matrix::IDENTITY;
            bone_effects::xr_rs_effect_on_bone(object, bone, &dir, &Vec3::ZERO, &mut place);
            burst_at(z, name, &place, &speed);
        }
    }
    if (*z).set.has_bolt && thing.is(is::BOLT) {
        show_bolt(z);
    }
}

/// `PlayBoltEntranceParticles`: all over the spheres of the zone
unsafe fn show_bolt(z: *mut Anomaly) {
    let form = form(z);
    let random = everybody().random();
    for shape in form.shapes() {
        let Some(Zone::Sphere(&Sphere { p, r })) = shape.get() else { continue };
        let middle = form.place.transform_tiny(p);
        let count = 10.0 * r;
        let turn = PI_MUL_2 / count * (2.0 * r);
        let rise = PI_DIV_2 / count;
        let mut i = 0.0;
        while i < count {
            // in the order of the C++, whose compilers take the last argument first
            let up = random.rand_f_range(rise / 2.0, rise) * i;
            let round = random.rand_f_range(turn / 2.0, turn) * i;
            let speed = Vec3::from_hp(round, up).mul(r);
            let k = speed.normalize();
            let (j, right) = k.orthonormal_basis();
            burst_at(z, Name::Bolt, &Matrix::from_axes(right, j, k, middle.add(speed)), &speed);
            i += 1.0;
        }
    }
}

/// Particles on an object: on all of it, or on a bone
unsafe fn put_on(z: *mut Anomaly, object: Object, name: Name, bone: u16) {
    if let Some(name) = &(&(*z).names)[name as usize] {
        bone_effects::show(object_of(object), name, bone, (*z).me.object.id(), FOREVER);
    }
}

unsafe fn take_off(z: *mut Anomaly, object: Object, name: Name) {
    if let Some(name) = &(&(*z).names)[name as usize] {
        bone_effects::hide(object_of(object), name);
    }
}

/// `PlayObjectIdleParticles`
unsafe fn dress(z: *mut Anomaly, object: Object) {
    let thing = look(object);
    if !thing.is(is::EFFECTS) {
        return;
    }
    let Some(name) = sized(z, &thing, Name::OnSmall, Name::OnBig) else { return };
    take_off(z, object, name);
    put_on(z, object, name, NO_BONE);
    if (*z).state == State::Disabled {
        take_off(z, object, name);
    }
}

/// `StopObjectIdleParticles`
unsafe fn undress(z: *mut Anomaly, object: Object) {
    let thing = look(object);
    if (*z).set.keeps_dressed && !thing.is(is::PLAYER) || !thing.is(is::EFFECTS) {
        return;
    }
    if !(&(*z).inside).iter().any(|i| i.object == object) {
        return;
    }
    if let Some(name) = sized(z, &thing, Name::OnSmall, Name::OnBig) {
        take_off(z, object, name);
    }
}

// ---- wind and grass ----------------------------------------------------------------------

unsafe fn start_wind(z: *mut Anomaly) {
    if !Wind::is_far((*z).distance, form(z).sphere.r) {
        (*z).is_windy = true;
        let wind = environment::wind();
        (*z).wind_before = *wind;
        *wind = clamp(*wind, 0.0, 1.0);
    }
}

unsafe fn stop_wind(z: *mut Anomaly) {
    if take(&mut (*z).is_windy) {
        *environment::wind() = (*z).wind_before;
    }
}

unsafe fn update_wind(z: *mut Anomaly) {
    if !(*z).is_windy {
        return;
    }
    let is_far = Wind::is_far((*z).distance, form(z).sphere.r);
    match (*z).set.wind.strength((*z).time as u32, (*z).wind_before) {
        Some(strength) if !is_far => *environment::wind() = strength,
        _ => stop_wind(z),
    }
}

/// Its place in what bends the grass
struct Bend {
    owner: *mut u16,
    kind: *mut i8,
    at: *mut grass::Loose,
    strength: *mut f32,
    speed: *mut f32,
}

unsafe fn bend(z: *mut Anomaly) -> Bend {
    let (all, i) = (grass::xr_rs_grass(), usize::from((*z).grass));
    Bend {
        owner: &raw mut (*all).object[i],
        kind: &raw mut (*all).kind[i],
        at: &raw mut (*all).at[i],
        strength: &raw mut (*all).strength_goal[i],
        speed: &raw mut (*all).speed[i],
    }
}

unsafe fn leave_grass(z: *mut Anomaly) {
    (*grass::xr_rs_grass()).remove(&mut (*z).grass);
}

/// `GrassZoneUpdate`
unsafe fn bend_grass(z: *mut Anomaly) {
    let time = now().time;
    let set = &(*z).set.grass;
    if set.idle == -1 && set.active == -1 {
        return;
    }
    let is_active = if set.time <= -1 { (*z).state != State::Idle } else { (*z).grass_until > time as f32 };
    let kind = if is_active && set.active > -1 { set.active } else { set.idle };
    if kind > 0 || (*z).grass > 0 && *bend(z).kind > 0 {
        let me = (*z).me.object;
        grass::xr_rs_grass_follow(me.id(), &mut (*z).grass, &mut (*z).grass_frame, &me.position(), set.idle_radius, 0.0, false);
    } else {
        leave_grass(z);
    }
    if (*z).grass == 0 {
        return;
    }
    let bend = bend(z);
    let passed = (*z).me.now().1;
    let approach = |value: *mut f32, goal: f32, speed: f32, eases: bool| *value = grass_step(*value, goal, speed * passed, eases);
    if *bend.kind != kind {
        // first it has to stand still
        approach(bend.strength, 0.0, 7.5, false);
        if *bend.strength <= 0.05 {
            *bend.kind = kind;
        }
    } else if is_active {
        if set.active_speed >= 0.0 {
            approach(bend.speed, set.active_speed, 10.0, true);
        }
        if set.active_strength >= 0.0 {
            approach(bend.strength, set.active_strength, 10.0, true);
        }
    } else {
        approach(bend.speed, set.idle_speed, 10.0, true);
        approach(bend.strength, set.idle_strength, 10.0, true);
    }
}

/// `GrassBenderToValue`: a step closer to `goal`, and in the end exactly there.
fn grass_step(value: f32, goal: f32, step: f32, eases: bool) -> f32 {
    let left = (value - goal).abs();
    let step = if eases { step * left.min(0.5) } else { step };
    if left - step <= 0.0 {
        goal
    } else if value < goal {
        value + step
    } else {
        value - step
    }
}

/// The player is too far away to see the grass move.
unsafe fn let_grass_rest(z: *mut Anomaly) {
    if (*z).grass == 0 {
        return;
    }
    let bend = bend(z);
    if *bend.owner != (*z).me.object.id() {
        (*z).grass = 0;
        return;
    }
    *bend.strength = grass_step(*bend.strength, 0.0, 4.0 * (*z).me.now().1, false);
    if *bend.strength == 0.0 {
        leave_grass(z);
    }
}

// ---- what it does to things --------------------------------------------------------------

/// `CreateHit`
unsafe fn hit(z: *mut Anomaly, to: u16, dir: Vec3, power: f32, bone: u16, impulse: f32, kind: u32) {
    let me = (*z).me;
    let from = if (*z).owner != u32::MAX { (*z).owner as u16 } else { me.object.id() };
    whole::send_hit(to, &Blow { who_id: from, weapon_id: me.object.id(), dir, power, bone, impulse, kind, ..Blow::NONE });
}

/// Not a unit vector yet
fn some_dir() -> Vec3 {
    let random = everybody().random();
    // in the order of the C++, whose compilers take the last argument first
    let ahead = random.rand_f_range(-0.5, 0.5);
    let up = random.rand_f_range(0.0, 1.0);
    let side = random.rand_f_range(-0.5, 0.5);
    Vec3::new(side, up, ahead)
}

/// `Strike`: a hit, if it is strong enough
unsafe fn strike(z: *mut Anomaly, object: Object, thing: &Thing, dir: Vec3, distance: f32, radius: f32) {
    let power = (*z).strength.power(distance, radius);
    if power > LEAST_POWER {
        let impulse = (*z).set.impulse * power * thing.mass;
        hit(z, thing.id, dir, power, 0, impulse, (*z).hit_kind);
        show_hit(z, object);
    }
}

/// `Affect`
unsafe fn affect(z: *mut Anomaly, i: usize, object: Object) {
    let kind = (*z).kind;
    if matches!(kind, Kind::Plain | Kind::NoGravity) {
        return;
    }
    let thing = look(object);
    let form = form(z);
    if kind == Kind::Radioactive {
        // of many shapes, only the first counts, and only if it is a sphere
        let radius = match form.shapes() {
            [_] => form.sphere.r,
            [first, ..] => match first.get() {
                Some(Zone::Sphere(s)) => s.r,
                _ => 0.0,
            },
            [] => return,
        };
        let power = (*z).strength.power(thing.place.distance_to(form.center()), radius);
        let (hits, power) = radiation(power, now().seconds, &mut (&mut (*z).inside)[i].done);
        for _ in 0..hits {
            hit(z, thing.id, Vec3::ZERO, power, NO_BONE, 0.0, (*z).hit_kind);
        }
        return;
    }
    if !thing.is(is::HOLDER) {
        return;
    }
    let radius = form.sphere.r;
    if kind == Kind::Mincer {
        let part = if thing.is(is::PLAYER) { (*z).set.throw_part_player } else { (*z).set.throw_part };
        let whirl = lifts(z).whirlwind().center.get();
        let center = Vec3::new(whirl.x, form.at().y, whirl.z);
        let middle = object_of(object).bounds_now().p;
        let is_time = passed((*z).set.strike_at, (*z).before, (*z).time);
        let grip = Grip::new(middle, center, radius, part, thing.is(is::LOCAL), is_time);
        if grip.throws {
            strike(z, object, &thing, grip.dir, grip.distance, radius);
        } else {
            pull(z, object, &thing, &grip, radius);
        }
        return;
    }
    if (&(*z).inside)[i].is_ignored {
        return;
    }
    let (from, to) = (thing.place, form.center());
    let dir = some_dir().normalize();
    let (distance, radius) = match kind {
        Kind::Hairs => (from.distance_to(Vec3::new(to.x, from.y, to.z)), radius),
        Kind::Ameba => (distance_by_x(from, to), (*z).strength.reach),
        _ => (distance_of_edge(from, thing.radius, to), radius),
    };
    strike(z, object, &thing, dir, distance, radius);
}

/// `AffectPull`
unsafe fn pull(z: *mut Anomaly, object: Object, thing: &Thing, grip: &Grip, radius: f32) {
    if thing.is(is::ALIVE) {
        let strength = (*z).strength;
        if !thing.is(is::PLAYER) {
            hit(z, thing.id, grip.dir, strength.power(grip.distance, radius), 0, 0.0, (*z).hit_kind);
        }
        let speed = pull_alive(strength.relative(grip.distance, radius), (*z).set.pull_alive, grip.dir);
        xr_rs_mover_push(walker_of(object), &speed);
    }
}

/// Once in a frame, and not while the level is loaded
unsafe fn may_strike(z: *mut Anomaly) -> bool {
    let now = now();
    if (*z).struck_in == now.frame {
        return false;
    }
    (*z).struck_in = now.frame;
    !now.is_loading
}

/// `AffectObjects`
unsafe fn affect_all(z: *mut Anomaly) {
    if may_strike(z) {
        each(z, |i, object| {
            if !look(object).is(is::GONE) {
                affect(z, i, object);
            }
        });
    }
}

/// `CMosquitoBald::UpdateSecondaryHit`: a smaller hit in every frame of a blowout
unsafe fn hit_again(z: *mut Anomaly) {
    if !may_strike(z) {
        return;
    }
    let mut i = 0;
    while let Some(&Inside { object, is_ignored, .. }) = (&(*z).inside).get(i) {
        i += 1;
        let thing = look(object);
        if thing.is(is::GONE) {
            continue;
        }
        // as in C++: nobody after them gets it
        if !thing.is(is::HOLDER) || is_ignored {
            return;
        }
        let form = form(z);
        let dir = some_dir().normalize();
        let distance = distance_of_edge(thing.place, thing.radius, form.center());
        let power = Strength { max: (*z).set.second_power, ..(*z).strength }.power(distance, form.sphere.r);
        if power < 0.0 {
            return;
        }
        hit(z, thing.id, dir, power, 0, (*z).set.impulse * power * thing.mass, (*z).hit_kind);
    }
}

unsafe fn show_lift(z: *mut Anomaly, object: Object, on: bool) {
    let thing = look(object);
    if !thing.is(is::EFFECTS) {
        return;
    }
    if let Some(name) = sized(z, &thing, Name::LiftSmall, Name::LiftBig) {
        if on {
            put_on(z, object, name, NO_BONE);
        } else {
            take_off(z, object, name);
        }
    }
}

/// A zone of gravity lifts things up now and then.
unsafe fn update_lift(z: *mut Anomaly) {
    let set = &(*z).set;
    (*z).lift_clock = (*z).lift_clock.wrapping_add(now().passed);
    let clock = (*z).lift_clock;
    if clock > set.lift_time {
        each(z, |_, object| {
            if look(object).is(is::SHELL) && lifts(z).has(object_of(object)) {
                lifts(z).let_down(object_of(object));
                show_lift(z, object, false);
            }
        });
    }
    if clock > set.lift_time.wrapping_add(set.lift_pause) {
        (*z).lift_clock = 0;
        each(z, |_, object| {
            if look(object).is(is::SHELL) && !lifts(z).has(object_of(object)) {
                lifts(z).whirl(object_of(object), 0.1, set.lift_height, set.lift_time);
                show_lift(z, object, true);
            }
        });
    }
}

/// `switchGravity`: something gets its weight back or loses it.
unsafe fn weigh(object: Object, was_alive: bool, on: bool) {
    let thing = look(object);
    if thing.is(is::GONE) || !thing.is(is::HOLDER) {
        return;
    }
    if let Some(body) = object_of(object).body().filter(|&body| hands::is_active(body)) {
        return hands::fall(body, on);
    }
    if !was_alive {
        return;
    }
    let walker = walker_of(object);
    xr_rs_mover_falls(walker, on);
    xr_rs_mover_only_moves(&mut *walker, !on);
    let mut normal = Vec3::ZERO;
    xr_rs_mover_ground(walker, &mut normal);
    if let (false, (true, mass)) = (on, mover::stands(walker)) {
        mover::xr_rs_mover_impulse(walker, &normal, mass * hands::gravity() * hands::step_time());
    }
}

// ---- who is in it ------------------------------------------------------------------------

/// The one whose eyes the game shows stands in it, or not any more.
unsafe fn focus(z: *mut Anomaly, object: Object, on: bool) {
    if (*z).set.focuses {
        if now().entity.is_some_and(|entity| entity.id() == look(object).id) {
            focus_follows(on);
        }
    }
}

/// `exit_Zone`
unsafe fn leaves(z: *mut Anomaly, object: Object, was_alive: bool) {
    if (*z).kind == Kind::Mincer {
        let thing = look(object);
        if !thing.is(is::CREATURE) && thing.is(is::SHELL) && lifts(z).has(object_of(object)) {
            lifts(z).let_down(object_of(object));
            show_lift(z, object, false);
        }
    }
    if (*z).kind == Kind::NoGravity {
        weigh(object, was_alive, true);
    }
    undress(z, object);
    focus(z, object, false);
}

unsafe fn all_leave(z: *mut Anomaly) {
    each(z, |i, object| leaves(z, object, (&(*z).inside)[i].was_alive));
    (*z).inside.clear();
}

/// Something is out of the zone, or gone from the world.
unsafe fn remove(z: *mut Anomaly, object: Object) {
    let place = |z: *mut Anomaly| (&(*z).inside).iter().position(|i| i.object == object);
    if let Some(i) = place(z) {
        leaves(z, object, (&(*z).inside)[i].was_alive);
        if let Some(i) = place(z) {
            (*z).inside.swap_remove(i);
        }
    }
}

// ---- its states --------------------------------------------------------------------------

/// `SwitchZoneState`: begins when the event comes back
unsafe fn switch(z: *mut Anomaly, state: State) {
    let (was, is) = ((*z).state == State::Blowout, state == State::Blowout);
    if (*z).kind == Kind::Ameba && was != is {
        (*z).steps.game = z.cast();
        hands::hear_steps(&raw mut (*z).steps, is);
    }
    if (*z).kind.is_seen() && was && !is {
        animate(z, false);
    }
    tell(z, state);
    ((*z).time, (*z).before) = (0, 0);
}

/// `GoEnabledState`
unsafe fn go_on(z: *mut Anomaly) {
    tell(z, State::Idle);
    if (*z).kind == Kind::Campfire {
        end_glow(z, Glow::Out);
        stop(z, Noise::Out);
        glow(z, Glow::Lighting, Name::Lighting);
    }
}

/// `GoDisabledState`
unsafe fn go_off(z: *mut Anomaly) {
    tell(z, State::Disabled);
    all_leave(z);
    (*z).touched.clear();
    if (*z).kind == Kind::Campfire {
        if (&(*z).glows)[Glow::Out as usize].is_none() {
            glow(z, Glow::Out, Name::Out);
        }
        play(z, Noise::Out, &form(z).at(), LOOPED);
    }
}

unsafe fn follow_timetable(z: *mut Anomaly) {
    if (*z).has_timetable {
        let is_on = (*z).timetable.is_on(now().time);
        match (*z).state {
            State::Disabled if is_on => go_on(z),
            State::Idle if !is_on => go_off(z),
            _ => {}
        }
    }
}

/// `OnStateSwitch`
unsafe fn begin(z: *mut Anomaly, state: State) {
    let was = (*z).state;
    if (*z).kind == Kind::Mincer {
        match (was == State::Blowout, state == State::Blowout) {
            (false, true) => each(z, |_, object| whirl(z, object)),
            (true, false) => lifts(z).end(false),
            _ => {}
        }
    }
    if state == State::Disabled && was != State::Disabled {
        keep_awake(z, false);
        each(z, |_, object| undress(z, object));
        hide_idle(z, true);
        end_picture(z);
    } else if state != State::Disabled && was == State::Disabled {
        keep_awake(z, true);
        each(z, |_, object| {
            show_entrance(z, object);
            dress(z, object);
        });
        show_idle(z, true);
        if (*z).kind == Kind::Torrid {
            if let Some(flight) = (*z).flight.as_deref_mut() {
                flight.stop();
                xr_rs_animator_play(flight, true, c"".as_ptr());
            }
        }
    }
    match state {
        State::Accumulate => announce(z, Name::Accumulate, Noise::Accumulate),
        State::Awaking => announce(z, Name::Awake, Noise::Awake),
        _ => {}
    }
    (*z).state = state;
    ((*z).time, (*z).before) = (0, 0);
}

/// The meat grinder takes something up.
unsafe fn whirl(z: *mut Anomaly, object: Object) {
    if look(object).is(is::HOLDER) {
        lifts(z).whirl(object_of(object), (*z).set.lift_force, (*z).set.lift_height, 100_000);
    }
}

/// `o_switch_2_fast`, `o_switch_2_slow`
unsafe fn keep_awake(z: *mut Anomaly, on: bool) {
    if (*z).is_fast == on {
        return;
    }
    (*z).is_fast = on;
    if on {
        light_up(z);
        show_idle(z, true);
    } else {
        hide_idle(z, true);
    }
    (*z).me.work(on);
}

/// `EndState`: goes on to the next state once the time of this one is over. True if it is.
unsafe fn ends(z: *mut Anomaly) -> bool {
    let set = &(*z).set;
    let (state, is_blowout) = ((*z).state, (*z).state == State::Blowout);
    let length = match state {
        State::Awaking => set.awaking,
        State::Blowout => set.blowout,
        _ => set.accumulate,
    };
    let is_over = (*z).time >= length;
    if is_blowout && set.hides_idle {
        if is_over {
            show_idle(z, true);
        } else {
            hide_idle(z, true);
        }
    }
    if is_over {
        switch(z, state.next((*z).is_busy));
        if is_blowout && set.strikes_once {
            switch(z, State::Disabled);
        }
    }
    is_over
}

/// `UpdateBlowout`
unsafe fn update_blowout(z: *mut Anomaly) {
    let set = &(*z).set;
    let is_time = move |at: u32| passed(at, (*z).before, (*z).time);
    if (*z).is_fast {
        // all at once: what follows may begin another state
        let [bursts, flashes, sounds, blows, strikes] = [set.burst_at, set.flash_at, set.sound_at, set.wind.start, set.strike_at].map(is_time);
        if bursts && text(z, Name::Blowout) != Text::None {
            burst(z, Name::Blowout);
            (*z).grass_until = now().time as f32 + set.grass.time as f32;
        }
        if flashes {
            start_flash(z);
        }
        if sounds {
            play(z, Noise::Blowout, &form(z).at(), ONCE);
        }
        if set.has_wind && blows {
            start_wind(z);
        }
        update_wind(z);
        if strikes {
            affect_all(z);
            if set.grass.blows {
                let me = (*z).me.object;
                grass::xr_rs_grass_blast(me.id(), &me.position(), &Vec3::new(0.0, -99.0, 0.0), 1.33, set.grass.blow_speed, 1.0, set.grass.blow_radius);
            }
        }
    }
    if (*z).kind.is_seen() {
        let [begins, ends] = [set.model_from, set.model_to].map(is_time);
        if begins {
            animate(z, true);
        }
        if ends {
            animate(z, false);
        }
    }
}

/// `BlowoutState`
unsafe fn blow_out(z: *mut Anomaly) {
    let is_over = ends(z);
    let kind = (*z).kind;
    match kind {
        Kind::Plain | Kind::NoGravity => {}
        Kind::Mincer => {
            update_blowout(z);
            affect_all(z);
            if passed((*z).set.strike_at, (*z).before, (*z).time) {
                lifts(z).end(true);
            }
        }
        Kind::Mosquito | Kind::Torrid | Kind::Campfire => {
            if !is_over || !(*z).had_last_update {
                (*z).had_last_update = is_over;
                update_blowout(z);
            }
        }
        Kind::Hairs | Kind::Ameba | Kind::Radioactive => {
            if !is_over {
                update_blowout(z);
            }
        }
    }
    if kind == Kind::Ameba {
        each(z, |i, object| affect(z, i, object));
    }
}

/// `CheckForAwaking`
unsafe fn wake_up(z: *mut Anomaly) {
    let wakes = if (*z).kind == Kind::Hairs {
        // only what moves
        let mut moves = false;
        each(z, |_, object| {
            moves = moves || look(object).is(is::CREATURE) && mover::actual_speed(walker_of(object)) > (*z).set.least_speed;
        });
        moves
    } else {
        (*z).is_busy
    };
    if wakes {
        switch(z, State::Awaking);
    }
}

/// `UpdateWorkload`: `passed` milliseconds more
unsafe fn work(z: *mut Anomaly, passed: u32) {
    let kind = (*z).kind;
    if kind == Kind::NoGravity {
        each(z, |i, object| weigh(object, (&(*z).inside)[i].was_alive, false));
        return;
    }
    (*z).before = (*z).time;
    (*z).time = (*z).time.wrapping_add(passed as i32);
    if (*z).state == State::Disabled {
        end_picture(z);
    } else {
        work_on(z);
    }
    if kind == Kind::Torrid {
        if let Some(flight) = (*z).flight.as_deref_mut() {
            xr_rs_animator_update(flight, passed as f32 / 1000.0);
            (*z).me.object.set_place(flight.place);
        }
        moved(z);
    }
    if kind == Kind::Campfire {
        burn(z);
    }
}

unsafe fn work_on(z: *mut Anomaly) {
    if (*z).is_fast && (&(*z).shines)[Lamp::Idle as usize] {
        flicker(z, 1.0);
        put_light(z, Lamp::Idle, (*z).set.light_height);
    }
    match (*z).state {
        State::Idle => {
            follow_timetable(z);
            if (*z).kind == Kind::Mincer {
                update_lift(z);
            }
        }
        State::Awaking | State::Accumulate => _ = ends(z),
        State::Blowout => blow_out(z),
        State::Disabled => {}
    }
    let now = now();
    if let (Some(_), Some(player)) = (now.entity, now.player) {
        let feet = Vec3::new(player.x, player.y - 0.9, player.z);
        if let Some((distance, radius)) = distance_to(z, feet) {
            (*z).distance = distance;
            update_picture(z, now.entity, distance, radius);
        }
    }
    if (&(*z).shines)[Lamp::Flash as usize] {
        update_flash(z);
    }
    if (*z).set.has_second_hit && (*z).kind.stings() && !matches!((*z).state, State::Idle | State::Disabled) {
        hit_again(z);
    }
}

/// A campfire is being lit or put out.
unsafe fn burn(z: *mut Anomaly) {
    if (*z).lit_at == 0 {
        return;
    }
    let Some(light) = turning(z, now().time) else {
        (*z).lit_at = 0;
        return if (*z).is_lit { show_idle(z, true) } else { hide_idle(z, true) };
    };
    if (*z).is_lit {
        show_idle(z, true);
        light_up(z);
    } else {
        hide_idle(z, false);
    }
    if (&(*z).shines)[Lamp::Idle as usize] {
        flicker(z, light);
    }
}

unsafe fn distance_to(z: *mut Anomaly, from: Vec3) -> Option<(f32, f32)> {
    let form = form(z);
    nearest_shape(from, &form.place, form.sphere.r, form.shapes())
}

/// The part of `shedule_Update` about one object in the zone
unsafe fn update_inside(z: *mut Anomaly, i: usize, object: Object, passed: u32) {
    let (thing, set) = (look(object), &(*z).set);
    let inside = &mut (&mut (*z).inside)[i];
    inside.time = inside.time.wrapping_add(passed);
    let time = inside.time as i32;
    let longer_than = |limit: i32| limit != -1 && time > limit;
    let is_alive = thing.is(is::ALIVE);
    if longer_than(if inside.is_small { set.bored_of_small } else { set.bored }) && !is_alive {
        inside.is_ignored = true;
    }
    if longer_than(set.undressed) && !is_alive {
        undress(z, object);
    }
    if thing.is(is::CREATURE) {
        let mut is_ignored = (&(*z).inside)[i].is_ignored;
        if let Some(may) = Function::find_for::<bool>(b"_G.CCustomZone_BeforeActivateCallback") {
            is_ignored = !may.ask::<bool>(((*z).me.object.for_scripts(), object_of(object).for_scripts()));
        }
        if let Some(inside) = (&mut (*z).inside).get_mut(i).filter(|i| i.object == object) {
            inside.is_ignored = is_ignored;
        }
    }
    if (&(*z).inside).get(i).is_some_and(|i| i.object == object && !i.is_ignored) {
        (*z).is_busy = true;
    }
}

/// `OnMove`
unsafe fn moved(z: *mut Anomaly) {
    let (time, form) = (now().time, form(z));
    let at = form.at();
    if (*z).moved_at == 0 {
        ((*z).moved_at, (*z).moved_from) = (time, at);
        return;
    }
    let passed = time.wrapping_sub((*z).moved_at) as f32 / 1000.0;
    (*z).moved_at = time;
    // from where it was when it spawned, as in C++
    let speed = if is_zero(passed, EPS_S) { Vec3::ZERO } else { at.sub((*z).moved_from).div(passed) };
    if let Some(glow) = &(&(*z).glows)[Glow::Idle as usize] {
        glow.move_to(&form.place, &speed);
    }
    for light in [Lamp::Flash, Lamp::Idle] {
        if (&(*z).shines)[light as usize] {
            put_light(z, light, 0.0);
        }
    }
    if (*z).grass != 0 {
        let bend = bend(z);
        if *bend.owner == (*z).me.object.id() {
            *bend.at = grass::Loose(at);
        }
    }
}

// ---- the picture that the player sees near it ---------------------------------------------

/// `CZoneEffector::Update`
unsafe fn update_picture(z: *mut Anomaly, entity: Option<object::Object>, distance: f32, radius: f32) {
    let Some(name) = &(*z).picture.name else { return };
    let player = entity.filter(|e| e.is(Part::Actor));
    let is_dead = (*z).picture.is_shown && (*z).picture.by.is_some_and(|by| !look(by.address()).is(is::ALIVE));
    match (*z).picture.how.change(distance, radius, (*z).picture.is_shown, player.is_some(), is_dead) {
        Change::Begin => {
            (*z).picture.by = player;
            if player.is_some() {
                show_player(number_of_picture(z), name, true, &StrengthOf::follows((*z).picture.how.strength()));
                (*z).picture.is_shown = true;
            }
        }
        Change::End => end_picture(z),
        Change::None => {}
    }
    let protection = (*z).picture.by.map_or(0.0, |by| protection(by, (*z).hit_kind));
    if (*z).picture.is_shown {
        (*z).picture.how.update(distance, radius, protection);
    }
}

unsafe fn end_picture(z: *mut Anomaly) {
    if take(&mut (*z).picture.is_shown) {
        if (*z).picture.by.take().is_some() {
            hide_from_player(number_of_picture(z));
        }
    }
}

/// None that another zone has
fn number_of_picture(z: *mut Anomaly) -> i32 {
    z as usize as i32
}

/// What the outfit of somebody keeps off of such a hit
unsafe fn protection(who: object::Object, hit_kind: u32) -> f32 {
    let Some(owner) = Owner::of(who) else { return 0.0 };
    let outfit = Owner::bag(owner).thing_in(OUTFIT_SLOT);
    if !outfit.is_there() {
        return 0.0;
    }
    Dressed::of(outfit.object()).map_or(0.0, |outfit| outfit.holds_off(hit_kind as usize))
}

// ---- its life ----------------------------------------------------------------------------

unsafe fn tell(z: *mut Anomaly, state: State) {
    let me = (*z).me;
    me.object.send_event(ev::ZONE_STATE_CHANGE, |packet| packet.w_u8(state as u8).expect("an event is short"));
}

unsafe fn animate(z: *mut Anomaly, strikes: bool) {
    // One that a script has made can lack the names of its motions. Then its model stands still.
    let moves = models::moves((*z).me.model());
    let motion = models::motion(moves, (&(*z).motions)[usize::from(strikes)].as_ptr());
    if motion != u32::MAX {
        models::play_known(moves, motion);
    }
}

/// `ef_weapon_type` of an anomaly
pub(crate) unsafe fn weapon_kind(it: crate::object::Object) -> Option<u32> {
    it.whole::<Anomaly>().map(|it| (*it).weapon_kind)
}

impl Whole for Anomaly {
    const IS: u32 = whole::is::WITHOUT_CELLS;
    const WANTS: u32 = What::Reads.bit() | What::Forgets.bit() | What::Lively.bit() | What::Moves.bit();

    unsafe fn new(me: Me) -> Anomaly {
        Anomaly {
            restrictor: Restrictor::new(me),
            me,
            kind: Kind::of(me.kind),
            state: State::Idle,
            time: 0,
            before: 0,
            strength: Strength { max: 100.0, attenuation: 1.0, reach: 1.0 },
            hit_kind: 0,
            anomaly_kind: 0,
            weapon_kind: u32::MAX,
            distance: f32::MAX,
            owner: u32::MAX,
            has_timetable: false,
            timetable: Timetable::default(),
            is_busy: false,
            is_fast: true,
            always_fast: false,
            names: [const { None }; NAMES],
            sounds: [const { None }; NOISES],
            glows: [const { None }; 3],
            lights: [const { None }; 2],
            colors: [None; 2],
            shines: [false; 2],
            is_windy: false,
            wind_before: 0.0,
            flash_end: 0.0,
            struck_in: 0,
            moved_from: Vec3::ZERO,
            moved_at: 0,
            grass_until: 0.0,
            grass: 0,
            grass_frame: 0,
            had_last_update: false,
            lift_clock: 0,
            lifts: None,
            is_lit: true,
            lit_at: 0,
            motions: Default::default(),
            picture: Picture { how: Nearby::with_strength(0.1), ..Picture::default() },
            flight: None,
            steps: Updated::of(&LISTENS),
            touched: Touching::default(),
            inside: Vec::new(),
            set: Settings::default(),
        }
    }

    unsafe fn does(z: *mut Anomaly, deed: Deed) -> bool {
        let me = (*z).me;
        let restrictor = &raw mut *(*z).restrictor;
        let usual = || Restrictor::usual(restrictor, deed);
        match deed.what {
            What::Reads => {
                usual();
                me.with_section_of_game(deed.text(), |from| {
                    load(z, from);
                    if (*z).kind == Kind::Mincer {
                        (*z).lifts = Some(Telekinesis::of_anomaly(from));
                    }
                });
            }
            What::Comes => {
                if !usual() {
                    return false;
                }
                comes(z, deed);
            }
            What::Goes => {
                if (*z).kind == Kind::Mincer {
                    lifts(z).end(true);
                }
                hide_idle(z, true);
                usual();
                gone(z);
            }
            What::Frame => {
                usual();
                mask(z, Glow::Idle);
                if (*z).is_fast {
                    work(z, now().passed);
                }
            }
            What::Think => think(z, deed.which),
            What::Save => {
                usual();
                deed.packet().w_u8((*z).state as u8).expect("the packet of a zone is full");
            }
            What::Load => {
                usual();
                // The save only tells whether it was off.
                (*z).state = if me.byte(deed) == State::Disabled as u8 { State::Disabled } else { State::Idle };
            }
            What::Event => {
                if deed.which as u16 == ev::ZONE_STATE_CHANGE {
                    if let Some(state) = deed.packet().r_u8().ok().and_then(State::of) {
                        begin(z, state);
                    }
                }
                usual();
            }
            What::Hit => is_hit(z, deed.blow().place.0),
            What::Forgets => {
                let object = deed.with();
                (*z).touched.forget(&mut Feels { z, ball: Sphere::default() }, object);
                remove(z, object);
                let id = look(object).id;
                if u32::from(id) == (*z).owner {
                    (*z).owner = u32::MAX;
                }
                if (*z).picture.by.is_some_and(|by| by.id() == id) {
                    end_picture(z);
                }
                usual();
                if let Some(lifts) = &(*z).lifts {
                    lifts.forget(object_of(object));
                }
            }
            What::Lively => return is_lively(z),
            _ => return usual(),
        }
        true
    }
}

impl Drop for Anomaly {
    fn drop(&mut self) {
        for glow in self.glows.iter_mut().rev() {
            *glow = None;
        }
        // SAFETY: the object of the zone is still there, C++ deletes this first.
        unsafe {
            hands::hear_steps(&mut self.steps, false);
            leave_grass(self);
            end_picture(self);
        }
    }
}

/// `net_Spawn`: it is in the world now.
unsafe fn comes(z: *mut Anomaly, deed: Deed) {
    let me = (*z).me;
    let record = me.record(deed);
    me.show(false, true);
    me.with_section(|from| {
        (*z).strength.max = from.float(c"max_start_power");
        (*z).strength.attenuation = from.float(c"attenuation");
    });
    let always_fast = me.with_own_section(c"fast_mode", |from| yes_if(from, c"always_fast")).unwrap_or(false);
    let birth = record.of::<ALifeCustomZoneFields>();
    let now = now();
    let milliseconds = |seconds: u32| seconds.wrapping_mul(1000);
    (*z).owner = birth.owner_id;
    (*z).timetable = Timetable { start: now.time, shift: milliseconds(birth.start_time_shift), on: milliseconds(birth.enabled_time), off: milliseconds(birth.disabled_time) };
    (*z).has_timetable = (*z).timetable.on != 0 && (*z).timetable.off != 0;
    let set = &(*z).set;
    let lights = [
        (Lamp::Idle, set.has_light && (now.can_light || set.lights_old_renderer), set.light),
        (Lamp::Flash, set.has_flash, Beam { volume: None, has_shadow: true }),
    ];
    for (which, there, beam) in lights {
        (&mut (*z).lights)[which as usize] = there.then(|| {
            let light = Light::new();
            light.set_shadow(beam.has_shadow);
            if let Some(volume) = beam.volume {
                light.set_kind(kind::POINT);
                light.set_volumetric(true);
                light.set_volume(&volume);
            }
            light
        });
    }
    if (*z).state != State::Disabled {
        show_idle(z, true);
    }
    ((*z).time, (*z).before) = (0, 0);
    let form = form(z);
    ((*z).moved_at, (*z).moved_from) = (now.time, form.at());
    (*z).always_fast |= always_fast;
    if (*z).kind == Kind::Mincer {
        let whirlwind = lifts(z).whirlwind();
        whirlwind.center.set(form.at().add(Vec3::new(0.0, (*z).set.lift_height, 0.0)));
        whirlwind.owner.set(me.object.id());
    }
    if (*z).kind == Kind::Torrid {
        let name = record.of::<MotionFields>().motion_name.c_text();
        let flight = (*z).flight.insert(Box::new(Animator::new()));
        xr_rs_animator_open(flight, name);
        xr_rs_animator_play(flight, true, name);
        me.wake_up_always(true);
    }
    if (*z).kind.is_seen() {
        let name = |name: &crate::configs::SharedStr| name.c_str().unwrap_or_default().to_owned();
        (*z).motions = [name(&record.of::<VisualFields>().startup_animation), name(&record.of::<ALifeZoneVisualFields>().attack_animation)];
        animate(z, false);
        me.show(true, true);
    }
}

/// `net_Destroy`, after the object has left the world
unsafe fn gone(z: *mut Anomaly) {
    stop_wind(z);
    for light in [Lamp::Flash, Lamp::Idle] {
        (&mut (*z).lights)[light as usize] = None;
    }
    (*z).shines = [false; 2];
    // still there if a campfire was just turning
    (&mut (*z).glows)[Glow::Idle as usize] = None;
    end_picture(z);
    all_leave(z);
    if let Some(lifts) = &(*z).lifts {
        lifts.whirlwind().forget_pushes(); // for the parts of what was torn
    }
    if (*z).kind == Kind::Torrid {
        (*z).me.wake_up_always(false);
    }
}

/// Particles that stay have the mask of the zone, also when that has changed.
unsafe fn mask(z: *mut Anomaly, which: Glow) {
    if let Some(glow) = &(&(*z).glows)[which as usize] {
        glow.mask((*z).me.object.address());
    }
}

/// `shedule_Update`: now and then
unsafe fn think(z: *mut Anomaly, passed: u32) {
    mask(z, Glow::Lighting);
    mask(z, Glow::Out);
    if (*z).kind == Kind::Campfire {
        if (*z).state == State::Disabled && (*z).lit_at != 0 {
            work(z, passed);
        }
        if let Some(glow) = &(&(*z).glows)[Glow::Idle as usize] {
            glow.move_to(&form(z).place, &environment::gust());
        }
    }
    (*z).is_busy = false;
    if (*z).state != State::Disabled {
        update(z, passed);
    }
    follow_timetable(z);
    if (*z).kind == Kind::Mincer {
        lifts(z).update();
    }
    if (*z).kind == Kind::Torrid {
        for sound in [Noise::Idle, Noise::Blowout, Noise::Hit, Noise::Enter] {
            if let Some(sound) = (&(*z).sounds)[sound as usize].as_ref().filter(|s| s.plays()) {
                sound.move_to(&form(z).at());
            }
        }
    }
}

unsafe fn update(z: *mut Anomaly, passed: u32) {
    let form = form(z);
    let center = form.center();
    (*z).touched.update(&mut Feels { z, ball: Sphere::new(center, form.sphere.r) }, now().time);
    each(z, |i, object| update_inside(z, i, object, passed));
    if (*z).state == State::Idle {
        wake_up(z);
    }
    (*z).me.think(passed);

    let now = now();
    let distance = now.player.map_or(f32::MAX, |player| player.distance_to(center) - form.sphere.r);
    keep_awake(z, !(distance > FAR) || (*z).always_fast);
    if !(*z).is_fast {
        work(z, passed);
    }
    if distance < now.grass_distance {
        bend_grass(z);
    } else {
        let_grass_rest(z);
    }
}

/// Whether zones feel such a thing at all: something with bones that is neither a zone nor a pane
unsafe fn is_felt(object: object::Object) -> bool {
    let look = object.visual();
    !object.is(Part::CustomZone)
        && object.whole_kind() != Some(whole::Kind::Pane)
        && !look.is_null()
        && !models::bones(look.cast()).is_null()
        && object.is_felt_by_zones()
}

/// How somebody walks. Only of a [`Part::EntityAlive`]
unsafe fn walker_of(object: Object) -> *mut Mover {
    (*object_of(object).support()).mover
}

exports! {
    fn xr_rs_anomaly_weapon(z: *const Anomaly) -> u32 { (*z).weapon_kind }
}

/// `feel_touch_contact`: whether an object is in the zone
unsafe fn has_in(z: *mut Anomaly, object: Object) -> bool {
    let thing = look(object);
    let counts = match (*z).kind {
        Kind::Radioactive => thing.is(is::PLAYER),
        Kind::Mincer if !thing.is(is::HOLDER) => false,
        _ => thing.id != (*z).me.object.id() && is_felt(object_of(object)),
    };
    counts && touches(z, object_of(object)) && crate::common_npc::lets_touch(object_of(object), (*z).me.object)
}

/// Does the ball around the object touch the zone?
unsafe fn touches(z: *mut Anomaly, object: object::Object) -> bool {
    let ball = if !object.visual().is_null() {
        object.bounds_now()
    } else if let Some(form) = Shape::of(object.shape()) {
        form.ball_in_world()
    } else {
        return false;
    };
    Shape::of((*z).me.object.shape()).is_some_and(|form| xr_rs_form_zone_contact(form, &ball))
}

/// What it feels at the moment
struct Feels {
    z: *mut Anomaly,
    ball: Sphere,
}

// SAFETY: of all of these: the zone and what is near are in the level.
impl Touch for Feels {
    fn gather(&mut self) {
        let near: Vec<_> = area::touching(self.ball.p, self.ball.r).into_iter().map(object::Object::address).collect();
        unsafe { (*self.z).touched.set_near(&near) };
    }
    fn destroyed(&mut self, thing: Object) -> bool {
        object::Object::new(thing).is_none_or(object::Object::goes)
    }
    fn contact(&mut self, thing: Object) -> bool {
        unsafe { has_in(self.z, thing) }
    }
    fn begin(&mut self, thing: Object) {
        unsafe { enters(self.z, thing) }
    }
    fn end(&mut self, thing: Object) {
        unsafe {
            if !look(thing).is(is::GONE) {
                undress(self.z, thing);
            }
            remove(self.z, thing);
        }
    }
}

/// `feel_touch_new`
unsafe fn enters(z: *mut Anomaly, object: Object) {
    let (thing, set) = (look(object), &(*z).set);
    let (is_small, was_alive) = (thing.is_small(), thing.is(is::ALIVE));
    let is_ignored = is_small && set.ignores_small || !was_alive && set.ignores_dead || thing.is(is::ARTEFACT) && set.ignores_artefacts;
    focus(z, object, true);
    if (*z).kind == Kind::NoGravity {
        weigh(object, was_alive, false);
    }
    (*z).inside.push(Inside { object, is_small, was_alive, is_ignored, time: 0, done: now().seconds });
    if (*z).state != State::Disabled {
        show_entrance(z, object);
        dress(z, object);
    }
    // the meat grinder also takes up what comes in before it throws
    if (*z).kind == Kind::Mincer && (*z).state == State::Blowout && set.strike_at > (*z).time as u32 {
        whirl(z, object);
    }
}

/// What scripts read and set
impl Anomaly {
    pub(crate) fn is_on(&self) -> bool {
        self.state != State::Disabled
    }

    /// `feel_touch`: what it touches
    pub(crate) fn touched(&self) -> Vec<object::Object> {
        self.touched.all().into_iter().filter_map(object::Object::new).collect()
    }

    pub(crate) fn strength(&mut self) -> &mut Strength {
        &mut self.strength
    }
}

/// `SwitchZoneState`
pub(crate) unsafe fn switch_to(z: *mut Anomaly, state: State) {
    switch(z, state);
}

/// `OnMove`
pub(crate) unsafe fn has_moved(z: *mut Anomaly) {
    moved(z);
}

/// `ChangeIdleParticles`
pub(crate) unsafe fn rename_idle(z: *mut Anomaly, name: *const c_char, with_light: bool) {
    hide_idle(z, true);
    (&mut (*z).names)[Name::Idle as usize] = (!name.is_null()).then(|| CStr::from_ptr(name).to_owned());
    show_idle(z, with_light);
}

/// `Hit`, `PlayBulletParticles`: a bullet flies in. `place`: relative to the zone
unsafe fn is_hit(z: *mut Anomaly, place: Vec3) {
    if !(*z).is_fast {
        return;
    }
    let xform = form(z).place;
    let at = Matrix { c: xform.transform_tiny(place), ..xform };
    play(z, Noise::Enter, &at.c, ONCE);
    burst_at(z, Name::EnterSmall, &at, &Vec3::ZERO);
}

pub(crate) fn anomaly_of(o: object::Object) -> Option<*mut Anomaly> {
    if !o.is(Part::CustomZone) {
        return None;
    }
    // Of a restrictor C++ gives what Rust has made for it, and here that is an anomaly.
    o.part(Part::Restrictor).map(|z| z.cast().as_ptr())
}

/// For what the player feels: its kind of hit, how far away its nearest shape is and how large, and how strong it is there. None: it is no anomaly
pub(crate) unsafe fn anomaly_near(o: object::Object, from: Vec3) -> Option<(u32, (f32, f32), f32)> {
    let z = anomaly_of(o)?;
    let (distance, radius) = distance_to(z, from).expect("a zone has no shape");
    let distance = distance.clamp(0.0, f32::MAX * 0.5);
    Some(((*z).hit_kind, (distance, radius), (*z).strength.power(distance, radius)))
}

/// `AlwaysTheCrow`: it is updated in every frame, wherever it is.
unsafe fn is_lively(z: *const Anomaly) -> bool {
    match (*z).kind {
        Kind::Torrid => return true,
        Kind::Campfire if (*z).lit_at != 0 => return true,
        _ => {}
    }
    match (*z).state {
        State::Idle => (*z).always_fast,
        State::Disabled => false,
        _ => true,
    }
}

/// `CZoneCampfire::turn_on_script`, `turn_off_script`
unsafe fn set_fire(z: *mut Anomaly, on: bool) {
    let now = now();
    if now.can_light {
        ((*z).lit_at, (*z).is_lit) = (now.time.wrapping_add(LIGHTING), on);
        if on {
            go_on(z)
        } else {
            go_off(z)
        }
    }
}

game_class! {
    /// `CZoneCampfire`
    ForCampfire = "CZoneCampfire@";
}

unsafe fn campfire(it: *mut ForCampfire) -> Result<*mut Anomaly, &'static str> {
    ForCampfire::whole::<Anomaly>(it).ok_or("there is no camp fire")
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_campfires(l: *mut crate::scripts::lua::State) {
    ForCampfire::begin(l);
    offer::<ForCampfire>(l, functions! { ForCampfire, campfire;
        c"turn_on" => |it| done!(set_fire(it, true));
        c"turn_off" => |it| done!(set_fire(it, false));
        c"is_on" => |it| (*it).is_lit;
    });
}

/// `CAmebaZone::PhTune`: nobody walks fast in it.
unsafe fn slow_down(z: *mut Anomaly) {
    let center = form(z).center();
    let radius = (*z).strength.reach * (*z).strength.reach; // as in C++
    each(z, |_, object| {
        let thing = look(object);
        if thing.is(is::CREATURE) && distance_by_x(thing.place, center) < radius {
            xr_rs_mover_limit_speed(&mut *walker_of(object), (*z).set.speed_limit);
        }
    });
}

/// `CMincer::NotificateDestroy`: the meat grinder has torn something, and this lies there instead.
pub(crate) unsafe fn tears(z: *mut Anomaly, object: Object, hit_kind: u32) {
    let thing = look(object);
    if thing.is(is::EFFECTS) {
        put_on(z, object, Name::Torn, NO_BONE);
    }
    let impulse = lifts(z).whirlwind().next_push().unwrap_or(0.0);
    hit(z, thing.id, Vec3::new(1.0, 0.0, 1.0), 0.0, 0, impulse, hit_kind);
}

//! The numbers of a weapon and of everything else that shoots: how fast, how hard and how exactly, its recoil, its jams,
//! how it zooms, and what its addons change in that. What the configs say, what upgrades add, and what a scope shows.
//! From `ShootingObject.cpp`, `Weapon.cpp`, `WeaponUpgrade.cpp`, `WeaponMagazined.cpp`, `WeaponMagazinedWGrenade.cpp`,
//! `WeaponRPG7.cpp`, `WeaponBinoculars.cpp` and the shotguns.
//!
//! Scripts read and write most of these numbers through the functions of `CWeapon`.

use super::magazine;
use crate::game_sound::{item, item_count};
use crate::gear::attachments::{hung, more_degrees, per_minute};
use crate::gear::optics::{self, zoomed};
use super::states;
use crate::gunplay::point;
use crate::math::scalar::{deg2rad, is_zero};
use crate::math::random::Shared;
use crate::math::{Matrix, Vec3, EPS, EPS_L, EPS_S};
use crate::mutants::settings::{if_there, needed, Value};
use crate::shooting::{self, powers};
use crate::net_packet::i_floor;
use crate::weather_config::Section;
use core::ffi::{c_char, CStr};
use core::ptr::null;
use std::ffi::CString;

/// `CameraRecoil`: how a shot moves the camera, and how it comes back
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recoil {
    pub relax: f32,
    pub relax_of_stalkers: f32,
    pub spread: f32,
    pub spread_more: f32,
    pub spread_part: f32,
    pub most_up: f32,
    pub most_aside: f32,
    pub step_aside: f32,
    pub returns: bool,
    pub stops_returning: bool,
}

impl Recoil {
    /// As the camera of the player takes it
    pub(crate) fn for_camera(&self) -> &crate::weapon::CameraRecoil {
        const { assert!(size_of::<Recoil>() == size_of::<crate::weapon::CameraRecoil>()) };
        // SAFETY: the same numbers in the same order
        unsafe { &*core::ptr::from_ref(self).cast() }
    }

    const NEW: Recoil = Recoil {
        relax: EPS_L,
        relax_of_stalkers: EPS_L,
        spread: EPS,
        spread_more: 0.0,
        spread_part: 1.0,
        most_up: EPS,
        most_aside: EPS,
        step_aside: 0.0,
        returns: false,
        stops_returning: false,
    };
}

/// `SilencerKoeffs`: what a silencer multiplies
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silencer {
    pub power: f32,
    pub impulse: f32,
    pub bullet_speed: f32,
    pub spread: f32,
    pub addon: Addon,
    pub wear: f32,
}

/// `ScopeKoeffs`, `LauncherKoeffs`: what every addon multiplies
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Addon {
    pub recoil: f32,
    pub recoil_more: f32,
    pub sway: f32,
    pub sway_by_turn: f32,
    pub sway_by_speed: f32,
    pub crosshair: f32,
    pub zoom_time: f32,
}

impl Addon {
    pub const NONE: Addon =
        Addon { recoil: 1.0, recoil_more: 1.0, sway: 1.0, sway_by_turn: 1.0, sway_by_speed: 1.0, crosshair: 1.0, zoom_time: 1.0 };

    fn read(from: &Section) -> Addon {
        let part = |key| factor(from, key);
        Addon {
            recoil: part(c"cam_dispersion_k"),
            recoil_more: part(c"cam_dispersion_inc_k"),
            sway: part(c"PDM_disp_base_k"),
            sway_by_turn: part(c"PDM_disp_accel_k"),
            sway_by_speed: part(c"PDM_disp_vel_k"),
            crosshair: part(c"crosshair_inertion_k"),
            zoom_time: part(c"zoom_rotate_time_k"),
        }
    }
}

/// No addon changes anything by more than this.
fn factor(from: &Section, key: &CStr) -> f32 {
    if_there(from, key).unwrap_or(1.0_f32).clamp(0.01, 2.0)
}

impl Silencer {
    pub const NONE: Silencer = Silencer { power: 1.0, impulse: 1.0, bullet_speed: 1.0, spread: 1.0, addon: Addon::NONE, wear: 1.0 };

    fn read(from: &Section) -> Silencer {
        Silencer {
            power: factor(from, c"bullet_hit_power_k"),
            impulse: factor(from, c"bullet_hit_impulse_k"),
            bullet_speed: factor(from, c"bullet_speed_k"),
            spread: factor(from, c"fire_dispersion_base_k"),
            addon: Addon::read(from),
            wear: factor(from, c"condition_shot_dec_k"),
        }
    }
}

/// The light of a shot
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    color: [f32; 4],
    range: f32,
    color_varies: f32,
    range_varies: f32,
    pub lasts: f32,
    pub left: f32,
}

impl Light {
    /// Of something that has none
    pub const OUT: Light = Light { color: [0.0; 4], range: 0.0, color_varies: 0.0, range_varies: 0.0, lasts: 0.0, left: -1.0 };

    /// Without a silencer
    pub fn read(from: &Section) -> Light {
        Light::read_keys(from, [c"light_color", c"light_range", c"light_var_color", c"light_var_range", c"light_time"])
    }

    fn read_keys(from: &Section, keys: [&CStr; 5]) -> Light {
        let [r, g, b] = needed(from, keys[0]);
        Light {
            color: [r, g, b, 1.0],
            range: needed(from, keys[1]),
            color_varies: needed(from, keys[2]),
            range_varies: needed(from, keys[3]),
            lasts: needed(from, keys[4]),
            left: -1.0,
        }
    }

    /// `Light_Start`: how it shines at first
    pub fn shot(&mut self, random: &Shared) -> shooting::Light {
        self.left = self.lasts;
        // Arguments of one call: the last one is drawn first.
        let mut color = [self.color[0], self.color[1], self.color[2]];
        for part in color.iter_mut().rev() {
            *part += random.rand_fs(self.color_varies);
        }
        shooting::Light {
            color,
            range: self.range + random.rand_fs(self.range_varies),
        }
    }
}

/// `SPDM`: how the hands of the player sway
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sway {
    pub base: f32,
    pub by_speed: f32,
    pub by_turn: f32,
    pub crouched: f32,
    pub crouched_still: f32,
    pub of_pellets: f32,
}

/// How far bullets stray because of the one who shoots: factors of the weapon, silencer, scope and launcher
pub struct Swayed {
    pub still: [f32; 4],
    pub by_speed: [f32; 4],
    pub by_turn: [f32; 4],
    pub crouched: f32,
    pub crouched_still: f32,
    pub of_pellets: f32,
}

impl Swayed {
    /// Without a weapon
    pub const NONE: Swayed = Swayed { still: [1.0; 4], by_speed: [1.0; 4], by_turn: [1.0; 4], crouched: 1.0, crouched_still: 1.0, of_pellets: 1.0 };
}

/// Turned by these angles in degrees, and there
pub fn place([x, y, z]: [f32; 3], angles: [f32; 3]) -> Matrix {
        let [h, p, b] = angles.map(|angle| angle * (core::f32::consts::PI / 180.0));
        hung(Vec3::new(h, p, b), Vec3::new(x, y, z))
}

impl Numbers {
    pub fn swayed(&self) -> Swayed {
        let parts = [&self.silencer_now.addon, &self.scope_now, &self.launcher_now];
        let with = |own, of: fn(&Addon) -> f32| [own, of(parts[0]), of(parts[1]), of(parts[2])];
        let own = &self.sway;
        Swayed {
            still: with(own.base, |a| a.sway),
            by_speed: with(own.by_speed, |a| a.sway_by_speed),
            by_turn: with(own.by_turn, |a| a.sway_by_turn),
            crouched: own.crouched,
            crouched_still: own.crouched_still,
            of_pellets: own.of_pellets,
        }
    }
}

/// `first_bullet_controller`: the first one goes straighter, but not in single player.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FirstBullet {
    pub last_shot: u32,
    pub pause: u32,
    pub spread: f32,
    pub most_speed: f32,
    pub is_used: bool,
}

/// `SZoomParams`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zoom {
    /// The widest that a scope which can change it allows
    pub widest: f32,
    pub steps: f32,
    pub now: f32,
    /// How long it takes to aim
    pub time: f32,
    /// Of the weapon itself
    pub base: f32,
    /// Of what it aims through
    pub scope: f32,
    /// From 0 to 1 while the weapon is raised to the eye
    pub raised: f32,
    pub lens: f32,
    pub focus: [f32; 3],
    pub reload_focus: [f32; 4],
    pub empty_reload_focus: [f32; 4],
    /// It can be changed in steps. The others: with the sights, the second sights and the launcher.
    pub changes: i32,
    pub changes_first: i32,
    pub changes_second: i32,
    pub changes_launcher: i32,
    pub can: bool,
    pub hides_crosshair: bool,
    pub has_focus: bool,
    pub on: bool,
}

/// A text that the config keeps for as long as the game runs. Null if there is none.
pub type Text = *const c_char;

fn kept(text: Option<&CStr>) -> Text {
    text.filter(|text| !text.is_empty()).map_or(null(), CStr::as_ptr)
}

/// `SafemodeAnm`: how the hands move when the weapon is lowered, and when it is raised again
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SafeMotion {
    pub name: Text,
    pub power: f32,
    pub speed: f32,
}

/// `eAddonDisabled`...
pub const PERMANENT: u32 = 1;
pub const ATTACHABLE: u32 = 2;

/// All numbers of something that shoots. The parts of a weapon mean nothing for others.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    /// Bones on the back of a stalker
    pub strap_bones: [Text; 2],
    pub silencer_flame: Text,
    pub silencer_smoke: Text,
    pub safe_motions: [SafeMotion; 2],
    pub empty_click: Text,

    // ---- whatever shoots ----
    /// Seconds between two shots
    pub shot_time: f32,
    pub mode_shot_time: f32,
    /// For each difficulty, the easiest first
    pub power: [f32; 4],
    pub critical_power: [f32; 4],
    pub impulse: f32,
    pub bullet_speed: f32,
    pub distance: f32,
    /// An angle
    pub spread: f32,
    pub air_resistance: f32,
    pub light: Light,
    pub shell_point: [f32; 3],
    /// Of the addons that belong to it, and of those that are on it now
    pub silencer: Silencer,
    pub silencer_now: Silencer,
    pub scope: Addon,
    pub scope_now: Addon,
    pub launcher: Addon,
    pub launcher_now: Addon,

    // ---- weapons ----
    pub recoil: Recoil,
    pub aimed_recoil: Recoil,
    pub sway: Sway,
    pub crosshair_inertion: f32,
    pub first_bullet: FirstBullet,
    /// How much worse it shoots when it is worn out
    pub spread_by_wear: f32,
    /// It jams below the first condition, and with what chance; at the second it is worst.
    pub jams_from: f32,
    pub jams_to: f32,
    pub jam_chance: f32,
    pub worst_jam_chance: f32,
    pub wear_in_queue: f32,
    pub wear: f32,
    pub fire_point: [f32; 3],
    pub second_fire_point: [f32; 3],
    pub silencer_fire_point: [f32; 3],
    pub armor_piercing: f32,
    pub least_radius: f32,
    pub most_radius: f32,
    pub zoom: Zoom,
    pub zoom_time_factor: f32,
    /// What it was set to in steps
    pub zoom_kept: f32,
    pub hit_probability: [f32; 4],
    pub lower_time: f32,
    pub aimed_hud_fov: f32,
    pub wall_range: f32,
    /// How well a stalker sees with it
    pub sight_range: f32,
    pub sight_fov: f32,
    pub remove_time: u32,
    pub spawns_ammo: i32,
    pub silencer_icon: [i32; 2],
    pub launcher_icon: [i32; 2],
    pub scope_status: u32,
    pub silencer_status: u32,
    pub launcher_status: u32,
    pub hands: u32,
    pub main_kind: u32,
    pub kind: u32,
    pub offset: Matrix,
    pub back_offset: Matrix,
    /// Of those that are shot with an even spread
    pub steady_shots: i32,
    pub steady_speed: f32,
    pub usual_mode: i32,
    pub empty_click_speed: f32,
    pub empty_click_power: f32,
    /// How many shots per minute a stalker fires, for a launcher with a magazine. 0: as many as anyone
    pub npc_rate: f32,

    pub cycles_down: bool,
    pub has_light: bool,
    pub one_hand: bool,
    pub engine_addons: bool,
    pub engine_zoom: bool,
    pub other_aim: bool,
    pub modular: bool,
    pub can_be_lowered: bool,
    pub can_hang: bool,
    pub tracers: bool,
    pub silenced_tracers: bool,
    pub tracer_color: u8,
    pub whole_shot_motion: bool,
    pub uses_fire_point: bool,
    pub uses_aim_point: bool,
    pub was_aimed: bool,
    pub strict_marks: bool,
    /// Of cartridges, whose bones are hidden one by one
    pub has_belt: bool,
}

impl Numbers {
    /// How long it takes to aim, with all that is attached
    pub fn time_to_aim(&self) -> f32 {
        self.zoom.time * self.silencer_now.addon.zoom_time * self.scope_now.zoom_time * self.launcher_now.zoom_time
    }
}

impl Default for Numbers {
    /// Those of the constructors; the others are read before anything uses them.
    fn default() -> Numbers {
        Numbers {
            strap_bones: [null(); 2],
            silencer_flame: null(),
            silencer_smoke: null(),
            safe_motions: [SafeMotion { name: null(), power: 0.0, speed: 0.0 }; 2],
            empty_click: null(),
            shot_time: 0.0,
            mode_shot_time: 0.0,
            power: [0.0; 4],
            critical_power: [0.0; 4],
            impulse: 0.0,
            bullet_speed: 1000.0,
            distance: 0.0,
            spread: 0.0,
            air_resistance: 0.0,
            light: Light::default(),
            shell_point: [0.0; 3],
            silencer: Silencer::NONE,
            silencer_now: Silencer::NONE,
            scope: Addon::NONE,
            scope_now: Addon::NONE,
            launcher: Addon::NONE,
            launcher_now: Addon::NONE,
            recoil: Recoil::NEW,
            aimed_recoil: Recoil::NEW,
            sway: Sway::default(),
            crosshair_inertion: 0.0,
            first_bullet: FirstBullet::default(),
            spread_by_wear: 0.0,
            jams_from: 0.0,
            jams_to: 0.0,
            jam_chance: 0.0,
            worst_jam_chance: 0.0,
            wear_in_queue: 0.0,
            wear: 0.0,
            fire_point: [0.0; 3],
            second_fire_point: [0.0; 3],
            silencer_fire_point: [0.0; 3],
            armor_piercing: 1.0,
            least_radius: 0.0,
            most_radius: 0.0,
            zoom: Zoom::default(),
            zoom_time_factor: 0.0,
            zoom_kept: 0.0,
            hit_probability: [0.0; 4],
            lower_time: 0.0,
            aimed_hud_fov: 0.0,
            wall_range: 0.0,
            sight_range: 0.0,
            sight_fov: 0.0,
            remove_time: 0,
            spawns_ammo: 0,
            silencer_icon: [0; 2],
            launcher_icon: [0; 2],
            scope_status: 0,
            silencer_status: 0,
            launcher_status: 0,
            hands: 0,
            main_kind: u32::MAX,
            kind: u32::MAX,
            offset: Matrix::IDENTITY,
            back_offset: Matrix::IDENTITY,
            steady_shots: 0,
            steady_speed: 0.0,
            usual_mode: 0,
            empty_click_speed: 0.0,
            empty_click_power: 0.0,
            npc_rate: 0.0,
            cycles_down: false,
            has_light: false,
            one_hand: false,
            engine_addons: true,
            engine_zoom: true,
            other_aim: false,
            modular: false,
            can_be_lowered: false,
            can_hang: false,
            tracers: false,
            silenced_tracers: false,
            tracer_color: 0,
            whole_shot_motion: false,
            uses_fire_point: false,
            uses_aim_point: false,
            was_aimed: false,
            strict_marks: false,
            has_belt: false,
        }
    }
}

/// Names that the game keeps as shared strings: `xr_rs_gear::Name`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    ShellParticles,
    Flame,
    Smoke,
    ShotParticles,
    LauncherFlame,
    Silencer,
    Launcher,
    ZoomEffect,
    AliveDetector,
    ScopeTexture,
    SecondScopeTexture,
    Rocket,
}

/// Lists of names: `xr_rs_gear::List`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Ammo,
    /// Of the launcher, or of the rifle while the launcher is in use
    OtherAmmo,
    BulletBones,
    /// On the weapon, which Rust holds
    Scopes,
}

/// Numbers that are kept elsewhere: `xr_rs_gear::Place`. The three points are those of the hands on the screen.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// How fast the hands follow, also while aiming
    Inertion,
    AimedInertion,
    FirePoint,
    SecondFirePoint,
    SilencerFirePoint,
    LaunchSpeed,
}

/// `xr_rs_gear::Noise`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noise {
    Show,
    Hide,
    Shot,
    EmptyClick,
    Reload,
    EmptyReload,
    JamReload,
    Open,
    AddCartridge,
    Close,
}

/// `xr_rs_gear::NumberDeed`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// The log: a point of this many numbers
    WrongPoint,
    /// The log: the hands have no motions to reload one by one
    NoShellMotions,
}

/// A sound: the line of the config and its name in the game
pub struct Sound {
    pub line: &'static CStr,
    pub name: &'static CStr,
    /// Only one at a time
    pub alone: bool,
    pub kind: Noise,
}

const fn sound(line: &'static CStr, name: &'static CStr, alone: bool, kind: Noise) -> Sound {
    Sound { line, name, alone, kind }
}

/// What the game does while configs are read
pub trait Keeper {
    /// None, or an empty text: there is no such name.
    fn keep(&mut self, name: Name, text: Option<&CStr>);
    /// Before the first item of a list
    fn begin(&mut self, list: List);
    fn add(&mut self, list: List, text: &CStr);
    /// All in one text. The answer is how many there are.
    fn fire_modes(&mut self, text: &CStr) -> usize;
    /// None if there is no such thing now
    fn number(&mut self, place: Place) -> Option<&mut f32>;
    fn put_point(&mut self, place: Place, point: [f32; 3]);
    fn load(&mut self, section: &CStr, sound: &Sound);
    fn forget(&mut self, sound: &Sound);
    fn has(&mut self, sound: &Sound) -> bool;
    /// Whether the line names a sound that exists
    fn exists(&mut self, section: &CStr, sound: &Sound) -> bool;
    fn tell(&mut self, deed: Deed, line: &CStr, number: i32);
}

/// The particles of something that shoots and is no weapon, and nothing else of its section
#[derive(Default)]
pub struct ShotNames {
    pub shells: CString,
    pub flame: CString,
    pub smoke: CString,
    pub shot: CString,
}

impl Keeper for ShotNames {
    fn keep(&mut self, name: Name, text: Option<&CStr>) {
        let to = match name {
            Name::ShellParticles => &mut self.shells,
            Name::Flame => &mut self.flame,
            Name::Smoke => &mut self.smoke,
            Name::ShotParticles => &mut self.shot,
            _ => return,
        };
        *to = text.unwrap_or_default().to_owned();
    }
    fn begin(&mut self, _: List) {}
    fn add(&mut self, _: List, _: &CStr) {}
    fn fire_modes(&mut self, _: &CStr) -> usize {
        0
    }
    fn number(&mut self, _: Place) -> Option<&mut f32> {
        None
    }
    fn put_point(&mut self, _: Place, _: [f32; 3]) {}
    fn load(&mut self, _: &CStr, _: &Sound) {}
    fn forget(&mut self, _: &Sound) {}
    fn has(&mut self, _: &Sound) -> bool {
        false
    }
    fn exists(&mut self, _: &CStr, _: &Sound) -> bool {
        false
    }
    fn tell(&mut self, _: Deed, _: &CStr, _: i32) {}
}

/// Where the numbers come from: the section of the weapon, and that of its hands
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub weapon: Section<'a>,
    pub name: &'a CStr,
    pub hands: Section<'a>,
}

/// `r_string`, where an empty text is none.
fn text<'a>(from: &Section<'a>, key: &CStr) -> Option<&'a CStr> {
    from.ask_text(key, false).filter(|text| !text.is_empty())
}

/// `r_string_wb`
pub(super) fn without_quotes(text: &CStr) -> CString {
    let mut text = text.to_bytes();
    if let [rest @ .., b'"'] = text {
        text = rest;
    }
    if let [b'"', rest @ ..] = text {
        text = rest;
    }
    CString::new(text).unwrap_or_default()
}

/// The items of a list, one after the other
fn fill(to: &mut impl Keeper, list: List, text: &CStr) {
    let text = text.to_bytes();
    for i in 0..item_count(text) {
        to.add(list, &CString::new(item(text, i, 128)).unwrap_or_default());
    }
}

fn not_nothing(x: f32, least: f32) -> f32 {
    if is_zero(x, EPS_S) { least } else { x }
}

/// `atoi` as the engine makes a flag of it: only 1 is one.
fn is_one(from: &Section, key: &CStr) -> Option<bool> {
    if_there::<u8>(from, key).map(|x| x == 1)
}

impl Numbers {
    /// `CShootingObject::Load`
    pub fn read_shooting(&mut self, from: &Section, to: &mut impl Keeper) {
        self.has_light = !if_there(from, c"light_disabled").unwrap_or(false);
        let rpm = needed(from, c"rpm");
        self.shot_time = per_minute(rpm);
        self.mode_shot_time = per_minute(if_there(from, c"rpm_mode_2").unwrap_or(rpm));
        self.cycles_down = if_there(from, c"cycle_down").unwrap_or(false);
        self.read_light(from, false);
        if let Some(name) = from.ask_text(c"shell_particles", false) {
            to.keep(Name::ShellParticles, Some(name));
            self.shell_point = needed(from, c"shell_point");
        }
        for (name, key) in
            [(Name::Flame, c"flame_particles"), (Name::Smoke, c"smoke_particles"), (Name::ShotParticles, c"shot_particles")]
        {
            if let Some(text) = from.ask_text(key, false) {
                to.keep(name, Some(text));
            }
        }
        self.air_resistance = if_there(from, c"air_resistance_factor").unwrap_or(1.0);
    }

    /// `CShootingObject::LoadLights`: with a silencer or without
    pub fn read_light(&mut self, from: &Section, silenced: bool) {
        if !self.has_light {
            return;
        }
        self.light = if silenced {
            Light::read_keys(
                from,
                [
                    c"silencer_light_color",
                    c"silencer_light_range",
                    c"silencer_light_var_color",
                    c"silencer_light_var_range",
                    c"silencer_light_time",
                ],
            )
        } else {
            Light::read(from)
        };
    }

    /// `CShootingObject::LoadFireParams`
    pub fn read_shots(&mut self, from: &Section) {
        self.spread = deg2rad(needed(from, c"fire_dispersion_base"));
        self.power = powers(without_quotes(from.ask_text(c"hit_power", true).unwrap_or_default()).to_bytes());
        self.critical_power = powers(without_quotes(from.ask_text(c"hit_power_critical", true).unwrap_or_default()).to_bytes());
        self.impulse = needed(from, c"hit_impulse");
        self.distance = needed(from, c"fire_distance");
        self.bullet_speed = needed(from, c"bullet_speed");
    }

    /// `CWeapon::LoadFireParams`, before that of whatever shoots
    pub fn read_shot_recoil(&mut self, from: &Section) {
        let angle = |key| if_there(from, key).map(deg2rad);
        self.recoil.spread = deg2rad(needed(from, c"cam_dispersion"));
        self.recoil.spread_more = angle(c"cam_dispersion_inc").unwrap_or(0.0);
        self.aimed_recoil.spread = angle(c"zoom_cam_dispersion").unwrap_or(self.recoil.spread);
        self.aimed_recoil.spread_more = angle(c"zoom_cam_dispersion_inc").unwrap_or(self.recoil.spread_more);
    }

    fn read_recoil(&mut self, from: &Section) {
        let size = |degrees: f32, least| not_nothing(deg2rad(degrees).abs(), least);
        let usual = &mut self.recoil;
        usual.returns = is_one(from, c"cam_return").unwrap_or(true);
        usual.stops_returning = is_one(from, c"cam_return_stop").unwrap_or(false);
        usual.relax = size(needed(from, c"cam_relax_speed"), EPS_L);
        usual.relax_of_stalkers = if_there(from, c"cam_relax_speed_ai").map_or(usual.relax, |x| size(x, EPS_L));
        usual.most_up = size(needed(from, c"cam_max_angle"), EPS);
        usual.most_aside = size(needed(from, c"cam_max_angle_horz"), EPS);
        usual.step_aside = deg2rad(needed(from, c"cam_step_angle_horz"));
        usual.spread_part = if_there(from, c"cam_dispersion_frac").unwrap_or(0.7_f32).abs();

        // the spread of both is read with the shots
        let usual = *usual;
        let aimed = &mut self.aimed_recoil;
        *aimed = Recoil {
            relax: if_there(from, c"zoom_cam_relax_speed").map_or(usual.relax, |x| size(x, EPS_L)),
            relax_of_stalkers: if_there(from, c"zoom_cam_relax_speed_ai").map_or(usual.relax_of_stalkers, |x| size(x, EPS_L)),
            most_up: if_there(from, c"zoom_cam_max_angle").map_or(usual.most_up, |x| size(x, EPS)),
            most_aside: if_there(from, c"zoom_cam_max_angle_horz").map_or(usual.most_aside, |x| size(x, EPS)),
            step_aside: if_there(from, c"zoom_cam_step_angle_horz").map_or(usual.step_aside, deg2rad),
            spread_part: if_there(from, c"zoom_cam_dispersion_frac").map_or(usual.spread_part, f32::abs),
            spread: aimed.spread,
            spread_more: aimed.spread_more,
            ..usual
        };
    }

    /// `CWeapon::Load` until the addons are there
    pub fn read_weapon(&mut self, from: &Section, ammo: &mut magazine::Head, to: &mut impl Keeper) {
        if let Some(flame) = from.ask_text(c"flame_particles_2", false) {
            to.keep(Name::LauncherFlame, Some(flame));
        }
        to.begin(List::Ammo);
        fill(to, List::Ammo, from.ask_text(c"ammo_class", true).unwrap_or_default());
        ammo.loaded = needed(from, c"ammo_elapsed");
        ammo.size = needed(from, c"ammo_mag_size");

        self.read_recoil(from);
        self.sway = Sway {
            base: needed(from, c"PDM_disp_base"),
            by_speed: needed(from, c"PDM_disp_vel_factor"),
            by_turn: needed(from, c"PDM_disp_accel_factor"),
            crouched: needed(from, c"PDM_disp_crouch"),
            crouched_still: needed(from, c"PDM_disp_crouch_no_acc"),
            of_pellets: if_there(from, c"PDM_disp_buckshot").unwrap_or(1.0),
        };
        self.crosshair_inertion = if_there(from, c"crosshair_inertion").unwrap_or(5.91);
        let first = &mut self.first_bullet;
        first.is_used = needed(from, c"use_first_bullet");
        if first.is_used {
            first.spread = needed(from, c"first_bullet_dispertion");
            first.pause = needed(from, c"first_bullet_timeout");
            first.most_speed = needed(from, c"first_bullet_velocity_limit");
        }

        self.spread_by_wear = needed(from, c"fire_dispersion_condition_factor");
        self.jams_from = needed(from, c"misfire_start_condition");
        self.jams_to = if_there(from, c"misfire_end_condition").unwrap_or(0.0);
        self.jam_chance = if_there(from, c"misfire_start_prob").unwrap_or(0.0);
        self.worst_jam_chance = needed(from, c"misfire_end_prob");
        self.wear = needed(from, c"condition_shot_dec");
        self.wear_in_queue = if_there(from, c"condition_queue_shot_dec").unwrap_or(self.wear);

        self.fire_point = needed(from, c"fire_point");
        self.second_fire_point = if_there(from, c"fire_point2").unwrap_or(self.fire_point);
        self.silencer_fire_point = if_there(from, c"fire_point_silencer").unwrap_or(self.fire_point);
        self.hands = needed(from, c"hand_dependence");
        self.one_hand = if_there(from, c"single_handed").unwrap_or(true);
        self.least_radius = needed(from, c"min_radius");
        self.most_radius = needed(from, c"max_radius");

        self.scope_status = needed(from, c"scope_status");
        self.silencer_status = needed(from, c"silencer_status");
        self.launcher_status = needed(from, c"grenade_launcher_status");
        self.engine_addons = if_there(from, c"use_engine_attachments").unwrap_or(true);
        self.engine_zoom = if_there(from, c"handle_zoom_parameters").unwrap_or(true);
        self.other_aim = if_there(from, c"use_alt_aim_hud").unwrap_or(false);
        self.zoom.can = needed(from, c"zoom_enabled");
        self.zoom.time = needed(from, c"zoom_rotate_time");
        self.zoom_time_factor = if_there(from, c"zoom_rotate_modifier").unwrap_or(1.0);
        self.zoom.base = if_there(from, c"scope_zoom_factor").unwrap_or(0.0);
        self.modular = if_there(from, c"modular_attachments").unwrap_or(false);
        if self.scope_status == ATTACHABLE {
            self.read_scopes(from, to);
        }
        if self.silencer_status == ATTACHABLE {
            self.read_silencer(from, to);
        }
        if self.launcher_status == ATTACHABLE {
            self.read_launcher(from, to);
        }
    }

    /// Which scopes fit. An upgrade adds to them, if they are not parts that belong together.
    fn read_scopes(&mut self, from: &Section, to: &mut impl Keeper) {
        if self.modular {
            let group = from.ask_text(c"modular_scope_group", true).unwrap_or_default();
            fill(to, List::Scopes, from.other(group).ask_text(c"scopes", true).unwrap_or_default());
        } else if let Some(scopes) = from.ask_text(c"scopes_sect", false) {
            fill(to, List::Scopes, scopes);
        } else {
            to.add(List::Scopes, from.name());
        }
    }

    fn read_silencer(&mut self, from: &Section, to: &mut impl Keeper) {
        to.keep(Name::Silencer, from.ask_text(c"silencer_name", true));
        self.silencer_icon = [needed(from, c"silencer_x"), needed(from, c"silencer_y")];
    }

    fn read_launcher(&mut self, from: &Section, to: &mut impl Keeper) {
        to.keep(Name::Launcher, from.ask_text(c"grenade_launcher_name", true));
        self.launcher_icon = [needed(from, c"grenade_launcher_x"), needed(from, c"grenade_launcher_y")];
    }

    /// The rest of `CWeapon::Load`. The answer is whether the weapon wears out.
    pub fn read_weapon_rest(&mut self, from: &Source, to: &mut impl Keeper) -> bool {
        const NOWHERE: f32 = -1.0;
        const EASY_TO_HARD: [&CStr; 4] =
            [c"hit_probability_gd_novice", c"hit_probability_gd_stalker", c"hit_probability_gd_veteran", c"hit_probability_gd_master"];
        let (from, hands) = (&from.weapon, &from.hands);
        self.remove_time = if_there(from, c"weapon_remove_time").unwrap_or(60_000);
        self.spawns_ammo = if_there(from, c"auto_spawn_ammo").unwrap_or(true).into();
        self.zoom.lens = if_there(from, c"scope_lense_fov").unwrap_or(0.0);
        self.zoom.hides_crosshair = if_there(hands, c"zoom_hide_crosshair").unwrap_or(true);
        self.zoom.focus = if_there(from, c"zoom_dof").unwrap_or([NOWHERE; 3]);
        self.zoom.has_focus = !self.zoom.focus.iter().all(|x| (NOWHERE - x).abs() < EPS_L);
        self.zoom.reload_focus = if_there(from, c"reload_dof").unwrap_or([NOWHERE; 4]);
        self.zoom.empty_reload_focus = if_there(from, c"reload_empty_dof").unwrap_or([NOWHERE; 4]);
        self.tracers = if_there(from, c"tracers").unwrap_or(true);
        self.tracer_color = if_there(from, c"tracers_color_ID").unwrap_or(u8::MAX);
        self.silenced_tracers = if_there(from, c"silenced_tracers").unwrap_or(false);
        self.hit_probability = EASY_TO_HARD.map(|key| if_there(from, key).unwrap_or(1.0));
        self.zoom.changes = if_there(from, c"scope_dynamic_zoom").unwrap_or(false).into();
        to.keep(Name::ZoomEffect, None);
        to.keep(Name::AliveDetector, None);
        self.armor_piercing = if_there(from, c"ap_modifier").unwrap_or(1.0);
        self.can_be_lowered = if_there(from, c"can_be_lowered").unwrap_or(false);
        self.lower_time = if_there(from, c"weapon_lower_speed").unwrap_or(1.0);
        self.aimed_hud_fov = if_there(from, c"hud_fov_aim_factor").unwrap_or(1.0);

        self.safe_motions = [
            (c"safemode_anm", c"safemode_anm_power", c"safemode_anm_speed"),
            (c"safemode_anm2", c"safemode_anm_power2", c"safemode_anm_speed2"),
        ]
        .map(|(name, power, speed)| SafeMotion {
            name: kept(hands.ask_text(name, false)),
            power: if_there(hands, power).unwrap_or(1.0),
            speed: if_there(hands, speed).unwrap_or(1.0),
        });
        self.whole_shot_motion = if_there(hands, c"rpm_anim_fix").unwrap_or(true);
        self.wall_range = if_there(from, c"nearwall_zoomed_range").unwrap_or(0.04);
        self.uses_fire_point = if_there(from, c"firepos").unwrap_or(true);
        self.uses_aim_point = if_there(from, c"aimpos").unwrap_or(true);
        if_there(from, c"use_condition").unwrap_or(true)
    }

    /// `CWeapon::reload`: where it is in the hand and on the back of a stalker. `scope` is the one that is on it. How far
    /// and wide a stalker sees with any item is already there.
    pub fn read_places(&mut self, from: &Section, scope: Option<&Section>) {
        let bones = [c"strap_bone0", c"strap_bone1"].map(|key| from.ask_text(key, false));
        self.can_hang = bones.iter().all(Option::is_some);
        for (to, bone) in self.strap_bones.iter_mut().zip(bones) {
            if bone.is_some() {
                *to = kept(bone);
            }
        }
        let seen = |key, usual| scope.and_then(|scope| if_there(scope, key)).unwrap_or(usual);
        self.sight_range = seen(c"holder_range_modifier", self.sight_range);
        self.sight_fov = seen(c"holder_fov_modifier", self.sight_fov);

        self.offset = place(needed(from, c"position"), needed(from, c"orientation"));
        self.back_offset = self.offset;
        match (if_there(from, c"strap_position"), if_there(from, c"strap_orientation")) {
            (Some(position), Some(angles)) => self.back_offset = place(position, angles),
            _ => self.can_hang = false,
        }
        self.main_kind = if_there(from, c"ef_main_weapon_type").unwrap_or(u32::MAX);
        self.kind = if_there(from, c"ef_weapon_type").unwrap_or(u32::MAX);
    }

    /// `CWeaponMagazined::Load`
    pub fn read_magazined(&mut self, from: &Source, states: &mut states::Head, to: &mut impl Keeper) {
        let (own, hands) = (&from.weapon, &from.hands);
        load(from, &SOUNDS, to);
        if self.takes_silencer() {
            for (key, to) in self.silencer_particles() {
                if let Some(text) = own.ask_text(key, false) {
                    *to = kept(Some(text));
                }
            }
            load(from, &SILENCER_SOUNDS, to);
        }
        self.steady_shots = if_there(own, c"base_dispersioned_bullets_count").unwrap_or(0_u8).into();
        self.steady_speed = if_there(own, c"base_dispersioned_bullets_speed").unwrap_or(self.bullet_speed);
        states.has_modes = false;
        if let Some(modes) = own.ask_text(c"fire_modes", false) {
            states.has_modes = true;
            states.mode = to.fire_modes(modes) as i32 - 1;
            self.usual_mode = if_there::<i32>(own, c"preffered_fire_mode").map_or(-1, |mode| (mode as i16).into());
        }
        self.empty_click = kept(hands.ask_text(c"empty_click_anm", false));
        if !self.empty_click.is_null() {
            self.empty_click_speed = if_there(hands, c"empty_click_anm_speed").unwrap_or(1.0);
            self.empty_click_power = if_there(hands, c"empty_click_anm_power").unwrap_or(1.0);
        }
        self.strict_marks = if_there(own, c"use_strict_reload_mark").unwrap_or(false);
        if let Some(bones) = own.ask_text(c"bullet_bones", false) {
            self.has_belt = true;
            fill(to, List::BulletBones, bones);
        }
    }

    fn silencer_particles(&mut self) -> [(&'static CStr, &mut Text); 2] {
        [(c"silencer_flame_particles", &mut self.silencer_flame), (c"silencer_smoke_particles", &mut self.silencer_smoke)]
    }

    fn takes_silencer(&self) -> bool {
        matches!(self.silencer_status, PERMANENT | ATTACHABLE) || !self.engine_addons
    }

    /// `LoadSilencerKoeffs`, `LoadScopeKoeffs`, `LoadLauncherKoeffs`
    pub fn read_silencer_factors(&mut self, silencer: &Section) {
        self.silencer = Silencer::read(silencer);
    }
    pub fn read_scope_factors(&mut self, scope: &Section) {
        self.scope = Addon::read(scope);
    }
    pub fn read_launcher_factors(&mut self, launcher: &Section) {
        self.launcher = Addon::read(launcher);
    }

    /// `CWeaponMagazined::InitAddons`: through the scope that is on it now
    pub fn read_scope(&mut self, scope: &Section, to: &mut impl Keeper) {
        self.zoom.scope = needed(scope, c"scope_zoom_factor");
        to.keep(Name::ZoomEffect, scope.ask_text(c"scope_nightvision", false));
        self.zoom.changes = if_there(scope, c"scope_dynamic_zoom").unwrap_or(false).into();
        to.keep(Name::AliveDetector, scope.ask_text(c"scope_alive_detector", false));
        self.zoom.steps = if_there(scope, c"zoom_step_count").unwrap_or(0.0);
        self.zoom_kept = self.zoom.scope;
    }

    /// `CWeaponMagazinedWGrenade::Load`
    pub fn read_grenades(&mut self, from: &Source, ammo: &mut magazine::Head, to: &mut impl Keeper) {
        for sound in &LAUNCHER_SOUNDS {
            to.load(from.name, sound);
        }
        let from = &from.weapon;
        to.keep(Name::LauncherFlame, from.ask_text(c"grenade_flame_particles", true));
        if self.launcher_status == PERMANENT {
            self.read_launch_speed(from, to);
        }
        to.begin(List::OtherAmmo);
        fill(to, List::OtherAmmo, from.ask_text(c"grenade_class", true).unwrap_or_default());
        ammo.other_size = ammo.size;
    }

    /// Of a launcher, from its own config or that of the weapon that it belongs to
    pub fn read_launch_speed(&mut self, from: &Section, to: &mut impl Keeper) {
        let speed = needed(from, c"grenade_vel");
        if let Some(to) = to.number(Place::LaunchSpeed) {
            *to = speed;
        }
    }

    /// `CWeaponRPG7::Load`
    pub fn read_rocket(&mut self, from: &Section, to: &mut impl Keeper) {
        self.zoom.scope = needed(from, c"max_zoom_factor");
        to.keep(Name::Rocket, from.ask_text(c"rocket_class", true));
    }
}

/// `m_sounds.LoadSound`, for some only if the config has the line
fn load(from: &Source, sounds: &[(bool, Sound)], to: &mut impl Keeper) {
    for (needed, sound) in sounds {
        if *needed || text(&from.weapon, sound.line).is_some() {
            to.load(from.name, sound);
        }
    }
}

/// The sounds that every weapon with a magazine needs, and those that it may have. `true`: must be there.
const SOUNDS: [(bool, Sound); 20] = [
    (true, sound(c"snd_draw", c"sndShow", true, Noise::Show)),
    (true, sound(c"snd_holster", c"sndHide", true, Noise::Hide)),
    (true, sound(c"snd_shoot", c"sndShot", false, Noise::Shot)),
    (false, sound(c"snd_shoot_actor", c"sndShotActor", false, Noise::Shot)),
    (false, sound(c"snd_shoot_actor_first", c"sndShotActorFirst", false, Noise::Shot)),
    (false, sound(c"snd_shot_misfire", c"sndShotMisfire", false, Noise::Shot)),
    (false, sound(c"snd_shot_misfire_actor", c"sndShotMisfireActor", false, Noise::Shot)),
    (true, sound(c"snd_empty", c"sndEmptyClick", true, Noise::EmptyClick)),
    (true, sound(c"snd_reload", c"sndReload", true, Noise::Reload)),
    (false, sound(c"snd_reload_empty", c"sndReloadEmpty", true, Noise::EmptyReload)),
    (false, sound(c"snd_reload_misfire", c"sndReloadMisfire", true, Noise::JamReload)),
    (false, sound(c"snd_switch_mode", c"sndSwitchMode", true, Noise::EmptyClick)),
    (false, sound(c"snd_misfire", c"sndClickMisfire", true, Noise::EmptyClick)),
    (false, sound(c"snd_reload_actor", c"sndReloadActor", true, Noise::Reload)),
    (false, sound(c"snd_reload_empty_actor", c"sndReloadEmptyActor", true, Noise::EmptyReload)),
    (false, sound(c"snd_reload_misfire_actor", c"sndReloadMisfireActor", true, Noise::JamReload)),
    (false, sound(c"snd_empty_actor", c"sndEmptyClickActor", true, Noise::EmptyClick)),
    (false, sound(c"snd_misfire_actor", c"sndClickMisfireActor", true, Noise::EmptyClick)),
    (false, sound(c"snd_draw_actor", c"sndShowActor", true, Noise::Show)),
    (false, sound(c"snd_holster_actor", c"sndHideActor", true, Noise::Hide)),
];

/// Those with a silencer
const SILENCER_SOUNDS: [(bool, Sound); 5] = [
    (true, sound(c"snd_silncer_shot", c"sndSilencerShot", false, Noise::Shot)),
    (false, sound(c"snd_silncer_shot_actor", c"sndSilencerShotActor", false, Noise::Shot)),
    (false, sound(c"snd_silncer_shoot_actor_first", c"sndSilencerShotActorFirst", false, Noise::Shot)),
    (false, sound(c"snd_silncer_shot_misfire", c"sndSilencerShotMisfire", false, Noise::Shot)),
    (false, sound(c"snd_silncer_shot_misfire_actor", c"sndSilencerShotMisfireActor", false, Noise::Shot)),
];

const LAUNCHER_SOUNDS: [Sound; 3] = [
    sound(c"snd_shoot_grenade", c"sndShotG", true, Noise::Shot),
    sound(c"snd_reload_grenade", c"sndReloadG", true, Noise::Reload),
    sound(c"snd_switch", c"sndSwitch", true, Noise::Reload),
];

/// What an upgrade brings instead of the sounds of the weapon
const UPGRADE_SOUNDS: [Sound; 8] = [
    sound(c"snd_draw", c"sndShow", false, Noise::Show),
    sound(c"snd_holster", c"sndHide", false, Noise::Hide),
    sound(c"snd_shoot", c"sndShot", false, Noise::Shot),
    sound(c"snd_shoot_actor", c"sndShotActor", false, Noise::Shot),
    sound(c"snd_shoot_actor_first", c"sndShotActorFirst", false, Noise::Shot),
    sound(c"snd_empty", c"sndEmptyClick", false, Noise::EmptyClick),
    sound(c"snd_reload", c"sndReload", true, Noise::Reload),
    sound(c"snd_reload_empty", c"sndReloadEmpty", true, Noise::EmptyReload),
];

/// The sounds of a reload one by one
const SHELL_SOUNDS: [Sound; 4] = [
    sound(c"snd_open_weapon", c"sndOpen", false, Noise::Open),
    sound(c"snd_add_cartridge", c"sndAddCartridge", false, Noise::AddCartridge),
    sound(c"snd_close_weapon", c"sndClose", false, Noise::Close),
    sound(c"snd_close_weapon_empty", c"sndCloseEmpty", false, Noise::Close),
];

const LAST_SHOT: Sound = sound(c"snd_shoot_last", c"sndShootL", false, Noise::Shot);

/// Which of the weapons that can reload one by one: `xr_rs_gear::OneByOne`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneByOne {
    Shotgun,
    AutoShotgun,
    /// A launcher whose magazine holds rockets
    Rockets,
}

/// The `Load` of `CWeaponShotgun`, `CWeaponAutomaticShotgun` and `CWeaponSSRS`: whether it reloads one by one, and
/// whether it closes after the first one if it was empty. How fast NPCs fire rockets is read by `Numbers::read_npc_rate`.
pub fn read_one_by_one(from: &Source, weapon: OneByOne, one_by_one: &mut bool, closes: &mut bool, to: &mut impl Keeper) {
    let (own, hands) = (&from.weapon, &from.hands);
    let read = if_there(own, c"tri_state_reload");
    if weapon == OneByOne::Rockets {
        *one_by_one = read.unwrap_or(false);
        let has = |key| hands.ask_text(key, false).is_some();
        if *one_by_one && !(has(c"anm_open") && has(c"anm_add_cartridge") && has(c"anm_close")) {
            to.tell(Deed::NoShellMotions, from.name, 0);
            *one_by_one = false;
        }
    } else {
        *one_by_one = read.unwrap_or(*one_by_one);
        *closes = if_there(own, c"bas_state_reload").unwrap_or(*closes);
    }
    if *one_by_one {
        for sound in &SHELL_SOUNDS {
            to.load(from.name, sound);
        }
        if weapon == OneByOne::AutoShotgun {
            to.load(from.name, &LAST_SHOT);
        }
    }
}

impl Numbers {
    /// 0: NPCs fire as fast as the weapon does.
    pub fn read_npc_rate(&mut self, own: &Section) {
        self.npc_rate = if_there(own, c"ai_rpm").unwrap_or(0.0);
    }
}

// ---- upgrades --------------------------------------------------------------------------------

/// One upgrade. Only asked whether it has anything for this weapon if `test`.
#[derive(Clone, Copy)]
pub struct Upgrade<'a> {
    pub from: Section<'a>,
    pub name: &'a CStr,
    pub test: bool,
    /// Answer: it has something.
    pub any: bool,
    /// Answer: the addons are others now, `InitAddons` must follow.
    pub addons: bool,
}

impl<'a> Upgrade<'a> {
    /// `process_if_exists_set`
    pub(crate) fn text(&mut self, key: &CStr) -> Option<&'a CStr> {
        let text = text(&self.from, key);
        self.any |= text.is_some();
        text.filter(|_| !self.test)
    }

    pub(crate) fn value<T: Value>(&mut self, key: &CStr) -> Option<T> {
        self.text(key).map(T::parse)
    }

    pub(crate) fn set<T: Value>(&mut self, key: &CStr, to: &mut T) {
        if let Some(value) = self.value(key) {
            *to = value;
        }
    }

    /// `process_if_exists`
    pub(crate) fn add(&mut self, key: &CStr, to: &mut f32) {
        if let Some(value) = self.value::<f32>(key) {
            *to += value;
        }
    }

    /// `process_if_exists_deg2rad`
    fn turn(&mut self, key: &CStr, to: &mut f32) {
        if let Some(value) = self.value(key) {
            *to = more_degrees(*to, value);
        }
    }

    /// The same for whole numbers
    pub(crate) fn add_whole(&mut self, key: &CStr, to: &mut u32) {
        if let Some(value) = self.value::<u32>(key) {
            *to = to.wrapping_add(value);
        }
    }

    fn cartridges(&mut self, key: &CStr, to: &mut i32) {
        if let Some(value) = self.value::<i32>(key) {
            *to = to.wrapping_add(value);
        }
    }

    fn list(&mut self, key: &CStr, list: List, to: &mut impl Keeper) -> bool {
        let text = self.text(key);
        if let Some(text) = text {
            to.begin(list);
            fill(to, list, text);
        }
        text.is_some()
    }

    fn is_one(&mut self, key: &CStr, to: &mut bool) {
        if let Some(value) = self.value::<u8>(key) {
            *to = value == 1;
        }
    }
}

impl Recoil {
    fn upgrade(&mut self, by: &mut Upgrade, keys: [&CStr; 8]) {
        by.turn(keys[0], &mut self.relax);
        by.turn(keys[1], &mut self.relax_of_stalkers);
        by.turn(keys[2], &mut self.spread);
        by.turn(keys[3], &mut self.spread_more);
        by.add(keys[4], &mut self.spread_part);
        by.turn(keys[5], &mut self.most_up);
        by.turn(keys[6], &mut self.most_aside);
        by.turn(keys[7], &mut self.step_aside);
    }
}

impl Numbers {
    /// `CWeapon::install_upgrade_impl`. After this and the next two the game may have to look at the addons again.
    /// `launcher`: the weapon may have one, and whether that is in use now.
    pub fn upgrade_weapon(&mut self, by: &mut Upgrade, launcher: Option<bool>, ammo: &mut magazine::Head, to: &mut impl Keeper) {
        self.upgrade_ammo(by, launcher, ammo, to);
        self.upgrade_aim(by);
        self.upgrade_hits(by);
        for (key, place) in
            [(c"inertion_tendto_speed", Place::Inertion), (c"inertion_tendto_aim_speed", Place::AimedInertion)]
        {
            if let Some(to) = to.number(place) {
                by.add(key, to);
            }
        }
        self.upgrade_scope(by, to);
    }

    /// `install_upgrade_ammo_class`
    fn upgrade_ammo(&mut self, by: &mut Upgrade, launcher: Option<bool>, ammo: &mut magazine::Head, to: &mut impl Keeper) {
        let Some(launcher) = launcher else {
            by.cartridges(c"ammo_mag_size", &mut ammo.size);
            by.add(c"ap_modifier", &mut self.armor_piercing);
            if by.list(c"ammo_class", List::Ammo, to) {
                ammo.kind = 0;
            }
            return;
        };
        // with a launcher, a bigger magazine alone does not count as something for this weapon
        let any = by.any;
        by.cartridges(c"ammo_mag_size", &mut ammo.other_size);
        by.any = any;
        ammo.size = if launcher { 1 } else { ammo.other_size };
        if by.list(c"ammo_class", if launcher { List::OtherAmmo } else { List::Ammo }, to) {
            (ammo.kind, ammo.other_kind) = (0, 0);
        }
    }

    /// `install_upgrade_disp`
    fn upgrade_aim(&mut self, by: &mut Upgrade) {
        by.add(c"fire_dispersion_condition_factor", &mut self.spread_by_wear);
        by.add(c"fire_distance", &mut self.distance);
        by.is_one(c"cam_return", &mut self.recoil.returns);
        by.is_one(c"cam_return_stop", &mut self.recoil.stops_returning);
        by.turn(c"fire_dispersion_base", &mut self.spread);
        self.recoil.upgrade(
            by,
            [
                c"cam_relax_speed",
                c"cam_relax_speed_ai",
                c"cam_dispersion",
                c"cam_dispersion_inc",
                c"cam_dispersion_frac",
                c"cam_max_angle",
                c"cam_max_angle_horz",
                c"cam_step_angle_horz",
            ],
        );
        self.aimed_recoil.upgrade(
            by,
            [
                c"zoom_cam_relax_speed",
                c"zoom_cam_relax_speed_ai",
                c"zoom_cam_dispersion",
                c"zoom_cam_dispersion_inc",
                c"zoom_cam_dispersion_frac",
                c"zoom_cam_max_angle",
                c"zoom_cam_max_angle_horz",
                c"zoom_cam_step_angle_horz",
            ],
        );
        by.add(c"PDM_disp_base", &mut self.sway.base);
        by.add(c"PDM_disp_vel_factor", &mut self.sway.by_speed);
        by.add(c"PDM_disp_accel_factor", &mut self.sway.by_turn);
        by.add(c"PDM_disp_crouch", &mut self.sway.crouched);
        by.add(c"PDM_disp_crouch_no_acc", &mut self.sway.crouched_still);
        by.add(c"PDM_disp_buckshot", &mut self.sway.of_pellets);
        by.add(c"condition_shot_dec", &mut self.wear);
        by.add(c"condition_queue_shot_dec", &mut self.wear_in_queue);
        by.add(c"misfire_start_condition", &mut self.jams_from);
        by.add(c"misfire_end_condition", &mut self.jams_to);
        by.add(c"misfire_start_prob", &mut self.jam_chance);
        by.add(c"misfire_end_prob", &mut self.worst_jam_chance);
        by.add(c"zoom_rotate_time", &mut self.zoom.time);
        by.set(c"zoom_enabled", &mut self.zoom.can);
    }

    /// `install_upgrade_hit`
    fn upgrade_hits(&mut self, by: &mut Upgrade) {
        for (key, to) in [(c"hit_power", &mut self.power), (c"hit_power_critical", &mut self.critical_power)] {
            if let Some(text) = by.text(key) {
                *to = powers(without_quotes(text).to_bytes());
            }
        }
        by.add(c"hit_impulse", &mut self.impulse);
        by.add(c"bullet_speed", &mut self.bullet_speed);
        if let Some(more) = by.value::<f32>(c"rpm") {
            self.shot_time = per_minute(per_minute(self.shot_time) + more);
        }
    }

    /// `install_upgrade_addon`, in three parts
    fn upgrade_scope(&mut self, by: &mut Upgrade, to: &mut impl Keeper) {
        if let Some(status) = by.value(c"scope_status") {
            self.scope_status = status;
            if matches!(status, ATTACHABLE | PERMANENT) {
                by.add(c"holder_range_modifier", &mut self.sight_range);
                by.add(c"holder_fov_modifier", &mut self.sight_fov);
            }
            if status == ATTACHABLE {
                if self.modular {
                    to.begin(List::Scopes);
                }
                self.read_scopes(&by.from, to);
            } else if status == PERMANENT {
                to.add(List::Scopes, by.name);
                by.addons = true;
            }
        }
    }

    pub fn upgrade_silencer(&mut self, by: &mut Upgrade, to: &mut impl Keeper) {
        let mut flag = |key, to: &mut i32| {
            if let Some(value) = by.value::<bool>(key) {
                *to = value.into();
            }
        };
        flag(c"scope_dynamic_zoom", &mut self.zoom.changes);
        for (key, name) in [(c"scope_nightvision", Name::ZoomEffect), (c"scope_alive_detector", Name::AliveDetector)] {
            if let Some(text) = by.text(key) {
                to.keep(name, Some(&without_quotes(text)));
            }
        }
        // these three alone do not count as something for this weapon
        let any = by.any;
        let mut flag = |key, to: &mut i32| {
            if let Some(value) = by.value::<bool>(key) {
                *to = value.into();
            }
        };
        flag(c"scope_dynamic_zoom", &mut self.zoom.changes_first);
        flag(c"scope_dynamic_zoom_alt", &mut self.zoom.changes_second);
        flag(c"scope_dynamic_zoom_gl", &mut self.zoom.changes_launcher);
        by.any = any;

        if let Some(status) = by.value(c"silencer_status") {
            self.silencer_status = status;
            if matches!(status, ATTACHABLE | PERMANENT) {
                self.read_silencer(&by.from, to);
            }
            by.addons = status == PERMANENT;
        }
    }

    pub fn upgrade_launcher(&mut self, by: &mut Upgrade, to: &mut impl Keeper) {
        if let Some(status) = by.value(c"grenade_launcher_status") {
            self.launcher_status = status;
            if matches!(status, ATTACHABLE | PERMANENT) {
                self.read_launcher(&by.from, to);
            }
            by.addons = status == PERMANENT;
        }
    }

    /// `CWeaponMagazined::install_upgrade_impl`, after that of every weapon. `own` is the section of the weapon.
    pub fn upgrade_magazined(&mut self, by: &mut Upgrade, own: &Source, states: &mut states::Head, to: &mut impl Keeper) {
        if let Some(modes) = by.text(c"fire_modes") {
            states.mode = to.fire_modes(modes) as i32 - 1;
        }
        by.set(c"base_dispersioned_bullets_count", &mut self.steady_shots);
        by.set(c"base_dispersioned_bullets_speed", &mut self.steady_speed);
        for sound in &UPGRADE_SOUNDS {
            replace(by, sound, to);
        }
        if self.takes_silencer() {
            // a weapon that takes a silencer only since an upgrade has not read its own particles and sounds
            for (key, to) in self.silencer_particles() {
                let found = by.text(key);
                if found.is_some() {
                    *to = kept(found);
                } else if !by.test && to.is_null() {
                    *to = kept(own.weapon.ask_text(key, false));
                }
            }
            for (_, sound) in &SILENCER_SOUNDS {
                if !replace(by, sound, to) && !by.test && !to.has(sound) && own.weapon.ask_text(sound.line, false).is_some() {
                    to.load(own.name, sound);
                }
            }
        }
        by.add(c"scope_zoom_factor", &mut self.zoom.base);
        if let Some(rpm) = by.value(c"rpm_mode_2") {
            self.mode_shot_time = per_minute(rpm);
        }
        by.set(c"cycle_down", &mut self.cycles_down);
        for (key, name) in [(c"scope_texture", Name::ScopeTexture), (c"scope_texture_alt", Name::SecondScopeTexture)] {
            if let Some(text) = by.text(key) {
                to.keep(name, Some(text));
            }
        }
    }

    /// The rest of it, once the game has looked at the scope again
    pub fn upgrade_points(&mut self, by: &mut Upgrade, to: &mut impl Keeper) {
        for (key, point) in [
            (c"fire_point", &mut self.fire_point),
            (c"fire_point2", &mut self.second_fire_point),
            (c"fire_point_silencer", &mut self.silencer_fire_point),
        ] {
            if let Some(read) = read_point(by, key, to) {
                *point = read;
            }
        }
        for (key, place) in [
            (c"hud_fire_point", Place::FirePoint),
            (c"hud_fire_point2", Place::SecondFirePoint),
            (c"hud_fire_point_silencer", Place::SilencerFirePoint),
        ] {
            if let Some(read) = read_point(by, key, to) {
                to.put_point(place, read);
            }
        }
    }
}

/// `CWeaponMagazinedWGrenade::install_upgrade_impl`, the last part. `in_use`: the launcher is.
pub fn upgrade_grenades(by: &mut Upgrade, in_use: bool, ammo: &mut magazine::Head, to: &mut impl Keeper) {
    if by.list(c"grenade_class", if in_use { List::Ammo } else { List::OtherAmmo }, to) {
        (ammo.kind, ammo.other_kind) = (0, 0);
    }
    if let Some(speed) = to.number(Place::LaunchSpeed) {
        by.add(c"launch_speed", speed);
    }
    for sound in &LAUNCHER_SOUNDS {
        if by.text(sound.line).is_some() {
            to.load(by.name, &Sound { alone: sound.alone && sound.kind != Noise::Shot, ..*sound });
        }
    }
}

/// The sound of an upgrade takes the place of the old one, if it exists.
fn replace(by: &mut Upgrade, sound: &Sound, to: &mut impl Keeper) -> bool {
    let replaces = by.text(sound.line).is_some() && to.exists(by.name, sound);
    if replaces {
        to.forget(sound);
        to.load(by.name, sound);
    }
    replaces
}

fn read_point(by: &mut Upgrade, key: &CStr, to: &mut impl Keeper) -> Option<[f32; 3]> {
    let text = by.text(key)?;
    let read = point(text.to_bytes());
    if let Err(count) = read {
        to.tell(Deed::WrongPoint, key, count as i32);
    }
    read.ok().map(|p| [p.x, p.y, p.z])
}

// ---- weight and price ------------------------------------------------------------------------

/// `CWeapon::Weight`, without its cartridges: `addons` are those on it.
pub fn weight(own: f32, addons: &[Section]) -> f32 {
    addons.iter().fold(own, |sum, addon| sum + needed::<f32>(addon, c"inv_weight"))
}

/// `CWeapon::Cost`. `loaded`: how many cartridges of which kind
pub fn price(own: u32, addons: &[Section], loaded: Option<(&Section, i32)>) -> u32 {
    let all = addons.iter().fold(own, |sum, addon| sum.wrapping_add(needed(addon, c"cost")));
    loaded.map_or(all, |(kind, count)| {
        let (cost, in_box): (f32, f32) = (needed(kind, c"cost"), needed(kind, c"box_size"));
        all.wrapping_add(i_floor(cost * (count as f32 / in_box)) as u32)
    })
}

// ---- zoom ------------------------------------------------------------------------------------

/// The kinds of aiming, `m_zoomtype`
pub const SECOND_SIGHTS: u32 = 1;
pub const LAUNCHER_SIGHTS: u32 = 2;

/// What the player has set, and what the weapon has on it: `xr_rs_gear::Sights`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Sights {
    pub fov: f32,
    /// How much closer it is without a scope, with the new zoom
    pub ironsights: f32,
    /// How many steps there are if the weapon does not say it
    pub steps: f32,
    /// How much more is seen through a lens that alone shows the zoom
    pub power: f32,
    /// Size of that lens, 0 if there is none: the one in use, and that of the sights that are chosen now
    pub lens: f32,
    pub lens_here: f32,
    /// How much slower the mouse turns the player. Also an answer.
    pub slower: f32,
    /// The numbers of the tool that places weapons in the hands: sights, launcher, second sights
    pub tool: [f32; 3],
    pub kind: u32,
    pub new_zoom: bool,
    /// Each step is the same factor
    pub by_factor: bool,
    /// Only the lens shows the zoom, or the mouse is slower with one
    pub zooms_lens: bool,
    pub slows: bool,
    pub uses_tool: bool,
    pub has_scope: bool,
}

const OLD_STEPS: f32 = 3.0;

impl Sights {
    fn lens_power(&self) -> f32 {
        if self.lens > 0.0 { self.power } else { 1.0 }
    }

    fn steps(&self, closest: f32, steps: f32, other_steps: f32, setting: f32, ironsights: f32, power: f32) -> optics::Zoom {
        let mut zoom = optics::Zoom {
            closest,
            steps,
            other_steps,
            fov: self.fov,
            setting,
            sights: ironsights,
            power,
            by_factor: self.by_factor.into(),
            ..Default::default()
        };
        zoom.decide();
        zoom
    }

    fn old_steps(&self, of: &Zoom, closest: f32) -> optics::Zoom {
        self.steps(closest, of.steps, OLD_STEPS, of.widest, 0.0, 1.0)
    }

    fn weapon_steps(&self, of: &Zoom) -> optics::Zoom {
        let closest = of.scope * self.lens_power();
        if self.new_zoom {
            self.steps(closest, of.steps, self.steps, of.widest, self.ironsights, self.lens_power())
        } else {
            self.old_steps(of, closest)
        }
    }
}

impl Numbers {
    /// `CWeapon::net_Spawn`
    pub fn start_zoom(&mut self, with: &Sights) {
        let changes = self.engine_zoom && self.zoom.changes != 0;
        self.zoom_kept = if changes { with.weapon_steps(&self.zoom).widest } else { self.zoom.scope };
    }

    /// `ResetCurrentZoomFactor`
    pub fn reset_zoom(&mut self, with: &Sights) {
        if self.engine_zoom {
            let zoom = &mut self.zoom;
            zoom.now = if zoom.changes != 0 { with.old_steps(zoom, zoom.scope).widest } else { zoom.scope };
        }
    }

    /// `GetEffectiveMinScopeZoomFactor`
    pub fn widest_zoom(&self, with: &Sights) -> f32 {
        if self.engine_zoom { with.weapon_steps(&self.zoom).widest } else { self.zoom.widest }
    }

    /// `ZoomInc`, `ZoomDec`
    pub fn change_zoom(&mut self, with: &Sights, closer: bool) {
        if !self.engine_zoom || self.zoom.changes == 0 || !with.has_scope {
            return;
        }
        let power = with.lens_power();
        let steps = with.weapon_steps(&self.zoom);
        let next = zoomed(self.zoom.now * power, closer, steps.step, with.by_factor, steps.closest, steps.widest);
        self.zoom.now = next / power;
        self.zoom_kept = self.zoom.now * power;
    }

    /// `CWeaponBinoculars::ZoomBy`
    pub fn change_binoculars(&mut self, with: &Sights, closer: bool) {
        const WIDEST: f32 = 200.0;
        let zoom = &self.zoom;
        let steps = if with.new_zoom {
            with.steps(zoom.scope, zoom.steps, with.steps, WIDEST, 0.0, 1.0)
        } else {
            with.old_steps(zoom, zoom.scope)
        };
        self.zoom.now = zoomed(zoom.now, closer, steps.step, with.by_factor, steps.closest, steps.widest);
    }

    /// `OnZoomIn`. `usual`: how close it is without steps
    pub fn zoom_in(&mut self, with: &mut Sights, usual: f32) {
        with.lens = with.lens_here;
        with.slower = if with.lens > 0.0 && with.slows { with.power } else { 1.0 };
        self.zoom.on = true;
        if !self.engine_zoom {
            return;
        }
        let changes = self.zoom.changes != 0;
        if !self.was_aimed && changes {
            self.zoom_kept = with.weapon_steps(&self.zoom).widest;
        }
        self.was_aimed = true;
        self.zoom.now = match () {
            _ if !changes => usual,
            _ if with.lens > 0.0 => self.zoom_kept / with.power,
            _ => self.zoom_kept,
        };
    }

    /// `OnZoomOut`
    pub fn zoom_out(&mut self, with: &Sights) {
        self.zoom.on = false;
        if self.engine_zoom {
            if self.zoom.changes != 0 {
                self.zoom_kept = if with.lens > 0.0 { self.zoom.now * with.power } else { self.zoom.now };
            }
            self.zoom.now = with.fov;
        }
    }

    /// `UpdateZoomParams`. `scope`: the one that is on it, if it can be taken off
    pub fn choose_sights(&mut self, own: &Section, scope: Option<&Section>, with: &mut Sights) {
        if !self.engine_zoom {
            return;
        }
        const WIDEST: f32 = 200.0;
        let zoom = &mut self.zoom;
        zoom.widest = if_there(own, c"min_scope_zoom_factor").unwrap_or(WIDEST);
        let power = if with.zooms_lens && with.lens_here > 0.0 { with.power } else { 1.0 };
        let factor = |key| if_there(own, key).unwrap_or(0.0_f32);
        let changes = |read: i32, key| (read != 0 || if_there(own, key).unwrap_or(false)).into();
        let steps = |from: &Section| if_there::<f32>(from, c"zoom_step_count").map_or(0, |steps| steps as i64 as u32);
        match with.kind {
            LAUNCHER_SIGHTS => {
                zoom.changes = changes(zoom.changes_launcher, c"scope_dynamic_zoom_gl");
                zoom.scope = if with.uses_tool { with.tool[1] } else { factor(c"gl_zoom_factor") };
                zoom.steps = 0.0;
            }
            SECOND_SIGHTS => {
                zoom.changes = changes(zoom.changes_second, c"scope_dynamic_zoom_alt");
                let closest = if with.uses_tool { with.tool[2] } else { factor(c"scope_zoom_factor_alt") };
                let has_texture = text(own, c"scope_texture_alt").is_some();
                zoom.scope = closest / if has_texture { power } else { 1.0 };
                zoom.steps = 0.0;
            }
            _ => {
                zoom.changes = changes(zoom.changes_first, c"scope_dynamic_zoom");
                let mut count = 0;
                if with.uses_tool {
                    zoom.scope = with.tool[0] / power;
                } else if let Some(scope) = scope {
                    zoom.scope = needed::<f32>(scope, c"scope_zoom_factor") / power;
                    if self.modular {
                        zoom.changes = if_there(scope, c"scope_dynamic_zoom").unwrap_or(false).into();
                        zoom.widest = if_there(scope, c"min_scope_zoom_factor").unwrap_or(WIDEST);
                        count = steps(scope);
                    }
                } else {
                    zoom.scope = zoom.base / power;
                }
                zoom.steps = if count == 0 { steps(own) } else { count } as f32;
            }
        }
        if zoom.on {
            with.lens = with.lens_here;
            with.slower = if with.kind == 0 && with.slows && with.lens > 0.0 { with.power } else { 1.0 };
            zoom.now = if zoom.changes != 0 { self.zoom_kept / power } else { zoom.scope };
        }
    }
}

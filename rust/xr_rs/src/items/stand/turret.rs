//! What Rust holds of the machine gun that somebody stands at (`CWeaponStatMgun`): what the configs and its model say, how
//! it turns, whether it fires or is loaded, how hot it is, and its barrels (`SStmBarrel`). The magazine is in
//! [`crate::items::magazine`], and the rules on nothing but numbers are in [`crate::vehicles::mounts`] and [`crate::weapon`].

use crate::items::numbers::{Light, Text};
use crate::game_sound::{item, item_count};
use crate::items::flash::{self, Flash};
use crate::handles::{Object, Particles, Sound, LOOPED};
use crate::math::scalar::{clamp, deg2rad};
use crate::math::random::Shared;
use crate::math::{Matrix, Vec2, Vec3};
use crate::mutants::settings::{if_there, needed};
use crate::vehicles::mounts::{self, Aim, Muzzle, FIRES, IDLE, IS_LOADED, IS_LOUD, LET_GO, PLAYS, TAKE};
use crate::weapon::{self, GunHeat, COOL, SMOKES, TOO_HOT};
use crate::weather_config::Section;
use core::ffi::CStr;
use core::ptr::null;
use std::ffi::CString;

/// `SStmNextAmmoTypeOnReload::undefined`: loaded with the same kind again
pub const SAME: u8 = u8::MAX;

/// `XrRsTurret`. Of all pairs of angles the first one is up and down, the second one left and right.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Head {
    /// From the model to the joints
    pub to_joints: [Matrix; 2],
    /// The bone at the muzzle, in the world
    pub fire_bone: Matrix,
    pub fire_at: Vec3,
    pub fire_dir: Vec3,
    /// Where it shall look: in the world,
    pub dir: Vec3,
    /// or left and right, up and down, in the model.
    pub angles: Vec2,
    /// The angles of the joints in the model
    pub straight: Vec2,
    pub limits: [Vec2; 2],
    /// In a second
    pub speed: Vec2,
    pub now: Vec2,
    pub target: Vec2,
    /// Where somebody gets off, stands, and is looked at from behind; in the model
    pub exit: Vec3,
    pub stands: Vec3,
    pub camera: Vec3,
    pub zoom: f32,
    pub aimed_zoom: f32,
    /// How much of the owner's own spread counts
    pub owner_spread: f32,
    pub heat: GunHeat,
    pub reload_time: f32,
    /// How long it is still loaded
    pub reloads_for: f32,
    /// [`IDLE`], [`FIRES`] or [`IS_LOADED`]
    pub state: u32,
    /// What it is loaded with next, or [`SAME`]
    pub next_kind: u8,
    pub by_angles: bool,
    /// Somebody stands there.
    pub is_held: bool,
    pub wants_zoom: bool,
    pub unlimited: bool,
    /// Whether its joints are heard
    pub hears: [bool; 2],
}

/// Names in its section, null for what is not there
#[derive(Clone, Copy)]
pub struct Texts {
    /// Scripts: whether loading takes ammunition from the owner, whether somebody may use it, how far its owner sees
    pub takes_ammunition: Text,
    pub before_use: Text,
    pub sight: Text,
    pub shot_effector: Text,
}


/// Names in the model's own config, null for what is not there
#[derive(Clone, Copy)]
pub struct Model {
    // Bones
    pub up_down: Text,
    pub left_right: Text,
    pub fire: Text,
    pub camera: Text,
    pub drop: Text,
    pub owner: Text,
    pub usual_camera: Text,
    pub aimed_camera: Text,
    pub magazine: Text,
    pub hand: Text,
    pub joints_heard: Text,
    // Motions of whoever stands there
    pub body: Text,
    pub legs: Text,
    pub hand_idle: Text,
    // Sections of cameras
    pub first_camera: Text,
    pub chase_camera: Text,
    pub hand_at: Vec3,
}


/// Lists of names
pub mod list {
    pub const AMMUNITION: usize = 0;
    pub const BARRELS: usize = 1;
    /// Bones, one for each cartridge that is seen
    pub const BULLETS: usize = 2;
    /// Motions in which the magazine is not seen
    pub const NO_MAGAZINE: usize = 3;
    /// Motions: idle, a shot, loading an empty one, loading, and the chamber
    pub const MOTIONS: usize = 4;
    pub const COUNT: usize = 9;
}

/// `SStmBarrel`
pub struct Barrel {
    pub bone: Matrix,
    pub at: Vec3,
    pub dir: Vec3,
    pub light: Light,
    /// Until the next shot
    pub waits: f32,
    pub shot_time: f32,
    pub loaded: i32,
    pub has_light: bool,
    flash: Flash,
    shells: CString,
    flame: CString,
    smoke: CString,
}

#[repr(C)]
pub struct Turret {
    pub head: Head,
    lists: [Vec<CString>; list::COUNT],
    pub(super) barrels: Vec<Barrel>,
    /// What it smokes with when it is hot, and the smoke that is there
    smoke_name: CString,
    smoke: Option<Particles>,
    /// Its joints when they turn
    turning: Option<Sound>,
}

impl Turret {
    pub fn new() -> Turret {
        let zero = Vec2::ZERO;
        let head = Head {
            to_joints: [Matrix::IDENTITY; 2],
            fire_bone: Matrix::IDENTITY,
            fire_at: Vec3::ZERO,
            fire_dir: Vec3::ZERO,
            dir: Vec3::ZERO,
            angles: zero,
            straight: zero,
            limits: [zero; 2],
            speed: zero,
            now: zero,
            target: zero,
            exit: Vec3::ZERO,
            stands: Vec3::ZERO,
            camera: Vec3::ZERO,
            zoom: 1.0,
            aimed_zoom: 1.0,
            owner_spread: 1.0,
            heat: GunHeat::default(),
            reload_time: 0.0,
            reloads_for: 0.0,
            state: IDLE,
            next_kind: SAME,
            by_angles: false,
            is_held: false,
            wants_zoom: false,
            unlimited: true,
            hears: [false; 2],
        };
        Turret { head, lists: Default::default(), barrels: Vec::new(), smoke_name: CString::default(), smoke: None, turning: None }
    }

    /// `Load`: how much the magazine holds, and how much is in it
    pub fn read(&mut self, from: &Section) -> (Texts, i32, i32) {
        self.smoke_name = kept(if_there(from, c"overheat_particles").unwrap_or(c"damage_fx\\burn_creatures00".as_ptr()));
        let h = &mut self.head;
        h.heat = GunHeat {
            value: h.heat.value,
            on: if_there(from, c"overheat_enabled").unwrap_or(false).into(),
            heating: if_there(from, c"overheat_time_quant").unwrap_or(0.025),
            cooling: if_there(from, c"overheat_decr_quant").unwrap_or(0.002),
            limit: if_there(from, c"overheat_threshold").unwrap_or(110.0),
            stopped: 0,
        };
        h.zoom = if_there(from, c"zoom_factor_def").unwrap_or(1.0);
        h.aimed_zoom = if_there(from, c"zoom_factor_aim").unwrap_or(1.0);
        h.reload_time = if_there(from, c"reload_delay").unwrap_or(0.0);
        h.unlimited = if_there(from, c"unlimited_ammo").unwrap_or(false);
        h.owner_spread = if_there(from, c"fire_dispersion_owner_scale").unwrap_or(1.0);
        self.lists[list::AMMUNITION] = items(from.ask_text(c"ammo_class", true));
        self.lists[list::BARRELS] = items(from.ask_text(c"barrels", false));
        self.lists[list::BARRELS].retain(|name| !name.is_empty());
        self.barrels.clear();
        let size = if_there(from, c"ammo_mag_size").unwrap_or(1);
        let loaded = if_there(from, c"ammo_elapsed").unwrap_or(size);
        let text = |key| if_there(from, key).unwrap_or(null());
        let texts = Texts {
            takes_ammunition: text(c"reload_consume"),
            before_use: text(c"on_before_use"),
            sight: text(c"on_range_fov"),
            shot_effector: text(c"shot_effector"),
        };
        (texts, size, loaded)
    }

    /// `net_Spawn` and those of its parts: what the model's own config says
    pub fn read_model(&mut self, from: &Section) -> Model {
        let h = &mut self.head;
        let vector = |from: &Section, key| if_there::<[f32; 3]>(from, key).map(|[x, y, z]| Vec3::new(x, y, z));
        let text = |from: &Section, key| if_there(from, key).unwrap_or(null());
        let speed = |key| deg2rad(if_there(from, key).unwrap_or(10.0));
        h.speed = Vec2::new(speed(c"rotate_x_speed"), speed(c"rotate_y_speed"));
        h.exit = vector(from, c"exit_position").unwrap_or(Vec3::ZERO);
        h.camera = vector(from, c"camera_position").unwrap_or(Vec3::new(0.0, 1.0, 0.0));
        self.lists[list::BULLETS] = items(from.ask_text(c"bullet_bones", false));

        let motions = from.other(c"animation_weapon");
        let keys = [c"magazine_hide_anm", c"anm_idle", c"anm_shot", c"anm_reload0", c"anm_reload1", c"anm_chamber"];
        for (list, key) in self.lists[list::NO_MAGAZINE..].iter_mut().zip(keys) {
            *list = items(motions.ask_text(key, false));
        }

        let sounds = from.other(c"sounds");
        h.hears = [c"rotating_x", c"rotating_y"].map(|key| if_there(&sounds, key).unwrap_or(false));
        // SAFETY: texts of a config are there while it is read.
        if let Some(name) = if_there::<Text>(&sounds, c"rotate_snd").filter(|name| !name.is_null()) {
            self.turning = Some(Sound::new(unsafe { CStr::from_ptr(name) }));
        }
        let (owner, hand, cameras) = (from.other(c"animation"), from.other(c"animation_hand"), from.other(c"camera"));
        Model {
            up_down: needed(from, c"rotate_x_bone"),
            left_right: needed(from, c"rotate_y_bone"),
            fire: needed(from, c"fire_bone"),
            camera: needed(from, c"camera_bone"),
            drop: text(from, c"drop_bone"),
            owner: text(from, c"actor_bone"),
            usual_camera: text(from, c"camera_bone_def"),
            aimed_camera: text(from, c"camera_bone_aim"),
            magazine: text(&motions, c"magazine_hide_bid"),
            hand: text(&hand, c"hand_bid"),
            joints_heard: text(&sounds, c"rotate_bid"),
            body: text(&owner, c"idle_body"),
            legs: text(&owner, c"idle_legs"),
            hand_idle: text(&hand, c"hand_idle"),
            first_camera: text(&cameras, c"cam_first"),
            chase_camera: text(&cameras, c"cam_chase"),
            hand_at: vector(&hand, c"hand_pos").unwrap_or(Vec3::ZERO),
        }
    }

    /// How many there are of [`list`]
    pub fn count(&self, list: usize) -> usize {
        self.lists[list].len()
    }

    /// One of [`list`]
    pub fn text(&self, list: usize, index: usize) -> Option<&CStr> {
        self.lists.get(list)?.get(index).map(CString::as_c_str)
    }

    /// `net_Spawn`: its joints, as they are in the model, and their limits. It looks straight ahead then. When a bone is
    /// made with an angle, that is one to the model, but none to the bone itself.
    pub fn spawned(&mut self, place: &Matrix, joints: [&Matrix; 2], limits: [Vec2; 2]) {
        let h = &mut self.head;
        h.to_joints = joints.map(Matrix::invert);
        h.straight = Vec2::new(joints[0].k.p(), joints[1].k.h());
        h.limits = limits;
        h.now = Vec2::ZERO;
        h.dir = place.transform_dir(Vec3::from_hp(h.straight.y, h.straight.x));
    }

    // ---- how it turns ----

    /// `Action`: what happens then, see [`mounts::action`]
    pub fn action(&mut self, what: u32, on: bool) -> u32 {
        let h = &mut self.head;
        let happens = mounts::action(what, on, h.state, h.is_held);
        match happens {
            TAKE => h.is_held = true,
            LET_GO => h.is_held = false,
            _ => {}
        }
        happens
    }

    /// `SetBoneCallbacks`: somebody takes hold of it. `heading`: that of its joint
    pub fn taken(&mut self, heading: f32) {
        let h = &mut self.head;
        let side = h.limits[1];
        h.now = Vec2::new(0.0, mounts::limit_side(-heading, -heading, -side.y, -side.x));
    }

    /// `SetParam`
    pub fn look_at(&mut self, target: Vec3, joint: Vec3) {
        self.head.dir = mounts::look_at(target, joint);
        self.head.by_angles = false;
    }

    pub fn look_to(&mut self, dir: Vec3) {
        self.head.dir = dir.normalize_safe();
        self.head.by_angles = false;
    }

    pub fn turn_to(&mut self, angles: Vec2) {
        self.head.angles = angles;
        self.head.by_angles = true;
    }

    /// `SetTraverseLimitVert` for 0, `SetTraverseLimitHorz` for 1
    pub fn set_limits(&mut self, joint: usize, degrees: Vec2) {
        let most = if joint == 0 { crate::math::PI_DIV_2 } else { crate::math::PI };
        self.head.limits[joint] = mounts::limits(degrees, most);
    }

    /// `UpdateBarrelDir`: where its muzzle is
    pub fn muzzle(&mut self, place: &Matrix, bone: &Matrix) {
        let m = muzzle(place, bone);
        let h = &mut self.head;
        (h.fire_bone, h.fire_at, h.fire_dir) = (m.bone, m.at, m.dir);
    }

    /// `UpdateBarrelDir`: it turns
    pub fn turns(&mut self, place: &Matrix, time: f32) {
        let h = &mut self.head;
        if !h.is_held {
            return;
        }
        let mut aim = Aim {
            place: *place,
            to_joints: h.to_joints,
            dir: h.dir,
            angles: h.angles,
            by_angles: h.by_angles.into(),
            on_car: 0,
            how: match h.state {
                IDLE | FIRES => mounts::TURNS,
                IS_LOADED => mounts::RELOADS,
                _ => mounts::STAYS,
            },
            straight: h.straight,
            limits: h.limits,
            slowest: h.speed,
            fastest: h.speed,
            time,
            now: h.now,
            target: h.target,
            ready: 0,
        };
        aim.decide();
        (h.now, h.target) = (aim.now, aim.target);
    }

    /// `UpdateSound`: its joints are heard where `at` is, see [`mounts::sound`]. SAFETY: `who` is the gun.
    pub unsafe fn sounds(&self, who: Object, at: Option<&Vec3>) {
        let Some(sound) = &self.turning else { return };
        let h = &self.head;
        let heard = mounts::sound(h.is_held, h.state, h.hears, h.now, h.target);
        if heard & PLAYS == 0 {
            return sound.stop();
        }
        if let Some(at) = at.filter(|_| !sound.plays()) {
            unsafe { sound.play_by_at(who, at, LOOPED) };
        }
        sound.set_volume(if heard & IS_LOUD != 0 { 1.0 } else { 0.0 });
        if let Some(at) = at.filter(|_| sound.plays()) {
            sound.move_to(at);
        }
    }

    /// `IsCameraZoom`
    pub fn is_zoomed(&self) -> bool {
        mounts::is_zoomed(self.head.state, self.head.wants_zoom)
    }

    // ---- whether it fires ----

    /// `switch2_Idle`
    pub fn rests(&mut self) {
        let h = &mut self.head;
        (h.state, h.reloads_for, h.next_kind) = (IDLE, 0.0, SAME);
    }

    /// `switch2_Fire`: whether it only starts now
    pub fn fires(&mut self, already: bool) -> bool {
        let h = &mut self.head;
        (h.state, h.reloads_for) = (FIRES, 0.0);
        if !already {
            h.next_kind = SAME;
        }
        !already
    }

    /// `switch2_Reload`: whether it needs that at all
    pub fn needs_reload(&self, loaded: i32, size: i32) -> bool {
        loaded != size || self.head.next_kind != SAME
    }

    pub fn reloads(&mut self) {
        let h = &mut self.head;
        (h.state, h.reloads_for) = (IS_LOADED, h.reload_time);
    }

    /// `UpdateReload`: whether that is over
    pub fn waits(&mut self, time: f32) -> bool {
        self.head.reloads_for -= time;
        self.head.reloads_for < 0.0
    }

    /// `SetNextAmmoTypeOnReload`
    pub fn load_next(&mut self, kind: u8) {
        let kinds = self.lists[list::AMMUNITION].len();
        self.head.next_kind = if kind == SAME || kinds == 0 { SAME } else { (kind as usize % kinds) as u8 };
    }

    /// The first part of `UpdateFire`: all barrels wait and burn on, and it gets hot, smokes or cools down. Whether it is too hot to
    /// fire. See [`weapon::gun_heat`]
    pub fn frame(&mut self, time: f32, working: bool) -> bool {
        for b in &mut self.barrels {
            b.burns_on(time);
            b.waits -= time;
            if !working {
                b.waits = clamp(b.waits, 0.0, f32::MAX);
            }
        }
        let heat = weapon::gun_heat(&mut self.head.heat, working);
        let muzzle = flash::at(&self.head.fire_bone, self.head.fire_at);
        if self.head.heat.on != 0 {
            if heat & COOL != 0 {
                self.smoke_goes();
            } else if let Some(smoke) = &self.smoke {
                smoke.place(&muzzle);
            }
        }
        if working && heat & SMOKES != 0 && self.smoke.is_none() {
            let smoke = Particles::new(&self.smoke_name, false);
            smoke.place(&muzzle);
            smoke.play();
            self.smoke = Some(smoke);
        }
        working && heat & TOO_HOT != 0
    }

    /// None of its barrels has a flame any more.
    pub fn flames_go(&mut self) {
        self.barrels.iter_mut().for_each(|b| b.flame_goes());
    }

    /// `StopOverheat`
    pub fn smoke_goes(&mut self) {
        if let Some(smoke) = self.smoke.take() {
            if smoke.plays() {
                smoke.stop();
            }
        }
    }

    /// `GetFireDispersion`
    pub fn spread(&self, base: f32, silencer: f32, cartridge: f32, owner: f32) -> f32 {
        weapon::gun_spread(base, silencer, cartridge, owner, self.head.owner_spread)
    }

    // ---- its barrels ----

    /// One more. All that need it have been read.
    pub fn add_barrel(&mut self, from: &Section, index: usize, random: &Shared) {
        let name = self.lists[list::BARRELS].get(index).cloned().unwrap_or_default();
        let barrel = Barrel::read(from, &name, random);
        self.barrels.push(barrel);
    }

    fn in_barrels(&self) -> i32 {
        self.barrels.iter().fold(0, |sum, b| sum.wrapping_add(b.loaded))
    }

    /// Whether a barrel fires now. `loaded`: what is in the magazine of all
    pub fn barrel_fires(&mut self, index: usize, loaded: i32) -> bool {
        let in_barrels = self.in_barrels();
        let unlimited = self.head.unlimited;
        let Some(b) = self.barrels.get_mut(index) else { return false };
        weapon::gun_shot(&mut b.waits, b.shot_time) && weapon::barrel_fires(unlimited, b.loaded, in_barrels, loaded)
    }

    /// `BarrelAmmoElapsedCorrecting`
    pub fn share(&mut self, loaded: i32) {
        if self.barrels.is_empty() || self.in_barrels() == loaded {
            return;
        }
        let count = self.barrels.len() as u32;
        for (i, b) in self.barrels.iter_mut().enumerate() {
            b.loaded = weapon::barrel_share(loaded, count, i as u32);
        }
    }
}

impl Barrel {
    fn read(from: &Section, name: &CStr, random: &Shared) -> Barrel {
        let rpm = match if_there::<[f32; 2]>(from, c"rpm_range") {
            Some([low, high]) => random.rand_f_range(low, high),
            None => needed(from, c"rpm"),
        };
        let has_light = !if_there(from, c"light_disabled").unwrap_or(false);
        // Its own, or those of the gun
        let own = |what: &CStr| {
            let key = CString::new([name.to_bytes(), b"@", what.to_bytes()].concat()).unwrap_or_default();
            kept(if_there(from, &key).unwrap_or_else(|| needed(from, what)))
        };
        Barrel {
            bone: Matrix::IDENTITY,
            at: Vec3::ZERO,
            dir: Vec3::new(0.0, 0.0, 1.0),
            light: if has_light { Light::read(from) } else { Light::OUT },
            waits: 0.0,
            shot_time: 60.0 / rpm,
            loaded: 0,
            has_light,
            flash: Flash::new(),
            shells: own(c"shell_particles"),
            flame: own(c"flame_particles"),
            smoke: own(c"smoke_particles"),
        }
    }

    pub fn muzzle(&mut self, place: &Matrix, bone: &Matrix) {
        let m = muzzle(place, bone);
        (self.bone, self.at, self.dir) = (m.bone, m.at, m.dir);
    }

    /// One cartridge less. Never fewer than none
    pub fn fired(&mut self) {
        self.loaded = (self.loaded - 1).max(0);
    }

    // ---- what is seen of its shots ----

    /// `Light_Create`
    pub fn makes_light(&mut self) {
        self.flash.make_light();
    }

    /// `net_Destroy`: no flame and no light any more
    pub fn goes_dark(&mut self) {
        self.flame_goes();
        self.flash.drop_light();
    }

    pub fn flame_goes(&mut self) {
        self.flash.flame_goes(flash::MUZZLE);
    }

    /// `RenderLight`
    pub fn show_light(&self) {
        self.flash.show_light(&self.light, &self.at);
    }

    /// A frame has gone by: `UpdateFlameParticles` and `UpdateLight`
    pub fn burns_on(&mut self, time: f32) {
        self.flash.move_flame(flash::MUZZLE, &flash::at(&self.bone, self.at));
        self.flash.fades(&mut self.light, time);
    }

    /// The light, the flame, the smoke and the shell of a shot. `shell`: where that falls out, if it does
    pub fn flares(&mut self, frame: u32, random: &Shared, shell: Option<&Vec3>) {
        if self.has_light {
            self.flash.lights_up(&mut self.light, frame, random);
        }
        let muzzle = flash::at(&self.bone, self.at);
        if !self.flame.is_empty() {
            self.flash.flares(flash::MUZZLE, &self.flame, &muzzle, false, false);
        }
        if !self.smoke.is_empty() {
            self.flash.puff(&self.smoke, &muzzle, None, false, false);
        }
        if let Some(shell) = shell.filter(|_| !self.shells.is_empty()) {
            self.flash.puff(&self.shells, &flash::at(&self.bone, *shell), Some(&Vec3::ZERO), false, false);
        }
    }
}

fn muzzle(place: &Matrix, bone: &Matrix) -> Muzzle {
    let mut m = Muzzle { place: *place, bone: *bone, at: Vec3::ZERO, dir: Vec3::ZERO, up: Vec3::ZERO };
    m.decide();
    m
}

/// A name of the config, which may be read again
fn kept(name: Text) -> CString {
    if name.is_null() {
        return CString::default();
    }
    // SAFETY: a text of the config, which lives as long as that
    unsafe { CStr::from_ptr(name) }.to_owned()
}

fn items(text: Option<&CStr>) -> Vec<CString> {
    let text = text.unwrap_or_default().to_bytes();
    if text.is_empty() {
        return Vec::new();
    }
    (0..item_count(text)).map(|i| CString::new(item(text, i, 128)).unwrap_or_default()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gun(barrels: &[i32]) -> Turret {
        let mut gun = Turret::new();
        gun.head.unlimited = false;
        gun.barrels = barrels
            .iter()
            .map(|&loaded| {
                Barrel {
                    bone: Matrix::IDENTITY,
                    at: Vec3::ZERO,
                    dir: Vec3::ZERO,
                    light: Light::OUT,
                    waits: 0.0,
                    shot_time: 0.5,
                    loaded,
                    has_light: false,
                    flash: Flash::new(),
                    shells: CString::default(),
                    flame: CString::default(),
                    smoke: CString::default(),
                }
            })
            .collect();
        gun
    }

    #[test]
    fn barrels_share_the_magazine() {
        let mut g = gun(&[0, 0, 0]);
        g.share(7);
        assert_eq!(g.barrels.iter().map(|b| b.loaded).collect::<Vec<_>>(), [3, 2, 2]);
        assert!(g.barrel_fires(0, 7) && !g.barrel_fires(0, 7) && !g.barrel_fires(3, 7));
        g.barrels[1].loaded = 0;
        g.barrels[2].loaded = 0;
        assert!(!g.barrel_fires(1, 3) && g.barrel_fires(2, 4));
        g.frame(0.2, true);
        assert_eq!(g.barrels[0].waits, 0.3);
        g.frame(9.0, false);
        assert_eq!(g.barrels[0].waits, 0.0);
    }

    #[test]
    fn is_loaded_and_fires() {
        let mut g = gun(&[]);
        g.head.reload_time = 1.0;
        g.lists[list::AMMUNITION] = items(Some(c"a, b"));
        assert_eq!(g.text(list::AMMUNITION, 1), Some(c"b"));
        assert!(!g.needs_reload(5, 5) && g.needs_reload(4, 5));
        g.load_next(3);
        assert!(g.needs_reload(5, 5) && g.head.next_kind == 1);
        g.reloads();
        assert!(!g.waits(0.5) && !g.waits(0.5) && g.waits(0.1));
        assert!(!g.fires(true) && g.head.next_kind == 1);
        assert!(g.fires(false) && g.head.next_kind == SAME);
        assert_eq!((g.action(mounts::HOLD, true), g.head.is_held), (TAKE, true));
        assert_eq!((g.action(mounts::HOLD, false), g.head.is_held), (LET_GO, false));
    }
}

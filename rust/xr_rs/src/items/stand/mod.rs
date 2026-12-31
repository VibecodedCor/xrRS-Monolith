//! The machine gun on a stand, Rust as a whole ([`crate::whole`]): `CWeaponStatMgun`. The player or a stalker stands at it, turns and fires it.
//! What its configs say and its rules are in [`turret`], here is what it does and in which order. C++ has the face in
//! `src/xrGame/WeaponStatMgun.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things of C++.

mod face;
pub mod scripts;
mod shots;
mod stance;
pub(crate) mod turret;

pub(crate) use shots::tell;

use self::turret::{list, Model, Turret};
use super::flash::Flash;
use super::magazine::{Ammo, Cartridge};
use super::numbers::{Numbers, ShotNames, Text};
use crate::player::Player;
use crate::solids::skeleton::Skeleton;
use crate::vehicles::seats::Place;
use crate::engine_device::data;
use crate::entities::fields::ALifeStationaryMgunFields;
use crate::game_settings::{flags::AF_AIM_TOGGLE, g_fov, psActorFlags};
use crate::game_sound::ffi as sounds;
use crate::game_sound::weapon::Sounds;
use crate::graphics::hands::{self as models, Bones, Callback, Instance, Moves, CUSTOM};
use crate::lamps::projector;
use crate::math::{Matrix, Vec2, Vec3};
use crate::object::{Kind, Object};
use crate::physics::contacts::Meeting;
use crate::physics::hands as bodies;
use crate::physics::mover::Mover;
use crate::scripts::ask;
use crate::attached::{doors as place, family, host as attached, owner, show, WORLD};
use crate::items::on_screen::Hands;
use crate::scripts::bind::offer::{New, Text as Words};
use crate::vehicles::{joints, mounts};
use crate::vehicles::world::{Camera, FIRST, FREE};
use crate::weather_config::Section;
use crate::whole::{self, everybody, is, Deed, Me, What, Whole};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::ffi::CString;

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;
/// `STYPE_FEELVISIONIGNORE`: whoever stands there is seen, not the gun.
const SEEN_THROUGH: u32 = 1 << 11;

/// `EStmCamType`: at the gun, and from behind
const AT_GUN: usize = 0;
const BEHIND: usize = 1;

/// `EStmAnimWeapon`
mod motion {
    pub const IDLE: usize = 0;
    pub const SHOT: usize = 1;
    pub const LOADS_EMPTY: usize = 2;
    pub const LOADS: usize = 3;
    pub const COUNT: usize = 5;
}

/// `CWeaponStatMgun::Action`
mod deed {
    pub const ACTIVATE: u32 = 0;
    pub const FIRE: u32 = 1;
    pub const TO_PLACE: i32 = 2;
    pub const TO_DIR: i32 = 3;
    pub const TO_ANGLES: i32 = 4;
    pub const RELOAD: u32 = 5;
}

/// `EGameActions`. The C++ side checks them.
mod key {
    pub const AT_GUN: u32 = 14;
    pub const BEHIND: u32 = 15;
    pub const FIRE: u32 = 30;
    pub const ZOOM: u32 = 31;
    pub const RELOAD: u32 = 34;
}

const HANDS: &CStr = c"stm_hand_atm";

/// `CWeaponStatMgun`
#[repr(C)]
pub struct Stand {
    /// C++ reads its first part.
    turret: Turret,
    me: Me,
    pub(crate) place: Place,
    /// What breaks off it
    skeleton: Skeleton,
    owner: Option<Object>,
    ammo: Ammo,
    numbers: Numbers,
    /// The trigger is pulled.
    works: bool,
    /// Until the next shot, if it has no barrels of its own
    waits: f32,
    cartridge_spread: f32,
    flash: Flash,
    names: Names,
    sounds: Sounds,
    bones: Parts,
    cameras: [Camera; 2],
    camera: usize,
    /// How whoever stands there does: the body and the legs
    poses: [CString; 2],
    motions: [Vec<u32>; motion::COUNT],
    /// The list of them that is played, and where in it
    playing: (usize, usize),
    /// Motions in which the magazine is not seen
    without_magazine: Vec<u32>,
    hand_at: Vec3,
    hand_idle: CString,
}

/// Particles, and what scripts are asked
#[derive(Default)]
struct Names {
    shots: ShotNames,
    takes_ammo: CString,
    before_use: CString,
    sight: CString,
    shakes: CString,
}

struct Parts {
    /// Up and down, left and right
    joints: [u16; 2],
    fire: u16,
    camera: u16,
    usual_camera: u16,
    aimed_camera: u16,
    drop: u16,
    owner: u16,
    /// Where its joints are heard
    heard: u16,
    magazine: u16,
    hand: u16,
    /// One for each cartridge that is seen
    bullets: Vec<u16>,
    /// Of each barrel: where it fires, and where shells fall out
    barrels: Vec<[u16; 2]>,
}

/// The one at which the player stands. Only the main thread asks.
static OF_PLAYER: AtomicPtr<Stand> = AtomicPtr::new(null_mut());

/// One that all of this works on. Scripts may change it whenever the game is asked something, so nothing of it is borrowed meanwhile.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub(crate) struct Gun(*mut Stand);

fn copy(text: Text) -> CString {
    // SAFETY: a text of a config, which is there while that is read
    if text.is_null() { CString::default() } else { unsafe { CStr::from_ptr(text) }.to_owned() }
}

fn time() -> (u32, f32) {
    // SAFETY: the engine has it for good.
    unsafe { ((*data()).frame, (*data()).time.delta) }
}

// SAFETY of all of these: the object is there, and only the main thread works on it.
impl Gun {
    fn it<'a>(self) -> &'a mut Stand {
        unsafe { &mut *self.0 }
    }
    fn me(self) -> Me {
        self.it().me
    }
    fn object(self) -> Object {
        self.it().me.object
    }
    fn place(self) -> Matrix {
        self.object().place()
    }
    fn model(self) -> Bones {
        unsafe { self.me().model() }
    }
    /// Null if its model has none
    fn moves(self) -> Moves {
        let model = self.model();
        if model.is_null() { null_mut() } else { unsafe { models::moves(model) } }
    }
    fn player(self) -> Option<Object> {
        self.it().owner.filter(|owner| owner.is(Kind::Actor))
    }
    fn stalker(self) -> Option<Object> {
        self.it().owner.filter(|owner| owner.is(Kind::Stalker))
    }
    /// Where a bone is in the model
    fn bone(self, bone: u16) -> Matrix {
        unsafe { *models::bone(self.model(), bone) }
    }
    /// The same in the world
    fn bone_place(self, bone: u16) -> Vec3 {
        self.place().mul_43(&self.bone(bone)).c
    }

    // ---- it comes and goes ----

    /// `Load`
    unsafe fn read(self, deed: Deed) {
        let me = self.me();
        me.usual(deed);
        me.with_section_of_game(deed.text(), |from| {
            let it = self.it();
            it.numbers.read_shots(from);
            it.numbers.read_shooting(from, &mut it.names.shots);
            let is_locked = |line| from.ask_text(line, false).is_some_and(|text| crate::materials::is_true(text.to_bytes()));
            crate::vehicles::seats::lock(me.object, is_locked(c"lock_enter"), is_locked(c"lock_exit"));
            self.read_sounds(from.name());

            let (texts, size, loaded) = self.it().turret.read(from);
            let names = &mut self.it().names;
            (names.takes_ammo, names.before_use) = (copy(texts.takes_ammunition), copy(texts.before_use));
            (names.sight, names.shakes) = (copy(texts.sight), copy(texts.shot_effector));

            self.it().ammo.head.kind = 0;
            let usual = self.make_cartridge(0);
            self.it().ammo.usual = usual;
            self.it().ammo.head.size = size;
            self.set_count(loaded);

            let count = self.it().turret.count(list::BARRELS);
            for i in 0..count {
                self.it().turret.add_barrel(from, i, everybody().random());
            }
            assert!(size == 0 || count == 0 || size as usize % count == 0, "[{:?}] the magazine size {size} is not divisible to the number of barrels {count}", from.name());
            self.share();
        });
    }

    unsafe fn read_sounds(self, section: &CStr) {
        const WEAPON: u32 = 0x8000_0000;
        let all = [
            (c"snd_shoot", c"sndShoot", false, WEAPON | 0x0020_0000),
            (c"snd_empty", c"sndEmpty", false, WEAPON | 0x0010_0000),
            (c"snd_reload", c"sndReload", true, WEAPON | 0x0004_0000),
        ];
        for (line, name, alone, heard) in all {
            sounds::xr_rs_hand_sounds_load(&mut self.it().sounds, core::mem::zeroed(), section.as_ptr(), line.as_ptr(), name.as_ptr(), alone, heard as i32);
        }
    }

    /// `net_Spawn`
    unsafe fn comes(self, deed: Deed) -> bool {
        let me = self.me();
        if !me.usual(deed) {
            return false;
        }
        let model = self.model();
        let config = me.config_at(models::settings(model));
        let from = Section::new(&config, c"mounted_weapon_definition");
        let read = self.it().turret.read_model(&from);
        let bone = |name: Text| if name.is_null() { NO_BONE } else { models::find(model, name) };
        let joints = [bone(read.up_down), bone(read.left_right)];
        (self.it().bones.joints, self.it().bones.fire, self.it().bones.camera) = (joints, bone(read.fire), bone(read.camera));

        me.skeleton_comes(deed);
        let [up, side] = joints::binds(model, joints);
        self.it().turret.spawned(&self.place(), [&up, &side], joints::limits(model, joints));
        self.find_bones(&read, bone);
        for i in 0..self.it().turret.count(list::BARRELS) {
            let name = self.it().turret.text(list::BARRELS, i).unwrap_or_default().to_owned();
            let own = Section::new(&config, &name);
            let bones = [c"fire_bone", c"drop_bone"].map(|line| own.ask_text(line, false).map_or(NO_BONE, |name| models::find(model, name.as_ptr())));
            self.it().bones.barrels.push(bones);
            self.it().turret.barrels[i].makes_light();
        }
        for (pose, name) in self.it().poses.iter_mut().zip([read.body, read.legs]) {
            if !name.is_null() {
                *pose = copy(name);
            }
        }

        self.load_saved(deed);
        for (camera, name) in self.it().cameras.iter().zip([read.first_camera, read.chase_camera]) {
            if !name.is_null() && crate::whole::game().has_section(CStr::from_ptr(name)) {
                camera.load(CStr::from_ptr(name));
            }
        }
        self.find_motions(&read);

        // The script of the object ran before this, so another one may change what was read here.
        me.tell_script(c"net_spawn_after");
        self.it().flash.make_light();
        me.work(true);
        me.show(true, true);
        bodies::wake(me.shell(), true);
        bodies::hear_touch(me.shell(), true, passes_owner);
        me.ignore_some();
        true
    }

    fn find_bones(self, read: &Model, bone: impl Fn(Text) -> u16) {
        let it = self.it();
        let bones = &mut it.bones;
        (bones.drop, bones.owner, bones.heard) = (bone(read.drop), bone(read.owner), bone(read.joints_heard));
        (bones.usual_camera, bones.aimed_camera) = (bone(read.usual_camera), bone(read.aimed_camera));
        (bones.magazine, bones.hand) = (bone(read.magazine), bone(read.hand));
        bones.bullets = (0..).map_while(|i| it.turret.text(list::BULLETS, i)).map(|name| bone(name.as_ptr())).collect();
        bones.barrels.clear();
    }

    /// What the server knows of its ammunition
    unsafe fn load_saved(self, deed: Deed) {
        let record = self.me().record(deed);
        let saved = record.of::<ALifeStationaryMgunFields>();
        let (kind, loaded) = (saved.ammo_type, saved.ammo_elapsed);
        let barrels: Vec<u16> = saved.barrels.all().iter().map(|barrel| barrel.elapsed).collect();
        self.set_count(0);
        self.set_kind(kind);
        for (barrel, loaded) in self.it().turret.barrels.iter_mut().zip(barrels) {
            barrel.loaded = loaded.into();
        }
        self.it().ammo.head.loaded = loaded.into();
        self.set_count(loaded.into());
    }

    /// `net_Destroy`
    unsafe fn goes(self, deed: Deed) {
        let me = self.me();
        self.it().turret.smoke_goes();
        if let Some(stalker) = self.stalker() {
            leaves(stalker);
        }
        self.act(deed::ACTIVATE, false);
        if !me.shell().is_null() {
            bodies::hear_touch(me.shell(), false, passes_owner);
        }
        me.usual(deed);
        let it = self.it();
        it.flame_goes();
        it.flash.goes_dark();
        it.flash.drop_light();
        it.turret.barrels.iter_mut().for_each(|barrel| barrel.goes_dark());
        me.skeleton_goes();
        me.work(false);
    }

    /// `net_Export`
    fn tells(self, deed: Deed) {
        let it = self.it();
        // SAFETY: a packet goes with it.
        let packet = unsafe { deed.packet() };
        let dir = it.turret.head.dir;
        let mut write = || {
            packet.w_u8(it.works.into())?;
            packet.w_vec3([dir.x, dir.y, dir.z])?;
            packet.w_u8(it.ammo.head.kind)?;
            packet.w_u16(it.ammo.head.loaded as u16)?;
            packet.w_u16(it.turret.barrels.len() as u16)?;
            it.turret.barrels.iter().try_for_each(|barrel| packet.w_u16(barrel.loaded as u16))
        };
        write().expect("the packet of a machine gun is full");
    }

    /// `net_Save`
    unsafe fn saves(self, deed: Deed) {
        self.me().usual(deed);
        self.me().skeleton_saves(deed);
        let place = self.place();
        for v in [place.c, place.xyz()] {
            deed.packet().w_vec3([v.x, v.y, v.z]).expect("the packet of a machine gun is full");
        }
    }

    // ---- frames ----

    /// `UpdateEx`
    unsafe fn frame(self) {
        let me = self.me();
        if me.follow_shell() {
            models::calculate(self.model(), false);
        }
        let (_, passed) = time();
        if self.it().turret.head.state == mounts::IS_LOADED {
            self.loads_on(passed);
        }
        self.turns(passed);
        self.shoots_on(passed);
        let heard = self.it().bones.heard;
        let at = (heard != NO_BONE).then(|| self.bone_place(heard));
        let who = self.object().address().cast();
        self.it().turret.sounds(who, at.as_ref());

        let Some(owner) = self.it().owner else { return };
        if owner.is(Kind::Stalker) && !crate::crews::is_alive(owner) {
            // It has been told to go when it died. Just in case
            return leaves(owner);
        }
        let stands = self.it().bones.owner;
        if stands != NO_BONE {
            let bone = self.bone(stands);
            let at = Matrix { c: bone.transform_tiny(self.it().turret.head.stands), ..bone };
            owner.set_place(self.place().mul_43(&at));
        } else {
            owner.set_place(self.place());
        }
        self.poses();
        self.look_out();
    }

    /// `UpdateBarrelDir`
    fn turns(self, passed: f32) {
        let (place, fire) = (self.place(), self.bone(self.it().bones.fire));
        let it = self.it();
        it.turret.muzzle(&place, &fire);
        for (barrel, bones) in it.turret.barrels.iter_mut().zip(&it.bones.barrels) {
            barrel.muzzle(&place, &self.bone(bones[0]));
        }
        it.turret.turns(&place, passed);
    }

    /// `ExitPosition`: where somebody gets off
    pub(crate) unsafe fn leaves_at(self) -> Vec3 {
        self.me().object.place().transform_tiny(self.it().turret.head.exit)
    }

    /// `UpdateAnimation`
    pub(crate) unsafe fn poses(self) {
        if let Some(owner) = self.it().owner {
            let [body, legs] = self.it().poses.clone();
            let body_of = crate::ragdoll::support::of(owner);
            if !body_of.is_null() {
                Mover::put((*body_of).mover, owner.position());
                Mover::set_speed((*body_of).mover, Vec3::ZERO);
            }
            if let Some(player) = Player::of(owner) {
                player.stands_with(&body, &legs);
            }
            if let Some(him) = crate::stalkers::parts::Parts::of(owner) {
                him.stands_with(&body, &legs);
                him.moves.wanted().set_direction(None);
            }
        }
    }

    // ---- whoever stands there ----

    /// `Use`
    unsafe fn may_use(self, deed: Deed) -> bool {
        if self.it().owner.is_some() {
            return false;
        }
        let [at, dir, feet] = *deed.answer::<[*const Vec3; 3]>();
        let asked = self.it().names.before_use.clone();
        asked.is_empty() || ask::ask(&asked, (self.object().for_scripts(), New(*at), New(*dir), New(*feet))).unwrap_or(true)
    }

    /// `attach_Actor`
    unsafe fn boards(self, who: Option<Object>) -> bool {
        let Some(who) = who.filter(|_| self.it().owner.is_none()) else { return false };
        self.me().seat(Some(who));
        self.it().owner = Some(who);
        self.act(deed::ACTIVATE, true);
        self.object().set_in_tree(SEEN_THROUGH, true);
        if let Some(player) = self.player() {
            OF_PLAYER.store(self.0, Relaxed);
            self.change_camera(if Player::of(player).is_some_and(Player::looks_from_behind) { BEHIND } else { AT_GUN });
            let now = self.it().turret.head.now;
            self.camera().turn_to(Vec2::new(now.y, now.x));
        }
        self.plays(motion::IDLE);
        true
    }

    /// `detach_Actor`
    unsafe fn alights(self) {
        if self.it().owner.is_none() {
            return;
        }
        if let Some(player) = self.player() {
            player.show(true);
            OF_PLAYER.store(null_mut(), Relaxed);
        }
        self.me().seat(None);
        self.it().owner = None;
        self.act(deed::ACTIVATE, false);
        self.object().set_in_tree(SEEN_THROUGH, false);
        self.plays(motion::IDLE);
        self.has_no_hands();
    }

    /// `OnKeyboardPress` and `OnKeyboardRelease`
    unsafe fn key(self, key: u32, down: bool) {
        let toggles = psActorFlags.get() & AF_AIM_TOGGLE != 0;
        match (key, down) {
            (key::FIRE, _) => self.act(deed::FIRE, down),
            (key::RELOAD, true) => self.act(deed::RELOAD, false),
            (key::ZOOM, _) => {
                let wants = &mut self.it().turret.head.wants_zoom;
                *wants = if toggles { *wants != down } else { down };
            }
            (key::AT_GUN, false) => self.change_camera(AT_GUN),
            (key::BEHIND, false) => self.change_camera(BEHIND),
            _ => {}
        }
    }

    /// `SetParam`
    fn looks(self, how: i32, to: Vec3) {
        match how {
            deed::TO_PLACE => {
                let joint = self.bone_place(self.it().bones.joints[1]);
                self.it().turret.look_at(to, joint);
            }
            deed::TO_DIR => self.it().turret.look_to(to),
            deed::TO_ANGLES => self.it().turret.turn_to(Vec2::new(to.x, to.y)),
            _ => {}
        }
    }

    /// `SetBoneCallbacks`, `ResetBoneCallbacks`: its joints turn by themselves from now on, or not any more.
    unsafe fn take(self, on: bool) {
        let (model, joints) = (self.model(), self.it().bones.joints);
        if on {
            let (heading, _, _) = self.bone(joints[1]).hpb();
            self.it().turret.taken(heading);
            for (bone, call) in joints.into_iter().zip([turn_up as Callback, turn_aside]) {
                models::tie(model, bone, CUSTOM, call, self.0.cast(), false);
            }
            return;
        }
        joints::give_back(self.me().shell(), model, joints);
        let now = self.it().turret.head.now;
        for (bone, angle) in joints.into_iter().zip([now.x, now.y]) {
            let bone = models::instance(model, bone);
            let turned = (*(*bone).transform()).mul_43(&Matrix::rotate_y(-angle));
            Instance::put(bone, &turned);
        }
    }

    // ---- cameras ----

    fn camera<'a>(self) -> &'a Camera {
        let it = self.it();
        &it.cameras[it.camera]
    }

    /// `OnCameraChange`
    unsafe fn change_camera(self, to: usize) {
        let from = self.it().camera;
        if from != to {
            let turned = mounts::other_camera(from == AT_GUN, self.camera().turned(), &self.place());
            self.it().camera = to;
            self.camera().turn_to(turned);
        }
        let Some(player) = self.player() else { return };
        player.show(to != AT_GUN);
        let it = self.it();
        if to != AT_GUN {
            self.has_no_hands();
        } else if it.bones.hand != NO_BONE {
            self.has_hands();
        }
    }

    // ---- the hands of the player on it, which are something attached ----

    unsafe fn has_no_hands(self) {
        owner::remove(self.object().address().cast(), attached::name(Words(HANDS.as_ptr())), true);
    }

    unsafe fn has_hands(self) {
        let Some(hands) = Hands::now().map(|hands| hands.section()).filter(|hands| !hands.is_empty()) else { return };
        let config = whole::config();
        let look = Section::new(&config, hands).ask_text(c"visual", false).unwrap_or_default().to_string_lossy();
        if look.is_empty() {
            return;
        }
        let model = CString::new(format!("{look}.ogf")).unwrap_or_default();
        let object = self.object().address().cast();
        let old = owner::find(owner::of(object), attached::name(Words(HANDS.as_ptr())));
        if old.is_some_and(|old| !(*old).model.text.is_null() && CStr::from_ptr((*old).model.text) == model.as_c_str()) {
            return;
        }
        let hands = family::new(Words(HANDS.as_ptr()), Words(model.as_ptr()));
        let it = self.it();
        show::set_kind(hands, WORLD);
        family::set_parent_object(hands, object);
        family::set_bone(hands, it.bones.hand);
        place::set_position(hands, it.hand_at);
        if !it.hand_idle.is_empty() {
            show::play(hands, Words(it.hand_idle.as_ptr()), false, 1.0);
        }
    }

    /// `cam_Update`
    unsafe fn looks_from(self, fov: f32) {
        let it = self.it();
        let zoomed = it.turret.is_zoomed();
        let at = if it.camera == AT_GUN {
            let bones = &it.bones;
            let bone = match () {
                () if bones.usual_camera == NO_BONE => bones.camera,
                () if zoomed && bones.aimed_camera != NO_BONE => bones.aimed_camera,
                () => bones.usual_camera,
            };
            if let Some(player) = self.player() {
                self.camera().turn_head(player);
            }
            self.bone(bone).c
        } else {
            it.turret.head.camera
        };
        let zoom = if zoomed { it.turret.head.aimed_zoom } else { it.turret.head.zoom };
        self.camera().look(self.place().transform_tiny(at), Vec3::ZERO, fov / zoom);
    }

    /// `UpdateCamera`, if the player sees through it
    unsafe fn look_out(self) {
        if !self.player().and_then(Player::of).is_some_and(Player::is_viewed) {
            return;
        }
        self.me().follow_shell();
        models::calculate(self.model(), false);
        self.looks_from(g_fov.get());
        let camera = self.camera();
        camera.show(-1.0);
        let mut dir = camera.dir();
        if !self.it().turret.is_zoomed() {
            dir = mounts::camera_aims(camera.place(), dir, self.me().aim_range());
        }
        self.it().turret.look_to(dir);
    }

    // ---- its own motions ----

    fn find_motions(self, read: &Model) {
        let moves = self.moves();
        if !moves.is_null() {
            let turret = &self.it().turret;
            let all = |list| (0..).map_while(|i| turret.text(list, i)).map(|name| unsafe { models::needed_motion(moves, name.as_ptr()) }).collect();
            let motions = core::array::from_fn(|i| all(list::MOTIONS + i));
            let without_magazine = all(list::NO_MAGAZINE);
            (self.it().motions, self.it().without_magazine) = (motions, without_magazine);
            self.plays(motion::IDLE);
        }
        (self.it().hand_at, self.it().hand_idle) = (read.hand_at, copy(read.hand_idle));
    }

    /// `SStmAnimWeapon::Play`
    fn plays(self, what: usize) {
        if !self.moves().is_null() && !self.it().motions[what].is_empty() {
            self.it().playing = (what, 0);
            self.play_now();
        }
    }

    fn play_now(self) {
        let it = self.it();
        let motion = it.motions[it.playing.0][it.playing.1];
        unsafe { models::play_told(self.moves(), motion, true, motion_ends, self.0.cast()) };
        let magazine = it.bones.magazine;
        if magazine != NO_BONE {
            self.show_bone(magazine, !it.without_magazine.contains(&motion), true);
        }
    }

    /// `all`: also those that hang on it
    fn show_bone(self, bone: u16, on: bool, all: bool) {
        let model = self.model();
        unsafe {
            if models::is_seen(model, bone) != on {
                models::show(model, bone, on, all);
            }
        }
    }
}

impl Stand {
    pub(crate) unsafe fn is_zoomed(it: *const Stand) -> bool {
        (*it).turret.is_zoomed()
    }
    fn flame_goes(&mut self) {
        if !self.names.shots.flame.is_empty() {
            self.flash.flame_goes(super::flash::MUZZLE);
        }
    }

    /// `RenderLight`
    fn draws(&self) {
        if self.flash.shines(&self.numbers.light) {
            self.flash.show_light(&self.numbers.light, &self.turret.head.fire_at);
        }
        self.turret.barrels.iter().for_each(|barrel| barrel.show_light());
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        sounds::xr_rs_hand_sounds_free(Box::new(core::mem::take(&mut self.sounds)));
    }
}

/// `SStmAnimWeapon::AnimationCallback`: the next one of the list
unsafe extern "C-unwind" fn motion_ends(blend: *mut models::Blend) {
    let gun = Gun((*blend).callback_param.cast());
    let (list, now) = gun.it().playing;
    if now + 1 < gun.it().motions[list].len() {
        gun.it().playing.1 = now + 1;
        gun.play_now();
    }
}

/// `BoneCallbackX`, `BoneCallbackY`
unsafe fn turn(bone: *mut Instance, by: impl FnOnce(Vec2) -> Matrix) {
    let gun = Gun((*bone).callback_param().cast());
    let turned = (*(*bone).transform()).mul_43(&by(gun.it().turret.head.now));
    Instance::put(bone, &turned);
    gun.look_out();
}
unsafe extern "C-unwind" fn turn_up(bone: *mut Instance) {
    turn(bone, |now| Matrix::rotate_x(now.x));
}
unsafe extern "C-unwind" fn turn_aside(bone: *mut Instance) {
    turn(bone, |now| Matrix::rotate_y(now.y));
}

/// `IgnoreOwnerCallback`: whoever stands there does not touch it.
unsafe extern "C-unwind" fn passes_owner(collides: *mut bool, is_first: bool, touch: *mut Meeting, _: *mut c_void, _: *mut c_void) {
    if !*collides {
        return;
    }
    let who = |second| {
        let mut side = bodies::Toucher { holder: null_mut(), was_at: Vec3::ZERO, is_pushed: false };
        if bodies::toucher(touch, second, &mut side) { Object::of_holder(side.holder) } else { None }
    };
    let (Some(own), Some(other)) = (who(!is_first), who(is_first)) else { return };
    if own.whole::<Stand>().and_then(|gun| (*gun).owner).is_some_and(|owner| owner.id() == other.id()) {
        *collides = false;
    }
}

/// A stalker goes away from the gun that he uses.
unsafe fn leaves(stalker: Object) {
    if let Some(him) = crate::stalkers::parts::Parts::of(stalker) {
        him.leaves_gun();
    }
}

/// `UpdateAnimation`
pub(crate) unsafe fn poses(gun: *mut Stand) {
    Gun(gun).poses();
}

pub(crate) use face::sees as range;

impl Whole for Stand {
    const IS: u32 = is::LIVELY | is::OBSTACLE | is::SAVED;
    const WANTS: u32 = What::Reads.bit() | What::Drawn.bit();

    unsafe fn new(me: Me) -> Stand {
        Stand {
            turret: Turret::new(),
            me,
            place: Place::default(),
            skeleton: Skeleton::default(),
            owner: None,
            ammo: {
                let mut ammo = Ammo::new(Cartridge::NONE);
                ammo.head.size = 1;
                ammo
            },
            numbers: Numbers::default(),
            works: false,
            waits: 0.0,
            cartridge_spread: 1.0,
            flash: Flash::new(),
            names: Names::default(),
            sounds: Sounds::default(),
            bones: Parts {
                joints: [NO_BONE; 2],
                fire: NO_BONE,
                camera: NO_BONE,
                usual_camera: NO_BONE,
                aimed_camera: NO_BONE,
                drop: NO_BONE,
                owner: NO_BONE,
                heard: NO_BONE,
                magazine: NO_BONE,
                hand: NO_BONE,
                bullets: Vec::new(),
                barrels: Vec::new(),
            },
            cameras: [Camera::new(me, FIRST, c"mounted_weapon_cam"), Camera::new(me, FREE, c"actor_look_cam")],
            camera: AT_GUN,
            poses: [c"norm_torso_m134_aim_0".to_owned(), c"norm_idle_m134".to_owned()],
            motions: Default::default(),
            playing: (motion::IDLE, 0),
            without_magazine: Vec::new(),
            hand_at: Vec3::ZERO,
            hand_idle: CString::default(),
        }
    }

    unsafe fn does(it: *mut Stand, deed: Deed) -> bool {
        let (gun, me) = (Gun(it), (*it).me);
        match deed.what {
            What::Reads => gun.read(deed),
            What::Comes => return gun.comes(deed),
            What::Goes => gun.goes(deed),
            What::Frame => {
                me.usual(deed);
                // The player calls it, so that the gun and the camera go together.
                if gun.player().is_none() {
                    gun.frame();
                }
            }
            What::Think => {
                me.usual(deed);
                me.skeleton_thinks();
            }
            What::Drawn => {
                me.usual(deed);
                gun.it().draws();
            }
            What::SaveState => gun.saves(deed),
            What::Export => gun.tells(deed),
            What::Body => projector::get_body(me),
            What::Used => return gun.may_use(deed),
            What::Boards => return gun.boards(Object::new(deed.with())),
            What::Alights => gun.alights(),
            What::Ridden => gun.frame(),
            What::Mouse => {
                let [dx, dy] = *deed.answer::<[i32; 2]>();
                if me.object.is_local() {
                    gun.camera().hear(dx, dy, 1.0);
                }
            }
            What::Steered => {
                if me.object.is_local() && deed.which & 2 == 0 {
                    gun.key(deed.which >> 2, deed.which & 1 != 0);
                }
            }
            What::IsInside => {}
            What::MayShoot => return false,
            What::WayOut => *deed.answer() = gun.leaves_at(),
            What::Eyes => *deed.answer() = gun.camera().raw(),
            _ => return me.usual(deed),
        }
        true
    }

    unsafe fn skeleton(it: *mut Stand) -> Option<*mut Skeleton> {
        Some(&raw mut (*it).skeleton)
    }
}

/// For C++, which has the gun as [`Whole`]
unsafe fn name<'a>(text: *const c_char) -> &'a CStr {
    if text.is_null() { c"" } else { CStr::from_ptr(text) }
}

//! What the player's own update decides: which item is picked up, what the prompt under the crosshair says,
//! how hits slow them down and turn their body, how loud and visible they are, when breath, blood and
//! danger are heard, and what they regain; and what of it is kept from one update to the next. These were rules of
//! `src/xrGame/Actor.cpp` and `Actor_Feel.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::player_news::News;
use crate::text_and_console::string_table::translated;
use core::ffi::{c_char, CStr};
use std::ffi::CString;

use crate::weather_config::{Config, Section};
use crate::math::scalar::{clamp, deg2rad, i_floor, is_zero, max};
use crate::math::{angle, Matrix, Vec3, EPS_S, PI_DIV_2};
use crate::stop::until_thrown;

// ---- what the player keeps ----

/// `SRotation`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Turn {
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    roll: f32,
}

/// How far shots of the player go astray
#[repr(C)]
#[derive(Default)]
pub(crate) struct Spread {
    base: f32,
    aiming: f32,
    by_velocity: f32,
    by_running: f32,
    by_crouching: f32,
    by_crouching_slowly: f32,
}

/// The bones of the model: the head, an eye, and those that hold a weapon
#[repr(C)]
#[derive(Default)]
pub(crate) struct Bones {
    head: i32,
    right_eye: i32,
    right_hand: i32,
    left_finger: i32,
    right_finger: i32,
}

/// No object
const NOBODY: u16 = u16::MAX;

/// `SActorUpdate`
#[repr(C)]
pub struct Update {
    /// How much a hit still slows the player down
    slowness: f32,
    pub(crate) noise: f32,
    /// How far a throw is drawn back
    throw_power: f32,
    pub(crate) throws: i32,
    /// How visible the player gets
    visible_target: f32,
    /// Where the player looks, with the recoil of the weapon
    pub(crate) torso: Turn,
    /// Without it
    looks: Turn,
    /// Where they want to go
    accel: Vec3,
    spread: Spread,
    /// How high the eyes are, as a part of the body
    eye_height: f32,
    pub(crate) pickup_radius: f32,
    grenade_radius: f32,
    /// How long a grenade flies before it is noticed, in ms
    grenade_time: f32,
    /// How likely a bullet is to hit the player, with this difficulty
    pub(crate) hit_probability: f32,
    /// What scripts make of the time that a monster's hit throws the player off balance
    pub(crate) stagger: f32,
    zoom_seed: i32,
    shot_seed: i32,
    /// How many of the things within reach are characters
    characters: u32,
    bones: Bones,
    /// The vehicle they are in, and the one they get into when they appear
    holder: u16,
    spawn_holder: u16,
    last_hitter: u16,
    last_weapon: u16,
    out_of_level: bool,
    pub(crate) picks_up: bool,
    /// The names of items wait until the PDA is closed.
    pub(crate) names_wait: bool,
    aims: bool,
    pub(crate) no_hit_marks: bool,
    pub(crate) no_bag: bool,
    pub(crate) night_vision: bool,
    pub(crate) night_vision_allowed: bool,
    /// The weapon is lowered.
    lowered: bool,
    /// A mutant holds the player, who can only hit with bare hands. They do not turn the camera then.
    pub(crate) is_held: bool,
    spare: [bool; 2],
    rest: Box<Rest>,
}

const _: () = assert!(size_of::<Update>() == 168 && core::mem::offset_of!(Update, rest) == 160 && core::mem::offset_of!(Update, is_held) == 153);

/// What C++ does not see
#[derive(Default)]
struct Rest {
    visible: f32,
    seen_by: Vec<SeenBy>,
    /// `seen_by` is not yet in `visible_target`.
    seen_anew: bool,
    /// News that come later and when, the next one last
    news: Vec<(u32, News)>,
    /// Since what they wear last had an effect
    worn_for: f32,
    /// What the key for using does now, for the screen (`m_sDefaultObjAction`)
    prompt: Option<CString>,
}

impl Default for Update {
    fn default() -> Self {
        Self {
            slowness: 0.0,
            noise: 0.0,
            throw_power: 0.0,
            throws: 0,
            visible_target: 0.0,
            torso: Turn::default(),
            looks: Turn::default(),
            accel: Vec3::ZERO,
            spread: Spread::default(),
            eye_height: 0.87,
            pickup_radius: 0.0,
            grenade_radius: 10.0,
            grenade_time: 1.0,
            hit_probability: 1.0,
            stagger: 1.0,
            zoom_seed: 0,
            shot_seed: 0,
            characters: 0,
            bones: Bones::default(),
            holder: NOBODY,
            spawn_holder: NOBODY,
            last_hitter: NOBODY,
            last_weapon: NOBODY,
            out_of_level: false,
            picks_up: false,
            names_wait: false,
            aims: false,
            no_hit_marks: false,
            no_bag: false,
            night_vision: false,
            night_vision_allowed: true,
            lowered: false,
            is_held: false,
            spare: [false; 2],
            rest: Box::default(),
        }
    }
}

/// What to do with the effect of night vision: `XrRsNightVision`
pub(crate) mod night {
    pub const START: u32 = 1;
    /// Something keeps it from working.
    pub const FAIL: u32 = 2;
    pub const STOP: u32 = 4;
}

/// How often what the player wears has an effect
const WORN_TIME: f32 = 0.1;

impl Update {
    /// What the player can do with what is in front
    pub(crate) fn prompt(&self) -> Option<&CStr> {
        self.rest.prompt.as_deref()
    }
    /// `CActor::Load`
    pub(crate) fn read(&mut self, player: &Section) {
        self.eye_height = player.float(c"camera_height_factor");
        self.pickup_radius = player.float(c"pickup_info_radius");
        self.grenade_radius = player.float(c"feel_grenade_radius");
        self.grenade_time = player.float(c"feel_grenade_time") * 1000.0;
        self.spread = Spread {
            base: deg2rad(player.float(c"disp_base")),
            aiming: deg2rad(player.float(c"disp_aim")),
            by_velocity: player.float(c"disp_vel_factor"),
            by_running: player.float(c"disp_accel_factor"),
            by_crouching: player.float(c"disp_crouch_factor"),
            by_crouching_slowly: player.float(c"disp_crouch_no_acc_factor"),
        };
    }

    /// Something with a character is within reach.
    pub(crate) fn is_among_characters(&self) -> bool {
        self.characters > 0
    }

    pub(crate) fn aim(&mut self, does: bool) {
        self.aims = does;
    }

    pub(crate) fn is_aiming(&self) -> bool {
        self.aims
    }

    pub(crate) fn slow_by_hit(&mut self, slowness: f32) {
        self.slowness = slowness;
    }

    pub(crate) fn shows_hits(&self) -> bool {
        !self.no_hit_marks
    }

    /// Of news for the same time the older ones come first.
    pub(crate) fn news_wait(&mut self, news: News, time: u32) {
        let place = self.rest.news.partition_point(|&(t, _)| t >= time);
        self.rest.news.insert(place, (time, news));
    }

    pub(crate) fn news_due(&mut self, now: u32) -> Option<News> {
        self.rest.news.pop_if(|(time, _)| *time <= now).map(|(_, news)| news)
    }

    pub(crate) fn set_prompt(&mut self, text: Option<&CStr>) {
        if self.rest.prompt.as_deref() != text {
            self.rest.prompt = text.map(CStr::to_owned);
        }
    }

    /// The key for picking up goes down or up.
    pub(crate) fn pick_up(&mut self, does: bool) {
        self.picks_up = does;
    }

    /// The key for dropping goes down.
    pub(crate) fn draw_back_begins(&mut self) {
        self.throws = 1;
        self.throw_power = 0.0;
    }

    // ---- what the rest of the player needs of it ----

    pub(crate) fn accel(&self) -> Vec3 {
        self.accel
    }
    pub(crate) fn set_accel(&mut self, accel: Vec3) {
        self.accel = accel;
    }
    /// Where the body is to turn: yaw, pitch and roll
    pub(crate) fn torso_angles(&self) -> [f32; 3] {
        [self.torso.yaw, self.torso.pitch, self.torso.roll]
    }
    pub(crate) fn torso_pointer(&mut self) -> *mut Vec3 {
        (&raw mut self.torso).cast()
    }
    pub(crate) fn set_torso(&mut self, yaw: f32, pitch: f32) {
        (self.torso.yaw, self.torso.pitch) = (yaw, pitch);
    }
    pub(crate) fn stands_straight(&mut self) {
        self.torso.roll = 0.0;
    }
    /// Where they look, without the recoil: yaw, pitch and roll
    pub(crate) fn looks_angles(&self) -> [f32; 3] {
        [self.looks.yaw, self.looks.pitch, self.looks.roll]
    }
    pub(crate) fn last_hit_by(&self) -> (u16, u16) {
        (self.last_hitter, self.last_weapon)
    }
    pub(crate) fn is_hit_by(&mut self, who: u16, weapon: u16) {
        (self.last_hitter, self.last_weapon) = (who, weapon);
    }
    pub(crate) fn eye_height(&self) -> f32 {
        self.eye_height
    }
    /// The head and the right eye
    pub(crate) fn eye_bones(&self) -> (u16, u16) {
        (self.bones.head as u16, self.bones.right_eye as u16)
    }
    /// `g_WeaponBones`: the left hand and two of the right one
    pub(crate) fn hands(&self) -> [i32; 3] {
        [self.bones.left_finger, self.bones.right_hand, self.bones.right_finger]
    }
    pub(crate) fn head_bone(&self) -> u16 {
        self.bones.head as u16
    }
    pub(crate) fn set_bones(&mut self, head: i32, right_eye: i32, [right_hand, left_finger, right_finger]: [i32; 3]) {
        self.bones = Bones { head, right_eye, right_hand, left_finger, right_finger };
    }
    pub(crate) fn holder(&self) -> u16 {
        self.holder
    }
    pub(crate) fn set_holder(&mut self, id: u16) {
        self.holder = id;
    }
    pub(crate) fn spawn_holder(&self) -> u16 {
        self.spawn_holder
    }
    pub(crate) fn set_spawn_holder(&mut self, id: u16) {
        self.spawn_holder = id;
    }
    pub(crate) fn is_out_of_level(&self) -> bool {
        self.out_of_level
    }
    pub(crate) fn set_out_of_level(&mut self, is: bool) {
        self.out_of_level = is;
    }
    pub(crate) fn set_hit_probability(&mut self, probability: f32) {
        self.hit_probability = probability;
    }
    pub(crate) fn shot_seed(&self) -> i32 {
        self.shot_seed
    }
    pub(crate) fn set_shot_seed(&mut self, seed: i32) {
        self.shot_seed = seed;
    }
    pub(crate) fn zoom_seed(&self) -> i32 {
        self.zoom_seed
    }
    pub(crate) fn set_zoom_seed(&mut self, seed: i32) {
        self.zoom_seed = seed;
    }
    pub(crate) fn is_lowered(&self) -> bool {
        self.lowered
    }
    /// The weapon goes down or up. False: it is there already.
    pub(crate) fn lowers(&mut self, does: bool) -> bool {
        core::mem::replace(&mut self.lowered, does) != does
    }
    /// A throw is over, and its strength is still there.
    pub(crate) fn has_drawn_back(&self) -> bool {
        self.throws == 0 && !is_zero(self.throw_power, EPS_S)
    }
    pub(crate) fn draws_back_no_more(&mut self) {
        self.throws = 0;
    }
    pub(crate) fn counts_character(&mut self, more: u32) {
        self.characters = self.characters.wrapping_add(more);
    }
    /// How far grenades are noticed, and how long they fly before that, in ms
    pub(crate) fn feels_grenades_in(&self) -> (f32, f32) {
        (self.grenade_radius, self.grenade_time)
    }
    /// How far shots go astray by themselves and while aiming, and because of speed, running, crouching and crouching slowly
    pub(crate) fn spread(&self) -> [f32; 6] {
        let s = &self.spread;
        [s.base, s.aiming, s.by_velocity, s.by_running, s.by_crouching, s.by_crouching_slowly]
    }

    /// The player appears.
    pub(crate) fn begin(&mut self) {
        self.spawn_holder = NOBODY;
        self.characters = 0;
        self.noise = 0.0;
        self.slowness = 0.0;
        self.accel = Vec3::ZERO;
        self.last_hitter = NOBODY;
        self.last_weapon = NOBODY;
    }

    /// `g_cl_Orientate`: they look where `torso` is; `recoil` moves only the weapon.
    pub(crate) fn look(&mut self, recoil: Option<&Vec3>) {
        self.looks = self.torso;
        if let Some(recoil) = recoil {
            self.torso.yaw = self.looks.yaw + recoil.y;
            self.torso.pitch = self.looks.pitch + recoil.x;
        }
    }

    /// `MoveActor`, `net_Spawn`: they are put there and look this way.
    pub(crate) fn look_at(&mut self, yaw: f32, pitch: f32) {
        self.torso.yaw = yaw;
        self.torso.pitch = pitch;
        self.looks = Turn { yaw, pitch, roll: 0.0 };
    }

    /// `SwitchNightVision`: `works` already, and they wear something that `has` it.
    pub(crate) fn switch_night_vision(&mut self, on: bool, works: bool, has: bool) -> u32 {
        self.night_vision = on;
        let mut does = 0;
        if has && !self.night_vision_allowed {
            does |= night::FAIL;
            self.night_vision = false;
        } else if has && on && !works {
            does |= night::START;
        }
        if !self.night_vision && works {
            does |= night::STOP;
        }
        does
    }

    /// For how long what they wear has an effect now, if it is time for it
    pub(crate) fn wear(&mut self, dt: f32) -> Option<f32> {
        self.rest.worn_for += dt;
        (!(self.rest.worn_for < WORN_TIME)).then(|| core::mem::take(&mut self.rest.worn_for))
    }

    /// `GetLookFactor`: how fast the view turns, by the weapon and the outfit if they count
    pub(crate) fn look_factor(&self, aim_factor: f32, item: Option<&f32>, outfit: Option<&f32>, looks_around: bool) -> f32 {
        if looks_around {
            return 1.5;
        }
        let aimed = if self.aims { 1.0 / aim_factor } else { 1.0 };
        [item, outfit].into_iter().flatten().fold(aimed, |all, one| all * one)
    }

    pub(crate) fn slow_down(&mut self, dt: f32, accel: Vec3) -> Vec3 {
        slow_down(&mut self.slowness, dt, accel)
    }

    /// Draws back for a throw, or lets go
    pub(crate) fn draw_back(&mut self, dt: f32) {
        self.throw_power = if self.throws != 0 { clamp(self.throw_power + dt * 0.1, 0.0, 1.0) } else { 0.0 };
    }

    pub(crate) fn get_quieter(&mut self, dt: f32) {
        self.noise -= 0.3 * dt;
    }

    /// `who` sees the player this well.
    pub(crate) fn seen_by(&mut self, who: u16, value: f32) {
        let value = clamp(value, 0.0, 1.0);
        match self.rest.seen_by.iter().position(|s| s.id == who) {
            None if value != 0.0 => self.rest.seen_by.push(SeenBy { id: who, value }),
            Some(i) if is_zero(value, EPS_S) => {
                self.rest.seen_by.remove(i);
            }
            Some(i) => self.rest.seen_by[i].value = value,
            None => {}
        }
        self.rest.seen_anew = true;
    }

    pub(crate) fn visible(&mut self, dt: f32) -> f32 {
        if self.rest.seen_anew {
            self.rest.seen_anew = false;
            self.visible_target = most_seen(&self.rest.seen_by);
        }
        self.rest.visible = approach(self.rest.visible, self.visible_target, dt);
        self.rest.visible
    }
}

// ---- items around the player ----

/// `PickupModeUpdate_COD`: whether an item is closer to the middle of the view than the best one so far.
/// `eye` and `dir` are the camera's, `best` is a squared distance.
pub(crate) fn is_nearer(item: Vec3, body: Vec3, eye: Vec3, dir: Vec3, gone: bool, best: &mut f32) -> bool {
    if item.distance_to_sqr(body) > 4.0 {
        return false;
    }
    let ahead = eye.mad(dir, item.sub(eye).dot(dir));
    let off = ahead.distance_to_sqr(item);
    let nearer = !(off > 1.0) && *best > off && !gone;
    if nearer {
        *best = off;
    }
    nearer
}

/// `CanPickItem`: the way to an item and how far it is. None if it is so close that nothing is between.
pub(crate) fn look_at(from: Vec3, to: Vec3) -> Option<(Vec3, f32)> {
    let way = to.sub(from);
    let range = way.magnitude();
    (range > 0.25).then(|| (way.div(range), range))
}

/// `PickupInfoDraw`: where the name of an item goes on a screen of this size
pub(crate) fn name_at(view: &Matrix, item: &Matrix, size: [f32; 2]) -> Option<[f32; 2]> {
    let at = view.mul(item).transform_w(Vec3::ZERO);
    let outside = |v: f32| v < -1.0 || v > 1.0;
    if at.z < 0.0 || at.w < 0.0 || outside(at.x) || outside(at.y) {
        return None;
    }
    Some([(1.0 + at.x) / 2.0 * size[0], (1.0 - at.y) / 2.0 * size[1]])
}

/// What is under the crosshair: `XrRsPlayerSees`. C++ asks only what the ones before leave open.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Sees {
    /// Has a text of its own
    pub(crate) tip: bool,
    pub(crate) creature: bool,
    pub(crate) alive: bool,
    pub(crate) talks: bool,
    /// A dead body that must not be searched
    pub(crate) closed: bool,
    /// One that can be dragged
    pub(crate) drags: bool,
    /// Has an inventory
    pub(crate) pockets: bool,
    pub(crate) vehicle: bool,
    pub(crate) takes: bool,
}

/// `m_sDefaultObjAction`: `XrRsPlayerPrompt`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prompt {
    Nothing,
    /// The one from before stays
    Same,
    Tip,
    Talk,
    LeaveAlone,
    SearchOrDrag,
    Search,
    Vehicle,
    Take,
}

fn prompt(s: &Sees) -> Prompt {
    if s.tip {
        Prompt::Tip
    } else if s.creature && s.alive && s.talks {
        Prompt::Talk
    } else if s.creature && !s.alive {
        match (s.closed, s.drags, s.pockets) {
            (true, ..) => Prompt::LeaveAlone,
            (_, true, _) => Prompt::SearchOrDrag,
            (.., true) => Prompt::Search,
            // A dead creature without pockets leaves the old text.
            _ => Prompt::Same,
        }
    } else if s.vehicle {
        Prompt::Vehicle
    } else if s.takes {
        Prompt::Take
    } else {
        Prompt::Nothing
    }
}

// ---- what is drawn ----

/// `XrRsPlayerToDraw`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Shown {
    /// 0 for the picture, or the shadow
    pub(crate) pass: u32,
    /// How the player moves
    pub(crate) state: u32,
    /// 1 to see the own body in first person, 2 with the items, 0 as usual
    pub(crate) body: i32,
    pub(crate) first_person: bool,
    pub(crate) legs: bool,
    pub(crate) legs_in_low_crouch: bool,
    pub(crate) recorded: bool,
    pub(crate) spare: [bool; 4],
}

/// `XrRsPlayerDrawn`
pub(crate) mod drawn {
    pub const PICTURE: u32 = 0;
    pub const SHADOW: u32 = 1;

    pub const LEGS: u32 = 1;
    pub const BODY: u32 = 2;
    pub const ITEMS: u32 = 4;
    pub const SHADOW_OF_LEGS: u32 = 8;
}

/// `renderable_Render`
pub(crate) fn shown(s: &Shown) -> u32 {
    const CROUCH_SLOWLY: u32 = 1 << 4 | 1 << 5; // mcCrouch, mcAccel
    let everything = drawn::BODY | drawn::ITEMS;
    if !s.first_person {
        return everything;
    }
    let low = s.state & CROUCH_SLOWLY == CROUCH_SLOWLY;
    let legs = s.legs && (s.legs_in_low_crouch || !low) && !s.recorded && s.body == 0;
    if s.pass != 0 {
        return if legs { drawn::SHADOW_OF_LEGS } else { everything };
    }
    let body = match s.body {
        1 => drawn::BODY,
        2 => everything,
        _ => 0,
    };
    body | if legs { drawn::LEGS } else { 0 }
}

// ---- hits ----

/// `g_Physics`: a hit slows the player down for a while.
fn slow_down(slowness: &mut f32, dt: f32, accel: Vec3) -> Vec3 {
    *slowness -= dt;
    if *slowness < 0.0 {
        *slowness = 0.0;
    }
    accel.mul(1.0 - *slowness)
}

/// `HitSignal`: which animation of a hit, by the part of the body (`bone`, from the model) and the side it
/// comes from, and how much of it. `turn` is where the body looks.
pub(crate) fn flinch(body: &Matrix, dir: Vec3, turn: f32, bone: f32, percent: f32) -> (i32, f32) {
    let yaw = body.transform_dir(dir).h();
    let behind = !(angle::difference(turn, yaw) <= PI_DIV_2);
    (i_floor(bone + behind as i32 as f32), clamp(percent / 100.0, 0.0, 1.0))
}

// ---- noise, light and sounds ----

/// What one creature sees of the player
#[derive(Clone, Copy)]
struct SeenBy {
    id: u16,
    value: f32,
}

fn most_seen(by: &[SeenBy]) -> f32 {
    by.iter().map(|s| s.value).reduce(max).unwrap_or(0.0)
}

/// `GetVisibility`: goes to its target, the slower the closer
fn approach(now: f32, target: f32, dt: f32) -> f32 {
    let step = (target - now).abs() * dt;
    if target > now { now + step } else { now - step }
}

/// `XrRsPlayerHears`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Hears {
    pub bleeding: f32,
    pub danger: f32,
    pub alive: bool,
    pub limps: bool,
    pub god: bool,
}

/// What to do with a sound that goes round
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Nothing,
    Start,
    Move,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    pub step: Step,
    /// Or 0 to leave it
    pub volume: f32,
    /// Stops at once, also if it has just begun
    pub ends: bool,
}

/// Breath, blood and danger. `plays`: which are heard already
pub fn sounds(h: &Hears, plays: [bool; 3]) -> [Sound; 3] {
    let step = |i: usize, wanted: bool| match (wanted, plays[i]) {
        (true, false) => Step::Start,
        (true, true) => Step::Move,
        (false, true) => Step::Stop,
        (false, false) => Step::Nothing,
    };
    let loud = |i: usize, how: f32, limit: f32| {
        let wanted = how > limit;
        Sound { step: step(i, wanted), volume: if wanted { how + 0.25 } else { 0.0 }, ends: !h.alive }
    };
    let breath = Sound { step: step(0, h.limps && h.alive && !h.god), volume: 0.0, ends: false };
    [breath, loud(1, h.bleeding, 0.6), loud(2, h.danger, 0.1)]
}

// ---- what is regained ----

// ---- for C++ ----

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_player_new(update: &mut std::mem::MaybeUninit<Update>) {
    update.write(Update::default());
}

/// # Safety
/// `config` keeps to its header, `player` is the name of a section.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_player_read(update: &mut Update, config: *const Config, player: *const c_char) {
    until_thrown(|| unsafe { update.read(&Section::new(&*config, CStr::from_ptr(player))) });
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_player_begin(update: &mut Update) {
    update.begin()
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_player_look(update: &mut Update, recoil: Option<&Vec3>) {
    update.look(recoil)
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_player_look_factor(
    update: &Update, aim_factor: f32, item: Option<&f32>, outfit: Option<&f32>, looks_around: bool,
) -> f32 {
    update.look_factor(aim_factor, item, outfit, looks_around)
}

/// Null if there is nothing to use

/// `text`: for a tip and a vehicle, or null
///
/// # Safety
/// `text` is one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_player_sees(update: &mut Update, sees: Option<&Sees>, text: *const c_char) {
    let Some(sees) = sees else { return update.set_prompt(None) };
    let given = (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) });
    update.set_prompt(match prompt(sees) {
        Prompt::Same => return,
        Prompt::Nothing => None,
        Prompt::Tip => given.map(translated),
        Prompt::Talk => Some(c"character_use"),
        Prompt::LeaveAlone => Some(c"dead_character_dont_use"),
        Prompt::SearchOrDrag => Some(c"dead_character_use_or_drag"),
        Prompt::Search => Some(c"dead_character_use"),
        Prompt::Vehicle => given.or(Some(c"car_character_use")),
        Prompt::Take => Some(c"inventory_item_use"),
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_player_slow_down(update: &mut Update, dt: f32, accel: &mut Vec3) {
    *accel = update.slow_down(dt, *accel)
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_player_flinch(body: &Matrix, dir: &Vec3, turn: f32, bone: f32, percent: f32, power: &mut f32) -> i32 {
    let (which, how) = flinch(body, *dir, turn, bone, percent);
    *power = how;
    which
}

/// How visible the player is

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_person_sees_its_legs() {
        let own = Shown { first_person: true, legs: true, ..Default::default() };
        let shadow = Shown { pass: 1, ..own };
        assert_eq!(shown(&own), drawn::LEGS);
        assert_eq!(shown(&shadow), drawn::SHADOW_OF_LEGS);
        assert_eq!(shown(&Shown { state: 1 << 4 | 1 << 5, ..own }), 0);
        assert_eq!(shown(&Shown { state: 1 << 4, ..own }), drawn::LEGS);
        assert_eq!(shown(&Shown { body: 1, ..own }), drawn::BODY);
        assert_eq!(shown(&Shown { body: 2, ..own }), drawn::BODY | drawn::ITEMS);
        assert_eq!(shown(&Shown { first_person: false, ..own }), drawn::BODY | drawn::ITEMS);
    }

    #[test]
    fn night_vision_works_if_allowed() {
        let mut p = Update::default();
        assert_eq!(p.switch_night_vision(true, false, true), night::START);
        assert_eq!(p.switch_night_vision(true, true, true), 0);
        assert_eq!(p.switch_night_vision(true, false, false), 0);
        assert!(p.night_vision);
        p.night_vision_allowed = false;
        assert_eq!(p.switch_night_vision(true, true, true), night::FAIL | night::STOP);
        assert!(!p.night_vision);
        assert_eq!(p.switch_night_vision(false, true, false), night::STOP);
    }

    #[test]
    fn what_is_worn_waits_for_its_time() {
        let mut p = Update::default();
        assert_eq!(p.wear(0.0625), None);
        assert_eq!(p.wear(0.0625), Some(0.125));
        assert_eq!(p.wear(0.0625), None);
    }

    #[test]
    fn recoil_moves_only_the_weapon() {
        let mut p = Update::default();
        p.look_at(1.0, 0.5);
        p.look(Some(&Vec3::new(0.25, 0.5, 0.0)));
        assert_eq!((p.torso.yaw, p.torso.pitch), (1.5, 0.75));
        assert_eq!((p.looks.yaw, p.looks.pitch), (1.0, 0.5));
    }

    #[test]
    fn the_view_turns_slower_when_aiming() {
        let mut p = Update::default();
        assert_eq!(p.look_factor(4.0, Some(&2.0), Some(&3.0), false), 6.0);
        p.aims = true;
        assert_eq!(p.look_factor(4.0, None, Some(&2.0), false), 0.5);
        assert_eq!(p.look_factor(4.0, None, None, true), 1.5);
    }

    #[test]
    fn picks_what_is_closest_to_the_middle_of_the_view() {
        let (eye, dir) = (Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0));
        let mut best = 1000.0;
        let mut at = |x: f32, z: f32, gone: bool| is_nearer(Vec3::new(x, 0.0, z), Vec3::ZERO, eye, dir, gone, &mut best);
        assert!(at(0.5, 1.0, false));
        assert!(!at(0.75, 1.0, false)); // farther from the middle
        assert!(!at(0.25, 1.0, true)); // being removed
        assert!(!at(0.0, 2.5, false)); // out of reach
        assert!(at(0.25, 1.5, false));
        assert_eq!(best, 0.0625);
    }

    #[test]
    fn nothing_hides_what_is_right_in_front() {
        assert!(look_at(Vec3::ZERO, Vec3::new(0.0, 0.25, 0.0)).is_none());
        let (dir, range) = look_at(Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)).unwrap();
        assert_eq!((dir.y, range), (1.0, 2.0));
    }

    #[test]
    fn prompt_goes_by_what_is_there() {
        let dead = Sees { creature: true, ..Default::default() };
        assert_eq!(prompt(&Sees { tip: true, ..dead }), Prompt::Tip);
        assert_eq!(prompt(&Sees { alive: true, talks: true, ..dead }), Prompt::Talk);
        assert_eq!(prompt(&Sees { alive: true, ..dead }), Prompt::Nothing);
        assert_eq!(prompt(&Sees { closed: true, pockets: true, ..dead }), Prompt::LeaveAlone);
        assert_eq!(prompt(&Sees { drags: true, pockets: true, ..dead }), Prompt::SearchOrDrag);
        assert_eq!(prompt(&Sees { pockets: true, ..dead }), Prompt::Search);
        assert_eq!(prompt(&dead), Prompt::Same);
        assert_eq!(prompt(&Sees { vehicle: true, takes: true, ..Default::default() }), Prompt::Vehicle);
        assert_eq!(prompt(&Sees { takes: true, ..Default::default() }), Prompt::Take);
    }

    #[test]
    fn hits_slow_down_for_a_while() {
        let mut slowness = 0.75;
        assert_eq!(slow_down(&mut slowness, 0.25, Vec3::new(4.0, 0.0, 0.0)).x, 2.0);
        assert_eq!(slow_down(&mut slowness, 1.0, Vec3::new(4.0, 0.0, 0.0)).x, 4.0);
        assert_eq!(slowness, 0.0);
    }

    #[test]
    fn seen_most_by_one() {
        let by = [SeenBy { id: 1, value: 0.25 }, SeenBy { id: 2, value: 0.75 }, SeenBy { id: 3, value: 0.5 }];
        assert_eq!(most_seen(&by), 0.75);
        assert_eq!((approach(0.0, 1.0, 0.5), approach(1.0, 0.0, 0.5)), (0.5, 0.5));
    }

    #[test]
    fn who_looks_away_is_forgotten() {
        let mut u = Update::default();
        u.seen_by(7, 3.0);
        u.seen_by(8, 0.5);
        assert_eq!(u.visible(0.5), 0.5);
        u.seen_by(7, 0.0);
        assert_eq!((u.visible(1.0), u.rest.seen_by.len()), (0.5, 1));
    }

    #[test]
    fn the_dead_do_not_breathe() {
        let h = Hears { bleeding: 0.75, danger: 0.0, alive: false, limps: true, god: false };
        let none = Sound { step: Step::Nothing, volume: 0.0, ends: true };
        assert_eq!(sounds(&h, [true, false, false]), [Sound { step: Step::Stop, volume: 0.0, ends: false }, Sound { step: Step::Start, volume: 1.0, ends: true }, none]);
    }
}

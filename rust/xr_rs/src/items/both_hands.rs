//! Both hands of the player on the screen: where they are, what moves them in a frame (free look, sway, the animation of a
//! script, layers), the arms that reach for a place, and the poses. From `player_hud` (`src/xrGame/player_hud.cpp`).
//!
//! Their models and the items are in [`super::on_screen`], which asks for one part of a frame after the other:
//! [`WholeHands::begin`], then the items sway, [`WholeHands::place`], then the bones move, [`WholeHands::add_layers`], then the
//! items follow, and [`WholeHands::script_goes_on`].

use super::hand_models::{self, Model, Models};
use super::hands_game::Game;
use super::held_item::HeldItem;
use super::on_screen::Wear;
use super::held::{Layer, Measures, Motions, Script};
use crate::gear::hands::Sway;
use crate::math::{scalar, Matrix, Vec3};
use crate::player_hud::{self as rules, Arm, Hand, Look, Reach, ScriptOffset, SwayParams, NO_PART};
use crate::weather_config::Section;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// Of an arm without this bone
const NO_BONE: u16 = u16::MAX;
/// The motion of empty hands has to start anew
const NO_IDLE: u8 = u8::MAX;
pub(crate) const RIGHT: usize = 0;
pub(crate) const LEFT: usize = 1;
/// In place of a hand
const BOTH: u32 = 2;
/// Seconds that a layer or an offset takes to come, unless a script says something else
const USUAL_FADE: f32 = 0.4;

pub(super) fn hands_of(part: u32) -> impl Iterator<Item = usize> {
    [RIGHT, LEFT].into_iter().filter(move |&hand| part == BOTH || part == hand as u32)
}

// ---- what C++ sees ----

/// A bone that an arm brings to another place: `m_ik_transforms`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reached {
    pub place: Matrix,
    pub on: bool,
}

/// `BoneCallbackParams`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Finger {
    pub turn: Vec3,
    pub target: Vec3,
}

/// What the tool for placing weapons has set: `m_adjust_mode` and the like. In pairs: place and turn
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Tool {
    pub offsets: [[Vec3; 10]; 2],
    pub item: [Vec3; 2],
    pub screen: [Vec3; 2],
    pub points: [[Vec3; 2]; 2],
    pub zoom: [f32; 3],
    pub scale: f32,
    pub on: bool,
}

/// `XrRsBothHands`: C++ has references to these. In pairs, the right hand comes first, but of arms the left one.
#[repr(C)]
pub struct BothHands {
    /// `m_model`, `m_model_2`
    pub models: [Model; 2],
    /// `m_attached_items`: right, left, and a scope on the right one
    pub items: [*mut HeldItem; 3],
    /// `m_transform`, `m_transform_2`, and in the frame before
    pub place: [Matrix; 2],
    pub place_before: [Matrix; 2],
    pub offset: [Matrix; 2],
    /// While a frame is made: as far as the camera and the items' own sway move them
    pub base: [Matrix; 2],
    /// Of the item that a script shows
    pub item: Matrix,
    /// Four bones of the left arm, four of the right one
    pub reached: [Reached; 8],
    pub arms: [Arm; 2],
    pub fingers: [Finger; 3],
    pub tool: Tool,

    /// The animation of a script: place and turn that it wants for the hands and for its item
    pub script_offset: [Vec3; 2],
    pub script_item: [Vec3; 2],
    pub script_factor: f32,
    /// How much the hands go with the camera
    pub script_lock: f32,
    pub script_lock_target: f32,
    pub script_lock_time: f32,
    pub script_end: u32,
    /// In which frame the arms last reached
    pub arms_frame: u32,

    /// 0 right, 1 left, 2 both, 255 none
    pub script_part: u8,
    /// The part of the last one, while its offset goes back
    pub script_last_part: u8,
    pub keeps_look: [bool; 2],
    pub script_stops: bool,
    pub item_attached: bool,
    pub item_leads_left: bool,
    pub item_place: u8,
    /// The left one first: a script holds the fingers in a pose
    pub posed: [bool; 2],
    pub bare_idle: u8,
    pub bare_live: bool,
    pub bare_replay: bool,
    /// Hands that sway on their own while a script holds them, in this frame
    pub sways: [bool; 2],
    /// `script_anim_item_model`
    pub script_model: Model,
}

impl BothHands {
    pub fn new() -> BothHands {
        let one = [Matrix::IDENTITY; 2];
        let none = [Vec3::ZERO; 2];
        BothHands {
            models: [null_mut(); 2],
            items: [null_mut(); 3],
            place: one,
            place_before: one,
            offset: one,
            base: one,
            item: Matrix::IDENTITY,
            reached: [Reached { place: Matrix::IDENTITY, on: false }; 8],
            arms: [Arm::NEW; 2],
            fingers: [Finger { turn: Vec3::ZERO, target: Vec3::ZERO }; 3],
            tool: Tool { offsets: [[Vec3::ZERO; 10]; 2], item: none, screen: none, points: [none; 2], zoom: [0.0; 3], scale: 0.0, on: false },
            script_offset: none,
            script_item: none,
            script_factor: 0.0,
            script_lock: 0.0,
            script_lock_target: 0.0,
            script_lock_time: 0.0,
            script_end: 0,
            arms_frame: u32::MAX,
            script_part: NO_PART as u8,
            script_last_part: NO_PART as u8,
            keeps_look: [false; 2],
            script_stops: false,
            item_attached: false,
            item_leads_left: false,
            item_place: 0,
            posed: [false; 2],
            bare_idle: NO_IDLE,
            bare_live: false,
            bare_replay: false,
            sways: [false; 2],
            script_model: null_mut(),
        }
    }

    /// The item that a script shows goes with a bone of its hand.
    pub fn script_item_follows(&mut self, bone: &Matrix) {
        let [at, turn] = self.script_item;
        self.offset[RIGHT] = rules::place(turn, at);
        self.item = super::held_item::hang(&self.place[usize::from(self.item_place != 0)], bone, &self.offset[RIGHT]);
    }
}

impl Default for BothHands {
    fn default() -> Self {
        Self::new()
    }
}

/// A frame begins.
pub struct Frame<'a> {
    pub camera: &'a Matrix,
    pub items: [Option<&'a Measures>; 2],
    pub is_weapon: [bool; 2],
    /// Free look begins or is on.
    pub looks: bool,
    /// Weapons are lowered.
    pub safe: bool,
    /// The shoulders stay with the body.
    pub holds_shoulders: bool,
    pub dt: f32,
    pub fov: f32,
    pub torso_yaw: f32,
    pub camera_yaw: f32,
    /// In place of what the items say, unless 0
    pub look_offset: f32,
}

/// The items have swayed.
pub struct Swaying<'a> {
    pub items: [Option<&'a Measures>; 2],
    /// Shots of a weapon at the eyes shake what the left hand holds.
    pub shake: Option<&'a Matrix>,
    pub dt: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// 1 to the left, 2 to the right
    pub walks: u32,
    pub leans: bool,
    pub allowed: bool,
}

/// What layers depend on
pub struct Layers<'a> {
    /// If the hands are locked to it
    pub camera: Option<&'a Matrix>,
    pub dt: f32,
    pub needs: [bool; 2],
}

/// An arm as the motion has it
pub struct ArmNow<'a> {
    pub animated: [Matrix; 4],
    pub bind: Option<&'a [Matrix; 3]>,
    pub tolerance: f32,
    pub tolerance_offset: f32,
    pub holds_shoulders: bool,
}

// ---- layers ----

/// A motion from a file that moves whole hands
struct Animator {
    name: CString,
    it: crate::motion::Animator,
}

impl Animator {
    /// The game ends if there is no such file.
    fn new(file: &CStr) -> Animator {
        let mut it = crate::motion::Animator::new();
        // SAFETY: it is a text.
        unsafe { crate::motion::xr_rs_animator_open(&mut it, file.as_ptr()) };
        Animator { name: file.into(), it }
    }

    fn play(&mut self, loops: bool) {
        // SAFETY: it is a text.
        unsafe { crate::motion::xr_rs_animator_play(&mut self.it, loops, self.name.as_ptr()) }
    }

    fn stop(&mut self) {
        self.it.stop();
    }

    fn set(&mut self, speed: f32, loops: bool) {
        (self.it.speed, self.it.looped) = (speed, loops.into());
    }

    fn plays(&self) -> bool {
        self.it.clock.playing != 0
    }

    /// Seconds: where it is, and its end
    fn time(&self) -> [f32; 2] {
        [self.it.clock.current, self.it.clock.max]
    }

    fn update(&mut self, dt: f32) {
        crate::motion::xr_rs_animator_update(&mut self.it, dt);
    }

    fn place(&self) -> Matrix {
        self.it.place
    }
}

/// `movement_layer`: how the hands move while the player walks, one for each way to do so
struct MovementLayer {
    /// None if the config has no file for it
    animator: Option<Animator>,
    power: f32,
    amounts: [f32; 2],
    on: bool,
}

/// `script_layer`
struct ScriptLayer {
    name: CString,
    animator: Animator,
    part: u32,
    power: f32,
    loops: bool,
    /// The hand turns about this bone.
    pivot: CString,
    amount: f32,
    fade: f32,
    on: bool,
}

/// `XrRsHandsLayer`: what a script wants
#[repr(C)]
pub struct NewLayer {
    pub name: *const c_char,
    pub pivot: *const c_char,
    pub part: u32,
    pub speed: f32,
    pub power: f32,
    pub loops: bool,
    pub goes_on: bool,
}

/// `hud_offset`: a script moves a hand for as long as it wants
#[derive(Clone, Copy)]
struct Offset {
    at: Vec3,
    turn: Vec3,
    amount: f32,
    fade: f32,
    on: bool,
}

impl Offset {
    const NONE: Offset = Offset { at: Vec3::ZERO, turn: Vec3::ZERO, amount: 0.0, fade: USUAL_FADE, on: false };
}

/// `hud_sway`: how a hand sways that a script holds and that still follows the look
#[derive(Clone, Copy)]
struct HandSway {
    /// Of what the hands' section says, the item's, and what the script has given
    weights: Vec3,
    own: Option<SwayParams>,
    custom: bool,
    /// As in [`Sway`]
    turning: f32,
    walking: f32,
    side: f32,
    up: f32,
}

impl HandSway {
    const USUAL: Vec3 = Vec3::new(1.0, 0.0, 0.0);

    fn rest(&mut self) {
        (self.turning, self.walking, self.side, self.up) = (0.0, 0.0, 0.0, 0.0);
    }

    fn sway(&mut self, params: &SwayParams, s: &Swaying, time: f32, hand: &mut Matrix) {
        let mut sway = Sway {
            time,
            yaw: s.yaw,
            pitch: s.pitch,
            walks: s.walks,
            leans: s.leans as u32,
            turning: self.turning,
            walking: self.walking,
            side: self.side,
            up: self.up,
            hand: *hand,
            ..Sway::of_hand(params)
        };
        sway.decide();
        (self.turning, self.walking, self.side, self.up) = (sway.turning, sway.walking, sway.side, sway.up);
        *hand = sway.hand;
    }
}

// ---- all of it ----

/// Also what only Rust sees
#[repr(C)]
pub struct WholeHands {
    pub seen: BothHands,
    /// While a frame is made
    camera: Matrix,
    sway_from: Matrix,
    at: [Vec3; 2],
    turn: [Vec3; 2],
    factor_before: f32,

    /// Left and right: without sway, recoil, layers and walls
    shoulders: [Matrix; 2],
    offsets: [Offset; 2],
    sway: [HandSway; 2],
    /// What the section of the hands says
    hands_sway: SwayParams,
    /// Smoothed time of a frame, once it was needed
    sway_time: Option<f32>,
    /// The same for things in them, and for guns
    pub(super) smooth: [super::hud_item::Smooth; 2],
    movement: Vec<MovementLayer>,
    layers: Vec<ScriptLayer>,
    pub(crate) game: &'static Game,
    pub(crate) models: Models,
    pub(super) wear: Wear,
    /// `m_hand_motions`, by section. C++ has the address of each.
    motions: Vec<(CString, Box<Motions>)>,
}

impl WholeHands {
    pub fn new(game: &'static Game) -> WholeHands {
        let one = [Matrix::IDENTITY; 2];
        let none = [Vec3::ZERO; 2];
        let still = HandSway { weights: HandSway::USUAL, own: None, custom: false, turning: 0.0, walking: 0.0, side: 0.0, up: 0.0 };
        WholeHands {
            seen: BothHands::new(),
            camera: Matrix::IDENTITY,
            sway_from: Matrix::IDENTITY,
            at: none,
            turn: none,
            factor_before: 0.0,
            shoulders: one,
            offsets: [Offset::NONE; 2],
            sway: [still; 2],
            hands_sway: super::held::USUAL_SWAY,
            sway_time: None,
            smooth: Default::default(),
            movement: Vec::new(),
            layers: Vec::new(),
            game,
            models: hand_models::GAME,
            wear: Wear::new(),
            motions: Vec::new(),
        }
    }

    /// `get_hand_motions`: the motions of a section, and whether they are new and have to be read
    pub fn motions(&mut self, section: &CStr) -> (&mut Motions, bool) {
        let at = self.motions.iter().position(|(name, _)| name.as_c_str() == section);
        let i = at.unwrap_or(self.motions.len());
        if at.is_none() {
            self.motions.push((section.into(), Box::default()));
        }
        (&mut self.motions[i].1, at.is_none())
    }

    /// For other hands: the ones of a section are empty again. None after the last section
    pub fn forget_motions(&mut self, n: usize) -> Option<CString> {
        let (section, motions) = self.motions.get_mut(n)?;
        motions.clear();
        Some(section.clone())
    }

    /// `[hud_movement_layers]`. False if one of its lines is wrong.
    pub fn read(&mut self, from: &Section) -> bool {
        const LINES: [&CStr; 8] = [
            c"movement_layer_0",
            c"movement_layer_1",
            c"movement_layer_2",
            c"movement_layer_3",
            c"movement_layer_4",
            c"movement_layer_5",
            c"movement_layer_6",
            c"movement_layer_7",
        ];
        for line in LINES {
            let mut layer = MovementLayer { animator: None, power: 1.0, amounts: [0.0; 2], on: false };
            if let Some(text) = from.ask_text(line, false) {
                let Some(l) = Layer::read(text) else { return false };
                let file = CStr::from_bytes_until_nul(&l.name).unwrap_or_default();
                layer.animator = (!file.is_empty()).then(|| Animator::new(file));
                if let Some(animator) = &mut layer.animator {
                    animator.set(l.speed, true);
                }
                layer.power = l.power;
            }
            self.movement.push(layer);
        }
        true
    }

    // ---- a frame ----

    /// `attach_pos` and `attach_rot`: how a hand holds its item, or that of the other one
    fn holds(&self, items: &[Option<&Measures>; 2], hand: usize) -> [Vec3; 2] {
        let Some(item) = items[hand].or(items[1 - hand]) else { return [Vec3::ZERO; 2] };
        if self.seen.tool.on { self.seen.tool.offsets.map(|o| o[0]) } else { item.hands_attach }
    }

    /// `update_ik_shoulder_reference`
    fn place_shoulders(&mut self, f: &Frame) {
        for hand in [RIGHT, LEFT] {
            let holds = if f.items[hand].is_some() { hand } else { 1 - hand };
            let mut m = *f.camera;
            if let (Some(item), true) = (f.items[holds], f.is_weapon[holds]) {
                const BASE: usize = 5;
                let tool = &self.seen.tool;
                let [at, turn] = if tool.on { tool.offsets.map(|o| o[BASE]) } else { item.hands_offset.map(|o| o[BASE]) };
                m = m.mul_43(&rules::turned(turn, at));
            }
            let [at, turn] = self.holds(&f.items, hand);
            self.shoulders[1 - hand] = m.mul_43(&rules::place(turn, at));
        }
    }

    /// The first part of `player_hud::update`. `control` is how much the player looks around freely.
    pub fn begin(&mut self, f: &Frame, control: &mut f32) {
        if f.holds_shoulders {
            self.place_shoulders(f);
        }
        let mut hands = *f.camera;
        let look = Look { dt: f.dt, fov: f.fov, torso_yaw: f.torso_yaw, camera_yaw: f.camera_yaw, on: f.looks };
        let back = rules::free_look(&mut hands, control, &look);
        for hand in [RIGHT, LEFT] {
            [self.at[hand], self.turn[hand]] = self.holds(&f.items, hand);
        }
        // So that nobody sees where arms and weapons end
        if *control > 0.0 && back < 0.0 {
            if let (Some(right), Some(left)) = (f.items[RIGHT].or(f.items[LEFT]), f.items[LEFT].or(f.items[RIGHT])) {
                let offsets = [right, left].map(|m| if f.look_offset != 0.0 { f.look_offset } else { m.freelook_z });
                let [right, left] = &mut self.at;
                rules::come_back([right, left], back, *control, offsets, f.safe, f.items[LEFT].is_some());
            }
        }
        let empty = f.items[RIGHT].is_none() && f.items[LEFT].is_none();
        self.camera = *f.camera;
        self.sway_from = hands;
        self.seen.base = [hands; 2];
        self.seen.sways = [RIGHT, LEFT].map(|hand| self.sways(hand, empty));
    }

    /// `hud_sway_active`: a hand that a script holds and that follows the look sways if the script has said how, or
    /// if both are empty.
    fn sways(&self, hand: usize, empty: bool) -> bool {
        let s = &self.seen;
        s.keeps_look[hand]
            && rules::script_hand_sways(hand as u32, s.script_part.into(), s.script_last_part.into(), s.script_factor)
            && (self.sway[hand].custom || empty)
    }

    /// The items have moved `base`: `player_hud::update` as far as `m_transform_2`.
    pub fn place(&mut self, s: &Swaying) {
        let base = &mut self.seen.base;
        if let Some(shake) = s.shake {
            base[LEFT] = base[LEFT].mul_43(shake);
        }
        match s.items {
            [Some(_), None] => base[LEFT] = base[RIGHT],
            [None, Some(_)] => base[RIGHT] = base[LEFT],
            _ => {}
        }
        if self.seen.sways != [false; 2] {
            self.sway_hands(s);
        }
        let h = &mut self.seen;
        let script = ScriptOffset {
            camera: self.camera,
            at: h.script_offset[0],
            turn: h.script_offset[1],
            factor: h.script_factor,
            part: h.script_part.into(),
            last_part: h.script_last_part.into(),
            keeps_look: h.keeps_look,
            has_items: s.items[RIGHT].is_some() || s.items[LEFT].is_some(),
        };
        let mut hands = [RIGHT, LEFT].map(|i| Hand::new(h.base[i], self.at[i], self.turn[i]));
        rules::place_hands(&mut hands, &script);
        h.offset = hands.map(|h| h.offset);
        h.place_before = h.place;
        h.place = hands.map(|h| h.place);
        for bone in &mut h.reached {
            bone.on = false;
        }
    }

    /// `update_hud_sway`
    fn sway_hands(&mut self, s: &Swaying) {
        let time = self.sway_time.get_or_insert(s.dt);
        if s.allowed {
            *time = scalar::inertion(*time, s.dt, 0.8);
        }
        for hand in [RIGHT, LEFT] {
            if !self.seen.sways[hand] {
                continue;
            }
            let mut swayed = self.sway_from;
            if s.allowed {
                let item = s.items[hand].or(s.items[1 - hand]).map(super::held::sway_of);
                let sway = &mut self.sway[hand];
                let params = SwayParams::mix(sway.weights, &self.hands_sway, item.as_ref(), sway.own.as_ref());
                sway.sway(&params, s, *time, &mut swayed);
            }
            let base = &mut self.seen.base[hand];
            *base = base.inertion(&swayed, 1.0 - self.seen.script_factor);
        }
    }

    /// The motions have moved the bones: layers of scripts, offsets, layers of movement and the lock to the camera.
    /// `bone` finds a bone of the model of a hand.
    pub fn add_layers(&mut self, l: &Layers, mut bone: impl FnMut(usize, &CStr) -> Option<Matrix>) {
        let [has_right, has_left, _] = self.seen.items.map(|item| !item.is_null());
        let place = &mut self.seen.place;
        for layer in &mut self.layers {
            if !layer.on && layer.amount == 0.0 {
                continue;
            }
            layer.amount = rules::fade(layer.amount, layer.on, l.dt / layer.fade);
            if layer.amount.is_nan() || layer.amount <= 0.0 {
                layer.stop(true);
                continue;
            }
            let [now, end] = layer.animator.time();
            if layer.loops || now < end {
                layer.animator.update(l.dt);
            } else {
                layer.on = false; // it stays as it is and fades
            }
            let m = rules::layer(&layer.animator.place(), layer.amount, layer.power);
            // Both hands turn about the same bone, that of the right model unless only the left hand has something to do.
            let of_left = layer.part == LEFT as u32 || layer.part == BOTH && !has_right && has_left;
            let about = if layer.pivot.is_empty() { None } else { bone(if of_left { LEFT } else { RIGHT }, &layer.pivot) };
            for hand in hands_of(layer.part) {
                rules::add_layer(&mut place[hand], &m, about.as_ref());
            }
        }

        for (hand, o) in place.iter_mut().zip(&mut self.offsets) {
            o.amount = rules::fade(o.amount, o.on, l.dt / o.fade);
            if o.amount != 0.0 {
                rules::add_layer(hand, &rules::offset(o.at, o.turn, o.amount), None);
            }
        }

        let [right, left] = [has_right, has_left];
        for layer in &mut self.movement {
            let Some(animator) = &mut layer.animator else { continue };
            if !layer.on && layer.amounts == [0.0; 2] {
                continue;
            }
            rules::fade_movement(&mut layer.amounts, layer.on, l.needs, [right, left], l.dt);
            if layer.amounts == [0.0; 2] {
                animator.stop();
                layer.on = false;
                continue;
            }
            animator.update(l.dt);
            let m = animator.place();
            for (hand, &amount) in place.iter_mut().zip(&layer.amounts) {
                if amount > 0.0 {
                    rules::add_layer(hand, &rules::layer(&m, amount, layer.power), None);
                }
            }
        }

        if let Some(camera) = l.camera {
            let s = &mut self.seen;
            for hand in hands_of(s.script_part.into()) {
                s.place[hand] = s.place[hand].inertion(&camera.mul(&s.offset[hand]), 1.0 - s.script_lock);
            }
        }
    }

    /// The end of a frame. True if the animation of a script is over.
    pub fn script_goes_on(&mut self, dt: f32, now: u32) -> bool {
        let h = &mut self.seen;
        let plays = u32::from(h.script_part) != NO_PART;
        self.factor_before = h.script_factor;
        rules::script_goes_on(&mut h.script_factor, &mut h.script_lock, h.script_lock_target, h.script_lock_time, dt, plays);
        plays && h.script_stops && now >= h.script_end
    }

    /// The hands may have been let go: once they are back where the items have them, they no longer have to follow the
    /// look.
    pub fn script_went_on(&mut self) {
        let h = &mut self.seen;
        h.script_factor = scalar::clamp(h.script_factor, 0.0, 1.0);
        if self.factor_before > 0.0 && h.script_factor == 0.0 && u32::from(h.script_part) == NO_PART {
            h.keeps_look = [false; 2];
        }
    }

    // ---- what scripts want ----

    /// `script_anim_play`: takes over what the config says of an animation.
    pub fn script_takes(&mut self, lines: &Script, hand: u8) {
        let h = &mut self.seen;
        if lines.has_item {
            h.script_item = lines.item;
            (h.item_attached, h.item_place, h.item_leads_left) = (lines.attached, lines.place, lines.leads_left);
            if !lines.attached {
                h.item = rules::place(lines.item[1], lines.item[0]);
            }
        }
        h.script_offset = lines.offset;
        (h.script_lock_target, h.script_lock_time) = (lines.lock, lines.lock_time);
        h.script_lock = if lines.lock_time > 0.0 { 0.0 } else { lines.lock };
        if h.script_lock > 0.0 {
            h.script_factor = 1.0;
        }
        h.script_part = hand;
    }

    /// The motion has begun, for so many milliseconds, or 0 if it does not end by itself. A motion that is not `there`
    /// ends at once.
    pub fn script_plays(&mut self, now: u32, millis: u32, there: bool) {
        self.seen.script_stops = millis > 0 || !there;
        if self.seen.script_stops {
            self.seen.script_end = now.wrapping_add(millis);
        }
    }

    pub fn move_hand(&mut self, part: u32, at: Vec3, turn: Vec3, fade: f32) {
        for hand in hands_of(part) {
            let o = &mut self.offsets[hand];
            (o.at, o.turn, o.fade, o.on) = (at, turn, scalar::max(fade, 0.001), true);
        }
    }

    pub fn move_back(&mut self, part: u32, fade: f32) {
        for hand in hands_of(part) {
            (self.offsets[hand].fade, self.offsets[hand].on) = (scalar::max(fade, 0.001), false);
        }
    }

    /// `setup_hands`: other hands
    pub fn begin_anew(&mut self) {
        self.offsets = [Offset::NONE; 2];
        self.seen.bare_idle = NO_IDLE;
        self.seen.arms_frame = u32::MAX;
        for arm in &mut self.seen.arms {
            arm.initialized = false;
        }
    }

    pub fn keep_look(&mut self, part: u32, keeps: bool) {
        for hand in hands_of(part) {
            if keeps && !self.seen.keeps_look[hand] {
                self.sway[hand].rest();
            }
            self.seen.keeps_look[hand] = keeps;
        }
    }

    pub fn weigh_sway(&mut self, part: u32, weights: Vec3) {
        for hand in hands_of(part) {
            (self.sway[hand].weights, self.sway[hand].custom) = (weights, true);
        }
    }

    /// They sway like that section says.
    pub fn sway_as(&mut self, part: u32, section: &CStr) {
        let sway = self.game.sway_of(section, self.game.now().wide);
        for hand in hands_of(part) {
            self.sway[hand].own = Some(sway);
        }
    }

    pub fn usual_sway(&mut self, part: u32) {
        for hand in hands_of(part) {
            let s = &mut self.sway[hand];
            (s.weights, s.own, s.custom) = (HandSway::USUAL, None, false);
        }
    }

    pub fn sway_of_hands(&mut self, params: &SwayParams) {
        self.hands_sway = *params;
    }

    // ---- layers ----

    /// `updateMovementLayerState`: a bit for each layer that moves the hands now
    pub fn move_with(&mut self, layers: u32) {
        for layer in &mut self.movement {
            layer.on = false;
        }
        // The one for standing comes first
        for i in [6, 7, 0, 1, 2, 3, 4, 5] {
            let Some(layer) = self.movement.get_mut(i).filter(|_| layers & 1 << i != 0) else { continue };
            let Some(animator) = &mut layer.animator else { continue };
            if !animator.plays() {
                animator.play(true);
            }
            layer.on = true;
        }
    }

    fn layer(&mut self, name: &CStr) -> Option<&mut ScriptLayer> {
        self.layers.iter_mut().find(|l| l.name.as_c_str() == name)
    }

    /// `PlayBlendAnm`
    pub unsafe fn play_layer(&mut self, new: &NewLayer) {
        let text = |t: *const c_char| if t.is_null() { c"" } else { unsafe { CStr::from_ptr(t) } };
        let name = text(new.name);
        if self.layer(name).is_none() {
            let mut animator = Animator::new(name);
            animator.play(new.loops);
            self.layers.push(ScriptLayer {
                name: name.into(),
                animator,
                part: 0,
                power: 1.0,
                loops: false,
                pivot: CString::default(),
                amount: 0.0,
                fade: USUAL_FADE,
                on: true,
            });
        } else if let Some(old) = self.layer(name) {
            if !new.goes_on {
                old.animator.stop();
                old.amount = 0.0;
            }
            if !old.animator.plays() {
                old.animator.play(new.loops);
            }
        }
        let Some(layer) = self.layer(name) else { return };
        layer.animator.set(new.speed, new.loops);
        (layer.part, layer.power, layer.loops) = (new.part, new.power, new.loops);
        (layer.on, layer.fade) = (true, USUAL_FADE);
        layer.pivot = text(new.pivot).into();
    }

    pub fn stop_layer(&mut self, name: &CStr, at_once: bool, fade: f32) {
        if let Some(layer) = self.layer(name) {
            if fade > 0.0 {
                layer.fade = scalar::max(fade, 0.001);
            }
            layer.stop(at_once);
        }
    }

    pub fn stop_layers(&mut self, at_once: bool) {
        for layer in &mut self.layers {
            layer.stop(at_once);
        }
    }

    /// `SetBlendAnmTime`: the rest of it takes so many seconds. The speed for that, or 0
    pub fn hurry_layer(&mut self, name: &CStr, time: f32) -> f32 {
        let Some(layer) = self.layer(name).filter(|l| l.animator.plays()) else { return 0.0 };
        let [now, end] = layer.animator.time();
        let speed = (end - now) / time;
        layer.animator.set(speed, layer.loops);
        speed
    }

    /// Whether it is on, and how much of it there is
    pub fn layer_state(&mut self, name: &CStr) -> Option<(bool, f32)> {
        self.layer(name).map(|l| (l.on, l.amount))
    }

    // ---- empty hands ----

    /// `update_bare_hands`. Whether the player's movement has to be looked at anew
    pub fn bare(&mut self, live: bool) -> bool {
        let h = &mut self.seen;
        if !live {
            h.bare_replay = true; // whatever took the hands
        }
        if live != h.bare_live {
            h.bare_live = live;
            return true;
        }
        if live && h.bare_replay {
            // One frame later, so that the next motion of a script goes first
            h.bare_replay = false;
            h.bare_idle = NO_IDLE;
        }
        false
    }

    /// Their next motion begins anew.
    pub fn bare_again(&mut self) {
        self.seen.bare_idle = NO_IDLE;
    }

    /// Whether they need another motion
    pub fn bare_moves(&mut self, kind: u8) -> bool {
        core::mem::replace(&mut self.seen.bare_idle, kind) != kind
    }

    // ---- arms ----

    /// `set_arm_ik_enabled`: a bit for each arm that is another now
    pub fn let_reach(&mut self, part: u32, on: bool) -> u32 {
        let mut changed = 0;
        for arm in hands_of(part).map(|hand| 1 - hand) {
            if self.seen.arms[arm].enabled != on {
                (self.seen.arms[arm].enabled, self.seen.arms[arm].initialized) = (on, false);
                for bone in &mut self.seen.reached[arm * 4..][..4] {
                    bone.on = false;
                }
                changed |= 1 << arm;
            }
        }
        changed
    }

    /// `solve_hand_ik` begins: 0 if the arm stays as it is, 1 if it is to [`reach`](Self::reach), 2 if it can't
    pub fn arm_begins(&mut self, arm: usize) -> u32 {
        let [right, left, _] = self.seen.items.map(|item| !item.is_null());
        for bone in &mut self.seen.reached[arm * 4..][..3] {
            bone.on = false;
        }
        let a = &self.seen.arms[arm];
        if !(a.enabled && right && (arm == 1 || !left)) {
            0
        } else if a.bones.contains(&NO_BONE) {
            2
        } else {
            1
        }
    }

    /// False if the arm stays as the motion has it.
    pub fn reach(&mut self, arm: usize, now: &ArmNow) -> bool {
        let h = &mut self.seen;
        let bones = &mut h.reached[arm * 4..][..4];
        let target = bones[3];
        let reach = Reach {
            animated: now.animated,
            target: target.on.then_some(&target.place),
            bind: now.bind,
            hands: now.holds_shoulders.then_some(&h.place[1 - arm]),
            shoulder: now.holds_shoulders.then_some(&self.shoulders[arm]),
            tolerance: now.tolerance,
            tolerance_offset: now.tolerance_offset,
        };
        let Some(places) = h.arms[arm].reach(&reach) else { return false };
        for (bone, place) in bones.iter_mut().zip(places) {
            *bone = Reached { place, on: true };
        }
        true
    }
}

impl ScriptLayer {
    fn stop(&mut self, at_once: bool) {
        if at_once {
            self.animator.stop();
            self.amount = 0.0;
        }
        self.on = false;
    }
}

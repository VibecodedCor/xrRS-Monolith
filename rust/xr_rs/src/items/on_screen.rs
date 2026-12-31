//! What happens with the player's hands on the screen: which models they have, what they and the items in them play, what a
//! script lets them do, a frame of them, and how they keep off walls. From `player_hud` and `attachable_hud_item`
//! (`src/xrGame/player_hud.cpp`). Where the hands are is [`super::both_hands`].
//!
//! Most of it calls the game, and what it calls may come back here. So [`Hands`] is an address, and nothing that is borrowed of
//! the hands lives while the game is asked.

use super::both_hands::{ArmNow, BothHands, Frame, Layers, Swaying, WholeHands, LEFT, RIGHT};
use super::hand_calls::{Hand, Item};
use super::hand_models::{Model, Models, MotionInfo, BoneCall, NO_BONE, NO_MOTION};
use super::hands_game::{make, Game, Now, GAME};
use super::hands_play::{self, OnTop};
use super::held::{self, Measures, Motion, Motions, Script};
use super::held_item::{HeldItem, SCOPE};
use crate::graphics::animation::plays::MAX_PARTS;
use crate::graphics::animation::walk::Instance;
use crate::graphics::hands as models;
use crate::math::{Matrix, Vec3};
use crate::player_hud::{self as rules, NO_PART};
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering};
use std::ffi::CString;

/// Empty hands
const DOWN: &CStr = c"hand_idle_doun";
const IDLE: &CStr = c"anm_idle";
/// `CHUDState::EHudStates`
const STATE_IDLE: u32 = 0;
const STATE_BORE: u32 = 4;
/// `EFreelookStates`
const LOOKS: [u8; 2] = [1, 2];
/// `NW_POS`: items give way to walls.
const GIVES_WAY: i32 = 2;
/// Milliseconds of a motion that there is not
const NO_LENGTH: u32 = 100;

/// `BoneID` for each part of an arm that reaches, left and right
const ARMS: [[&CStr; 4]; 2] =
    [[c"l_upperarm", c"l_forearm", c"l_forearm_twist", c"l_hand"], [c"r_upperarm", c"r_forearm", c"r_forearm_twist", c"r_hand"]];
const FINGERS: [&CStr; 3] = [c"r_finger0", c"r_finger01", c"r_finger02"];
/// Of each model the arm that the other one shows
const UNUSED: [&CStr; 2] = [c"l_clavicle", c"r_clavicle"];

/// Of a bone that the hands move: what its callback is given
#[repr(C)]
pub struct Moved {
    hands: *mut WholeHands,
    /// Of [`BothHands::reached`], or of the fingers behind them
    which: usize,
}

/// The names that a script has given: of a section and a motion in it
type Played = Option<(CString, CString)>;

/// What only this file sees of the hands
pub struct Wear {
    /// `m_sect_name`: that of the outfit
    section: CString,
    /// `script_override_arms`: a script has given the hands, and an outfit does not change them.
    by_script: bool,
    /// `m_ancors`: the bones that hold items
    anchors: Vec<u16>,
    /// `m_hud_sway_hands_sect`: whose sway has been read
    sway_of: CString,
    played: Played,
    /// `m_bare_hands_sect`, and its motions
    bare: Option<(CString, *const Motions)>,
    moved: Vec<Moved>,
}

impl Wear {
    pub fn new() -> Wear {
        Wear { section: CString::default(), by_script: false, anchors: Vec::new(), sway_of: CString::default(), played: None, bare: None, moved: Vec::new() }
    }
}

impl Default for Wear {
    fn default() -> Self {
        Self::new()
    }
}

/// The hands. They are there as long as anything here runs.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Hands(pub *mut WholeHands);

/// `g_player_hud`: null while there is none. Only the main thread asks for it.
static THERE: AtomicPtr<WholeHands> = AtomicPtr::new(null_mut());

// SAFETY of all of these: see [`Hands`] and the top of the file.
impl Hands {
    /// Those of the player, if there are any now
    pub fn now() -> Option<Hands> {
        let hands = THERE.load(Ordering::Relaxed);
        (!hands.is_null()).then_some(Hands(hands))
    }

    /// The player gets them. Panics if a line of `[hud_movement_layers]` is wrong.
    pub(crate) fn make() {
        let mut hands = Box::new(WholeHands::new(&GAME));
        assert!(GAME.read(c"hud_movement_layers", |from| hands.read(from)), "Wrong definition in [hud_movement_layers]");
        let hands = Hands(Box::into_raw(hands));
        THERE.store(hands.0, Ordering::Relaxed);
        hands.load_default();
    }

    pub(crate) fn load_default(self) {
        self.load(c"actor_hud_05", true);
    }

    pub(super) fn all<'a>(self) -> &'a mut WholeHands {
        unsafe { &mut *self.0 }
    }

    pub(crate) fn seen<'a>(self) -> &'a mut BothHands {
        unsafe { &mut (*self.0).seen }
    }

    fn wear<'a>(self) -> &'a mut Wear {
        unsafe { &mut (*self.0).wear }
    }

    pub(super) fn game(self) -> &'static Game {
        self.all().game
    }

    pub(crate) fn models(self) -> Models {
        self.all().models
    }

    fn item<'a>(self, place: usize) -> Option<&'a HeldItem> {
        unsafe { self.seen().items[place].as_ref() }
    }

    /// What is in the right hand, or for both
    pub fn in_right(self) -> Option<Item> {
        self.item(RIGHT).map(|item| item.owner).filter(|item| !item.is_null())
    }

    /// It is in the right hand.
    pub fn holds(self, owner: Item) -> bool {
        self.item(RIGHT).is_some_and(|item| item.owner == owner)
    }

    /// Who are in the hands: right, left, and what is mounted on the right one
    fn each_item(self, mut act: impl FnMut(*mut HeldItem)) {
        for place in 0..3 {
            let item = self.seen().items[place]; // the one before may have changed it
            if !item.is_null() {
                act(item);
            }
        }
    }

    pub fn section<'a>(self) -> &'a CStr {
        &self.wear().section
    }

    pub fn model_of(self, place: usize) -> Model {
        self.item(place).map_or(null_mut(), |item| item.model)
    }

    /// Nobody asks for them any more.
    pub unsafe fn delete(self) {
        self.drop_models();
        self.drop_script_item();
        super::hands_game::let_layers(-1);
        let _ = THERE.compare_exchange(self.0, null_mut(), Ordering::Relaxed, Ordering::Relaxed);
        drop(unsafe { Box::from_raw(self.0) });
    }

    fn renew(self, model: Model) {
        let m = self.models();
        unsafe {
            (m.changed)(model);
            (m.calculate)(model);
        }
    }

    fn go_on(self, model: Model) {
        unsafe { (self.models().tracks)(model) };
        self.renew(model);
    }

    // ---- which hands ----

    fn drop_models(self) {
        for hand in [RIGHT, LEFT] {
            let model = core::mem::replace(&mut self.seen().models[hand], null_mut());
            self.game().drop_model(model);
        }
    }

    pub fn drop_script_item(self) {
        let model = core::mem::replace(&mut self.seen().script_model, null_mut());
        self.game().drop_model(model);
    }

    /// `load`: the hands of an outfit. `force`: also if they are these already
    pub fn load(self, section: &CStr, force: bool) {
        if !force && section == self.section() {
            return;
        }
        let game = self.game();
        let before = core::mem::replace(&mut self.wear().section, section.to_owned());
        let section = self.section().to_owned();
        if !self.wear().by_script {
            self.drop_models();
            let [right, left] = game.read(&section, |from| {
                let right = from.ask_text(c"visual", true).unwrap_or_default();
                [right, from.ask_text(c"visual_2", false).unwrap_or(right)].map(CStr::to_owned)
            });
            for (hand, file) in [(RIGHT, right), (LEFT, left)] {
                let model = game.model(&file, make::HANDS | make::ALWAYS_SEEN);
                assert!(!model.is_null(), "the hands '{}' have no motions, section {}", file.to_string_lossy(), section.to_string_lossy());
                self.seen().models[hand] = model;
            }
            self.put_on(&section);
        }
        if before != section {
            game.hands_changed(&section, &before);
        }
    }

    /// `load_script`: from now on only scripts change them.
    pub fn load_by_script(self, section: &CStr) {
        self.wear().by_script = false;
        self.load(section, true);
        self.wear().by_script = true;
    }

    /// `reset_model_script`
    pub fn load_again(self) {
        self.wear().by_script = false;
        let section = self.section().to_owned();
        self.load(&section, true);
    }

    /// `setup_hands`
    fn put_on(self, section: &CStr) {
        let (game, m) = (self.game(), self.models());
        let models = self.seen().models;
        let reload = !(self.seen().items[RIGHT].is_null() && self.seen().items[LEFT].is_null());
        self.all().begin_anew();

        let find = |hand: usize, name: &CStr| unsafe { (m.bone)(models[hand], name.as_ptr()) };
        let call = |hand: usize, bone: u16, call: BoneCall, which: usize| {
            if bone != NO_BONE {
                let param = &raw mut self.wear().moved[which];
                unsafe { (m.call)(models[hand], bone, Some(call), param.cast()) };
            }
        };
        if self.wear().moved.is_empty() {
            self.wear().moved = (0..11).map(|which| Moved { hands: self.0, which }).collect();
        }
        for (arm, names) in ARMS.iter().enumerate() {
            for (i, name) in names.iter().enumerate() {
                let hand = 1 - arm;
                let bone = find(hand, name);
                self.seen().arms[arm].bones[i] = bone;
                call(hand, bone, arm_bone, arm * 4 + i);
            }
        }
        for (i, name) in FINGERS.iter().enumerate() {
            call(RIGHT, find(RIGHT, name), finger_bone, 8 + i);
        }
        for hand in [RIGHT, LEFT] {
            let bone = find(hand, UNUSED[hand]);
            if bone != NO_BONE {
                unsafe { (m.show)(models[hand], bone, false) };
            }
        }

        game.lines(section, |key, bone| {
            if key.to_bytes().starts_with(b"ancor_") {
                self.wear().anchors.push(find(RIGHT, bone));
            }
        });
        let mut n = 0;
        while let Some(section) = self.all().forget_motions(n) {
            if game.has_section(&section) {
                self.read_motions(&section);
            }
            n += 1;
        }

        if reload {
            for hand in [LEFT, RIGHT] {
                if let Some(owner) = self.item(hand).map(|item| item.owner) {
                    Hand::new(owner).play_again();
                }
            }
        } else {
            models.iter().for_each(|model| unsafe { (m.cycle_named)(*model, DOWN.as_ptr()) });
        }
        for model in models {
            self.renew(model);
            game.is_warm(model);
        }
    }

    /// What the hands could not do without, if a script gave them this model: a bone, or their motion at rest
    fn misses(self, hand: usize, model: Model) -> Option<&'static CStr> {
        let m = self.models();
        let of_hand: &[&CStr] = if hand == RIGHT { &FINGERS } else { &[] };
        let bones = [UNUSED[hand]].into_iter().chain(of_hand.iter().copied()).chain(ARMS[1 - hand]);
        let bone = { bones }.find(|name| unsafe { (m.bone)(model, name.as_ptr()) } == NO_BONE);
        bone.or_else(|| (unsafe { (m.find)(model, DOWN.as_ptr()) } == NO_MOTION).then_some(DOWN))
    }

    /// `set_hands_visuals`: a script gives them other models. Without one for the left hand both get the same.
    pub fn wear_models(self, right: &CStr, left: &CStr) -> bool {
        let game = self.game();
        let say = |text: &[&[u8]]| {
            let line: Vec<&[u8]> = [&b"!player_hud::set_hands_visuals "[..]].into_iter().chain(text.iter().copied()).collect();
            game.log(&line);
            false
        };
        if self.section().is_empty() {
            return say(&[b"called before a hud section is loaded"]);
        }
        if right.is_empty() {
            return say(&[b"called without a right hand visual"]);
        }
        let files = [right, if left.is_empty() { right } else { left }];
        let [r, l] = files.map(CStr::to_bytes);
        if !files.iter().all(|file| game.has_model(file)) {
            return say(&[b"cannot find [", r, b"] or [", l, b"]"]);
        }
        let models = files.map(|file| game.model(file, make::HANDS));
        let drop_all = || models.iter().for_each(|model| game.drop_model(*model));
        if models.contains(&null_mut()) {
            drop_all();
            return say(&[b"[", r, b"] or [", l, b"] is not an animated visual"]);
        }
        for hand in [RIGHT, LEFT] {
            if let Some(missing) = self.misses(hand, models[hand]) {
                let section = self.section().to_bytes();
                say(&[b"[", files[hand].to_bytes(), b"] has no [", missing.to_bytes(), b"], hud section [", section, b"] keeps its hands"]);
                drop_all();
                return false;
            }
        }
        self.drop_models();
        self.seen().models = models;
        self.put_on(&self.section().to_owned());
        true
    }

    // ---- motions ----

    fn read_motions(self, section: &CStr) {
        let (find, model) = (self.models().find, self.seen().models[RIGHT]);
        let motions = self.all().motions(section).0 as *mut Motions; // it stays where it is
        self.game().lines(section, |alias, line| {
            let find = |name: &CStr| Some(unsafe { find(model, name.as_ptr()) }).filter(|id| *id != NO_MOTION);
            unsafe { (*motions).line(alias, line, find) }
        });
    }

    /// `get_hand_motions`: those that a section has for the hands
    pub fn motions<'a>(self, section: &CStr) -> &'a Motions {
        if self.all().motions(section).1 {
            self.read_motions(section);
        }
        self.all().motions(section).0
    }

    pub fn info(self, motion: u32) -> MotionInfo {
        let mut info = MotionInfo { definition: null(), stops: false, speed: 0.0, length: 0.0 };
        unsafe { (self.models().info)(self.seen().models[RIGHT], motion, &mut info) };
        info
    }

    /// `motion_length`: milliseconds, or 0 if it does not end by itself, but for `whole`. And its definition
    pub fn length(self, motion: u32, speed: f32, whole: bool) -> (u32, *const c_void) {
        let info = self.info(motion);
        (if whole || info.stops { rules::millis(info.length, info.speed, speed) } else { 0 }, info.definition)
    }

    /// The same of what a section names so
    pub fn length_of(self, section: &CStr, name: &CStr, variant: u8, whole: bool) -> (u32, *const c_void) {
        let variants = self.motions(section).find(name).map(Motion::variants).unwrap_or_default();
        match variants.get(usize::from(variant)).or(variants.first()) {
            Some(motion) => self.length(motion.id, 1.0, whole),
            None => (NO_LENGTH, null()),
        }
    }

    /// `motion_is_stop_at_end`
    pub fn stops(self, section: &CStr, name: &CStr) -> bool {
        let variants = self.motions(section).find(name).map(Motion::variants).unwrap_or_default();
        variants.first().is_none_or(|motion| self.info(motion.id).stops)
    }

    fn any<'a>(self, motion: &'a Motion) -> (u8, u32, &'a CStr) {
        let variants = motion.variants();
        let which = self.game().random().draw(|random| random.rand_i_max(variants.len() as i32)) as u8;
        let variant = &variants[usize::from(which)];
        (which, variant.id, variant.name())
    }

    /// `anim_play`: what the hand of an item plays, 0 the right one. How long it takes, and its definition
    pub fn play(self, hand: u16, motion: u32, mix: bool, speed: f32) -> (u32, *const c_void) {
        unsafe { hands_play::play(self.0, self.who_plays(hand), motion, mix, speed, false) };
        self.length(motion, speed, false)
    }

    /// 0 for both hands, 1 for the left and 2 for the right one
    fn who_plays(self, hand: u16) -> u32 {
        match (hand, self.item(RIGHT).is_some() && self.item(LEFT).is_some()) {
            (_, false) => 0,
            (0, _) => 2,
            _ => 1,
        }
    }

    /// `create_hand_motion`: one more motion for a section. False if it has one of this name
    pub fn add_motion(self, section: &CStr, alias: &CStr, of_hands: &CStr, of_item: &CStr) -> bool {
        self.motions(section);
        let (find, model) = (self.models().find, self.seen().models[RIGHT]);
        let find = |name: &CStr| Some(unsafe { find(model, name.as_ptr()) }).filter(|id| *id != NO_MOTION);
        self.all().motions(section).0.add(alias, [of_hands, of_item], find)
    }

    /// The motion of an item, or "idle" if it has none of the name
    fn play_item(self, model: Model, name: &CStr, section: &CStr, mix: bool, speed: f32, scale: f32) {
        let m = self.models();
        let motion = self.ready_item(model, name, section, scale);
        unsafe {
            for part in 0..(m.parts)(model) {
                (m.cycle)(model, part, motion, mix, speed);
            }
            (m.changed)(model);
        }
    }

    /// The motion of an item for [`play_item`](Self::play_item). The root of its model stays where it is from now on
    fn ready_item(self, model: Model, name: &CStr, section: &CStr, scale: f32) -> u32 {
        let m = self.models();
        let find = |name: &CStr| Some(unsafe { (m.find)(model, name.as_ptr()) }).filter(|id| *id != NO_MOTION);
        let Some(motion) = find(name).or_else(|| find(c"idle")) else {
            panic!("model has no motion [idle], section {}", section.to_string_lossy());
        };
        unsafe { (m.root)(model, scale) };
        motion
    }

    // ---- what a script plays ----

    /// The motion of a section, and a line in the log if there is none
    fn motion_for_script<'a>(self, section: &CStr, name: &CStr) -> Option<&'a Motion> {
        let (game, of, named) = (self.game(), section.to_bytes(), name.to_bytes());
        if !game.has_section(section) {
            game.log(&[b"!script motion section [", of, b"] does not exist"]);
            return None;
        }
        let motion = self.motions(section).find(name);
        match motion {
            None => game.log(&[b"!script motion [", named, b"] not found in section [", of, b"]"]),
            Some(motion) if motion.variants().is_empty() => game.log(&[b"!script motion [", named, b"] in section [", of, b"] has no animations"]),
            _ => return motion,
        }
        None
    }

    pub fn length_for_script(self, section: &CStr, name: &CStr, speed: f32) -> u32 {
        self.motion_for_script(section, name).map_or(0, |motion| self.length(motion.variants()[0].id, speed, false).0)
    }

    /// `set_hand_pose`
    pub fn pose(self, hand: u32, section: &CStr, name: &CStr, fades: [f32; 2], mix: bool) {
        if let Some(motion) = self.motion_for_script(section, name) {
            let motion = self.any(motion).1;
            unsafe { hands_play::pose(self.0, hand, motion, fades, mix) };
        }
    }

    /// `set_part_cycle_time`: `share` of the way, or `time` if it isn't 0
    pub fn set_time(self, part: u32, share: f32, time: f32) {
        unsafe { hands_play::set_time(self.0, part, share, time, self.model_of(RIGHT)) };
    }

    /// `script_anim_play`: 0 the right arm, 1 the left one, 2 both. How long it takes in milliseconds
    pub fn play_script(self, hand: u8, section: &CStr, name: &CStr, mix: bool, speed: f32) -> u32 {
        let game = self.game();
        let begins = |millis: u32, there: bool| self.all().script_plays(game.now().time, millis, there);
        // The one before it is replaced and tells of no end.
        self.wear().played = None;
        if !game.has_section(section) {
            game.log(&[b"!script motion section [", section.to_bytes(), b"] does not exist"]);
            begins(0, false);
            return 0;
        }
        let wide = game.now().wide;
        let lines = game.read(section, |from| Script::read(from, wide));
        if lines.has_item {
            self.drop_script_item();
            self.make_script_item(section);
        }
        self.all().script_takes(&lines, hand);
        let Some(motion) = self.motion_for_script(section, name) else {
            begins(0, false);
            return 0;
        };
        // Only now, so that one that failed tells nothing
        self.wear().played = Some((section.to_owned(), name.to_owned()));
        let (_, id, own_name) = self.any(motion);
        // A motion that the hands lack was replaced with that of empty hands, under its own name.
        let there = unsafe { (self.models().find)(self.seen().models[RIGHT], own_name.as_ptr()) } != NO_MOTION;
        // After what can fail, so that the hand before goes back
        self.seen().script_last_part = hand;
        let item = self.seen().script_model;
        if !item.is_null() {
            self.play_item(item, motion.for_item(own_name), section, mix, speed, 1.0);
        }
        let who = [2, 1, 0].get(usize::from(hand)).copied().unwrap_or(1);
        unsafe { hands_play::play(self.0, who, id, mix, speed, true) };
        let millis = self.length(id, speed, false).0;
        begins(millis, there);
        self.look_how_it_moves();
        millis
    }

    fn make_script_item(self, section: &CStr) {
        let game = self.game();
        let file = game.read(section, |from| from.ask_text(c"item_visual", true).unwrap_or_default().to_owned());
        self.seen().script_model = game.model(&file, 0);
        game.made_item(section);
    }

    /// `StopScriptAnim`. `stopped`: before its end
    pub fn stop_script(self, stopped: bool) {
        let game = self.game();
        let h = self.seen();
        let part = u32::from(core::mem::replace(&mut h.script_part, NO_PART as u8));
        let played = self.wear().played.take();
        self.drop_script_item();
        (self.seen().item_leads_left, self.seen().script_lock) = (false, 0.0);
        self.look_how_it_moves();

        if part > 2 {
            game.blame(format!("![player_hud::StopScriptAnim()] invalid script_anim_part {part}, must be < 3"));
        }
        // Bare hands keep their last frame, and begin anew by themselves.
        if part < 2 && !self.are_bare() {
            unsafe { hands_play::follow(self.0, part as u16 + 1) };
        }
        if part > 1 || self.item(part as usize).is_some() {
            self.player_moves(0);
        }
        // Last, so that the script may begin the next one
        if let (Some((section, name)), true) = (played, part < 3) {
            if !section.is_empty() {
                game.script_over(part, &section, &name, stopped);
            }
        }
    }

    /// `script_anim_blocked_reason`: 0 for allowed, 1 and 2 the right item is busy or played with, 3 and 4 the left one, 5 a
    /// script has the hands
    pub fn blocked(self) -> u32 {
        let does = [RIGHT, LEFT].map(|hand| {
            let Some(state) = self.item(hand).map(HeldItem::state) else { return 0 };
            if state.is_pending() { 1 } else if state.state == STATE_BORE { 2 } else { 0 }
        });
        rules::blocked_reason(does, self.seen().script_part.into())
    }

    fn update_script_item(self) {
        let h = self.seen();
        let bone = self.bone_for(h.item_place.into(), h.item_leads_left);
        h.script_item_follows(&bone);
        if !h.script_model.is_null() {
            self.go_on(h.script_model);
        }
    }

    // ---- empty hands ----

    /// `bare_hands_active`
    pub fn are_bare(self) -> bool {
        let h = self.seen();
        self.wear().bare.is_some() && h.items[RIGHT].is_null() && h.items[LEFT].is_null() && u32::from(h.script_part) == NO_PART
    }

    pub fn bare_section<'a>(self) -> Option<&'a CStr> {
        self.wear().bare.as_ref().map(|(section, _)| section.as_c_str())
    }

    /// `update_bare_hands`
    fn update_bare(self) {
        let live = self.are_bare();
        if self.all().bare(live) {
            self.look_how_it_moves();
        }
        let Some(motions) = self.wear().bare.as_ref().filter(|_| live).map(|(_, motions)| unsafe { &**motions }) else { return };
        const NAMES: [&CStr; 3] = [IDLE, c"anm_idle_moving", c"anm_idle_sprint"];
        let kind = self.bare_kind();
        if !self.all().bare_moves(kind) {
            return;
        }
        let find = |name: &CStr| motions.find(name).filter(|motion| !motion.variants().is_empty());
        if let Some(motion) = find(NAMES[usize::from(kind)]).or_else(|| find(IDLE)) {
            let motion = self.any(motion).1;
            unsafe { hands_play::play(self.0, 0, motion, true, 1.0, false) };
        }
    }

    /// 0 at rest, 1 while walking, 2 in a sprint. Layers show the walk if they are on, as with an item.
    fn bare_kind(self) -> u8 {
        let game = self.game();
        match game.player() {
            Some(p) if p.moves && !game.now().layers => match rules::idle_kind(true, p.sprints, p.crouches) {
                1 => 2,
                2 => 1,
                _ => 0,
            },
            _ => 0,
        }
    }

    /// `SetBareHands`: how empty hands move, or that they are not seen
    pub fn set_bare(self, section: &CStr) -> bool {
        let game = self.game();
        let say = |text: &[&[u8]]| {
            game.log(text);
            false
        };
        let name = section.to_bytes();
        if name.is_empty() {
            self.wear().bare = None;
            self.update_bare();
            return true;
        }
        let model = self.seen().models[RIGHT];
        if model.is_null() {
            return say(&[b"!player_hud::SetBareHands called with no hands model loaded"]);
        }
        if !game.has_section(section) {
            return say(&[b"!player_hud::SetBareHands section [", name, b"] does not exist"]);
        }
        let motions = self.motions(section);
        let idle = motions.find(IDLE).filter(|idle| !idle.variants().is_empty());
        if !idle.is_some_and(|idle| unsafe { (self.models().find)(model, idle.base()) } != NO_MOTION) {
            return say(&[b"!player_hud::SetBareHands section [", name, b"] has no anm_idle on the hands model"]);
        }
        self.wear().bare = Some((section.to_owned(), motions));
        self.all().bare_again();
        self.update_bare();
        true
    }

    // ---- items ----

    /// `attach_item`
    pub fn take(self, item: *mut HeldItem) {
        let (place, owner) = unsafe { (usize::from((*item).at), (*item).owner) };
        let before = self.seen().items[place];
        if before == item {
            return;
        }
        unsafe {
            if !before.is_null() {
                let before = Hand::new((*before).owner);
                before.ways().is_let_go(before);
            }
            self.seen().items[place] = item;
            if let (RIGHT, Some(left)) = (place, self.item(LEFT)) {
                let left = Hand::new(left.owner);
                left.ways().fits(left, owner);
            }
            let taken = Hand::new(owner);
            taken.ways().is_held(taken);
        }
        self.look_how_it_moves();
    }

    /// `detach_item_idx`
    pub fn let_go(self, place: usize) {
        let Some(item) = self.item(place) else { return };
        let gone = Hand::new(item.owner);
        gone.ways().is_let_go(gone);
        self.seen().items[place] = null_mut();
        // The right hand may stay to be seen.
        let left = self.item(LEFT).filter(|_| place == RIGHT);
        let idle = left.and_then(|left| unsafe { left.motions.as_ref() }?.find(IDLE)?.variants().first());
        unsafe { hands_play::let_go(self.0, place, idle.map_or(NO_MOTION, |idle| idle.id)) };
    }

    /// `detach_item`
    pub fn let_go_of(self, owner: Item) {
        if let Some(place) = self.place_of(owner) {
            let own = usize::from(self.item(place).map_or(0, |item| item.at));
            if own == place {
                self.let_go(place);
            }
        }
    }

    /// `GetPick` of what a hand holds, if it holds something
    pub fn pick_of<'a>(self, hand: usize) -> Option<&'a mut super::hud_item::Pick> {
        self.item(hand).map(|item| &mut Hand::new(item.owner).it().pick)
    }

    /// From where and which way what is in the hands would shoot or fly. None: there is nothing in them.
    pub(crate) fn aim(self) -> Option<(Vec3, Vec3)> {
        let hand = Hand::new(self.item(0).or_else(|| self.item(1))?.owner);
        let pick = &mut hand.it().pick;
        hand.ways().aims(hand, pick);
        Some((pick.start, pick.dir))
    }

    /// `IsAttachedToHUD`
    pub fn place_of(self, owner: Item) -> Option<usize> {
        (0..3).find(|&place| self.item(place).is_some_and(|item| item.owner == owner))
    }

    /// `allow_activation`
    pub fn may_take(self, item: Item) -> bool {
        if u32::from(self.seen().script_part) != NO_PART {
            return false;
        }
        self.item(LEFT).is_none_or(|left| {
            let left = Hand::new(left.owner);
            left.ways().fits(left, item)
        })
    }

    /// `bone_for`: that an item goes with
    fn bone_for(self, place: usize, leads_left: bool) -> Matrix {
        let hand = if place == 0 { RIGHT } else { LEFT };
        let bone = self.wear().anchors[if leads_left { 0 } else { place }];
        unsafe { *(self.models().place)(self.seen().models[hand], bone) }
    }

    /// `inertion_allowed`
    pub fn may_sway(self) -> bool {
        self.item(RIGHT).is_none_or(|item| item.state().sways())
    }

    /// `need_blend_anm`: whether layers move this hand while the player walks
    pub fn needs_layers(self, hand: usize) -> bool {
        let part = usize::from(self.seen().script_part);
        hand <= LEFT && (self.are_bare() || part == hand || part == 2 || self.item_needs_layers(hand))
    }

    fn item_needs_layers(self, hand: usize) -> bool {
        let Some(owner) = self.item(hand).map(|item| item.owner) else { return false };
        let mut now = super::motions::Holding::NOTHING;
        Hand::new(owner).look(&mut now);
        now.needs_layers()
    }

    /// `updateMovementLayerState`
    pub fn look_how_it_moves(self) {
        let game = self.game();
        let Some(p) = game.player() else { return };
        let script = u32::from(self.seen().script_part) != NO_PART;
        let needed = script || self.are_bare() || [RIGHT, LEFT].into_iter().any(|hand| self.item_needs_layers(hand));
        let mut layers = 0;
        if needed {
            let zoomed = self.item(RIGHT).and_then(|item| game.gun(item.owner)).is_some_and(|gun| gun.zoom.on);
            layers = rules::movement_layers(zoomed, p.moves, p.moves && p.crouches, p.moves && p.sprints, p.moves && p.runs);
        }
        self.all().move_with(layers);
    }

    /// `OnMovementChanged`. 0: something else has changed how the items rest.
    pub fn player_moves(self, command: u32) {
        let game = self.game();
        self.each_item(|item| {
            let (owner, state) = unsafe { ((*item).owner, (*item).state) };
            let rests = unsafe { (*state).state } == STATE_IDLE;
            if command == 0 {
                if rests {
                    Hand::new(owner).play_idle();
                }
                return;
            }
            if rests && rules::starts_anew(unsafe { (*state).stops }, command) {
                Hand::new(owner).play_idle();
                unsafe { (*state).step_since = game.now().time };
            }
            let hand = Hand::new(owner);
            hand.ways().moves(hand, command);
        });
        game.player_moved(command);
        self.look_how_it_moves();
    }

    // ---- a frame ----

    /// `sway_hands`: the items have swayed, what a script holds sways on its own.
    fn place(self, now: &Now) {
        let game = self.game();
        let Some(p) = game.player() else { return };
        let shake = if self.item(LEFT).is_some() { game.zoomed_gun() } else { null() };
        let allowed = self.may_sway();
        if self.seen().sways != [false; 2] && self.wear().sway_of != self.wear().section {
            let section = self.section();
            self.all().sway_of_hands(&game.sway_of(section, now.wide));
            self.wear().sway_of = section.to_owned();
        }
        let swaying = Swaying {
            items: self.measures(),
            shake: unsafe { shake.as_ref() }.map(|gun| &gun.shake),
            dt: now.dt,
            yaw: p.yaw_speed,
            pitch: p.pitch_speed,
            walks: p.walks,
            leans: p.free_look == 0,
            allowed,
        };
        self.all().place(&swaying);
    }

    fn measures<'a>(self) -> [Option<&'a Measures>; 2] {
        [RIGHT, LEFT].map(|hand| self.item(hand).map(|item| &item.measures))
    }

    /// `update`: `camera` is where the player's eyes are.
    pub fn update(self, camera: &Matrix) {
        let game = self.game();
        self.update_bare();

        let now = game.now();
        let Some(p) = game.player() else { return };
        let frame = Frame {
            camera,
            items: self.measures(),
            is_weapon: [RIGHT, LEFT].map(|hand| self.item(hand).is_some_and(|item| game.gun(item.owner).is_some())),
            looks: LOOKS.contains(&p.free_look),
            safe: p.safe,
            holds_shoulders: now.holds_shoulders,
            dt: now.dt,
            fov: now.fov,
            torso_yaw: p.torso_yaw,
            camera_yaw: if unsafe { *p.look_share } > 0.0 { p.camera_yaw } else { 0.0 },
            look_offset: now.look_offset,
        };
        self.all().begin(&frame, unsafe { &mut *p.look_share });

        for hand in [RIGHT, LEFT] {
            self.item_sways(hand, &p, &now);
        }
        self.place(&now);
        for hand in [RIGHT, LEFT] {
            self.go_on(self.seen().models[hand]);
        }

        // Hands that are locked to the camera go with it, without what moves them else.
        let lock = (self.seen().script_lock > 0.0).then(|| game.camera());
        let layers = Layers { camera: lock.as_ref(), dt: now.dt, needs: [RIGHT, LEFT].map(|hand| self.needs_layers(hand)) };
        let (m, models) = (self.models(), self.seen().models);
        self.all().add_layers(&layers, |hand, name| unsafe {
            let bone = (m.bone)(models[hand], name.as_ptr());
            (bone != NO_BONE).then(|| *(m.place)(models[hand], bone))
        });

        self.each_item(|item| unsafe { HeldItem::update(item, self, true) });
        if self.seen().item_attached && !self.seen().script_model.is_null() {
            self.update_script_item();
        }
        if self.all().script_goes_on(now.dt, now.time) {
            self.stop_script(false);
        }
        self.all().script_went_on();
    }

    /// `OnFrame`: the picks and walls of the items, and arms that reach for something
    pub fn frame(self) {
        let game = self.game();
        for hand in [RIGHT, LEFT] {
            self.item_frame(hand);
        }
        if game.now().wall == GIVES_WAY {
            self.give_way();
        }
        if self.seen().models.contains(&null_mut()) || !game.player().is_some_and(|p| p.is_seen_through) {
            return;
        }
        for hand in [RIGHT, LEFT] {
            let item = self.seen().items[hand];
            if !item.is_null() {
                self.hang_on(item);
            }
        }
        self.reach();
        self.hang();
    }

    /// Of an item near a wall: how it moves out of the way. 1 the right one, 2 the left one
    fn away(self, which: u32, item: &HeldItem) -> Matrix {
        let game = self.game();
        let offset = item.state().wall_offset;
        let mut wall = Matrix::IDENTITY;
        let mut dir = rules::away(unsafe { (*game.item(item.owner).pick).barrel.k }, unsafe { &*game.now().view });
        if !super::hands_draw::asks_script(which, offset, dir, &mut wall) {
            rules::give_way(&mut wall, &mut dir, offset);
        }
        wall
    }

    fn keep_off(self, hand: usize, wall: &mut Matrix) {
        let item = self.seen().items[hand];
        unsafe { rules::keep_off(&mut self.seen().place[hand], wall, &mut (*item).place) };
        self.look_along(hand);
    }

    fn give_way(self) {
        let mut of_right = Matrix::IDENTITY;
        if let Some(item) = self.item(RIGHT) {
            of_right = self.away(1, item);
            if self.item(LEFT).is_none() {
                let place = &mut self.seen().place[LEFT];
                *place = place.mul_43(&of_right);
            }
            self.keep_off(RIGHT, &mut of_right);
        }
        if let Some(item) = self.item(LEFT) {
            let mut of_left = self.away(2, item);
            // While aiming it goes with the weapon.
            if let Some(gun) = self.item(RIGHT).and_then(|item| self.game().gun(item.owner)) {
                rules::goes_with(&mut of_left, &of_right, gun.zoom.raised);
            }
            self.keep_off(LEFT, &mut of_left);
        }
        if let Some(scope) = unsafe { self.seen().items[SCOPE].as_mut() } {
            scope.place = scope.place.mul_43(&of_right);
        }
    }

    /// `finalize_hands_ik`, once in a frame
    fn reach(self) {
        let now = self.game().now();
        if core::mem::replace(&mut self.seen().arms_frame, now.frame) == now.frame {
            return;
        }
        self.game().aim_arms();
        for arm in 0..2 {
            self.reach_with(arm, &now);
        }
    }

    /// `solve_hand_ik`: 0 the left arm
    fn reach_with(self, arm: usize, now: &Now) {
        const REACHES: u32 = 1;
        const HAS_NO_BONES: u32 = 2;
        let (m, model) = (self.models(), self.seen().models[1 - arm]);
        let begins = self.all().arm_begins(arm);
        if begins == HAS_NO_BONES {
            return;
        }
        if begins == REACHES {
            let (bones, is_known) = (self.seen().arms[arm].bones, self.seen().arms[arm].initialized);
            let mut animated = [Matrix::IDENTITY; 4];
            for (place, bone) in animated.iter_mut().zip(bones) {
                unsafe { (m.alone)(model, bone, place) };
            }
            let mut bind = [Matrix::IDENTITY; 3];
            if !is_known {
                unsafe { (m.bind)(model, &[bones[1], bones[2], bones[3]], &mut bind) };
            }
            let arm_now = ArmNow {
                animated,
                bind: (!is_known).then_some(&bind),
                tolerance: now.tolerance,
                tolerance_offset: now.tolerance_offset,
                holds_shoulders: now.holds_shoulders,
            };
            if !self.all().reach(arm, &arm_now) {
                return;
            }
        }
        // The callbacks put the bones where they are to be.
        self.renew(model);
    }
}

/// `IKHandCallback`: a bone of an arm that reaches for something
///
/// # Safety
/// The hands gave the bone what it brings, and are there as long as their models.
pub unsafe extern "C-unwind" fn arm_bone(bone: *mut Instance) {
    unsafe {
        let moved = &*(*bone).callback_param().cast::<Moved>();
        let seen = &raw const (*moved.hands).seen;
        let arm = moved.which / 4;
        let reached = (*seen).reached[moved.which];
        let is_free = arm == 1 || (*seen).items[LEFT].is_null();
        if is_free && (*seen).arms[arm].enabled && reached.on {
            *bone.cast() = reached.place; // the matrix comes first
        }
    }
}

/// `FingerCallback`: a finger that turns to where it is to be
///
/// # Safety
/// See [`arm_bone`].
pub unsafe extern "C-unwind" fn finger_bone(bone: *mut Instance) {
    unsafe {
        let moved = &*(*bone).callback_param().cast::<Moved>();
        let dt = (*moved.hands).game.now().dt;
        let finger = &mut (*moved.hands).seen.fingers[moved.which - 8];
        rules::finger(&mut *bone.cast(), &mut finger.turn, finger.target, dt);
    }
}

// ---- an item ----

// SAFETY: as for the hands. `this` is an item that nobody has deleted.
impl HeldItem {
    /// `attachable_hud_item::load`
    pub fn make(hands: Hands, owner: Item, state: *mut super::in_hands::InHands, section: &CStr) -> Box<HeldItem> {
        let game = hands.game();
        let mut item = Box::new(HeldItem::new());
        let wide = game.now().wide;
        let (file, shells) = game.read(section, |from| {
            item.at = crate::mutants::settings::needed::<u32>(from, c"attach_place_idx") as u16;
            (from.ask_text(c"item_visual", true).unwrap_or_default().to_owned(), from.ask_text(c"shell_particles", false).map(CStr::to_owned))
        });
        let model = game.model(&file, make::ALWAYS_SEEN);
        assert!(!model.is_null(), "item visual {} has no motions, section {}", file.to_string_lossy(), section.to_string_lossy());
        item.game = Some(game);
        item.owner = owner;
        item.state = state;
        item.model = model;
        item.bones = unsafe { (hands.models().bones)(model) };
        item.has_shells = shells.is_some();
        item.name(section, shells);
        item.read_measures(hands, wide);
        item.motions = hands.motions(section);
        item
    }

    fn read_measures(&mut self, hands: Hands, wide: bool) {
        let (game, find, model) = (hands.game(), hands.models().bone, self.model);
        let section = self.section();
        self.measures = game.read(section, |from| {
            Measures::read(from, wide, |line, name| {
                let bone = unsafe { find(model, name.as_ptr()) };
                if let (Some(line), NO_BONE) = (line, bone) {
                    game.log(&[b"![", section.to_bytes(), b"] Invalid or not found ", line.to_bytes(), b" ", name.to_bytes()]);
                }
                bone
            })
        });
    }

    /// `update`: it goes with its hand. Once in a frame, unless it has to
    pub unsafe fn update(this: *mut HeldItem, hands: Hands, force: bool) {
        unsafe {
            let now = hands.game().now();
            let item = &mut *this;
            if !force && item.frame == now.frame {
                return;
            }
            if (item.measures.flags & held::flag::WIDE != 0) != now.wide {
                item.read_measures(hands, now.wide);
            }
            if usize::from(item.at) == SCOPE {
                if let Some(main) = hands.item(RIGHT) {
                    item.follow_item(hands.seen(), main);
                }
            } else {
                let bone = hands.bone_for(item.at.into(), item.measures.leads_left);
                item.follow(hands.seen(), &bone, now.frame);
            }
            let model = item.model;
            hands.go_on(model);
        }
    }

    /// `setup_firedeps`
    pub unsafe fn points_now(this: *mut HeldItem, hands: Hands, to: &mut super::held_item::Points) {
        unsafe {
            Self::update(this, hands, false);
            let place = hands.models().place;
            (*this).points(hands.seen(), to, |bone| *place((*this).model, bone));
        }
    }

    /// `set_bone_visible`. `quiet`: it need not have the bone.
    pub fn show(&self, hands: Hands, name: &CStr, on: bool, quiet: bool) {
        let m = hands.models();
        let bone = unsafe { (m.bone)(self.model, name.as_ptr()) };
        if bone == NO_BONE {
            assert!(quiet, "the model of [{}] has no bone [{}]", self.section().to_string_lossy(), name.to_string_lossy());
        } else if unsafe { (m.is_shown)(self.model, bone) } != on {
            unsafe { (m.show)(self.model, bone, on) };
        }
    }

    fn find<'a>(&self, hands: Hands, name: &CStr) -> Option<&'a Motion> {
        let wide = usize::from(self.at) == LEFT && hands.game().now().wide;
        unsafe { &*self.motions }.find_for(name, wide)
    }

    pub fn has_motion(&self, hands: Hands, name: &CStr) -> bool {
        self.find(hands, name).is_some()
    }

    /// `find_motion`: which has to be there
    pub fn motion<'a>(&self, hands: Hands, name: &CStr) -> &'a Motion {
        assert!(name.to_bytes().starts_with(b"anm_"), "[{}] is no name for a motion of the hands", name.to_string_lossy());
        let motion = self.find(hands, name).filter(|motion| !motion.variants().is_empty());
        motion.unwrap_or_else(|| panic!("model [{}] has no motion alias defined [{}]", self.section().to_string_lossy(), name.to_string_lossy()))
    }

    /// `anim_play`: a motion of the item and its hand. `speed` 1 is as the config says. How long it takes, and which one it is
    pub fn play(&self, hands: Hands, name: &CStr, mix: bool, mix_item: bool, speed: f32) -> Begun {
        let game = hands.game();
        let motion = self.motion(hands, name);
        let (variant, id, own_name) = hands.any(motion);
        let speed = speed_of(motion, speed);
        let is_scope = usize::from(self.at) == SCOPE;
        let (millis, definition) = if is_scope { (0, null()) } else { hands.play(self.at, id, mix, speed) };

        let of_item = motion.for_item(own_name);
        hands.play_item(self.model, of_item, self.section(), mix && mix_item, speed, self.root_scale(hands));
        if !is_scope {
            game.camera_goes(self.owner, own_name);
        }
        Begun { definition, millis, speed, variant }
    }

    /// Something mounted on the right item is as large as that one says.
    fn root_scale(&self, hands: Hands) -> f32 {
        let main = hands.item(RIGHT).filter(|_| usize::from(self.at) == SCOPE);
        main.map_or(1.0, |main| main.scale_of_mounted(hands.seen()))
    }

    /// `add_anim_play`: a motion on top of what the item and its hand play. Nothing if it has none of this name
    pub fn add(&self, hands: Hands, name: &CStr, mix: bool, speed: f32, whose: Whose) -> Option<Added> {
        let motion = self.find(hands, name).filter(|motion| !motion.variants().is_empty())?;
        let (_, id, own_name) = hands.any(motion);
        let speed = speed_of(motion, speed);
        let is_scope = usize::from(self.at) == SCOPE;
        let mut added = Added::default();
        if !is_scope && whose != Whose::Item {
            added.hands = unsafe { hands_play::add(hands.0, hands.who_plays(self.at), id, mix, speed) };
            added.hands_millis = hands.length(id, speed, false).0;
        }
        if whose != Whose::Hands {
            let (m, model) = (hands.models(), self.model);
            let motion = hands.ready_item(model, motion.for_item(own_name), self.section(), self.root_scale(hands));
            let mut info = MotionInfo { definition: null(), stops: false, speed: 0.0, length: 0.0 };
            unsafe {
                added.item = (0..(m.parts)(model)).map(|part| models::play_on_top(model.cast(), part, motion, mix, speed)).collect();
                (m.changed)(model);
                (m.info)(model, motion, &mut info);
            }
            added.item_millis = if info.stops { rules::millis(info.length, info.speed, speed) } else { 0 };
        }
        if !is_scope {
            hands.game().camera_goes(self.owner, own_name);
        }
        Some(added)
    }

    /// `ClearAddBlends`: these stop.
    pub fn remove(&self, hands: Hands, added: &Added) {
        let stop = |model: Model, numbers: &[u16]| {
            for (part, &number) in numbers.iter().enumerate().filter(|(_, number)| **number != 0) {
                unsafe { models::stop_on_top(model.cast(), part as u16, number) };
            }
        };
        stop(self.model, &added.item);
        for (model, numbers) in hands.seen().models.into_iter().zip(&added.hands) {
            stop(model, numbers.as_ref().map_or(&[], |numbers| &numbers[..]));
        }
    }

    /// All that plays on top, also in both hands
    pub fn remove_all(&self, hands: Hands) {
        let [right, left] = hands.seen().models;
        for model in [self.model, right, left] {
            (0..MAX_PARTS as u16).for_each(|part| unsafe { models::stop_on_top(model.cast(), part, 0) });
        }
    }
}

/// `speed` 1 is as the config says.
fn speed_of(motion: &Motion, speed: f32) -> f32 {
    if speed != 1.0 { speed } else if motion.speed != 0.0 { motion.speed } else { 1.0 }
}

/// Who plays something on top: `mode` of `anim_play_returns`
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Whose {
    All,
    Item,
    Hands,
}

impl Whose {
    pub fn from(mode: u16) -> Whose {
        match mode {
            2 => Whose::Item,
            3 => Whose::Hands,
            _ => Whose::All,
        }
    }
}

/// `anim_play_returns`: what has been played on top, and how long it takes
#[derive(Default)]
pub struct Added {
    pub hands_millis: u32,
    pub item_millis: u32,
    /// Of the right hand and the left one
    pub hands: [Option<OnTop>; 2],
    /// For each part of its model
    pub item: Vec<u16>,
}

/// What an item plays now
pub struct Begun {
    /// `CMotionDef*`, null for a scope
    pub definition: *const c_void,
    pub millis: u32,
    pub speed: f32,
    pub variant: u8,
}

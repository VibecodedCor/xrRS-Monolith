//! What a stalker plays: `CStalkerAnimationManager` with its pairs and the animations that a model has. Which one it is
//! to be is up to [`rules::stanim`](crate::rules::stanim), what is here keeps what he plays and what the choices
//! remember, and answers most of what the rules ask.
//!
//! It plays them on his model and turns his head, shoulders and spine there to what he looks at.
//!
//! Nothing is borrowed while the game is asked.
//!
//! The bones of all models are worked out on a thread of their own while the NPCs think on another one. An animation that
//! ends there is only noted, and what follows from it waits for his next update. A weapon in his hands asks from there
//! too, so what it wants to know is noted as well.

use super::fighter::Fighter;
use super::hands::Hands;
use super::looks::Looks;
use super::moves::Moves;
use super::parts::Parts;
use super::world::*;
use crate::follow::leader::xr_rs_leader_stop;
use crate::interface::talk_page::talks_with;
use crate::math::random::Shared;
use crate::graphics::hands as models;
use crate::math::Matrix;
use crate::rules::sight::{Rotation, Turn};
use crate::rules::stanim::{self, Ask, Event, How, Mind, Part, Playing};
use crate::rules::{stalker_bones, Game};
use crate::scripts::engine::engine;
use crate::scripts::errors::Kind;
use crate::stop::if_thrown;
use core::cell::{Cell, RefCell};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use crate::weather_config::Section;
use std::collections::{HashMap, VecDeque};
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, PoisonError};

/// `MotionID`
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Motion(pub(super) u32);
impl Motion {
    /// By the number of `MotionID`
    pub(crate) fn of(number: u32) -> Motion {
        Motion(number)
    }
}

impl Motion {
    const NONE: Motion = Motion(0xffff);

    pub(crate) fn is_there(self) -> bool {
        self != Motion::NONE
    }
}

/// `CBlend`, an animation that plays. 0 is none.
type Blend = u64;

/// The game and the stalker, for one call. What is asked is an [`Ask`]; floats are answered as their bits.
#[repr(C)]
pub struct CHost {
    ctx: *const c_void,
    ask: unsafe extern "C-unwind" fn(ctx: *const c_void, what: u32, a: u64, b: u64) -> u64,
    /// `Device.dwTimeGlobal`
    now: u32,
    /// Something was thrown, and nothing more is to be asked. Only a rig does that.
    thrown: Cell<i32>,

    // ---- the rest of him, which nothing but his own updates may ask ----
    moves: *const Moves,
    looks: *const Looks,
    hands: *const Hands,
    fighter: *const Fighter,
    head: *const Turn,
    body: *mut Turn,
    /// `::Random`
    random: *const Shared,
}

/// How an animation is to move him, for [`Ask::StartMover`].
#[repr(C)]
struct Mover {
    blend: Blend,
    /// From there, or from where he is.
    place: *const Matrix,
    is_local: bool,
}

impl CHost {
    /// # Safety
    /// He is there as long as this.
    unsafe fn of(him: &Parts) -> CHost {
        CHost {
            ctx: (him as *const Parts).cast(),
            ask: answer,
            now: now(),
            thrown: Cell::new(0),
            moves: him.moves,
            looks: him.looks,
            hands: him.hands,
            fighter: him.fighter,
            head: him.head,
            body: him.body,
            random: dice(),
        }
    }

    fn ask(&self, what: Ask, a: u64, b: u64) -> u64 {
        // SAFETY: the host is of `CHost::of`, or of a rig.
        let answer = unsafe { (self.ask)(self.ctx, what as u32, a, b) };
        if_thrown(self.thrown.get() != 0);
        answer
    }

    /// How he stands, looks and is armed. None: only the game knows.
    fn himself(&self, what: Ask, a: u32) -> Option<u32> {
        // SAFETY: all of him is there as long as the host. C++ packs the turns to single bytes.
        let (now, head, body) = unsafe { ((*self.moves).now(), self.head.read_unaligned(), self.body.read_unaligned()) };
        Some(match what {
            Ask::GetBody => now.body.get(),
            Ask::GetMental => now.mental.get(),
            Ask::GetMove => now.movement.get(),
            Ask::SpeedTowards => return unsafe { &*self.moves }.speed_towards(a).map(f32::to_bits),
            Ask::HeadYaw => head.current.yaw.to_bits(),
            Ask::WantedHeadYaw => head.target.yaw.to_bits(),
            Ask::BodyYaw => body.current.yaw.to_bits(),
            Ask::WantedBodyYaw => body.target.yaw.to_bits(),
            Ask::TurnBody => {
                let target = Rotation { yaw: f32::from_bits(a), ..body.target };
                unsafe { self.body.write_unaligned(Turn { target, ..body }) };
                0
            }
            Ask::IsTurningInPlace => unsafe { &*self.looks }.is_turning_in_place().into(),
            Ask::Doing => unsafe { &*self.hands }.doing(),
            Ask::WeightCount => unsafe { &*self.fighter }.wound_weight_count(),
            Ask::Weight => unsafe { &*self.fighter }.wound_weight(a).to_bits(),
            Ask::Random => unsafe { &*self.random }.rand_i_range(0, a as i32) as u32,
            Ask::RandomShare => unsafe { &*self.random }.rand_f().to_bits(),
            _ => return None,
        })
    }

    fn about(&self, what: Ask, motion: Motion) -> u32 {
        self.ask(what, motion.0.into(), 0) as u32
    }

    fn here(&self) -> Matrix {
        let mut here = Matrix::IDENTITY;
        self.ask(Ask::Here, &raw mut here as u64, 0);
        here
    }

    fn find(&self, name: &str, on_top: bool) -> Motion {
        let name = CString::new(name).unwrap_or_default();
        Motion(self.ask(Ask::Find, name.as_ptr() as u64, on_top.into()) as u32)
    }
}

// ---- what a model has ----

/// Of what he can say, for [`Ask::HasDangerSound`]: only when he moves in danger
const MOVES_IN_DANGER: u32 = 1 << 11 | 1 << 28 | 1 << 30 | 1 << 31;

const BODIES: [&str; 3] = ["cr_", "norm_", "dmg_norm_"];
/// How many ways there are to hold something, by `animation_slot`.
const SLOTS: u32 = 11;
const HAND_ACTIONS: [&str; 16] = [
    "draw_", "attack_", "drop_", "holster_", "reload_", "pick_", "aim_", "walk_", "run_", "idle_", "prepare_", "strap_",
    "unstrap_", "look_beack_ls_", "look_beack_rs_", "escape_",
];
const MOVES: [&str; 3] = ["walk_", "run_", "escape_"];
const DIRECTIONS: [&str; 5] = ["fwd_", "back_", "ls_", "rs_", "0"];
const IN_PLACE: [&str; 10] = [
    "idle_0", "idle_1", "turn_right_0", "turn_left_0", "turn_right_1", "turn_left_1", "jump_begin", "jump_idle", "jump_end",
    "jump_end_1",
];
/// Four, then the six wounds for each of three weapons, then the last.
const WHOLE: [&str; 4] = ["damage_", "escape_", "dead_stop_", "hello_"];
const WOUNDS: [&str; 6] = ["head", "torso", "hend_left", "hend_right", "legs_left", "legs_right"];
const HEAD: [&str; 2] = ["head_idle_0", "head_talk_0"];

/// `CStalkerAnimationData`: all lists of animations, by [`stanim::List::code`].
#[derive(Default, Debug)]
struct Repertoire(HashMap<u32, Vec<Motion>>);

impl Repertoire {
    /// All that are called `base` and a number. Up to 10 some may be missing.
    fn numbered(host: &CHost, base: &str) -> Vec<Motion> {
        let mut found = Vec::new();
        for i in 0.. {
            let name = format!("{base}{i}");
            match [false, true].into_iter().map(|on_top| host.find(&name, on_top)).find(|motion| motion.is_there()) {
                Some(motion) => found.push(motion),
                None if i < 10 => {}
                None => break,
            }
        }
        found
    }

    fn load(host: &CHost) -> Repertoire {
        use stanim::List;
        let mut lists = HashMap::new();
        let named = |base: &str, names: &[&str]| names.iter().map(|name| host.find(&format!("{base}{name}"), false)).collect();
        for (body, state) in (0..).zip(BODIES) {
            for slot in 0..SLOTS {
                for (action, name) in (0..).zip(HAND_ACTIONS) {
                    let base = format!("{state}torso_{slot}_{name}");
                    lists.insert(List::Torso(body, slot, action).code(), Self::numbered(host, &base));
                }
            }
            for (how, name) in (0..).zip(MOVES) {
                for (direction, to) in (0..).zip(DIRECTIONS) {
                    let base = format!("{state}{name}{to}");
                    lists.insert(List::Move(body, how, direction).code(), Self::numbered(host, &base));
                }
            }
            lists.insert(List::InPlace(body).code(), named(state, &IN_PLACE));
            let wounds = (1..=3).flat_map(|slot| WOUNDS.map(|wound| format!("{slot}_critical_hit_{wound}_")));
            let whole = WHOLE.map(String::from).into_iter().chain(wounds).chain(["panic_stand_".into()]);
            for (what, name) in (0..).zip(whole) {
                lists.insert(List::Whole(body, what).code(), Self::numbered(host, &format!("{state}{name}")));
            }
        }
        lists.insert(List::Head.code(), named("", &HEAD));
        Repertoire(lists)
    }

    /// The one of the model of this stalker, shared by all models with the same animations.
    fn of_model(host: &CHost) -> Arc<Repertoire> {
        let files: Vec<u64> = (0..host.ask(Ask::FileCount, 0, 0)).map(|i| host.ask(Ask::File, i, 0)).collect();
        let shared = || SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, known)) = shared().iter().find(|(of, _)| *of == files) {
            return known.clone();
        }
        let new = Arc::new(Self::load(host));
        shared().push((files, new.clone()));
        new
    }

    fn list(&self, code: u32) -> &[Motion] {
        self.0.get(&code).map_or(&[], Vec::as_slice)
    }

    fn motion(&self, code: u32, index: u32) -> Motion {
        self.list(code).get(index as usize).copied().unwrap_or(Motion::NONE)
    }
}

/// `CStalkerAnimationDataStorage`: the files that the animations of a model come from, and what it has.
static SHARED: Mutex<Vec<(Vec<u64>, Arc<Repertoire>)>> = Mutex::new(Vec::new());

// ---- what he plays ----

/// What a part of him plays, as C++ sees it. `XrRsStalkerPart`
#[repr(C)]
struct Seen {
    motion: Cell<Motion>,
    /// It plays already.
    is_current: Cell<bool>,
    /// What is watched, for its end and to go on from there.
    blend: Cell<Blend>,
}

impl Seen {
    pub(super) fn new() -> Seen {
        Seen { motion: Cell::new(Motion::NONE), is_current: Cell::new(true), blend: Cell::new(0) }
    }
}

/// The rest of `CStalkerAnimationPair`
#[derive(Default)]
struct Chosen {
    /// Which list one was chosen from, and which one.
    list: Cell<Option<u32>>,
    motion: Cell<Option<Motion>>,
    /// Where he is when an animation begins that moves him, if not where he is anyway.
    place: Cell<Option<Matrix>>,
}

/// `CStalkerAnimationScript`
#[derive(Clone, Copy)]
struct Script {
    motion: Motion,
    uses_hands: bool,
    moves: bool,
    is_local: bool,
    place: Option<Matrix>,
}

/// What C++ sees. `XrRsStalkerAnimationsView`
#[repr(C)]
pub struct View {
    parts: [Seen; 5],
    mind: Cell<Mind>,
    /// Is somebody still to be told about an end: of a script, of the whole body?
    has_ended: [Cell<bool>; 2],
    is_script_new: Cell<bool>,
}

/// `CStalkerAnimationManager`
pub struct Animations {
    view: View,
    chosen: [Chosen; 5],
    /// Only changed by [`change_scripts`](Animations::change_scripts).
    scripts: RefCell<VecDeque<Script>>,
    /// Does the first of them use his hands? Any thread may ask.
    uses_hands: AtomicBool,
    /// The parts whose end nobody has dealt with yet, one bit for each. Any thread may add one.
    over: AtomicU32,
    /// The thread that updates him now, or 0
    updating: AtomicUsize,
    repertoire: RefCell<Arc<Repertoire>>,
    /// The parts of the body that scripts and animations for the whole body move, one bit for each.
    parts_of_whole: Cell<u32>,
    /// Whether a smart cover chooses for the whole body
    pub(super) led: Cell<Led>,
    /// Does he wait for the end of what his arms do, to go on with what he has in his hands?
    hands_wait: Cell<bool>,
    /// Does he show a wound until the animation for it is over?
    pub(super) shows_wound: Cell<bool>,
    /// Bones are turned while an animation of the whole body goes on.
    pub(super) partly: Cell<Partly>,
}

/// `AnimationSelector` of a smart cover: what he does there
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Led {
    Not,
    /// The animation with which he goes in, and nothing else
    Entering,
    Inside,
}

impl Parts {
    /// He stands at a gun: he plays these motions unless he does it already. An empty name changes nothing.
    pub(crate) unsafe fn stands_with(&self, body: &CStr, legs: &CStr) {
        if self.object.is_led() {
            self.end_leading();
        }
        let moves = models::moves(models::bones(self.object.visual().cast()));
        for (name, part) in [(body, Part::Torso), (legs, Part::Legs)] {
            if name.is_empty() {
                continue;
            }
            let motion = models::needed_motion(moves, name.as_ptr());
            if motion as u16 == self.animations.seen(part as u32).motion.get().0 as u16 {
                continue;
            }
            models::play_known(moves, motion);
            self.animations.set(part as u32, Motion(motion));
            self.walks_as(u32::MAX, core::ptr::null_mut());
        }
    }
}

/// Whether bones turn to what he looks at bit by bit
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Partly {
    /// At once
    No,
    In,
    /// From there back to what the animation says
    Out,
}

/// A number that no other running thread has, and never 0
fn this_thread() -> usize {
    thread_local!(static HERE: u8 = const { 0 });
    HERE.with(|here| here as *const u8 as usize)
}

/// `CStalkerAnimationPair::all_bone_parts`
const ALL_PARTS: u32 = 0xf;

const PARTS: [Part; 5] = [Part::Whole, Part::Head, Part::Torso, Part::Legs, Part::Script];

impl Animations {
    pub(super) fn new() -> Animations {
        let mind = Mind {
            direction_start: 0,
            current_direction: 0,
            target_direction: 0,
            speed_direction: 0,
            change_direction_time: 0,
            looking_back: 0,
            crouch_config: 0,
            crouch: 0,
            stands_still: 0,
            previous_speed: 0.0,
            target_speed: 0.0,
            last_speed: 0.0,
            special_danger_move: 0,
            how: How::Nothing,
            list: 0,
            index: 0,
        };
        let view = View {
            parts: [const { () }; 5].map(|_| Seen::new()),
            mind: Cell::new(mind),
            has_ended: Default::default(),
            is_script_new: Cell::new(false),
        };
        Animations {
            view,
            chosen: Default::default(),
            scripts: RefCell::default(),
            uses_hands: AtomicBool::new(false),
            over: AtomicU32::new(0),
            updating: AtomicUsize::new(0),
            repertoire: RefCell::default(),
            parts_of_whole: Cell::new(ALL_PARTS),
            led: Cell::new(Led::Not),
            hands_wait: Cell::new(false),
            shows_wound: Cell::new(false),
            partly: Cell::new(Partly::No),
        }
    }

    /// Which motion a part of him plays now, whoever has begun it
    pub(crate) fn plays(&self, part: Part) -> u32 {
        self.seen(part as u32).motion.get().0
    }
    pub(crate) fn plays_now(&self, part: Part, motion: Motion) {
        self.set(part as u32, motion);
    }
    fn seen(&self, part: u32) -> &Seen {
        &self.view.parts[part as usize]
    }

    fn chosen(&self, part: Part) -> &Chosen {
        &self.chosen[part as usize]
    }

    fn change_scripts(&self, change: impl FnOnce(&mut VecDeque<Script>)) {
        let mut scripts = self.scripts.borrow_mut();
        change(&mut scripts);
        self.uses_hands.store(scripts.front().is_some_and(|front| front.uses_hands), Release);
    }

    /// `add_script_animation`. `place`: where he plays it, if it is not where he stands
    pub(crate) fn add_script(&self, motion: Motion, uses_hands: bool, moves: bool, is_local: bool, place: Option<Matrix>) {
        self.change_scripts(|scripts| scripts.push_back(Script { motion, uses_hands, moves, is_local, place }));
    }

    /// `clear_script_animations`
    pub(crate) fn drop_scripts(&self) {
        self.change_scripts(VecDeque::clear);
        self.reset(Part::Script as u32);
    }

    /// `script_animation_count`
    /// Does the script that plays now use his hands? Any thread may ask.
    pub(crate) fn does_script_use_hands(&self) -> bool {
        self.uses_hands.load(Acquire)
    }

    /// What the whole body plays has to be played again.
    pub(super) fn repeat_whole(&self) {
        self.seen(Part::Whole as u32).is_current.set(false);
    }

    pub(crate) fn script_count(&self) -> u32 {
        self.scripts.borrow().len() as u32
    }

    /// `special_danger_move`
    pub(crate) fn set_special(&self, is_special: bool) {
        self.change_mind(|mind| mind.special_danger_move = is_special.into());
    }

    pub(crate) fn is_special(&self) -> bool {
        self.view.mind.get().special_danger_move != 0
    }

    fn change_mind(&self, change: impl FnOnce(&mut Mind)) {
        let mut mind = self.view.mind.get();
        change(&mut mind);
        self.view.mind.set(mind);
    }

    /// `reinit`. What it leaves as it is stays.
    pub(super) fn begin(&self) {
        self.change_mind(|mind| {
            *mind = Mind {
                speed_direction: mind.speed_direction,
                crouch_config: mind.crouch_config,
                crouch: mind.crouch,
                ..Animations::new().view.mind.get()
            }
        });
        self.change_scripts(VecDeque::clear);
        self.reset_all();
        self.view.has_ended[0].set(false);
    }

    fn reset_all(&self) {
        for part in PARTS {
            self.reset(part as u32);
        }
    }

    pub(super) fn reset(&self, part: u32) {
        let seen = self.seen(part);
        seen.motion.set(Motion::NONE);
        seen.blend.set(0);
        seen.is_current.set(true);
        let chosen = &self.chosen[part as usize];
        chosen.list.set(None);
        chosen.motion.set(None);
    }

    /// Is it what this part did already?
    fn set(&self, part: u32, motion: Motion) -> bool {
        let seen = self.seen(part);
        let is_same = seen.motion.replace(motion) == motion;
        seen.is_current.set(seen.is_current.get() && is_same);
        is_same
    }

    /// `CStalkerAnimationPair::on_animation_end`
    fn end(&self, part: u32, host: &CHost) {
        let seen = self.seen(part);
        seen.is_current.set(false);
        seen.blend.set(0);
        host.ask(Ask::TellPart, part.into(), 0);
    }

    /// The model is another one now.
    fn take_model(&self, host: &CHost) {
        let new = Repertoire::of_model(host);
        if !Arc::ptr_eq(&self.repertoire.replace(new.clone()), &new) {
            self.chosen.iter().for_each(|chosen| chosen.list.set(None));
        }
    }

    /// Scripts leave him the part of the body that his head is.
    fn free_head(&self, host: &CHost) {
        let idle = self.repertoire.borrow().motion(stanim::List::Head.code(), 0);
        self.parts_of_whole.set(ALL_PARTS ^ 1 << (host.about(Ask::PartOf, idle) & 31));
    }

    fn front(&self) -> Option<Script> {
        self.scripts.borrow().front().copied()
    }

    /// Chooses for a part of him. Does it move him? If nobody says, the answer is `moves`.
    fn choose(&self, part: Part, moves: bool, host: &CHost) -> (Motion, bool) {
        let mut mind = self.view.mind.get();
        mind.choose(part, Game(&|what, a, b| self.answer(what, a, b, host)));
        self.view.mind.set(mind);
        let motion = match mind.how {
            How::Selector => {
                let selected = host.ask(Ask::Select, moves.into(), 0);
                return (Motion(selected as u32), selected >> 32 != 0);
            }
            How::This => self.repertoire.borrow().motion(mind.list, mind.index),
            How::Any => self.select(part, mind.list, false, host),
            How::AnyByWeight => self.select(Part::Whole, mind.list, true, host),
            How::Same => self.seen(Part::Whole as u32).motion.get(),
            How::Nothing => Motion::NONE,
        };
        (motion, false)
    }

    /// `CStalkerAnimationPair::select`: one of a list, the same one as long as it is that list.
    fn select(&self, part: Part, list: u32, has_weights: bool, host: &CHost) -> Motion {
        let chosen = self.chosen(part);
        let index = stanim::any(list, Game(&|what, a, b| match what {
            Ask::IsSameList => (chosen.list.get() == Some(list)).into(),
            Ask::HasWeights => has_weights.into(),
            _ => self.answer(what, a, b, host),
        }));
        let Some(index) = index else { return self.seen(part as u32).motion.get() };
        let motion = self.repertoire.borrow().motion(list, index);
        chosen.list.set(Some(list));
        chosen.motion.set(Some(motion));
        motion
    }

    /// `CStalkerAnimationPair::play`
    fn play(&self, part: Part, how: Playing, is_local: bool, host: &CHost) {
        let (seen, chosen) = (self.seen(part as u32), self.chosen(part));
        let whole = matches!(part, Part::Whole | Part::Script);
        let motion = seen.motion.get();
        let begun = Cell::new(0);
        let about_blend = |what, b: u32| host.ask(what, seen.blend.get(), b.into()) as u32;
        stanim::play(how, Game(&|what, a, b| {
            match what {
                Ask::IsUpToDate => return seen.is_current.get().into(),
                Ask::IsChosen => return (motion == chosen.motion.get().unwrap_or(Motion::NONE)).into(),
                Ask::ForgetChoice => {
                    chosen.motion.set(None);
                    chosen.list.set(None);
                }
                Ask::IsForWhole => return whole.into(),
                Ask::HasSteps => return (whole || part == Part::Legs).into(),
                Ask::StartMover => {
                    let place = chosen.place.get();
                    let mover = Mover { blend: begun.get(), place: place.as_ref().map_or(null(), |place| place), is_local };
                    host.ask(what, &raw const mover as u64, 0);
                }
                Ask::HasBlend => return (seen.blend.get() != 0).into(),
                Ask::BlendTime | Ask::BlendLength => return about_blend(what, 0),
                Ask::SetBlendTime => return about_blend(what, a),
                Ask::Play => seen.blend.set(host.ask(what, part as u64, motion.0.into())),
                Ask::WatchNothing => seen.blend.set(0),
                Ask::PlayWatched => {
                    begun.set(host.ask(what, part as u64 | u64::from(a) << 8, motion.0.into()));
                    seen.blend.set(begun.get());
                    return (begun.get() != 0).into();
                }
                Ask::PlayPart => return host.ask(what, a.into(), motion.0.into()) as u32,
                Ask::IsMover => return host.about(Ask::Moves, motion),
                Ask::SetUpToDate => seen.is_current.set(true),
                Ask::TellSteps => return host.ask(what, motion.0.into(), seen.blend.get()) as u32,
                _ => return self.answer(what, a, b, host),
            }
            0
        }));
    }

    fn play_part(&self, part: Part, goes_on: bool, host: &CHost) {
        self.play(part, Playing { moves: 0, goes_on: goes_on.into(), parts: ALL_PARTS }, false, host);
    }

    /// What the rules ask. What only C++ knows is left to it.
    fn answer(&self, what: Ask, a: u32, b: u32, host: &CHost) -> u32 {
        let (view, script) = (&self.view, Part::Script);
        match what {
            Ask::Size => return self.repertoire.borrow().list(a).len() as u32,
            Ask::IsThere => return self.repertoire.borrow().motion(a, b).is_there().into(),
            Ask::Now => return host.now,
            Ask::IsWholePlaying => return self.seen(Part::Whole as u32).motion.get().is_there().into(),
            Ask::HasAnimation => return self.seen(a).motion.get().is_there().into(),
            Ask::HasPartBlend => return (self.seen(a).blend.get() != 0).into(),
            Ask::IsInStep => return host.about(what, self.seen(a).motion.get()),
            Ask::Reset => self.reset(a),
            Ask::EndPart => self.end(a, host),
            Ask::HasEnded => return view.has_ended[a as usize].get().into(),
            Ask::SetEnded => view.has_ended[a as usize].set(b != 0),
            Ask::PreviousSpeed => return view.mind.get().previous_speed.to_bits(),
            Ask::SetPreviousSpeed => self.change_mind(|mind| mind.previous_speed = f32::from_bits(a)),
            Ask::TargetSpeed => return view.mind.get().target_speed.to_bits(),
            Ask::IsLookingBack => return view.mind.get().looking_back,
            Ask::StopLookingBack => self.change_mind(|mind| mind.looking_back = 0),
            Ask::SetTurnTime => self.change_mind(|mind| mind.change_direction_time = a),

            Ask::HasScript => return (!self.scripts.borrow().is_empty()).into(),
            Ask::IsScriptNew => return view.is_script_new.get().into(),
            Ask::SetScriptNew => view.is_script_new.set(a != 0),
            Ask::DoesScriptMove => return self.front().is_some_and(|front| front.moves).into(),
            Ask::IsScriptMover => return self.front().map_or(0, |front| host.about(Ask::Moves, front.motion)),
            Ask::HasScriptPlace => return self.front().is_some_and(|front| front.place.is_some()).into(),
            Ask::IsScriptPlaying => return self.front().is_some_and(|front| front.motion == self.seen(script as u32).motion.get()).into(),
            Ask::ScriptFromHere => self.chosen(script).place.set(Some(host.here())),
            Ask::ScriptFromPlace => {
                let place = self.front().and_then(|front| front.place);
                self.chosen(script).place.set(Some(place.unwrap_or_else(|| host.here())));
            }
            Ask::TakeScript => {
                if let Some(front) = self.front() {
                    self.set(script as u32, front.motion);
                }
            }
            Ask::PlayScript => {
                if let Some(front) = self.front() {
                    let how = Playing { moves: front.moves.into(), goes_on: 0, parts: self.parts_of_whole.get() };
                    self.play(script, how, front.is_local, host);
                }
            }
            Ask::DropScript => {
                self.change_scripts(|scripts| {
                    scripts.pop_front();
                });
                self.reset(script as u32);
            }

            Ask::PlayHead | Ask::PlayTorso => {
                let part = if what == Ask::PlayHead { Part::Head } else { Part::Torso };
                self.set(part as u32, self.choose(part, false, host).0);
                self.play_part(part, true, host);
            }
            Ask::ChooseLegs => return self.set(Part::Legs as u32, self.choose(Part::Legs, false, host).0).into(),
            Ask::PlayLegs => self.play_part(Part::Legs, a != 0, host),
            Ask::LegsShare => return host.ask(what, self.seen(Part::Legs as u32).blend.get(), 0) as u32,
            Ask::KeepInStep => {
                let blend = |part| self.seen(part as u32).blend.get();
                host.ask(what, blend(Part::Torso), blend(Part::Legs));
            }
            _ => return host.himself(what, a).unwrap_or_else(|| host.ask(what, a.into(), b.into()) as u32),
        }
        0
    }

    fn on(&self, event: Event, host: &CHost) {
        let whole = Cell::new((Motion::NONE, false));
        stanim::on(event, Game(&|what, a, b| match what {
            Ask::ChooseWhole => {
                whole.set(self.choose(Part::Whole, false, host));
                whole.get().0.is_there().into()
            }
            Ask::PlayWhole => {
                let (motion, moves) = whole.get();
                self.set(Part::Whole as u32, motion);
                let how = Playing { moves: moves.into(), goes_on: 0, parts: self.parts_of_whole.get() };
                self.play(Part::Whole, how, true, host);
                0
            }
            _ => self.answer(what, a, b, host),
        }));
    }

    /// `update`: first come the ends that other threads have noted since the last one.
    fn update(&self, host: &CHost) {
        /// Also puts it back when the game has thrown something.
        struct Updating<'a>(&'a AtomicUsize, usize);
        impl Drop for Updating<'_> {
            fn drop(&mut self) {
                self.0.store(self.1, Release);
            }
        }
        let _updating = Updating(&self.updating, self.updating.swap(this_thread(), AcqRel));
        for part in PARTS {
            let bit = 1 << part as u32;
            if self.over.fetch_and(!bit, AcqRel) & bit != 0 {
                self.is_over(part, host);
            }
        }
        self.on(Event::Frame, host);
    }

    /// What was watched for this part is over. It counts at once if his own update has moved the animations on, and with
    /// the next update otherwise.
    fn ends(&self, part: Part, host: &CHost) {
        if self.updating.load(Acquire) == this_thread() {
            self.is_over(part, host);
        } else {
            self.over.fetch_or(1 << part as u32, AcqRel);
        }
    }

    /// What follows from the end of a part
    fn is_over(&self, part: Part, host: &CHost) {
        match part {
            Part::Torso => self.on(Event::TorsoOver, host),
            Part::Script => self.on(Event::ScriptOver, host),
            Part::Head | Part::Legs => self.end(part as u32, host),
            Part::Whole => {
                self.end(part as u32, host);
                if host.ask(Ask::HasListener, 0, 0) != 0 {
                    self.view.has_ended[1].set(true);
                }
            }
        }
    }
}

#[cfg(not(windows))]
#[path = "rig_animations.rs"]
mod rig;

// ---- the game ----

/// What was watched for a part of him is over, told by any thread.
unsafe extern "C-unwind" fn over<const PART: usize>(blend: *mut models::Blend) {
    let him = &*(*blend).callback_param.cast::<Parts>();
    him.animations.ends(PARTS[PART], &CHost::of(him));
}

const OVER: [models::PlayCallback; 5] = [over::<0>, over::<1>, over::<2>, over::<3>, over::<4>];

/// The game's answers for [`CHost`]
unsafe extern "C-unwind" fn answer(him: *const c_void, what: u32, a: u64, b: u64) -> u64 {
    let him = &*him.cast::<Parts>();
    him.answer(core::mem::transmute::<u32, Ask>(what), a, b)
}

impl Parts {
    /// What has to be asked or done outside of what he plays. A motion is its number, and a blend its address.
    unsafe fn answer(&self, what: Ask, a: u64, b: u64) -> u64 {
        let all = self.animations;
        let blend = a as *mut models::Blend;
        let bit = |bits: u32, i: u32| (bits >> i & 1).into();
        match what {
            // ---- how he stands and moves ----
            Ask::Speed => return self.moving_speed().to_bits().into(),
            Ask::LookYaw => {
                return self.way().map_or(0.0f32, |(heading, _)| heading).to_bits().into();
            }
            Ask::MoveAt => self.speed().set(f32::from_bits(a as u32)),

            // ---- what he holds ----
            Ask::TakeHeld => return self.held().kind.into(),
            Ask::IsStrapped => return self.is_active_strapped(true).into(),
            Ask::Slot | Ask::WeaponSlot => return self.held().slot.into(),
            Ask::HandState => return self.held().state.into(),
            Ask::ReloadStage => return self.held().reload.into(),

            // ---- what there is to choose from ----
            Ask::IdleMode => return crate::game_settings::g_npc_relaxed_idle_mode.get() as u32 as u64,
            Ask::MyId => return self.object.id().into(),

            // ---- does he talk ----
            Ask::IsTalkMenuShown => return bit(talks_with(self.object), 0),
            Ask::IsTalkMenuHis => return bit(talks_with(self.object), 1),
            Ask::IsTalkMenuSpeaking => return bit(talks_with(self.object), 2),
            Ask::HasSound => return self.is_saying().into(),
            Ask::HasDangerSound => return (*self.talker).is_type_active(MOVES_IN_DANGER).into(),

            // ---- the whole body ----
            Ask::HasSelector | Ask::HasListener => return (all.led.get() != Led::Not).into(),
            Ask::Select => {
                let mut moves = a != 0;
                let motion = self.motion_in_cover(all.led.get(), &mut moves);
                return u64::from(motion) | u64::from(moves) << 32;
            }
            Ask::IsCriticallyWounded => return self.is_badly_wounded().into(),
            Ask::WoundType => return self.wound().into(),

            // ---- playing ----
            Ask::HasMover => return self.leader().is_some().into(),
            Ask::StopMover => xr_rs_leader_stop(self.leader().expect("something moves him")),
            Ask::DropMover => self.end_leading(),
            Ask::StartMover => {
                let mover = &*(a as *const Mover);
                self.begin_leading(mover.blend as *mut _, mover.place, mover.is_local)
            }
            Ask::BlendTime => return (*blend).time_current.to_bits().into(),
            Ask::BlendLength => return (*blend).time_total.to_bits().into(),
            Ask::SetBlendTime => (*blend).time_current = f32::from_bits(b as u32),
            Ask::Play => {
                if !Motion(b as u32).is_there() {
                    return 0;
                }
                let model = self.motions();
                return self.play(model, models::part_of(model, b as u32), b as u32, Some(a as usize));
            }
            Ask::PlayWatched => return self.play(self.motions(), (a >> 8) as u16, b as u32, Some(a as usize & 0xff)),
            Ask::PlayPart => {
                self.play(self.motions(), a as u16, b as u32, None);
            }
            Ask::TellSteps => self.walks_as(a as u32, b as *mut _),
            Ask::PartOf => return models::part_of(self.motions(), a as u32).into(),
            Ask::Moves => return models::leads(self.motions(), a as u32).into(),
            Ask::IsInStep => return models::keeps_step(self.motions(), a as u32).into(),

            // ---- every frame ----
            Ask::IsAlive => return self.does_live().into(),
            Ask::HasScriptListener => return self.is_animation_awaited().into(),
            Ask::HasPartListener => return all.is_awaited(a as u32).into(),
            Ask::MoveTracks => models::go_on(self.motions()),
            Ask::Tell if a == 0 => self.tell_of_animation(),
            Ask::Tell => self.cover_motion_ends(all.led.get()),
            Ask::TellPart => {
                if all.is_awaited(a as u32) {
                    if a as u32 == Part::Torso as u32 {
                        self.hands_animation_ends();
                    } else {
                        self.show_wound(false);
                    }
                }
            }
            Ask::IsInVehicle => return self.is_in_vehicle().into(),
            Ask::ResetBones => {
                if all.partly.get() != Partly::No {
                    self.tie(Partly::No);
                }
            }
            Ask::LegsShare => return (*blend).amount.to_bits().into(),
            Ask::KeepInStep => (*blend).time_current = (*(b as *const models::Blend)).time_current,
            Ask::Here => *(a as *mut Matrix) = self.object.place(),

            // ---- his model ----
            Ask::FileCount => return (0..).take_while(|&i| !models::motion_file(self.motions(), i).is_null()).count() as u64,
            Ask::File => return models::motion_file(self.motions(), a as u32) as u64,
            Ask::Find => {
                let find = if b != 0 { models::effect } else { models::motion };
                return find(self.motions(), a as *const _).into();
            }
            _ => {}
        }
        0
    }

    /// `watched`: the part of him that waits for the end
    unsafe fn play(&self, model: models::Moves, part: u16, motion: u32, watched: Option<usize>) -> u64 {
        let whom = watched.map_or(null(), |_| self as *const Parts);
        models::play_in(model, part, motion, true, watched.map(|part| OVER[part]), whom.cast_mut().cast()) as u64
    }

    /// `CStalkerAnimationManager::find`: a script wants this one. Says so if there is none.
    pub(crate) unsafe fn motion(&self, name: *const c_char) -> Option<Motion> {
        let motion = Motion(models::motion(self.motions(), name));
        if !motion.is_there() {
            let shown = |name: Option<&CStr>| name.unwrap_or_default().to_string_lossy().into_owned();
            let text = format!("There is no animation {} (object {})!", shown((!name.is_null()).then(|| CStr::from_ptr(name))), shown(self.object.name().c_str()));
            engine().script_log(Kind::Error, text.as_bytes());
        }
        motion.is_there().then_some(motion)
    }

    // ---- his bones ----

    /// The bones that turn to what he looks at, as [`Looks::turned`] has them. `call`: with what
    unsafe fn each_bone(&self, mut tie: impl FnMut(models::Bones, u16, usize)) {
        const LINES: [&CStr; 3] = [c"bone_spin", c"bone_shoulder", c"bone_head"];
        let section = self.object.section();
        let (bones, config) = (self.bones(), crate::whole::config());
        let own = Section::new(&config, section.c_str().unwrap_or_default());
        for which in [2, 1, 0] {
            let name = own.ask_text(LINES[which], true).unwrap_or_default();
            tie(bones, models::find(bones, name.as_ptr()), which);
        }
    }

    /// `assign_bone_callbacks`, and `assign_bone_blend_callbacks`
    pub(crate) unsafe fn tie(&self, how: Partly) {
        const AT_ONCE: [models::Callback; 3] = [turn::<0>, turn::<1>, turn::<2>];
        const BIT_BY_BIT: [models::Callback; 3] = [turn_partly::<0>, turn_partly::<1>, turn_partly::<2>];
        self.animations.partly.set(how);
        let calls = if how == Partly::No { AT_ONCE } else { BIT_BY_BIT };
        let whom = (self as *const Parts).cast_mut().cast();
        self.each_bone(|bones, bone, which| models::tie(bones, bone, models::CUSTOM, calls[which], whom, false));
    }

    /// `remove_bone_callbacks`
    pub(crate) unsafe fn untie(&self) {
        // Another thread may be about to call for one of them, and still finds him.
        let gone = models::Tie { kind: models::CUSTOM, call: None, whom: (self as *const Parts).cast_mut().cast(), overwrites: false };
        self.each_bone(|bones, bone, _| models::tie_as(bones, bone, &gone));
    }

    /// `callback_rotation`. The bones are often worked out on another thread, and then this only reads.
    unsafe fn turn(&self, bone: &mut Matrix, which: usize) {
        let to = self.looks.turned(which);
        if bone.is_valid() && to.is_valid() && self.looks.is_enabled() {
            let recoil = (*self.recoil).angles();
            let is_in_cover = recoil.is_some() && self.moves.now().cover().is_some();
            stalker_bones::turn(bone, &to, recoil, is_in_cover);
        }
    }

    /// `callback_rotation_blend`: as far as the animation of the whole body is
    unsafe fn turn_partly(&self, bone: &mut Matrix, which: usize) {
        let blend = self.animations.whole_blend();
        let time = blend.as_ref().map(|blend| (blend.time_current, blend.time_total));
        stalker_bones::turn_partly(bone, &self.looks.turned(which), time, self.animations.partly.get() == Partly::In);
    }
}

unsafe extern "C-unwind" fn turn<const WHICH: usize>(bone: *mut models::Instance) {
    let him = &*(*bone).callback_param().cast::<Parts>();
    him.turn(&mut *models::Instance::matrices(bone).0, WHICH);
}

unsafe extern "C-unwind" fn turn_partly<const WHICH: usize>(bone: *mut models::Instance) {
    let him = &*(*bone).callback_param().cast::<Parts>();
    him.turn_partly(&mut *models::Instance::matrices(bone).0, WHICH);
}

impl Animations {
    /// `target_speed`
    pub(super) fn last_speed(&self) -> f32 {
        self.view.mind.get().last_speed
    }

    /// Who chooses the animations of his whole body
    pub(super) fn lead(&self, how: Led) {
        self.led.set(how);
    }

    pub(super) fn whole_blend(&self) -> *const models::Blend {
        self.seen(Part::Whole as u32).blend.get() as *const _
    }

    fn is_awaited(&self, part: u32) -> bool {
        part == Part::Torso as u32 && self.hands_wait.get() || part == Part::Whole as u32 && self.shows_wound.get()
    }

    /// `non_script_need_update`: does anybody but a script wait for an end?
    pub(super) fn is_awaited_by_him(&self) -> bool {
        self.led.get() != Led::Not || self.hands_wait.get() || self.shows_wound.get()
    }
}

/// Declared for C++ in `src/xrGame/xr_rs_stalker_animations.h`.
///
/// # Safety
/// The animations must come from `xr_rs_stalker_animations_new` and not be freed yet, and so must those of the stalker.
impl Parts {
    /// `reload`: he has another model now, or is there anew. `crouch`: how he crouches, -1 for one of the two ways
    pub(super) unsafe fn takes_model(&self, crouch: i32) {
        let (all, host) = (self.animations, CHost::of(self));
        all.change_mind(|mind| (mind.crouch_config, mind.crouch) = (crouch, crouch));
        all.take_model(&host);
        if self.does_live() {
            self.tie(Partly::No);
            all.free_head(&host);
            all.reset_all();
        }
    }

    pub(super) unsafe fn is_animated(&self, event: Event) {
        let host = CHost::of(self);
        match event {
            Event::Frame => self.animations.update(&host),
            _ => self.animations.on(event, &host),
        }
    }
}

#[allow(clippy::missing_safety_doc)]
pub mod ffi {
    use super::*;

    /// The animations of all models are looked for again. Those who have them keep them.
    #[no_mangle]
    pub extern "C" fn xr_rs_stalker_animations_forget_models() {
        SHARED.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// `assign_global_animation`: chooses for the whole body as if no cover did. `moves`: does that move him?
    #[no_mangle]
    pub unsafe extern "C-unwind" fn xr_rs_stalker_animations_choose_whole(him: &Parts, moves: &mut bool) -> Motion {
        let motion;
        (motion, *moves) = him.animations.choose(Part::Whole, *moves, &CHost::of(him));
        motion
    }

    /// Where he is when an animation of the whole body begins that moves him. Null: where he is anyway
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_animations_set_place(animations: &Animations, place: *const Matrix) {
        animations.chosen(Part::Whole).place.set(place.as_ref().copied());
    }

    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_animations_is_led(animations: &Animations) -> bool {
        animations.led.get() != Led::Not
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_animations_await_hands(animations: &Animations, on: bool) {
        animations.hands_wait.set(on);
    }

    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_animations_drop_scripts(animations: &Animations) {
        animations.drop_scripts();
    }
}

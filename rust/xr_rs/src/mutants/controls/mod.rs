//! Who controls the body of a mutant (its way, its speed, its direction, its animations), and what it does with it
//! besides walking: jumps, threats, attacks on the run, turns in the air, and animations one after another.
//!
//! Port of `CControl_Manager`, `CControlManagerCustom` and the controllers that it has, in
//! `src/xrGame/ai/monsters/control_*.cpp` and `anim_triple.cpp`, bit for bit.
//!
//! The body has 19 parts. Four of them move it, from orders that whoever controls the part has written: [`tracks`]
//! play the animations, [`walk`] turns it and sets its speed, and its way is C++. Four more control these when nobody
//! else wants to: [`walk`] again, [`search`] says where it goes, and C++ asks [`motions`] for the animations. [`play`], [`act`],
//! [`turn`], [`jump`] and [`aim`] are what a mutant can do besides. One that only some kinds have is C++.
//!
//! Everything can come back here while C++ is asked, so nothing is borrowed meanwhile.

mod abilities;
mod act;
mod aim;
pub(super) mod ffi;
pub(super) mod host;
mod jump;
pub(super) mod motions;
pub(super) mod path;
mod play;
mod search;
pub(super) mod tracks;
mod turn;
mod walk;

pub(super) use abilities::Leap;
pub(super) use ffi::Deed as Order;
pub use act::Signal;
pub(super) use jump::Animations;
pub(super) use play::Motions;
pub(super) use search::{Covers, Search};
pub(super) use turn::Way;
pub(super) use walk::Turned;
use super::control::{heading_of, VelocityParam};
use super::settings::{self, FromScript};
use crate::math::scalar::similar;
use crate::math::{Vec3, EPS};
use crate::navigation::detail_path::Velocity;
use crate::navigation::journey::Journey;
use crate::navigation::steering::Spot;
use crate::weather_config::Section;
use core::cell::{Cell, RefCell};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use host::{About, Ask, Host, Part as To, Place, Somebody};

/// `ControlCom::EControlType`
pub(super) mod part {
    pub const MOVEMENT: u32 = 0;
    pub const PATH: u32 = 1;
    pub const DIRECTION: u32 = 2;
    pub const ANIMATION: u32 = 3;
    pub const SEQUENCER: u32 = 4;
    pub const TRIPLE: u32 = 5;
    pub const JUMP: u32 = 6;
    pub const TURN: u32 = 7;
    pub const RUN_ATTACK: u32 = 8;
    pub const THREAT: u32 = 9;
    pub const MELEE_JUMP: u32 = 10;
    pub const ANIMATION_BASE: u32 = 11;
    pub const MOVEMENT_BASE: u32 = 12;
    pub const PATH_BASE: u32 = 13;
    pub const DIRECTION_BASE: u32 = 14;
    /// `CControlManagerCustom`
    pub const ABILITIES: u32 = 15;
    /// `eComCustom1`: what only one kind has
    pub const CUSTOM: u32 = 16;
    pub const WOUND: u32 = 17;
    pub const ANTI_AIM: u32 = 18;
    pub const COUNT: usize = 19;
}
/// `EControlType::eControlInvalid`
const NOBODY: u32 = u32::MAX;

/// What moves the body
const BODY: [u32; 4] = [part::PATH, part::ANIMATION, part::MOVEMENT, part::DIRECTION];

/// `ControlCom::EEventType`
pub(super) mod event {
    pub const ANIMATION_START: u32 = 0;
    pub const ANIMATION_END: u32 = 1;
    pub const LEGS_END: u32 = 2;
    pub const TORSO_END: u32 = 3;
    pub const ANIMATION_SIGNAL: u32 = 4;
    pub const TRIPLE_CHANGED: u32 = 10;
    pub const VELOCITY_BOUNCE: u32 = 11;
    pub const SEQUENCE_ENDS: u32 = 12;
    pub const TRAVEL_POINT: u32 = 14;
    pub const PATH_BUILT: u32 = 15;
    pub const JUMP_ENDS: u32 = 16;
    pub const TURN_ENDS: u32 = 17;
    pub const MELEE_JUMP_ENDS: u32 = 18;
    pub const RUN_ATTACK_ENDS: u32 = 19;
    pub const PATH_UPDATED: u32 = 20;
    pub const THREAT_ENDS: u32 = 22;
    pub const WOUND_ENDS: u32 = 23;
    pub const COUNT: usize = 24;
}

/// `MonsterMovement::EMovementParameters`
pub(super) mod velocity {
    pub const RUN: u32 = 1 << 2;
    pub const STAND: u32 = 1 << 4;
    /// Those who can hide have it.
    pub const INVISIBLE: u32 = 1 << 9;
    /// What single kinds have comes after it.
    pub const CUSTOM: u32 = 1 << 12;
}
/// As fast as it can
const AT_ONCE: f32 = f32::MAX;

/// `MotionID`
pub(super) type Motion = u32;
/// `MotionID::invalidate`
pub(super) const NO_MOTION: Motion = 0xffff;

// ---- what moves the body -----------------------------------------------------------------

/// `SAnimationPart`
#[repr(C)]
pub struct Played {
    blend: Cell<*mut tracks::Blend>,
    /// If not, the motion is new and starts next time.
    pub(super) is_actual: Cell<bool>,
    started: Cell<u32>,
    pub(super) motion: Cell<Motion>,
}

/// `SControlAnimationData`
#[repr(C)]
pub struct Animation {
    /// Negative for its own
    speed: Cell<f32>,
    whole: Played,
    pub(super) legs: Played,
    pub(super) torso: Played,
}

impl Animation {
    pub(super) fn play(&self, motion: Motion) {
        self.whole.motion.set(motion);
        self.whole.is_actual.set(false);
    }
}

// ---- the parts ---------------------------------------------------------------------------

/// `SControlPart`
#[repr(C)]
struct Part {
    /// Who controls it, [`NOBODY`] if nobody does
    by: Cell<u32>,
    /// Who does when nobody else wants to
    usual: Cell<u32>,
    is_there: Cell<bool>,
    is_controlled: Cell<bool>,
    controls: Cell<bool>,
    is_active: Cell<bool>,
    is_locked: Cell<bool>,
    is_ready: Cell<bool>,
    /// C++ or its kind does something besides.
    has_more: Cell<bool>,
}

impl Part {
    fn new() -> Self {
        let no = || Cell::new(false);
        Part { by: NOBODY.into(), usual: NOBODY.into(), is_there: no(), is_controlled: no(), controls: no(), is_active: no(), is_locked: no(), is_ready: no(), has_more: no() }
    }
}

/// `SControls`: C++ reads and sets what comes before `abilities`.
#[repr(C)]
pub struct Controls {
    parts: [Part; part::COUNT],
    /// `SRunAttackSettings`
    run_attack: Cell<settings::RunAttack>,
    /// Motions of a jump at somebody to the left, and to the right
    strikes: [Cell<Motion>; 2],
    /// The orders to the animations
    animation: Animation,
    /// Set when the animation of a part is over: the whole body, the legs, the torso
    ended: [Cell<bool>; 3],
    motion: motions::State,
    /// The orders to the parts that turn and move it
    direction: walk::Direction,
    movement: walk::Movement,
    walk: walk::Walk,
    /// The orders to the one that finds its way
    route: Cell<search::Route>,
    search: search::Search,
    jump: jump::Jump,

    velocities: walk::Velocities,
    /// What C++ has of the body
    turned: Cell<*const walk::Turned>,
    /// How it goes, which its movement manager has
    journey: Cell<*const Journey>,
    /// The active ones, in the order in which they became that. [`NOBODY`] where one is gone.
    active: RefCell<Vec<u32>>,
    listeners: [RefCell<Vec<u32>>; event::COUNT],

    sequence: play::Sequence,
    triple: play::Triple,
    threat: act::Threat,
    wound: Cell<*const c_char>,
    /// When it may attack on the run again
    next_run_attack: Cell<u32>,
    /// When it may jump at somebody near again
    next_melee_jump: Cell<u32>,
    turn: turn::Turn,
    tracks: tracks::Tracks,
    motions: motions::Motions,
    defence: aim::Defence,
}

/// What the states of a mutant want to know, and have done
impl Controls {
    pub(in crate::mutants) fn heading(&self) -> f32 {
        self.walk.heading.get()
    }

    fn wanted_heading(&self) -> f32 {
        self.direction.heading.get()
    }

    pub(in crate::mutants) fn is_turning(&self) -> bool {
        !similar(self.heading(), self.wanted_heading(), EPS)
    }

    /// `ta_is_active`
    pub(in crate::mutants) fn plays_three(&self) -> bool {
        self.parts[part::TRIPLE as usize].is_active.get()
    }

    pub(crate) fn is_jumping(&self) -> bool {
        self.parts[part::JUMP as usize].is_active.get()
    }

    /// `EMotionAnim`: what it has to play, or -1
    pub(in crate::mutants) fn ordered_motion(&self) -> u32 {
        self.motion.ordered.get()
    }

    /// `EAction`, `EActionParamsSpecial`
    pub(in crate::mutants) fn act(&self, action: u32, manner: u32) {
        self.motion.act(action, manner);
    }

    /// `EAccelType`
    pub(in crate::mutants) fn speed_up(&self, haste: u32) {
        self.motion.speed_up(haste);
    }

    pub(in crate::mutants) fn coast(&self) {
        self.motion.coast();
    }

    pub(in crate::mutants) fn brake(&self, slowly: bool) {
        self.motion.brake(slowly);
    }

    pub(in crate::mutants) fn order_motion(&self, anim: u32, variant: u32) {
        self.motions.order(&self.motion, anim, variant, false);
    }

    /// What all mutants have and can do
    pub(in crate::mutants) fn have_usual_parts(&self) {
        for body in BODY {
            self.add(body, true, false);
        }
        for own in [part::MOVEMENT_BASE, part::DIRECTION_BASE, part::PATH_BASE, part::ANIMATION_BASE, part::ABILITIES] {
            self.add(own, false, true);
        }
        // It strikes in a jump only once a script has said with which motions.
        for ability in [part::SEQUENCER, part::TRIPLE, part::MELEE_JUMP, part::WOUND] {
            self.add(ability, true, true);
        }
        for (body, usual) in [
            (part::MOVEMENT, part::MOVEMENT_BASE),
            (part::PATH, part::PATH_BASE),
            (part::DIRECTION, part::DIRECTION_BASE),
            (part::ANIMATION, part::ANIMATION_BASE),
        ] {
            self.parts[body as usize].usual.set(usual);
        }
    }

    pub(in crate::mutants) fn has_captor(&self, kind: u32, who: u32) -> bool {
        self.parts[kind as usize].by.get() == who
    }

    pub(in crate::mutants) fn wants_action(&self, action: u32) {
        self.motion.action.set(action);
    }

    /// How fast it walks
    pub(in crate::mutants) fn walks(&self) -> f32 {
        self.walk.velocity.get()
    }

    /// The jump aims at the enemy by itself, and so much of it is over.
    pub(in crate::mutants) fn aimed_jump(&self, now: u32) -> Option<f32> {
        (self.has_part(part::JUMP) && self.jump.aims()).then(|| self.jump.share(now))
    }

    pub(in crate::mutants) fn stands(&self) -> bool {
        self.motions.stands(&self.motion)
    }

    /// It moves by another animation than those of its kind, as fast as with `speed`.
    pub(in crate::mutants) fn learns_motion(&self, anim: u32, name: &CStr, speed: u32) {
        self.motions.add(anim, name, self.velocities.get(speed));
    }

    /// `ScheduledInit`: before its states say what it does
    pub(in crate::mutants) fn begins_to_act(&self) {
        self.motion.begins();
    }

    /// Which way its way leads, if it is on one
    pub(in crate::mutants) fn way_ahead(&self) -> Option<Vec3> {
        // SAFETY: C++ has it as long as the mutant.
        let journey = unsafe { self.journey.get().as_ref() }.filter(|journey| journey.is_under_way())?;
        journey.direction()
    }

    pub(in crate::mutants) fn takes_pace(&self, mutant: &super::common::Mutant, attacks_on_move: bool) {
        self.take_pace(&mutant.pace(self.motion.action(), attacks_on_move));
    }

    /// Somebody is gone.
    pub(in crate::mutants) fn loses(&self, who: Somebody) {
        if self.jump.plan.target.get() == who {
            self.jump.plan.target.set(null());
        }
    }

    /// Has it motions for strikes in a jump?
    pub(in crate::mutants) fn has_strikes(&self) -> bool {
        self.strikes.iter().all(|motion| motion.get() != NO_MOTION)
    }

    pub(in crate::mutants) fn set_strikes(&self, motions: [Motion; 2]) {
        self.strikes.iter().zip(motions).for_each(|(strike, motion)| strike.set(motion));
    }

    /// `CControl_Manager::load`. What it can do is known already.
    pub(in crate::mutants) fn read(&self, from: &Section) {
        self.velocities.read_usual(from);
        if self.has_part(part::JUMP) {
            self.jump.settings.set(settings::Settings::read(from));
            self.jump.knows_reach.set(true);
        }
        if self.has_part(part::RUN_ATTACK) {
            self.run_attack.set(settings::Settings::read(from));
        }
    }

    /// How fast it goes with one of `EMovementParameters`, or with those that all have
    pub(in crate::mutants) fn read_speeds(&self, from: &Section, line: Option<&CStr>, id: u32) {
        match line {
            Some(line) => self.velocities.read(from, line, id),
            None => self.velocities.read_usual(from),
        }
    }

    pub(in crate::mutants) fn each_speed(&self, mut each: impl FnMut(u32, VelocityParam)) {
        (0..).map_while(|i| self.velocities.at(i)).for_each(|(id, velocity)| each(id, velocity));
    }

    /// Its way knows a speed.
    pub(in crate::mutants) fn way_learns(&self, speed: Velocity) {
        // SAFETY: C++ has given it, and has it as long as the mutant.
        if let Some(journey) = unsafe { self.journey.get().as_ref() } {
            journey.learns(speed);
        }
    }

    pub(in crate::mutants) fn load_motions(&self, from: &Section, table: super::tables::Animations, sources: &motions::Sources) {
        self.motion.read(from);
        self.motions.load(&table, sources, &self.velocities);
    }

    pub(in crate::mutants) fn wanted_covers(&self) -> Option<Covers> {
        self.search.wanted_covers()
    }

    /// Whether the animation of the whole body (0), the legs or the torso is over
    pub(in crate::mutants) fn ended(&self, part: u32) -> &Cell<bool> {
        &self.ended[part as usize]
    }

    /// How many animations there are of `EMotionAnim`
    pub(in crate::mutants) fn variants(&self, anim: u32) -> u32 {
        self.motions.variants(anim)
    }

    pub(in crate::mutants) fn forget_ordered_motion(&self) {
        self.motion.forget_order();
    }
}

/// For what only one kind of mutant has: see [`kind`](super::kind)
impl Controls {
    /// Which ways a part has
    pub(super) fn add(&self, kind: u32, is_controlled: bool, controls: bool) {
        if let Some(part) = self.parts.get(kind as usize) {
            part.is_there.set(true);
            part.is_controlled.set(is_controlled);
            part.controls.set(controls);
        }
    }

    /// C++ or its kind does something besides.
    pub(super) fn add_more(&self, kind: u32) {
        self.parts[kind as usize].has_more.set(true);
    }

    /// At that share of a motion, `id` is heard.
    pub(super) fn add_signal(&self, motion: Motion, share: f32, id: u32) {
        self.tracks.add_signal(motion, share, id);
    }

    pub(super) fn set_threat(&self, animation: &'static CStr, moment: f32) {
        self.threat.animation.set(animation.as_ptr());
        self.threat.moment.set(moment);
    }

    pub(super) fn add_turn(&self, way: Way) {
        self.turn.ways.borrow_mut().push(way);
    }

    /// `CControlMovement::stop`
    pub(super) fn stop(&self) {
        self.walk.stop();
    }

    /// Whether it plays these
    pub(super) fn plays(&self, motions: &Motions) -> bool {
        self.parts[part::TRIPLE as usize].is_active.get() && self.triple.motions.get().parts == motions.parts
    }
}

/// For scripts
impl Controls {
    fn part(&self, kind: u32) -> Option<&Part> {
        self.parts.get(kind as usize).filter(|part| part.is_there.get())
    }

    pub(crate) fn has_part(&self, kind: u32) -> bool {
        self.part(kind).is_some()
    }

    /// `EControlType` of who controls that part, if it is not the one who usually does
    fn captor(&self, kind: u32) -> Option<u32> {
        let by = self.parts[kind as usize].by.get();
        self.parts.get(by as usize)?.is_controlled.get().then_some(by)
    }

    pub(crate) fn captor_of_path(&self) -> Option<u32> {
        self.captor(part::PATH)
    }

    pub(crate) fn is_body_taken(&self) -> bool {
        BODY.into_iter().any(|kind| self.captor(kind).is_some())
    }

    /// Whether a script controls that part, which has to be there
    pub(crate) fn is_scripts(&self, kind: u32) -> bool {
        self.parts[kind as usize].by.get() == part::ABILITIES
    }

    /// `SControlJumpData::EFlags` of the jump that it is in, or 0
    pub(crate) fn jump_flags(&self) -> u32 {
        if self.is_jumping() && self.has_part(part::JUMP) { self.jump.plan.flags.get() } else { 0 }
    }

    /// How far, how high and how often it jumps. False if it cannot.
    pub(crate) fn set_jump_reach(&self, reach: [f32; 5]) -> bool {
        let may = self.has_part(part::JUMP);
        if may {
            self.jump.set_reach(reach);
        }
        may
    }

    /// The same: see [`jump::Jump::want`].
    pub(crate) fn want_jumps(&self, aims: bool, prepares_in_move: bool, skips_ground: bool, aim: f32) -> bool {
        let may = self.has_part(part::JUMP);
        if may {
            self.jump.want(aims, prepares_in_move, skips_ground, aim);
        }
        may
    }

    /// How it attacks while it runs. False if it cannot.
    pub(crate) fn set_run_attack(&self, distances: [f32; 2], delays: [f32; 2]) -> bool {
        let may = self.has_part(part::RUN_ATTACK);
        if may {
            settings::change(&self.run_attack, |all| {
                all.distance.iter_mut().zip(distances).for_each(|(to, given)| to.take(given));
                all.delay.iter_mut().zip(delays).for_each(|(to, given)| to.take(given));
            });
        }
        may
    }

    /// How much faster than usual it turns. 0 and less leave it as it is.
    pub(crate) fn set_turn_factor(&self, factor: f32) {
        if factor > 0.0 {
            self.walk.turn_factor.set(factor);
        }
    }

    /// How fast it is, and how fast it wants to be
    pub(crate) fn speeds(&self) -> (f32, f32) {
        (self.walk.velocity.get(), self.movement.velocity.get())
    }

    /// Where it goes whatever it wants, or nowhere any more
    pub(crate) fn send(&self, place: Option<Vec3>) {
        if let Some(place) = place {
            self.search.sent.set(Spot { cell: u32::MAX, place });
        }
        self.search.is_sent.set(place.is_some());
    }

    /// `clear_override_animation`
    pub(crate) fn play_what_it_wants(&self) {
        self.motion.forget_order();
    }
}

impl Controls {
    pub(super) fn new() -> Self {
        Controls {
            parts: core::array::from_fn(|_| Part::new()),
            run_attack: Cell::new(settings::RunAttack::NONE),
            strikes: [const { Cell::new(NO_MOTION) }; 2],
            animation: Animation::new(),
            ended: Default::default(),
            motion: motions::State::new(),
            direction: walk::Direction::new(),
            movement: walk::Movement::new(),
            walk: walk::Walk::new(),
            route: Cell::new(search::Route::NONE),
            search: search::Search::new(),
            jump: jump::Jump::new(),
            velocities: Default::default(),
            turned: Cell::new(null()),
            journey: Cell::new(null()),
            active: Vec::with_capacity(part::COUNT).into(),
            listeners: Default::default(),
            sequence: Default::default(),
            triple: play::Triple::new(),
            threat: act::Threat::new(),
            wound: Cell::new(null()),
            next_run_attack: Cell::new(0),
            next_melee_jump: Cell::new(0),
            turn: Default::default(),
            tracks: Default::default(),
            motions: motions::Motions::new(),
            defence: aim::Defence::new(),
        }
    }
}

/// The controls while something happens
#[derive(Clone, Copy)]
pub(in crate::mutants) struct Game<'a> {
    pub own: &'a Controls,
    pub host: &'a Host,
}

impl<'a> Game<'a> {
    /// One that is there
    fn find(self, kind: u32) -> Option<&'a Part> {
        self.own.parts.get(kind as usize).filter(|part| part.is_there.get())
    }

    fn has_more(self, kind: u32) -> bool {
        self.find(kind).is_some_and(|part| part.has_more.get())
    }

    pub fn is_active(self, kind: u32) -> bool {
        self.find(kind).is_some_and(|part| part.is_active.get())
    }

    /// Whether somebody has taken it from whom it usually has: `CControl_Manager::is_captured`
    pub fn is_taken(self, kind: u32) -> bool {
        let captor = self.find(kind).and_then(|part| self.find(part.by.get()));
        captor.is_some_and(|captor| captor.is_controlled.get())
    }

    /// `is_captured_pure`
    pub fn is_body_taken(self) -> bool {
        BODY.into_iter().any(|kind| self.is_taken(kind))
    }

    // ---- which ones are active

    fn list(self, kind: u32) {
        let mut active = self.own.active.borrow_mut();
        if self.find(kind).is_some_and(|part| part.is_active.get() && !part.is_locked.get()) && !active.contains(&kind) {
            active.push(kind);
        }
    }

    fn unlist(self, kind: u32) {
        if let Some(place) = self.own.active.borrow_mut().iter_mut().find(|k| **k == kind) {
            *place = NOBODY;
        }
    }

    pub fn activate(self, kind: u32) {
        let Some(part) = self.find(kind) else { return };
        part.is_active.set(true);
        self.start(kind);
        self.list(kind);
        self.host.act(Ask::TellActive, kind);
    }

    pub fn deactivate(self, kind: u32) {
        let Some(part) = self.find(kind) else { return };
        part.is_active.set(false);
        if kind == part::ANTI_AIM {
            self.leave_defence();
        } else if !is_ours(kind) {
            self.host.part(kind, To::Stop, 0, null());
        }
        self.unlist(kind);
    }

    pub fn lock(self, kind: u32, on: bool) {
        let Some(part) = self.find(kind) else { return };
        part.is_locked.set(on);
        if on {
            self.unlist(kind)
        } else {
            self.list(kind)
        }
    }

    // ---- who controls which

    pub fn capture(self, who: u32, kind: u32) {
        let Some(part) = self.find(kind).filter(|part| part.is_controlled.get()) else { return };
        let captor = part.by.get();
        if part.is_active.get() {
            self.leave(kind);
            if captor != NOBODY {
                self.controls(captor, kind, false);
            }
        }
        part.by.set(who);
        self.take(kind);
        self.controls(who, kind, true);
    }

    pub fn release(self, who: u32, kind: u32) {
        let Some(part) = self.find(kind).filter(|part| part.is_controlled.get()) else { return };
        let usual = part.usual.get();
        if usual == NOBODY && part.is_active.get() {
            self.leave(kind);
            self.deactivate(kind);
        }
        self.controls(who, kind, false);
        part.by.set(NOBODY);
        if usual != NOBODY {
            self.capture(usual, kind);
        }
    }

    /// `capture_pure`
    pub fn capture_body(self, who: u32) {
        BODY.into_iter().for_each(|kind| self.capture(who, kind));
    }

    /// `release_pure`
    pub fn release_body(self, who: u32) {
        BODY.into_iter().for_each(|kind| self.release(who, kind));
    }

    // ---- news

    pub fn listen(self, who: u32, event: u32) {
        if let Some(listeners) = self.own.listeners.get(event as usize) {
            listeners.borrow_mut().push(who);
        }
    }

    pub fn stop_listening(self, who: u32, event: u32) {
        let Some(listeners) = self.own.listeners.get(event as usize) else { return };
        let mut listeners = listeners.borrow_mut();
        if let Some(place) = listeners.iter().position(|&listener| listener == who) {
            listeners.swap_remove(place);
        }
    }

    /// Those who begin to listen meanwhile hear it too.
    ///
    /// # Safety
    /// `data` must be what goes with the event.
    pub unsafe fn tell_with(self, event: u32, data: *const c_void) {
        let Some(listeners) = self.own.listeners.get(event as usize) else { return };
        let mut place = 0;
        loop {
            let Some(who) = listeners.borrow().get(place).copied() else { break };
            unsafe { self.hear(who, event, data) };
            place += 1;
        }
    }

    fn tell(self, event: u32) {
        // SAFETY: only for events without data.
        unsafe { self.tell_with(event, null()) }
    }

    // ---- all of them

    /// `CControl_Manager::reinit`: first what is only controlled, then what only controls, then the rest.
    pub fn begin_again(self) {
        for ways in [(true, false), (false, true), (true, true)] {
            for kind in 0..part::COUNT as u32 {
                let Some(part) = self.find(kind) else { continue };
                if (part.is_controlled.get(), part.controls.get()) == ways {
                    part.is_active.set(ways != (true, true));
                    part.is_ready.set(true);
                    if part.is_controlled.get() {
                        part.is_locked.set(false);
                        part.by.set(NOBODY);
                    }
                    self.reset(kind);
                }
            }
        }
        self.own.active.borrow_mut().clear();
        (0..part::COUNT as u32).for_each(|kind| self.list(kind));
    }

    /// `update_frame` and `update_schedule`. What is updated can add others: they get their turn too.
    pub fn update(self, every_frame: bool) {
        if !self.host.is(Ask::IsAlive, 0) {
            return;
        }
        let mut place = 0;
        loop {
            let Some(kind) = self.own.active.borrow().get(place).copied() else { break };
            match kind {
                NOBODY => {}
                part::MOVEMENT if every_frame => self.move_body(),
                part::DIRECTION if every_frame => self.turn_body(),
                part::ANIMATION if every_frame => self.play_tracks(),
                part::MOVEMENT_BASE if every_frame => self.walk(),
                part::DIRECTION_BASE if every_frame => self.look_ahead(),
                part::PATH_BASE if every_frame => self.search(),
                part::JUMP if every_frame => self.fly(),
                part::ANTI_AIM if !every_frame => self.defend(),
                part::THREAT if !every_frame => self.watch_threatened(),
                part::ABILITIES if !every_frame => self.use_abilities(),
                kind if is_ours(kind) && !self.has_more(kind) => {}
                kind => {
                    self.host.part(kind, To::Update, every_frame.into(), null());
                }
            }
            place += 1;
        }
        self.own.active.borrow_mut().retain(|&kind| kind != NOBODY);
    }

    // ---- one of them

    /// `reinit`, but for what all have
    fn reset(self, kind: u32) {
        let own = self.own;
        match kind {
            part::MOVEMENT => self.begin_movement(),
            part::DIRECTION => self.begin_direction(),
            part::ANIMATION => self.begin_tracks(),
            part::MOVEMENT_BASE => self.begin_walk(),
            part::PATH_BASE => self.begin_search(),
            part::DIRECTION_BASE => {
                self.begin_facing();
                if self.has_more(kind) {
                    self.host.part(kind, To::BeginAgain, 0, null());
                }
            }
            part::SEQUENCER => own.sequence.clear(),
            part::TRIPLE => own.triple.take_nothing(),
            part::JUMP => own.jump.reset(),
            part::TURN => own.turn.next.set(0),
            part::RUN_ATTACK => own.next_run_attack.set(0),
            part::MELEE_JUMP => own.next_melee_jump.set(0),
            part::ABILITIES => own.turn.ways.borrow_mut().clear(),
            kind if is_ours(kind) => {}
            kind => {
                self.host.part(kind, To::BeginAgain, 0, null());
            }
        }
    }

    /// `check_start_conditions`
    pub fn may_start(self, kind: u32) -> bool {
        match kind {
            part::SEQUENCER | part::JUMP | part::WOUND => !self.is_active(kind) && !self.is_body_taken(),
            part::TRIPLE => !self.is_active(kind) && !self.is_taken(part::ANIMATION),
            part::TURN => self.may_turn(),
            part::MELEE_JUMP => self.may_jump_aside(),
            part::RUN_ATTACK => self.may_run_attack(),
            part::THREAT => self.may_threaten(),
            part::ABILITIES | part::ANIMATION => true,
            part::ANTI_AIM => false,
            kind if is_ours(kind) => self.find(kind).is_some(),
            kind => self.find(kind).is_some() && self.host.part(kind, To::MayStart, 0, null()),
        }
    }

    /// `activate`
    fn start(self, kind: u32) {
        match kind {
            part::SEQUENCER => self.play_first(),
            part::TRIPLE => self.play_triple(),
            part::JUMP => self.begin_jump(),
            part::TURN => self.begin_turn(),
            part::MELEE_JUMP => self.jump_aside(),
            part::RUN_ATTACK => self.attack_running(),
            part::THREAT => self.threaten(),
            part::WOUND => self.suffer(),
            part::ANTI_AIM => self.begin_defence(),
            kind if is_ours(kind) => {}
            kind => {
                self.host.part(kind, To::Start, 0, null());
            }
        }
    }

    /// `on_capture`: somebody wants it.
    fn take(self, kind: u32) {
        match kind {
            part::ANIMATION => self.own.animation.reset(),
            part::SEQUENCER => self.take_sequence(),
            part::TRIPLE => self.take_triple(),
            kind if is_ours(kind) => {}
            kind => {
                self.host.part(kind, To::Taken, 0, null());
            }
        }
    }

    /// `on_release`: it is over, or somebody else wants it.
    fn leave(self, kind: u32) {
        match kind {
            part::SEQUENCER => self.leave_sequence(),
            part::TRIPLE => self.leave_triple(),
            part::JUMP => self.leave_jump(),
            part::TURN => self.leave_turn(),
            part::MELEE_JUMP => self.leave_melee_jump(),
            part::RUN_ATTACK => self.leave_run_attack(),
            part::THREAT => self.leave_threat(),
            part::WOUND => self.leave_wound(),
            kind if is_ours(kind) => {}
            kind => {
                self.host.part(kind, To::Left, 0, null());
            }
        }
    }

    /// `on_start_control`, `on_stop_control`
    fn controls(self, who: u32, kind: u32, on: bool) {
        if who == part::ABILITIES {
            self.watch(kind, on);
        } else if who == part::PATH_BASE {
            self.follow_way(kind, on);
        } else if !is_ours(who) {
            self.host.part(who, if on { To::Controls } else { To::ControlsNoMore }, kind, null());
        }
    }

    /// `on_event`
    ///
    /// # Safety
    /// `data` must be what goes with the event.
    unsafe fn hear(self, who: u32, event: u32, data: *const c_void) {
        match who {
            part::SEQUENCER => self.play_next(event),
            part::TRIPLE => self.play_next_of_triple(),
            part::JUMP => self.jump_goes_on(event, unsafe { news(event, event::VELOCITY_BOUNCE, data) }),
            part::TURN => self.turn_goes_on(event),
            part::MELEE_JUMP => self.end_of(event, event::MELEE_JUMP_ENDS),
            part::RUN_ATTACK => self.run_attack_goes_on(event),
            part::THREAT => self.threat_goes_on(event, unsafe { news(event, event::ANIMATION_SIGNAL, data) }),
            part::WOUND => self.end_of(event, event::WOUND_ENDS),
            part::PATH_BASE => self.way_goes_on(event),
            part::ABILITIES => self.ability_goes_on(event, unsafe { news(event, event::TRIPLE_CHANGED, data) }),
            kind if is_ours(kind) => {}
            kind => {
                self.host.part(kind, To::Hear, event, data);
            }
        }
    }

    /// For what is over with its animation
    fn end_of(self, event: u32, end: u32) {
        if event == event::ANIMATION_END {
            self.tell(end);
        }
    }

    // ---- orders to the body. None if somebody else controls it.

    pub fn is_captor(self, who: u32, kind: u32) -> bool {
        self.find(kind).is_some_and(|part| part.by.get() == who)
    }

    pub fn animation(self, who: u32) -> Option<&'a Animation> {
        self.is_captor(who, part::ANIMATION).then_some(&self.own.animation)
    }

    pub fn direction(self, who: u32) -> Option<&'a walk::Direction> {
        self.is_captor(who, part::DIRECTION).then_some(&self.own.direction)
    }

    pub fn play(self, who: u32, motion: Motion) {
        if let Some(animation) = self.animation(who) {
            animation.play(motion);
        }
    }

    /// `path_stop`, and the other way around
    pub fn go(self, who: u32, on: bool) {
        if self.is_captor(who, part::PATH) {
            self.own.route.set(self.own.route.get().switched(on));
        }
    }

    /// `move_stop`
    pub fn stand(self, who: u32) {
        self.run(who, 0.0, AT_ONCE);
    }

    fn run(self, who: u32, velocity: f32, acceleration: f32) {
        if self.is_captor(who, part::MOVEMENT) {
            self.own.movement.set(velocity, acceleration);
        }
    }

    /// `dir_stop`
    fn stop_turning(self, who: u32) {
        if let Some(direction) = self.direction(who) {
            direction.speed.set(0.0);
        }
    }

    /// To be there when an animation is over. It does not matter then how fast it runs.
    fn turn_within(self, who: u32, time: f32) {
        if let Some(direction) = self.direction(who) {
            direction.speed.set(super::control::turning_speed(self.heading(), direction.heading.get(), time));
            direction.goes_with_speed.set(false);
        }
    }

    fn turn_with_speed(self, who: u32) {
        if let Some(direction) = self.direction(who) {
            direction.goes_with_speed.set(true);
        }
    }

    /// It goes on its new way, which nobody may change.
    fn go_there(self, who: u32) {
        self.go(who, true);
        self.lock(part::PATH, true);
    }

    // ---- how it is

    pub fn heading(self) -> f32 {
        self.own.heading()
    }

    fn velocity(self) -> f32 {
        self.own.walk.velocity.get()
    }

    fn enemy_place(self) -> Option<crate::math::Vec3> {
        self.host.enemy().map(|enemy| self.place_of(enemy))
    }

    fn place_of(self, who: Somebody) -> crate::math::Vec3 {
        self.host.place_of(Place::Feet, who)
    }

    pub fn heading_to(self, place: crate::math::Vec3) -> f32 {
        heading_of(self.host.place(), place)
    }

    fn finds_way(self, to: crate::math::Vec3, velocities: u32) -> bool {
        self.host.about(About::FindsWay, to, velocities) != 0
    }
}

/// Neither C++ nor its kind has it.
fn is_ours(kind: u32) -> bool {
    !matches!(kind, part::PATH | part::ANIMATION_BASE | part::CUSTOM)
}

/// What an event tells
///
/// # Safety
/// `data` must be that if `event` is the one that is `wanted`.
pub(super) unsafe fn news<T: Copy>(event: u32, wanted: u32, data: *const c_void) -> Option<T> {
    if event == wanted { unsafe { data.cast::<T>().as_ref() }.copied() } else { None }
}

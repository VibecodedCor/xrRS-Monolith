//! Which animation a mutant plays for what it does, and how fast it moves with that: `CControlAnimationBase`

use super::act::Signal;
use super::host::{Ask, Trouble};
use super::path::Way;
use super::walk::Velocities;
use super::{event, news, part, Animation, Controls, Game, Motion, NO_MOTION};
use crate::game_sound::item;
use crate::math::scalar::{clamp, is_zero, similar};
use crate::math::{Vec3, EPS, EPS_S, PI};
use crate::mutants::body::action_of_jump;
use crate::mutants::control::{
    action_for, braking_distance, chained, play_speed, stops_within, strikes, tidy_attack, turns, velocity_bounce, velocity_here, Chained, Side,
    Strike, TurnStart, VelocityParam,
};
use crate::mutants::settings;
use crate::mutants::states::kinds::Whole;
use crate::mutants::tables::{Action, Anim, Animations, HitFx, Pose, Row, What};
use crate::navigation::steering::velocity;
use crate::num;
use core::cell::{Cell, RefCell};
use core::ffi::{c_char, c_void, CStr};
use std::ffi::CString;

const WHO: u32 = part::ANIMATION_BASE;

/// `EMotionAnim`
const STAND_IDLE: u32 = Anim::StandIdle as u32;
const ATTACK_MOTION: u32 = Anim::Attack as u32;
/// `eAnimUndefined`
const NOTHING: u32 = u32::MAX;
/// `Speed` in `tables.rs`: from here on they are [`Sources::own`]
const FIRST_OWN: u32 = u32::MAX - 1;
/// `EAction`: one that depends on the kind of mutant
const OWN_ACTION: u32 = u32::MAX;
const ATTACK: u32 = Action::Attack as u32;
/// `ASP_MOVE_BKWD`
pub(super) const BACKWARDS: u32 = 1 << 0;
/// `MonsterMovement::eVelocityParameterStand`
const STAND: u32 = 1 << 4;
/// Between two effects of hits, in ms
const EFFECT_INTERVAL: u32 = 50;
/// `CControlAnimation::eAnimationHit`
const HIT_SIGNAL: u32 = 0;

// ---- what a kind of mutant can play ------------------------------------------------------

/// `SAnimItem`
struct Item {
    /// Its variants have a number after that.
    name: CString,
    may_be_missing: bool,
    /// The only variant, or [`NOTHING`]
    own_variant: u32,
    /// Not counted yet: 0
    variants: u32,
    velocity: VelocityParam,
    pose: u32,
    effects: HitFx,
}

impl Item {
    fn variant(&self, number: u32) -> CString {
        let name = [self.name.as_bytes(), number.to_string().as_bytes()].concat();
        CString::new(name).unwrap_or_default()
    }
}

/// What starts or ends a [`Link`]
#[derive(Clone, Copy)]
enum End {
    Pose(u32),
    Anim(u32),
}

impl End {
    fn fits(self, anim: u32, pose: u32) -> bool {
        match self {
            End::Pose(own) => own == pose,
            End::Anim(own) => own == anim,
        }
    }
}

/// `STransition`: an animation to play between two others
#[derive(Clone, Copy)]
struct Link {
    from: End,
    to: End,
    anim: u32,
    goes_on: bool,
}

/// `SReplacedAnim`: another animation while a flag of the mutant is set
#[derive(Clone, Copy)]
struct Instead {
    of: u32,
    anim: u32,
    flag: *const Cell<bool>,
}

/// `SAAParam`: what a hit at a moment of an animation does
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Blow {
    pub(in crate::mutants) motion: Motion,
    pub(in crate::mutants) share: f32,
    pub(in crate::mutants) power: f32,
    pub(in crate::mutants) impulse: f32,
    pub(in crate::mutants) impulse_dir: Vec3,
    pub(in crate::mutants) reach: Strike,
}

#[derive(Default)]
struct Known {
    items: Vec<Option<Item>>,
    /// Which animation belongs to an action (`EAction`)
    actions: Vec<(u32, u32)>,
    links: Vec<Link>,
    instead: Vec<Instead>,
    /// The slow one and the fast one
    faster: Vec<[u32; 2]>,
    special: Vec<Special>,
    blows: Vec<Blow>,
}

/// An animation that an action can ask for besides its own
#[derive(Clone, Copy)]
struct Special {
    /// `EActionParamsSpecial`
    flag: u32,
    anim: u32,
    /// Played to its end before the other one
    is_first: bool,
}

impl Known {
    fn item(&self, anim: u32) -> Option<&Item> {
        self.items.get(anim as usize)?.as_ref()
    }

    fn velocity(&self, anim: u32) -> VelocityParam {
        self.item(anim).map_or(VelocityParam::NONE, |item| item.velocity)
    }

    fn pose(&self, anim: u32) -> u32 {
        self.item(anim).map_or(0, |item| item.pose)
    }

    fn add(&mut self, anim: u32, item: Item) {
        let place = anim as usize;
        if self.items.len() <= place {
            self.items.resize_with(place + 1, || None);
        }
        self.items[place] = Some(item);
    }

    fn add_row(&mut self, row: &Row, fx: HitFx, from: &Sources, usual: &Velocities) {
        match row.what {
            What::Anim => {
                // SAFETY: C++ has them if the table names them.
                let velocity = match row.b.checked_sub(FIRST_OWN) {
                    Some(own) => unsafe { *from.own[own as usize] },
                    None => usual.get(row.b),
                };
                let item = Item { may_be_missing: row.if_there, own_variant: row.number as u32, effects: fx, ..Item::new(row.name.get().unwrap_or_default(), velocity, row.c) };
                self.add(row.a, item);
            }
            What::Action => {
                if !self.actions.iter().any(|own| own.0 == row.a) {
                    self.actions.push((row.a, row.b));
                }
            }
            What::Transition => {
                let end = |is_pose: bool, own| if is_pose { End::Pose(own) } else { End::Anim(own) };
                let has = |bit: u32| row.number >> bit & 1 != 0;
                self.links.push(Link { from: end(has(0), row.a), to: end(has(1), row.b), anim: row.c, goes_on: has(2) });
            }
            What::Instead => self.instead.push(Instead { of: row.b, anim: row.c, flag: from.flags[row.a as usize % from.flags.len()] }),
            What::Faster => self.faster.push([row.a, row.b]),
            What::Special => self.special.push(Special { flag: row.a, anim: row.b, is_first: row.number != 0 }),
        }
    }

    /// Nothing refers to an animation any more that is not there.
    fn forget(&mut self, anim: u32) {
        self.items[anim as usize] = None;
        while let Some(place) = self.instead.iter().position(|i| i.of == anim || i.anim == anim) {
            self.instead.swap_remove(place);
        }
    }

    /// `CheckReplacedAnim`
    fn replaced(&self, anim: u32) -> u32 {
        // SAFETY: the flags are those of the mutant.
        self.instead.iter().find(|i| i.of == anim && unsafe { (*i.flag).get() }).map_or(anim, |i| i.anim)
    }

    /// `accel_chain_get`: the animation of a chain, and how fast it goes on the ground
    fn as_fast_as(&self, speed: f32, anim: u32) -> Chained {
        let chains = self.faster.iter().map(|chain| chained(chain, |anim| self.velocity(anim), anim, speed));
        chains.into_iter().find(|found| *found != Chained::NotInChain).unwrap_or(Chained::NotInChain)
    }

    /// `AA_GetParams`
    fn blow(&self, fits: impl Fn(&Blow) -> bool) -> Option<Blow> {
        self.blows.iter().find(|blow| fits(blow)).or(self.blows.first()).copied()
    }
}

impl Item {
    fn new(name: &CStr, velocity: VelocityParam, pose: u32) -> Item {
        Item { name: name.into(), may_be_missing: false, own_variant: NOTHING, variants: 0, velocity, pose, effects: HitFx::None }
    }
}

/// `SMotionSources`: where the numbers of a mutant are that its tables name
#[repr(C)]
pub struct Sources {
    /// Speeds that only its kind has
    pub(in crate::mutants) own: [*const VelocityParam; 2],
    /// Whether it is hurt, turns left and turns right in a run
    pub(in crate::mutants) flags: [*const Cell<bool>; 3],
}

// ---- what it plays -----------------------------------------------------------------------

/// `SMotionState`
#[repr(C)]
pub(super) struct State {
    /// `EAction`: what it wants to do
    pub(super) action: Cell<u32>,
    /// `EActionParamsSpecial`
    special: Cell<u32>,
    /// `EMotionAnim`: what it plays
    now: Cell<u32>,
    /// What it has to play, or [`NOTHING`]
    pub(super) ordered: Cell<u32>,
    /// Which variant of that, or [`NOTHING`]
    ordered_variant: Cell<u32>,
    speeds_up: Cell<bool>,
    brakes: Cell<bool>,
    /// It strikes, and plays that to the end.
    strikes: Cell<bool>,
    /// `EAccelType`
    haste: Cell<u32>,
    accelerations: Cell<settings::Acceleration>,
}

/// `eAT_Aggressive`
const AGGRESSIVE: u32 = 1;

impl State {
    /// `accel_load`
    pub fn read(&self, from: &crate::weather_config::Section) {
        self.accelerations.set(settings::Settings::read(from));
    }

    pub fn new() -> Self {
        State {
            action: 0.into(),
            special: 0.into(),
            now: STAND_IDLE.into(),
            ordered: NOTHING.into(),
            ordered_variant: NOTHING.into(),
            speeds_up: false.into(),
            brakes: false.into(),
            strikes: false.into(),
            haste: 0.into(),
            accelerations: settings::Acceleration::NONE.into(),
        }
    }

    pub fn is_ordered(&self) -> bool {
        self.ordered.get() != NOTHING
    }

    fn order(&self, anim: u32, variant: u32) {
        self.ordered.set(anim);
        self.ordered_variant.set(variant);
    }

    pub fn forget_order(&self) {
        self.order(NOTHING, NOTHING);
    }

    pub fn act(&self, action: u32, manner: u32) {
        self.action.set(action);
        self.special.set(self.special.get() | manner);
    }

    pub fn action(&self) -> u32 {
        self.action.get()
    }

    /// `accel_activate`
    pub fn speed_up(&self, haste: u32) {
        self.speeds_up.set(true);
        self.haste.set(haste);
        self.brakes.set(true);
    }

    pub fn begins(&self) {
        self.special.set(0);
        self.coast();
    }

    /// `accel_deactivate`
    pub fn coast(&self) {
        self.speeds_up.set(false);
        self.brakes.set(false);
    }

    /// `accel_set_braking`
    pub fn brake(&self, slowly: bool) {
        self.brakes.set(slowly);
    }

    /// `accel_get`
    pub fn acceleration(&self, of_braking: bool) -> f32 {
        let own = self.accelerations.get();
        if !(if of_braking { &self.brakes } else { &self.speeds_up }).get() {
            f32::MAX
        } else if self.haste.get() == AGGRESSIVE {
            own.aggressive
        } else {
            own.calm
        }
    }
}

pub(super) struct Motions {
    before: Cell<u32>,
    /// How fast the next animation has to play. Negative: as usual
    speed: Cell<f32>,
    is_braking: Cell<bool>,
    velocity_before: Cell<f32>,
    effect_played: Cell<u32>,
    known: RefCell<Known>,
}

impl Motions {
    pub fn new() -> Self {
        Motions {
            before: STAND_IDLE.into(),
            speed: (-1.0).into(),
            is_braking: false.into(),
            velocity_before: 0.01.into(),
            effect_played: 0.into(),
            known: Default::default(),
        }
    }

    /// `CControlAnimationBase::load`
    pub fn load(&self, table: &Animations, from: &Sources, usual: &Velocities) {
        let mut known = self.known.borrow_mut();
        // SAFETY: C++ gives a table that `tables.rs` has made.
        unsafe { table.rows() }.iter().for_each(|row| known.add_row(row, table.fx, from, usual));
    }

    pub fn add(&self, anim: u32, name: &CStr, velocity: VelocityParam) {
        self.known.borrow_mut().add(anim, Item::new(name, velocity, Pose::Stand as u32));
    }

    fn velocity(&self, anim: u32) -> VelocityParam {
        self.known.borrow().velocity(anim)
    }

    /// `IsStandCurAnim`
    pub fn stands(&self, now: &State) -> bool {
        is_zero(self.velocity(now.now.get()).linear, EPS_S)
    }

    pub fn variants(&self, anim: u32) -> u32 {
        self.known.borrow().item(anim).map_or(0, |item| item.variants)
    }

    /// `set_override_animation`. [`NOTHING`] is no animation, but takes the order back.
    pub fn order(&self, state: &State, anim: u32, variant: u32, is_script: bool) -> Order {
        if anim == NOTHING {
            state.forget_order();
            return Order::Done;
        }
        if state.ordered.get() == anim {
            return Order::Done;
        }
        let known = self.known.borrow();
        match known.item(anim) {
            None if is_script => return Order::NoSuchAnimation,
            None => {}
            Some(item) if is_script && item.variants <= variant => return Order::NoSuchVariant,
            Some(_) => state.order(anim, variant),
        }
        Order::Done
    }

    /// `set_override_animation`, by a name such as "stand_idle_2"
    pub fn order_named(&self, state: &State, name: &CStr) -> Order {
        let found = self.known.borrow().items.iter().enumerate().find_map(|(anim, item)| {
            let rest = name.to_bytes().strip_prefix(item.as_ref()?.name.as_bytes())?;
            Some((anim as u32, num::atoi(rest) as u32))
        });
        found.map_or(Order::NotFound, |(anim, variant)| self.order(state, anim, variant, false))
    }

    /// `AA_GetParams`, for a jump
    pub fn blow_of(&self, motion: Motion) -> Option<Blow> {
        self.known.borrow().blow(|blow| blow.motion == motion)
    }
}

/// `EMotionOrder`: what became of it
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Done,
    NoSuchAnimation,
    NoSuchVariant,
    NotFound,
}

impl Way<'_> {
    fn velocity_at(&self, turns: bool) -> u32 {
        let points = self.points;
        let velocity = |place: usize| points.get(place).map_or(NOTHING, |point| point.velocity);
        velocity_here(velocity(self.at as usize), velocity(self.at as usize + 1), turns)
    }
}

impl Controls {
    /// `end_strike`
    pub(in crate::mutants) fn end_strike(&self) {
        self.motion.strikes.set(false);
    }
}

impl<'a> Game<'a> {
    fn follows(self, way: &Way) -> bool {
        way.is_on_path && self.own.way().is_on()
    }

    fn motions(self) -> (&'a State, &'a Motions) {
        (&self.own.motion, &self.own.motions)
    }

    // ---- which there are

    /// `reinit`. The section has what its hits do.
    pub(in crate::mutants) fn begin_motions(self, blows: *const c_char) {
        let (state, own) = self.motions();
        state.action.set(0);
        state.special.set(0);
        own.effect_played.set(0);
        state.speeds_up.set(false);
        self.count_variants();
        state.now.set(STAND_IDLE);
        own.speed.set(-1.0);
        own.before.set(STAND_IDLE);
        own.velocity_before.set(0.01);

        self.capture(WHO, part::ANIMATION);
        self.listen(WHO, event::ANIMATION_SIGNAL);
        self.read_blows(blows);
        own.is_braking.set(false);
        state.strikes.set(false);
        state.forget_order();
    }

    /// `UpdateAnimCount`: once
    fn count_variants(self) {
        let known = &self.own.motions.known;
        let first = known.borrow().items.iter().flatten().next().map(|item| item.variants);
        if first != Some(0) {
            return;
        }
        let count = known.borrow().items.len() as u32;
        for anim in 0..count {
            let mut variants = 0;
            while self.named(anim, variants).is_some_and(|motion| motion != NO_MOTION) {
                variants += 1;
            }
            let mut known = known.borrow_mut();
            let Some(item) = known.items[anim as usize].as_mut() else { continue };
            // The C++ kept that in a byte.
            item.variants = variants & 0xff;
            if variants != 0 {
                continue;
            }
            if item.may_be_missing {
                known.forget(anim);
            } else {
                let name = item.name.clone();
                drop(known);
                self.host.complain(Trouble::NoAnimation, &name);
            }
        }
    }

    /// `ID_Cycle_Safe` of a variant. None if the mutant knows no such animation.
    fn named(self, anim: u32, variant: u32) -> Option<Motion> {
        let name = self.own.motions.known.borrow().item(anim)?.variant(variant);
        Some(self.host.motion_named(name.as_ptr(), true))
    }

    /// `AA_reload`
    fn read_blows(self, section: *const c_char) {
        if !self.host.has_section(section) {
            return;
        }
        self.own.motions.known.borrow_mut().blows.clear();
        for (name, value) in self.host.lines(section) {
            let motion = self.host.motion_named(name, false);
            if motion == NO_MOTION {
                continue;
            }
            // Either a hit, or a section with several of them
            if crate::shooting::item_count(value.to_bytes()) == 1 {
                self.host.lines(value.as_ptr()).for_each(|(_, value)| self.add_blow(motion, value));
            } else {
                self.add_blow(motion, value);
            }
        }
    }

    fn add_blow(self, motion: Motion, text: &CStr) {
        let blow = Blow::parse(motion, text.to_bytes());
        self.own.motions.known.borrow_mut().blows.push(blow);
        self.own.tracks.add_signal(motion, blow.share, HIT_SIGNAL);
    }

    // ---- which one it plays

    /// `on_start_control`
    pub(in crate::mutants) fn get_motions(self) {
        self.listen(WHO, event::ANIMATION_END);
        self.own.motion.strikes.set(false);
        self.start_motion(false);
    }

    /// `on_stop_control`
    pub(in crate::mutants) fn lose_motions(self) {
        self.stop_listening(WHO, event::ANIMATION_END);
        self.own.motion.strikes.set(false);
    }

    /// `on_event`
    pub(in crate::mutants) fn motion_goes_on(self, event: u32, signal: Option<Signal>) {
        if event == event::ANIMATION_END {
            self.start_motion(true);
            self.own.motion.strikes.set(false);
        }
        if let Some(signal) = signal.filter(|signal| signal.id == HIT_SIGNAL) {
            self.strike(signal.motion, signal.share);
        }
    }

    /// `update_frame`
    pub(in crate::mutants) fn update_motions(self) {
        self.choose_motion();
        let before = &self.own.motions.velocity_before;
        let mut velocity = before.get();
        let bounce = velocity_bounce(&mut velocity, self.host.body_velocity());
        before.set(velocity);
        if bounce != 0.0 {
            // SAFETY: that is what goes with it.
            unsafe { self.tell_with(event::VELOCITY_BOUNCE, (&raw const bounce).cast()) };
        }
    }

    /// `update`: nothing changes while it strikes.
    fn choose_motion(self) {
        let (state, own) = self.motions();
        if state.strikes.get() {
            return;
        }
        let way = self.way();
        if self.follows(&way) {
            self.face_way(&way, state.special.get() & BACKWARDS != 0);
        }
        self.select_motion();
        self.move_with_motion();
        if own.before.get() != state.now.get() {
            own.before.set(state.now.get());
            self.start_motion(false);
        }
    }

    /// `SelectAnimation`
    fn select_motion(self) {
        let (state, own) = self.motions();
        if state.ordered.get() != NOTHING {
            state.now.set(state.ordered.get());
            return;
        }
        let way = self.way();
        let action = if self.follows(&way) { self.action_on(&way) } else { state.action.get() };
        let anim = own.known.borrow().actions.iter().find(|own| own.0 == action).map_or(STAND_IDLE, |own| own.1);
        state.now.set(anim);
        self.show_special();
        if own.before.get() != state.now.get() && self.plays_between(own.before.get(), state.now.get()) {
            return;
        }
        let anim = own.known.borrow().replaced(state.now.get());
        state.now.set(anim);
        self.turn_with_motion();
    }

    /// `CheckSpecParams`
    fn show_special(self) {
        let (state, own) = self.motions();
        let wanted = state.special.get();
        for i in 0..own.known.borrow().special.len() {
            let special = own.known.borrow().special[i];
            if wanted & special.flag == 0 {
                continue;
            }
            if special.is_first {
                self.plays_one(self.motion_of(special.anim, NOTHING));
            } else {
                state.now.set(special.anim);
            }
        }
    }

    /// `GetActionFromPath`
    fn action_on(self, way: &Way) -> u32 {
        let velocity = way.velocity_at(self.is_turning(1.0 * PI / 180.0));
        match action_for(velocity) {
            OWN_ACTION if self.host.mutant().is_a(Whole::Chimera) => action_of_jump(velocity),
            OWN_ACTION => Action::StandIdle as u32,
            action => action,
        }
    }

    /// `CControlDirection::is_turning`
    fn is_turning(self, eps: f32) -> bool {
        !similar(self.heading(), self.wanted_heading(), eps)
    }

    fn wanted_heading(self) -> f32 {
        self.own.wanted_heading()
    }

    /// `CheckTransition`: whether there are animations between the last one and the new one
    fn plays_between(self, from: u32, to: u32) -> bool {
        if !self.may_start(part::SEQUENCER) {
            return false;
        }
        let known = &self.own.motions.known;
        let mut from = from;
        let mut found = false;
        loop {
            let link = {
                let known = known.borrow();
                let (pose, to_pose) = (known.pose(from), known.pose(to));
                known.links.iter().find(|link| link.from.fits(from, pose) && link.to.fits(to, to_pose)).copied()
            };
            let Some(link) = link else { break };
            if !found {
                self.begin_sequence();
            }
            found = true;
            self.own.sequence.motions.borrow_mut().push(self.motion_of(link.anim, NOTHING));
            if !link.goes_on {
                break;
            }
            from = link.anim;
        }
        if found {
            self.activate(part::SEQUENCER);
        }
        found
    }

    /// `SetTurnAnimation`
    fn turn_with_motion(self) {
        let (state, own) = self.motions();
        let turn = TurnStart {
            heading: self.heading(),
            target: self.wanted_heading(),
            speed: own.velocity(state.now.get()).linear,
            pose: own.known.borrow().pose(state.now.get()),
            on_path: self.follows(&self.way()),
        };
        if let Some(side) = turns(&turn) {
            state.now.set(if side == Side::Left { Anim::StandTurnLeft } else { Anim::StandTurnRight } as u32);
        }
    }

    /// `select_animation`
    pub(in crate::mutants) fn start_motion(self, is_over: bool) {
        let state = &self.own.motion;
        let Some(orders) = self.animation(WHO).filter(|_| !state.strikes.get() || is_over) else { return };
        state.strikes.set(state.now.get() == ATTACK_MOTION);
        let mutant = self.host.mutant();
        if mutant.is_a(Whole::Poltergeist) && mutant.is_invisible.get() {
            state.now.set(Anim::Misc1 as u32);
        }
        self.play_motion(orders);
    }

    /// `play_animation`
    fn play_motion(self, orders: &Animation) {
        let (state, own) = self.motions();
        let anim = state.now.get();
        let variant = self.variant(anim, true);
        let Some(motion) = self.named(anim, variant) else { return };
        if motion == NO_MOTION {
            let name = own.known.borrow().item(anim).map(|item| item.variant(variant)).unwrap_or_default();
            self.host.complain(Trouble::NoMotion, &name);
        }
        orders.play(motion);
        orders.speed.set(own.speed.get());
        own.speed.set(-1.0);
    }

    /// `choose_variant`: most animations have several.
    fn variant(self, anim: u32, may_be_wanted: bool) -> u32 {
        let (state, own) = self.motions();
        if may_be_wanted && state.ordered.get() == anim && state.ordered_variant.get() != NOTHING {
            return state.ordered_variant.get();
        }
        let (only, count) = own.known.borrow().item(anim).map_or((0, 0), |item| (item.own_variant, item.variants));
        if only == NOTHING { self.host.number(Ask::Roll, count, 0) } else { only }
    }

    /// `get_motion_id`. Any variant: [`NOTHING`]
    pub(super) fn motion_of(self, anim: u32, variant: u32) -> Motion {
        let variant = if variant == NOTHING { self.variant(anim, false) } else { variant };
        self.named(anim, variant).unwrap_or(NO_MOTION)
    }

    // ---- how fast

    /// `SelectVelocities`: a mutant moves as fast as its animation looks, unless nobody sees it.
    fn move_with_motion(self) {
        let (state, own) = self.motions();
        let way = self.way();
        let (mut speed, mut turning) = (0.0, 0.0);
        if way.is_on_path {
            let velocity = velocity(way.velocities, way.velocity_at(self.is_turning(EPS)));
            (speed, turning) = (velocity.linear, velocity.real_angular);
        }
        let looks = own.velocity(state.now.get()).linear;
        let is_invisible = self.host.mutant().is_invisible.get();
        let stands = is_zero(looks, EPS_S);
        if is_invisible {
            self.want_velocity(speed.abs());
        } else if stands {
            self.stop();
        } else if self.brakes(looks.abs()) {
            self.slow_down();
        } else {
            self.want_velocity(looks.abs());
        }

        let faster = if is_invisible || stands { None } else { self.speeds_up() };
        if let Some((anim, speed)) = faster {
            state.now.set(anim);
            own.speed.set(speed);
        } else {
            own.speed.set(-1.0);
        }
        if let Some(orders) = self.animation(WHO) {
            orders.speed.set(own.speed.get());
        }

        let turning = if is_invisible {
            turning
        } else {
            let looks = own.velocity(state.now.get()).angular_real;
            if state.action.get() == ATTACK { looks * self.host.melee_turn_factor() } else { looks }
        };
        self.want_turn_speed(turning);
    }

    /// `accel_chain_get`: the animation for the speed it really has, and how fast that plays
    fn speeds_up(self) -> Option<(u32, f32)> {
        let (state, own) = self.motions();
        let speed = self.host.float(Ask::RealSpeed, 0);
        let best = own.known.borrow().as_fast_as(speed, state.now.get());
        match best {
            Chained::NotInChain => None,
            Chained::NoneFits => {
                self.host.complain(Trouble::NoFittingSpeed, c"");
                None
            }
            Chained::Found(anim, looks) => {
                let usual = self.host.float(Ask::MotionSpeed, self.named(anim, 0)?);
                Some((anim, play_speed(usual, speed, looks)))
            }
        }
    }

    /// `accel_check_braking`: is it about to stop?
    fn brakes(self, nominal: f32) -> bool {
        let (state, own) = self.motions();
        let will_stop = || {
            let way = self.way();
            let points = way.points;
            if !way.is_on_path || !state.brakes.get() || points.get(way.at as usize).is_none_or(|here| here.velocity == STAND) {
                return false;
            }
            let current = if own.is_braking.get() { nominal } else { self.velocity() };
            let distance = braking_distance(-2.0, nominal, current, state.acceleration(true));
            self.is_way_over(distance) || stops_within(points, way.at, distance)
        };
        let will_stop = will_stop();
        own.is_braking.set(will_stop);
        will_stop
    }

    // ---- hits

    /// `check_hit`: the animation is where it hits.
    pub(in crate::mutants) fn strike(self, motion: Motion, share: f32) {
        let Some(enemy) = self.host.enemy() else { return };
        let blow = self.own.motions.known.borrow().blow(|blow| blow.motion == motion && blow.share == share);
        self.host.act(Ask::StrikeSound, 0);
        let Some(blow) = blow else { return };
        let lands = strikes(self.host.place(), self.host.dir(), self.place_of(enemy), &blow.reach);
        if lands {
            self.host.strike(enemy, &blow);
        }
        self.host.act(Ask::NoteStrike, lands.into());
    }

    /// `FX_Play`: it is hit. `now` is the time of the mutant.
    pub(in crate::mutants) fn show_hit(self, side: u32, amount: f32, now: u32) {
        let (state, own) = self.motions();
        if own.effect_played.get().wrapping_add(EFFECT_INTERVAL) > now {
            return;
        }
        let effects = own.known.borrow().item(state.now.get()).map_or(HitFx::None, |item| item.effects);
        if let Some(name) = effects.name(side) {
            self.host.play_effect(name, clamp(amount, 0.0, 1.0), effects == HitFx::IfThere);
        }
        own.effect_played.set(now);
    }

    // ---- questions

    /// `get_animation_info`: the motion and how long it takes
    pub(in crate::mutants) fn about_motion(self, anim: u32, variant: u32) -> Option<(Motion, f32)> {
        let motion = self.named(anim, variant)?;
        Some((motion, self.host.float(Ask::MotionLength, motion)))
    }

    /// # Safety
    /// `data` is what goes with the event.
    pub(in crate::mutants) unsafe fn motions_hear(self, event: u32, data: *const c_void) {
        self.motion_goes_on(event, news(event, event::ANIMATION_SIGNAL, data));
    }

    /// `get_animation_hit_time`: when it hits first, in seconds
    pub(in crate::mutants) fn hits_after(self, anim: u32, variant: u32) -> f32 {
        const UNKNOWN: f32 = 0.5;
        let Some((motion, length)) = self.about_motion(anim, variant) else { return UNKNOWN };
        self.own.motions.known.borrow().blows.iter().find(|blow| blow.motion == motion).map_or(UNKNOWN, |blow| blow.share * length)
    }
}

impl Blow {
    /// `parse_anim_params`
    fn parse(motion: Motion, text: &[u8]) -> Blow {
        let number = |place| num::atof(item(text, place, 16)) as f32;
        let mut impulse_dir = Vec3::new(number(3), number(4), number(5));
        let mut reach = Strike { from_yaw: number(6), to_yaw: number(7), from_pitch: number(8), to_pitch: number(9), dist: number(10) };
        tidy_attack(&mut impulse_dir, &mut reach);
        Blow { motion, share: number(0), power: number(1), impulse: number(2), impulse_dir, reach }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manners_add_up_and_it_brakes_as_it_was_told_last() {
        let state = State::new();
        state.act(3, 1);
        state.act(4, 8);
        assert_eq!((state.action.get(), state.special.get()), (4, 9));
        let shown = || (state.speeds_up.get(), state.brakes.get(), state.haste.get());
        state.speed_up(1);
        assert_eq!(shown(), (true, true, 1));
        state.brake(false);
        assert_eq!(shown(), (true, false, 1));
        state.speed_up(0);
        state.coast();
        assert_eq!(shown(), (false, false, 0));
    }
}

//! What a stalker does in a smart cover: he goes from loophole to loophole, hides, looks out, fires and reloads. From
//! `smart_cover_animation_planner.cpp`, `smart_cover_animation_selector.cpp`, `smart_cover_planner_target_selector.cpp`,
//! `smart_cover_planner_target_provider.cpp`, `smart_cover_default_behaviour_planner.cpp`, `smart_cover_evaluators.cpp`,
//! `smart_cover_planner_actions.cpp` and `smart_cover_loophole_planner_actions.cpp`.
//!
//! Three planners decide. One has the animations follow each other, so that he comes to what is wanted. What that is
//! says the second one, or a script. In it is the third one, for a stalker without orders, who hides and looks out in
//! turn. The rules for all of them are in [`rules::smart_covers`](crate::rules::smart_covers), what their actions need
//! and change in [`rules::plans`](crate::rules::plans).
//!
//! Nothing is borrowed while the game is asked: it may end the stay in the cover meanwhile.

use super::himself::Himself;
use super::plans::{Action, Answer, Calls, News, Object, Planner, Stage};
use super::routes;
use super::smart_covers::{Loophole, Name, Step};
use super::states::{Property as Entry, State};
use crate::math::random::Random;
use crate::rules::plans::{operators, Act, Plan, Property};
use crate::rules::smart_covers::{self as rules, Ask};
use crate::rules::{world, Game};
use crate::stop::{if_thrown, until_thrown};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null;
use std::rc::Rc;
use std::sync::Arc;

/// The game and the stalker, for one call.
#[repr(C)]
pub struct CHost {
    ctx: *mut c_void,
    ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, name: Name, a: u32, b: u32) -> u32,
    /// `::Random`, drawn from directly.
    random: *mut Random,
    himself: *const Himself,
    /// For the way to the next loophole
    route: *const routes::CHost,
    /// The log wants to know what he does.
    is_logged: bool,
    /// Something was thrown, and nothing more is to be asked.
    thrown: Cell<i32>,
}

impl CHost {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ctx: *mut c_void, ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, name: Name, a: u32, b: u32) -> u32, random: *mut Random, himself: *const Himself, route: *const routes::CHost, is_logged: bool) -> Self {
        CHost { ctx, ask, random, himself, route, is_logged, thrown: Cell::new(0) }
    }
}

#[derive(Clone, Copy)]
struct World<'a>(&'a CHost, &'a Himself);

impl<'a> World<'a> {
    fn ask(self, what: Ask, name: Name, a: u32, b: u32) -> u32 {
        match what {
            Ask::IsLeaving => return self.route().is_leaving(self.way()).into(),
            Ask::HasStepAnimation => return self.step(false).is_some_and(|step| step.is_animated != 0).into(),
            _ => {}
        }
        if let Some(answer) = self.1.answer_in_cover(what, a, b) {
            return answer;
        }
        // SAFETY: the host is what `src/xrGame/stalker_movement_manager_smart_cover_plans.cpp` makes
        let answer = unsafe { (self.0.ask)(self.0.ctx, what, name, a, b) };
        if_thrown(self.0.thrown.get() != 0);
        answer
    }

    fn number(self, what: Ask) -> u32 {
        self.ask(what, Name::NONE, 0, 0)
    }

    fn is(self, what: Ask) -> bool {
        self.number(what) != 0
    }

    fn act(self, what: Ask) {
        self.number(what);
    }

    fn act_on(self, what: Ask, a: u32) {
        self.ask(what, Name::NONE, a, 0);
    }

    fn way(self) -> routes::Game<'a> {
        // SAFETY: as above
        unsafe { routes::Game::new(self.0.route) }
    }

    fn route(self) -> &'a routes::Route {
        &self.1.moves().visit().route
    }

    /// The next step on the way. Any, or if possible one that ends in the pose that he is to take
    fn step(self, for_target_state: bool) -> Option<&'a Step> {
        let body = for_target_state.then(|| self.1.moves().wanted().body.get());
        self.route().next_step(self.way(), body)
    }

    fn loophole(self) -> Option<&'a Loophole> {
        let now = self.1.moves().now();
        now.cover()?;
        // SAFETY: the description of the cover keeps it
        unsafe { self.1.loophole(now).as_ref() }
    }

    fn now(self) -> u32 {
        self.1.now
    }

    /// `default_behaviour`: does he decide himself what to do at the loophole?
    fn decides_himself(self) -> bool {
        if self.is(Ask::HasScript) {
            self.is(Ask::ScriptWantsDefault)
        } else {
            self.is(Ask::HasThing) || self.is(Ask::HasPlace)
        }
    }

    fn step_animation(self, for_target_state: bool) -> Name {
        self.step(for_target_state).map_or(Name::NONE, |step| step.animation)
    }

    /// For rules that the game alone answers.
    fn rule<T>(self, rule: impl FnOnce(Game<Ask>) -> T) -> T {
        rule(Game(&|what, a, b| self.ask(what, Name::NONE, a, b)))
    }
}

/// The names that scripts have for what one does at a loophole, and for what its animations show.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Names {
    pub(super) idle: Name,
    pub(super) lookout: Name,
    pub(super) fire: Name,
    pub(super) fire_no_lookout: Name,
    pub(super) reload: Name,
    pub(super) shoot: Name,
}

/// `CSightManager::animation_frame_type`: which end of an animation he aims with.
#[repr(u32)]
#[derive(Clone, Copy)]
enum End {
    First = 1,
    Last = 2,
}

/// `CSightManager::aiming_type`: what he aims with.
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Aim {
    Weapon = 1,
    Head = 2,
}

/// He begins or stops to look out or to fire.
struct Turn {
    from: Name,
    to: Name,
    /// For what he is ready then: `eWorldPropertyReadyTo*`
    ready: Property,
    aim: Aim,
    /// He comes out of the cover. Going back he does not look around.
    is_out: bool,
}

/// Something that he can do at loopholes, `smart_cover::action_base`
struct Deed {
    act: Act,
    /// For the planner
    action: Action,
    random: Cell<Random>,
    animation: Cell<Name>,
    is_firing: Cell<bool>,
}

/// A choice of what to do, `target_provider`
struct Choice {
    act: Act,
    action: Action,
    started: Cell<u32>,
    lasts: Cell<u32>,
}

impl Choice {
    /// `CActionBase::completed`
    fn is_time_up(&self, now: u32) -> bool {
        self.started.get().wrapping_add(self.lasts.get()) <= now
    }
}

/// Who hides and looks out in turn: `m_idle_*`, `m_lookout_*`
#[derive(Clone, Copy, Default)]
struct Phase {
    /// How long it may last, in seconds, as scripts say it.
    least: f32,
    most: f32,
    /// Since when it goes on.
    since: u32,
    /// How long it lasts now, in milliseconds.
    interval: u32,
}

pub(crate) const IDLE: usize = 0;
pub(crate) const LOOKOUT: usize = 1;

/// Everything that a stalker decides in smart covers.
pub struct CoverPlans {
    names: Names,
    /// Who the planners ask, while they do something.
    host: Cell<*const CHost>,

    /// `animation_planner`
    planner: Planner,
    deeds: RefCell<Vec<Rc<Deed>>>,
    /// For what he is ready now: one of `eWorldPropertyReadyTo*`
    ready: Cell<Property>,
    hit_time: Cell<u32>,
    head_speed: Cell<f32>,
    random: Cell<Random>,

    /// `target_selector`
    chooser: Planner,
    choices: RefCell<Vec<Rc<Choice>>>,
    has_looked_out: Cell<bool>,
    has_fired_enough: Cell<bool>,
    chooser_random: Cell<Random>,

    /// `default_behaviour_planner`
    routine: Planner,
    routine_choices: RefCell<Vec<Rc<Choice>>>,
    phases: Cell<[Phase; 2]>,
    is_hiding: Cell<bool>,

    /// `animation_selector`
    animation: Cell<Name>,
    /// Until where the marks of the animation were looked at.
    marks_time: Cell<f32>,
    is_first: Cell<bool>,
    has_ended: Cell<bool>,
}

/// Properties of the first planner with no evaluator of their own are what is wanted of him: never true, so that he goes
/// on with what leads there.
const FACTS: &[Property] = {
    use Property::*;
    &[
        SmartCoverEntered, SmartCoverActual, ReadyToKill, LookedOut, LoopholeActual, ExitSmartCover, LoopholeIdle, LoopholeFire,
        LoopholeFireNoLookout, ReadyToIdle, ReadyToLookout, ReadyToFire, ReadyToFireNoLookout, LoopholeExitable,
        LoopholeCanExitWithAnimation,
    ]
};

const CHOOSER_FACTS: &[Property] = {
    use Property::*;
    &[
        LookedOut, LoopholeTooMuchTimeFiring, LoopholeLastHitWasLongAgo, LoopholeCanLookout, LoopholeCanFire, LoopholeCanFireNoLookout,
        LoopholeUseDefaultBehaviour, LoopholeCanFireAtEnemy, PlannerHasTarget,
    ]
};

const ROUTINE_FACTS: &[Property] = {
    use Property::*;
    &[PlannerHasTarget, LoopholeCanStayIdle, LoopholeCanLookout, ReadyToLookout, ReadyToIdle]
};

const DEEDS: &[Act] = {
    use Act::*;
    &[
        ChangeLoophole, GoToLoophole, ExitSmartCover, SmartCoverExit, SmartCoverIdle, SmartCoverLookout, SmartCoverFire,
        SmartCoverReload, SmartCoverFireNoLookout, SmartCoverIdle2Lookout, SmartCoverLookout2Idle, SmartCoverIdle2Fire,
        SmartCoverFire2Idle, SmartCoverIdle2FireNoLookout, SmartCoverFireNoLookout2Idle,
    ]
};

const CHOICES: &[Act] = {
    use Act::*;
    &[LoopholeTargetIdle, LoopholeTargetLookout, LoopholeTargetFire, LoopholeTargetFireNoLookout, LoopholeTargetDefaultBehaviour]
};

const ROUTINE_CHOICES: &[Act] = &[Act::LoopholeTargetIdle, Act::LoopholeTargetLookout];

/// How long he hides after he has fired enough, and after a hit.
const REST: u32 = 1000;
const HIT_REST: u32 = 16_000;

/// The only property that is wanted.
fn only(property: Property) -> Arc<State> {
    let mut state = State::default();
    state.add(Entry { id: property as u32, value: true });
    Arc::new(state)
}

/// Gives a planner its facts and what can be done. The actions stay as long as the planner: they are in an `Rc` that is
/// kept with it.
fn fill(planner: &Planner, plan: Plan, facts: &[Property], acts: &[Act], mut take: impl FnMut(Act, Action) -> *const Action) {
    for &fact in facts {
        planner.add_evaluator(fact as u32, fact as usize as Object);
    }
    for &act in acts {
        let Some(operator) = operators(plan).iter().find(|operator| operator.id == act as u32) else { continue };
        let action = Action::with_weight(1);
        for (list, changes) in [(operator.needs, false), (operator.gives, true)] {
            let mut side = action.side(changes).borrow_mut();
            let side = Arc::make_mut(&mut side);
            list.iter().for_each(|&(id, value)| side.add(Entry { id, value }));
        }
        // SAFETY: as said above
        unsafe { planner.add_action(act as u32, act as usize as Object, take(act, action), false) };
    }
}

fn with<T: Copy, R>(cell: &Cell<T>, work: impl FnOnce(&mut T) -> R) -> R {
    let mut value = cell.get();
    let result = work(&mut value);
    cell.set(value);
    result
}

/// Goes on with an exception of the game.
fn go_on(answer: Answer<()>) {
    if_thrown(answer.is_err());
}

impl CoverPlans {
    /// `chooser_random`: goes on through all that a stalker lives through.
    pub(super) fn new(names: Names) -> Box<Self> {
        let mut place = Box::<Self>::new_uninit();
        let me = place.as_mut_ptr().cast();
        let planner = |evaluate, carry_out| Planner::new(me, Calls { evaluate, weight, carry_out, may_switch, tell }, false);
        place.write(CoverPlans {
            names,
            host: Cell::new(null()),
            planner: planner(is, act),
            deeds: RefCell::default(),
            ready: Cell::new(Property::ReadyToIdle),
            hit_time: Cell::new(0),
            head_speed: Cell::new(f32::MAX),
            random: Cell::default(),
            chooser: planner(is_for_chooser, choose),
            choices: RefCell::default(),
            has_looked_out: Cell::new(false),
            has_fired_enough: Cell::new(false),
            chooser_random: Cell::default(),
            routine: planner(is_for_routine, choose_routine),
            routine_choices: RefCell::default(),
            phases: Cell::default(),
            is_hiding: Cell::new(true),
            animation: Cell::new(Name::NONE),
            marks_time: Cell::new(f32::MAX),
            is_first: Cell::new(true),
            has_ended: Cell::new(false),
        });
        // SAFETY: it has just been written
        let plans = unsafe { place.assume_init() };
        plans.fill();
        plans
    }

    fn fill(&self) {
        fill(&self.planner, Plan::SmartCover, FACTS, DEEDS, |act, action| {
            let deed = Rc::new(Deed { act, action, random: Cell::default(), animation: Cell::new(Name::NONE), is_firing: Cell::new(false) });
            self.deeds.borrow_mut().push(deed.clone());
            &raw const deed.action
        });
        for (planner, plan, facts, acts, choices) in [
            (&self.chooser, Plan::SmartCoverTarget, CHOOSER_FACTS, CHOICES, &self.choices),
            (&self.routine, Plan::SmartCoverDefault, ROUTINE_FACTS, ROUTINE_CHOICES, &self.routine_choices),
        ] {
            fill(planner, plan, facts, acts, |act, action| {
                let choice = Rc::new(Choice { act, action, started: Cell::new(0), lasts: Cell::new(0) });
                choices.borrow_mut().push(choice.clone());
                &raw const choice.action
            });
        }
    }

    /// `reinit`: he starts anew.
    fn reset(&self) {
        self.planner.setup();
        self.ready.set(Property::ReadyToIdle);
        self.hit_time.set(0);
        self.head_speed.set(f32::MAX);
        self.random.set(Random::default());
        for deed in self.deeds.borrow().iter() {
            deed.random.set(Random::default());
            deed.animation.set(Name::NONE);
            deed.is_firing.set(false);
        }
        self.phases.set(Default::default());
        self.is_hiding.set(true);
        self.animation.set(Name::NONE);
        self.marks_time.set(f32::MAX);
        self.is_first.set(true);
        self.has_ended.set(false);

        self.chooser.setup();
        self.has_looked_out.set(with(&self.chooser_random, Random::rand_f) <= 0.7);
        self.has_fired_enough.set(false);
        for choice in self.choices.borrow().iter() {
            choice.lasts.set(if choice.act == Act::LoopholeTargetIdle { REST } else { 0 });
        }
        self.routine.setup();
        self.renew(LOOKOUT);
        self.renew(IDLE);
        self.routine.set_target(only(Property::PlannerHasTarget));
        self.chooser.set_target(only(Property::PlannerHasTarget));
    }

    /// Finds out how long it lasts the next time.
    fn renew(&self, which: usize) -> u32 {
        let phase = self.phases.get()[which];
        let interval = with(&self.random, |random| rules::interval(phase.least, phase.most, random));
        with(&self.phases, |phases| phases[which].interval = interval);
        interval
    }

    /// Has the planners ask this game.
    fn play(&self, w: World, work: impl FnOnce()) {
        /// Puts back who was asked before, also if the game throws.
        struct Before<'p>(&'p CoverPlans, *const CHost);
        impl Drop for Before<'_> {
            fn drop(&mut self) {
                self.0.host.set(self.1);
            }
        }
        let _before = Before(self, self.host.replace(w.0));
        work();
    }

    // ---- the stay in a cover ----

    /// `animation_selector::initialize`: he is in a cover from now on.
    fn begin(&self, w: World) {
        w.act_on(Ask::ListenToHits, 1);
        self.head_speed.set(f32::from_bits(w.number(Ask::HeadSpeed)));
        self.ready.set(Property::ReadyToIdle);
        if self.planner.target.borrow().list().is_empty() {
            self.want(Property::LookedOut);
        }
        // Before the bones are asked for the animation that they turn with
        self.has_ended.set(true);
        w.act(Ask::UpdateAnimations);
        self.is_first.set(true);
    }

    fn end(&self, w: World) {
        if !self.planner.is_running.get() {
            return;
        }
        self.play(w, || {
            go_on(self.planner.finalize());
            if self.chooser.is_running.get() {
                go_on(self.chooser.finalize());
            }
        });
        w.act_on(Ask::SetHeadSpeed, self.head_speed.get().to_bits());
        w.act_on(Ask::ListenToHits, 0);
    }

    /// `animation_planner::target`
    pub(crate) fn want(&self, property: Property) {
        self.planner.set_target(only(property));
    }

    /// The shortest or longest time in seconds that he hides or looks out
    pub(crate) fn time(&self, phase: usize, most: bool) -> f32 {
        let phase = self.phases.get()[phase];
        if most { phase.most } else { phase.least }
    }

    pub(crate) fn set_time(&self, phase: usize, most: bool, time: f32) {
        with(&self.phases, |phases| {
            let phase = &mut phases[phase];
            *(if most { &mut phase.most } else { &mut phase.least }) = time;
        });
    }

    /// `target_selector::update`
    fn choose(&self, w: World) {
        self.play(w, || go_on(self.chooser.update()));
        w.act(Ask::CallScript);
    }

    // ---- the animations ----

    fn is_animated(&self, w: World) -> bool {
        match self.doing().map(|deed| deed.act) {
            Some(Act::GoToLoophole) => false,
            Some(Act::ExitSmartCover) => w.is(Ask::HasStepAnimation),
            _ => true,
        }
    }

    /// `animation_selector::select_animation`: the animation that he plays now. None if he just walks.
    fn select(&self, w: World) -> Name {
        let is_planned = || self.planner.is_running.get().into();
        let game = |what: Ask, a: u32, b: u32| -> u32 {
            match what {
                Ask::IsPlanned => return is_planned(),
                Ask::EndAction => self.on_animation_end(w),
                Ask::SetEnded => self.has_ended.set(false),
                Ask::SetTime => self.marks_time.set(f32::from_bits(a)),
                Ask::Time => return self.marks_time.get().to_bits(),
                Ask::UpdatePlan => self.play(w, || go_on(self.planner.update())),
                Ask::TellNoMark => self.on_mark(false, w),
                Ask::TellMark => self.on_mark(true, w),
                Ask::IsActionAnimated => return self.is_animated(w).into(),
                Ask::SelectAnimation => self.select_animation(w),
                Ask::IsFirst => return self.is_first.get().into(),
                Ask::SetNotFirst => self.is_first.set(false),
                _ => return w.ask(what, self.animation.get(), a, b),
            }
            0
        };
        if self.has_ended.get() {
            if !rules::next_animation(Game(&game)) {
                return Name::NONE;
            }
        } else {
            rules::follow_marks(Game(&game));
        }
        self.animation.get()
    }

    /// `modify_animation`
    fn speed(&self, speed: f32, left: f32, w: World) -> f32 {
        let is_reloading = || self.planner.is_running.get() && self.planner.action.get() == Act::SmartCoverReload as u32;
        rules::animation_speed(
            speed,
            left,
            Game(&|what, a, b| if what == Ask::IsReloading { is_reloading().into() } else { w.ask(what, Name::NONE, a, b) }),
        )
    }

    // ---- what he does ----

    fn deed(&self, id: u32) -> Option<Rc<Deed>> {
        self.deeds.borrow().iter().find(|deed| deed.act as u32 == id).cloned()
    }

    /// `current_operator`
    fn doing(&self) -> Option<Rc<Deed>> {
        self.deed(self.planner.action.get())
    }

    /// The act at a loophole that belongs to a deed, `m_action_id`
    fn act_of(&self, act: Act) -> Name {
        match act {
            Act::SmartCoverLookout => self.names.lookout,
            Act::SmartCoverFire => self.names.fire,
            Act::SmartCoverFireNoLookout => self.names.fire_no_lookout,
            Act::SmartCoverReload => self.names.reload,
            _ => self.names.idle,
        }
    }

    fn turn(&self, act: Act) -> Option<Turn> {
        let Names { idle, lookout, fire, fire_no_lookout, .. } = self.names;
        let (out, ready, aim, is_out) = match act {
            Act::SmartCoverIdle2Lookout => (lookout, Property::ReadyToLookout, Aim::Head, true),
            Act::SmartCoverIdle2Fire => (fire, Property::ReadyToFire, Aim::Weapon, true),
            Act::SmartCoverIdle2FireNoLookout => (fire_no_lookout, Property::ReadyToFireNoLookout, Aim::Weapon, true),
            Act::SmartCoverLookout2Idle => (lookout, Property::ReadyToIdle, Aim::Head, false),
            Act::SmartCoverFire2Idle => (fire, Property::ReadyToIdle, Aim::Weapon, false),
            Act::SmartCoverFireNoLookout2Idle => (fire_no_lookout, Property::ReadyToIdle, Aim::Weapon, false),
            _ => return None,
        };
        let (from, to) = if is_out { (idle, out) } else { (out, idle) };
        Some(Turn { from, to, ready, aim, is_out })
    }

    /// `action_animation`: any of those that show this.
    fn choose_animation(&self, deed: &Deed, shows: Name, w: World) {
        let animation = w.loophole().and_then(|l| with(&deed.random, |random| l.animation(self.act_of(deed.act), shows, random)));
        deed.animation.set(animation.copied().unwrap_or(Name::NONE));
    }

    fn begin_deed(&self, deed: &Deed, w: World) {
        use Act::*;
        w.act(Ask::BeginAct);
        let aim = |end: End, aim: Aim| w.ask(Ask::AimBones, deed.animation.get(), end as u32, aim as u32);
        if let Some(turn) = self.turn(deed.act) {
            let animation = w.loophole().and_then(|l| with(&deed.random, |random| l.change(turn.from, turn.to, random)));
            deed.animation.set(animation.copied().unwrap_or(Name::NONE));
            w.act_on(Ask::BlendBones, turn.is_out.into());
            aim(if turn.is_out { End::Last } else { End::First }, turn.aim);
            w.rule(|game| rules::look(true, game));
            if !turn.is_out {
                w.act(Ask::CloseEyes);
            }
            return;
        }
        match deed.act {
            ChangeLoophole | SmartCoverExit => return w.act(Ask::CloseEyes),
            GoToLoophole => return w.rule(rules::begin_run),
            ExitSmartCover => return w.rule(rules::begin_exit),
            _ => self.choose_animation(deed, self.names.idle, w),
        }
        match deed.act {
            SmartCoverLookout => {
                aim(End::First, Aim::Head);
            }
            SmartCoverFire | SmartCoverFireNoLookout => {
                deed.is_firing.set(true);
                aim(End::First, Aim::Weapon);
            }
            _ => w.act(Ask::LookAlongAnimation),
        }
    }

    fn do_deed(&self, deed: &Deed, w: World) {
        match deed.act {
            Act::ExitSmartCover => w.rule(rules::exit),
            Act::SmartCoverLookout => w.rule(|game| rules::look(false, game)),
            Act::SmartCoverFire | Act::SmartCoverFireNoLookout => {
                let is_firing = w.rule(|game| rules::is_shooting(deed.is_firing.get(), game));
                deed.is_firing.set(is_firing);
                self.choose_animation(deed, if is_firing { self.names.shoot } else { self.names.idle }, w);
                w.rule(|game| rules::look(false, game));
            }
            _ => (),
        }
    }

    fn end_deed(&self, deed: &Deed, w: World) {
        use Act::*;
        if let Some(turn) = self.turn(deed.act) {
            w.act(Ask::AimNoBones);
            w.act(Ask::FreeBones);
            if !turn.is_out {
                w.act(Ask::OpenEyes);
            }
        }
        match deed.act {
            GoToLoophole => w.act(Ask::StopBetween),
            SmartCoverLookout | SmartCoverFire | SmartCoverFireNoLookout => w.act(Ask::AimNoBones),
            _ => (),
        }
        w.act(Ask::EndAct);
        if matches!(deed.act, ChangeLoophole | SmartCoverExit) {
            w.act(Ask::OpenEyes);
        }
    }

    /// `on_animation_end`
    fn on_animation_end(&self, w: World) {
        let Some(deed) = self.doing() else { return };
        match deed.act {
            Act::ChangeLoophole | Act::SmartCoverExit => w.act(Ask::NextLoophole),
            Act::ExitSmartCover => w.rule(rules::end_exit),
            Act::SmartCoverFire | Act::SmartCoverFireNoLookout => deed.is_firing.set(!deed.is_firing.get()),
            act => {
                if let Some(turn) = self.turn(act) {
                    self.ready.set(turn.ready);
                }
            }
        }
    }

    /// `on_mark` and `on_no_mark`: is this the moment of the animation to fire?
    fn on_mark(&self, is_mark: bool, w: World) {
        if !self.doing().is_some_and(|deed| matches!(deed.act, Act::SmartCoverFire | Act::SmartCoverFireNoLookout)) {
            return;
        }
        if is_mark {
            w.act(Ask::Shoot);
        } else if w.is(Ask::CanFireHere) {
            w.act(Ask::HoldFire);
        }
    }

    /// `select_animation` of the actions
    fn select_animation(&self, w: World) {
        let Some(deed) = self.doing() else { return };
        self.animation.set(match deed.act {
            Act::ChangeLoophole | Act::SmartCoverExit => {
                let is_leaving = w.is(Ask::IsLeaving);
                w.step_animation(is_leaving)
            }
            Act::ExitSmartCover => w.step_animation(false),
            act => {
                if act == Act::SmartCoverReload {
                    w.act(Ask::AimToReload);
                }
                deed.animation.get()
            }
        });
    }

    // ---- what is so ----

    fn is(&self, fact: u32, w: World) -> bool {
        const fn number(property: Property) -> u32 {
            property as u32
        }
        const ENTERED: u32 = number(Property::SmartCoverEntered);
        const ACTUAL: u32 = number(Property::SmartCoverActual);
        const READY_TO_KILL: u32 = number(Property::ReadyToKill);
        const AT_LOOPHOLE: u32 = number(Property::LoopholeActual);
        const EXITABLE: u32 = number(Property::LoopholeExitable);
        const ANIMATED: u32 = number(Property::LoopholeCanExitWithAnimation);
        let is_there = || w.is(Ask::IsCoverThere) && w.is(Ask::IsAtLoophole);
        match fact {
            ENTERED => w.is(Ask::IsInCover),
            ACTUAL => w.is(Ask::IsCoverThere),
            READY_TO_KILL => self.is_ready(w),
            AT_LOOPHOLE => is_there(),
            EXITABLE => w.loophole().is_some_and(|loophole| loophole.can_leave),
            ANIMATED => !is_there() && w.is(Ask::HasStepAnimation),
            // Never so for what is wanted
            _ => fact == self.ready.get() as u32,
        }
    }

    /// Is he ready to kill? In a cover that is only for hiding he need not be.
    fn is_ready(&self, w: World) -> bool {
        const LEAST_AMMO: u32 = 6;
        let of_best = |what: Ask| w.ask(what, Name::NONE, 1, 0);
        let game = |what: world::Ask, _, _| -> u32 {
            match what {
                world::Ask::IsReadyToKill => w.number(Ask::IsReadyToKill),
                world::Ask::HasWeapon => of_best(Ask::HasWeapon),
                world::Ask::Ammo => of_best(Ask::AmmoLeft),
                world::Ask::MagazineSize => of_best(Ask::MagazineSize),
                _ => w.number(Ask::IsWeaponReloading),
            }
        };
        (w.is(Ask::IsInCover) && !w.is(Ask::CanFireHere)) || world::is_ready_to_kill(LEAST_AMMO, Game(&game))
    }

    fn can(&self, act: Name, w: World) -> bool {
        w.loophole().is_some_and(|loophole| loophole.has(act))
    }

    fn is_for_chooser(&self, fact: u32, w: World) -> bool {
        const FACTS: &[Property] = CHOOSER_FACTS;
        let Some(&fact) = FACTS.iter().find(|known| **known as u32 == fact) else { return false };
        match fact {
            Property::LookedOut => self.has_looked_out.get(),
            Property::LoopholeTooMuchTimeFiring => self.has_fired_enough.get(),
            Property::LoopholeLastHitWasLongAgo => self.hit_time.get().wrapping_add(HIT_REST) < w.now(),
            Property::LoopholeCanLookout => self.can(self.names.lookout, w),
            Property::LoopholeCanFire => self.can(self.names.fire, w),
            Property::LoopholeCanFireNoLookout => self.can(self.names.fire_no_lookout, w),
            Property::LoopholeUseDefaultBehaviour => w.decides_himself() || w.is(Ask::FightsHere),
            Property::LoopholeCanFireAtEnemy => world::can_fire_from_smart_cover(Game(&|what, _, _| {
                match what {
                    world::Ask::HasOrders => !w.decides_himself(),
                    world::Ask::HasFirePosition => w.is(Ask::HasPlace),
                    _ => w.is(Ask::SeesEnemyFromHere),
                }
                .into()
            })),
            _ => false,
        }
    }

    fn is_for_routine(&self, fact: u32, w: World) -> bool {
        let Some(&fact) = ROUTINE_FACTS.iter().find(|known| **known as u32 == fact) else { return false };
        match fact {
            Property::LoopholeCanStayIdle => self.can(self.names.idle, w),
            Property::LoopholeCanLookout => self.can(self.names.lookout, w),
            Property::ReadyToIdle => self.goes_on(IDLE, w),
            Property::ReadyToLookout => self.goes_on(LOOKOUT, w),
            _ => false,
        }
    }

    /// Does he go on to hide, or to look out? Otherwise the other begins.
    fn goes_on(&self, which: usize, w: World) -> bool {
        let Phase { since, mut interval, .. } = self.phases.get()[which];
        let game = |what: world::Ask, a: u32, _| -> u32 {
            match what {
                world::Ask::IsIdle => return self.is_hiding.get().into(),
                world::Ask::SetIdle => self.is_hiding.set(a != 0),
                world::Ask::Since => return since,
                world::Ask::BeginOther => with(&self.phases, |phases| phases[1 - which].since = w.now()),
                world::Ask::NewInterval => return self.renew(which),
                _ => (),
            }
            0
        };
        world::goes_on(which == IDLE, &mut interval, w.now(), Game(&game))
    }

    // ---- what he wants to do ----

    fn carry_out_choice(&self, choice: &Choice, stage: Stage, w: World) {
        match (stage, choice.act) {
            (Stage::End, Act::LoopholeTargetDefaultBehaviour) => go_on(self.routine.finalize()),
            (Stage::End, _) => (),
            (Stage::Begin, act) => self.begin_choice(choice, act, w),
            (Stage::Go, Act::LoopholeTargetDefaultBehaviour) => go_on(self.routine.update()),
            (Stage::Go, Act::LoopholeTargetIdle) if choice.is_time_up(w.now()) => self.has_fired_enough.set(false),
            (Stage::Go, Act::LoopholeTargetFire) => {
                let game = |what: Ask, a: u32, b: u32| -> u32 {
                    if what == Ask::IsTimeUp { choice.is_time_up(w.now()).into() } else { w.ask(what, Name::NONE, a, b) }
                };
                if rules::has_fired_enough(choice.lasts.get(), Game(&game)) {
                    self.has_fired_enough.set(true);
                }
            }
            _ => (),
        }
    }

    fn begin_choice(&self, choice: &Choice, act: Act, w: World) {
        if act == Act::LoopholeTargetFire {
            let enemies = w.number(Ask::EnemyCount);
            // SAFETY: the engine's generator, which nobody else uses in this call
            choice.lasts.set(rules::fire_time(enemies, unsafe { &mut *w.0.random }));
        }
        choice.started.set(w.now());
        self.want(match act {
            Act::LoopholeTargetIdle => Property::LoopholeIdle,
            Act::LoopholeTargetLookout => Property::LookedOut,
            Act::LoopholeTargetFire => Property::LoopholeFire,
            Act::LoopholeTargetFireNoLookout => Property::LoopholeFireNoLookout,
            _ => return,
        });
        match act {
            Act::LoopholeTargetLookout => self.has_looked_out.set(true),
            Act::LoopholeTargetFireNoLookout => self.has_looked_out.set(false),
            _ => (),
        }
    }
}

// ---- what the planners ask ----

/// Answers a planner, or -1 if the game threw something.
fn answer(me: Object, work: impl FnOnce(&CoverPlans, World) -> i32) -> i32 {
    // SAFETY: `me` are the plans that own the planner, which only asks within `play`
    let (plans, w) = unsafe {
        let plans = &*me.cast::<CoverPlans>();
        let host = &*plans.host.get();
        (plans, World(host, &*host.himself))
    };
    let mut answer = -1;
    until_thrown(|| answer = work(plans, w));
    answer
}

fn log(act: Act, stage: Stage, w: World) {
    if w.0.is_logged && stage != Stage::End {
        w.ask(Ask::LogAct, Name::NONE, act as u32, (stage == Stage::Go).into());
    }
}

extern "C" fn is(me: Object, fact: Object) -> i32 {
    answer(me, |plans, w| plans.is(fact as usize as u32, w).into())
}

extern "C" fn is_for_chooser(me: Object, fact: Object) -> i32 {
    answer(me, |plans, w| plans.is_for_chooser(fact as usize as u32, w).into())
}

extern "C" fn is_for_routine(me: Object, fact: Object) -> i32 {
    answer(me, |plans, w| plans.is_for_routine(fact as usize as u32, w).into())
}

extern "C" fn act(me: Object, action: Object, stage: Stage) -> i32 {
    answer(me, |plans, w| {
        if let Some(deed) = plans.deed(action as usize as u32) {
            log(deed.act, stage, w);
            match stage {
                Stage::Begin => plans.begin_deed(&deed, w),
                Stage::Go => plans.do_deed(&deed, w),
                Stage::End => plans.end_deed(&deed, w),
            }
        }
        0
    })
}

fn carry_out_one_of(me: Object, action: Object, stage: Stage, list: fn(&CoverPlans) -> &RefCell<Vec<Rc<Choice>>>) -> i32 {
    answer(me, |plans, w| {
        let choice = list(plans).borrow().iter().find(|choice| choice.act as u32 == action as usize as u32).cloned();
        if let Some(choice) = choice {
            log(choice.act, stage, w);
            plans.carry_out_choice(&choice, stage, w);
        }
        0
    })
}

extern "C" fn choose(me: Object, action: Object, stage: Stage) -> i32 {
    carry_out_one_of(me, action, stage, |plans| &plans.choices)
}

extern "C" fn choose_routine(me: Object, action: Object, stage: Stage) -> i32 {
    carry_out_one_of(me, action, stage, |plans| &plans.routine_choices)
}

/// None of the actions weighs itself.
extern "C" fn weight(_: Object, _: Object, _: *const *const State, _: *const *const State) -> i32 {
    1
}

extern "C" fn may_switch(_: Object, _: u32, _: u32) -> i32 {
    1
}

extern "C" fn tell(me: Object, news: News, id: u32) {
    answer(me, |_, w| w.ask(Ask::Tell, Name::NONE, id, news as u32) as i32);
}

/// The C interface, declared in `src/xrGame/xr_rs_stalker_covers.h`.
pub(super) mod ffi {
    use super::*;

    /// With the game, until it throws.
    unsafe fn play(host: *const CHost, work: impl FnOnce(World)) {
        until_thrown(|| work(World(&*host, &*(*host).himself)));
    }

    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($plans:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
            $(#[$doc])*
            /// # Safety
            /// The plans are from `xr_rs_smart_plans_new`, and every pointer is good for the call.
            #[no_mangle]
            pub unsafe extern "C" fn $name($plans: &CoverPlans $(, $arg: $type)*) $(-> $result)? $body
        )*};
    }

    entries! {
        fn xr_rs_smart_plans_reset(plans) { plans.reset() }
        fn xr_rs_smart_plans_begin(plans, host: *const CHost) { play(host, |w| plans.begin(w)) }
        fn xr_rs_smart_plans_end(plans, host: *const CHost) { play(host, |w| plans.end(w)) }
        /// He decides what to do at the loophole.
        fn xr_rs_smart_plans_choose(plans, host: *const CHost) { play(host, |w| plans.choose(w)) }
        // The next three and the one after them are only for the rigs in oracle, scripts ask the plans themselves.
        /// The name of the animation that he plays now. Null if he just walks.
        fn xr_rs_smart_plans_animation(plans, host: *const CHost) -> Name {
            let mut animation = Name::NONE;
            play(host, |w| animation = plans.select(w));
            animation
        }
        /// Goes on without waiting for the end of an animation.
        fn xr_rs_smart_plans_update(plans, host: *const CHost) {
            play(host, |w| plans.play(w, || go_on(plans.planner.update())));
        }
        fn xr_rs_smart_plans_animation_ends(plans) { plans.has_ended.set(true) }
        /// How fast the animation plays. `speed`: its own. `left`: how long it goes on.
        fn xr_rs_smart_plans_speed(plans, speed: f32, left: f32, host: *const CHost) -> f32 {
            let mut result = speed;
            play(host, |w| result = plans.speed(speed, left, w));
            result
        }
        fn xr_rs_smart_plans_hit(plans, now: u32) { plans.hit_time.set(now) }
    }
}

/// `eWorldOperatorChangeLoophole` and those after it, for the log
pub(super) fn name_of_act(act: u32) -> &'static str {
    const NAMES: [(Act, &str); 20] = [
        (Act::ChangeLoophole, "change loophole"),
        (Act::GoToLoophole, "non-animated change loophole"),
        (Act::ExitSmartCover, "exit cover"),
        (Act::SmartCoverExit, "animated exit"),
        (Act::SmartCoverIdle, "idle"),
        (Act::SmartCoverLookout, "lookout"),
        (Act::SmartCoverFire, "fire"),
        (Act::SmartCoverReload, "reload"),
        (Act::SmartCoverFireNoLookout, "fire_no_lookout"),
        (Act::SmartCoverIdle2Lookout, "idle_2_lookout"),
        (Act::SmartCoverLookout2Idle, "lookout_2_idle"),
        (Act::SmartCoverIdle2Fire, "idle_2_fire"),
        (Act::SmartCoverFire2Idle, "fire_2_idle"),
        (Act::SmartCoverIdle2FireNoLookout, "idle_2_fire_no_lookout"),
        (Act::SmartCoverFireNoLookout2Idle, "fire_no_lookout_2_idle"),
        (Act::LoopholeTargetIdle, "idle"),
        (Act::LoopholeTargetLookout, "lookout"),
        (Act::LoopholeTargetFire, "fire"),
        (Act::LoopholeTargetFireNoLookout, "fire_no_lookout"),
        (Act::LoopholeTargetDefaultBehaviour, "default_behaviour"),
    ];
    NAMES.iter().find(|&&(known, _)| known as u32 == act).map_or("<none>", |&(_, name)| name)
}

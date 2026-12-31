//! Planners, actions and evaluators as objects: `CActionPlanner`, `CActionBase` and `CPropertyEvaluator` with all that was derived from them,
//! for scripts and for stalkers. From `action_planner*.h`, `action_base*.h`, `property_evaluator*.h`, `stalker_planner.cpp`, `stalker_plan.cpp`,
//! `stalker_combat_planner.cpp`, `stalker_base_action.cpp` and `stalker_property_evaluators.cpp` in `src/xrGame`, by Dmitriy Iassenev.
//!
//! Which plan comes out is in [`plans`](super::plans). What a stalker's planner is made of and what his actions do is in
//! [`rules::stalker`](crate::rules::stalker), which asks the game about him through [`deeds`](super::deeds).
//!
//! A script may have replaced any function here (`setup`, `initialize`, `execute`, `finalize`, `weight`, `evaluate`, `update`). Then the engine
//! has the script do it, and the script may ask for what the engine does itself: the functions `..._itself`.

use super::deeds;
use super::plans::{Action as Rules, Answer, Calls, News, Object, Planner as PlanRules, Stage};
use super::states::{State, Storage};
use crate::math::Vec3;
use crate::net_packet::NetPacket;
use crate::rules::plans::{operator, Plan, Property};
use crate::rules::stalker::makeup::{self, PlanMoment, AMBUSH};
use crate::rules::stalker::{Deed, Stage as DeedStage};
use crate::rules::world::Question;
use crate::scripts::bind::offer::{known, Pointer};
use crate::scripts::bind::whole::Given;
use crate::scripts::calls::{Function, Script, Scripted};
use crate::scripts::goals::{Memory, World};
use crate::scripts::readers::{self, Reader};
use crate::scripts::records::GameObject;
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use core::mem::offset_of;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering};
use std::borrow::Cow;

/// `CAI_Stalker`
pub type Stalker = *mut c_void;

/// What an action of a stalker keeps from one stage to the next
#[derive(Clone, Copy)]
pub struct Room {
    /// What the rules remember
    pub(super) note: u32,
    /// The state of random numbers of its own, for how he looks out
    pub(super) random: u32,
    /// The last cover that scripts were told of
    pub(super) told_cover: *const c_void,
}

/// What it takes from the rest of the engine, for the tests
pub struct Doors {
    now: fn() -> u32,
    /// How long he waits in an ambush at least, a setting of the console
    ambush: fn() -> u32,
    npc: unsafe fn(Stalker) -> *mut GameObject,
    /// He stops what scripts had him show. At the beginning of something new he may look for covers again as he likes.
    end_script_animations: unsafe fn(Stalker, begins: bool),
    decide: unsafe fn(Stalker, Deed, DeedStage, &Cell<Room>, &Action, above: *const Storage),
    says: unsafe fn(Stalker, Question, number: u32, cover_from: &Cell<Vec3>, notes: *const Storage) -> bool,
    plan: unsafe fn(Stalker, Plan, PlanMoment, is_loaded: bool, notes: *const Storage, above: *const Storage),
}

static GAME: Doors = Doors {
    // SAFETY: see [`open`], and he has the planners that ask.
    now: || unsafe { *CLOCK.load(Ordering::Acquire).as_ref().expect("nobody can think yet") },
    ambush: || crate::game_settings::ENEMY_INERTIA_TIME_SEARCH.get(),
    npc: |him| unsafe { deeds::face(him) },
    end_script_animations: |him, begins| unsafe {
        let him = deeds::parts(him);
        super::animations::ffi::xr_rs_stalker_animations_drop_scripts(him.animations);
        if begins {
            him.brain.affects_cover.set(false);
        }
    },
    decide: |him, deed, stage, room, action, above| unsafe { deeds::parts(him).decide(deed, stage, room, action, above) },
    says: |him, question, number, cover_from, notes| unsafe { deeds::parts(him).says(question, number, cover_from, notes) },
    plan: |him, plan, moment, is_loaded, notes, above| unsafe { deeds::parts(him).plan(plan, moment, is_loaded, notes, above) },
};

#[cfg(test)]
thread_local! {
    static DOORS: Cell<&'static Doors> = const { Cell::new(&GAME) };
}

/// `Device.dwTimeGlobal`
static CLOCK: AtomicPtr<u32> = AtomicPtr::new(null_mut());

/// # Safety
/// Before any other thing here, and `clock` stays.
pub unsafe fn open(clock: &'static u32) {
    CLOCK.store((&raw const *clock).cast_mut(), Ordering::Release);
}

fn doors() -> &'static Doors {
    #[cfg(test)]
    return DOORS.get();
    #[cfg(not(test))]
    &GAME
}

/// `-dbgact`: the log gets what everybody does.
fn is_logged() -> bool {
    crate::core_math::start::is_given("dbgact")
}

fn now() -> u32 {
    (doors().now)()
}

// ---- evaluators ----

/// Says whether a property is true.
pub struct Evaluator {
    script: Script,
    npc: Cell<*mut GameObject>,
    storage: Cell<*mut Memory>,
    fact: Fact,
}

enum Fact {
    /// One of a script, which knows it itself
    Scripts,
    Always(bool),
    /// What the planner has noted
    Noted(u32),
    Asked {
        stalker: Stalker,
        question: Question,
        number: u32,
        /// From where he looks for a cover
        cover_from: Cell<Vec3>,
    },
}

impl Scripted for Evaluator {
    fn script(&self) -> &Script {
        &self.script
    }
}

impl Evaluator {
    fn new(npc: *mut GameObject, script: Script, fact: Fact) -> *mut Self {
        Box::into_raw(Box::new(Self { script, npc: Cell::new(npc), storage: Cell::new(null_mut()), fact }))
    }

    pub fn of_script(npc: *mut GameObject, script: Script) -> *mut Self {
        Self::new(npc, script, Fact::Scripts)
    }

    pub fn always(value: bool) -> *mut Self {
        Self::new(null_mut(), Script::NONE, Fact::Always(value))
    }

    pub fn npc(&self) -> *mut GameObject {
        self.npc.get()
    }

    pub fn storage(&self) -> *mut Memory {
        self.storage.get()
    }

    pub fn setup_itself(&self, npc: *mut GameObject, storage: *mut Memory) {
        self.npc.set(npc);
        self.storage.set(storage);
    }

    pub fn setup(&self, npc: *mut GameObject, storage: *mut Memory) {
        if self.script.is_there() {
            // SAFETY: the script's Lua is open as long as the engine has something of it. So below.
            unsafe { self.script.call(c"setup", (Pointer(npc), Pointer(storage))) }
        } else {
            self.setup_itself(npc, storage)
        }
    }

    pub fn evaluate_itself(&self) -> Answer<bool> {
        // SAFETY: the storage is that of the planner that has this.
        let notes = unsafe { self.storage.get().as_ref() }.map_or(null(), Memory::list);
        match &self.fact {
            Fact::Scripts => Ok(false),
            Fact::Always(value) => Ok(*value),
            Fact::Noted(property) => Ok(unsafe { notes.as_ref() }.is_some_and(|notes| notes.get(*property))),
            Fact::Asked { stalker, question, number, cover_from } => {
                // SAFETY: he has this planner.
                Ok(unsafe { (doors().says)(*stalker, *question, *number, cover_from, notes) })
            }
        }
    }

    pub fn evaluate(&self) -> Answer<bool> {
        if self.script.is_there() {
            Ok(unsafe { self.script.ask(c"evaluate", ()) })
        } else {
            self.evaluate_itself()
        }
    }
}

// ---- actions ----

/// What somebody can do. A [`PlannerAction`] begins with one.
pub struct Action {
    script: Script,
    pub rules: Rules,
    npc: Cell<*mut GameObject>,
    storage: Cell<*mut Memory>,
    pub(crate) name: Cow<'static, CStr>,
    started: Cell<u32>,
    inertia: Cell<u32>,
    is_first: Cell<bool>,
    /// If a planner finds out what is done
    planner: Cell<*const Planner>,
    deed: Option<DeedOf>,
}

/// What a stalker does
struct DeedOf {
    stalker: Stalker,
    deed: Deed,
    /// What the planner above his own has noted
    above: *const Storage,
    room: Cell<Room>,
}

/// An action that is a planner itself
#[repr(C)]
pub struct PlannerAction {
    pub action: Action,
    pub planner: Planner,
}

/// Where the planner is in it
pub const PLANNER_OF_ACTION: isize = offset_of!(PlannerAction, planner) as isize;

/// Scripts give a name that Lua may throw away. Most give none.
fn own(name: &CStr) -> Cow<'static, CStr> {
    if name.is_empty() {
        Cow::Borrowed(c"")
    } else {
        Cow::Owned(name.to_owned())
    }
}

impl Scripted for Action {
    fn script(&self) -> &Script {
        &self.script
    }
}

impl Action {
    fn make(npc: *mut GameObject, name: Cow<'static, CStr>, script: Script, deed: Option<DeedOf>) -> Self {
        Self {
            script,
            rules: Rules::with_weight(1),
            npc: Cell::new(npc),
            storage: Cell::new(null_mut()),
            name,
            started: Cell::new(0),
            inertia: Cell::new(0),
            is_first: Cell::new(false),
            planner: Cell::new(null()),
            deed,
        }
    }

    pub fn of_script(npc: *mut GameObject, name: &CStr, script: Script) -> *mut Self {
        Box::into_raw(Box::new(Self::make(npc, own(name), script, None)))
    }

    /// # Safety
    /// It comes from here, and nobody has it any more.
    pub unsafe fn free(this: *mut Self) {
        if (*this).planner.get().is_null() {
            drop(Box::from_raw(this));
        } else {
            drop(Box::from_raw(this.cast::<PlannerAction>()));
        }
    }

    pub fn npc(&self) -> *mut GameObject {
        self.npc.get()
    }

    pub fn storage(&self) -> *mut Memory {
        self.storage.get()
    }

    pub fn planner(&self) -> *const Planner {
        self.planner.get()
    }

    pub fn is_first_time(&self) -> bool {
        self.is_first.get()
    }

    /// `completed`: has it gone on for as long as it has to?
    pub fn is_over(&self) -> bool {
        self.started.get().wrapping_add(self.inertia.get()) <= now()
    }

    pub fn set_inertia(&self, time: u32) {
        self.inertia.set(time);
    }

    pub(super) fn notes(&self) -> *const Storage {
        // SAFETY: it is that of the planner that has this.
        unsafe { self.storage.get().as_ref() }.map_or(null(), Memory::list)
    }

    /// What is above the planner that this is
    fn own_planner(&self) -> Option<&Planner> {
        // SAFETY: it is a part of the same object.
        unsafe { self.planner.get().as_ref() }
    }

    pub fn setup_itself(&self, npc: *mut GameObject, storage: *mut Memory) {
        if let Some(planner) = self.own_planner() {
            planner.setup_itself(npc);
        }
        self.npc.set(npc);
        self.storage.set(storage);
        self.inertia.set(0);
        if let Some(planner) = self.own_planner() {
            planner.rules.set_target(self.rules.side(true).borrow().clone());
            if let Some(plan) = planner.plan {
                let _ = planner.tell(PlanMoment::Made);
                planner.clear();
                planner.fill(plan, self.notes());
            }
        }
    }

    pub fn setup(&self, npc: *mut GameObject, storage: *mut Memory) {
        if self.script.is_there() {
            unsafe { self.script.call(c"setup", (Pointer(npc), Pointer(storage))) }
        } else {
            self.setup_itself(npc, storage)
        }
    }

    pub fn initialize_itself(&self) -> Answer<()> {
        self.started.set(now());
        self.is_first.set(true);
        if let Some(planner) = self.own_planner().filter(|planner| planner.plan.is_some()) {
            planner.tell(PlanMoment::Begins)?;
            planner.is_loaded.set(false);
        }
        if let Some(deed) = &self.deed {
            deed.rest(true);
            // SAFETY: nobody else looks at it now.
            unsafe { (*deed.room.as_ptr()).told_cover = null() };
            deed.decide(self, DeedStage::Begin)?;
        }
        Ok(())
    }

    pub fn execute_itself(&self) -> Answer<()> {
        self.is_first.set(false);
        if let Some(planner) = self.own_planner() {
            planner.update()?;
        }
        self.deed.as_ref().map_or(Ok(()), |deed| deed.decide(self, DeedStage::Go))
    }

    pub fn finalize_itself(&self) -> Answer<()> {
        if let Some(planner) = self.own_planner() {
            planner.rules.finalize()?;
            if planner.plan.is_some() {
                planner.tell(PlanMoment::Ends)?;
            }
        }
        if let Some(deed) = &self.deed {
            deed.rest(false);
            deed.decide(self, DeedStage::End)?;
        }
        Ok(())
    }

    fn do_stage(&self, name: &CStr, itself: impl FnOnce(&Self) -> Answer<()>) -> Answer<()> {
        if self.script.is_there() {
            unsafe { self.script.call(name, ()) };
            Ok(())
        } else {
            itself(self)
        }
    }

    pub fn initialize(&self) -> Answer<()> {
        self.do_stage(c"initialize", Self::initialize_itself)
    }
    pub fn execute(&self) -> Answer<()> {
        self.do_stage(c"execute", Self::execute_itself)
    }
    pub fn finalize(&self) -> Answer<()> {
        self.do_stage(c"finalize", Self::finalize_itself)
    }

    /// Who does not is worth the number that was set.
    fn weighs_itself(&self) -> bool {
        self.script.is_there() && !self.planner.get().is_null() || self.deed.as_ref().is_some_and(DeedOf::is_retreat)
    }

    /// How hard it is to get from one state to another with it.
    ///
    /// # Safety
    /// Both are states, or null for one without properties.
    pub unsafe fn weigh(&self, to: *const State, from: *const State) -> u16 {
        if self.script.is_there() && !self.planner.get().is_null() {
            let share = |state| Given(Box::into_raw(Box::new(World::share_of(state))));
            self.script.ask(c"weight", (share(to), share(from)))
        } else if self.deed.as_ref().is_some_and(DeedOf::is_retreat) {
            100
        } else {
            self.rules.weight.get()
        }
    }
}

impl DeedOf {
    fn is_retreat(&self) -> bool {
        self.deed == Deed::Retreat
    }

    fn rest(&self, begins: bool) {
        // SAFETY: he has this action.
        unsafe { (doors().end_script_animations)(self.stalker, begins) }
    }

    fn decide(&self, action: &Action, stage: DeedStage) -> Answer<()> {
        // SAFETY: as above, and all that it is given is there until it returns.
        unsafe { (doors().decide)(self.stalker, self.deed, stage, &self.room, action, self.above) };
        Ok(())
    }
}

// ---- planners ----

/// Has done what makes something true.
pub struct Planner {
    script: Script,
    pub rules: PlanRules,
    npc: Cell<*mut GameObject>,
    pub storage: Memory,
    /// Was this planner in the middle of something when the game was saved?
    is_loaded: Cell<bool>,
    /// That of a stalker below his first one
    plan: Option<Plan>,
    stalker: Stalker,
    /// The action that this is, or null
    action: *const Action,
    /// Whether he may look for another cover. Only the first planner of a stalker has it
    pub affects_cover: Cell<bool>,
}
known!(Evaluator = "CScriptPropertyEvaluator@", Action = "CScriptActionBase@", PlannerAction = "CScriptActionPlannerAction@", Planner = "CScriptActionPlanner@");

impl Scripted for Planner {
    /// Of one that is an action the script has made that action.
    fn script(&self) -> &Script {
        // SAFETY: it is a part of the same object.
        unsafe { self.action.as_ref() }.map_or(&self.script, |action| &action.script)
    }
}

static CALLS: Calls = Calls { evaluate, weight, carry_out, may_switch, tell };

// SAFETY of these five: a planner is given only what is in it, and only while it is asked.
extern "C" fn evaluate(_: Object, evaluator: Object) -> i32 {
    unsafe { &*evaluator.cast::<Evaluator>() }.evaluate().map_or(-1, i32::from)
}
extern "C" fn weight(_: Object, action: Object, to: *const *const State, from: *const *const State) -> i32 {
    unsafe { (*action.cast::<Action>()).weigh(*to, *from).into() }
}
extern "C" fn carry_out(_: Object, action: Object, stage: Stage) -> i32 {
    let action = unsafe { &*action.cast::<Action>() };
    // Which one was the last before a crash helps a lot.
    let log = |what: &str| {
        if is_logged() {
            crate::configs::log(format!("DEBUG: Action [{}] {what}", action.name.to_string_lossy()).as_bytes());
        }
    };
    let answer = match stage {
        Stage::Begin => {
            log("initializing");
            action.initialize()
        }
        Stage::Go => {
            log("executing");
            action.execute()
        }
        Stage::End => action.finalize(),
    };
    answer.map_or(-1, |()| 0)
}
extern "C" fn may_switch(me: Object, from: u32, to: u32) -> i32 {
    unsafe { &*me.cast::<Planner>() }.may_switch(from, to).into()
}
extern "C" fn tell(me: Object, news: News, id: u32) {
    let planner = unsafe { &*me.cast::<Planner>() };
    match news {
        News::Missing => crate::configs::log(format!("! CProblemSolver [{me:p}]: missing or null evaluator for property id {id}").as_bytes()),
        News::SearchBegins | News::SearchEnds => (),
        News::NoPlan if is_logged() => {
            let action = planner.current_action();
            let name = action.map_or("<none>".into(), |action| action.name.to_string_lossy());
            crate::configs::log(
                format!("!ERROR: there is no action sequence, which can transfer current world state to the target one. action[{name}]").as_bytes(),
            );
        }
        News::NoPlan => (),
    }
}

impl Planner {
    fn make(script: Script, plan: Option<Plan>, stalker: Stalker) -> Self {
        Self {
            script,
            rules: PlanRules::new(null_mut(), CALLS, false),
            npc: Cell::new(null_mut()),
            storage: Memory::new(),
            is_loaded: Cell::new(false),
            plan,
            stalker,
            action: null(),
            affects_cover: Cell::new(false),
        }
    }

    pub fn of_script(script: Script) -> *mut Self {
        Self::alone(Self::make(script, None, null_mut()))
    }

    /// The first planner of a stalker
    pub fn of_stalker(stalker: Stalker) -> *mut Self {
        Self::alone(Self::make(Script::NONE, None, stalker))
    }

    fn alone(planner: Self) -> *mut Self {
        let planner = Box::into_raw(Box::new(planner));
        // SAFETY: it is there now.
        unsafe { (*planner).rules.me.set(planner.cast()) };
        planner
    }

    /// # Safety
    /// It comes from here and is no part of an action, and nobody has it any more.
    pub unsafe fn free(this: *mut Self) {
        drop(Box::from_raw(this));
    }

    pub fn npc(&self) -> *mut GameObject {
        self.npc.get()
    }

    pub fn setup_itself(&self, npc: *mut GameObject) {
        self.rules.setup();
        self.npc.set(npc);
        self.storage.clear();
        self.is_loaded.set(false);
    }

    pub fn setup(&self, npc: *mut GameObject) {
        if self.script.is_there() {
            unsafe { self.script.call(c"setup", (Pointer(npc),)) }
        } else {
            self.setup_itself(npc)
        }
    }

    /// Makes the first planner of a stalker anew.
    pub fn begin(&self) {
        // SAFETY: he has this planner.
        self.setup_itself(unsafe { (doors().npc)(self.stalker) });
        self.clear();
        self.fill(Plan::Stalker, null());
        let mut target = State::default();
        target.add(super::states::Property { id: Property::PuzzleSolved as u32, value: true });
        self.rules.set_target(target.into());
        self.affects_cover.set(false);
    }

    pub fn update_itself(&self) -> Answer<()> {
        if self.plan.is_none() {
            return self.rules.update();
        }
        let current = || self.rules.is_running.get().then(|| self.rules.action.get());
        let before = current();
        self.tell(PlanMoment::Goes)?;
        self.rules.update()?;
        if self.plan == Some(Plan::Combat) {
            if let (Some(before), Some(now)) = (before, current()) {
                if before != now {
                    // SAFETY: scripts are open while somebody fights.
                    if let Some(told) = unsafe { Function::find(b"_G.CAI_Stalker__OnCombatActionChanged") } {
                        unsafe { told.call((Pointer(self.npc.get()), f64::from(before), f64::from(now))) };
                    }
                }
            }
        }
        self.tell(PlanMoment::Went)
    }

    pub fn update(&self) -> Answer<()> {
        if self.script.is_there() {
            unsafe { self.script.call(c"update", ()) };
            Ok(())
        } else {
            self.update_itself()
        }
    }

    /// Asked before the planner changes actions. A script may have somebody who fights go on with what he does, for example so that he does not
    /// take cover and look out in turns. It is asked again each time as long as it says no, and hears of a change only when there is one.
    fn may_switch(&self, from: u32, to: u32) -> bool {
        if self.plan != Some(Plan::Combat) {
            return true;
        }
        // SAFETY: as above
        unsafe {
            Function::find_for::<bool>(b"_G.CAI_Stalker__AllowCombatActionSwitch")
                .is_none_or(|may| may.ask((Pointer(self.npc.get()), f64::from(from), f64::from(to))))
        }
    }

    /// What the planner of a stalker does by itself
    fn tell(&self, moment: PlanMoment) -> Answer<()> {
        let Some(plan) = self.plan else { return Ok(()) };
        // SAFETY: he has this planner, which is a part of this action.
        let above = unsafe { self.action.as_ref() }.map_or(null(), Action::notes);
        unsafe { (doors().plan)(self.stalker, plan, moment, self.is_loaded.get(), self.storage.list(), above) };
        Ok(())
    }

    /// Another cover is his best one: what he has done there does not count.
    /// What he does if that is a planner itself: what this one does. -1 if it is none
    pub fn action_below(&self) -> u32 {
        self.current_action().and_then(Action::own_planner).map_or(u32::MAX, |planner| planner.rules.action.get())
    }

    pub fn change_cover(&self) {
        for at in 0.. {
            let Some(action) = self.rules.action_at(at) else { break };
            // SAFETY: the planner has it.
            let Some(planner) = unsafe { &*action.cast::<Action>() }.own_planner().filter(|planner| planner.plan == Some(Plan::Combat)) else { continue };
            for property in [Property::InCover, Property::LookedOut, Property::PositionHolded, Property::EnemyDetoured] {
                planner.storage.set(property as u32, false);
            }
        }
    }

    // ---- what is in it ----

    /// The action with this number or, if there is none, the next one, and null after the last
    pub fn action(&self, id: u32) -> *mut Action {
        self.rules.action(id).unwrap_or(null_mut()).cast()
    }

    pub(super) fn notes(&self) -> *const Storage {
        self.storage.list()
    }

    pub(crate) fn is_running(&self) -> bool {
        self.rules.is_running.get()
    }

    pub fn current_action(&self) -> Option<&Action> {
        // SAFETY: it is there as long as it is in the planner.
        unsafe { self.action(self.rules.is_running.get().then(|| self.rules.action.get())?).as_ref() }
    }

    /// # Safety
    /// `action` is one from here, and the planner's from now on.
    pub unsafe fn add_action(&self, id: u32, action: *mut Action) {
        self.rules.add_action(id, action.cast(), &raw const (*action).rules, (*action).weighs_itself());
        (*action).setup(self.npc.get(), self.storage_place());
    }

    pub fn remove_action(&self, id: u32) {
        if let Some(action) = self.rules.take_action(id) {
            // SAFETY: the planner had it.
            unsafe { Action::free(action.cast()) }
        }
    }

    /// # Safety
    /// `evaluator` is one from here, and the planner's from now on.
    pub unsafe fn add_evaluator(&self, id: u32, evaluator: *mut Evaluator) {
        self.rules.add_evaluator(id, evaluator.cast());
        (*evaluator).setup(self.npc.get(), self.storage_place());
    }

    pub fn remove_evaluator(&self, id: u32) {
        if let Some(evaluator) = self.rules.take_evaluator(id).filter(|evaluator| !evaluator.is_null()) {
            // SAFETY: the planner had it.
            unsafe { drop(Box::from_raw(evaluator.cast::<Evaluator>())) }
        }
    }

    fn storage_place(&self) -> *mut Memory {
        (&raw const self.storage).cast_mut()
    }

    pub fn clear(&self) {
        while let Some(id) = self.rules.last_action() {
            self.remove_action(id);
        }
        while let Some(id) = self.rules.last_evaluator() {
            self.remove_evaluator(id);
        }
        self.rules.forget_missing();
    }

    /// Gives a planner of a stalker its evaluators and actions. `above`: what the planner above it has noted, if there is one
    fn fill(&self, plan: Plan, above: *const Storage) {
        let makeup = makeup::of(plan).expect("a plan without a makeup");
        // SAFETY of the names: they are constants, and of the objects: they are new.
        for says in makeup.says() {
            let fact = match says.question {
                // Two that need nobody to think
                Question::Always => Fact::Always(says.number != 0),
                Question::Noted => Fact::Noted(says.number),
                question => Fact::Asked { stalker: self.stalker, question, number: says.number, cover_from: Cell::new(Vec3::new(0.0, 0.0, 0.0)) },
            };
            unsafe { self.add_evaluator(says.property as u32, Evaluator::new(self.npc.get(), Script::NONE, fact)) };
        }
        for does in makeup.does() {
            // SAFETY: they are texts of the table of all makeups.
            let name = Cow::Borrowed(unsafe { CStr::from_ptr(does.name) });
            let action = if does.deed != makeup::NONE {
                // SAFETY: the table was made with one.
                let deed = unsafe { core::mem::transmute::<u32, Deed>(does.deed) };
                let room = Cell::new(Room { note: 0, random: seed(), told_cover: null() });
                let deed = DeedOf { stalker: self.stalker, deed, above, room };
                Box::into_raw(Box::new(Action::make(self.npc.get(), name, Script::NONE, Some(deed))))
            } else {
                PlannerAction::make(self.npc.get(), name, Script::NONE, Some(does.plan), self.stalker).cast()
            };
            let rules = operator(plan as u32, does.act as u32).expect("an action without rules");
            unsafe {
                rules.needs.iter().for_each(|&(id, value)| (*action).rules.add(false, id, value));
                rules.gives.iter().for_each(|&(id, value)| (*action).rules.add(true, id, value));
                self.add_action(does.act as u32, action);
                (*action).set_inertia(if does.inertia == AMBUSH { (doors().ambush)() } else { does.inertia });
            }
        }
    }

    // ---- saved games ----

    pub fn save(&self, packet: &mut NetPacket) -> crate::net_packet::Result<()> {
        for at in 0.. {
            let Some(action) = self.rules.action_at(at) else { break };
            // SAFETY: the planner has it.
            if let Some(planner) = unsafe { &*action.cast::<Action>() }.own_planner() {
                planner.save(packet)?;
            }
        }
        let notes = self.storage.all();
        packet.w_u32(notes.len() as u32)?;
        for note in notes {
            packet.w_u32(note.id)?;
            packet.w_u8(note.value.into())?;
        }
        Ok(())
    }

    /// # Safety
    /// `packet` is one.
    pub unsafe fn load(&self, packet: *mut Reader) {
        for at in 0.. {
            let Some(action) = self.rules.action_at(at) else { break };
            if let Some(planner) = (*action.cast::<Action>()).own_planner() {
                planner.load(packet);
            }
        }
        for _ in 0..u32::from_le_bytes(readers::read(packet)) {
            let id = u32::from_le_bytes(readers::read(packet));
            self.storage.set(id, readers::read::<1>(packet) != [0]);
        }
        self.is_loaded.set(true);
    }
}

impl Drop for Planner {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Starts random numbers somewhere, as `CPU::QPC` did.
fn seed() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |time| time.subsec_nanos())
}

impl PlannerAction {
    /// `plan`: that of a stalker, as a number of [`Plan`]
    fn make(npc: *mut GameObject, name: Cow<'static, CStr>, script: Script, plan: Option<u32>, stalker: Stalker) -> *mut Self {
        let plan = plan.map(|plan| makeup::plan(plan).expect("no such plan"));
        let this = Box::into_raw(Box::new(Self { action: Action::make(npc, name, script, None), planner: Planner::make(Script::NONE, plan, stalker) }));
        // SAFETY: it is there now, and stays where it is.
        unsafe {
            (*this).planner.action = &raw const (*this).action;
            (*this).planner.rules.me.set((&raw mut (*this).planner).cast());
            (*this).action.planner.set(&raw const (*this).planner);
        }
        this
    }

    pub fn of_script(npc: *mut GameObject, name: &CStr, script: Script) -> *mut Self {
        Self::make(npc, own(name), script, None, null_mut())
    }
}

#[cfg(not(windows))]
impl Action {
    pub fn of_rig(deed: Deed) -> *mut Self {
        let deed = DeedOf { stalker: null_mut(), deed, above: null(), room: Cell::new(Room { note: 0, random: 0, told_cover: null() }) };
        Box::into_raw(Box::new(Self::make(null_mut(), Cow::Borrowed(c"of the engine"), Script::NONE, Some(deed))))
    }
}
#[cfg(not(windows))]
impl Evaluator {
    pub fn of_rig() -> *mut Self {
        let cover_from = Cell::new(Vec3::new(0.0, 0.0, 0.0));
        Self::new(null_mut(), Script::NONE, Fact::Asked { stalker: null_mut(), question: Question::IsAlive, number: 0, cover_from })
    }
}

// ---- what C++ asks of the first planner of a stalker ----

macro_rules! entries {
    ($($(#[$doc:meta])* fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)? $body:block)*) => {
        $(
            $(#[$doc])*
            /// # Safety
            /// The planner is one of a stalker who is there, and is not freed yet.
            #[no_mangle]
            pub unsafe extern "C" fn $name($($arg: $type),*) $(-> $result)? $body
        )*
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static TOLD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        /// What is true besides that he lives
        static TRUE: RefCell<Vec<Question>> = const { RefCell::new(Vec::new()) };
    }
    fn note(what: String) {
        TOLD.with(|told| told.borrow_mut().push(what))
    }
    fn told() -> Vec<String> {
        TOLD.with(|told| told.take())
    }

    static GAME: Doors = Doors { now: || 1000, ambush: || 7000, npc, end_script_animations, decide, says, plan };

    unsafe fn npc(him: Stalker) -> *mut GameObject {
        him.cast()
    }
    unsafe fn end_script_animations(_: Stalker, begins: bool) {
        note(format!("rests {begins}"))
    }
    unsafe fn decide(_: Stalker, deed: Deed, stage: DeedStage, room: &Cell<Room>, action: &Action, above: *const Storage) {
        room.set(Room { note: room.get().note + 1, ..room.get() });
        note(format!("deed {} {stage:?} {} {} {}", deed as u32, room.get().note, action.notes().is_null(), above.is_null()));
    }
    unsafe fn says(_: Stalker, question: Question, _: u32, _: &Cell<Vec3>, _: *const Storage) -> bool {
        TRUE.with(|all| all.borrow().contains(&question))
    }
    unsafe fn plan(_: Stalker, plan: Plan, moment: PlanMoment, is_loaded: bool, _: *const Storage, above: *const Storage) {
        note(format!("plan {} {moment:?} {} {}", plan as u32, i32::from(is_loaded), above.is_null()));
    }

    #[test]
    fn a_stalker_does_what_his_planners_say() {
        TRUE.with(|all| *all.borrow_mut() = vec![Question::IsAlive]);
        unsafe {
            DOORS.set(&GAME);
            let brain = &*Planner::of_stalker(8 as Stalker);
            brain.begin();
            // Those below are made once, each with the storage of the first above it.
            let made = told();
            assert!(made.iter().all(|line| line.ends_with("Made 0 false")), "{made:?}");
            assert_eq!(made.len(), 13, "{made:?}");

            brain.update().unwrap();
            let life = Plan::Alife as u32;
            let live = Deed::LiveOn as u32;
            assert_eq!(told(), [
                format!("plan {life} Begins 0 false"), format!("plan {life} Goes 0 false"), "rests true".to_string(),
                format!("deed {live} Begin 1 false false"), format!("deed {live} Go 2 false false"), format!("plan {life} Went 0 false"),
            ]);
            assert_eq!(brain.rules.action.get(), crate::rules::plans::Act::ALifePlanner as u32);
            assert_ne!(brain.action_below(), u32::MAX);

            // He dies
            TRUE.with(|all| all.borrow_mut().clear());
            brain.update().unwrap();
            let after = told();
            assert_eq!(after[..3], ["rests false".to_string(), format!("deed {live} End 3 false false"), format!("plan {life} Ends 0 false")]);
            assert!(after[3].starts_with(&format!("plan {} Begins", Plan::Death as u32)), "{after:?}");
            Planner::free((brain as *const Planner).cast_mut());
        }
    }

    #[test]
    fn another_cover_makes_him_begin_again() {
        unsafe {
            DOORS.set(&GAME);
            let brain = &*Planner::of_stalker(8 as Stalker);
            brain.begin();
            let fight = (*brain.action(crate::rules::plans::Act::CombatPlanner as u32)).own_planner().unwrap();
            fight.storage.set(Property::InCover as u32, true);
            fight.storage.set(Property::UseSuddenness as u32, true);
            brain.change_cover();
            let notes = &*fight.storage.list();
            assert!(!notes.get(Property::InCover as u32) && notes.get(Property::UseSuddenness as u32));

            let mut packet = NetPacket::new();
            brain.save(&mut packet).unwrap();
            assert!(packet.bytes().len() > 4 * 5);
            Planner::free((brain as *const Planner).cast_mut());
        }
    }
}

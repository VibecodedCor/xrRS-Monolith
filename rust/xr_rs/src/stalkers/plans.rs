//! `CActionPlanner`: what somebody wants to be true, what they can do about it, and which way of doing it is the
//! cheapest. From `src/xrGame`: `problem_solver_inline.h`, `operator_abstract_inline.h`, `action_planner_inline.h`
//! and `action_base_inline.h`.
//!
//! A planner has evaluators, which say what is true, and actions with what they need and what they change. It looks for
//! the actions that lead from how the world is to its target, and carries out the first of them. An evaluator is asked
//! only when the search comes to its property, and the answer is kept until the plan is made anew.
//!
//! Planners of things in the hands and of the map search backwards, from the target to how the world is.

use super::states::{Property, State};
use crate::navigation::known::Known;
use crate::navigation::search::{BinaryHeap, Problem, Search};
use core::ffi::c_void;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

/// An object of C++
pub type Object = *mut c_void;

/// The game has thrown an exception, which waits in C++. Nothing more is asked until Rust has returned.
#[derive(Debug, PartialEq)]
pub struct Stopped;
pub type Answer<T> = Result<T, Stopped>;

/// What an action has to do now.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Begin,
    Go,
    End,
}

/// What C++ gets to know.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum News {
    /// No evaluator says whether the property with this number is true.
    Missing,
    /// Nothing leads to the target.
    NoPlan,
    SearchBegins,
    SearchEnds,
}

/// `xr_rs_plan_calls`: the game as planners see it. `me` is the C++ planner. An answer below 0 says that something was
/// thrown.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Calls {
    pub evaluate: extern "C" fn(me: Object, evaluator: Object) -> i32,
    /// How hard is it to get from a state to another? Only asked about actions that know better than their number.
    pub weight: extern "C" fn(me: Object, action: Object, to: *const *const State, from: *const *const State) -> i32,
    pub carry_out: extern "C" fn(me: Object, action: Object, stage: Stage) -> i32,
    pub may_switch: extern "C" fn(me: Object, from: u32, to: u32) -> i32,
    pub tell: extern "C" fn(me: Object, news: News, id: u32),
}

/// `CActionBase`, as far as plans need it
#[derive(Default)]
pub struct Action {
    pub needs: RefCell<Arc<State>>,
    pub changes: RefCell<Arc<State>>,
    pub weight: Cell<u16>,
}

impl Action {
    pub fn with_weight(weight: u16) -> Self {
        Action { weight: Cell::new(weight), ..Default::default() }
    }

    pub fn add(&self, changes: bool, id: u32, value: bool) {
        Arc::make_mut(&mut self.side(changes).borrow_mut()).add(Property { id, value });
    }

    pub fn remove(&self, changes: bool, id: u32) {
        Arc::make_mut(&mut self.side(changes).borrow_mut()).remove(id);
    }

    /// What it needs, or what it changes
    pub fn side(&self, changes: bool) -> &RefCell<Arc<State>> {
        if changes {
            &self.changes
        } else {
            &self.needs
        }
    }
}

#[derive(Clone, Copy)]
struct Entry {
    id: u32,
    object: Object,
    action: *const Action,
    /// Does the object have an own idea of its weight?
    weighs_itself: bool,
}

pub struct Planner {
    /// Whom the game knows it by
    pub me: Cell<Object>,
    calls: Calls,
    backwards: bool,
    /// In the order of their numbers, of which one can be there twice: then the newer one counts.
    actions: RefCell<Vec<Entry>>,
    /// In the order of their numbers
    evaluators: RefCell<Vec<(u32, Object)>>,
    /// Properties whose absence the log knows of
    missing: RefCell<Vec<u32>>,
    plan: RefCell<Vec<u32>>,
    pub target: RefCell<Arc<State>>,
    /// What was found out for this plan
    current: RefCell<State>,
    /// Has nothing changed that the plan was made for?
    is_actual: Cell<bool>,
    has_failed: Cell<bool>,
    pub is_running: Cell<bool>,
    pub action: Cell<u32>,
}

const NO_ACTION: u32 = u32::MAX;

impl Planner {
    pub fn new(me: Object, calls: Calls, backwards: bool) -> Self {
        Planner {
            me: Cell::new(me),
            calls,
            backwards,
            actions: Default::default(),
            evaluators: Default::default(),
            missing: Default::default(),
            plan: Default::default(),
            target: Default::default(),
            current: Default::default(),
            is_actual: Cell::new(false),
            has_failed: Cell::new(false),
            is_running: Cell::new(false),
            action: Cell::new(NO_ACTION),
        }
    }

    /// Forgets the plan, but not the actions and evaluators.
    pub fn setup(&self) {
        *self.target.borrow_mut() = Default::default();
        self.current.borrow_mut().clear();
        self.plan.borrow_mut().clear();
        self.is_actual.set(true);
        self.has_failed.set(false);
        self.is_running.set(false);
        self.action.set(NO_ACTION);
    }

    pub fn set_target(&self, target: Arc<State>) {
        let mut own = self.target.borrow_mut();
        self.is_actual.set(self.is_actual.get() && *own == target);
        *own = target;
    }

    // ---- actions and evaluators ----

    /// # Safety
    /// `action` must live as long as it is in the list.
    pub unsafe fn add_action(&self, id: u32, object: Object, action: *const Action, weighs_itself: bool) {
        self.is_actual.set(false);
        let mut actions = self.actions.borrow_mut();
        let at = actions.partition_point(|a| a.id < id);
        actions.insert(at, Entry { id, object, action, weighs_itself });
    }

    /// The object of the action with this number or, if there is none, of the next one, as scripts are used to.
    pub fn action(&self, id: u32) -> Option<Object> {
        let actions = self.actions.borrow();
        actions.get(actions.partition_point(|a| a.id < id)).map(|a| a.object)
    }

    /// Takes that one out of the list.
    pub fn take_action(&self, id: u32) -> Option<Object> {
        let mut actions = self.actions.borrow_mut();
        let at = actions.partition_point(|a| a.id < id);
        (at < actions.len()).then(|| {
            self.is_actual.set(false);
            actions.remove(at).object
        })
    }

    pub fn action_at(&self, at: usize) -> Option<Object> {
        self.actions.borrow().get(at).map(|a| a.object)
    }

    /// The first number of an action from this one on
    pub fn action_from(&self, id: u32) -> Option<u32> {
        let actions = self.actions.borrow();
        actions.get(actions.partition_point(|a| a.id < id)).map(|a| a.id)
    }

    pub fn last_action(&self) -> Option<u32> {
        self.actions.borrow().last().map(|a| a.id)
    }

    /// The first evaluator for a property stays if there is another.
    pub fn add_evaluator(&self, id: u32, object: Object) {
        let mut evaluators = self.evaluators.borrow_mut();
        if let Err(at) = evaluators.binary_search_by_key(&id, |e| e.0) {
            evaluators.insert(at, (id, object));
        }
        self.missing.borrow_mut().retain(|&m| m != id);
        self.is_actual.set(false);
    }

    /// The evaluator of a property. The log hears once of one that is not there.
    pub fn evaluator(&self, id: u32) -> Option<Object> {
        let evaluators = self.evaluators.borrow();
        let found = evaluators.binary_search_by_key(&id, |e| e.0).ok().map(|at| evaluators[at].1);
        drop(evaluators);
        let found = found.filter(|e| !e.is_null());
        if found.is_none() {
            self.miss(id);
        }
        found
    }

    fn miss(&self, id: u32) {
        let mut missing = self.missing.borrow_mut();
        if !missing.contains(&id) {
            missing.push(id);
            drop(missing);
            (self.calls.tell)(self.me.get(), News::Missing, id);
        }
    }

    pub fn take_evaluator(&self, id: u32) -> Option<Object> {
        let mut evaluators = self.evaluators.borrow_mut();
        let at = evaluators.binary_search_by_key(&id, |e| e.0).ok()?;
        self.is_actual.set(false);
        Some(evaluators.remove(at).1)
    }

    pub fn evaluator_at(&self, at: usize) -> Option<Object> {
        self.evaluators.borrow().get(at).map(|e| e.1)
    }

    pub fn evaluator_from(&self, id: u32) -> Option<u32> {
        let evaluators = self.evaluators.borrow();
        evaluators.get(evaluators.partition_point(|e| e.0 < id)).map(|e| e.0)
    }

    pub fn last_evaluator(&self) -> Option<u32> {
        self.evaluators.borrow().last().map(|e| e.0)
    }

    pub fn forget_missing(&self) {
        self.missing.borrow_mut().clear();
    }

    // ---- what is true ----

    fn evaluate(&self, evaluator: Object) -> Answer<bool> {
        match (self.calls.evaluate)(self.me.get(), evaluator) {
            ..0 => Err(Stopped),
            value => Ok(value != 0),
        }
    }

    /// Is this property true? `at` is where to look among those that are known, which must not be past it, and then
    /// where the next one can be. Without an evaluator there is no answer.
    fn now(&self, at: &mut usize, id: u32) -> Answer<Option<bool>> {
        let known = {
            let current = self.current.borrow();
            let list = current.list();
            while list.get(*at).is_some_and(|p| p.id < id) {
                *at += 1;
            }
            list.get(*at).filter(|p| p.id == id).map(|p| p.value)
        };
        let value = match known {
            Some(value) => value,
            None => {
                let Some(evaluator) = self.evaluator(id) else { return Ok(None) };
                let value = self.evaluate(evaluator)?;
                self.current.borrow_mut().insert(*at, Property { id, value });
                value
            }
        };
        *at += 1;
        Ok(Some(value))
    }

    /// Is everything as it was when the plan was made?
    pub fn holds(&self) -> Answer<bool> {
        if !self.is_actual.get() {
            return Ok(false);
        }
        let mut at = 0;
        for n in 0.. {
            let Some(property) = self.current.borrow().list().get(n).copied() else { break };
            let evaluator = {
                let evaluators = self.evaluators.borrow();
                at += evaluators.get(at..).unwrap_or_default().partition_point(|e| e.0 < property.id);
                evaluators.get(at).filter(|e| e.0 == property.id && !e.1.is_null()).map(|e| e.1)
            };
            let Some(evaluator) = evaluator else {
                self.miss(property.id);
                return Ok(false);
            };
            if self.evaluate(evaluator)? != property.value {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Are the wanted properties so in a state? What the state does not say is as it is now.
    fn agrees(&self, state: &[Property], wanted: &[Property]) -> Answer<bool> {
        let (mut from, mut at) = (0, 0);
        for w in wanted {
            let value = match advance(state, &mut from, w.id) {
                Some(value) => Some(value),
                None => self.now(&mut at, w.id)?,
            };
            if value != Some(w.value) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The state after an action, which has only what differs from how the world is now.
    fn after(&self, state: &[Property], changes: &[Property], out: &mut State) -> Answer<bool> {
        out.clear();
        let (mut from, mut at) = (0, 0);
        for &change in changes {
            while let Some(&p) = state.get(from).filter(|p| p.id < change.id) {
                out.push(p);
                from += 1;
            }
            if let Some(value) = advance(state, &mut from, change.id) {
                if value == change.value {
                    out.push(change);
                }
                continue;
            }
            match self.now(&mut at, change.id)? {
                None => return Ok(false),
                Some(value) if value != change.value => out.push(change),
                _ => {}
            }
        }
        state[from..].iter().for_each(|&p| out.push(p));
        Ok(true)
    }

    // ---- plans ----

    fn search(&self) -> Answer<bool> {
        static FREE: Mutex<Vec<Box<PlanSearch>>> = Mutex::new(Vec::new());
        let lock = || FREE.lock().unwrap_or_else(|e| e.into_inner());
        // An evaluator may have another planner search too
        let mut search = lock().pop().unwrap_or_default();
        let result = search.find(self);
        lock().push(search);
        result
    }

    /// Makes a new plan if the old one does not hold any more.
    fn solve(&self) -> Answer<()> {
        if self.holds()? {
            return Ok(());
        }
        self.is_actual.set(true);
        self.current.borrow_mut().clear();
        self.plan.borrow_mut().clear();
        (self.calls.tell)(self.me.get(), News::SearchBegins, 0);
        let found = self.search();
        (self.calls.tell)(self.me.get(), News::SearchEnds, 0);
        self.has_failed.set(!found?);
        Ok(())
    }

    fn carry_out(&self, stage: Stage) -> Answer<()> {
        match self.action(self.action.get()) {
            Some(object) if (self.calls.carry_out)(self.me.get(), object, stage) < 0 => Err(Stopped),
            // The C++ called a null pointer if the action that goes on had been removed and was the last
            _ => Ok(()),
        }
    }

    fn first(&self) -> Option<u32> {
        self.plan.borrow().first().copied()
    }

    /// Goes on with the first action of the plan.
    fn begin(&self) -> Answer<()> {
        if let Some(first) = self.first() {
            self.action.set(first);
            self.carry_out(Stage::Begin)?;
        }
        Ok(())
    }

    pub fn plan_length(&self) -> usize {
        self.plan.borrow().len()
    }

    pub fn update(&self) -> Answer<()> {
        self.solve()?;
        if self.has_failed.get() {
            (self.calls.tell)(self.me.get(), News::NoPlan, 0);
        }
        let Some(first) = self.first() else { return Ok(()) };
        if !self.is_running.replace(true) {
            self.begin()?;
        } else if self.action.get() != first {
            let may = (self.calls.may_switch)(self.me.get(), self.action.get(), first);
            if may < 0 {
                return Err(Stopped);
            }
            if may != 0 {
                self.carry_out(Stage::End)?;
                self.begin()?;
            }
        }
        self.carry_out(Stage::Go)
    }

    pub fn finalize(&self) -> Answer<()> {
        self.carry_out(Stage::End)?;
        self.is_running.set(false);
        Ok(())
    }
}

/// Goes on in a list to a property. Its value, if it is there, and then past it.
fn advance(list: &[Property], at: &mut usize, id: u32) -> Option<bool> {
    while list.get(*at).is_some_and(|p| p.id < id) {
        *at += 1;
    }
    let property = list.get(*at).filter(|p| p.id == id)?;
    *at += 1;
    Some(property.value)
}

/// Can an action have led to this state?
fn may_have_led_to(state: &[Property], needs: &[Property], changes: &[Property]) -> bool {
    let (mut changed, mut needed) = (0, 0);
    state.iter().all(|p| {
        let after = advance(changes, &mut changed, p.id).or_else(|| advance(needs, &mut needed, p.id));
        after.is_none_or(|value| value == p.value)
    })
}

/// The state before an action that led to `state`. Is it another one?
fn before(state: &[Property], needs: &[Property], changes: &[Property], out: &mut State) -> bool {
    out.clear();
    let (mut state, mut needs, mut changed) = (state.iter().peekable(), needs.iter().peekable(), 0);
    let mut differs = false;
    loop {
        match (state.peek(), needs.peek()) {
            (Some(p), Some(need)) if p.id == need.id => {
                differs |= p.value != need.value;
                out.push(**need);
                state.next();
                needs.next();
            }
            (Some(p), need) if need.is_none_or(|need| p.id < need.id) => {
                if advance(changes, &mut changed, p.id).is_some() {
                    differs = true;
                } else {
                    out.push(**p);
                }
                state.next();
            }
            (_, Some(need)) => {
                out.push(**need);
                needs.next();
            }
            _ => return differs,
        }
    }
}

/// How many of the wanted properties a state does not have.
fn distance(state: &[Property], wanted: &[Property]) -> u16 {
    let mut at = 0;
    wanted.iter().filter(|w| advance(state, &mut at, w.id) != Some(w.value)).count() as u16
}

/// How many states are looked at before a planner gives up.
const MOST_STATES: u32 = 8000;

/// What a search needs, kept for the next one.
#[derive(Default)]
struct PlanSearch {
    search: Search<u16, BinaryHeap<u16>>,
    states: States,
    steps: Vec<u32>,
}

/// The states that a search has met.
#[derive(Default)]
struct States {
    known: Known,
    /// Where in `properties` each of them is
    places: Vec<(u32, u32)>,
    properties: Vec<Property>,
}

impl States {
    fn list(&self, id: u32) -> &[Property] {
        let (from, to) = self.places[id as usize];
        &self.properties[from as usize..to as usize]
    }

    /// The number of a state, which it gets now if it is new.
    fn number(&mut self, state: &State) -> u32 {
        let hash = state.hash();
        if let Some(id) = self.known.find(hash, |id| self.list(id) == state.list()) {
            return id;
        }
        let from = self.properties.len() as u32;
        self.properties.extend_from_slice(state.list());
        self.places.push((from, self.properties.len() as u32));
        self.known.add(hash)
    }
}

impl PlanSearch {
    fn find(&mut self, planner: &Planner) -> Answer<bool> {
        let states = &mut self.states;
        states.known.clear();
        states.places.clear();
        states.properties.clear();
        if planner.backwards {
            states.number(&planner.target.borrow());
        } else {
            states.number(&State::default());
        }
        let mut world = World { planner, states, from: 0, to: State::default(), entry: None, stopped: Cell::new(false) };
        let goal = self.search.find(&mut world);
        if world.stopped.get() {
            return Err(Stopped);
        }
        let Some(goal) = goal else { return Ok(false) };
        self.steps.clear();
        self.search.edges_back(goal, &mut self.steps);
        if !planner.backwards {
            self.steps.reverse();
        }
        let actions = planner.actions.borrow();
        let ids = self.steps.iter().filter_map(|&step| actions.get(step as usize).map(|a| a.id));
        planner.plan.borrow_mut().extend(ids);
        Ok(true)
    }
}

/// The search as a graph: the vertices are states of the world, the edges actions.
struct World<'a> {
    planner: &'a Planner,
    states: &'a mut States,
    /// The state that the search looks at
    from: u32,
    /// Where the last action leads from there
    to: State,
    entry: Option<Entry>,
    stopped: Cell<bool>,
}

impl World<'_> {
    fn unless_stopped<T>(&self, answer: Answer<T>, otherwise: T) -> T {
        answer.unwrap_or_else(|Stopped| {
            self.stopped.set(true);
            otherwise
        })
    }

    /// Is a state the start of a plan that is looked for backwards?
    fn is_now(&self, state: &[Property]) -> Answer<bool> {
        let mut at = 0;
        for p in state {
            if self.planner.now(&mut at, p.id)? != Some(p.value) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn distance_from_now(&self, state: &[Property]) -> Answer<u16> {
        let (mut at, mut count) = (0, 0);
        for p in state {
            match self.planner.now(&mut at, p.id)? {
                // What nobody knows adds nothing
                None => return Ok(0),
                Some(value) => count += (value != p.value) as u16,
            }
        }
        Ok(count)
    }

    /// Leads to `self.to`, if the action can be carried out.
    fn leads_on(&mut self, action: &Action) -> Answer<bool> {
        let (needs, changes) = (action.needs.borrow().clone(), action.changes.borrow().clone());
        let from = self.states.list(self.from);
        if self.planner.backwards {
            return Ok(may_have_led_to(from, needs.list(), changes.list()) && before(from, needs.list(), changes.list(), &mut self.to));
        }
        Ok(self.planner.agrees(from, needs.list())? && self.planner.after(from, changes.list(), &mut self.to)?)
    }

    fn weight(&self) -> Answer<u16> {
        let Some(entry) = self.entry else { return Ok(0) };
        if !entry.weighs_itself {
            // SAFETY: it is in the list, as `add_action` asks for
            return Ok(unsafe { &*entry.action }.weight.get());
        }
        let from = State::from(self.states.list(self.from));
        let (to, from) = (Arc::into_raw(Arc::new(self.to.clone())), Arc::into_raw(Arc::new(from)));
        let weight = (self.planner.calls.weight)(self.planner.me.get(), entry.object, &to, &from);
        // SAFETY: C++ takes a share of its own if it keeps one of them
        unsafe {
            Arc::decrement_strong_count(to);
            Arc::decrement_strong_count(from);
        }
        u16::try_from(weight).map_err(|_| Stopped)
    }
}

impl Problem<u16> for World<'_> {
    fn start(&mut self) -> u32 {
        0
    }
    fn estimate(&self, id: u32) -> u16 {
        if self.stopped.get() {
            return 0;
        }
        let state = self.states.list(id);
        if self.planner.backwards {
            return self.unless_stopped(self.distance_from_now(state), 0);
        }
        let target = self.planner.target.borrow().clone();
        distance(state, target.list())
    }
    fn is_goal(&mut self, id: u32) -> bool {
        if self.stopped.get() {
            return true;
        }
        self.from = id;
        let state = self.states.list(id);
        let is_goal = if self.planner.backwards {
            self.is_now(state)
        } else {
            let target = self.planner.target.borrow().clone();
            self.planner.agrees(state, target.list())
        };
        self.unless_stopped(is_goal, true)
    }
    fn is_limit_reached(&self, _iteration: u32, visited: u32, best: u16) -> bool {
        best == u16::MAX || visited >= MOST_STATES
    }
    fn neighbours(&self) -> u32 {
        self.planner.actions.borrow().len() as u32
    }
    fn neighbour(&mut self, i: u32) -> Option<u32> {
        if self.stopped.get() {
            return None;
        }
        let entry = *self.planner.actions.borrow().get(i as usize)?;
        self.entry = Some(entry);
        // SAFETY: it is in the list, as `add_action` asks for
        let leads_on = self.leads_on(unsafe { &*entry.action });
        self.unless_stopped(leads_on, false).then(|| self.states.number(&self.to))
    }
    fn cost(&self, _i: u32) -> u16 {
        if self.stopped.get() {
            return 0;
        }
        self.unless_stopped(self.weight(), 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A C++ side that has everything in lists: objects are places in them.
    #[derive(Default)]
    struct Game {
        now: RefCell<Vec<bool>>,
        said: RefCell<Vec<String>>,
        fails_at: Cell<usize>,
    }

    impl Game {
        fn say(&self, words: String) -> bool {
            self.said.borrow_mut().push(words);
            self.said.borrow().len() == self.fails_at.get()
        }
        fn said(&self) -> String {
            self.said.take().join(", ")
        }
    }

    fn game<'a>(me: Object) -> &'a Game {
        // SAFETY: the tests keep the game until its planner is gone
        unsafe { &*(me as *const Game) }
    }
    extern "C" fn evaluate(me: Object, evaluator: Object) -> i32 {
        let id = evaluator as usize - 1; // a null pointer would be none
        if game(me).say(format!("is {id}")) { -1 } else { game(me).now.borrow()[id] as i32 }
    }
    extern "C" fn weight(_: Object, action: Object, to: *const *const State, from: *const *const State) -> i32 {
        // SAFETY: as C++ gets them
        let (to, from) = unsafe { (&**to, &**from) };
        action as i32 + to.list().len() as i32 + from.list().len() as i32
    }
    extern "C" fn carry_out(me: Object, action: Object, stage: Stage) -> i32 {
        -(game(me).say(format!("{stage:?} {}", action as usize)) as i32)
    }
    extern "C" fn may_switch(me: Object, from: u32, to: u32) -> i32 {
        if game(me).say(format!("from {from} to {to}")) { -1 } else { (to != 9) as i32 }
    }
    extern "C" fn tell(me: Object, news: News, id: u32) {
        if matches!(news, News::Missing | News::NoPlan) {
            game(me).say(format!("{news:?} {id}"));
        }
    }

    fn state(list: &[(u32, bool)]) -> Arc<State> {
        let mut state = State::default();
        list.iter().for_each(|&(id, value)| state.add(Property { id, value }));
        Arc::new(state)
    }

    fn action(weight: u16, needs: &[(u32, bool)], changes: &[(u32, bool)]) -> Action {
        let action = Action::with_weight(weight);
        *action.needs.borrow_mut() = state(needs);
        *action.changes.borrow_mut() = state(changes);
        action
    }

    /// 1 opens (0), 2 goes in (1) and needs it open, 3 goes in by itself but is dear.
    fn planner(game: &Game, backwards: bool, actions: &[Action; 3]) -> Planner {
        *game.now.borrow_mut() = vec![false, false];
        let calls = Calls { evaluate, weight, carry_out, may_switch, tell };
        let planner = Planner::new(game as *const Game as Object, calls, backwards);
        planner.setup();
        (0..2).for_each(|id| planner.add_evaluator(id, (id as usize + 1) as Object));
        // SAFETY: the actions outlive the planner
        (1..=3).for_each(|id| unsafe { planner.add_action(id, id as usize as Object, &actions[id as usize - 1], false) });
        planner.set_target(state(&[(1, true)]));
        planner
    }

    fn actions() -> [Action; 3] {
        [action(1, &[(0, false)], &[(0, true)]), action(1, &[(0, true)], &[(1, true)]), action(5, &[], &[(1, true)])]
    }

    #[test]
    fn takes_the_cheapest_way_in_both_directions() {
        for backwards in [false, true] {
            let (game, actions) = (Game::default(), actions());
            let planner = planner(&game, backwards, &actions);
            assert_eq!(planner.update(), Ok(()));
            assert_eq!((planner.plan_length(), planner.action.get()), (2, 1));
            assert!(game.said().ends_with("Begin 1, Go 1"));
            // Nothing has changed, so there is no new plan
            assert_eq!(planner.update(), Ok(()));
            assert_eq!(game.said(), "is 0, is 1, Go 1");
            game.now.borrow_mut()[0] = true;
            assert_eq!(planner.update(), Ok(()));
            assert!(game.said().ends_with("from 1 to 2, End 1, Begin 2, Go 2"));
        }
    }

    #[test]
    fn a_switch_can_be_forbidden() {
        let (game, actions) = (Game::default(), actions());
        let planner = planner(&game, false, &actions);
        planner.update().unwrap();
        game.said();
        let quick = action(0, &[], &[(1, true)]);
        // SAFETY: it outlives the planner's next update, after which nothing is asked
        unsafe { planner.add_action(9, 9 as Object, &quick, false) };
        planner.update().unwrap();
        assert!(game.said().ends_with("from 1 to 9, Go 1"));
    }

    #[test]
    fn without_a_plan_nothing_is_done() {
        let (game, actions) = (Game::default(), actions());
        let planner = planner(&game, false, &actions);
        (1..=3).for_each(|id| assert!(planner.take_action(id).is_some()));
        planner.update().unwrap();
        assert_eq!(game.said(), "is 1, NoPlan 0");
        planner.set_target(state(&[(7, true)]));
        planner.update().unwrap();
        planner.set_target(state(&[(7, false)]));
        planner.update().unwrap();
        assert_eq!(game.said(), "Missing 7, NoPlan 0, NoPlan 0");
    }

    #[test]
    fn an_exception_ends_everything_at_once() {
        for fails_at in 1..6 {
            let (game, actions) = (Game::default(), actions());
            let planner = planner(&game, true, &actions);
            game.fails_at.set(fails_at);
            let result = planner.update();
            let said = game.said.borrow().len();
            assert_eq!(result.is_err(), said == fails_at, "{said}");
            assert!(said <= fails_at);
            // The next time goes on as if nothing had been
            game.fails_at.set(0);
            game.said();
            assert_eq!(planner.update(), Ok(()));
        }
    }

    #[test]
    fn an_action_can_say_what_it_costs() {
        let (game, actions) = (Game::default(), actions());
        let planner = planner(&game, false, &actions);
        (1..=2).for_each(|id| assert!(planner.take_action(id).is_some()));
        // SAFETY: as in `planner`
        unsafe { planner.add_action(1, 1 as Object, &actions[2], true) };
        planner.update().unwrap();
        assert_eq!(planner.action.get(), 1); // 1 and what it leads to, not 5
    }
}

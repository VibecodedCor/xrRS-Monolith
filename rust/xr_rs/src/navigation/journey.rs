//! `CMovementManager`: where somebody is on the way, from "go there" to the end of the path. Ported from
//! `src/xrGame/movement_manager*.cpp`, `level_path_builder.h` and the managers of the ways over the level and between
//! levels (`abstract_path_manager_inline.h`, `game_path_manager_inline.h`, `game_location_selector_inline.h`).
//!
//! [`Journey::go_on`] takes the next stage of a path: choose a place, build the way between levels, over the level and then
//! the smooth one ([`super::travel`]), or wait. What only the game can answer or do it does not call: it returns the next question or order,
//! C++ carries it out and comes again with the answer. So a script that fails on the way fails in C++ and never inside
//! Rust. Each time the stages are taken again from their beginning with all answers so far, and whatever they looked up or
//! did here stands among the answers, so that it is done only once.
//!
//! Another thread may build the way while the game looks at it, as it always could. So nothing here is borrowed for longer
//! than one look, and nothing panics.

use super::ffi::{game, list, with, CGame, CLevel};
use super::following::{wander, Wanderer};
use super::game_graph::GameGraph;
use super::note_outside;
use super::patrol::Patrol;
use super::smooth_way::SmoothWay;
use super::steering_ffi::CNpc;
use crate::math::{Vec3, EPS_L, EPS_S};
use core::cell::{Cell, UnsafeCell};
use core::ptr::null;

const NOWHERE: u32 = u32::MAX;

// ---- ways from cell to cell ---------------------------------------------------------------------

/// `SRoute`: a way over the cells of the level or the places of the game. C++ reads the public part of it.
#[repr(C)]
pub struct Route {
    cells: Cell<*const u32>,
    count: Cell<u32>,
    /// Where it is to go
    pub(super) dest: Cell<u32>,
    /// Which of its cells comes next
    next: Cell<u32>,
    /// Is it still what is wanted?
    pub(super) is_actual: Cell<bool>,
    pub(super) has_failed: Cell<bool>,

    /// From where to where there was no way the last time
    no_way: Cell<(u32, u32)>,
    way: UnsafeCell<Vec<u32>>,
    aside: UnsafeCell<Vec<u32>>,
}

impl Default for Route {
    fn default() -> Route {
        Route {
            cells: null::<u32>().into(),
            count: 0.into(),
            dest: NOWHERE.into(),
            next: NOWHERE.into(),
            is_actual: false.into(),
            has_failed: false.into(),
            no_way: (NOWHERE, NOWHERE).into(),
            way: Vec::new().into(),
            aside: Vec::new().into(),
        }
    }
}

impl Route {
    pub(super) fn cells(&self) -> &[u32] {
        // SAFETY: `change` keeps both up to date, see above.
        unsafe { list(self.cells.get(), self.count.get()) }
    }

    fn change(&self, f: impl FnOnce(&mut Vec<u32>)) {
        // SAFETY: nobody on this thread looks at it now.
        let way = unsafe { &mut *self.way.get() };
        f(way);
        self.cells.set(way.as_ptr());
        self.count.set(way.len() as u32);
    }

    /// `reinit`
    fn begin_again(&self) {
        self.is_actual.set(false);
        self.has_failed.set(false);
        self.next.set(NOWHERE);
        self.dest.set(NOWHERE);
        self.change(Vec::clear);
        self.forget_no_way();
    }

    /// `on_restrictions_change`: there may be a way now.
    pub fn forget_no_way(&self) {
        self.no_way.set((NOWHERE, NOWHERE));
    }

    /// `set_dest_vertex`
    pub fn go_to(&self, cell: u32) {
        if self.dest.replace(cell) != cell {
            self.is_actual.set(false);
        }
    }

    /// Another end, and it stays on its way
    pub(super) fn end_at(&self, cell: u32) {
        self.dest.set(cell);
    }

    /// `make_inactual`
    pub fn outdate(&self) {
        self.is_actual.set(false);
    }

    /// `failed`: was there no way the last time?
    pub fn has_failed(&self) -> bool {
        self.has_failed.get()
    }

    /// Where it is to go
    pub fn dest(&self) -> u32 {
        self.dest.get()
    }

    /// What a search has found, before [`Route::searched`]
    pub fn take(&self, cells: &[u32]) {
        self.change(|way| {
            way.clear();
            way.extend_from_slice(cells);
        });
    }

    /// The same search failed the last time, so it need not be done again.
    pub fn is_no_way(&self, from: u32, to: u32) -> bool {
        self.no_way.get() == (from, to)
    }

    /// `build_path`, after the search. If there is no way, the old one stays.
    pub fn searched(&self, from: u32, to: u32, found: bool) {
        self.has_failed.set(!found);
        self.is_actual.set(found);
        self.next.set(NOWHERE);
        if !found {
            self.no_way.set((from, to));
        }
    }

    /// The way that was put aside takes its place, and the other way round.
    pub fn exchange(&self) {
        // SAFETY: as in `change`.
        self.change(|way| core::mem::swap(way, unsafe { &mut *self.aside.get() }));
    }

    fn next_cell(&self) -> u32 {
        self.cells().get(self.next.get() as usize).copied().unwrap_or_else(|| {
            note_outside();
            NOWHERE
        })
    }

    /// The smooth way goes over all cells of the level at once.
    fn go_to_last(&self) {
        self.next.set(self.count.get().wrapping_sub(1));
    }

    fn is_at_last(&self) -> bool {
        self.next.get() == self.count.get().wrapping_sub(1)
    }

    /// Between levels it goes from place to place, and the first place is where it starts.
    fn go_to_next(&self) {
        self.next.set(match self.next.get() {
            NOWHERE => (self.count.get() >= 2) as u32,
            next => next.wrapping_add(1),
        });
    }
}

// ---- somebody on the way ------------------------------------------------------------------------

/// `EPathState`
pub type State = u32;
pub const SELECT_GAME_VERTEX: State = 0;
pub const BUILD_GAME_PATH: State = 1;
pub const CONTINUE_GAME_PATH: State = 2;
pub const SELECT_PATROL_POINT: State = 3;
pub const BUILD_LEVEL_PATH: State = 4;
pub const CONTINUE_LEVEL_PATH: State = 5;
pub const BUILD_DETAIL_PATH: State = 6;
pub const PATH_VERIFICATION: State = 7;
pub const PATH_COMPLETED: State = 8;
pub const TELEPORT: State = 9;
pub const NOTHING: State = u32::MAX;

/// `EPathType`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    GamePath,
    LevelPath,
    PatrolPath,
    NoPath,
}

impl Goal {
    pub fn of(kind: u32) -> Goal {
        match kind {
            0 => Goal::GamePath,
            1 => Goal::LevelPath,
            2 => Goal::PatrolPath,
            _ => Goal::NoPath,
        }
    }
}

/// `eSelectionTypeRandomBranching`: without a task the next place is a random one. With any other type somebody tells it.
const WANDERS: u32 = 1;
/// `eSelectionTypeMask`
const IS_TOLD: u32 = 0;

/// `SJourney`: C++ reads the public part of it and sets some.
#[repr(C)]
pub struct Journey {
    level: *const Route,
    game: *const Route,
    patrol: *const Patrol,
    /// The smooth way, which C++ has for itself
    smooth: Cell<*const SmoothWay>,
    /// `EPathType`
    goal: Cell<u32>,
    state: Cell<State>,
    /// `ESelectionType`
    choice: Cell<u32>,
    /// The place of the game before the one where it wanders to
    previous: Cell<u32>,
    /// The next way over the level: from where, to where, and when it may be tried
    pub(super) from: Cell<u32>,
    pub(super) to: Cell<u32>,
    retry_at: Cell<u32>,
    speed: Cell<f32>,
    wanted_speed: Cell<f32>,
    /// For so many frames it goes on over the old path, although its zones have changed.
    smooth_frames: Cell<u32>,
    is_actual: Cell<bool>,
    is_enabled: Cell<bool>,
    at_once: Cell<bool>,
    /// Another thread builds the path.
    pub(super) waits: Cell<bool>,
    extrapolates: Cell<bool>,
    goes_on: Cell<bool>,

    /// The end of the next way over the level, if it is not just a cell
    place: Cell<Option<Vec3>>,
    to_extrapolate: Cell<bool>,
    disabled_at: Cell<Vec3>,
}

impl Journey {
    /// Which way the smooth way leads now
    pub(crate) fn direction(&self) -> Option<Vec3> {
        // SAFETY: C++ has it as long as this.
        unsafe { self.smooth.get().as_ref() }?.direction()
    }

    /// How fast it goes with a kind of movement
    pub(crate) fn learns(&self, speed: super::detail_path::Velocity) {
        // SAFETY: C++ has it as long as this.
        if let Some(way) = unsafe { self.smooth.get().as_ref() } {
            way.learn(speed);
        }
    }

    pub fn new() -> Journey {
        Journey {
            level: Box::into_raw(Box::default()),
            game: Box::into_raw(Box::default()),
            patrol: Box::into_raw(Box::default()),
            smooth: null::<SmoothWay>().into(),
            goal: 3.into(),
            state: NOTHING.into(),
            choice: WANDERS.into(),
            previous: NOWHERE.into(),
            from: NOWHERE.into(),
            to: NOWHERE.into(),
            retry_at: 0.into(),
            speed: 0.0.into(),
            wanted_speed: 0.0.into(),
            smooth_frames: 0.into(),
            is_actual: true.into(),
            is_enabled: true.into(),
            at_once: false.into(),
            waits: false.into(),
            extrapolates: false.into(),
            goes_on: false.into(),
            place: None.into(),
            to_extrapolate: false.into(),
            disabled_at: Vec3::ZERO.into(),
        }
    }

    pub fn level(&self) -> &Route {
        // SAFETY: from `new`, and only `drop` takes it away.
        unsafe { &*self.level }
    }

    pub(super) fn game(&self) -> &Route {
        // SAFETY: as in `level`.
        unsafe { &*self.game }
    }

    pub fn patrol(&self) -> &Patrol {
        // SAFETY: as in `level`.
        unsafe { &*self.patrol }
    }

    pub fn smooth(&self) -> &SmoothWay {
        // SAFETY: C++ sets it before anything else and keeps it as long as this.
        unsafe { &*self.smooth.get() }
    }

    /// `reinit`
    pub fn begin_again(&self, place: Vec3) {
        self.speed.set(0.0);
        self.goal.set(3);
        self.state.set(NOTHING);
        self.is_actual.set(true);
        self.wanted_speed.set(0.0);
        self.at_once.set(false);
        self.smooth_frames.set(0);
        self.goes_on.set(false);
        self.enable(true, place);
        self.choice.set(WANDERS);
        self.previous.set(NOWHERE);
        self.game().begin_again();
        self.level().begin_again();
    }

    /// `enable_movement`: `place` is where it stands. If it was moved meanwhile, it needs another path.
    pub fn enable(&self, yes: bool, place: Vec3) {
        if !yes && self.is_enabled.get() {
            self.disabled_at.set(place);
        } else if yes && !self.is_enabled.get() && !place.similar(self.disabled_at.get(), EPS_L) {
            self.is_actual.set(false);
        }
        self.is_enabled.set(yes);
    }

    pub fn is_enabled(&self) -> bool {
        self.is_enabled.get()
    }

    /// Does it go along its way, or at least want to?
    pub fn is_under_way(&self) -> bool {
        !self.smooth().is_over_at(true, self.smooth().at()) && self.is_enabled.get()
    }

    /// How fast it goes, as physics has it
    pub fn speed(&self) -> f32 {
        self.speed.get()
    }

    /// `set_desirable_speed`
    pub fn want_speed(&self, speed: f32) {
        self.wanted_speed.set(speed);
    }

    pub(crate) fn set_speed(&self, speed: f32) {
        self.speed.set(speed);
    }

    pub(crate) fn wanted_speed(&self) -> f32 {
        self.wanted_speed.get()
    }

    pub(super) fn state(&self) -> State {
        self.state.get()
    }

    /// Does another thread build the way?
    pub(super) fn waits(&self) -> bool {
        self.waits.get()
    }

    pub(super) fn set_waits(&self, yes: bool) {
        self.waits.set(yes);
    }

    pub(super) fn is_at_once(&self) -> bool {
        self.at_once.get()
    }

    pub(super) fn set_at_once(&self, yes: bool) {
        self.at_once.set(yes);
    }

    pub(super) fn retry_at(&self) -> u32 {
        self.retry_at.get()
    }

    pub(crate) fn goes_between_levels(&self) -> bool {
        self.goal.get() == Goal::GamePath as u32
    }

    /// Before anything else. Whoever gives it takes it away again.
    pub(super) fn keep_smooth(&self, way: *const SmoothWay) {
        self.smooth.set(way);
    }

    /// Has the way over the level failed? Nobody hears of it twice.
    pub fn forget_failure(&self) -> bool {
        self.level().has_failed.replace(false)
    }

    // ---- what is wanted

    fn want<T: Copy + PartialEq>(&self, what: &Cell<T>, value: T) {
        if what.replace(value) != value {
            self.is_actual.set(false);
        }
    }

    /// `set_path_type`
    pub fn aim_at(&self, goal: Goal) {
        self.want(&self.goal, goal as u32);
    }

    /// `extrapolate_path`
    pub fn extrapolate(&self, yes: bool) {
        self.want(&self.extrapolates, yes);
    }

    /// `set_level_dest_vertex`
    pub fn go_to_cell(&self, cell: u32) {
        self.go_there(self.level(), cell);
    }

    /// To a place of the game, or anywhere
    pub fn go_between_levels(&self, place: Option<u16>) {
        if let Some(place) = place {
            self.go_there(self.game(), place.into());
        }
        self.choice.set(if place.is_some() { IS_TOLD } else { WANDERS });
    }

    fn go_there(&self, route: &Route, to: u32) {
        route.go_to(to);
        self.is_actual.set(self.is_actual.get() && route.is_actual.get());
    }

    /// `set_build_path_at_once`
    pub fn hurry(&self) {
        self.at_once.set(true);
    }

    /// `set_game_dest_vertex`
    pub fn go_to_point(&self, point: u32) {
        self.go_there(self.game(), point);
    }

    /// `set_selection_type`: how the next place on the way between levels is found, `ESelectionType`
    pub fn choose_by(&self, kind: u32) {
        self.choice.set(kind);
    }

    /// `on_restrictions_change`
    pub fn zones_changed(&self, smooth_frames: u32) {
        self.is_actual.set(false);
        self.smooth_frames.set(smooth_frames);
        self.goes_on.set(false);
        self.level().forget_no_way();
    }

    /// `path_completed`
    pub fn is_completed(&self) -> bool {
        self.state.get() == PATH_COMPLETED && self.is_actual.get()
    }

    /// `actual`: is it on the way to where it is to go now?
    pub fn is_actual(&self) -> bool {
        self.is_actual.get()
    }

    /// `actual_all`
    pub fn is_all_actual(&self) -> bool {
        let is_level_actual = self.level().is_actual.get();
        let before = match Goal::of(self.goal.get()) {
            Goal::GamePath => self.game().is_actual.get() && is_level_actual,
            Goal::LevelPath => is_level_actual,
            Goal::PatrolPath => self.patrol().is_actual.get() && is_level_actual,
            Goal::NoPath => true,
        };
        self.is_actual.get() && before && self.smooth().is_actual()
    }

    // ---- each frame

    /// May it go on over the old path until there is another?
    /// Its ways have to be found anew.
    pub(crate) fn is_outdated(&self) {
        self.level().is_actual.set(false);
        self.smooth().outdate();
    }

    pub fn count_frame(&self) {
        let frames = self.smooth_frames.get();
        let goes_on = !self.is_actual.get() && frames > 0 && self.smooth().is_on_the_way();
        self.goes_on.set(goes_on);
        if goes_on {
            self.smooth_frames.set(frames - 1);
        } else if self.is_actual.get() {
            self.smooth_frames.set(0);
        }
    }

    /// `move_along_path`: does it move at all?
    pub fn moves(&self) -> bool {
        self.is_enabled.get()
            && (self.is_actual.get() || self.goes_on.get())
            && self.smooth().is_on_the_way()
            && !(self.wanted_speed.get().abs() < EPS_S)
    }

    // ---- the ways

    /// `CLevelPathBuilder::setup`: the next way over the level. If it is to end at a place and not just in a cell, that is `place`.
    pub fn plan(&self, from: u32, to: u32, extrapolates: bool, place: Option<Vec3>) {
        self.from.set(from);
        self.to.set(to);
        self.to_extrapolate.set(extrapolates);
        self.place.set(place);
    }

    /// There is a way over the level, so the smooth one is next.
    pub fn found_way(&self, walker: &Walker) {
        self.level().go_to_last();
        self.state.set(BUILD_DETAIL_PATH);
        self.smooth().begin_at(walker.place, walker.direction, self.to_extrapolate.get());
        if let Some(place) = self.place.get() {
            self.smooth().go_to(place);
        }
    }

    /// There is no way over the level. It may be tried again at `retry_at`.
    pub fn found_no_way(&self, retry_at: u32) {
        self.retry_at.set(retry_at);
        self.state.set(BUILD_LEVEL_PATH);
    }

    pub fn smooth_way_built(&self) {
        self.state.set(if self.smooth().has_failed() { BUILD_LEVEL_PATH } else { PATH_VERIFICATION });
    }

    /// `select_location`: somebody without a task goes to a random place.
    pub fn choose_place(&self, graph: &GameGraph, level: u8, start: u32, terrains: &[[u8; 4]], npc: &mut impl Wanderer) {
        if self.previous.get() >= graph.vertices().len() as u32 {
            self.previous.set(start);
        }
        self.game().dest.set(wander(graph, level, start, self.previous.get(), terrains, npc));
        self.previous.set(start);
    }

    /// `update_path`: true with the next step in `talk` if C++ has to do something before it goes on.
    pub fn go_on(&self, walker: &Walker, talk: &mut Talk) -> bool {
        let mut stages = Stages { journey: self, walker, talk, at: 0, waits: false };
        // `None` says that an answer is missing, and then there is a question
        let _ = stages.go_on();
        stages.waits
    }
}

impl Drop for Journey {
    fn drop(&mut self) {
        // SAFETY: they are from `new`.
        unsafe {
            drop(Box::from_raw(self.level.cast_mut()));
            drop(Box::from_raw(self.game.cast_mut()));
            drop(Box::from_raw(self.patrol.cast_mut()));
        }
    }
}

// ---- stages -------------------------------------------------------------------------------------

/// `EJourneyStep`: what C++ is asked or told. Questions are answered with 0 or 1, or with the number of a cell of the level.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    // May this be left to another thread?
    MayDeferLevelWay,
    MayDeferSmoothWay,
    /// Does it go on past the next point of its patrol? A script may answer.
    DoesPatrolGoOn,

    ReportNoGameWay,
    /// The value is a place of the game.
    Teleport,
    /// The value is the cell that is no good.
    ReportBadCell,
    ReportBadAllowedCell,
    /// This tells a script and may leave the patrol completed.
    ChoosePatrolPoint,
    DeferLevelWay,
    BuildLevelWay,
    DeferSmoothWay,
    BuildSmoothWay,
}

/// `SWalker`: who is on the way, and where it is
#[repr(C)]
pub struct Walker {
    pub(super) level: *const CLevel,
    /// Only on the way between levels
    pub(super) game: *const CGame,
    /// The place of the game where it is
    pub(super) game_vertex: u32,
    /// The cell where it stands
    pub(super) cell: u32,
    pub(super) place: Vec3,
    /// Where its body looks
    pub(super) direction: Vec3,
    /// Its zones, and whether they are still those that it knew when it last looked for a way
    pub(super) npc: *const CNpc,
    pub(super) are_zones_actual: *mut bool,
    /// Where it may wander, only on the way between levels
    pub(super) terrains: *const [u8; 4],
    pub(super) terrain_count: u32,
    /// The number of the level where the cells are
    pub(super) level_id: u32,
    pub(super) now: u32,
}

impl Walker {
    /// `None` if the level has no such cell
    pub(super) fn cell_place(&self, cell: u32) -> Option<Vec3> {
        // SAFETY: C++ promises that the graphs are there.
        unsafe { with(self.level, |graph| graph.valid(cell).then(|| graph.position(cell))) }
    }

    pub(super) fn level(&self) -> *const CLevel {
        self.level
    }

    pub(super) fn npc(&self) -> &CNpc {
        // SAFETY: C++ promises that it is there.
        unsafe { &*self.npc }
    }

    fn may_enter(&self, cell: u32) -> bool {
        self.npc().allow_cell(cell)
    }

    fn are_zones_actual(&self) -> bool {
        // SAFETY: as above. C++ writes to it as well, on this thread.
        unsafe { self.are_zones_actual.read() }
    }

    fn accept_zones(&self) {
        // SAFETY: as above
        unsafe { self.are_zones_actual.write(true) }
    }

    /// The level of a place of the game, and the cell there
    fn game_place(&self, id: u32) -> (u32, u32) {
        // SAFETY: as above.
        let graph = unsafe { game(self.game) }.unwrap_or(GameGraph::NOTHING);
        let place = graph.vertex(id);
        (place.level_id() as u32, place.level_vertex_id())
    }
}

/// `SJourneyTalk`: C++ keeps what was said so far. It begins with nothing but the first three, which stay as they were when it
/// began, even if a script gives somebody another goal meanwhile.
#[repr(C)]
pub struct Talk {
    goal: u32,
    state: State,
    at_once: u32,
    step: Step,
    value: u32,
    count: u32,
    answers: [u32; 64],
}

impl Talk {
    pub(super) fn new(journey: &Journey) -> Talk {
        Talk { goal: journey.goal.get(), state: journey.state.get(), at_once: journey.at_once.get().into(), step: Step::MayDeferLevelWay, value: 0, count: 0, answers: [0; 64] }
    }

    /// What it wants to know or have done
    pub(super) fn question(&self) -> (Step, u32) {
        (self.step, self.value)
    }

    pub(super) fn answer(&mut self, answer: u32) {
        if let Some(place) = self.answers.get_mut(self.count as usize) {
            *place = answer;
            self.count += 1;
        }
    }
}

struct Stages<'a> {
    journey: &'a Journey,
    walker: &'a Walker,
    talk: &'a mut Talk,
    at: u32,
    waits: bool,
}

impl<'a> Stages<'a> {
    // ---- questions and answers

    fn said(&mut self) -> Option<u32> {
        let at = self.at;
        self.at += 1;
        (at < self.talk.count).then(|| self.talk.answers.get(at as usize).copied())?
    }

    /// `None` until C++ has answered
    fn ask_about(&mut self, step: Step, value: u32) -> Option<u32> {
        let answer = self.said();
        if answer.is_none() && self.talk.count < self.talk.answers.len() as u32 {
            (self.talk.step, self.talk.value) = (step, value);
            self.waits = true;
        }
        answer
    }
    fn ask(&mut self, step: Step) -> Option<bool> {
        Some(self.ask_about(step, 0)? != 0)
    }
    fn tell(&mut self, step: Step) -> Option<()> {
        self.ask_about(step, 0).map(|_| ())
    }

    /// Something that is known or done here, but only once
    fn own(&mut self, f: impl FnOnce(&'a Journey, &'a Walker) -> u32) -> Option<u32> {
        if let Some(answer) = self.said() {
            return Some(answer);
        }
        let place = self.talk.answers.get_mut(self.talk.count as usize)?;
        *place = f(self.journey, self.walker);
        self.talk.count += 1;
        Some(*place)
    }
    fn is(&mut self, f: impl FnOnce(&'a Journey) -> bool) -> Option<bool> {
        Some(self.own(|journey, _| f(journey) as u32)? != 0)
    }
    fn act(&mut self, f: impl FnOnce(&'a Journey, &'a Walker)) -> Option<()> {
        self.own(|journey, walker| {
            f(journey, walker);
            0
        })
        .map(|_| ())
    }

    fn become_(&mut self, state: State) -> Option<State> {
        self.act(|journey, _| journey.state.set(state))?;
        Some(state)
    }
    fn is_level_way_actual(&mut self) -> Option<bool> {
        self.is(|journey| journey.level().is_actual.get())
    }
    fn is_game_way_actual(&mut self) -> Option<bool> {
        self.is(|journey| journey.game().is_actual.get())
    }
    fn is_patrol_actual(&mut self) -> Option<bool> {
        self.is(|journey| journey.patrol().is_actual.get())
    }
    fn is_patrol_completed(&mut self) -> Option<bool> {
        self.is(|journey| journey.patrol().is_completed.get())
    }
    fn is_smooth_way_actual(&mut self) -> Option<bool> {
        self.is(|journey| journey.smooth().is_actual())
    }
    fn is_smooth_way_over(&mut self) -> Option<bool> {
        self.is(|journey| journey.smooth().is_over())
    }
    fn is_level_way_over(&mut self) -> Option<bool> {
        self.is(|journey| journey.level().is_at_last())
    }

    // ---- what comes next

    fn go_on(&mut self) -> Option<()> {
        let goal = Goal::of(self.talk.goal);
        let mut state = self.talk.state;
        if self.own(|_, walker| walker.are_zones_actual().into())? == 0 {
            self.act(|journey, _| journey.is_actual.set(false))?;
        }
        self.act(|_, walker| walker.accept_zones())?;
        if !self.is(|journey| journey.is_actual.get())? {
            self.act(|journey, _| {
                journey.game().is_actual.set(false);
                journey.level().is_actual.set(false);
                journey.patrol().outdate();
            })?;
            state = self.become_(match goal {
                Goal::GamePath => SELECT_GAME_VERTEX,
                Goal::LevelPath => BUILD_LEVEL_PATH,
                Goal::PatrolPath => SELECT_PATROL_POINT,
                Goal::NoPath => NOTHING,
            })?;
            if goal == Goal::LevelPath {
                self.move_out_of_forbidden()?;
            }
            self.act(|journey, _| journey.is_actual.set(true))?;
        }
        match goal {
            Goal::GamePath => self.game_path(state),
            Goal::LevelPath => self.level_path(state),
            Goal::PatrolPath => self.patrol_path(state),
            Goal::NoPath => Some(()),
        }
    }

    /// A target in a forbidden zone moves to the nearest allowed place.
    fn move_out_of_forbidden(&mut self) -> Option<()> {
        let target = self.own(|journey, _| journey.level().dest.get())?;
        if self.walker.cell_place(target).is_none() {
            return Some(());
        }
        self.act(|journey, walker| {
            let Some(place) = walker.cell_place(target) else { return };
            if !walker.may_enter(target) {
                // Where it finds none the smooth way ends as before
                let (cell, place) = walker.npc().nearest_or(place, journey.smooth().dest());
                journey.level().go_to(cell);
                journey.smooth().go_to(place);
            } else if !walker.npc().allow_place(journey.smooth().dest()) {
                journey.smooth().go_to(place);
            }
        })
    }

    /// `true`: the way over the level is being built, by this thread or later by another.
    fn build_level_way(&mut self) -> Option<bool> {
        if self.ask(Step::MayDeferLevelWay)? {
            self.tell(Step::DeferLevelWay)?;
            return Some(true);
        }
        self.tell(Step::BuildLevelWay)?;
        Some(false)
    }

    /// The last two stages of every kind of path, from `CONTINUE_LEVEL_PATH` or `BUILD_DETAIL_PATH`
    fn build_smooth_way(&mut self, state: State, goal: Goal) -> Option<()> {
        if state != BUILD_DETAIL_PATH {
            self.act(|journey, _| journey.level().go_to_last())?;
            self.become_(BUILD_DETAIL_PATH)?;
        }
        match goal {
            Goal::PatrolPath => {
                let goes_on = self.ask(Step::DoesPatrolGoOn)?;
                self.act(|journey, walker| {
                    journey.smooth().begin_at(walker.place, walker.direction, goes_on);
                    journey.smooth().go_to(journey.patrol().place.get());
                })?
            }
            Goal::GamePath => self.act(|journey, walker| {
                journey.smooth().begin_at(walker.place, walker.direction, true);
                if let Some(place) = walker.cell_place(journey.level().next_cell()) {
                    journey.smooth().go_to(place);
                }
            })?,
            _ => self.act(|journey, walker| journey.smooth().begin_at(walker.place, walker.direction, journey.extrapolates.get()))?,
        }
        let step = if self.ask(Step::MayDeferSmoothWay)? { Step::DeferSmoothWay } else { Step::BuildSmoothWay };
        self.tell(step)
    }

    fn game_path(&mut self, mut state: State) -> Option<()> {
        if state != TELEPORT {
            if !self.is_level_way_actual()? && state > BUILD_LEVEL_PATH {
                state = self.become_(BUILD_LEVEL_PATH)?;
            }
            if !self.is_game_way_actual()? && state > BUILD_GAME_PATH {
                state = self.become_(BUILD_GAME_PATH)?;
            }
        }
        // Is the place that was chosen still good? Whoever wanders needs another one at the end.
        let is_place_actual = |journey: &Journey| journey.choice.get() != WANDERS || !journey.is_completed();
        match state {
            SELECT_GAME_VERTEX | BUILD_GAME_PATH | CONTINUE_GAME_PATH | BUILD_LEVEL_PATH => {}
            CONTINUE_LEVEL_PATH | BUILD_DETAIL_PATH => return self.build_smooth_way(state, Goal::GamePath),
            PATH_VERIFICATION => {
                if !self.is(is_place_actual)? {
                    self.become_(SELECT_GAME_VERTEX)?;
                } else if !self.is_game_way_actual()? {
                    self.become_(BUILD_GAME_PATH)?;
                } else if !self.is_level_way_actual()? || !self.is_smooth_way_actual()? {
                    self.become_(BUILD_LEVEL_PATH)?;
                } else if self.is_smooth_way_over()? {
                    self.become_(CONTINUE_LEVEL_PATH)?;
                    if self.is_level_way_over()? {
                        self.become_(CONTINUE_GAME_PATH)?;
                        if self.is(|journey| journey.game().is_at_last())? {
                            self.become_(PATH_COMPLETED)?;
                        }
                    }
                }
                return Some(());
            }
            PATH_COMPLETED => {
                if !self.is(is_place_actual)? {
                    self.become_(SELECT_GAME_VERTEX)?;
                }
                return Some(());
            }
            _ => return Some(()),
        }
        if state == SELECT_GAME_VERTEX {
            if self.is(|journey| journey.choice.get() == WANDERS)? {
                self.act(Journey::choose_place_for)?;
            }
            state = self.become_(BUILD_GAME_PATH)?;
        }
        if state == BUILD_GAME_PATH {
            self.act(Journey::build_game_way)?;
            if self.is(|journey| journey.game().has_failed.get())? {
                return self.tell(Step::ReportNoGameWay);
            }
            state = self.become_(CONTINUE_GAME_PATH)?;
        }
        if state == CONTINUE_GAME_PATH {
            let place = self.own(|journey, _| {
                journey.game().go_to_next();
                journey.game().next_cell()
            })?;
            if self.walker.game_place(place).0 != self.walker.game_place(self.walker.game_vertex).0 {
                self.become_(TELEPORT)?;
                return self.ask_about(Step::Teleport, place).map(|_| ());
            }
            self.become_(BUILD_LEVEL_PATH)?;
        }

        let mut cell = self.own(|journey, walker| walker.game_place(journey.game().next_cell()).1)?;
        if self.walker.cell_place(cell).is_none() {
            return self.ask_about(Step::ReportBadCell, cell).map(|_| ());
        }
        cell = self.own(|_, walker| match walker.cell_place(cell) {
            Some(place) if !walker.may_enter(cell) => walker.npc().nearest_or(place, Vec3::ZERO).0,
            _ => cell,
        })?;
        let Some(place) = self.walker.cell_place(cell) else {
            return self.ask_about(Step::ReportBadAllowedCell, cell).map(|_| ());
        };
        self.act(|journey, walker| journey.plan(walker.cell, cell, true, Some(place)))?;
        self.build_level_way()?;
        Some(())
    }

    fn level_path(&mut self, mut state: State) -> Option<()> {
        if !self.is_level_way_actual()? && state > BUILD_LEVEL_PATH {
            state = self.become_(BUILD_LEVEL_PATH)?;
        }
        match state {
            BUILD_LEVEL_PATH => {
                self.act(|journey, walker| journey.plan(walker.cell, journey.level().dest.get(), journey.extrapolates.get(), None))?;
                // Without any way, not even an old one, there is nothing to go on with
                if self.build_level_way()? || self.talk.at_once == 0 || self.is(|journey| journey.level().count.get() == 0)? {
                    return Some(());
                }
                self.build_smooth_way(CONTINUE_LEVEL_PATH, Goal::LevelPath)?;
            }
            CONTINUE_LEVEL_PATH | BUILD_DETAIL_PATH => self.build_smooth_way(state, Goal::LevelPath)?,
            PATH_VERIFICATION | PATH_COMPLETED => {
                if !self.is_level_way_actual()? || !self.is_smooth_way_actual()? {
                    self.become_(BUILD_LEVEL_PATH)?;
                } else if state == PATH_VERIFICATION && self.is_smooth_way_over()? {
                    self.become_(CONTINUE_LEVEL_PATH)?;
                    if self.is_level_way_over()? {
                        self.become_(PATH_COMPLETED)?;
                    }
                }
            }
            _ => {}
        }
        Some(())
    }

    fn patrol_path(&mut self, mut state: State) -> Option<()> {
        if !self.is_level_way_actual()? && state > BUILD_LEVEL_PATH {
            state = self.become_(BUILD_LEVEL_PATH)?;
        }
        if !self.is_patrol_actual()? && state > SELECT_PATROL_POINT {
            state = self.become_(SELECT_PATROL_POINT)?;
        }
        match state {
            SELECT_PATROL_POINT | BUILD_LEVEL_PATH => {
                if state == SELECT_PATROL_POINT {
                    self.tell(Step::ChoosePatrolPoint)?;
                    if self.is_patrol_completed()? {
                        return self.become_(PATH_COMPLETED).map(|_| ());
                    }
                    self.become_(BUILD_LEVEL_PATH)?;
                }
                let goes_on = self.ask(Step::DoesPatrolGoOn)?;
                self.act(|journey, walker| journey.plan(walker.cell, journey.level().dest.get(), goes_on, Some(journey.patrol().place.get())))?;
                self.build_level_way()?;
            }
            CONTINUE_LEVEL_PATH | BUILD_DETAIL_PATH => self.build_smooth_way(state, Goal::PatrolPath)?,
            PATH_VERIFICATION => {
                if !self.is_patrol_actual()? {
                    self.become_(SELECT_PATROL_POINT)?;
                } else if !self.is_level_way_actual()? || !self.is_smooth_way_actual()? {
                    self.become_(BUILD_LEVEL_PATH)?;
                } else if self.is_smooth_way_over()? {
                    self.become_(CONTINUE_LEVEL_PATH)?;
                    if self.is_level_way_over()? {
                        self.become_(SELECT_PATROL_POINT)?;
                        if self.is_patrol_completed()? {
                            self.become_(PATH_COMPLETED)?;
                        }
                    }
                }
            }
            PATH_COMPLETED => {
                if !self.is_patrol_actual()? {
                    self.become_(SELECT_PATROL_POINT)?;
                }
            }
            _ => {}
        }
        Some(())
    }
}

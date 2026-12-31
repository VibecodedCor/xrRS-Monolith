//! Where a stalker shall be and what he does on the way: `stalker_movement_params`, which there is twice, for what is
//! wanted of him and for what he does, and `stalker_movement_manager_base`, which makes the second of the first and has
//! him follow his path.
//!
//! The classes of C++ read [`Orders`] in place. They also say which smart cover or loophole has a name, and which
//! loophole of a cover is the best, since a rule of the game is asked for that.

use super::in_covers::Visit;
use super::smart_covers::{Cover, Loophole, Name};
use crate::math::{Vec3, EPS_L, PI, PI_DIV_2, PI_DIV_8, PI_MUL_2};
use crate::navigation::ffi::{with, CLevel};
use crate::navigation::detail_path::Point;
use crate::navigation::journey::{Goal, Journey};
use crate::navigation::smooth_way::{SmoothWay, Wish};
use crate::navigation::steering::{self, Aim, Pace, Spot};
use crate::navigation::steering_ffi::CNpc;
use crate::npc_memory::Object;
use crate::stop::if_thrown;
use core::cell::Cell;
use crate::configs::Config;
use crate::navigation::detail_path::Velocity;
use crate::weather_config::Section;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;

// `EBodyState`, `EMovementType`, `EMentalState`
pub(super) const STANDS: u32 = 1;
const WALKS: u32 = 0;
pub(super) const RUNS: u32 = 1;
pub(super) const WAITS: u32 = 2;
pub(crate) const IN_DANGER: u32 = 0;
const IS_FREE: u32 = 1;
// `MovementManager::EPathType`
const ALONG_GAME: u32 = 0;
const ALONG_LEVEL: u32 = 1;
const ALONG_PATROL: u32 = 2;
const NOWHERE: u32 = 3;
/// `eDetailPathTypeSmooth`
const SMOOTH: u32 = 0;

/// What a place or a direction is while there is none.
const NO_PLACE: Vec3 = Vec3::new(f32::MAX, f32::MAX, f32::MAX);

/// How fast he turns his head in a fight, for a second.
const DANGER_HEAD_SPEED: f32 = 3.0 * PI_DIV_2;

/// For how long he keeps to the loophole that he has chosen.
const CHOICE_LASTS: u32 = 2000;

/// `stalker_movement_params`. C++ reads all of this and writes how he moves (its fields are in the same order).
#[repr(C)]
pub struct Orders {
    /// Who chooses a loophole. Only what is wanted of him has one.
    manager: Cell<*const c_void>,
    /// The cover of C++, and what Rust has of it
    cover: Cell<*const c_void>,
    own_cover: Cell<*const Cover>,
    /// The loophole that he was told to take, and the one that was chosen for him
    loophole: Cell<*const Loophole>,
    chosen: Cell<*const Loophole>,
    /// At what he fires from the cover: an object or a place
    fire_object: Cell<*const c_void>,
    cover_name: Cell<Name>,
    loophole_name: Cell<Name>,
    pub(crate) body: Cell<u32>,
    pub(crate) movement: Cell<u32>,
    pub(crate) mental: Cell<u32>,
    pub(crate) path: Cell<u32>,
    pub(crate) smooth: Cell<u32>,
    chosen_at: Cell<u32>,
    place: Cell<Vec3>,
    direction: Cell<Vec3>,
    fire_place: Cell<Vec3>,
    has_place: Cell<bool>,
    has_direction: Cell<bool>,
    has_fire_place: Cell<bool>,
    is_chosen: Cell<bool>,
}

impl Default for Orders {
    fn default() -> Self {
        Orders {
            manager: Cell::new(null()),
            cover: Cell::new(null()),
            own_cover: Cell::new(null()),
            loophole: Cell::new(null()),
            chosen: Cell::new(null()),
            fire_object: Cell::new(null()),
            cover_name: Cell::new(Name::NONE),
            loophole_name: Cell::new(Name::NONE),
            body: Cell::new(STANDS),
            movement: Cell::new(WAITS),
            mental: Cell::new(IN_DANGER),
            path: Cell::new(NOWHERE),
            smooth: Cell::new(SMOOTH),
            chosen_at: Cell::new(0),
            place: Cell::new(NO_PLACE),
            direction: Cell::new(NO_PLACE),
            fire_place: Cell::new(NO_PLACE),
            has_place: Cell::new(false),
            has_direction: Cell::new(false),
            has_fire_place: Cell::new(false),
            is_chosen: Cell::new(false),
        }
    }
}

impl Orders {
    fn put(place: &Cell<Vec3>, has: &Cell<bool>, value: Option<Vec3>) {
        place.set(value.unwrap_or(NO_PLACE));
        has.set(value.is_some());
    }

    /// `operator=`. The cover and the loophole that he was told stay as they are, only their names change.
    fn take(&self, other: &Orders) {
        macro_rules! take {
            ($($field:ident)*) => { $(self.$field.set(other.$field.get());)* };
        }
        take!(body movement mental path smooth place has_place direction has_direction cover_name loophole_name);
        take!(fire_object fire_place has_fire_place is_chosen chosen_at chosen);
    }

    pub(crate) fn set_place(&self, place: Option<Vec3>) {
        if place.is_some() {
            self.leave_cover();
        }
        Self::put(&self.place, &self.has_place, place);
    }

    pub(crate) fn set_direction(&self, direction: Option<Vec3>) {
        if direction.is_some() {
            self.leave_cover();
        }
        Self::put(&self.direction, &self.has_direction, direction);
    }

    /// Is he in a smart cover?
    pub(crate) fn has_cover(&self) -> bool {
        !self.cover.get().is_null()
    }

    pub(super) fn go_smoothly(&self) {
        self.smooth.set(SMOOTH);
    }

    /// Returns whether the cover with this name has to be found.
    pub(super) fn set_cover_name(&self, name: Name) -> bool {
        if self.cover_name.replace(name) == name {
            return false;
        }
        self.set_loophole_name(Name::NONE);
        self.forget_choice();
        if name == Name::NONE {
            self.set_cover(null(), null());
        }
        name != Name::NONE
    }

    pub(super) fn set_cover(&self, cover: *const c_void, own: *const Cover) {
        self.cover.set(cover);
        self.own_cover.set(own);
    }

    pub(crate) fn cover(&self) -> Option<&Cover> {
        // SAFETY: a cover stays as long as the level
        unsafe { self.own_cover.get().as_ref() }
    }

    pub(super) fn is_same_cover(&self, other: &Orders) -> bool {
        self.own_cover == other.own_cover
    }

    pub(crate) fn cover_name(&self) -> Name {
        self.cover_name.get()
    }

    pub(super) fn tell_loophole(&self, loophole: *const Loophole) {
        self.loophole.set(loophole);
    }

    pub(crate) fn told_loophole(&self) -> Option<*const Loophole> {
        Some(self.loophole.get()).filter(|told| !told.is_null())
    }

    pub(crate) fn chosen_loophole(&self) -> *const Loophole {
        self.chosen.get()
    }

    pub(super) fn choose(&self, loophole: *const Loophole) {
        self.chosen.set(loophole);
    }

    pub(super) fn fire_object(&self) -> Object {
        self.fire_object.get() as Object
    }

    pub(super) fn fire_place(&self) -> Option<Vec3> {
        self.has_fire_place.get().then(|| self.fire_place.get())
    }

    /// Where he goes outside of covers
    pub(super) fn place(&self) -> Option<Vec3> {
        self.has_place.get().then(|| self.place.get())
    }

    /// Fires at what the other one says.
    pub(super) fn fire_as(&self, other: &Orders) {
        self.set_fire_object(other.fire_object.get());
        self.set_fire_place(other.fire_place());
    }

    pub(crate) fn leave_cover(&self) {
        self.set_cover_name(Name::NONE);
    }

    pub(crate) fn leave_loophole(&self) {
        self.set_loophole_name(Name::NONE);
    }

    /// Returns whether the loophole with this name has to be found.
    pub(super) fn set_loophole_name(&self, name: Name) -> bool {
        self.fire_object.set(null());
        self.set_fire_place(None);
        if self.loophole_name.replace(name) == name {
            return false;
        }
        self.forget_choice();
        if name == Name::NONE {
            self.loophole.set(null());
        }
        name != Name::NONE
    }

    fn forget_choice(&self) {
        self.is_chosen.set(false);
        self.chosen.set(null());
    }

    pub(crate) fn set_fire_object(&self, object: *const c_void) {
        self.fire_object.set(object);
        if !object.is_null() {
            Self::put(&self.fire_place, &self.has_fire_place, None);
        }
    }

    pub(crate) fn set_fire_place(&self, place: Option<Vec3>) {
        if place.is_some() {
            self.fire_object.set(null());
        }
        Self::put(&self.fire_place, &self.has_fire_place, place);
    }

    /// `actualize_loophole`: does he have to choose one? If so, he does now. What he does follows what is wanted, it has
    /// nobody who chooses.
    pub(super) fn begin_choice(&self, now: u32) -> bool {
        if self.manager.get().is_null() || self.is_chosen.get() && self.chosen_at.get().wrapping_add(CHOICE_LASTS) > now {
            return false;
        }
        self.is_chosen.set(true);
        self.chosen_at.set(now);
        true
    }

    /// `equal_to_target`: is he, with all that he does, as he should be?
    pub(crate) fn is_as(&self, wanted: &Orders) -> bool {
        let is_near = |a: &Cell<Vec3>, b: &Cell<Vec3>| a.get().similar(b.get(), EPS_L);
        let ways = |of: &Orders| [&of.smooth, &of.path, &of.mental, &of.movement, &of.body].map(Cell::get);
        let loophole = if wanted.loophole.get().is_null() { &wanted.chosen } else { &wanted.loophole };
        ways(self) == ways(wanted)
            && is_near(&self.direction, &wanted.direction)
            && is_near(&self.place, &wanted.place)
            && self.cover_name == wanted.cover_name
            && self.fire_object == wanted.fire_object
            && is_near(&self.fire_place, &wanted.fire_place)
            && self.loophole == *loophole
    }
}

/// What the game is asked and told while he follows his path.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    /// Where he is. The place is filled in ([`Vec3`])
    Cell,
    Place,
    /// Does a script move him now? If so his speed is set
    IsScripted,
    FollowPath,
    /// ([`Pace`], filled in) How he is on the way. Is he to wait?
    Pace,
    /// ([`Pace`]) How he turns, looks and how fast he is now
    TakePace,
    /// ([`Trouble`], cell) For the log
    Report,
}

#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Trouble {
    /// No cell near the place that is wanted is allowed
    NoCellForPlace,
    /// The cell to which he goes is none. Then: he could not get another one either
    BadCell,
    Lost,
    /// No cell near the one that is wanted is allowed
    NoCellForCell,
    /// He is nowhere himself. No cell near him is allowed, or not another one near the place where he is
    NowhereNear,
    NoNearest,
    NoOther,
    /// He was told to go to a cell that is none
    NoSuchCell,
}

/// `STravelParams`: a speed, and how fast he turns with it: when a path is made, and really.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turning {
    linear: f32,
    planned: f32,
    real: f32,
}

/// The game, for one call.
#[repr(C)]
pub struct CHost {
    ctx: *mut c_void,
    ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, a: u32, thing: *mut c_void) -> u32,
    level: *const CLevel,
    npc: *const CNpc,
    journey: *const Journey,
    thrown: Cell<i32>,
}

impl CHost {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ctx: *mut c_void, ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, a: u32, thing: *mut c_void) -> u32, level: *const CLevel, npc: *const CNpc, journey: *const Journey) -> Self {
        CHost { ctx, ask, level, npc, journey, thrown: Cell::new(0) }
    }
}

#[derive(Clone, Copy)]
struct Game<'a>(&'a CHost);

impl<'a> Game<'a> {
    /// The way that he goes
    fn journey(self) -> &'a Journey {
        // SAFETY: it is there as long as he is
        unsafe { &*self.0.journey }
    }
    fn smooth(self) -> &'a SmoothWay {
        self.journey().smooth()
    }

    fn ask(self, what: Ask, a: u32, thing: *mut c_void) -> u32 {
        // SAFETY: the host is what `src/xrGame/stalker_movement_manager_base.cpp` makes
        let answer = unsafe { (self.0.ask)(self.0.ctx, what, a, thing) };
        if_thrown(self.0.thrown.get() != 0);
        answer
    }
    fn number(self, what: Ask) -> u32 {
        self.ask(what, 0, null::<c_void>().cast_mut())
    }
    fn is(self, what: Ask) -> bool {
        self.number(what) != 0
    }
    fn hand<T>(self, what: Ask, mut thing: T) -> T {
        self.ask(what, 0, (&raw mut thing).cast());
        thing
    }
    fn report(self, trouble: Trouble, mut cell: u32) {
        self.ask(Ask::Report, trouble as u32, (&raw mut cell).cast());
    }

    fn is_cell(self, cell: u32) -> bool {
        // SAFETY: the level of the game, which nobody changes meanwhile
        unsafe { with(self.0.level, |graph| graph.valid(cell)) }
    }
    fn aim(self, wanted: Option<Vec3>, cell: u32) -> Aim {
        // SAFETY: as above, and the functions of the NPC are good for this call
        unsafe { with(self.0.level, |graph| steering::aim(graph, &mut &*self.0.npc, wanted, cell)) }
    }
    fn settle(self, spot: Spot) -> (Spot, bool) {
        // SAFETY: as above
        unsafe { with(self.0.level, |graph| steering::settle(graph, &mut &*self.0.npc, spot)) }
    }
}

/// `CStalkerVelocityCollection`: how fast he is, from the configs
#[derive(Clone, Copy)]
struct Speeds {
    /// By body, movement and direction
    danger: [[[f32; 4]; 2]; 2],
    free: [f32; 2],
    panic: f32,
}

impl Speeds {
    /// From the section that `movement_speeds` names. The game stops if a line is missing.
    fn read(from: &Section) -> Speeds {
        let all = |lines: [&CStr; 4]| lines.map(|line| from.float(line));
        Speeds {
            danger: [
                [
                    all([c"danger_crouch_walk_forward", c"danger_crouch_walk_backward", c"danger_crouch_walk_left", c"danger_crouch_walk_right"]),
                    all([c"danger_crouch_run_forward", c"danger_crouch_run_backward", c"danger_crouch_run_left", c"danger_crouch_run_right"]),
                ],
                [
                    all([c"danger_stand_walk_forward", c"danger_stand_walk_backward", c"danger_stand_walk_left", c"danger_stand_walk_right"]),
                    all([c"danger_stand_run_forward", c"danger_stand_run_backward", c"danger_stand_run_left", c"danger_stand_run_right"]),
                ],
            ],
            free: [from.float(c"free_stand_walk_forward"), from.float(c"free_stand_run_forward")],
            panic: from.float(c"panic_stand_run_forward"),
        }
    }

    /// `velocity`. Somebody whom others push may move while he is to stand: he got what came next in the game's lists then.
    fn towards(&self, mental: u32, body: u32, movement: u32, direction: u32) -> f32 {
        let all = self.danger.as_flattened().as_flattened().iter().chain(&self.free).chain([&self.panic]);
        let at = match mental {
            IN_DANGER => body * 8 + movement * 4 + direction,
            IS_FREE => 16 + movement,
            _ => 18,
        };
        all.copied().nth(at as usize).unwrap_or(0.0)
    }
}

/// `init_velocity_masks`: what he can do on a path.
fn velocities(speeds: &Speeds) -> [(u32, Turning); 17] {
    use steering::{BACKWARD, CROUCH, DANGER, FORWARD, FREE, PANIC, RUN, STAND, STANDING, WALK};
    let turning = |linear, planned, real| Turning { linear, planned, real };
    let on_the_spot = |planned| turning(0.0, planned, PI_MUL_2);
    let in_danger = |body: usize, movement: u32, real| turning(speeds.danger[body][movement as usize][0], 100.0 * PI, real);
    let sharp = PI_DIV_8 / 2.0;
    let (crouched, upright) = (0, STANDS as usize);
    let walk = in_danger(upright, WALKS, 2.0 * PI);
    let crouched_walk = in_danger(crouched, WALKS, 2.0 * PI_DIV_2);
    let run = in_danger(upright, RUNS, 2.0 * PI);
    let crouched_run = in_danger(crouched, RUNS, 2.0 * PI);
    [
        (STANDING | FREE | STAND, on_the_spot(PI_DIV_2 * 0.75)),
        (STANDING | PANIC | STAND, on_the_spot(PI_MUL_2)),
        (STANDING | DANGER | STAND, on_the_spot(PI_MUL_2)),
        (STANDING | FREE | CROUCH, on_the_spot(PI_MUL_2)),
        (STANDING | PANIC | CROUCH, on_the_spot(PI_MUL_2)),
        (STANDING | DANGER | CROUCH, on_the_spot(PI_MUL_2)),
        (WALK | FREE | STAND | FORWARD, turning(speeds.free[WALKS as usize], PI * 100.0 / 180.0, 2.0 * PI * 100.0 / 180.0)),
        (RUN | FREE | STAND | FORWARD, turning(speeds.free[RUNS as usize], sharp, 2.0 * PI_DIV_8 / 2.0)),
        (WALK | DANGER | STAND | FORWARD, walk),
        (WALK | DANGER | CROUCH | FORWARD, crouched_walk),
        (RUN | DANGER | STAND | FORWARD, run),
        (RUN | DANGER | CROUCH | FORWARD, crouched_run),
        (RUN | PANIC | STAND | FORWARD, turning(speeds.panic, sharp, 2.0 * PI_DIV_8 / 2.0)),
        (WALK | DANGER | STAND | BACKWARD, walk),
        (WALK | DANGER | CROUCH | BACKWARD, crouched_walk),
        (RUN | DANGER | STAND | BACKWARD, run),
        (RUN | DANGER | CROUCH | BACKWARD, crouched_run),
    ]
}

/// The movement of one stalker.
pub struct Moves {
    now: Orders,
    wanted: Orders,
    visit: Visit,
    /// Does he follow his path even if he stands?
    is_forced: Cell<bool>,
    /// The point of the path at which he turned last
    last_turn: Cell<u32>,
    /// `m_last_query_result`: was somebody in his way?
    was_blocked: Cell<bool>,
    /// None in a rig: the game knows
    speeds: Cell<Option<Speeds>>,
}

impl Default for Moves {
    fn default() -> Self {
        Moves {
            now: Orders::default(),
            wanted: Orders::default(),
            visit: Visit::default(),
            is_forced: Cell::new(false),
            last_turn: Cell::new(u32::MAX),
            was_blocked: Cell::new(false),
            speeds: Cell::new(None),
        }
    }
}

impl Moves {
    /// What he does
    pub(crate) fn speed_towards(&self, direction: u32) -> Option<f32> {
        let now = self.now();
        self.speeds.get().map(|speeds| speeds.towards(now.mental.get(), now.body.get(), now.movement.get(), direction))
    }

    pub(crate) fn now(&self) -> &Orders {
        &self.now
    }

    /// What is wanted of him
    pub(crate) fn wanted(&self) -> &Orders {
        &self.wanted
    }

    /// `force_update`: he follows his path even if he stands
    pub(super) fn force(&self, is_forced: bool) {
        self.is_forced.set(is_forced);
    }

    /// How it goes with smart covers
    pub(crate) fn visit(&self) -> &Visit {
        &self.visit
    }

    /// `in_smart_cover`: he is in one or goes in
    pub(crate) fn is_in_cover(&self) -> bool {
        self.now.has_cover() || self.visit.is_entering.get()
    }

    /// `reinit`
    fn reset(&self) {
        let fresh = Orders::default();
        for orders in [&self.now, &self.wanted] {
            orders.take(&fresh);
            orders.manager.set(null());
            orders.set_cover(null(), null());
            orders.loophole.set(null());
        }
        self.last_turn.set(u32::MAX);
    }

    /// `initialize`: a plan begins that says where he goes.
    fn begin(&self, game: Game) {
        let wanted = &self.wanted;
        wanted.path.set(ALONG_LEVEL);
        wanted.smooth.set(SMOOTH);
        wanted.body.set(STANDS);
        wanted.movement.set(WAITS);
        wanted.mental.set(IN_DANGER);
        wanted.set_direction(None);
        self.stay(game);
    }

    /// `set_nearest_accessible_position()`
    fn stay(&self, game: Game) {
        let place = game.hand(Ask::Place, Vec3::ZERO);
        self.go_near(place, game.number(Ask::Cell), game);
    }

    /// `set_nearest_accessible_position`: he goes to this place, or as near to it as he may.
    fn go_near(&self, place: Vec3, cell: u32, game: Game) {
        if !game.is_cell(cell) {
            return game.report(Trouble::NowhereNear, cell);
        }
        let (spot, was_allowed) = game.settle(Spot { cell, place });
        if !game.is_cell(spot.cell) {
            return game.report(if was_allowed { Trouble::NoOther } else { Trouble::NoNearest }, spot.cell);
        }
        self.go_to_cell(spot.cell, game);
        self.wanted.set_place(Some(spot.place));
    }

    /// `set_level_dest_vertex`
    fn go_to_cell(&self, cell: u32, game: Game) {
        if game.is_cell(cell) {
            game.journey().go_to_cell(cell);
        } else {
            game.report(Trouble::NoSuchCell, cell);
        }
        self.wanted.leave_cover();
    }

    /// `update`, once what he does is said: he gets a path, goes on along it, and gets a pace.
    fn go_on(&self, game: Game) {
        let is_moving = || self.is_forced.get() || self.now.movement.get() != WAITS;
        if is_moving() {
            self.prepare_path(game);
        }
        if game.is(Ask::IsScripted) {
            return;
        }
        if is_moving() {
            let velocities = steering::velocities(self.now.mental.get(), self.now.body.get(), self.now.movement.get());
            if velocities.hurry != 0 {
                game.smooth().wish(Wish::LeastTime, 1);
            }
            game.smooth().wish(Wish::DesirableVelocities, velocities.desirable);
            game.smooth().wish(Wish::Velocities, velocities.allowed);
        }
        if is_moving() {
            game.number(Ask::FollowPath);
        }
        self.take_pace(game);
        self.slow_down(game);
    }

    /// `setup_movement_params`
    fn prepare_path(&self, game: Game) {
        let now = &self.now;
        game.journey().aim_at(Goal::of(now.path.get()));
        if matches!(now.path.get(), ALONG_GAME | ALONG_PATROL) {
            self.wanted.set_place(None);
        }
        game.smooth().wish(Wish::Kind, now.smooth.get());
        if now.has_place.get() {
            if !self.aim(Some(now.place.get()), u32::MAX, game) {
                game.report(Trouble::NoCellForPlace, u32::MAX);
                now.movement.set(WAITS);
            }
        } else if !matches!(now.path.get(), ALONG_GAME | ALONG_PATROL | NOWHERE) {
            let Some(cell) = self.target_cell(game) else {
                now.movement.set(WAITS);
                return;
            };
            if !self.aim(None, cell, game) {
                game.report(Trouble::NoCellForCell, cell);
                now.movement.set(WAITS);
            }
        }
        if now.has_direction.get() {
            game.smooth().look_there(now.direction.get());
        }
        game.smooth().wish(Wish::DestDirection, now.has_direction.get().into());
    }

    /// The cell to which he goes. If that is none, one near him.
    fn target_cell(&self, game: Game) -> Option<u32> {
        let target = || game.journey().level().dest();
        let mut cell = target();
        if game.is_cell(cell) {
            return Some(cell);
        }
        game.report(Trouble::BadCell, cell);
        let here = game.number(Ask::Cell);
        if game.is_cell(here) {
            self.go_near(game.hand(Ask::Place, Vec3::ZERO), here, game);
            cell = target();
        }
        if game.is_cell(cell) {
            return Some(cell);
        }
        game.report(Trouble::Lost, cell);
        None
    }

    fn aim(&self, wanted: Option<Vec3>, cell: u32, game: Game) -> bool {
        let place = match game.aim(wanted, cell) {
            Aim::Nowhere => return false,
            Aim::Place(place) => place,
            Aim::Spot(spot) => {
                game.journey().level().go_to(spot.cell);
                spot.place
            }
        };
        game.smooth().go_to(place);
        true
    }

    /// `parse_velocity_mask`
    fn take_pace(&self, game: Game) {
        let now = &self.now;
        // SAFETY: C++ fills it in. All of it may be zero before
        let mut pace = unsafe { core::mem::zeroed::<Pace>() };
        let holds = game.ask(Ask::Pace, 0, (&raw mut pace).cast()) != 0;
        let (journey, way) = (game.journey(), game.smooth());
        let points = way.points();
        (pace.mental, pace.body, pace.movement) = (now.mental.get(), now.body.get(), now.movement.get());
        (pace.danger_head_speed, pace.last_turn) = (DANGER_HEAD_SPEED, self.last_turn.get());
        let is_over = points.len() as u32 <= way.at() || journey.is_completed() || !journey.is_actual();
        steering::pace(points, way.at(), way.known(), holds || is_over || pace.movement == WAITS, &mut pace);
        now.mental.set(pace.mental);
        now.body.set(pace.body);
        now.movement.set(pace.movement);
        self.last_turn.set(pace.last_turn);
        game.hand(Ask::TakePace, pace);
    }

    /// `check_for_bad_path`: he does not run around a sharp corner.
    fn slow_down(&self, game: Game) {
        let now = &self.now;
        if now.movement.get() != RUNS || now.mental.get() != IN_DANGER || game.smooth().is_over_at(!game.smooth().is_patrol(), game.smooth().at()) {
            return;
        }
        let place = game.hand(Ask::Place, Vec3::ZERO);
        if steering::has_sharp_corner(game.smooth().points(), game.smooth().at(), place) {
            now.movement.set(WALKS);
        }
    }
}

unsafe fn list<'a, T>(items: *const T, count: u32) -> &'a [T] {
    if count == 0 { &[] } else { core::slice::from_raw_parts(items, count as usize) }
}

pub(super) mod ffi {
    //! For `src/xrGame/stalker_movement_params.h` and `stalker_movement_manager_base.cpp`, declared in `xr_rs_stalker_moves.h`.
    
    use super::*;
    use crate::stop::until_thrown;

    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($it:ident: $of:ty $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
            $(#[$doc])*
            /// # Safety
            /// The movement is from `xr_rs_stalker_moves_new`, and every pointer is null or good for the call.
            #[no_mangle]
            pub unsafe extern "C" fn $name($it: &$of $(, $arg: $type)*) $(-> $result)? $body
        )*};
    }

    #[no_mangle]
    pub extern "C" fn xr_rs_stalker_moves_new() -> *mut Moves {
        Box::into_raw(Box::default())
    }

    entries! {
        /// What he does, and what is wanted of him.
        fn xr_rs_stalker_moves_now(moves: Moves) -> *const Orders { &moves.now }
        fn xr_rs_stalker_moves_wanted(moves: Moves) -> *const Orders { &moves.wanted }
        fn xr_rs_stalker_moves_visit(moves: Moves) -> *const Visit { &moves.visit }
        fn xr_rs_stalker_moves_reset(moves: Moves) { moves.reset(); }
        fn xr_rs_stalker_moves_begin(moves: Moves, host: *const CHost) {
            until_thrown(|| moves.begin(Game(&*host)));
        }
        fn xr_rs_stalker_moves_stay(moves: Moves, host: *const CHost) {
            until_thrown(|| moves.stay(Game(&*host)));
        }
        fn xr_rs_stalker_moves_go_near(moves: Moves, place: *const Vec3, cell: u32, host: *const CHost) {
            until_thrown(|| moves.go_near(*place, cell, Game(&*host)));
        }
        fn xr_rs_stalker_moves_go_to_cell(moves: Moves, cell: u32, host: *const CHost) {
            until_thrown(|| moves.go_to_cell(cell, Game(&*host)));
        }
        /// `is_new`: he begins with what is wanted of him now.
        fn xr_rs_stalker_moves_go_on(moves: Moves, is_new: i32, host: *const CHost) {
            if is_new != 0 {
                moves.now.take(&moves.wanted);
            }
            until_thrown(|| moves.go_on(Game(&*host)));
        }
        fn xr_rs_stalker_moves_force(moves: Moves, is_forced: i32) { moves.force(is_forced != 0); }
        /// For the program that compares this with the C++ of before
        fn xr_rs_stalker_moves_is_forced(moves: Moves) -> i32 { moves.is_forced.get().into() }
        fn xr_rs_stalker_moves_new_path(moves: Moves) { moves.was_blocked.set(false); }
        /// Is somebody who stands there in his way? Without a path that he has to go: as before.
        fn xr_rs_stalker_moves_is_blocked(moves: Moves, path: *const Point, count: u32, at: u32, place: *const Vec3, distance: f32) -> i32 {
            if at < count.wrapping_sub(1) && count != 0 {
                moves.was_blocked.set(steering::is_on_the_way(list(path, count), at, *place, distance));
            }
            moves.was_blocked.get().into()
        }

        fn xr_rs_stalker_orders_own(orders: Orders, manager: *const c_void) { orders.manager.set(manager); }
        fn xr_rs_stalker_orders_set_place(orders: Orders, place: *const Vec3) { orders.set_place(place.as_ref().copied()); }
        fn xr_rs_stalker_orders_set_direction(orders: Orders, direction: *const Vec3) { orders.set_direction(direction.as_ref().copied()); }
        fn xr_rs_stalker_orders_set_cover(orders: Orders, cover: *const c_void, own: *const Cover) { orders.set_cover(cover, own); }
    }

    /// Only for the rigs: how fast he is, in the order of `Speeds`
    #[no_mangle]
    pub extern "C" fn xr_rs_stalker_moves_pretend(moves: &Moves, speeds: &[f32; 19]) {
        let danger = core::array::from_fn(|body| core::array::from_fn(|kind| core::array::from_fn(|way| speeds[body * 8 + kind * 4 + way])));
        moves.speeds.set(Some(Speeds { danger, free: [speeds[16], speeds[17]], panic: speeds[18] }));
    }

    /// How fast he is, and what he can do on a path. `section`: his own
    ///
    /// # Safety
    /// `section` is a text.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_moves_read(moves: &Moves, way: &SmoothWay, config: &Config, section: *const c_char) {
        let config = config.lines();
        let himself = Section::new(&config, CStr::from_ptr(section));
        let name = himself.ask_text(c"movement_speeds", true).expect("a text that is needed is there");
        let speeds = Speeds::read(&himself.other(name));
        moves.speeds.set(Some(speeds));
        for (id, Turning { linear, planned, real }) in velocities(&speeds) {
            way.learn(Velocity { id, linear, angular: planned, real_angular: real });
        }
    }
}

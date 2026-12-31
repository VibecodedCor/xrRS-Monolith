//! Where a mutant goes: `CControlPathBuilderBase` says it when nobody else does. The way there is
//! found in [`super::path`].

use super::host::Ground;
use super::motions::BACKWARDS;
use super::{event, part, Controls, Game};
use crate::math::{Vec3, EPS_L};
use crate::mutants::body::Pace;
use crate::mutants::fight::is_lasting;
use crate::mutants::tables::Action;
use crate::navigation::smooth_way::SmoothWay;
use crate::navigation::steering::{self, Hunter, Spot, Wish, Zones};
use core::cell::Cell;

const NOWHERE: u32 = u32::MAX;
/// As fast as it wants
const ANY: u32 = u32::MAX;

/// `MovementManager::EPathType`
pub(super) mod kind {
    pub const GAME: u32 = 0;
    pub const LEVEL: u32 = 1;
    pub const PATROL: u32 = 2;
}

/// `SControlPathBuilderData`: the orders to the one that finds the way
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Route {
    /// Where it looks at the end, if it `turns`
    pub direction: Vec3,
    pub place: Vec3,
    pub cell: u32,
    /// Of `EMovementParameters`: those that it may take, and those that it likes
    pub allowed: u32,
    pub wanted: u32,
    pub kind: u32,
    /// Of the game graph
    pub game_vertex: u32,
    pub turns: bool,
    pub is_quick: bool,
    pub is_on: bool,
    pub extrapolates: bool,
    pub begins_anew: bool,
}

impl Route {
    pub const NONE: Self = Route {
        turns: false,
        direction: Vec3::ZERO,
        is_quick: false,
        place: Vec3::ZERO,
        cell: NOWHERE,
        is_on: false,
        extrapolates: false,
        allowed: ANY,
        wanted: ANY,
        begins_anew: false,
        kind: kind::LEVEL,
        game_vertex: NOWHERE,
    };

    /// Whether it goes there
    pub fn switched(self, on: bool) -> Self {
        Route { is_on: on, ..self }
    }
}

/// From where it looks at its target from cover
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(in crate::mutants) struct Covers {
    pub nearest: f32,
    pub farthest: f32,
    pub aside: f32,
    pub radius: f32,
}

/// `SControlSearch`. Times are in milliseconds of the game.
#[repr(C)]
pub(in crate::mutants) struct Search {
    /// What it wants when nobody else wants something, with the place that was found for the target
    own: Cell<Route>,
    /// The target
    wanted: Cell<Spot>,
    wish: Cell<Wish>,
    covers: Cell<Covers>,
    /// How often the way is found again
    rebuild_time: Cell<u32>,
    /// Nearer to its end than this the way is over.
    end_distance: Cell<f32>,
    /// When it was told the direction at the end last
    turned_at: Cell<u32>,
    /// When a place was found for the target
    found_at: Cell<u32>,
    failed_at: Cell<u32>,
    updated_at: Cell<u32>,
    /// See [`steering::search_state`].
    state: Cell<u32>,
    /// Where a script sends it instead
    pub(super) sent: Cell<Spot>,
    pub(super) is_sent: Cell<bool>,
    uses_covers: Cell<bool>,
    /// Was the place found for this target?
    is_known: Cell<bool>,
    has_failed: Cell<bool>,
    is_over: Cell<bool>,
}

impl Controls {
    /// `apply_pace`
    pub(super) fn take_pace(&self, pace: &Pace) {
        let action = self.motion.action();
        if action == Action::Drag as u32 {
            self.motion.act(action, BACKWARDS);
        }
        let own = &self.search.own;
        let route = own.get().switched(pace.moves);
        own.set(if route.is_on { Route { allowed: pace.allowed, wanted: pace.wanted, ..route } } else { route });
    }
}

/// What the states want of the way
impl Search {
    /// Which covers it goes to, if it wants one
    pub(in crate::mutants) fn wanted_covers(&self) -> Option<Covers> {
        self.uses_covers.get().then(|| self.covers.get())
    }

    pub fn new() -> Self {
        let nowhere = || Cell::new(Spot { cell: NOWHERE, place: Vec3::ZERO });
        let (time, no) = (|| Cell::new(0), || Cell::new(false));
        Search {
            own: Cell::new(Route::NONE),
            wanted: nowhere(),
            wish: Cell::new(Wish::Unsaid),
            covers: Cell::default(),
            rebuild_time: time(),
            end_distance: Cell::new(1.0),
            turned_at: time(),
            found_at: time(),
            failed_at: time(),
            updated_at: time(),
            state: time(),
            sent: nowhere(),
            is_sent: no(),
            uses_covers: no(),
            is_known: no(),
            has_failed: no(),
            is_over: no(),
        }
    }

    fn change(&self, how: impl FnOnce(&mut Route)) {
        let mut own = self.own.get();
        how(&mut own);
        self.own.set(own);
    }

    /// `prepare_builder`. `at` is where it is, or the nearest place where it may be.
    pub fn prepare(&self, at: Spot) {
        self.rebuild_time.set(0);
        self.end_distance.set(1.0);
        self.has_failed.set(false);
        self.uses_covers.set(false);
        self.is_known.set(false);
        self.wanted.set(Spot { cell: NOWHERE, place: Vec3::ZERO });
        self.found_at.set(0);
        self.failed_at.set(0);
        self.updated_at.set(0);
        self.change(|own| *own = Route { cell: at.cell, place: at.place, game_vertex: NOWHERE, ..*own });
    }

    /// `reset`
    fn reset(&self, at: Spot) {
        self.own.set(Route::NONE);
        self.turned_at.set(0);
        self.is_sent.set(false);
        self.prepare(at);
        self.is_over.set(false);
    }

    fn want(&self, target: Spot, wish: Wish) {
        let old = self.wanted.replace(target);
        // Fleeing, the cell does not matter.
        let is_same = old.place.similar(target.place, EPS_L) && (wish == Wish::Flee || old.cell == target.cell);
        self.is_known.set(self.is_known.get() && is_same);
        self.wish.set(wish);
        self.change(|own| own.kind = kind::LEVEL);
    }

    /// `set_target_point`
    pub fn go_to(&self, target: Spot) {
        self.want(target, Wish::Reach);
    }

    /// `set_retreat_from_point`
    pub fn flee(&self, from: Vec3) {
        self.want(Spot { cell: NOWHERE, place: from }, Wish::Flee);
    }

    /// `detour_graph_points`: over the game graph
    pub fn wander(&self, to: Option<u32>) {
        self.change(|own| {
            own.game_vertex = to.unwrap_or(NOWHERE);
            own.kind = kind::GAME;
        });
    }

    /// `set_use_dest_orient`
    pub fn turn_at_end(&self, on: bool) {
        self.change(|own| own.turns = on);
    }

    /// `set_dest_direction`: not again before the way is found again
    pub fn turn_at_end_to(&self, direction: Vec3, now: u32) {
        if self.turned_at.get().wrapping_add(self.rebuild_time.get()) <= now {
            self.change(|own| own.direction = direction);
            self.turned_at.set(now);
        }
    }

    pub fn rebuild_after(&self, time: u32) {
        self.rebuild_time.set(time);
    }

    pub fn end_within(&self, distance: f32) {
        self.end_distance.set(distance);
    }

    pub fn use_covers(&self, on: bool) {
        self.uses_covers.set(on);
    }

    pub fn choose_covers(&self, covers: Covers) {
        self.covers.set(covers);
    }

    /// `set_try_min_time`
    pub fn hurry(&self, on: bool) {
        self.change(|own| own.is_quick = on);
    }

    pub fn extrapolate(&self, on: bool) {
        self.change(|own| own.extrapolates = on);
    }
}

impl Search {
    /// Whether it goes on a way at all
    pub(super) fn is_on(&self) -> bool {
        self.own.get().is_on
    }

    fn describe(&self, ground: &Ground, way: &SmoothWay, now: u32) -> steering::Search {
        steering::Search {
            now,
            target_set: self.found_at.get(),
            path_updated: self.updated_at.get(),
            path_built: way.built_at(),
            rebuild_time: self.rebuild_time.get(),
            failed_since: self.failed_at.get(),
            end_distance: self.end_distance.get(),
            has_path: (!way.points().is_empty()).into(),
            at_end: self.is_over.get().into(),
            path_actual: way.is_actual().into(),
            failed: self.has_failed.get().into(),
            target_actual: self.is_known.get().into(),
            arrived: (self.wanted.get().cell == ground.at.cell).into(),
        }
    }
}

impl Ground {
    /// `set_target_accessible`: a place, or the nearest one where it may be
    fn allowed(&self, place: Vec3) -> Spot {
        let mut npc = &self.npc;
        if npc.allow_place(place) {
            return Spot { cell: NOWHERE, place };
        }
        let (cell, place) = npc.nearest(place);
        Spot { cell, place }
    }
}

impl Game<'_> {
    /// Is it at the last point of its way? Never on one without points.
    fn is_at_end(self) -> bool {
        let way = self.own.journey().smooth();
        !way.points().is_empty() && way.at() >= way.points().len() as u32 - 1
    }

    fn has_way(self) -> bool {
        let way = self.own.journey().smooth();
        !way.points().is_empty() && way.at() < way.points().len() as u32 - 1
    }

    pub(super) fn prepare_search(self) {
        let ground = self.host.ground();
        self.own.search.prepare(ground.allowed(ground.at.place));
    }

    /// `reinit`
    pub(super) fn begin_search(self) {
        let ground = self.host.ground();
        self.own.search.reset(ground.allowed(ground.at.place));
        self.capture(part::PATH_BASE, part::PATH);
    }

    /// `on_start_control`, `on_stop_control`
    pub(super) fn follow_way(self, kind: u32, on: bool) {
        if kind != part::PATH {
            return;
        }
        for news in [event::PATH_BUILT, event::TRAVEL_POINT, event::PATH_UPDATED] {
            if on {
                self.listen(part::PATH_BASE, news)
            } else {
                self.stop_listening(part::PATH_BASE, news)
            }
        }
    }

    /// `on_event`
    pub(super) fn way_goes_on(self, news: u32) {
        let search = &self.own.search;
        match news {
            event::PATH_BUILT if self.has_way() => search.is_over.set(false),
            event::TRAVEL_POINT if self.is_at_end() => search.is_over.set(true),
            event::PATH_UPDATED => {
                if self.way_failed() {
                    search.has_failed.set(true);
                }
                search.updated_at.set(self.host.now);
            }
            _ => {}
        }
    }

    /// It has failed too if it is over and the mutant is not there.
    fn way_failed(self) -> bool {
        let search = &self.own.search;
        let journey = self.own.journey();
        let has_failed = journey.forget_failure();
        let is_elsewhere = || search.wanted.get().cell != self.host.ground().at.cell;
        let is_astray = || journey.smooth().is_actual() && journey.is_enabled() && search.is_known.get() && is_elsewhere();
        has_failed || journey.smooth().has_failed() || !self.has_way() && is_astray()
    }

    /// `update_frame`
    pub(super) fn search(self) {
        let search = &self.own.search;
        let (ground, way, now) = (self.host.ground(), self.own.journey().smooth(), self.host.now);
        search.state.set(steering::search_state(&search.describe(&ground, way, now)));
        if search.has_failed.replace(false) {
            search.failed_at.set(now);
        }
        self.find_target(&ground);

        if self.is_captor(part::PATH_BASE, part::PATH) {
            self.own.route.set(search.own.get());
        }
    }

    /// `update_target_point`
    fn find_target(self, ground: &Ground) {
        /// How long it goes elsewhere after a way has failed
        const ELSEWHERE: u32 = 3000;
        let search = &self.own.search;
        let now = self.host.now;
        search.change(|own| own.begins_anew = false);
        if search.is_sent.get() {
            search.go_to(search.sent.get());
        }
        let Route { is_on, kind, cell: before, .. } = search.own.get();
        let is_way_over = || self.is_way_over(search.end_distance.get());
        if !is_on || kind != kind::LEVEL || !steering::needs_target(search.state.get(), &search.describe(ground, self.own.journey().smooth(), now), is_way_over) {
            return;
        }
        let Spot { cell, place } = ground.with_level(|graph| {
            let mut hunter = Hunter { graph, hunt: &ground.npc, at: ground.at };
            if is_lasting(search.failed_at.get(), ELSEWHERE, now) {
                hunter.find_after_failure()
            } else {
                hunter.find(search.wanted.get(), search.wish.get())
            }
        });
        // To the same cell, the way over the level would stay as it is.
        search.change(|own| *own = Route { cell, place, begins_anew: cell == before, ..*own });
        search.found_at.set(now);
        search.is_known.set(true);
    }
}

impl Controls {
    /// Where it wants to go. Has it found a place for that already?
    pub(in crate::mutants) fn target(&self) -> (Spot, bool) {
        let search = &self.search;
        (Spot { cell: search.own.get().cell, place: search.wanted.get().place }, search.is_known.get())
    }

    /// It goes on patrol: `set_patrol_path_type`
    pub(in crate::mutants) fn patrols(&self) {
        self.search.change(|own| own.kind = kind::PATROL);
    }

    pub(in crate::mutants) fn way(&self) -> &Search {
        &self.search
    }
}

// C++ packs its vectors, so nothing may be before one that is shorter than it is aligned.
const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Route>() == 52 && size_of::<Search>() == 140 && offset_of!(Search, covers) == 72 && offset_of!(Search, sent) == 116);
    assert!(offset_of!(Controls, route) == 520 && offset_of!(Controls, search) == 572 && offset_of!(Controls, jump) == 712);
};

#[cfg(test)]
mod tests {
    use super::*;

    const PLACE: Vec3 = Vec3::new(1.0, 2.0, 3.0);

    fn found(target: Spot) -> Search {
        let search = Search::new();
        search.go_to(target);
        search.is_known.set(true);
        search
    }

    #[test]
    fn the_cell_matters_unless_it_flees() {
        let search = found(Spot { cell: 7, place: PLACE });
        search.flee(PLACE);
        assert!(search.is_known.get());
        search.go_to(Spot { cell: NOWHERE, place: PLACE });
        assert!(search.is_known.get());
        search.go_to(Spot { cell: 7, place: PLACE });
        assert!(!search.is_known.get());
    }

    #[test]
    fn it_begins_without_a_place() {
        let search = found(Spot { cell: 7, place: PLACE });
        search.prepare(Spot { cell: 3, place: PLACE });
        assert!(!search.is_known.get());
        assert_eq!((search.own.get().cell, search.wanted.get().cell), (3, NOWHERE));
    }
}

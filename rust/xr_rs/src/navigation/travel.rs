//! `CMovementManager`: what somebody on the way does between the questions of [`super::journey`]: how the ways are searched and
//! built, from `src/xrGame/movement_manager_stages.cpp`, and how a stalker tries another way, from
//! `stalker_movement_manager_obstacles.cpp`.

use super::detail_path::Point;
use super::engine::{GameQuery, LevelQuery, Limits};
use super::ffi::{game, list, with, CLevel};
use super::following::{predict, Wanderer};
use super::here;
use super::journey::{Journey, Route, Walker};
use super::steering_ffi::CNpc;
use super::ways_ffi::OwnedLevel;
use crate::math::Vec3;

const NOWHERE: u32 = u32::MAX;

/// `SBaseParameters` of any other way over the level
const FAR: Limits = Limits { max_range: f32::MAX, max_iterations: u32::MAX, max_visited: 65500 };
/// `can_build_restricted_path`
const NEAR_BY: Limits = Limits { max_range: f32::MAX, max_iterations: u32::MAX, max_visited: 4096 };
/// Without a way over the level it waits as long as this before it looks for one again, in milliseconds.
const PAUSE: (i32, i32) = (1500, 2500);

/// `CGraphEngine::search`: is there a way over the level? `found` hears of its cells.
///
/// # Safety
/// The level is there.
pub(super) unsafe fn way_over_level(level: *const CLevel, from: u32, to: u32, limits: Limits, found: impl FnOnce(&[u32])) -> bool {
    if from == NOWHERE || to == NOWHERE {
        return false;
    }
    with(level, |graph| {
        here::search(|engine| {
            let is_there = engine.search_level(graph, from, LevelQuery::Path(to), limits);
            if is_there {
                found(&engine.path);
            }
            is_there
        })
    })
}

impl Route {
    /// `build_path`: the same search again would fail again.
    fn look(&self, from: u32, to: u32, search: impl FnOnce(&Route) -> bool) {
        let is_there = !self.is_no_way(from, to) && search(self);
        self.searched(from, to, is_there);
    }
}

struct Wandering<'a>(&'a CNpc);

impl Wanderer for Wandering<'_> {
    fn may_enter(&mut self, cell: u32) -> bool {
        self.0.allow_cell(cell)
    }
    fn draw(&mut self, count: u32) -> u32 {
        self.0.chance().rand_i_range(0, count as i32) as u32
    }
}

impl Journey {
    /// `choose_place`
    pub(super) fn choose_place_for(&self, walker: &Walker) {
        // SAFETY: C++ promises that the graph and the terrains are there.
        let Some((graph, terrains)) = (unsafe { game(walker.game).map(|graph| (graph, list(walker.terrains, walker.terrain_count))) }) else { return };
        self.choose_place(&graph, walker.level_id as u8, walker.game_vertex, terrains, &mut Wandering(walker.npc()));
    }

    /// `build_game_path`
    pub(super) fn build_game_way(&self, walker: &Walker) {
        // The number of a place has 16 bits.
        let (from, to) = (walker.game_vertex, self.game().dest() & 0xffff);
        self.game().look(from, to, |route| {
            // SAFETY: as above
            let Some((graph, terrains)) = (unsafe { game(walker.game).map(|graph| (graph, list(walker.terrains, walker.terrain_count))) }) else { return false };
            here::search(|engine| {
                let is_there = engine.search_game(&graph, from, GameQuery::Terrain(to, terrains));
                if is_there {
                    route.take(&engine.path);
                }
                is_there
            })
        });
    }

    /// `build_level_path`: is there a way over the level? Then the smooth one is built, too.
    pub fn build_level_way(&self, walker: &Walker) -> bool {
        self.waits.set(false);
        let (from, to) = (self.from.get(), self.to.get());
        walker.npc().inside(from, to, false, || {
            // SAFETY: C++ promises that the level is there.
            self.level().look(from, to, |route| unsafe { way_over_level(walker.level(), from, to, FAR, |cells| route.take(cells)) });
        });
        if self.level().has_failed.get() {
            self.found_no_way(walker.now.wrapping_add(walker.npc().chance().rand_i_range(PAUSE.0, PAUSE.1) as u32));
            return false;
        }
        self.found_way(walker);
        self.build_smooth_way(walker);
        true
    }

    /// `build_detail_path`. After that others hear of it, and then [`Journey::smooth_way_built`] is to be told.
    pub fn build_smooth_way(&self, walker: &Walker) {
        self.waits.set(false);
        if !self.smooth().may_build() {
            return;
        }
        let cells = self.level().cells();
        let end = |cell: Option<&u32>| cell.copied().unwrap_or(NOWHERE);
        walker.npc().inside(end(cells.first()), end(cells.last()), false, || {
            // SAFETY: C++ promises that the level is there.
            unsafe { with(walker.level(), |graph| self.smooth().build(graph, cells, walker.now)) };
        });
    }

    // ---- another way ----------------------------------------------------------------------------

    /// `can_build_restricted_path`: is there a way to where it goes that leaves `closed` out?
    ///
    /// # Safety
    /// The level is there, and nobody else changes what may be entered meanwhile.
    pub unsafe fn is_way_around(&self, level: *const OwnedLevel, npc: &CNpc, here: u32, closed: &[u32]) -> bool {
        let to = self.level().dest();
        npc.inside(here, to, true, || {
            let others: Vec<u32> = closed.iter().copied().filter(|&cell| cell != here && cell != to).collect();
            (*level).set_open(&others, false);
            let is_there = way_over_level((*level).view(), here, to, NEAR_BY, |_| {});
            (*level).set_open(closed, true);
            is_there
        })
    }

    /// `save_current_state`: puts the way aside if it leads to where it was to go. Did it?
    pub fn set_aside(&self) -> bool {
        let to = self.to.get();
        if self.level().cells().last() != Some(&to) || self.smooth().points().is_empty() || self.smooth().dest_cell() != to {
            return false;
        }
        self.level().exchange();
        self.smooth().set_aside();
        true
    }

    pub fn take_back(&self) {
        self.level().exchange();
        self.smooth().take_back();
    }

    /// Where it will be on the smooth way a second after it was at `place`, before the point `at`
    pub fn walk(&self, place: Vec3, at: u32) -> (Vec3, u32) {
        predict(self.points(), at, place, 1.0, 1.0)
    }

    pub fn points(&self) -> &[Point] {
        self.smooth().points()
    }
}

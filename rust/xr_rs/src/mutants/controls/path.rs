//! The path that a mutant goes: its orders become one here. Ported from `src/xrGame/ai/monsters/control_path_builder.cpp`;
//! where it wants to go is chosen in [`super::search`].

use super::search::{kind, Route};
use super::{Controls, Game};
use crate::math::Vec3;
use crate::navigation::detail_path::{Point, Velocity};
use crate::navigation::journey::{Goal, Journey};
use crate::navigation::smooth_way::Wish;
use crate::navigation::steering::{self, Spot};

const NOWHERE: u32 = u32::MAX;
/// `EDetailPathType`
const SMOOTH: u32 = 0;

/// The smooth path, and where the mutant is on it
pub(super) struct Way<'a> {
    pub points: &'a [Point],
    pub at: u32,
    pub is_on_path: bool,
    /// How fast it can go on it
    pub velocities: &'a [Velocity],
}

/// `EControlFollow`: what is left to do for C++
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Follow {
    /// Nothing, it has nowhere to go.
    Stays,
    /// The path goes on.
    Goes,
    /// The same, but its target is no cell.
    HasBadTarget,
}

impl Controls {
    pub(super) fn journey(&self) -> &Journey {
        // SAFETY: C++ has set it, and it lives as long as the mutant (`install_path_manager`).
        unsafe { &*self.journey.get() }
    }

    /// How fast it goes
    pub(in crate::mutants) fn speed(&self) -> f32 {
        self.journey().speed()
    }

    /// `is_moving_on_path`
    pub(in crate::mutants) fn is_under_way(&self) -> bool {
        self.journey().is_under_way()
    }

    /// `is_path_end`: is it nearer to the end of its path than `distance`? It stands at `place`.
    pub(in crate::mutants) fn is_way_over(&self, place: Vec3, distance: f32) -> bool {
        let journey = self.journey();
        let way = journey.smooth();
        journey.is_all_actual() && (!journey.is_under_way() || steering::is_near_end(way.points(), way.at(), place, distance))
    }

    /// When it got its path
    pub(in crate::mutants) fn way_built_at(&self) -> u32 {
        self.journey().smooth().built_at()
    }

    /// Where its orders send it, if that is a place of this level
    pub(in crate::mutants) fn ordered_place(&self) -> Option<Spot> {
        let Route { kind: to, cell, place, .. } = self.route.get();
        (to != kind::PATROL).then_some(Spot { cell, place })
    }

    /// Has it found a way since `now`, and is it not at the end of it?
    pub(in crate::mutants) fn has_new_way(&self, now: u32) -> bool {
        !self.journey().is_completed() && self.way_built_at() >= now
    }

    /// `reinit`
    pub(in crate::mutants) fn forget_orders(&self) {
        self.route.set(Route { begins_anew: self.route.get().begins_anew, ..Route::NONE });
    }

    /// `update_schedule`: the orders to the one who goes. `is_cell` says whether the target is one.
    pub(in crate::mutants) fn follow_orders(&self, place: Vec3, is_cell: bool) -> Follow {
        let journey = self.journey();
        let orders = self.route.get();
        if orders.begins_anew {
            // `make_inactual`: it is another path only if somebody has moved it while it stood
            let is_on = journey.is_enabled();
            journey.enable(!is_on, place);
            journey.enable(is_on, place);
        }
        journey.enable(orders.is_on, place);
        if !orders.is_on {
            return Follow::Goes;
        }
        let way = journey.smooth();
        way.wish(Wish::Kind, SMOOTH);
        way.wish(Wish::DestDirection, orders.turns.into());
        if orders.turns {
            way.look_there(orders.direction);
        }
        way.wish(Wish::LeastTime, orders.is_quick.into());
        journey.extrapolate(orders.extrapolates);
        way.wish(Wish::Velocities, orders.allowed);
        way.wish(Wish::DesirableVelocities, orders.wanted);

        journey.aim_at(Goal::of(orders.kind));
        match orders.kind {
            kind::GAME => journey.go_between_levels((orders.game_vertex != NOWHERE).then_some(orders.game_vertex as u16)),
            kind::PATROL => {}
            _ if orders.cell == NOWHERE => return Follow::Stays,
            _ => {
                way.go_to(orders.place);
                if !is_cell {
                    return Follow::HasBadTarget;
                }
                journey.go_to_cell(orders.cell);
            }
        }
        Follow::Goes
    }

    /// `build_special`: straight to a place, and now
    pub(in crate::mutants) fn go_at_once(&self, place: Vec3, target: Vec3, cell: u32, velocities: u32) {
        let journey = self.journey();
        journey.enable(true, place);
        let way = journey.smooth();
        way.wish(Wish::Velocities, velocities);
        way.wish(Wish::DesirableVelocities, velocities);
        way.wish(Wish::LeastTime, 0);
        way.wish(Wish::DestDirection, 0);
        way.wish(Wish::Kind, SMOOTH);
        journey.aim_at(Goal::LevelPath);
        way.go_to(target);
        journey.go_to_cell(cell);
        journey.hurry();
    }
}

impl<'a> Game<'a> {
    pub(super) fn way(self) -> Way<'a> {
        let journey = self.own.journey();
        let way = journey.smooth();
        Way {
            points: way.points(),
            at: way.at(),
            is_on_path: journey.is_under_way(),
            velocities: way.known(),
        }
    }

    pub(super) fn is_way_over(self, distance: f32) -> bool {
        self.own.is_way_over(self.host.place(), distance)
    }
}

/// # Safety
/// These want a mutant that has its journey (`xr_rs_mutant_controls_body`).
mod ffi {

}

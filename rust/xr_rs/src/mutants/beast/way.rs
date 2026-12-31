//! How mutants differ from others on their way: their controls send them, and are told what becomes of it.

use super::*;
use super::super::kind::Event;
use super::super::states::tree::Deed as Thought;
use super::super::controls::event;
use crate::creatures::player;
use crate::crews;
use crate::navigation::habits::{Habits, Usual, Which};
use crate::navigation::movement::Movement;
use crate::mutants::powers::ghost::Flight;
use crate::npc_memory::ffi::xr_rs_npc_sees;
use crate::physics::mover::Mover;
use crate::reactions::walking::Feet;

impl Feet for Beast {
    unsafe fn steps(&self) {
        self.happens(Event::Steps, 0, 0);
    }
}

impl Habits for Beast {
    /// While the player sees it, or without a player, everything is done at once or as others do it.
    unsafe fn may_defer(&self, me: &Movement, which: Which) -> bool {
        let Some(player) = player() else { return true };
        let is_seen = crews::mind(player).is_some_and(|mind| xr_rs_npc_sees(mind, self.object.address() as usize, 1, null()) != 0);
        !is_seen && Usual.may_defer(me, which)
    }

    unsafe fn passes(&self, _: u32) {
        self.steers(|controls| controls.tell_with(event::TRAVEL_POINT, null()));
    }

    unsafe fn is_built(&self) {
        self.steers(|controls| controls.tell_with(event::PATH_BUILT, null()));
    }

    /// An invisible poltergeist flies.
    unsafe fn moves(&self, me: &Movement, body: *mut Mover, to: &mut Vec3, time: f32) {
        let Some(ghost) = self.kind().and_then(Kind::ghost).filter(|_| self.common.is_invisible.get()) else {
            return me.move_along(body, to, time);
        };
        let (journey, way) = (me.journey(), me.smooth());
        let points = way.points();
        let before = way.at();
        let is_on_path = journey.is_enabled() && !journey.is_completed() && !points.is_empty() && !way.is_over_at(true, before);
        let mut flight = Flight::new(points, before, journey.speed(), journey.wanted_speed(), time, is_on_path);
        let has_moved = flight.go(ghost, points);
        journey.set_speed(flight.speed);
        if before != flight.at {
            way.set_at(flight.at);
            way.passes();
            self.passes(before);
        }
        if flight.arrived {
            way.set_at((points.len() as u32).wrapping_sub(1));
        }
        if has_moved {
            self.object.set_position(flight.place);
        }
        *to = flight.place;
    }

    unsafe fn zones_changed(&self, me: &Movement) {
        Usual.zones_changed(me);
        self.thinks(Thought::Reinit, 0);
    }
}

//! What a stalker knows of the place of an enemy, whether it makes sense to fire there, and how he stands when he does.
//! From `ai_stalker_fire.cpp`.
//!
//! The rules are those of [`rules::aim`](crate::rules::aim).

use super::himself::Himself;
use super::moves::{Moves, STANDS, WAITS};
use crate::math::Vec3;
use crate::npc_memory::mind::Ask as MindAsk;
use crate::npc_memory::{Memory, Object};
use crate::rules::aim::{self, FireSense, Stance};

/// Without an enemy he looks this far for somebody whom he could hit.
const USUAL_RANGE: f32 = 50.0;

impl Himself {
    /// `known_enemy_position`: where this one stands, or where he remembers him to
    pub(super) fn known_place(&self, who: Object) -> Vec3 {
        let place = self.place_of(who);
        if self.sees(who) {
            return place;
        }
        let Some(memory) = self.recall(who) else { return place };
        // He remembers the height of the middle.
        let now: Memory = self.game().fill(MindAsk::Fill, who);
        let known = memory.object_place.position;
        Vec3 { y: known.y - (now.object_place.position.y - place.y), ..known }
    }

    /// `start_pick_distance`
    pub(super) fn range(&self) -> f32 {
        match self.enemy() {
            0 => USUAL_RANGE,
            enemy => USUAL_RANGE.max(self.known_place(enemy).distance_to(self.own_place()) + 1.0),
        }
    }

    /// `fire_make_sense`
    pub(super) fn does_fire_make_sense(&self, reach: f32) -> FireSense {
        match self.enemy() {
            0 => FireSense::No,
            enemy => aim::does_fire_make_sense(
                self.own_place(),
                self.known_place(enemy),
                self.now,
                reach,
                || self.mind().sees(enemy, true, self.game()),
                || self.last_seen(enemy),
            ),
        }
    }
}

impl Moves {
    /// All that the rules need of him. It may be asked for while others look what he sees.
    pub(super) fn stance(&self) -> Stance {
        let now = self.now();
        Stance {
            is_crouching: now.body.get() != STANDS,
            stands_still: now.movement.get() == WAITS,
            is_in_smart_cover: now.cover().is_some() || self.visit().is_entering.get(),
        }
    }
}

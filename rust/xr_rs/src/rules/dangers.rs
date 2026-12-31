//! What NPCs take for a danger: corpses, shots, hits, grenades and places where it is not safe. From
//! `danger_manager.cpp`, `danger_location.cpp`, `ai/stalker/ai_stalker_misc.cpp` and
//! `ai/stalker/ai_stalker_cover.cpp`.
//!
//! How bad a danger is and when it is forgotten is in `npc_memory/dangers.rs`, the dangerous places of a
//! squad in [`super::squad`].

use super::{questions, Game};
use crate::math::Vec3;

questions! {
    /// What the rules ask of the game.
    pub enum Ask {
        // ---- things that lie around ----
        IsExplosive,
        IsItem,
        AvoidPlace,
        IsThrown,
        /// Tells the squad.
        Register,
        IsThrowerThere,
        AddGrenade,
        IsWanted,
        IsBolt,
        CanTake,
    }
}

/// `CAI_Stalker::useful`: he sees something that lies around or flies. Returns whether he wants it.
pub fn look_at_thing(game: Game<Ask>) -> bool {
    let is_explosive = game.is(Ask::IsExplosive);
    if is_explosive && game.is(Ask::IsItem) {
        game.act(Ask::AvoidPlace, 0);
    }
    if is_explosive && game.is(Ask::IsThrown) {
        game.act(Ask::Register, 0);
        if game.is(Ask::IsThrowerThere) {
            game.act(Ask::AddGrenade, 0);
        }
    }
    game.is(Ask::IsWanted) && !game.is(Ask::IsBolt) && game.is(Ask::CanTake)
}

/// `CDangerLocation::useful`
pub fn is_place_dangerous(since: u32, duration: u32, now: u32) -> bool {
    now <= since.wrapping_add(duration)
}

/// `on_danger_location_add`, `on_danger_location_remove`: is something within a dangerous place?
pub fn is_within(position: Vec3, danger: Vec3, radius: f32) -> bool {
    position.distance_to_sqr(danger) <= radius * radius
}

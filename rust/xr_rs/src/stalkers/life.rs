//! What `CAI_Stalker` does as somebody of the world, besides fighting, walking and thinking: `ai_stalker.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::fighter::Setting;
use super::parts::Parts;
use super::world::*;
use crate::creatures::player;
use crate::game_settings::NPCsLookAtActorMinDistance;
use crate::object::{Kind, Object};
use crate::scripts::calls::Function;

impl Parts {
    /// What he touches, as long as he is asked no further
    pub(super) unsafe fn touched(&self) -> impl Iterator<Item = Object> + '_ {
        (*self.touching).all().into_iter().filter_map(Object::new)
    }

    /// `inside_anomaly`
    pub(crate) unsafe fn is_in_anomaly(&self) -> bool {
        self.touched().any(|zone| zone.is(Kind::CustomZone) && is_anomaly(zone) && !is_radioactive(zone))
    }

    /// A script says whether he may look at the player, who is near.
    pub(super) unsafe fn asks_about_player(&self) {
        // He can be there before the player.
        let player = player();
        let distance = player.map_or(f32::MAX, |player| player.position().distance_to(self.object.position()));
        if self.face().0.is_null() || distance >= NPCsLookAtActorMinDistance.get() {
            return;
        }
        if let Some(may) = Function::find_for::<bool>(b"_G.CNPCBeforeLookAtActor") {
            let may: bool = may.ask((self.face(), distance));
            self.fighter.set(Setting::MayLookAtPlayer, may.into());
        }
    }
}

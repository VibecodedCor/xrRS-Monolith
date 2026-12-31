//! What a stalker consists of, for as long as he is there, and what only the game can say of him or do with him yet.

use super::animations::Animations;
use super::fighter::Fighter;
use super::hands::Hands;
use super::looks::Looks;
use super::himself::Himself;
use super::moves::Moves;
use super::walking::Walker;
use super::thinking::Planner;
use crate::common_npc::Npc;
use crate::game_sound::voices::Player;
use crate::items::bag::BagKept;
pub(super) use crate::items::bones::Bones as Armor;
use crate::graphics::hands::{self as models, Bones};
use crate::math::{Matrix, Sphere, Vec3};
use crate::navigation::journey::Journey;
use crate::npc_memory::mind::Mind;
use crate::object::Object;
use crate::ragdoll::support::Support;
use crate::reactions::walking::Walker as Feet;
use crate::rules::sight::Turn;
use crate::scripts::ordered::Ordered;
use crate::senses::Touching;
use crate::weapon::Recoil;
use core::ffi::c_void;

/// `CAI_Stalker`
pub type Him = *mut c_void;

/// It stays where it is.
pub struct Parts {
    pub(crate) it: Him,
    pub(crate) object: Object,
    pub(crate) moves: &'static Moves,
    pub(crate) looks: &'static Looks,
    pub(crate) hands: &'static Hands,
    pub(crate) fighter: &'static Fighter,
    pub(crate) animations: &'static Animations,
    /// How his head and his body turn, packed to single bytes
    pub(crate) head: *mut Turn,
    pub(crate) body: *mut Turn,
    /// `m_weapon_shot_effector`
    pub(crate) recoil: *const Recoil,
    pub(crate) brain: &'static Planner,
    pub(crate) journey: &'static Journey,
    pub(crate) walker: &'static Walker,
    pub(crate) bag: &'static BagKept,
    pub(crate) npc: &'static Npc,
    pub(crate) touching: *const Touching,
    pub(crate) talker: *const Player,
    pub(super) support: *mut Support,
    pub(super) orders: *const Ordered,
    pub(crate) feet: *const Feet,
    /// `m_boneHitProtection`: [`Bones`](crate::items::bones::Bones) of his armor. Null if his model says nothing of it
    pub(super) armor: *const *const Armor,
    /// `m_holder`
    pub(crate) vehicle: *const *const c_void,
}


impl Parts {
    /// The bones of his model
    ///
    /// # Safety
    /// He has one.
    pub(crate) unsafe fn bones(&self) -> Bones {
        models::bones(self.object.visual().cast())
    }

    /// Its motions
    ///
    /// # Safety
    /// As for [`Self::bones`]
    /// How he steps
    pub(crate) unsafe fn feet(&self) -> &Feet {
        &*self.feet
    }
    pub(crate) unsafe fn motions(&self) -> models::Moves {
        models::moves(self.bones())
    }

    /// What he knows
    pub(crate) unsafe fn mind(&self) -> &'static Mind {
        crate::crews::mind(self.object).expect("a stalker knows something")
    }

    /// What the rules ask about him
    pub(super) unsafe fn with_himself<T>(&self, work: impl FnOnce(&Himself) -> T) -> T {
        work(&Himself::new(self, self.mind(), self.squad(), super::world::now()))
    }
}

/// What C++ has in its hands: `CInventoryItem`. Null is none
pub(super) type Item = *mut c_void;

#[derive(Default)]
pub struct Target {
    /// `Center`
    pub center: Vec3,
    /// Of the player: where his eyes are, and from where he sees
    pub first_eye: Vec3,
    pub active_eye: Vec3,
}


//! What a thing that somebody can carry answers and does as its kind says, where its C++ class had virtual functions of `CInventoryItem`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::item::Item;
use super::torch::Torch;
use crate::creatures::trader::Trader;
use crate::graphics::scene::Scene;
use crate::math::Vec3;
use crate::object::Object;
use crate::player::Player;
use crate::stalkers::parts::Parts;
use crate::whole::{Deed, What};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

impl Item {
    unsafe fn torch(it: *mut Item) -> Option<*mut Torch> {
        (*it).object.whole::<Torch>()
    }

    /// `UpdateXForm`: to the hands of who has it
    pub(crate) unsafe fn goes_to_hands(it: *mut Item) {
        if (*it).object.is_for_hands() {
            (*it).object.does(What::FollowsHands, 0, null_mut::<c_void>());
        } else {
            Item::follow_hands(it);
        }
    }

    // ---- being worn ----

    /// `can_be_attached`
    pub(crate) unsafe fn can_be_worn(it: *mut Item) -> bool {
        Item::torch(it).map_or_else(|| Item::can_be_on(it), |torch| Torch::can_be_worn(torch))
    }

    /// `enable`, as its kind does it
    pub(crate) unsafe fn is_turned(it: *mut Item, on: bool) {
        match Item::torch(it) {
            Some(torch) => Torch::is_turned(torch, on),
            None => Item::turn(it, on),
        }
    }

    /// `afterAttach`, `afterDetach`
    pub(crate) unsafe fn is_worn(it: *mut Item, on: bool) {
        match Item::torch(it) {
            Some(torch) => Torch::is_worn(torch, on),
            None => crate::things::xr_rs_thing_activate((*it).object, on),
        }
    }

    /// `renderable_Render`: it is seen on who wears it.
    pub(crate) unsafe fn is_drawn(it: *mut Item, scene: *mut Scene) {
        (*it).object.is_told(Deed::of(What::Drawn, 0, scene));
    }

    // ---- upgrades ----

    /// `install_upgrade_impl`: false if the section has nothing for it
    pub(crate) unsafe fn takes_upgrade(it: *mut Item, section: &CStr) -> bool {
        (*it).object.deed(Deed::of(What::Upgraded, 0, section.as_ptr().cast_mut())).unwrap_or(false)
    }

    // ---- who has it ----

    /// Where the player looks
    pub unsafe fn look_of(player: Object) -> Vec3 {
        Player::of(player).expect("the player").camera().numbers().dir
    }

    /// `g_WeaponBones`: the bones of somebody that hold it, the left one and two of the right hand
    pub(crate) unsafe fn hands_of(who: Object) -> [i32; 3] {
        if let Some(player) = Player::of(who) {
            player.update().hands()
        } else if let Some(him) = Parts::of(who) {
            him.weapon_bones()
        } else if let Some(trader) = who.whole::<Trader>() {
            (*trader).hands()
        } else {
            [-1; 3] // mutants
        }
    }
}

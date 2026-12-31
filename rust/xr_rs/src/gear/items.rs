//! What is worn, eaten and carried: condition, protection, weight and price, how much is left of
//! food and ammunition, where a dropped thing starts. `CInventoryItem`, `CCustomOutfit`, `CHelmet`,
//! `CBackpack`, `CEatableItem` and `CWeaponAmmo`.

use crate::math::{scalar, Matrix, Vec3, EPS_S};

// ---- condition -----------------------------------------------------------------------------

/// `CInventoryItem::ChangeCondition`
pub fn condition(now: f32, change: f32) -> f32 {
    scalar::clamp(now + change, 0.0, 1.0)
}

/// `Hit` of all items: how much a hit changes the condition.
pub fn wear(power: f32, immunity: f32) -> f32 {
    -(power * immunity)
}

/// `GetHitTypeProtection` of outfits and helmets. `bone` is 1 where the bone does not matter.
pub fn protection(full: f32, condition: f32, bone: f32) -> f32 {
    full * condition * bone
}

/// `m_fPowerLoss`: the part of the strength that walking with it on costs. An upgrade may take it
/// down to nothing, a config may not.
pub fn power_loss(value: f32, upgraded: bool) -> f32 {
    scalar::clamp(value, if upgraded { 0.0 } else { crate::math::EPS }, 1.0)
}

// ---- places --------------------------------------------------------------------------------

/// `m_ItemCurrPlace.base_slot_id` from the config's `slot`, where -1 is none.
pub fn base_slot(line: u32) -> u32 {
    line.wrapping_add(1)
}

/// What to do when something is put on or taken off.
pub const SKIN: u32 = 1;
/// Night vision that is on goes off and on again, because it may be another one now.
pub const NIGHT_VISION_AGAIN: u32 = 2;
pub const NIGHT_VISION_OFF: u32 = 4;
/// A helmet that is on goes to the bag.
pub const HELMET_OFF: u32 = 8;
pub const BACKPACK_OFF: u32 = 16;

/// `CCustomOutfit::OnMoveToSlot`, `OnMoveToRuck`. `from_slot`: it was in a slot before.
pub fn dress(puts_on: bool, from_slot: bool, takes_helmet: bool, takes_backpack: bool) -> u32 {
    let mut what = 0;
    if puts_on {
        what |= SKIN;
        if from_slot && !takes_helmet {
            what |= NIGHT_VISION_AGAIN;
        }
        if !takes_helmet {
            what |= HELMET_OFF;
        }
        if !takes_backpack {
            what |= BACKPACK_OFF;
        }
    } else if from_slot {
        what |= SKIN;
        if !takes_helmet {
            what |= NIGHT_VISION_OFF;
        }
    }
    what
}

/// `CHelmet::OnMoveToSlot`, `OnMoveToRuck`
pub fn dress_helmet(puts_on: bool, from_slot: bool) -> u32 {
    match (from_slot, puts_on) {
        (false, _) => 0,
        (true, true) => NIGHT_VISION_AGAIN,
        (true, false) => NIGHT_VISION_OFF,
    }
}

/// `CInventoryItem::CanTrade`
pub fn can_trade(owner_allows: bool, allowed: bool, is_quest_item: bool) -> bool {
    owner_allows && allowed && !is_quest_item
}

// ---- food ----------------------------------------------------------------------------------

/// `CEatableItem::UseBy`: how often it can still be used. 255 is meant to last forever, but
/// `m_iRemainingUses != (-1)` is always true for a byte, so that is used up as well.
pub fn uses_after(uses: u32) -> u32 {
    uses.saturating_sub(1)
}

/// The condition of food says only whether it can be used at all, not how much is left.
pub fn food_condition(max_uses: u32) -> f32 {
    (max_uses > 0) as u32 as f32
}

/// `CEatableItem::Useful`: is it more than an empty box to throw away.
pub fn is_food(is_useful: bool, uses: u32, goes_when_empty: bool) -> bool {
    is_useful && !(uses == 0 && goes_when_empty)
}

/// `CEatableItem::Weight`
pub fn food_weight(full: f32, empty: f32, uses: u32, max_uses: u32) -> f32 {
    let one = if max_uses > 0 { (full - empty) / max_uses as f32 } else { 0.0 };
    empty + uses as f32 * one
}

// ---- ammunition ----------------------------------------------------------------------------

/// `CCartridge::Weight`: of one out of a full box.
pub fn cartridge_weight(box_weight: f32, box_size: f32) -> f32 {
    if box_size > 0.0 {
        box_weight / box_size
    } else {
        0.0
    }
}

/// `CWeaponAmmo::Weight`
pub fn box_weight(full: f32, count: u32, size: u32) -> f32 {
    if size > 0 {
        full * (count as f32 / size as f32)
    } else {
        0.0
    }
}

/// `CWeaponAmmo::Cost`
pub fn box_cost(full: u32, count: u32, size: u32) -> u32 {
    scalar::i_floor(full as f32 * count as f32 / size as f32 + 0.5) as u32
}

// ---- in the hands and out of them ----------------------------------------------------------

/// `CInventoryItem::UpdateXForm`: where a thing is that somebody holds: in the right hand.
///
/// If both hands are in the same place, C++ takes that place without the one of the person, so the
/// thing is somewhere near the middle of the map.
pub fn in_hand(left: Vec3, right: Vec3, person: &Matrix) -> Vec3 {
    if scalar::is_zero(left.sub(right).normalize_safe().magnitude(), EPS_S) {
        right
    } else {
        person.transform_tiny(right)
    }
}

/// `CInventoryItem::activate_physic_shell`: what somebody drops.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Drop {
    /// Where the player looks, or somebody else stands to.
    pub dir: Vec3,
    pub is_player: u32,
    pub player: Vec3,
    pub from: Vec3,
    /// Answer
    pub place: Matrix,
    /// Answer: the speed, for the player's things only.
    pub speed: Vec3,
}

impl Drop {
    pub fn decide(&mut self) {
        self.place = Matrix::from_hpb(self.dir.h(), 0.0, 0.0);
        let mut at = self.from;
        self.speed = Vec3::ZERO;
        if self.is_player != 0 {
            // In front of the player, at the height of the hands
            at = Vec3::new(self.player.x, at.y, self.player.z).mad(self.place.k, 0.3);
            self.speed = Vec3::new(self.dir.x, 0.0, self.dir.z).mul(4.0);
        }
        self.place.c = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_box() {
        assert_eq!(box_weight(0.5, 15, 30), 0.25);
        assert_eq!(box_cost(101, 15, 30), 51);
        assert_eq!(cartridge_weight(0.5, 0.0), 0.0);
    }

    #[test]
    fn food_gets_lighter() {
        assert_eq!(food_weight(1.0, 0.2, 2, 4), 0.2 + 2.0 * (0.8 / 4.0));
        assert_eq!(food_weight(1.0, 0.2, 2, 0), 0.2);
        assert_eq!((uses_after(0), uses_after(1), uses_after(255)), (0, 0, 254));
        assert!(!is_food(true, 0, true) && is_food(true, 0, false) && !is_food(false, 3, false));
    }

    #[test]
    fn a_suit_with_its_own_helmet() {
        assert_eq!(dress(true, false, false, true), SKIN | HELMET_OFF);
        assert_eq!(dress(false, true, false, true), SKIN | NIGHT_VISION_OFF);
        assert_eq!(dress(false, false, false, false), 0);
        assert_eq!(dress_helmet(true, true), NIGHT_VISION_AGAIN);
    }

    #[test]
    fn condition_stays_in_its_limits() {
        assert_eq!(condition(0.5, wear(2.0, 0.5)), 0.0);
        assert_eq!(condition(0.9, 0.5), 1.0);
        assert_eq!((base_slot(u32::MAX), base_slot(0)), (0, 1));
    }
}

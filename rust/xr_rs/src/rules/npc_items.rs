//! What NPCs carry, draw, pick up and sell, from `ai_stalker_alife.cpp`, `ai_stalker_fire.cpp` and
//! `item_manager.cpp`.
//!
//! An NPC that trades offers all it has, and then "buys" back the best things of each kind for
//! itself. What is left over is for sale.

use super::{questions, Game};
use crate::math::scalar::similar;
use crate::math::EPS;

questions! {
    /// What these rules ask of the game. An answer that is not a yes or no is described.
    pub enum Ask {
        // ---- what the NPC carries, by the place in the list ----
        /// How many things.
        Count,
        /// (thing) Can an NPC sell it?
        IsTradable,
        /// (thing) Put it on offer: its price counts as money.
        Offer,
        /// (thing) Note that it stays.
        Keep,
        CanSelect,
        SortOffers,

        // ---- what is on offer, by the place in the list ----
        /// How many things.
        OfferCount,
        Money,
        /// (offer)
        OfferCost,
        /// (offer) What kind of weapon it is, a number. The next question is about this offer too.
        OfferType,
        /// (offer, which: see [`Worth`]) The bits of a float.
        OfferWorth,
        /// (offer)
        IsOfferInSlot,
        /// (offer)
        IsDetector,
        /// (offer) The NPC keeps it, and pays.
        Buy,
        /// (offer) Is it a weapon that uses ammo?
        UsesAmmo,
        /// (offer, weapon on offer)
        IsAmmoFor,

        // ---- a thing that may be sold ----
        IsForNpcs,
        IsPda,
        IsOwnPda,
        IsWanted,

        // ---- weapons carried, by the place in the list. NEW is the one that is new ----
        /// (thing)
        IsNew,
        /// (thing)
        IsWeapon,
        /// (thing) A number.
        WeaponType,
        /// (thing, weapon)
        IsCarriedAmmoFor,
        /// (weapon) The bits of a float.
        Condition,
        /// (weapon) A number.
        Rank,
        /// (weapon) How many types of ammo it takes.
        AmmoTypes,
        /// (weapon, type) The next two questions are about this type.
        LookAtAmmo,
        /// (weapon)
        TakesThisAmmo,
        /// (thing)
        IsThisAmmo,
        /// (thing)
        Destroy,
        /// (thing)
        Drop,

        // ---- the best thing to kill with ----
        /// (thing)
        CanKill,
        HasEnemy,
        /// (thing) The bits of a float.
        Effect,
        /// (thing) A number.
        Cost,
        /// (thing, bits of its value)
        Choose,
        ChooseItsAmmo,
        /// How many things the NPC remembers.
        SeenCount,
        /// (seen)
        IsSeenUseful,
        /// (seen) With what the NPC carries?
        CanSeenKill,
        /// (seen) Does the NPC carry a weapon it is for? The next two are about that.
        MakesKill,
        /// Bits of a float.
        EffectOfThat,
        /// (seen, bits of the value)
        ChooseThatFor,
        /// (seen) Bits of a float.
        SeenEffect,
        /// (seen, bits of its value)
        ChooseSeen,
        /// (seen) With other things that the NPC remembers?
        CanKillWithSeen,
        /// (seen, bits of its value)
        ChooseSeenBoth,

        // ---- things that lie about ----
        IsDestroyed,
        IsEnabled,
        HasPlace,
        IsVisible,
        IsNpcDestroyed,
        IsNpcCarried,
        UsesPlaces,
        IsStalker,
        CanBeTaken,
        IsPositionAllowed,
        IsVertexAllowed,
        HasLevel,
        IsVertexValid,
        IsInsideVertex,
        /// (seen) The bits of a float. The lowest is the best.
        Rating,

        /// (thing) The number of what he carries, for who keeps the offers.
        Id,
    }
}

/// The weapon that is not in the list yet, or just got there.
const NEW: u32 = u32::MAX;

/// Which of the engine's estimates counts.
#[repr(u32)]
#[derive(Clone, Copy)]
enum Worth {
    Item = 0,
    SmallWeapon = 1,
    MainWeapon = 2,
    Detector = 3,
}

/// What an NPC wants one of: the kinds of weapon, and which estimate counts.
const WANTED: [(&[u32], Worth); 4] = [
    (&[1], Worth::Item), // knives
    (&[5], Worth::SmallWeapon),
    (&[6, 7, 8, 9, 11, 12], Worth::MainWeapon),
    (&[4], Worth::Item), // grenades
];

/// The offer with the highest worth above -1, the first one of equals.
fn best_offer(game: Game<Ask>, worth: impl Fn(u32) -> Option<f32>) -> Option<u32> {
    let mut best = None;
    let mut best_worth = -1.0;
    let mut offer = 0;
    while offer < game.number(Ask::OfferCount) {
        if game.number(Ask::Money) >= game.number_of(Ask::OfferCost, offer) {
            if let Some(worth) = worth(offer) {
                if worth > best_worth {
                    best_worth = worth;
                    best = Some(offer);
                }
            }
        }
        offer += 1;
    }
    best
}

fn offer_worth(game: Game<Ask>, offer: u32, worth: Worth) -> f32 {
    f32::from_bits(game.ask(Ask::OfferWorth, offer, worth as u32))
}

/// `choose_weapon`, with one box of ammo (`attach_available_ammo`).
fn choose_weapon(types: &[u32], worth: Worth, game: Game<Ask>) {
    let best = best_offer(game, |offer| {
        if !types.contains(&game.number_of(Ask::OfferType, offer)) {
            return None;
        }
        let worth = offer_worth(game, offer, worth);
        Some(if game.of(Ask::IsOfferInSlot, offer) { worth + 10.0 } else { worth })
    });
    let Some(best) = best else { return };
    game.act(Ask::Buy, best);
    if !game.of(Ask::UsesAmmo, best) {
        return;
    }
    let mut offer = 0;
    while offer < game.number(Ask::OfferCount) {
        if game.number(Ask::Money) >= game.number_of(Ask::OfferCost, offer) && game.ask(Ask::IsAmmoFor, offer, best) != 0 {
            game.act(Ask::Buy, offer);
            return;
        }
        offer += 1;
    }
}

/// `CAI_Stalker::update_sell_info`
pub fn sort_out(game: Game<Ask>) {
    let mut thing = 0;
    while thing < game.number(Ask::Count) {
        if game.of(Ask::IsTradable, thing) {
            game.act(Ask::Offer, thing);
        }
        thing += 1;
    }
    game.act(Ask::SortOffers, 0);
    if game.is(Ask::CanSelect) {
        for (types, worth) in WANTED {
            choose_weapon(types, worth, game);
        }
        let detector = best_offer(game, |offer| {
            game.of(Ask::IsDetector, offer).then(|| offer_worth(game, offer, Worth::Detector))
        });
        if let Some(detector) = detector {
            game.act(Ask::Buy, detector);
        }
    }
    let mut thing = 0;
    while thing < game.number(Ask::Count) {
        if !game.of(Ask::IsTradable, thing) {
            game.act(Ask::Keep, thing);
        }
        thing += 1;
    }
}

/// `CAI_Stalker::tradable_item`: an NPC does not sell its own PDA.
pub fn is_tradable(game: Game<Ask>) -> bool {
    game.is(Ask::IsForNpcs) && !(game.is(Ask::IsPda) && game.is(Ask::IsOwnPda)) && game.is(Ask::IsWanted)
}

/// `CAI_Stalker::enough_ammo`: one box is enough.
fn has_ammo(weapon: u32, game: Game<Ask>) -> bool {
    let mut thing = 0;
    while thing < game.number(Ask::Count) {
        if game.ask(Ask::IsCarriedAmmoFor, thing, weapon) != 0 {
            return true;
        }
        thing += 1;
    }
    false
}

/// `!CAI_Stalker::non_conflicted`: another weapon of the same type as the new one?
fn is_rival(thing: u32, game: Game<Ask>) -> bool {
    !game.of(Ask::IsNew, thing)
        && game.of(Ask::IsWeapon, thing)
        && game.number_of(Ask::WeaponType, thing) == game.number_of(Ask::WeaponType, NEW)
}

/// `CAI_Stalker::can_take`: only a weapon that is better than the one of that type it has.
pub fn can_take(game: Game<Ask>) -> bool {
    if !game.of(Ask::IsWeapon, NEW) {
        return false;
    }
    let new_has_ammo = has_ammo(NEW, game);
    let mut thing = 0;
    while thing < game.number(Ask::Count) {
        if is_rival(thing, game) && is_better(thing, new_has_ammo, game) {
            return false;
        }
        thing += 1;
    }
    true
}

/// The rest of `CAI_Stalker::conflicted`: is the weapon it has at least as good as the new one?
fn is_better(weapon: u32, new_has_ammo: bool, game: Game<Ask>) -> bool {
    let ammo = has_ammo(weapon, game);
    if ammo != new_has_ammo {
        return ammo;
    }
    let condition = |weapon| f32::from_bits(game.number_of(Ask::Condition, weapon));
    let (old, new) = (condition(weapon), condition(NEW));
    if !similar(old, new, 0.05) {
        return old >= new;
    }
    game.number_of(Ask::Rank, weapon) >= game.number_of(Ask::Rank, NEW)
}

/// `CAI_Stalker::on_after_take`: drops the other weapons of that type, and destroys their ammo
/// unless another weapon takes it too (`remove_personal_only_ammo`).
pub fn drop_rivals(game: Game<Ask>) {
    let mut thing = 0;
    while thing < game.number(Ask::Count) {
        if is_rival(thing, game) {
            let mut ammo = 0;
            while ammo < game.number_of(Ask::AmmoTypes, thing) {
                game.act_on(Ask::LookAtAmmo, thing, ammo);
                if !any(game, |other| other != thing && game.of(Ask::IsWeapon, other) && game.of(Ask::TakesThisAmmo, other)) {
                    let mut box_of_it = 0;
                    while box_of_it < game.number(Ask::Count) {
                        if game.of(Ask::IsThisAmmo, box_of_it) {
                            game.act(Ask::Destroy, box_of_it);
                        }
                        box_of_it += 1;
                    }
                }
                ammo += 1;
            }
            game.act(Ask::Drop, thing);
        }
        thing += 1;
    }
}

fn any(game: Game<Ask>, is_it: impl Fn(u32) -> bool) -> bool {
    let mut thing = 0;
    while thing < game.number(Ask::Count) {
        if is_it(thing) {
            return true;
        }
        thing += 1;
    }
    false
}

/// `CAI_Stalker::update_best_item_info_impl`, after the script had its say. First what it carries,
/// then what it has seen and has ammo for or that is ammo for what it has, then what it has seen
/// with ammo that it has seen.
pub fn arm(game: Game<Ask>) {
    let mut best = None;
    let mut best_value = 0.0;
    let mut thing = 0;
    while thing < game.number(Ask::Count) {
        if game.of(Ask::CanKill, thing) {
            let value = if game.is(Ask::HasEnemy) {
                f32::from_bits(game.number_of(Ask::Effect, thing))
            } else {
                game.number_of(Ask::Cost, thing) as f32
            };
            let is_similar = similar(value, best_value, EPS);
            let is_worse = !is_similar && value < best_value;
            let is_better = !is_similar && value > best_value;
            let costs_more = |best| game.number_of(Ask::Cost, thing) > game.number_of(Ask::Cost, best);
            if !is_worse && (is_better || best.is_none_or(costs_more)) {
                best_value = value;
                best = Some(thing);
                game.act_on(Ask::Choose, thing, value.to_bits());
            }
        }
        thing += 1;
    }
    if best.is_some() {
        game.act(Ask::ChooseItsAmmo, 0);
        return;
    }

    let mut best_value = 0.0;
    let mut found = false;
    let mut choose = |what, seen, value: f32| {
        if value > best_value {
            best_value = value;
            found = true;
            game.act_on(what, seen, value.to_bits());
        }
    };
    let mut seen = 0;
    while seen < game.number(Ask::SeenCount) {
        if game.of(Ask::IsSeenUseful, seen) {
            if game.of(Ask::CanSeenKill, seen) {
                choose(Ask::ChooseSeen, seen, f32::from_bits(game.number_of(Ask::SeenEffect, seen)));
            } else if game.of(Ask::MakesKill, seen) {
                choose(Ask::ChooseThatFor, seen, game.float(Ask::EffectOfThat));
            }
        }
        seen += 1;
    }
    if found {
        return;
    }

    let mut best_value = 0.0;
    let mut seen = 0;
    while seen < game.number(Ask::SeenCount) {
        if game.of(Ask::IsSeenUseful, seen) && game.of(Ask::CanKillWithSeen, seen) {
            let value = f32::from_bits(game.number_of(Ask::SeenEffect, seen));
            if value > best_value {
                best_value = value;
                game.act_on(Ask::ChooseSeenBoth, seen, value.to_bits());
            }
        }
        seen += 1;
    }
}

/// `CItemManager::useful`: is it worth remembering?
pub fn is_useful(game: Game<Ask>) -> bool {
    let is_there = !game.is(Ask::IsDestroyed)
        && game.is(Ask::IsEnabled)
        && game.is(Ask::HasPlace)
        && game.is(Ask::IsVisible)
        && !game.is(Ask::IsNpcDestroyed)
        && !game.is(Ask::IsNpcCarried)
        && game.is(Ask::UsesPlaces)
        && game.is(Ask::IsForNpcs);
    if !is_there {
        return false;
    }
    if game.is(Ask::IsStalker) {
        if !game.is(Ask::CanBeTaken) {
            return false;
        }
        // In a fight it may go where it should not.
        if !game.is(Ask::HasEnemy) && !(game.is(Ask::IsPositionAllowed) && game.is(Ask::IsVertexAllowed)) {
            return false;
        }
    }
    game.is(Ask::HasLevel) && game.is(Ask::IsVertexValid) && game.is(Ask::IsInsideVertex)
}

/// `CItemManager::evaluate`: the most expensive is the best.
pub fn rating(cost: u32) -> f32 {
    1000000.0 - cost as f32
}

/// `CItemManager::update`: the thing with the lowest rating, the first one of equals.
pub fn pick(game: Game<Ask>) -> Option<u32> {
    let mut best = None;
    let mut best_rating = f32::MAX;
    let mut seen = 0;
    while seen < game.number(Ask::SeenCount) {
        let rating = f32::from_bits(game.number_of(Ask::Rating, seen));
        if best_rating > rating {
            best_rating = rating;
            best = Some(seen);
        }
        seen += 1;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn keeps_the_best_and_its_ammo() {
        // Two rifles, a pistol it cannot afford after that, two boxes of ammo.
        let (types, costs, worth) = ([6, 7, 5, 0, 0], [50, 60, 100, 5, 5], [1.0, 2.0, 9.0, 0.0, 0.0]);
        let (money, bought) = (RefCell::new(90), RefCell::new(vec![]));
        sort_out(Game(&|what, a, _| match what {
            Ask::CanSelect | Ask::UsesAmmo => 1,
            Ask::OfferCount => 5,
            Ask::Money => *money.borrow(),
            Ask::OfferCost => costs[a as usize],
            Ask::OfferType => types[a as usize],
            Ask::OfferWorth => f32::to_bits(worth[a as usize]),
            Ask::IsAmmoFor => (a >= 3) as u32,
            Ask::Buy => {
                *money.borrow_mut() -= costs[a as usize];
                bought.borrow_mut().push(a);
                0
            }
            _ => 0,
        }));
        assert_eq!(bought.into_inner(), [1, 3]);
    }

    #[test]
    fn better_weapons_of_the_same_type() {
        let take = |old: f32, new: f32, old_rank, new_rank| {
            can_take(Game(&|what, a, _| match what {
                Ask::Count | Ask::IsWeapon => 1,
                Ask::Condition => (if a == NEW { new } else { old }).to_bits(),
                Ask::Rank => if a == NEW { new_rank } else { old_rank },
                _ => 0,
            }))
        };
        assert!(take(0.5, 0.9, 5, 1));
        assert!(!take(0.9, 0.5, 1, 5));
        assert!(take(0.5, 0.52, 1, 2));
        assert!(!take(0.5, 0.52, 2, 2));
    }

    #[test]
    fn picks_the_most_expensive() {
        let costs = [10, 700, 700, 5];
        let game = |what, a: u32, _| if what == Ask::SeenCount { 4 } else { rating(costs[a as usize]).to_bits() };
        assert_eq!(pick(Game(&game)), Some(1));
        assert_eq!(pick(Game(&|_, _, _| 0)), None);
    }
}

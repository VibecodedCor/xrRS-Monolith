//! What scripts ask outfits, helmets, artefacts, boxes of cartridges and food, and change about them. All of it is in
//! [`crate::items::small`], [`crate::items::bones`] and [`crate::anomalies::artefact`].

use super::bind::offer::{offer, offer_fields, only_read, overload, property, ByValue, Nothing, Text};
use super::game_class::{game_class, GameClass};
use super::lua::State;
use crate::anomalies::artefact;
use crate::items::bag::artefacts_held;
use crate::items::bones::Bones;
use crate::items::carried::{Artefact, Cartridges, Food, Thing, Worn};
use crate::items::item::Item;
use crate::items::small;
use crate::gear::items::{box_cost, box_weight, protection};
use crate::items::small::Edible;
use crate::math::Vec3;
use core::ffi::{c_int, CStr};
use core::sync::atomic::Ordering::Relaxed;

game_class! {
    /// `CCustomOutfit`
    Outfit = "CCustomOutfit";
    /// `CHelmet`
    Helmet = "CHelmet";
    /// `CArtefact`
    Found = "CArtefact";
    /// `CWeaponAmmo`
    Cartons = "CWeaponAmmo";
    /// `CBottleItem`
    Bottle = "CBottleItem";
    /// `CEatableItem`
    Eaten = "CEatableItem";
}

type Try<T> = Result<T, &'static str>;

/// Where C++ ended the game
const NOTHING: &str = "there is no such thing";

/// What Rust has of one of these classes
trait Class: GameClass {
    type Own: 'static;
    unsafe fn own<'a>(it: *mut Self) -> Try<&'a mut Self::Own>;
}

macro_rules! own {
    ($($class:ident: $own:ident = |$object:ident| $does:expr;)*) => {$(
        impl Class for $class {
            type Own = $own;
            unsafe fn own<'a>(it: *mut Self) -> Try<&'a mut $own> {
                Self::object(it).and_then(|$object| $does).ok_or(NOTHING)
            }
        }
    )*};
}

own! {
    Outfit: Worn = |it| small::worn(it);
    Helmet: Worn = |it| small::worn(it);
    Found: Artefact = |it| it.whole::<artefact::Artefact>().map(|it| artefact::Artefact::for_scripts(it));
    Cartons: Cartridges = |it| small::cartridges(it);
    Eaten: Food = |it| small::food(it);
}

unsafe fn own<'a, C: Class>(it: *mut C) -> Try<&'a mut C::Own> {
    C::own(it)
}

unsafe fn found(it: *mut Found) -> Try<*mut artefact::Artefact> {
    Found::whole(it).ok_or(NOTHING)
}

unsafe fn thing<'a, C: Class>(it: *mut C) -> Try<&'a Thing> {
    C::object(it).and_then(|it| Item::of(it)).map(|item| &(*item).thing).ok_or(NOTHING)
}

unsafe fn bones<'a, C: Class>(it: *mut C) -> Try<&'a Bones> {
    C::object(it).and_then(|it| small::bones(it)).ok_or(NOTHING)
}

/// How much is kept off, by the kind of hit. C++ read what is behind the numbers for a kind that does not exist.
unsafe fn keeps_off<C: Class<Own = Worn>>(object: *mut C, hit: c_int, bone: f32) -> Try<f32> {
    let full = own(object)?.protection.get(hit as usize).copied().unwrap_or(0.0);
    Ok(protection(full, thing(object)?.condition, bone))
}

/// Scripts give a text for the bone, and C++ took the last two bytes of where it is for the bone's number. So does this: it is nearly always
/// a number that no bone has.
fn bone_of(name: Text) -> i16 {
    name.0 as usize as i16
}

/// A number as scripts get it
trait Tells {
    type As;
    fn tells(self) -> Self::As;
}
macro_rules! tells {
    ($($of:ty => $told:ty;)*) => {$(
        impl Tells for $of {
            type As = $told;
            fn tells(self) -> $told {
                self.into()
            }
        }
    )*};
}
tells! {
    bool => bool;
    f32 => f32;
    i32 => f64;
    u16 => f64;
}

/// Fields of what Rust has of the class. Scripts can only read those behind the `;`.
macro_rules! fields {
    ($class:ty; $($name:literal => $kind:ty: $field:ident $([$i:literal])?),* $(; $($shown:literal => $read:ident),*)?) => {
        vec![
            $(property(
                $name,
                |it: *mut $class| unsafe { own(it).map(|own| own.$field $([$i])?.tells()) },
                |it: *mut $class, to: $kind| {
                    if let Ok(own) = unsafe { own(it) } {
                        own.$field $([$i])? = to;
                    }
                },
            ),)*
            $($(only_read($shown, |it: *mut $class| unsafe { own(it).map(|own| own.$read) }),)*)?
        ]
    };
}

macro_rules! functions {
    ($class:ty; $($name:literal => |$o:ident $(, $a:ident: $of:ty)*| $does:expr;)*) => {
        vec![$(($name, vec![overload(|$o: *mut $class $(, $a: $of)*| unsafe { $does })])),*]
    };
}

/// # Safety
/// `l` is a state where C++ has registered `CCustomOutfit`.
pub unsafe fn offer_outfit(l: *mut State) {
    Outfit::begin(l);
    offer_fields::<Outfit>(l, fields! { Outfit;
        c"m_fPowerLoss" => f32: power_loss,
        c"m_fHealthRestoreSpeed" => f32: health,
        c"m_fRadiationRestoreSpeed" => f32: radiation,
        c"m_fSatietyRestoreSpeed" => f32: satiety,
        c"m_fPowerRestoreSpeed" => f32: power,
        c"m_fBleedingRestoreSpeed" => f32: bleeding,
        c"m_additional_weight" => f32: more_weight[0],
        c"m_additional_weight2" => f32: more_weight[1];
        c"bIsHelmetAvaliable" => takes_helmet,
        c"bIsBackpackAvaliable" => takes_backpack });
    offer::<Outfit>(l, functions! { Outfit;
        c"BonePassBullet" => |o, bone: c_int| bones(o).map(|all| f32::from(u8::from(all.of(bone as i16).lets_bullets_through)));
        c"get_HitFracActor" => |o| bones(o).map(|all| all.for_player());
        c"get_artefact_count" => |o| own(o).map(|worn| f64::from(artefacts_held(worn)));
        c"GetDefHitTypeProtection" => |o, hit: c_int| keeps_off(o, hit, 1.0);
        c"GetHitTypeProtection" => |o, hit: c_int, bone: Text| keeps_off(o, hit, bones(o)?.of(bone_of(bone)).share);
        c"GetBoneArmor" => |o, bone: i16| bones(o).map(|all| all.of(bone).armor);
    });
}

/// # Safety
/// `l` is a state where C++ has registered `CHelmet`.
pub unsafe fn offer_helmet(l: *mut State) {
    Helmet::begin(l);
    offer_fields::<Helmet>(l, fields! { Helmet;
        c"m_fPowerLoss" => f32: power_loss,
        c"m_fHealthRestoreSpeed" => f32: health,
        c"m_fRadiationRestoreSpeed" => f32: radiation,
        c"m_fSatietyRestoreSpeed" => f32: satiety,
        c"m_fPowerRestoreSpeed" => f32: power,
        c"m_fBleedingRestoreSpeed" => f32: bleeding });
    offer::<Helmet>(l, functions! { Helmet;
        c"get_HitFracActor" => |o| bones(o).map(|all| all.for_player());
        c"GetDefHitTypeProtection" => |o, hit: c_int| keeps_off(o, hit, 1.0);
        c"GetHitTypeProtection" => |o, hit: c_int, bone: Text| keeps_off(o, hit, bones(o)?.of(bone_of(bone)).share);
        c"GetBoneArmor" => |o, bone: i16| bones(o).map(|all| all.of(bone).armor);
    });
}

/// # Safety
/// `l` is a state where C++ has registered `CArtefact`, and none of its kinds yet.
pub unsafe fn offer_artefact(l: *mut State) {
    Found::begin(l);
    offer_fields::<Found>(l, fields! { Found;
        c"m_bCanSpawnZone" => bool: makes_zone,
        c"m_fHealthRestoreSpeed" => f32: health,
        c"m_fRadiationRestoreSpeed" => f32: radiation,
        c"m_fSatietyRestoreSpeed" => f32: satiety,
        c"m_fPowerRestoreSpeed" => f32: power,
        c"m_fBleedingRestoreSpeed" => f32: bleeding,
        c"m_additional_weight" => f32: more_weight });
    offer::<Found>(l, functions! { Found;
        c"CanBeActivated" => |o| own(o).map(|all| all.makes_zone);
        c"AdditionalInventoryWeight" => |o| own(o).map(|all| all.more_weight);
        c"ActivateArtefact" => |o| found(o).map(|it| {
            artefact::Artefact::activate(it);
            Nothing
        });
        c"FollowByPath" => |o, path: Text, first: i32, force: ByValue<Vec3>| found(o).map(|it| {
            artefact::Artefact::follow(it, if path.0.is_null() { c"" } else { CStr::from_ptr(path.0) }, first, force.0);
            Nothing
        });
        c"SwitchVisibility" => |o, on: bool| found(o).map(|it| {
            artefact::Artefact::appears(it, on);
            Nothing
        });
        c"GetAfRank" => |o| own(o).map(|all| f32::from(all.rank));
    });
}

/// # Safety
/// `l` is a state where C++ has registered `CWeaponAmmo`.
pub unsafe fn offer_cartridges(l: *mut State) {
    Cartons::begin(l);
    offer_fields::<Cartons>(l, fields! { Cartons;
        c"m_boxSize" => u16: size,
        c"m_boxCurr" => u16: left,
        c"m_tracer" => bool: tracer,
        c"m_4to1_tracer" => bool: one_tracer_in_five });
    offer::<Cartons>(l, functions! { Cartons;
        c"Weight" => |o| own(o).and_then(|all| Ok(box_weight(thing(o)?.weight, all.left.into(), all.size.into())));
        c"Cost" => |o| own(o).and_then(|all| Ok(f64::from(box_cost(thing(o)?.cost, all.left.into(), all.size.into()))));
    });
}

/// # Safety
/// `l` is a state where C++ has registered `CBottleItem`.
pub unsafe fn offer_bottles(l: *mut State) {
    Bottle::begin(l);
    offer::<Bottle>(l, functions! { Bottle;
        c"BreakToPieces" => |o| Bottle::whole::<Edible>(o).ok_or(NOTHING).map(|it| {
            Edible::breaks(it);
            Nothing
        });
    });
}

/// # Safety
/// `l` is a state where C++ has registered `CEatableItem`, which has its `CGameObject` `at` so many bytes.
pub unsafe fn offer_food(l: *mut State) {
    offer_fields::<Eaten>(l, fields! { Eaten;
        c"m_bRemoveAfterUse" => i32: goes_when_empty,
        c"m_fWeightFull" => f32: full_weight,
        c"m_fWeightEmpty" => f32: empty_weight });
    offer::<Eaten>(l, functions! { Eaten;
        c"Empty" => |o| own(o).map(|all| all.left == 0);
        c"CanDelete" => |o| own(o).map(|all| all.goes_when_empty == 1);
        c"GetMaxUses" => |o| own(o).map(|all| f32::from(all.most));
        c"GetRemainingUses" => |o| own(o).map(|all| f32::from(all.left));
        c"SetRemainingUses" => |o, to: u8| own(o).map(|all| {
            if to <= all.most {
                all.left = to;
            }
            Nothing
        });
        c"Weight" => |o| own(o).and_then(|all| Ok(all.weight(thing(o)?)));
        c"Cost" => |o| thing(o).map(|thing| f64::from(thing.cost));
    });
}

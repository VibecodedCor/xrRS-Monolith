//! Which class an object is, and what it is besides: a table instead of C++'s type information and a virtual function for each question.
//!
//! An object keeps its kind as a number, [`AbstractFields::kind`](super::fields::AbstractFields::kind). C++ has the numbers of those that it
//! asks for in `xr_rs_records.h`.

use core::ffi::CStr;

/// A bit for each kind
pub type Kinds = u128;

macro_rules! kinds {
    ($($name:ident: $($base:ident)*;)*) => {
        /// `CSE_` and this name. The first eight are parts of others, and no objects by themselves.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        pub enum Kind { $($name),* }

        impl Kind {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];

            /// The classes that this one is made from
            pub const fn bases(self) -> &'static [Self] {
                match self { $(Self::$name => &[$(Self::$base),*]),* }
            }

            pub const fn name(self) -> &'static CStr {
                const fn c_str(text: &'static str) -> &'static CStr {
                    match CStr::from_bytes_with_nul(text.as_bytes()) {
                        Ok(text) => text,
                        Err(_) => panic!(),
                    }
                }
                match self { $(Self::$name => const { c_str(concat!("CSE_", stringify!($name), "\0")) }),* }
            }
        }
    };
}
kinds! {
    Visual:;
    Motion:;
    Shape:;
    PHSkeleton:;
    ALifeSchedulable:;
    ALifeGroupAbstract:;
    ALifeInventoryItem:;
    ALifeTraderAbstract:;
    Abstract:;
    Spectator: Abstract;
    Temporary: Abstract;
    AbstractVisual: Abstract Visual;
    ALifeGraphPoint: Abstract;
    ALifeObject: Abstract;
    ALifeDynamicObject: ALifeObject;
    ALifeDynamicObjectVisual: ALifeDynamicObject Visual;
    ALifePHSkeletonObject: ALifeDynamicObjectVisual PHSkeleton;
    ALifeSpaceRestrictor: ALifeDynamicObject Shape;
    ALifeLevelChanger: ALifeSpaceRestrictor;
    ALifeSmartZone: ALifeSpaceRestrictor ALifeSchedulable;
    ALifeObjectPhysic: ALifeDynamicObjectVisual PHSkeleton;
    ALifeObjectHangingLamp: ALifeDynamicObjectVisual PHSkeleton;
    ALifeObjectProjector: ALifeDynamicObjectVisual PHSkeleton;
    ALifeHelicopter: ALifeDynamicObjectVisual Motion PHSkeleton;
    ALifeCar: ALifeDynamicObjectVisual PHSkeleton;
    ALifeObjectBreakable: ALifeDynamicObjectVisual;
    ALifeObjectClimable: Shape ALifeDynamicObject;
    ALifeMountedWeapon: ALifeDynamicObjectVisual;
    ALifeStationaryMgun: ALifeDynamicObjectVisual PHSkeleton;
    ALifeTeamBaseZone: ALifeSpaceRestrictor;
    ALifeInventoryBox: ALifeDynamicObjectVisual;
    ALifeItem: ALifeDynamicObjectVisual ALifeInventoryItem;
    ALifeItemTorch: ALifeItem;
    ALifeItemAmmo: ALifeItem;
    ALifeItemWeapon: ALifeItem;
    ALifeItemWeaponMagazined: ALifeItemWeapon;
    ALifeItemWeaponMagazinedWGL: ALifeItemWeaponMagazined;
    ALifeItemWeaponShotGun: ALifeItemWeaponMagazined;
    ALifeItemWeaponAutoShotGun: ALifeItemWeaponShotGun;
    ALifeItemDetector: ALifeItem;
    ALifeItemArtefact: ALifeItem;
    ALifeItemPDA: ALifeItem;
    ALifeItemDocument: ALifeItem;
    ALifeItemGrenade: ALifeItem;
    ALifeItemExplosive: ALifeItem;
    ALifeItemBolt: ALifeItem;
    ALifeItemCustomOutfit: ALifeItem;
    ALifeItemHelmet: ALifeItem;
    ALifeTrader: ALifeDynamicObjectVisual ALifeTraderAbstract;
    ALifeCustomZone: ALifeSpaceRestrictor;
    ALifeAnomalousZone: ALifeCustomZone;
    ALifeTorridZone: ALifeCustomZone Motion;
    ALifeZoneVisual: ALifeAnomalousZone Visual;
    ALifeCreatureAbstract: ALifeDynamicObjectVisual;
    ALifeMonsterAbstract: ALifeCreatureAbstract ALifeSchedulable;
    ALifeCreatureActor: ALifeCreatureAbstract ALifeTraderAbstract PHSkeleton;
    ALifeCreatureCrow: ALifeCreatureAbstract;
    ALifeCreaturePhantom: ALifeCreatureAbstract;
    ALifeMonsterRat: ALifeMonsterAbstract ALifeInventoryItem;
    ALifeMonsterZombie: ALifeMonsterAbstract;
    ALifeMonsterBase: ALifeMonsterAbstract PHSkeleton;
    ALifePsyDogPhantom: ALifeMonsterBase;
    ALifeHumanAbstract: ALifeTraderAbstract ALifeMonsterAbstract;
    ALifeHumanStalker: ALifeHumanAbstract PHSkeleton;
    ALifeOnlineOfflineGroup: ALifeDynamicObject ALifeSchedulable;
    SmartCover: ALifeDynamicObject Shape;
    ALifeGroupTemplate: ALifeMonsterBase ALifeGroupAbstract;
}

const COUNT: usize = Kind::ALL.len();

/// Everything that an object of a kind is. A class comes after its bases, so one pass is enough.
const IS: [Kinds; COUNT] = {
    let mut is = [0; COUNT];
    let mut i = 0;
    while i < COUNT {
        is[i] = 1 << i;
        let bases = Kind::ALL[i].bases();
        let mut b = 0;
        while b < bases.len() {
            assert!((bases[b] as usize) < i, "a class before its base");
            is[i] |= is[bases[b] as usize];
            b += 1;
        }
        i += 1;
    }
    is
};

impl Kind {
    /// No object, only a part of others
    pub const fn is_part(self) -> bool {
        self as u8 <= Self::ALifeTraderAbstract as u8
    }

    pub const fn is(self, wanted: Self) -> bool {
        IS[self as usize] >> wanted as u8 & 1 != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_stalker_is() {
        use Kind::*;
        for kind in [ALifeHumanStalker, ALifeTraderAbstract, ALifeSchedulable, PHSkeleton, Visual, ALifeObject, Abstract] {
            assert!(ALifeHumanStalker.is(kind), "{kind:?}");
        }
        for kind in [ALifeInventoryItem, Shape, ALifeTrader, ALifeMonsterBase] {
            assert!(!ALifeHumanStalker.is(kind), "{kind:?}");
        }
        assert!(!ALifeDynamicObject.is(ALifeHumanStalker));
    }
}

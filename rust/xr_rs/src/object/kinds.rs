//! Which [`Kind`] each of the classes is that make objects of a level. Many differ by name only, or by what their weapon can do.
//!
//! Original code by GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use crate::items::states::kind::*;
use crate::scripts::class_list::{Client, CLIENT_NAMES};
use crate::whole::Kind;
use core::ffi::CStr;

/// What an object of this class is, and of a weapon, which one: [`crate::items::states::kind`]
pub(crate) const fn of(class: Client) -> (Kind, u32) {
    use Client::*;
    if let Some(gun) = gun(class) {
        return (Kind::Gun, gun);
    }
    let kind = match class {
        CActor => Kind::Player,
        CAI_Stalker => Kind::Stalker,
        CAI_Trader => Kind::Trader,
        CAI_Crow => Kind::Crow,
        CAI_Rat => Kind::Rat,
        CPhantom => Kind::Phantom,

        CAI_Flesh => Kind::Flesh,
        CChimera => Kind::Chimera,
        CAI_Dog => Kind::Dog,
        CAI_Bloodsucker => Kind::Bloodsucker,
        CAI_Boar => Kind::Boar,
        CAI_PseudoDog => Kind::Pseudodog,
        CPsyDog => Kind::PsyDog,
        CPsyDogPhantom => Kind::PsyDogPhantom,
        CBurer => Kind::Burer,
        CPseudoGigant => Kind::Giant,
        CController => Kind::Controller,
        CPoltergeist => Kind::Poltergeist,
        CZombie => Kind::Zombie,
        CFracture => Kind::Fracture,
        CSnork => Kind::Snork,
        CCat => Kind::Cat,
        CTushkano => Kind::Tushkano,

        CCar => Kind::Car,
        CHelicopter => Kind::Helicopter,
        CHolderEntityObject => Kind::Seat,
        CWeaponStatMgun => Kind::Stand,

        CMercuryBall => Kind::MercuryBall,
        CBastArtefact => Kind::BastArtefact,
        CGraviArtefact => Kind::GraviArtefact,
        CBlackGraviArtefact => Kind::BlackGraviArtefact,
        CElectricBall => Kind::ElectricBall,
        CArtefact | CBlackDrops | CDummyArtefact | CZudaArtefact | CThornArtefact | CFadedBall | CRustyHairArtefact | CGalantineArtefact => Kind::Artefact,

        CWeaponAmmo => Kind::Ammo,
        CScope => Kind::Scope,
        CSilencer => Kind::Silencer,
        CGrenadeLauncher => Kind::Launcher,
        CBolt => Kind::Bolt,
        CF1 | CRGD5 => Kind::Grenade,
        CFlare => Kind::Flare,
        CExplosiveItem => Kind::Canister,
        CExplosiveRocket => Kind::Rocket,

        CMedkit => Kind::Medkit,
        CAntirad => Kind::Antirad,
        CFoodItem => Kind::Meal,
        CBottleItem => Kind::Bottle,
        CInfoDocument => Kind::Document,
        CInventoryItemObject => Kind::Thing,
        CScientificOutfit | CStalkerOutfit | CMilitaryOutfit | CExoOutfit => Kind::Outfit,
        CHelmet => Kind::Helmet,
        CBackpack => Kind::Backpack,

        CCustomZone => Kind::Zone,
        CMosquitoBald => Kind::Mosquito,
        CMincer => Kind::Mincer,
        CRadioactiveZone => Kind::Radioactive,
        CHairsZone => Kind::Hairs,
        CTorridZone => Kind::Torrid,
        CAmebaZone => Kind::Ameba,
        CNoGravityZone => Kind::NoGravity,
        CZoneCampfire => Kind::Campfire,
        CLevelChanger => Kind::WayOut,
        CScriptZone => Kind::ScriptZone,
        CSmartZone => Kind::SmartZone,
        CSpaceRestrictor => Kind::Restrictor,
        CSmartCoverObject => Kind::SmartCover,

        CSimpleDetector => Kind::SimpleDetector,
        CAdvancedDetector => Kind::AdvancedDetector,
        CEliteDetector => Kind::EliteDetector,
        CScientificDetector => Kind::ScientificDetector,
        CDosimeter => Kind::Dosimeter,
        CFlashlight => Kind::Flashlight,
        CCustomDevice => Kind::Device,
        CTorch => Kind::Torch,
        CPda => Kind::Pda,

        CProjector => Kind::Projector,
        CHangingLamp => Kind::Lamp,
        CPhysicObject => Kind::Loose,
        CDestroyablePhysicsObject => Kind::Destroyable,
        CPhysicsSkeletonObject => Kind::Debris,
        CBreakableObject => Kind::Pane,
        CClimableObject => Kind::Ladder,
        CInventoryBox => Kind::Chest,
        CScriptObject => Kind::Scripted,
        _ => panic!("a weapon is found above"),
    };
    (kind, 0)
}

const fn gun(class: Client) -> Option<u32> {
    use Client::*;
    const ONE_BY_ONE: u32 = MAGAZINED | PISTOL;
    Some(match class {
        CWeaponMagazined | CWeaponFN2000 | CWeaponLR300 | CWeaponVal | CWeaponVintorez => MAGAZINED,
        CWeaponMagazinedWGrenade | CWeaponAK74 | CWeaponGroza => MAGAZINED | LAUNCHER,
        CWeaponSSRS => MAGAZINED | SSRS,

        CWeaponPM | CWeaponFORT | CWeaponHPSA | CWeaponWalther | CWeaponUSP45 => MAGAZINED | AUTO_PISTOL | FIRES_WHILE_WORKING,
        CWeaponSVU => ONE_BY_ONE,
        CWeaponSVD => ONE_BY_ONE | SVD,
        CWeaponRPG7 => ONE_BY_ONE | RPG7,
        CWeaponBinoculars => ONE_BY_ONE | BINOCULARS,
        CWeaponShotgun => ONE_BY_ONE | SHOTGUN,
        CWeaponBM16 => ONE_BY_ONE | SHOTGUN | DOUBLE_BARREL,
        CWeaponRG6 => ONE_BY_ONE | SHOTGUN | RG6,
        CWeaponKnife => KNIFE,
        _ => return None,
    })
}

/// All of it is known when the game is built.
pub(crate) static KINDS: [(Kind, u32); Client::COUNT] = {
    let mut all = [(Kind::Thing, 0); Client::COUNT];
    let mut i = 0;
    while i < all.len() {
        all[i] = of(Client::ALL[i]);
        i += 1;
    }
    all
};

/// What an object is that a script makes itself, by the name of the class for scripts. None: scripts cannot make one.
pub(crate) fn of_name(name: &CStr) -> Option<(Kind, u32)> {
    Some(match name.to_bytes() {
        b"CWeaponAutomaticShotgun" => (Kind::Gun, MAGAZINED | AUTO_SHOTGUN),
        b"CCustomOutfit" => (Kind::Outfit, 0),
        b"hanging_lamp" => (Kind::Lamp, 0),
        b"smart_cover_object" => (Kind::SmartCover, 0),
        b"ce_script_zone" => (Kind::ScriptZone, 0),
        b"ce_smart_zone" => (Kind::SmartZone, 0),
        // The script moves it, or nobody does.
        b"CGameObject" | b"DLL_Pure" => (Kind::Scripted, 0),
        _ => KINDS[CLIENT_NAMES.iter().position(|one| *one == name)?],
    })
}

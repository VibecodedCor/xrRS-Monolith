//! The classes that the game can make objects of: what a config calls each (`class = O_ACTOR`), what scripts call it (`clsid.actor`), and which
//! object of the client and of the server it is. Scripts add their own. What makes the objects: [`class_makers`](super::class_makers).
//!
//! Where a class is among all of them, ordered by id, is also its number in scripts (`clsid.wpn_ak74_s`).
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use crate::entities::kinds::Kind::{self, *};
use core::ffi::{c_char, CStr};
use std::collections::BTreeSet;
use std::sync::Mutex;

/// Eight letters, the first one in the highest byte.
pub type ClassId = u64;

macro_rules! clients {
    ($($name:ident)*) => {
        /// The classes of objects in the level, by the names of the C++ classes they were
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        pub enum Client { $($name),* }
        impl Client {
            pub(crate) const ALL: &[Client] = &[$(Client::$name),*];
            pub(crate) const COUNT: usize = Client::ALL.len();
        }
        pub(crate) const CLIENT_NAMES: &[&CStr] = &[$(match CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()) { Ok(name) => name, Err(_) => panic!() }),*];
    };
}

clients! {
    CActor CAI_Flesh CChimera CAI_Dog CAI_Stalker CAI_Bloodsucker CAI_Boar
    CAI_PseudoDog CPsyDog CPsyDogPhantom CBurer CPseudoGigant CController CPoltergeist CZombie CFracture CSnork CCat CTushkano CPhantom CAI_Trader
    CAI_Crow CAI_Rat CCar CHelicopter CMercuryBall CBlackDrops CBlackGraviArtefact CBastArtefact CDummyArtefact CZudaArtefact CThornArtefact
    CFadedBall CElectricBall CRustyHairArtefact CGalantineArtefact CGraviArtefact CArtefact CWeaponMagazined CWeaponMagazinedWGrenade CWeaponFN2000
    CWeaponAK74 CWeaponLR300 CWeaponHPSA CWeaponPM CWeaponFORT CWeaponBinoculars CWeaponShotgun CWeaponSVD CWeaponSVU CWeaponRPG7 CWeaponVal
    CWeaponVintorez CWeaponWalther CWeaponUSP45 CWeaponGroza CWeaponKnife CWeaponBM16 CWeaponRG6 CWeaponAmmo CScope CSilencer CGrenadeLauncher CBolt
    CMedkit CAntirad CFoodItem CBottleItem CExplosiveItem CInfoDocument CInventoryItemObject CScientificOutfit CStalkerOutfit CMilitaryOutfit
    CExoOutfit CHelmet CBackpack CF1 CRGD5 CExplosiveRocket CCustomZone CMosquitoBald CMincer CRadioactiveZone CHairsZone CLevelChanger CScriptZone
    CSmartZone CSpaceRestrictor CTorridZone CAmebaZone CNoGravityZone CZoneCampfire CSimpleDetector CAdvancedDetector CEliteDetector
    CScientificDetector CTorch CPda CFlare CFlashlight CDosimeter CCustomDevice CProjector CWeaponStatMgun CHangingLamp CPhysicObject CScriptObject
    CBreakableObject CClimableObject CPhysicsSkeletonObject CDestroyablePhysicsObject CHolderEntityObject CInventoryBox CSmartCoverObject CWeaponSSRS
}
use Client::*;

/// No object of this side
pub const NONE: u8 = u8::MAX;

#[derive(Clone, Copy)]
pub struct Class {
    id: ClassId,
    pub name: *const c_char,
    /// A [`Client`] or [`NONE`]
    pub client: u8,
    /// A [`Kind`] or [`NONE`]
    pub server: u8,
    /// Which of the makers that scripts have given, -1 for a class of the engine
    pub maker: i32,
}
// The names stay for good.
unsafe impl Sync for Class {}

const fn new(id: &[u8; 8], name: &'static CStr, client: u8, server: u8) -> Class {
    Class { id: u64::from_be_bytes(*id), name: name.as_ptr(), client, server, maker: -1 }
}
const fn class(id: &[u8; 8], name: &'static CStr, client: Client, server: Kind) -> Class {
    new(id, name, client as u8, server as u8)
}
const fn server_only(id: &[u8; 8], name: &'static CStr, server: Kind) -> Class {
    new(id, name, NONE, server as u8)
}
/// Games of several players are gone, and the game and the manager of the HUD are no objects. Their names stay: scripts may mention them, and the numbers that scripts get for all classes stay the
/// same only as long as no class is missing.
const fn gone(id: &[u8; 8], name: &'static CStr) -> Class {
    new(id, name, NONE, NONE)
}

#[rustfmt::skip]
static ENGINE: &[Class] = &[
    gone(b"G_LEVEL ", c"level"),
    gone(b"G_PERSIS", c"game"),
    gone(b"HUD_MNGR", c"hud_manager"),
    gone(b"SV_SINGL", c"game_sv_single"),
    gone(b"CL_SINGL", c"game_cl_single"),
    gone(b"UI_SINGL", c"game_ui_single"),
    gone(b"SV_DM   ", c"game_sv_deathmatch"),
    gone(b"SV_TDM  ", c"game_sv_team_deathmatch"),
    gone(b"SV_AHUNT", c"game_sv_artefact_hunt"),
    gone(b"SV_CTA  ", c"game_sv_capture_the_artefact"),
    gone(b"CL_DM   ", c"game_cl_deathmatch"),
    gone(b"CL_TDM  ", c"game_cl_team_deathmatch"),
    gone(b"CL_AHUNT", c"game_cl_artefact_hunt"),
    gone(b"CL_CTA  ", c"game_cl_capture_the_artefact"),
    gone(b"UI_DM   ", c"game_ui_deathmatch"),
    gone(b"UI_TDM  ", c"game_ui_team_deathmatch"),
    gone(b"UI_AHUNT", c"game_ui_artefact_hunt"),
    gone(b"UI_CTA  ", c"game_ui_capture_the_artefact"),
    class(b"O_ACTOR ", c"actor", CActor, ALifeCreatureActor),
    server_only(b"AI_FLE_G", c"flesh_group", ALifeGroupTemplate),
    server_only(b"AI_GRAPH", c"graph_point", ALifeGraphPoint),
    server_only(b"ON_OFF_G", c"online_offline_group", ALifeOnlineOfflineGroup),
    server_only(b"SPECT   ", c"spectator", Spectator),
    class(b"AI_FLESH", c"flesh", CAI_Flesh, ALifeMonsterBase),
    class(b"AI_HIMER", c"chimera", CChimera, ALifeMonsterBase),
    class(b"AI_DOG_R", c"dog_red", CAI_Dog, ALifeMonsterBase),
    class(b"AI_STL  ", c"stalker", CAI_Stalker, ALifeHumanStalker),
    class(b"AI_BLOOD", c"bloodsucker", CAI_Bloodsucker, ALifeMonsterBase),
    class(b"AI_BOAR ", c"boar", CAI_Boar, ALifeMonsterBase),
    class(b"AI_DOG_B", c"dog_black", CAI_PseudoDog, ALifeMonsterBase),
    class(b"AI_DOG_P", c"psy_dog", CPsyDog, ALifeMonsterBase),
    class(b"AI_DOG_F", c"psy_dog_phantom", CPsyDogPhantom, ALifePsyDogPhantom),
    class(b"AI_BURER", c"burer", CBurer, ALifeMonsterBase),
    class(b"AI_GIANT", c"pseudo_gigant", CPseudoGigant, ALifeMonsterBase),
    class(b"AI_CONTR", c"controller", CController, ALifeMonsterBase),
    class(b"AI_POLTR", c"poltergeist", CPoltergeist, ALifeMonsterBase),
    class(b"AI_ZOM  ", c"zombie", CZombie, ALifeMonsterBase),
    class(b"AI_FRACT", c"fracture", CFracture, ALifeMonsterBase),
    class(b"AI_SNORK", c"snork", CSnork, ALifeMonsterBase),
    class(b"AI_CAT  ", c"cat", CCat, ALifeMonsterBase),
    class(b"AI_TUSH ", c"tushkano", CTushkano, ALifeMonsterBase),
    class(b"AI_PHANT", c"phantom", CPhantom, ALifeCreaturePhantom),
    class(b"AI_TRADE", c"trader", CAI_Trader, ALifeTrader),
    class(b"AI_CROW ", c"crow", CAI_Crow, ALifeCreatureCrow),
    class(b"AI_RAT  ", c"rat", CAI_Rat, ALifeMonsterRat),
    class(b"C_NIVA  ", c"car", CCar, ALifeCar),
    class(b"C_HLCPTR", c"helicopter", CHelicopter, ALifeHelicopter),
    class(b"AF_MBALL", c"art_mercury_ball", CMercuryBall, ALifeItemArtefact),
    class(b"AF_BDROP", c"art_black_drops", CBlackDrops, ALifeItemArtefact),
    class(b"AF_NEEDL", c"art_needles", CBlackGraviArtefact, ALifeItemArtefact),
    class(b"AF_BAST ", c"art_bast_artefact", CBastArtefact, ALifeItemArtefact),
    class(b"AF_BGRAV", c"art_gravi_black", CBlackGraviArtefact, ALifeItemArtefact),
    class(b"AF_DUMMY", c"art_dummy", CDummyArtefact, ALifeItemArtefact),
    class(b"AF_ZUDA ", c"art_zuda", CZudaArtefact, ALifeItemArtefact),
    class(b"AF_THORN", c"art_thorn", CThornArtefact, ALifeItemArtefact),
    class(b"AF_FBALL", c"art_faded_ball", CFadedBall, ALifeItemArtefact),
    class(b"AF_EBALL", c"art_electric_ball", CElectricBall, ALifeItemArtefact),
    class(b"AF_RHAIR", c"art_rusty_hair", CRustyHairArtefact, ALifeItemArtefact),
    class(b"AF_GALAN", c"art_galantine", CGalantineArtefact, ALifeItemArtefact),
    class(b"AF_GRAVI", c"art_gravi", CGraviArtefact, ALifeItemArtefact),
    class(b"ARTEFACT", c"artefact", CGraviArtefact, ALifeItemArtefact),
    class(b"AF_CTA  ", c"art_cta", CArtefact, ALifeItemArtefact),
    class(b"W_WMAGAZ", c"wpn_wmagaz", CWeaponMagazined, ALifeItemWeaponMagazined),
    class(b"W_WMAGGL", c"wpn_wmaggl", CWeaponMagazinedWGrenade, ALifeItemWeaponMagazinedWGL),
    class(b"W_FN2000", c"wpn_fn2000", CWeaponFN2000, ALifeItemWeaponMagazinedWGL),
    class(b"W_AK74  ", c"wpn_ak74", CWeaponAK74, ALifeItemWeaponMagazinedWGL),
    class(b"W_LR300 ", c"wpn_lr300", CWeaponLR300, ALifeItemWeaponMagazined),
    class(b"W_HPSA  ", c"wpn_hpsa", CWeaponHPSA, ALifeItemWeaponMagazined),
    class(b"W_PM    ", c"wpn_pm", CWeaponPM, ALifeItemWeaponMagazined),
    class(b"W_FORT  ", c"wpn_fort", CWeaponFORT, ALifeItemWeaponMagazined),
    class(b"W_BINOC ", c"wpn_binocular", CWeaponBinoculars, ALifeItemWeaponMagazined),
    class(b"W_SHOTGN", c"wpn_shotgun", CWeaponShotgun, ALifeItemWeaponShotGun),
    class(b"W_SVD   ", c"wpn_svd", CWeaponSVD, ALifeItemWeaponMagazined),
    class(b"W_SVU   ", c"wpn_svu", CWeaponSVU, ALifeItemWeaponMagazined),
    class(b"W_RPG7  ", c"wpn_rpg7", CWeaponRPG7, ALifeItemWeaponMagazined),
    class(b"W_VAL   ", c"wpn_val", CWeaponVal, ALifeItemWeaponMagazined),
    class(b"W_VINT  ", c"wpn_vintorez", CWeaponVintorez, ALifeItemWeaponMagazined),
    class(b"W_WALTHR", c"wpn_walther", CWeaponWalther, ALifeItemWeaponMagazined),
    class(b"W_USP45 ", c"wpn_usp45", CWeaponUSP45, ALifeItemWeaponMagazined),
    class(b"W_GROZA ", c"wpn_groza", CWeaponGroza, ALifeItemWeaponMagazinedWGL),
    class(b"W_KNIFE ", c"wpn_knife", CWeaponKnife, ALifeItemWeapon),
    class(b"W_BM16  ", c"wpn_bm16", CWeaponBM16, ALifeItemWeaponShotGun),
    class(b"W_RG6   ", c"wpn_rg6", CWeaponRG6, ALifeItemWeaponShotGun),
    class(b"AMMO    ", c"wpn_ammo", CWeaponAmmo, ALifeItemAmmo),
    class(b"A_VOG25 ", c"wpn_ammo_vog25", CWeaponAmmo, ALifeItemAmmo),
    class(b"A_OG7B  ", c"wpn_ammo_og7b", CWeaponAmmo, ALifeItemAmmo),
    class(b"A_M209  ", c"wpn_ammo_m209", CWeaponAmmo, ALifeItemAmmo),
    class(b"W_SCOPE ", c"wpn_scope", CScope, ALifeItem),
    class(b"W_SILENC", c"wpn_silencer", CSilencer, ALifeItem),
    class(b"W_GLAUNC", c"wpn_grenade_launcher", CGrenadeLauncher, ALifeItem),
    class(b"II_BOLT ", c"obj_bolt", CBolt, ALifeItemBolt),
    class(b"II_MEDKI", c"obj_medkit", CMedkit, ALifeItem),
    class(b"II_BANDG", c"obj_bandage", CMedkit, ALifeItem),
    class(b"II_ANTIR", c"obj_antirad", CAntirad, ALifeItem),
    class(b"II_FOOD ", c"obj_food", CFoodItem, ALifeItem),
    class(b"II_BOTTL", c"obj_bottle", CBottleItem, ALifeItem),
    class(b"II_EXPLO", c"obj_explosive", CExplosiveItem, ALifeItemExplosive),
    class(b"II_DOC  ", c"obj_document", CInfoDocument, ALifeItemDocument),
    class(b"II_ATTCH", c"obj_attachable", CInventoryItemObject, ALifeItem),
    class(b"EQU_SCIE", c"equ_scientific", CScientificOutfit, ALifeItemCustomOutfit),
    class(b"EQU_STLK", c"equ_stalker", CStalkerOutfit, ALifeItemCustomOutfit),
    class(b"EQU_MLTR", c"equ_military", CMilitaryOutfit, ALifeItemCustomOutfit),
    class(b"EQU_EXO ", c"equ_exo", CExoOutfit, ALifeItemCustomOutfit),
    class(b"EQ_HLMET", c"helmet", CHelmet, ALifeItem),
    class(b"EQ_BAKPK", c"equ_backpack", CBackpack, ALifeItem),
    class(b"G_F1    ", c"wpn_grenade_f1", CF1, ALifeItemGrenade),
    class(b"G_RGD5  ", c"wpn_grenade_rgd5", CRGD5, ALifeItemGrenade),
    class(b"G_RPG7  ", c"wpn_grenade_rpg7", CExplosiveRocket, Temporary),
    class(b"G_FAKE  ", c"wpn_grenade_fake", CExplosiveRocket, Temporary),
    class(b"MP_PLBAG", c"mp_players_bag", CInventoryItemObject, ALifeItem),
    class(b"Z_ZONE  ", c"zone", CCustomZone, ALifeCustomZone),
    class(b"Z_MBALD ", c"zone_mosquito_bald", CMosquitoBald, ALifeAnomalousZone),
    class(b"Z_MINCER", c"zone_mincer", CMincer, ALifeAnomalousZone),
    class(b"Z_ACIDF ", c"zone_acid_fog", CMosquitoBald, ALifeAnomalousZone),
    class(b"Z_GALANT", c"zone_galantine", CMincer, ALifeAnomalousZone),
    class(b"Z_RADIO ", c"zone_radioactive", CRadioactiveZone, ALifeAnomalousZone),
    class(b"Z_BFUZZ ", c"zone_bfuzz", CHairsZone, ALifeZoneVisual),
    class(b"Z_RUSTYH", c"zone_rusty_hair", CHairsZone, ALifeZoneVisual),
    class(b"Z_DEAD  ", c"zone_dead", CMosquitoBald, ALifeAnomalousZone),
    class(b"LVLCHNGR", c"level_changer", CLevelChanger, ALifeLevelChanger),
    class(b"SCRIPTZN", c"script_zone", CScriptZone, ALifeSpaceRestrictor),
    class(b"SMRTZONE", c"smart_zone", CSmartZone, ALifeSmartZone),
    class(b"Z_TEAMBS", c"team_base_zone", CSpaceRestrictor, ALifeTeamBaseZone),
    class(b"Z_TORRID", c"torrid_zone", CTorridZone, ALifeTorridZone),
    class(b"SPACE_RS", c"space_restrictor", CSpaceRestrictor, ALifeSpaceRestrictor),
    class(b"Z_AMEBA ", c"ameba_zone", CAmebaZone, ALifeZoneVisual),
    class(b"Z_NOGRAV", c"nogravity_zone", CNoGravityZone, ALifeAnomalousZone),
    class(b"Z_CFIRE ", c"zone_campfire", CZoneCampfire, ALifeAnomalousZone),
    class(b"D_SIMDET", c"device_detector_simple", CSimpleDetector, ALifeItemDetector),
    class(b"D_ADVANC", c"device_detector_advanced", CAdvancedDetector, ALifeItemDetector),
    class(b"D_ELITE ", c"device_detector_elite", CEliteDetector, ALifeItemDetector),
    class(b"D_SCIENT", c"device_detector_scientific", CScientificDetector, ALifeItemDetector),
    class(b"D_TORCH ", c"device_torch", CTorch, ALifeItemTorch),
    class(b"D_PDA   ", c"device_pda", CPda, ALifeItemPDA),
    class(b"D_FLARE ", c"device_flare", CFlare, ALifeItem),
    class(b"D_FLALIT", c"device_flashlight", CFlashlight, ALifeItem),
    class(b"D_DSMETR", c"device_dosimeter", CDosimeter, ALifeItem),
    class(b"D_CUSTOM", c"device_custom", CCustomDevice, ALifeItem),
    class(b"O_SEARCH", c"projector", CProjector, ALifeObjectProjector),
    class(b"W_STMGUN", c"wpn_stat_mgun", CWeaponStatMgun, ALifeStationaryMgun),
    class(b"O_HLAMP ", c"hanging_lamp", CHangingLamp, ALifeObjectHangingLamp),
    class(b"O_PHYSIC", c"obj_physic", CPhysicObject, ALifeObjectPhysic),
    class(b"SCRPTOBJ", c"script_object", CScriptObject, ALifeDynamicObjectVisual),
    class(b"O_BRKBL ", c"obj_breakable", CBreakableObject, ALifeObjectBreakable),
    class(b"O_CLMBL ", c"obj_climable", CClimableObject, ALifeObjectClimable),
    class(b"P_SKELET", c"obj_phskeleton", CPhysicsSkeletonObject, ALifePHSkeletonObject),
    class(b"P_DSTRBL", c"obj_phys_destroyable", CDestroyablePhysicsObject, ALifeObjectPhysic),
    class(b"O_HLDR_E", c"obj_holder_ent", CHolderEntityObject, ALifeDynamicObjectVisual),
    class(b"O_INVBOX", c"inventory_box", CInventoryBox, ALifeInventoryBox),
    class(b"SMRTCOVR", c"smart_cover", CSmartCoverObject, SmartCover),
    class(b"_W_SSRS ", c"wpn_ssrs", CWeaponSSRS, ALifeItemWeaponMagazined),
];

/// The name of a script's class for good: Lua keeps pointers to it, maybe for longer than there is a list.
fn kept(name: &CStr) -> &'static CStr {
    static NAMES: Mutex<BTreeSet<&'static CStr>> = Mutex::new(BTreeSet::new());
    let mut names = NAMES.lock().unwrap();
    names.get(name).copied().unwrap_or_else(|| {
        let name: &'static CStr = Box::leak(name.into());
        names.insert(name);
        name
    })
}

pub struct ClassList {
    classes: Vec<Class>,
    in_order: bool,
}

impl ClassList {
    pub fn new() -> Self {
        Self { classes: ENGINE.to_vec(), in_order: false }
    }

    pub fn add(&mut self, id: ClassId, name: &CStr, maker: i32) {
        self.classes.push(Class { id, name: kept(name).as_ptr(), client: NONE, server: NONE, maker });
        self.in_order = false;
    }

    /// The engine has each id once. If scripts say one twice, the last one counts.
    fn sort(&mut self) {
        self.classes.reverse();
        self.classes.sort_by_key(|class| class.id);
        self.in_order = true;
    }

    /// Where the first class is whose id is not smaller. The game does not notice if it is another one.
    fn place(&self, id: ClassId) -> usize {
        self.classes.partition_point(|class| class.id < id)
    }

    fn sorted(&mut self) -> &Self {
        if !self.in_order {
            self.sort();
        }
        self
    }
    /// The number of a class
    pub fn place_of(&mut self, id: ClassId) -> usize {
        self.sorted().place(id)
    }
    pub fn at(&mut self, id: ClassId) -> Option<Class> {
        let all = self.sorted();
        all.classes.get(all.place(id)).copied()
    }
    /// What scripts call the classes, each at the place of its number
    pub fn names(&mut self) -> impl Iterator<Item = &'static CStr> + '_ {
        // SAFETY: the names stay for good.
        self.sorted().classes.iter().map(|class| unsafe { CStr::from_ptr(class.name) })
    }
}

/// What there is before scripts add their own
#[cfg(test)]
pub fn of_the_engine() -> ClassList {
    ClassList::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_found() {
        let mut list = ClassList::new();
        assert_eq!(list.classes.len(), 151);
        let id = |name: &[u8; 8]| u64::from_be_bytes(*name);
        list.add(id(b"zzzz    "), c"last", 7);
        list.sort();
        let last = list.classes.last().unwrap();
        assert_eq!((last.id, last.maker), (id(b"zzzz    "), 7));
        let actor = &list.classes[list.place(id(b"O_ACTOR "))];
        assert_eq!((actor.client, actor.server), (CActor as u8, ALifeCreatureActor as u8));
        assert_eq!((list.place(0), list.place(u64::MAX)), (0, list.classes.len()));
        assert!(list.classes.windows(2).all(|two| two[0].id < two[1].id));
    }

    #[test]
    fn the_last_of_the_same_ids_counts() {
        let mut list = ClassList::new();
        let id = u64::from_be_bytes(*b"O_ACTOR ");
        list.add(id, c"other_actor", 0);
        list.sort();
        assert_eq!(list.classes[list.place(id)].maker, 0);
    }
}

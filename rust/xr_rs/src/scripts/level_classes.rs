//! The classes of what is in a level, of the parts such things consist of, and of what works for them: `CGameObject` and all derived from it,
//! cars, weapons, the engine's lists. Here is what scripts call them and their functions, what they are derived from, and the numbers they
//! have. The functions of most are in the files of what they are about; the few of others are here.
//!
//! An object is the same address as any of its classes. Scripts may derive classes of their own from it, but the engine asks only its own
//! functions, never those that such a class has in their place.

use super::bind::call;
use super::bind::class::{register, BaseOf, Constructor, Description, Named};
use super::bind::offer::{known, offer, overload, Any, LuaFunction, New, Nothing, Pointer, Text};
use super::bind::registry::{named, TypeInfo};
use super::bind::weak::Weak;
use super::bind::whole::Whole;
use super::class_makers::Pure;
use super::condition::offer_class_of_player;
use super::game_class::{game_class, GameClass};
use super::listeners::xr_rs_object_is_used as is_used;
use super::lua::{lua, State, GLOBALS};
use super::owners::{offer_inventory_box, offer_inventory_owner};
use super::stalkers::Cover;
use super::worn;
use crate::cars::scripts::offer_cars;
use crate::graphics::hands as models;
use crate::helicopter::scripts::offer_helicopters;
use crate::items::gun::scripts::{offer_knives, offer_launchers, offer_magazines, offer_weapons};
use crate::items::missile::offer_missiles;
use crate::items::stand::scripts::offer_stands;
use crate::lamps::{hanging::offer_lamps, projector::offer_projectors};
use crate::mutants::beast::{face::xr_rs_beast_is_shown, Beast};
use crate::object::{kinds, made, Object};
use crate::solids::loose::offer_loose_things;
use crate::vehicles::seats::offer_rides;
use crate::zones::offer_campfires;
use core::ffi::{c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::AtomicPtr;
use std::sync::OnceLock;

type Numbers = &'static [(&'static CStr, c_int)];

/// Offers the functions of a class, before others are derived from it
type Offers = unsafe fn(l: *mut State);

struct Seen {
    name: &'static CStr,
    /// What the engine calls it
    class: &'static str,
    of: &'static [&'static str],
    /// Whether scripts can make one
    made: bool,
    offers: Option<Offers>,
    numbers: Numbers,
}

/// One that the engine calls the same
const fn seen(name: &'static CStr, of: &'static [&'static str], made: bool, offers: Option<Offers>) -> Seen {
    let Ok(class) = name.to_str() else { panic!() };
    Seen { name, class, of, made, offers, numbers: &[] }
}

const fn called(mut seen: Seen, class: &'static str) -> Seen {
    seen.class = class;
    seen
}

const fn with(mut seen: Seen, numbers: Numbers) -> Seen {
    seen.numbers = numbers;
    seen
}

const THING: &[&str] = &["CGameObject"];

/// Only made, and known as a `CGameObject`
#[rustfmt::skip]
const PLAIN: &[&CStr] = &[
    c"CAI_Boar", c"CAI_Crow", c"CAI_Dog", c"CAI_Flesh", c"CAI_PseudoDog", c"CAI_Stalker", c"CAI_Trader", c"CBurer", c"CCat", c"CChimera", c"CController",
    c"CFracture", c"CPoltergeist", c"CPseudoGigant", c"CPsyDog", c"CPsyDogPhantom", c"CSnork", c"CTushkano", c"CZombie",
    c"CAmebaZone", c"CCustomZone", c"CHairsZone", c"CLevelChanger", c"CMincer", c"CMosquitoBald", c"CNoGravityZone", c"CRadioactiveZone",
    c"CSpaceRestrictor", c"CTorridZone",
    c"CAdvancedDetector", c"CAntirad", c"CDestroyablePhysicsObject", c"CEliteDetector", c"CExplosiveItem", c"CF1", c"CFlashlight",
    c"CFoodItem", c"CGrenadeLauncher", c"CInventoryItemObject", c"CMedkit", c"CPda", c"CRGD5", c"CScientificDetector",
    c"CScope", c"CSilencer", c"CSimpleDetector", c"CStalkerOutfit", c"CTorch",
    c"CWeaponAK74", c"CWeaponAutomaticShotgun", c"CWeaponBM16", c"CWeaponBinoculars", c"CWeaponFN2000", c"CWeaponFORT", c"CWeaponGroza",
    c"CWeaponHPSA", c"CWeaponLR300", c"CWeaponPM", c"CWeaponRG6", c"CWeaponRPG7", c"CWeaponSSRS", c"CWeaponSVD", c"CWeaponSVU", c"CWeaponShotgun",
    c"CWeaponUSP45", c"CWeaponVal", c"CWeaponVintorez", c"CWeaponWalther",
];

#[rustfmt::skip]
const ARTEFACTS: &[&CStr] = &[
    c"CMercuryBall", c"CBlackDrops", c"CBlackGraviArtefact", c"CBastArtefact", c"CDummyArtefact", c"CZudaArtefact", c"CThornArtefact", c"CFadedBall",
    c"CElectricBall", c"CRustyHairArtefact", c"CGalantineArtefact", c"CGraviArtefact",
];

/// A class comes after its bases.
#[rustfmt::skip]
const SEEN: &[Seen] = &[
    seen(c"DLL_Pure", &[], true, Some(offer_pure)),
    seen(c"ISheduled", &[], false, None),
    seen(c"IRenderable", &[], false, None),
    seen(c"ICollidable", &[], false, None),
    seen(c"CGameObject", &["DLL_Pure", "ISheduled", "ICollidable", "IRenderable"], true,
        Some(offer_object)),
    called(seen(c"IRender_Visual", &[], false, Some(offer_model)), "IRenderVisual"),
    seen(c"IKinematicsAnimated", &[], false, Some(offer_moves)),
    seen(c"CBlend", &[], false, None),
    // class_registrator.script asks for these two names
    called(seen(c"ce_script_zone", &["DLL_Pure"], true, None), "CScriptZone"),
    called(seen(c"ce_smart_zone", &["DLL_Pure"], true, None), "CSmartZone"),
    called(seen(c"smart_cover_object", THING, true, None), "CSmartCoverObject"),
    seen(c"CCustomOutfit", THING, true, Some(worn::offer_outfit)),
    seen(c"CHelmet", THING, true, Some(worn::offer_helmet)),
    seen(c"CWeaponAmmo", THING, true, Some(worn::offer_cartridges)),
    seen(c"CInventoryBox", THING, true, Some(offer_inventory_box)),
    seen(c"CInventoryItem", &[], false, None),
    seen(c"CEatableItem", &[], false, Some(worn::offer_food)),
    seen(c"CPhysicObject", THING, true, Some(offer_loose_things)),
    called(seen(c"hanging_lamp", THING, true, Some(offer_lamps)), "CHangingLamp"),
    seen(c"CZoneCampfire", THING, true, Some(offer_campfires)),
    seen(c"CAI_Bloodsucker", THING, true, Some(offer_bloodsucker)),
    seen(c"CActor", THING, true, Some(offer_class_of_player)),
    seen(c"CBottleItem", THING, true, Some(worn::offer_bottles)),
    with(seen(c"CMissile", THING, false, Some(offer_missiles)),
        &[(c"eThrowStart", 5), (c"eReady", 6), (c"eThrow", 7), (c"eThrowEnd", 8)]),
    seen(c"CWeaponKnife", THING, true, Some(offer_knives)),
    seen(c"CArtefact", THING, true, Some(worn::offer_artefact)),
    with(seen(c"CWeapon", THING, false, Some(offer_weapons)),
        &[(c"eFire", 5), (c"eFire2", 6), (c"eReload", 7), (c"eMisfire", 8), (c"eSwitch", 9), (c"eSwitchMode", 10),
          (c"eSubstateReloadBegin", 0), (c"eSubstateReloadInProcess", 1), (c"eSubstateReloadEnd", 2)]),
    seen(c"CWeaponMagazined", &["CWeapon"], true, Some(offer_magazines)),
    seen(c"CWeaponMagazinedWGrenade", &["CWeaponMagazined"], true, Some(offer_launchers)),
    called(seen(c"explosive", &[], false, None), "CExplosive"),
    called(seen(c"holder", &[], false, Some(offer_rides)), "CHolderCustom"),
    with(seen(c"CCar", &["CGameObject", "holder", "explosive"], true, Some(offer_cars)),
        &[(c"eWpnDesiredDir", 1), (c"eWpnDesiredPos", 2), (c"eWpnActivate", 3), (c"eWpnFire", 4), (c"eWpnAutoFire", 5), (c"eWpnToDefaultDir", 6)]),
    with(seen(c"CWeaponStatMgun", &["CGameObject", "holder"], true, Some(offer_stands)),
        &[(c"eWpnActivate", 0), (c"eWpnFire", 1), (c"eWpnDesiredPos", 2), (c"eWpnDesiredDir", 3), (c"eWpnDesiredAng", 4), (c"eWpnReload", 5),
          (c"eStateIdle", 0), (c"eStateFire", 1), (c"eStateReload", 2), (c"eAnimBody", 0), (c"eAnimLegs", 1)]),
    with(seen(c"CHelicopter", THING, true, Some(offer_helicopters)),
        &[(c"eAlive", 0), (c"eDead", 1), (c"eMovNone", 0), (c"eMovToPoint", 1), (c"eMovPatrolPath", 2), (c"eMovRoundPath", 3), (c"eMovLanding", 4),
          (c"eMovTakeOff", 5), (c"eEnemyNone", 0), (c"eEnemyPoint", 1), (c"eEnemyEntity", 2), (c"eBodyByPath", 0), (c"eBodyToPoint", 1)]),
    with(seen(c"CProjector", THING, true, Some(offer_projectors)),
        &[(c"eActive", 0), (c"eSwitch", 1), (c"eDesiredPos", 2), (c"eDesiredDir", 3), (c"eDesiredAng", 4)]),
    seen(c"CInventoryOwner", &[], false, Some(offer_inventory_owner)),
    called(seen(c"cover_point", &[], false, Some(offer_cover)), "CCoverPoint"),
];

/// Classes that are only a name for numbers
#[rustfmt::skip]
const NUMBERS: &[(&CStr, Numbers)] = &[
    (c"game_difficulty", &[(c"novice", 0), (c"stalker", 1), (c"veteran", 2), (c"master", 3)]),
    (c"task", &[(c"fail", 0), (c"in_progress", 1), (c"completed", 2), (c"task_dummy", 65535), (c"storyline", 0), (c"additional", 1)]),
    (c"hud_state", &[(c"idle", 0), (c"showing", 1), (c"hiding", 2), (c"hidden", 3), (c"bore", 4)]),
    (c"weapon_state", &[(c"fire", 5), (c"fire2", 6), (c"reload", 7), (c"misfire", 8), (c"switch", 9), (c"switch_mode", 10), (c"aim_start", 11), (c"aim_end", 12)]),
    (c"inventory", &[
        (c"no_active", 0), (c"knife", 1), (c"slot_2", 2), (c"slot_3", 3), (c"grenade", 4), (c"binocular", 5), (c"bolt", 6), (c"outfit", 7), (c"pda", 8),
        (c"detector", 9), (c"torch", 10), (c"artefact", 11), (c"helmet", 12), (c"backpack", 13), (c"custom_1", 14), (c"custom_2", 15), (c"custom_3", 16),
        (c"custom_4", 17), (c"custom_5", 18), (c"last", 18)]),
    (c"callback", &[
        (c"trade_start", 0), (c"trade_stop", 1), (c"trade_sell_buy_item", 2), (c"trade_perform_operation", 3), (c"zone_enter", 4), (c"zone_exit", 5),
        (c"level_border_exit", 6), (c"level_border_enter", 7), (c"death", 8), (c"patrol_path_in_point", 9), (c"inventory_pda", 10),
        (c"inventory_info", 11), (c"article_info", 12), (c"task_state", 13), (c"map_location_added", 14), (c"use_object", 15), (c"hit", 16), (c"sound", 17),
        (c"action_movement", 18), (c"action_watch", 19), (c"action_removed", 20), (c"action_animation", 21), (c"action_sound", 22),
        (c"action_particle", 23), (c"action_object", 24), (c"actor_sleep", 25), (c"helicopter_on_point", 26), (c"helicopter_on_hit", 27),
        (c"on_item_take", 28), (c"on_item_drop", 29), (c"script_animation", 30), (c"trader_global_anim_request", 31), (c"trader_head_anim_request", 32),
        (c"trader_sound_end", 33), (c"take_item_from_box", 34), (c"weapon_no_ammo", 35), (c"hud_animation_end", 36), (c"key_press", 37),
        (c"key_release", 38), (c"key_hold", 39), (c"mouse_move", 40), (c"mouse_wheel", 41), (c"item_to_belt", 42), (c"item_to_slot", 43),
        (c"item_to_ruck", 44), (c"weapon_zoom_in", 45), (c"weapon_zoom_out", 46), (c"weapon_jammed", 47), (c"weapon_fired", 48),
        (c"weapon_magazine_empty", 49), (c"actor_before_death", 50), (c"on_attach_vehicle", 51), (c"on_detach_vehicle", 52), (c"on_use_vehicle", 53),
        (c"on_foot_step", 54), (c"weapon_lowered", 55), (c"weapon_raised", 56), (c"net_spawn_after", 57)]),
    (c"monster_state", &[
        (c"eStateAttack_Run", ATTACK | 1), (c"eStateAttack_Melee", ATTACK | 2), (c"eStateAttack_RunAttack", ATTACK | 3), (c"eStateAttack_RunAway", ATTACK | 4),
        (c"eStateAttack_FindEnemy", ATTACK | 5), (c"eStateAttack_Steal", ATTACK | 6), (c"eStateAttack_AttackHidden", ATTACK | 7),
        (c"eStateAttack_ControlFire", ATTACK | 13), (c"eStateAttackCamp", ATTACK | 16), (c"eStateAttack_Psy", ATTACK | 20),
        (c"eStateAttack_MoveToHomePoint", ATTACK | 21), (c"eStateAttack_Attack_On_Run", ATTACK | 25),
        (c"eStatePanic", 1 << 19), (c"eStateHitted", 1 << 20), (c"eStateThreaten", 1 << 24), (c"eStateCustom", 1 << 30),
        (c"eStateBurerAttack_Tele", BURER | 6), (c"eStateBurerAttack_Gravi", BURER | 7), (c"eStateBurerAttack_RunAround", BURER | 8),
        (c"eStateBurerAttack_FaceEnemy", BURER | 9), (c"eStateBurerAttack_Melee", BURER | 10), (c"eStateBurerAttack_Shield", BURER | 11),
        (c"eStateBurerAttack_AntiAim", BURER | 12)]),
    // 2: at once, without getting ready where it can be seen. 256: it steers in the air.
    (c"monster_jump_flags", &[(c"ePrepareSkip", 2), (c"eUseAutoAim", 256)]),
    (c"chimera_attack_phase", &[(c"state_undefined", 0), (c"state_rotate", 1), (c"state_prepare_jump", 2)]),
    (c"bloodsucker_visibility", &[(c"unset", -1), (c"no_visibility", 0), (c"partial_visibility", 1), (c"full_visibility", 2)]),
    (c"poltergeist_subtype", &[(c"none", 0), (c"flame", 1), (c"tele", 2)]),
    // Of the games of several players, which are gone: scripts may still name them.
    (c"demo_info", &[]), (c"demo_player_info", &[]), (c"account_manager", &[]), (c"login_manager", &[]), (c"profile", &[]), (c"award_data", &[]),
    (c"award_pair_t", &[]), (c"best_scores_pair_t", &[]),
    (c"profile_store", &[
        (c"at_award_massacre", 0), (c"at_awards_count", 30), (c"bst_kills_in_row", 0), (c"bst_kinife_kills_in_row", 1), (c"bst_backstabs_in_row", 2),
        (c"bst_head_shots_in_row", 3), (c"bst_eye_kills_in_row", 4), (c"bst_bleed_kills_in_row", 2), (c"bst_explosive_kills_in_row", 3),
        (c"bst_score_types_count", 7)]),
];
const ATTACK: c_int = 1 << 18;
const BURER: c_int = 1 << 30 | ATTACK;

/// The same: a script can make one and give it a function, which nobody calls
const CALLBACKS: [&CStr; 7] = [
    c"connect_error_cb",
    c"suggest_nicks_cb",
    c"account_operation_cb",
    c"account_profiles_cb",
    c"found_email_cb",
    c"login_operation_cb",
    c"store_operation_cb",
];
#[derive(Clone, Copy)]
struct NeverCalled(#[allow(dead_code)] u8);
known!(NeverCalled);
struct Callback<const NUMBER: usize>(#[allow(dead_code)] u8);
known!(Callback<0> Callback<1> Callback<2> Callback<3> Callback<4> Callback<5> Callback<6>);

/// Every class in the order in which scripts get them
fn everything() -> &'static [Seen] {
    static ALL: OnceLock<Vec<Seen>> = OnceLock::new();
    ALL.get_or_init(in_order)
}

fn in_order() -> Vec<Seen> {
    let mut all = Vec::with_capacity(SEEN.len() + PLAIN.len() + ARTEFACTS.len());
    for it in SEEN {
        all.push(Seen { ..*it });
        if it.name == c"CGameObject" {
            all.extend(PLAIN.iter().map(|name| seen(name, THING, true, None)));
        }
        if it.name == c"CArtefact" {
            all.extend(ARTEFACTS.iter().map(|name| seen(name, &["CArtefact"], true, None)));
        }
    }
    all
}

/// What makes an object of such a class, one for each class, because it is told nothing but where its object in the script is
unsafe extern "C-unwind" fn make<const NUMBER: usize>(_: *mut State, _: *const *mut Weak) -> *mut c_void {
    let Some((kind, gun)) = everything().get(NUMBER).and_then(|seen| kinds::of_name(seen.name)) else { return null_mut() };
    // No class of the config: a script makes it by its name.
    made::make(0, kind, gun).address()
}
unsafe extern "C-unwind" fn end(it: *mut c_void) {
    if let Some(it) = Object::new(it) {
        made::end(it);
    }
}

type Make = unsafe extern "C-unwind" fn(*mut State, *const *mut Weak) -> *mut c_void;
macro_rules! makers {
    ($($ten:literal)*) => { [$(makers!(@$ten; 0 1 2 3 4 5 6 7 8 9)),*] };
    (@$ten:literal; $($one:literal)*) => { [$(make::<{ $ten * 10 + $one }> as Make),*] };
}
const MAKERS: [[Make; 10]; 13] = makers!(0 1 2 3 4 5 6 7 8 9 10 11 12);

unsafe extern "C-unwind" fn nothing_to_fit(_: *mut State, _: *const c_void) -> c_int {
    0
}

unsafe fn offer_class(l: *mut State, number: usize, seen: &Seen) {
    let constants: Vec<_> = seen.numbers.iter().map(|&(name, value)| Named { name: name.as_ptr(), value }).collect();
    let constructor = seen.made.then(|| Constructor {
        arity: 0,
        wants_self: 0,
        fits: call::Callable { run: Some(nothing_to_fit), data: [0; 4] },
        make: MAKERS[number / 10][number % 10],
        make_at: None,
        size: 0,
    });
    let bases: Vec<_> = seen.of.iter().map(|of| BaseOf { type_info: type_of(of), offset: 0 }).collect();
    register_named(
        l,
        &Description {
            name: seen.name.as_ptr(),
            type_info: type_of(seen.class),
            destructor: seen.made.then_some(end),
            adopt: None,
            bases: bases.as_ptr(),
            base_count: bases.len(),
            constructors: constructor.as_ref().map_or(null(), |one| one),
            constructor_count: constructor.iter().len(),
            methods: null(),
            method_count: 0,
            getters: null(),
            getter_count: 0,
            setters: null(),
            setter_count: 0,
            constants: constants.as_ptr(),
            constant_count: constants.len(),
        },
    );
    if let Some(offers) = seen.offers {
        offers(l);
    }
}

/// What stands for a class of the engine
fn type_of(class: &str) -> TypeInfo {
    named(&AtomicPtr::new(null_mut()), &format!("{class}@"))
}

unsafe fn register_named(l: *mut State, description: &Description) {
    let lua = lua();
    (lua.pushvalue)(l, GLOBALS);
    (lua.pushstring)(l, description.name);
    register(l, description);
    (lua.settable)(l, -3);
    lua.pop(l, 1);
}

/// Classes that need nothing of the engine
unsafe fn offer_the_rest(l: *mut State) {
    for &(name, numbers) in NUMBERS {
        Whole::<NeverCalled>::new(name).constants(numbers).register(l, None);
    }
    macro_rules! callbacks {
        ($($number:literal)*) => {$(
            Whole::<Callback<$number>>::new(CALLBACKS[$number])
                .made_by(|| Callback::<$number>(0))
                .made_by(|_: Any, _: LuaFunction| Callback::<$number>(0))
                .functions(vec![
                    (c"bind", vec![overload(|_: *mut Callback<$number>, _: Any, _: LuaFunction| Nothing)]),
                    (c"clear", vec![overload(|_: *mut Callback<$number>| Nothing)]),
                ])
                .register(l, None);
        )*};
    }
    callbacks!(0 1 2 3 4 5 6);
}

/// `clsid`, the numbers of all classes of objects, and the same as a table, `clsid_table`, because one cannot go through a class
///
/// # Safety
/// Scripts have given all their classes.
pub unsafe fn offer_numbers(l: *mut State, names: &[&'static CStr]) {
    let names: Vec<(&'static CStr, c_int)> = names.iter().copied().zip(0..).collect();
    Whole::<NeverCalled>::new(c"clsid").constants(&names).register(l, None);
    #[cfg(test)]
    if l.is_null() {
        return;
    }
    let lua = lua();
    (lua.pushvalue)(l, GLOBALS);
    (lua.pushstring)(l, c"clsid_table".as_ptr());
    (lua.createtable)(l, 0, 0);
    for (name, number) in names {
        (lua.pushstring)(l, name.as_ptr());
        (lua.pushnumber)(l, f64::from(number));
        (lua.rawset)(l, -3);
    }
    (lua.settable)(l, -3);
    lua.pop(l, 1);
}

// ---- the functions of those that have no file of their own ----

/// `IKinematicsAnimated`, and `IRenderVisual`
struct Model([u8; 0]);
known!(Model = "IRenderVisual@");
struct Moving([u8; 0]);
known!(Moving = "IKinematicsAnimated@");
known!(Thing = "CGameObject@");
struct Thing([u8; 0]);
game_class! {
    /// `CAI_Bloodsucker`
    Bloodsucker = "CAI_Bloodsucker@";
}

const GONE: &str = "there is no such object";
type Try<T> = Result<T, &'static str>;

fn of(it: *mut Thing) -> Try<Object> {
    Object::new(it.cast()).ok_or(GONE)
}

unsafe fn offer_pure(l: *mut State) {
    offer::<Pure>(l, vec![(c"_construct", vec![overload(|it: *mut Pure| Pointer(it))])]);
}

/// What only the engine did with a new object, scripts can still call for a class of theirs: it does nothing.
unsafe fn offer_object(l: *mut State) {
    offer::<Thing>(
        l,
        vec![
            (c"_construct", vec![overload(|it: *mut Thing| Pointer(it.cast::<Pure>()))]),
            (c"Visual", vec![overload(|it: *mut Thing| of(it).map(|it| Pointer(it.visual().cast::<Model>())))]),
            (c"net_Export", vec![overload(|_: *mut Thing, _: Any| Nothing)]),
            (c"net_Import", vec![overload(|_: *mut Thing, _: Any| Nothing)]),
            (c"net_Spawn", vec![overload(|_: *mut Thing, _: Any| true)]),
            (c"use", vec![overload(|it: *mut Thing, who: Pointer<Thing>| of(it).map(|it| Object::new(who.0.cast()).is_some_and(|who| unsafe { is_used(it, who) })))]),
            (c"getVisible", vec![overload(|it: *mut Thing| of(it).map(Object::is_visible))]),
            (c"getEnabled", vec![overload(|it: *mut Thing| of(it).map(Object::is_enabled))]),
        ],
    );
}

unsafe fn moves_of(look: models::Look) -> models::Moves {
    let bones = models::bones(look);
    if bones.is_null() { null_mut() } else { models::moves(bones) }
}

unsafe fn offer_model(l: *mut State) {
    offer::<Model>(l, vec![(c"dcast_PKinematicsAnimated", vec![overload(|it: *mut Model| unsafe { Pointer(moves_of(it.cast()).cast::<Moving>()) })])]);
}

unsafe fn offer_moves(l: *mut State) {
    offer::<Moving>(l, vec![(c"PlayCycle", vec![overload(|it: *mut Moving, motion: Text| unsafe {
        models::play_needed(it.cast(), motion.0);
        Nothing
    })])]);
}

unsafe fn offer_bloodsucker(l: *mut State) {
    offer::<Bloodsucker>(l, vec![(c"force_visibility_state", vec![overload(|it: *mut Bloodsucker, state: i32| unsafe {
        let beast = Bloodsucker::whole::<Beast>(it).ok_or(GONE)?;
        xr_rs_beast_is_shown(&*beast, state);
        Try::Ok(Nothing)
    })])]);
}

unsafe fn offer_cover(l: *mut State) {
    use crate::stalkers::smart_covers::{CoverPoint as Point, SMART};
    unsafe fn at<'a>(it: *mut Cover) -> &'a Point {
        &*it.cast::<Point>()
    }
    offer::<Cover>(
        l,
        vec![
            (c"position", vec![overload(|it: *mut Cover| unsafe { New(at(it).position) })]),
            (c"level_vertex_id", vec![overload(|it: *mut Cover| unsafe { f64::from(at(it).cell & !SMART) })]),
            (c"is_smart_cover", vec![overload(|it: *mut Cover| unsafe { at(it).cell & SMART != 0 })]),
        ],
    );
}

/// # Safety
/// Scripts know none of these classes yet.
pub unsafe fn offer_level_classes(l: *mut State) {
    #[cfg(test)]
    if l.is_null() {
        for it in everything() {
            let name = it.name.to_str().unwrap();
            super::roll::class_named(name, it.of, it.made.then_some(0).into_iter(), it.numbers.iter().copied());
            if let Some(offers) = it.offers {
                offers(l);
            }
        }
        return offer_the_rest(l);
    }
    everything().iter().enumerate().for_each(|(number, seen)| offer_class(l, number, seen));
    offer_the_rest(l);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_comes_after_its_bases_and_once() {
        let all = everything();
        assert!(all.len() <= MAKERS.len() * 10);
        for (i, it) in all.iter().enumerate() {
            let known: Vec<_> = all[..i].iter().map(|it| it.name.to_str().unwrap()).collect();
            assert!(!known.contains(&it.name.to_str().unwrap()), "{:?} is there twice", it.name);
            it.of.iter().for_each(|base| assert!(known.contains(base), "{base} comes after {:?}", it.name));
        }
    }

    #[test]
    fn scripts_can_make_what_the_list_says() {
        for it in everything() {
            assert_eq!(kinds::of_name(it.name).is_some(), it.made, "{:?}", it.name);
        }
    }
}

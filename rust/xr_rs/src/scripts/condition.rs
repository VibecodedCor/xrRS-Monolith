//! What scripts ask and change about the condition of somebody: health, power, radiation, wounds, and of the player also hunger, boosters
//! and what a load costs.
//!
//! All of the classes are Rust's as a whole; the numbers are those of [`crate::condition`] and [`crate::actor_condition`].

use super::owners::complain;
use super::bind::offer::{offer, fields, known, marked, overload, property, Choice, LuaFunction, Nothing, Pointer, Text};
use super::bind::whole::Whole;
use super::flags::Flags;
use super::game_class::{game_class, GameClass};
use super::lua::State;
use crate::actor_condition::{boost_for_a_while, self as rules, lose_all, who, Actor, Booster, Player};
use crate::condition::Condition;
use crate::hit::{self, kind, Subject, Wound};
use crate::player::Player as Everything;
use crate::whole::everybody;
use core::ffi::c_int;
use core::ptr::null_mut;

/// `CEntityCondition`: a [`Condition`]
#[repr(C)]
pub struct Entity {
    _unknown: [u8; 0],
}
/// `CActorCondition`: that of the player
#[repr(C)]
pub struct OfPlayer {
    _unknown: [u8; 0],
}
game_class! {
    /// `CActor`
    ThePlayer = "CActor@";
}
known!(Entity = "CEntityCondition@", OfPlayer = "CActorCondition@", Booster = "SBooster@", Wound = "CWound@");

/// What a tired player is asked, `CActorCondition::Tired...`
const WALKS_NOT: u32 = 0;
const SPRINTS_NOT: u32 = 1;
const LIMPS: u32 = 2;

/// What a player has instead of what everybody has, see [`marked`]
const LIMPS_HOW: usize = 1;

/// Where C++ ended the game
const NOBODY: &str = "there is no condition";

/// `xr_rs_condition` of C++: this is always the server.
const ON_THE_SERVER: u32 = 1;

type Try<T> = Result<T, &'static str>;

unsafe fn of<'a>(entity: *mut Entity) -> Try<&'a mut Condition> {
    if entity.is_null() {
        return Err(NOBODY);
    }
    Ok(&mut *entity.cast())
}

unsafe fn all<'a>(player: *mut OfPlayer) -> Try<&'a mut Condition> {
    if player.is_null() {
        return Err(NOBODY);
    }
    Ok(&mut *player.cast())
}

unsafe fn own<'a>(player: *mut OfPlayer) -> Try<&'a mut Player> {
    all(player)?.player.as_deref_mut().ok_or(NOBODY)
}

unsafe fn numbers<'a>(player: *mut OfPlayer) -> Try<&'a mut Actor> {
    own(player).map(|own| &mut own.actor)
}

/// Whether they are on the server and asleep
unsafe fn flags() -> u32 {
    Everything::current().map_or(ON_THE_SERVER, |player| player.life_flags())
}

unsafe fn is_asleep() -> bool {
    flags() & rules::ASLEEP != 0
}

unsafe fn boost(player: *mut OfPlayer, kind: u32, value: f32) -> Try<Nothing> {
    rules::boost(&mut who(all(player)?, 0), kind, value);
    Ok(Nothing)
}

unsafe fn is_tired(player: *mut OfPlayer, what: u32) -> Try<bool> {
    Ok(rules::tired(&mut who(all(player)?, 0), what))
}

unsafe fn of_zone(player: *mut OfPlayer, zone: u32, function: &'static core::ffi::CStr, of: fn(&Actor) -> &[f32]) -> Try<f32> {
    let there = of(numbers(player)?);
    if let Some(&value) = there.get(zone as usize) {
        return Ok(value);
    }
    complain(format!("!{}: bad influence type {zone}", function.to_string_lossy()));
    Ok(0.0)
}

/// `EBoostParams`, with the function that a script calls for it
const BOOSTS: [&core::ffi::CStr; 17] = [
    c"eBoostHpRestore",
    c"eBoostPowerRestore",
    c"eBoostRadiationRestore",
    c"eBoostBleedingRestore",
    c"eBoostMaxWeight",
    c"eBoostRadiationProtection",
    c"eBoostTelepaticProtection",
    c"eBoostChemicalBurnProtection",
    c"eBoostBurnImmunity",
    c"eBoostShockImmunity",
    c"eBoostRadiationImmunity",
    c"eBoostTelepaticImmunity",
    c"eBoostChemicalBurnImmunity",
    c"eBoostExplImmunity",
    c"eBoostStrikeImmunity",
    c"eBoostFireWoundImmunity",
    c"eBoostWoundImmunity",
];

/// # Safety
/// `l` is a state where these classes are not registered yet, but `flags16` is.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_condition(l: *mut State) {
    macro_rules! functions {
        ($t:ty; $($name:literal => |$g:ident $(, $a:ident: $of:ty)*| $does:expr;)*) => {
            vec![$(($name, vec![overload(|$g: *mut $t $(, $a: $of)*| unsafe { $does })])),*]
        };
    }
    macro_rules! boosts {
        ($($name:literal => $kind:literal;)*) => {
            vec![$(($name, vec![overload(|c: *mut OfPlayer, value: f32| unsafe { boost(c, $kind, value) })])),*]
        };
    }
    macro_rules! properties {
        ($($name:literal => $field:ident;)*) => {
            vec![$(property::<OfPlayer, _, f32, _, _>(
                $name,
                |c| unsafe { numbers(c).map(|it| it.$field) },
                |c, to| unsafe {
                    if let Ok(it) = numbers(c) {
                        it.$field = to;
                    }
                },
            )),*]
        };
    }

    Whole::<Booster>::new(c"SBooster")
        .made_by(|| Booster { time: -1.0, value: 0.0, kind: 0 })
        .fields(fields!(Booster; c"fBoostTime" => time, c"fBoostValue" => value, c"m_type" => kind))
        .register(l, None);

    Whole::<Wound>::new(c"CWound")
        .functions(functions! { Wound;
            c"TypeSize" => |w, hit: Choice| (*w).sizes.get(hit.0 as u32 as usize).copied().unwrap_or(0.0);
            c"BloodSize" => |w| (*w).sizes[kind::WOUND as usize] + (*w).sizes[kind::FIRE_WOUND as usize];
            c"AddHit" => |w, power: f32, hit: Choice| {
                (*w).add(power, hit.0 as u32);
                Nothing
            };
            c"Incarnation" => |w, by: f32, min_size: f32| {
                (*w).heal(by, min_size);
                Nothing
            };
            c"TotalSize" => |w| (*w).total();
            c"SetBoneNum" => |w, bone: u16| {
                (*w).bone = bone;
                Nothing
            };
            c"GetBoneNum" => |w| f32::from((*w).bone);
            c"GetParticleBoneNum" => |w| f32::from((*w).particle_bone);
            c"SetParticleBoneNum" => |w, bone: u16| {
                (*w).particle_bone = bone;
                Nothing
            };
            c"SetDestroy" => |w, gone: bool| {
                (*w).healed = gone.into();
                Nothing
            };
            c"GetDestroy" => |w| (*w).healed != 0;
        })
        .register(l, None);

    let boosters: Vec<_> = BOOSTS.iter().enumerate().map(|(kind, &name)| (name, kind as c_int)).collect();
    Whole::<Entity>::new(c"CEntityCondition")
        .functions(functions! { Entity;
            c"AddWound" => |c, power: f32, hit: Choice, bone: u16| of(c).map(|c| {
                Pointer(hit::add_wound(&mut Subject::new(c, false, false), &mut *everybody().random_unlocked(), power, hit.0 as u32, bone))
            });
            c"ClearWounds" => |c| of(c).map(|c| {
                c.clear_wounds();
                Nothing
            });
            c"GetWhoHitLastTimeID" => |c| of(c).map(|c| f32::from(c.last_hitter_id));
            c"GetPower" => |c| of(c).map(|c| c.body.power);
            c"SetPower" => |c, to: f32| of(c).map(|c| {
                c.body.power = to;
                Nothing
            });
            c"GetRadiation" => |c| of(c).map(|c| c.body.radiation);
            c"GetPsyHealth" => |c| of(c).map(|c| c.body.psy_health);
            // Also of a player who is asked as somebody
            c"GetSatiety" => |c| of(c).map(|_| 1.0f32);
            c"GetEntityMorale" => |c| of(c).map(|c| c.body.morale);
            c"GetHealthLost" => |c| of(c).map(|c| c.body.health_lost);
            c"ChangeSatiety" => |c, by: f32| of(c).map(|c| {
                if let Some(own) = &mut c.player {
                    own.actor.satiety_change += by;
                }
                Nothing
            });
            c"ChangeHealth" => |c, by: f32| of(c).map(|c| {
                let counts = c.body.can_be_harmed != 0 || by > 0.0;
                c.body.delta_health += if counts { by } else { 0.0 };
                Nothing
            });
            c"ChangePower" => |c, by: f32| of(c).map(|c| {
                c.body.delta_power += by;
                Nothing
            });
            c"ChangeRadiation" => |c, by: f32| of(c).map(|c| {
                c.body.delta_radiation += by;
                Nothing
            });
            c"ChangePsyHealth" => |c, by: f32| of(c).map(|c| {
                c.body.delta_psy_health += by;
                Nothing
            });
            c"ChangeAlcohol" => |c, by: f32| of(c).map(|c| {
                if let Some(own) = &mut c.player {
                    own.actor.alcohol += by;
                }
                Nothing
            });
            c"SetMaxPower" => |c, to: f32| of(c).map(|c| {
                c.body.set_max_power(to);
                Nothing
            });
            c"GetMaxPower" => |c| of(c).map(|c| c.body.power_max);
            c"ChangeEntityMorale" => |c, by: f32| of(c).map(|c| {
                c.body.delta_morale += by;
                Nothing
            });
            c"ChangeBleeding" => |c, by: f32| of(c).map(|c| {
                c.heal(by);
                Nothing
            });
            c"BleedingSpeed" => |c| of(c).map(|c| c.bleeding());
        })
        .functions(vec![(
            c"IsLimping",
            vec![marked(
                LIMPS_HOW,
                overload(|c: *mut Entity| {
                    unsafe { of(c) }.map(|c| if c.player.is_some() { rules::tired(&mut who(c, 0), LIMPS) } else { c.limps() })
                }),
            )],
        )])
        .constants(&boosters)
        .register(l, None);

    let mut functions = functions! { OfPlayer;
        c"ClearAllBoosters" => |c| all(c).map(|it| {
            lose_all(it, flags());
            Nothing
        });
        c"ApplyBooster" => |c, booster: Booster, section: Text| all(c).map(|it| {
            if booster.value > 0.0 {
                if let Some(player) = Everything::current() {
                    player.hears_use(section.0);
                }
                boost_for_a_while(it, flags(), booster);
            }
            true
        });
        // A script may take or clear boosters and wounds while it is shown them, so each step looks again.
        c"BoosterForEach" => |c, ask: LuaFunction| {
            let mut at = 0;
            while let Some(booster) = own(c)?.booster(at) {
                if (LuaFunction { l: ask.l, at: ask.at }).ask::<bool>((f64::from(booster.kind), booster.time, booster.value)) {
                    break;
                }
                at += 1;
            }
            Try::Ok(Nothing)
        };
        c"WoundForEach" => |c, ask: LuaFunction| {
            let mut at = 0;
            while let Some(wound) = all(c)?.wounds.get_mut(at).map(|wound| &raw mut **wound) {
                if (LuaFunction { l: ask.l, at: ask.at }).ask::<bool>((Pointer(wound),)) {
                    break;
                }
                at += 1;
            }
            Try::Ok(Nothing)
        };
        c"V_Satiety" => |c| numbers(c).map(|it| it.v_satiety.at(is_asleep()));
        c"V_SatietyPower" => |c| numbers(c).map(|it| it.v_satiety_power.at(is_asleep()));
        c"V_SatietyHealth" => |c| numbers(c).map(|it| it.v_satiety_health.at(is_asleep()));
        c"SatietyCritical" => |c| numbers(c).map(|it| it.satiety_critical);
        // Beside that of everybody, which fits less well
        c"GetSatiety" => |c| numbers(c).map(|it| it.satiety);
        c"SetPsyBar" => |c, to: f32| numbers(c).map(|it| {
            it.psy_bar = to;
            Nothing
        });
        c"GetPsyBar" => |c| numbers(c).map(|it| it.psy_bar);
        c"GetAlcohol" => |c| numbers(c).map(|it| it.alcohol);
        c"GetInjuriousMaterialDamage" => |c| all(c).map(|_| Everything::current().map_or(0.0, |player| player.ground_harm()));
        c"GetZoneMaxPower" => |c, zone: u32| of_zone(c, zone, c"GetZoneMaxPower", |it| &it.zone_max_power);
        c"GetZoneDanger" => |c, zone: u32| of_zone(c, zone, c"GetZoneDanger", |it| &it.zone_danger);
        c"IsCantWalk" => |c| is_tired(c, WALKS_NOT);
        c"IsCantSprint" => |c| is_tired(c, SPRINTS_NOT);
        c"IsCantWalkWeight" => |c| all(c).map(|_| Everything::current().is_some_and(|player| player.cannot_walk()));
    };
    functions.extend(boosts! {
        c"BoostHpRestore" => 0;
        c"BoostPowerRestore" => 1;
        c"BoostRadiationRestore" => 2;
        c"BoostBleedingRestore" => 3;
        c"BoostMaxWeight" => 4;
        c"BoostRadiationProtection" => 5;
        c"BoostTelepaticProtection" => 6;
        c"BoostChemicalBurnProtection" => 7;
        c"BoostBurnImmunity" => 8;
        c"BoostShockImmunity" => 9;
        c"BoostRadiationImmunity" => 10;
        c"BoostTelepaticImmunity" => 11;
        c"BoostChemicalBurnImmunity" => 12;
        c"BoostExplImmunity" => 13;
        c"BoostStrikeImmunity" => 14;
        c"BoostFireWoundImmunity" => 15;
        c"BoostWoundImmunity" => 16;
    });
    functions.push((c"IsLimping", vec![marked(LIMPS_HOW, overload(|c: *mut OfPlayer| unsafe { is_tired(c, LIMPS) }))]));
    let mut numbers_of_load = properties! {
        c"m_MaxWalkWeight" => max_walk_weight;
        c"m_fJumpPower" => jump_power;
        c"m_fStandPower" => stand_power;
        c"m_fJumpWeightPower" => jump_weight_power;
        c"m_fWalkWeightPower" => walk_weight_power;
        c"m_fOverweightWalkK" => overweight_walk;
        c"m_fOverweightJumpK" => overweight_jump;
        c"m_fAccelK" => accel;
        c"m_fSprintK" => sprint;
    };
    numbers_of_load.push(property::<OfPlayer, _, Flags<u16>, _, _>(
        c"m_condition_flags",
        |c| Pointer(unsafe { numbers(c) }.map_or(null_mut(), |it| (&raw mut it.flags).cast::<Flags<u16>>())),
        |c, to| unsafe {
            if let Ok(it) = numbers(c) {
                it.flags = to.0;
            }
        },
    ));
    Whole::<OfPlayer>::new(c"CActorCondition")
        .derived_from::<Entity>(0)
        .functions(functions)
        .fields(numbers_of_load)
        .constants(&[(c"infl_rad", 0), (c"infl_fire", 1), (c"infl_acid", 2), (c"infl_psi", 3), (c"infl_electra", 4)])
        .constants(&[
            (c"eCriticalPowerReached", 1),
            (c"eCriticalBleedingSpeed", 4),
            (c"eCriticalSatietyReached", 8),
            (c"eCriticalRadiationReached", 16),
            (c"eWeaponJammedReached", 32),
            (c"ePhyHealthMinReached", 64),
            (c"eCantWalkWeight", 128),
            (c"eCantWalkWeightReached", 256),
        ])
        .register(l, None);
}

/// The player's own functions
///
/// # Safety
/// `l` is a state where C++ has registered `CActor`.
pub unsafe fn offer_class_of_player(l: *mut State) {
    ThePlayer::begin(l);
    unsafe fn player(it: *mut ThePlayer) -> Try<Everything> {
        ThePlayer::object(it).and_then(Everything::of).ok_or("there is no player")
    }
    offer::<ThePlayer>(l, vec![
        (c"conditions", vec![overload(|it: *mut ThePlayer| unsafe { player(it).map(|it| Pointer(core::ptr::from_mut(it.condition()).cast::<OfPlayer>())) })]),
        (c"inventory_disabled", vec![overload(|it: *mut ThePlayer| unsafe { player(it).map(|it| it.update().no_bag) })]),
        (c"set_inventory_disabled", vec![overload(|it: *mut ThePlayer, on: bool| unsafe {
            player(it).map(|it| {
                it.update().no_bag = on;
                Nothing
            })
        })]),
    ]);
}

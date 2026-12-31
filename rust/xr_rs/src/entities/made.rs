//! What a new object is filled with: what the constructor of each class did after that of its base. [`super::body`] calls them in that order.
//!
//! A class starts with all its fields 0 or empty, so what is not named here is 0. C++ left some of them as they were in memory.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use crate::crash;
use super::fields::*;
use super::kinds::Kind;
use crate::game_logic::date_time::{generate_time, DateTime};
use crate::hit::kind as hit;
use crate::materials::is_true;
use crate::math::scalar::deg2rad;
use crate::math::Vec3;
use crate::num;
use crate::weather_config::Section;
use core::ffi::CStr;

/// `CSE_Abstract::m_spawn_flags`: enabled, only when there is a surge, one at a time, only if the last one is gone, without an end
const SPAWN_FLAGS: u32 = 0x1f;
const SPAWN_DESTROY_ON_SPAWN: u32 = 1 << 5;

// `CSE_ALifeObject::m_flags`
const USE_SWITCHES: u32 = 1 << 0;
const SWITCH_OFFLINE: u32 = 1 << 2;
const INTERACTIVE: u32 = 1 << 3;
const OFFLINE_NO_MOVE: u32 = 1 << 6;
const USED_AI_LOCATIONS: u32 = 1 << 7;

/// `flTypeSpot | flR1 | flR2`
const LAMP_FLAGS: u16 = 1 << 4 | 1 << 2 | 1 << 3;
/// `epotSkeleton`
const JOINT_SKELETON: u32 = 3;
/// `eTraderFlagInfiniteAmmo`
const INFINITE_AMMO: u32 = 1 << 0;
/// `NO_RANK`, `NO_REPUTATION`
const NOT_KNOWN: i32 = -i32::MAX;
const NO_OBJECT: u16 = 0xffff;

/// The kinds of hits by their names, in the order of their numbers
const HITS: [(&CStr, &CStr); hit::COUNT] = [
    (c"burn", c"burn_immunity"),
    (c"shock", c"shock_immunity"),
    (c"chemical_burn", c"chemical_burn_immunity"),
    (c"radiation", c"radiation_immunity"),
    (c"telepatic", c"telepatic_immunity"),
    (c"wound", c"wound_immunity"),
    (c"fire_wound", c"fire_wound_immunity"),
    (c"strike", c"strike_immunity"),
    (c"explosion", c"explosion_immunity"),
    (c"wound_2", c"wound_2_immunity"),
    (c"light_burn", c"light_burn_immunity"),
];

/// Not the name of a kind of hit
pub struct UnknownHit;

/// `r_u32`
fn count(from: &Section, key: &CStr) -> u32 {
    num::atoi(from.text(key)) as u32
}

/// `r_u32` or `r_s32` of a line that may be missing
fn count_if(from: &Section, key: &CStr) -> Option<i32> {
    from.ask_text(key, false).map(|text| num::atoi(text.to_bytes()))
}

/// `ef_*`: the number of an answer for the ratings of A-Life
fn rating(from: &Section, key: &CStr) -> u32 {
    count_if(from, key).map_or(u32::MAX, |n| n as u32)
}

/// `g_tfString2HitType`
fn hit_type(from: &Section) -> Result<u32, UnknownHit> {
    hit_kind(from.text(c"hit_type")).ok_or(UnknownHit)
}

/// The same for one that has to be there
pub fn needed_hit_kind(name: &CStr) -> u32 {
    hit_kind(name.to_bytes()).unwrap_or_else(|| crash::fatal([b"Unsupported hit type! ", name.to_bytes()].concat()))
}

/// The number of a kind of hit
pub fn hit_kind(name: &[u8]) -> Option<u32> {
    HITS.iter().position(|(hit, _)| name.eq_ignore_ascii_case(hit.to_bytes())).map(|n| n as u32)
}

fn part_made(part: Kind, e: Entity, from: &Section, now: u32) {
    match part {
        Kind::Visual => {
            let visual = e.new_fields::<VisualFields>();
            set_text(&mut visual.startup_animation, c"$editor".as_ptr());
        }
        Kind::Motion => _ = e.new_fields::<MotionFields>(),
        Kind::Shape => _ = e.new_fields::<ShapeFields>(),
        Kind::PHSkeleton => {
            let skeleton = e.new_fields::<PHSkeletonFields>();
            skeleton.bones.mask = u64::MAX;
            skeleton.bones.min = [-100.0; 3].into();
            skeleton.bones.max = [100.0; 3].into();
            skeleton.source_id = NO_OBJECT;
        }
        Kind::ALifeGroupAbstract => {
            let pack = e.new_fields::<ALifeGroupAbstractFields>();
            pack.create_spawn_positions = true;
            pack.count = 1;
        }
        Kind::ALifeInventoryItem => {
            let item = e.new_fields::<ALifeInventoryItemFields>();
            item.mass = from.float(c"inv_weight");
            item.cost = count(from, c"cost");
            item.condition = from.float_if(c"condition").unwrap_or(1.0);
            item.health_value = count_if(from, c"health_value").unwrap_or(0);
            item.food_value = count_if(from, c"food_value").unwrap_or(0);
            item.state.quaternion = [0.0, 0.0, 1.0, 0.0];
            item.freeze_time = now;
        }
        Kind::ALifeTraderAbstract => {
            let trader = e.new_fields::<ALifeTraderAbstractFields>();
            trader.money = count_if(from, c"money").unwrap_or(0) as u32;
            trader.max_item_mass = from.float(c"max_item_mass");
            set_text(&mut trader.character_profile, from.ask_text(c"character_profile", false).unwrap_or(c"default").as_ptr());
            trader.community_index = -1;
            trader.rank = NOT_KNOWN;
            trader.reputation = NOT_KNOWN;
            trader.deadbody_can_take = true;
            set_text(&mut trader.shown_name, c"".as_ptr());
            set_text(&mut trader.own_name, c"".as_ptr());
        }
        Kind::ALifeSchedulable => e.of::<ALifeSchedulableFields>().turn = u64::MAX,
        _ => unreachable!("{part:?} is no part"),
    }
}

/// The part of the constructor of `class`, whose bases are done. `now` is `Device.dwTimeGlobal`.
pub fn made(class: Kind, e: Entity, from: &Section, now: u32) -> Result<(), UnknownHit> {
    for &part in class.bases().iter().filter(|part| part.is_part()) {
        part_made(part, e, from, now);
    }
    // For what is made from an object of the simulation
    let flags_off = |off: u32| e.of::<ALifeObjectFields>().flags &= !off;
    let visual_if = |key: &CStr| {
        if let Some(name) = from.ask_text(key, false) {
            e.of::<VisualFields>().set(name);
        }
    };
    match class {
        Kind::Abstract => {
            let kept = (e.of::<AbstractFields>().kind, e.of::<AbstractFields>().script);
            let all = e.new_fields::<AbstractFields>();
            (all.kind, all.script) = kept;
            (all.id, all.id_parent, all.id_phantom) = (NO_OBJECT, NO_OBJECT, NO_OBJECT);
            all.game_type = u16::MAX;
            all.rp = 0xfe; // where the packet says
            set_text(&mut all.name, from.name().as_ptr());
            all.spawn_flags = SPAWN_FLAGS;
        }
        Kind::Temporary => e.new_fields::<TemporaryFields>().node_id = u32::MAX,
        Kind::AbstractVisual => e.of::<VisualFields>().set(from.name()),
        Kind::ALifeGraphPoint => _ = e.new_fields::<ALifeGraphPointFields>(),
        Kind::ALifeObject => {
            let all = e.of::<AbstractFields>();
            all.spawn_id = u16::MAX;
            all.alife_control = true;
            let object = e.new_fields::<ALifeObjectFields>();
            object.graph_id = u16::MAX;
            object.node_id = u32::MAX;
            object.direct_control = true;
            object.flags = !OFFLINE_NO_MOVE;
            object.story_id = u32::MAX;
            object.spawn_story_id = u32::MAX;
        }
        Kind::ALifeDynamicObject => e.new_fields::<ALifeDynamicObjectFields>().switch_counter = u64::MAX,
        Kind::ALifeDynamicObjectVisual => visual_if(c"visual"),
        Kind::ALifePHSkeletonObject | Kind::ALifeObjectProjector => flags_off(USE_SWITCHES | SWITCH_OFFLINE),
        Kind::ALifeSpaceRestrictor => {
            e.new_fields::<ALifeSpaceRestrictorFields>();
            flags_off(USE_SWITCHES | USED_AI_LOCATIONS);
        }
        Kind::ALifeLevelChanger => {
            let changer = e.new_fields::<ALifeLevelChangerFields>();
            changer.next_graph_id = u16::MAX;
            changer.next_node_id = u32::MAX;
        }
        Kind::ALifeObjectPhysic => {
            let physic = e.new_fields::<ALifeObjectPhysicFields>();
            physic.joint_type = JOINT_SKELETON;
            physic.mass = 10.0;
            physic.freeze_time = now;
            if from.ask_text(c"visual", false).is_some() {
                if let Some(name) = from.ask_text(c"startup_animation", false) {
                    set_text(&mut e.of::<VisualFields>().startup_animation, name.as_ptr());
                }
            }
            if let Some(names) = from.ask_text(c"fixed_bones", false) {
                set_text(&mut physic.fixed_bones, names.as_ptr());
            }
            flags_off(USE_SWITCHES | SWITCH_OFFLINE | USED_AI_LOCATIONS);
        }
        Kind::ALifeObjectHangingLamp => {
            let lamp = e.new_fields::<ALifeObjectHangingLampFields>();
            lamp.flags = LAMP_FLAGS;
            lamp.range = 10.0;
            lamp.color = 0xffff_ffff;
            lamp.brightness = 1.0;
            lamp.health = 100.0;
            lamp.virtual_size = 0.1;
            lamp.ambient_radius = 10.0;
            lamp.ambient_power = 0.1;
            lamp.spot_cone_angle = deg2rad(120.0);
            lamp.glow_radius = 0.7;
            lamp.volumetric_quality = 1.0;
            lamp.volumetric_intensity = 1.0;
            lamp.volumetric_distance = 1.0;
            flags_off(USE_SWITCHES | SWITCH_OFFLINE);
        }
        Kind::ALifeHelicopter => {
            e.new_fields::<ALifeHelicopterFields>();
            flags_off(USE_SWITCHES | SWITCH_OFFLINE | INTERACTIVE);
        }
        Kind::ALifeCar => {
            e.new_fields::<ALifeCarFields>().health = 1.0;
            flags_off(USE_SWITCHES | SWITCH_OFFLINE);
        }
        Kind::ALifeObjectBreakable => {
            e.new_fields::<ALifeObjectBreakableFields>().health = 1.0;
            flags_off(USE_SWITCHES | SWITCH_OFFLINE);
        }
        Kind::ALifeObjectClimable => {
            set_text(&mut e.new_fields::<ALifeObjectClimableFields>().material, c"materials\\fake_ladders".as_ptr());
        }
        Kind::ALifeStationaryMgun => e.new_fields::<ALifeStationaryMgunFields>().enemy_dir = Vec3::new(0.0, 0.0, 1.0),
        Kind::ALifeTeamBaseZone => _ = e.new_fields::<ALifeTeamBaseZoneFields>(),
        Kind::ALifeInventoryBox => {
            let inventory_box = e.new_fields::<ALifeInventoryBoxFields>();
            inventory_box.can_take = true;
            set_text(&mut inventory_box.tip_text, c"inventory_box_use".as_ptr());
        }
        Kind::SmartCover => {
            let cover = e.new_fields::<SmartCoverFields>();
            cover.enter_min_enemy_distance = from.float(c"enter_min_enemy_distance");
            cover.exit_min_enemy_distance = from.float(c"exit_min_enemy_distance");
            let is_combat_cover = is_true(from.text(c"is_combat_cover"));
            cover.is_combat_cover = is_combat_cover.into();
            cover.can_fire = (is_combat_cover || from.ask_text(c"can_fire", false).is_some_and(|text| is_true(text.to_bytes()))).into();
        }
        Kind::ALifeItem => _ = e.new_fields::<ALifeItemFields>(),
        Kind::ALifeItemTorch => _ = e.new_fields::<ALifeItemTorchFields>(),
        Kind::ALifeItemAmmo => {
            let ammo = e.new_fields::<ALifeItemAmmoFields>();
            ammo.box_size = count(from, c"box_size") as u16;
            ammo.elapsed = ammo.box_size;
        }
        Kind::ALifeItemWeapon => {
            let weapon = e.new_fields::<ALifeItemWeaponFields>();
            weapon.ammo_current = 90;
            weapon.hit_power = from.float(c"hit_power");
            weapon.hit_type = hit_type(from)?;
            weapon.ammo_sections = from.ask_text(c"ammo_class", true).map_or(core::ptr::null(), CStr::as_ptr);
            weapon.scope_status = count(from, c"scope_status");
            weapon.silencer_status = count(from, c"silencer_status");
            weapon.grenade_launcher_status = count(from, c"grenade_launcher_status");
            weapon.ef_main_weapon_type = rating(from, c"ef_main_weapon_type");
            weapon.ef_weapon_type = rating(from, c"ef_weapon_type");
        }
        Kind::ALifeItemWeaponMagazined => _ = e.new_fields::<ALifeItemWeaponMagazinedFields>(),
        Kind::ALifeItemWeaponMagazinedWGL => _ = e.new_fields::<ALifeItemWeaponMagazinedWGLFields>(),
        Kind::ALifeItemWeaponShotGun => _ = e.new_fields::<ALifeItemWeaponShotGunFields>(),
        Kind::ALifeItemDetector => e.new_fields::<ALifeItemDetectorFields>().ef_detector_type = count(from, c"ef_detector_type"),
        Kind::ALifeItemArtefact => e.new_fields::<ALifeItemArtefactFields>().anomaly_value = 100.0,
        Kind::ALifeItemPDA => e.new_fields::<ALifeItemPDAFields>().original_owner = NO_OBJECT,
        Kind::ALifeItemDocument => _ = e.new_fields::<ALifeItemDocumentFields>(),
        Kind::ALifeItemGrenade => e.new_fields::<ALifeItemGrenadeFields>().ef_weapon_type = rating(from, c"ef_weapon_type"),
        Kind::ALifeItemBolt => {
            e.new_fields::<ALifeItemBoltFields>().ef_weapon_type = rating(from, c"ef_weapon_type");
            flags_off(USE_SWITCHES | SWITCH_OFFLINE);
        }
        Kind::ALifeItemCustomOutfit => {
            e.new_fields::<ALifeItemCustomOutfitFields>().ef_equipment_type = count(from, c"ef_equipment_type");
        }
        Kind::ALifeCustomZone => {
            let zone = e.new_fields::<ALifeCustomZoneFields>();
            zone.owner_id = u32::MAX;
            zone.hit_type = if from.ask_text(c"hit_type", false).is_some() { hit_type(from)? } else { hit::COUNT as u32 };
        }
        Kind::ALifeAnomalousZone => {
            let zone = e.new_fields::<ALifeAnomalousZoneFields>();
            zone.offline_interactive_radius = 30.0;
            zone.artefact_spawn_count = 32;
            e.of::<AbstractFields>().spawn_flags |= SPAWN_DESTROY_ON_SPAWN;
        }
        Kind::ALifeZoneVisual => {
            e.new_fields::<ALifeZoneVisualFields>();
            e.of::<VisualFields>().set(from.ask_text(c"visual", false).unwrap_or(from.name()));
        }
        Kind::ALifeCreatureAbstract => {
            let creature = e.new_fields::<ALifeCreatureAbstractFields>();
            creature.health = 1.0;
            creature.accuracy = 25.0;
            creature.intelligence = 25.0;
            creature.morale = 100.0;
            creature.ef_creature_type = count(from, c"ef_creature_type");
            creature.ef_weapon_type = rating(from, c"ef_weapon_type");
            creature.ef_detector_type = rating(from, c"ef_detector_type");
            creature.killer_id = NO_OBJECT;
        }
        Kind::ALifeMonsterAbstract => monster_made(e, from)?,
        Kind::ALifeCreatureActor => e.new_fields::<ALifeCreatureActorFields>().holder_id = NO_OBJECT,
        Kind::ALifeCreatureCrow | Kind::ALifeCreaturePhantom => flags_off(USE_SWITCHES | SWITCH_OFFLINE),
        Kind::ALifeMonsterRat => rat_made(e),
        Kind::ALifeMonsterZombie => zombie_made(e),
        Kind::ALifeMonsterBase => {
            e.new_fields::<ALifeMonsterBaseFields>().spec_object_id = NO_OBJECT;
            from.text(c"visual"); // The game stops if a monster has none.
        }
        Kind::ALifeHumanStalker => {
            set_text(&mut e.new_fields::<ALifeHumanStalkerFields>().start_dialog, c"".as_ptr());
            e.of::<ALifeTraderAbstractFields>().flags |= INFINITE_AMMO;
        }
        Kind::ALifeOnlineOfflineGroup => _ = e.new_fields::<MovementFields>(),
        // Nothing of their own
        Kind::Spectator
        | Kind::ALifeSmartZone
        | Kind::ALifeMountedWeapon
        | Kind::ALifeItemWeaponAutoShotGun
        | Kind::ALifeItemExplosive
        | Kind::ALifeItemHelmet
        | Kind::ALifeTrader
        | Kind::ALifeTorridZone
        | Kind::ALifePsyDogPhantom
        | Kind::ALifeHumanAbstract
        | Kind::ALifeGroupTemplate => {}
        Kind::Visual
        | Kind::Motion
        | Kind::Shape
        | Kind::PHSkeleton
        | Kind::ALifeSchedulable
        | Kind::ALifeGroupAbstract
        | Kind::ALifeInventoryItem
        | Kind::ALifeTraderAbstract => unreachable!("{class:?} is a part"),
    }
    Ok(())
}

fn monster_made(e: Entity, from: &Section) -> Result<(), UnknownHit> {
    let monster = e.new_fields::<ALifeMonsterAbstractFields>();
    monster.group_id = NO_OBJECT;
    let way = e.new_fields::<MovementFields>();
    way.next_graph_id = e.of::<ALifeObjectFields>().graph_id;
    way.prev_graph_id = way.next_graph_id;
    way.going_speed = from.float(c"going_speed");
    way.current_level_going_speed = from.float_if(c"current_level_going_speed").unwrap_or(way.going_speed);

    monster.max_health = from.float(c"MaxHealthValue");
    monster.hit_type = hit::COUNT as u32;
    if let Some(power) = from.float_if(c"hit_power") {
        monster.hit_power = power;
        monster.hit_type = hit_type(from)?;
    }
    let immunities = from.other(from.ask_text(c"immunities_sect", false).unwrap_or(from.name()));
    for (_, name) in HITS {
        let has_room = monster.immunity_factors.push(immunities.float_if(name).unwrap_or(1.0));
        debug_assert!(has_room);
    }
    monster.retreat_threshold = from.float_if(c"retreat_threshold").unwrap_or(0.2);
    monster.eye_range = from.float(c"eye_range");
    monster.smart_terrain_id = NO_OBJECT;
    monster.rank = count_if(from, c"rank").unwrap_or(0);
    let hours = count(&from.other(c"monsters_common"), c"stay_after_death_time_interval");
    monster.stay_after_death_time_interval =
        generate_time(&DateTime { years: 1, months: 1, days: 1, hours, minutes: 0, seconds: 0, milliseconds: 0 });
    Ok(())
}

fn rat_made(e: Entity) {
    e.of::<ALifeCreatureAbstractFields>().health = 5.0;
    let rat = e.new_fields::<ALifeMonsterRatFields>();
    rat.eye_fov = 120.0;
    rat.eye_range = 10.0;
    rat.min_speed = 0.5;
    rat.max_speed = 1.5;
    rat.attack_speed = 4.0;
    rat.max_pursuit_radius = 100.0;
    rat.max_home_radius = 10.0;
    rat.morale_success_attack_quant = 20.0;
    rat.morale_death_quant = -10.0;
    rat.morale_fear_quant = -20.0;
    rat.morale_restore_quant = 10.0;
    rat.morale_restore_time_interval = 3000;
    rat.morale_max_value = 100.0;
    rat.morale_normal_value = 66.0;
    rat.hit_power = 10.0;
    rat.hit_interval = 1500;
    rat.attack_distance = 0.7;
    rat.attack_angle = 45.0;
    rat.attack_success_probability = 0.5;
}

fn zombie_made(e: Entity) {
    e.of::<ALifeCreatureAbstractFields>().health = 200.0;
    let zombie = e.new_fields::<ALifeMonsterZombieFields>();
    zombie.eye_fov = 120.0;
    zombie.eye_range = 30.0;
    zombie.min_speed = 1.5;
    zombie.max_speed = 1.75;
    zombie.attack_speed = 2.0;
    zombie.max_pursuit_radius = 100.0;
    zombie.max_home_radius = 30.0;
    zombie.hit_power = 20.0;
    zombie.hit_interval = 1000;
    zombie.attack_distance = 1.0;
    zombie.attack_angle = 15.0;
}

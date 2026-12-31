//! `stalker_ids`: what is true for stalkers, what they can do and what they say, by the numbers that planners have for it. From
//! `src/xrGame/ai/stalker/ai_stalker_script.cpp`.

use super::bind::offer::known;
use super::bind::whole::Whole;
use super::lua::State;
use crate::rules::plans::{Act, Property};
use crate::rules::voices::{group, sound};
use core::ffi::{c_int, CStr};

#[rustfmt::skip]
const PROPERTIES: &[(&CStr, Property)] = &[
    (c"property_alive", Property::Alive), (c"property_dead", Property::Dead), (c"property_already_dead", Property::AlreadyDead),
    (c"property_alife", Property::ALife), (c"property_puzzle_solved", Property::PuzzleSolved),
    (c"property_smart_terrain_task", Property::SmartTerrainTask), (c"property_items", Property::Items), (c"property_enemy", Property::Enemy),
    (c"property_danger", Property::Danger), (c"property_item_to_kill", Property::ItemToKill),
    (c"property_found_item_to_kill", Property::FoundItemToKill), (c"property_item_can_kill", Property::ItemCanKill),
    (c"property_found_ammo", Property::FoundAmmo), (c"property_ready_to_kill", Property::ReadyToKill),
    (c"property_ready_to_detour", Property::ReadyToDetour), (c"property_see_enemy", Property::SeeEnemy), (c"property_panic", Property::Panic),
    (c"property_in_cover", Property::InCover), (c"property_looked_out", Property::LookedOut),
    (c"property_position_holded", Property::PositionHolded), (c"property_enemy_detoured", Property::EnemyDetoured),
    (c"property_use_suddenness", Property::UseSuddenness), (c"property_use_crouch_to_look_out", Property::UseCrouchToLookOut),
    (c"property_critically_wounded", Property::CriticallyWounded), (c"property_enemy_critically_wounded", Property::EnemyCriticallyWounded),
    (c"property_danger_unknown", Property::DangerUnknown), (c"property_danger_in_direction", Property::DangerInDirection),
    (c"property_danger_grenade", Property::DangerGrenade), (c"property_danger_by_sound", Property::DangerBySound),
    (c"property_cover_actual", Property::CoverActual), (c"property_cover_reached", Property::CoverReached),
    (c"property_looked_around", Property::LookedAround), (c"property_grenade_exploded", Property::GrenadeExploded),
    (c"property_anomaly", Property::Anomaly), (c"property_inside_anomaly", Property::InsideAnomaly),
    (c"property_pure_enemy", Property::PureEnemy), (c"property_script", Property::Script),
];

#[rustfmt::skip]
const ACTS: &[(&CStr, Act)] = &[
    (c"action_dead", Act::Dead), (c"action_dying", Act::Dying), (c"action_gather_items", Act::GatherItems),
    (c"action_no_alife", Act::ALifeEmulation), (c"action_smart_terrain_task", Act::SmartTerrainTask),
    (c"action_solve_zone_puzzle", Act::SolveZonePuzzle), (c"action_reach_task_location", Act::ReachTaskLocation),
    (c"action_accomplish_task", Act::AccomplishTask), (c"action_reach_customer_location", Act::ReachCustomerLocation),
    (c"action_communicate_with_customer", Act::CommunicateWithCustomer), (c"get_out_of_anomaly", Act::GetOutOfAnomaly),
    (c"detect_anomaly", Act::DetectAnomaly), (c"action_get_item_to_kill", Act::GetItemToKill),
    (c"action_find_item_to_kill", Act::FindItemToKill), (c"action_make_item_killing", Act::MakeItemKilling),
    (c"action_find_ammo", Act::FindAmmo), (c"action_aim_enemy", Act::AimEnemy), (c"action_get_ready_to_kill", Act::GetReadyToKill),
    (c"action_kill_enemy", Act::KillEnemy), (c"action_retreat_from_enemy", Act::RetreatFromEnemy), (c"action_take_cover", Act::TakeCover),
    (c"action_look_out", Act::LookOut), (c"action_hold_position", Act::HoldPosition), (c"action_get_distance", Act::GetDistance),
    (c"action_detour_enemy", Act::DetourEnemy), (c"action_search_enemy", Act::SearchEnemy),
    (c"action_hide_from_grenade", Act::HideFromGrenade), (c"action_sudden_attack", Act::SuddenAttack),
    (c"action_kill_enemy_if_not_visible", Act::KillEnemyIfNotVisible), (c"action_reach_wounded_enemy", Act::ReachWoundedEnemy),
    (c"action_prepare_wounded_enemy", Act::PrepareWoundedEnemy), (c"action_kill_wounded_enemy", Act::KillWoundedEnemy),
    (c"action_kill_if_player_on_the_path", Act::KillEnemyIfPlayerOnThePath), (c"action_critically_wounded", Act::CriticallyWounded),
    (c"action_kill_if_enemy_critically_wounded", Act::KillEnemyIfCriticallyWounded), (c"action_throw_grenade", Act::ThrowGrenade),
    (c"action_danger_unknown_planner", Act::DangerUnknownPlanner), (c"action_danger_in_direction_planner", Act::DangerInDirectionPlanner),
    (c"action_danger_grenade_planner", Act::DangerGrenadePlanner), (c"action_danger_by_sound_planner", Act::DangerBySoundPlanner),
    (c"action_danger_unknown_take_cover", Act::DangerUnknownTakeCover), (c"action_danger_unknown_look_around", Act::DangerUnknownLookAround),
    (c"action_danger_unknown_search", Act::DangerUnknownSearchEnemy),
    (c"action_danger_in_direction_take_cover", Act::DangerInDirectionTakeCover),
    (c"action_danger_in_direction_look_out", Act::DangerInDirectionLookOut),
    (c"action_danger_in_direction_hold_position", Act::DangerInDirectionHoldPosition),
    (c"action_danger_in_direction_detour", Act::DangerInDirectionDetourEnemy),
    (c"action_danger_in_direction_search", Act::DangerInDirectionSearchEnemy),
    (c"action_danger_grenade_take_cover", Act::DangerGrenadeTakeCover),
    (c"action_danger_grenade_wait_for_explosion", Act::DangerGrenadeWaitForExplosion),
    (c"action_danger_grenade_take_cover_after_explosion", Act::DangerGrenadeTakeCoverAfterExplosion),
    (c"action_danger_grenade_look_around", Act::DangerGrenadeLookAround), (c"action_danger_grenade_search", Act::DangerGrenadeSearch),
    (c"action_death_planner", Act::DeathPlanner), (c"action_alife_planner", Act::ALifePlanner),
    (c"action_combat_planner", Act::CombatPlanner), (c"action_anomaly_planner", Act::AnomalyPlanner),
    (c"action_danger_planner", Act::DangerPlanner), (c"action_post_combat_wait", Act::PostCombatWait), (c"action_script", Act::Script),
];

/// The one of an enemy who is down is the group of such sounds and not the sound. Scripts know it so.
#[rustfmt::skip]
const SOUNDS: &[(&CStr, u32)] = &[
    (c"sound_die", sound::DIE), (c"sound_die_in_anomaly", sound::DIE_IN_ANOMALY), (c"sound_injuring", sound::INJURING),
    (c"sound_humming", sound::HUMMING), (c"sound_alarm", sound::ALARM), (c"sound_attack_no_allies", sound::ATTACK_ALONE),
    (c"sound_attack_allies_single_enemy", sound::ATTACK_ONE), (c"sound_attack_allies_several_enemies", sound::ATTACK_SEVERAL),
    (c"sound_backup", sound::BACKUP), (c"sound_detour", sound::DETOUR), (c"sound_search1_no_allies", sound::SEARCH_ALONE),
    (c"sound_search1_with_allies", sound::SEARCH_TOGETHER), (c"sound_enemy_lost_no_allies", sound::LOST_ALONE),
    (c"sound_enemy_lost_with_allies", sound::LOST_TOGETHER), (c"sound_injuring_by_friend", sound::INJURING_BY_FRIEND),
    (c"sound_panic_human", sound::PANIC_HUMAN), (c"sound_panic_monster", sound::PANIC_MONSTER), (c"sound_tolls", sound::TOLLS),
    (c"sound_wounded", sound::WOUNDED), (c"sound_grenade_alarm", sound::GRENADE), (c"sound_friendly_grenade_alarm", sound::FRIENDLY_GRENADE),
    (c"sound_need_backup", sound::NEED_BACKUP), (c"sound_running_in_danger", sound::RUNNING_IN_DANGER),
    (c"sound_kill_wounded", sound::KILL_WOUNDED), (c"sound_enemy_critically_wounded", sound::ENEMY_CRITICALLY_WOUNDED),
    (c"sound_enemy_killed_or_wounded", group::DOWN), (c"sound_script", sound::SCRIPT),
];

struct Ids;
known!(Ids = "stalker_ids@");

/// # Safety
/// `ids` is what C++ calls the class.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_stalker_ids(l: *mut State) {
    let properties = PROPERTIES.iter().map(|&(name, id)| (name, id as c_int));
    let acts = ACTS.iter().map(|&(name, id)| (name, id as c_int));
    let sounds = SOUNDS.iter().map(|&(name, id)| (name, id as c_int));
    let all: Vec<_> = properties.chain(acts).chain(sounds).collect();
    Whole::<Ids>::new(c"stalker_ids").constants(&all).register(l, None);
}

//! What the player can set of the game: the values as it starts, and the console commands that set them. Was in
//! `CCC_RegisterCommands` in `src/xrGame/console_commands.cpp` and all over `src/xrGame`. C++ knows the values by the same
//! names. Commands that do more than setting a value: `game_commands.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::crosshair::shown::{self, Settings as Crosshair};
use crate::graphics::settings::psDeviceFlags2;
use crate::text_and_console::settings::{Choice, Command, Takes, choices, settings};
use flags::*;

/// The engine's, of so many digits
const PI: f32 = 3.1415926535897932384626433832795;
const PI_DIV_2: f32 = 1.5707963267948966192313216916398;
const PI_DIV_4: f32 = 0.78539816339744830961566084581988;
const PI_DIV_8: f32 = 0.3926990816987241548078304229099;

/// C++ checks them, in `console_commands.cpp`.
#[allow(non_upper_case_globals)]
pub mod flags {
    pub const AF_GODMODE: u32 = 1 << 0;
    pub const AF_UNLIMITEDAMMO: u32 = 1 << 3;
    pub const AF_RUN_BACKWARD: u32 = 1 << 4;
    pub const AF_AUTOPICKUP: u32 = 1 << 5;
    pub const AF_PSP: u32 = 1 << 6;
    pub const AF_DYNAMIC_MUSIC: u32 = 1 << 7;
    pub const AF_GODMODE_RT: u32 = 1 << 8;
    pub const AF_IMPORTANT_SAVE: u32 = 1 << 9;
    pub const AF_CROUCH_TOGGLE: u32 = 1 << 10;
    pub const AF_USE_TRACERS: u32 = 1 << 11;
    pub const AF_FIREPOS: u32 = 1 << 12;
    pub const AF_MULTI_ITEM_PICKUP: u32 = 1 << 13;
    pub const AF_WALK_TOGGLE: u32 = 1 << 14;
    pub const AF_SPRINT_TOGGLE: u32 = 1 << 15;
    pub const AF_LOOKOUT_TOGGLE: u32 = 1 << 16;
    pub const AF_FREELOOK_TOGGLE: u32 = 1 << 17;
    pub const AF_SIMPLE_PDA: u32 = 1 << 18;
    pub const AF_AIM_TOGGLE: u32 = 1 << 19;
    pub const AF_3D_PDA: u32 = 1 << 20;
    pub const AF_FIREPOS_ZOOM: u32 = 1 << 21;
    pub const AF_FIREDIR_THIRD_PERSON: u32 = 1 << 22;
    pub const AF_AIMPOS: u32 = 1 << 23;
    pub const AF_AIMPOS_ZOOM: u32 = 1 << 24;
    pub const HUD_CROSSHAIR: u32 = 1 << 0;
    pub const HUD_CROSSHAIR_DIST: u32 = 1 << 1;
    pub const HUD_WEAPON: u32 = 1 << 2;
    pub const HUD_INFO: u32 = 1 << 3;
    pub const HUD_DRAW: u32 = 1 << 4;
    pub const HUD_CROSSHAIR_RT: u32 = 1 << 5;
    pub const HUD_WEAPON_RT: u32 = 1 << 6;
    pub const HUD_CROSSHAIR_DYNAMIC: u32 = 1 << 7;
    pub const HUD_CROSSHAIR_RT2: u32 = 1 << 9;
    pub const HUD_DRAW_RT: u32 = 1 << 10;
    pub const HUD_WEAPON_RT2: u32 = 1 << 11;
    pub const HUD_DRAW_RT2: u32 = 1 << 12;
    pub const CROSSHAIR_SHOW_ALWAYS: u32 = 1 << 0;
    pub const CROSSHAIR_INDEPENDENT: u32 = 1 << 1;
    pub const mtLevelPath: u32 = 1 << 0;
    pub const mtDetailPath: u32 = 1 << 1;
    pub const mtObjectHandler: u32 = 1 << 2;
    pub const mtSoundPlayer: u32 = 1 << 3;
    pub const mtAiVision: u32 = 1 << 4;
    pub const mtBullets: u32 = 1 << 5;
    pub const mtLUA_GC: u32 = 1 << 6;
    pub const mtLevelSounds: u32 = 1 << 7;
    pub const mtALife: u32 = 1 << 8;
    pub const mtMap: u32 = 1 << 9;
    pub const NEW_ZOOM: u32 = 1 << 0;
    pub const SDS_ZOOM: u32 = 1 << 1;
    pub const SDS_SPEED: u32 = 1 << 3;
    pub const SDS: u32 = 1 << 4;
    pub const rsDiscord: u32 = 1 << 5;
    pub const rsKeypress: u32 = 1 << 6;
    pub const rsCODPickup: u32 = 1 << 7;
    pub const rsFeelGrenade: u32 = 1 << 8;
    pub const rsAimSway: u32 = 1 << 10;
    pub const rsAlwaysActive: u32 = 1 << 11;
    pub const rsBlendMoveAnims: u32 = 1 << 12;
}

settings! {
    COMMANDS;
    // The player and what is on the screen
    psActorFlags: u32 = AF_GODMODE_RT | AF_AUTOPICKUP | AF_RUN_BACKWARD | AF_IMPORTANT_SAVE | AF_USE_TRACERS | AF_SPRINT_TOGGLE | AF_SIMPLE_PDA | AF_3D_PDA | AF_MULTI_ITEM_PICKUP
        | AF_DYNAMIC_MUSIC // meant was rsCODPickup, which is the same bit of psDeviceFlags2
        => c"g_crouch_toggle" switch(AF_CROUCH_TOGGLE)
        => c"g_walk_toggle" switch(AF_WALK_TOGGLE)
        => c"g_sprint_toggle" switch(AF_SPRINT_TOGGLE)
        => c"g_lookout_toggle" switch(AF_LOOKOUT_TOGGLE)
        => c"g_freelook_toggle" switch(AF_FREELOOK_TOGGLE)
        => c"g_3d_pda" switch(AF_3D_PDA)
        => c"g_simple_pda" switch(AF_SIMPLE_PDA)
        => c"g_backrun" switch(AF_RUN_BACKWARD)
        => c"g_firepos" switch(AF_FIREPOS)
        => c"g_firepos_zoom" switch(AF_FIREPOS_ZOOM)
        => c"g_firedir_third_person" switch(AF_FIREDIR_THIRD_PERSON)
        => c"g_aimpos" switch(AF_AIMPOS)
        => c"g_aimpos_zoom" switch(AF_AIMPOS_ZOOM)
        => c"g_use_tracers" switch(AF_USE_TRACERS)
        => c"g_autopickup" switch(AF_AUTOPICKUP)
        => c"g_dynamic_music" switch(AF_DYNAMIC_MUSIC)
        => c"g_important_save" switch(AF_IMPORTANT_SAVE)
        => c"wpn_aim_toggle" switch(AF_AIM_TOGGLE)
        => c"g_multi_item_pickup" switch(AF_MULTI_ITEM_PICKUP);
    psHUD_Flags: u32 = HUD_CROSSHAIR | HUD_WEAPON | HUD_DRAW | HUD_INFO | HUD_CROSSHAIR_RT | HUD_WEAPON_RT | HUD_WEAPON_RT2 | HUD_CROSSHAIR_DYNAMIC | HUD_CROSSHAIR_RT2 | HUD_DRAW_RT | HUD_DRAW_RT2
        => c"hud_weapon" switch(HUD_WEAPON)
        => c"hud_info" switch(HUD_INFO)
        => c"hud_draw" switch(HUD_DRAW)
        => c"hud_crosshair" switch(HUD_CROSSHAIR)
        => c"hud_crosshair_dist" switch(HUD_CROSSHAIR_DIST)
        => c"cl_dynamiccrosshair" switch(HUD_CROSSHAIR_DYNAMIC);
    ps_hud_ik_compensation: i32 = 0 => c"hud_ik_compensation" int(0, 1);
    ps_hud_ik_tolerance: f32 = 0.2 => c"hud_ik_tolerance" float(0.0, 10.0);
    ps_hud_ik_tolerance_offset: f32 = 0.01 => c"hud_ik_tolerance_offset" float(0.0, 1.0);
    psHUD_FOV_def: f32 = 0.45 => c"hud_fov" float(0.1, 1.0);
    psCAM_ATTACHED_FOV: f32 = 1.0 => c"cam_attached_fov" float(0.1, 1.0);
    g_fov: f32 = 55.0 => c"fov" float(5.0, 180.0);
    g_step_sound_distance: f32 = 50.0 => c"step_sound_distance" float(10.0, 100.0);
    g_step_particle_distance: f32 = 50.0 => c"step_particle_distance" float(10.0, 100.0);
    psSoundMaxDistanceMultiplier: f32 = 1.0 => c"snd_max_distance_multiplier" float(0.2, 2.0);
    psSoundMaxAIDistanceMultiplier: f32 = 1.0 => c"snd_max_ai_distance_multiplier" float(0.2, 2.0);

    // Threads and scripts
    g_mt_config: u32 = mtLevelPath | mtDetailPath | mtObjectHandler | mtSoundPlayer | mtAiVision | mtBullets | mtLUA_GC | mtLevelSounds | mtALife | mtMap => c"mt_bullets" switch(mtBullets);
    ps_ai_walk_around_vehicles: i32 = 0 => c"ai_walk_around_vehicles" int(0, 1);
    psLUA_GCSTEP: i32 = 300 => c"lua_gcstep" int(1, 1000);
    psLua_ParallelGCStep: i32 = 75 => c"lua_parallel_gcstep" int(1, 100);
    psLua_ParallelGC_CallAmount: i32 = 25 => c"lua_parallel_gc_call_amount" int(1, 50);
    psLua_ParallelGC_debug: i32 = 0 => c"lua_parallel_gc_debug" int(0, 1);
    psLua_ParallelGC: i32 = 1 => c"lua_parallel_gc" int(0, 1);
    lua_debug: i32 = 0 => c"lua_debug" int(0, 1);
    lua_use_functor_cache: i32 = 0 => c"lua_use_functor_cache" int(0, 1);
    lua_busy_hands_debug: i32 = 1 => c"lua_busy_hands_debug" int(0, 1);
    g_end_modif: f32 = 0.0; // see DEBUG_COMMANDS in game_commands.rs

    // The legs of the player
    legs_fwd_offset: f32 = -0.5 => c"g_legs_fwd_offset" float(-2.0, 2.0);
    legs_spine_offset_y: f32 = 0.1 => c"g_legs_spine_offset_y" float(-1.0, 1.0);
    legs_in_demo_record: i32 = 0 => c"g_legs_in_demo_record" int(0, 1);
    legs_in_low_crouch: i32 = 0 => c"g_legs_in_low_crouch" int(0, 1);
    legs_attach_to_camera: i32 = 1 => c"g_legs_attach_to_camera" int(0, 1);
    g_item_spawn_placement: i32 = 1 => c"g_item_spawn_placement" int(0, 1);
    legs_render_attachments_shadow: i32 = 1 => c"g_legs_render_attachments_shadow" int(0, 1);
    r__actor_shadow_in_demo_record: i32 = 1 => c"r__actor_shadow_in_demo_record" int(0, 1);

    // What stalkers do
    enemy_manager_useful_cache_time: i32 = 200 => c"g_enemy_manager_useful_cache_time" int(-1, 500);
    ENEMY_INERTIA_TIME_TO_SOMEBODY: u32 = 3000 => c"ai_enemy_inertia_time_to_somebody" int(0, 120000);
    ENEMY_INERTIA_TIME_TO_ACTOR: u32 = 0 => c"ai_enemy_inertia_time_to_actor" int(0, 120000);
    ENEMY_INERTIA_TIME_FROM_ACTOR: u32 = 6000 => c"ai_enemy_inertia_time_from_actor" int(0, 120000);
    ENEMY_INERTIA_TIME_SEARCH: u32 = 15000 => c"ai_search_inertia_time" int(0, 120000);
    g_ai_hold_position_inertia_base: i32 = 1000 => c"ai_hold_position_inertia_base" int(0, 120000);
    g_ai_hold_position_inertia_random: i32 = 2000 => c"ai_hold_position_inertia_random" int(0, 120000);
    g_ai_grenade_throw_delay_base: i32 = 1000 => c"ai_grenade_throw_delay_base" int(0, 10000);
    g_ai_grenade_throw_delay_step: i32 = 500 => c"ai_grenade_throw_delay_step" int(0, 10000);
    g_ai_aim_inertia_time: u32 = 500 => c"ai_aim_inertia_time" int(0, 10000);
    g_ai_aim_queue_inertia_time: u32 = 300 => c"ai_aim_queue_inertia_time" int(0, 10000);
    g_ai_danger_ricochet_mult: f32 = 1.0 => c"ai_danger_ricochet_mult" float(0.0, 5.0);
    g_ai_danger_attack_sound_mult: f32 = 1.0 => c"ai_danger_attack_sound_mult" float(0.0, 5.0);
    g_ai_danger_entity_attacked_mult: f32 = 1.0 => c"ai_danger_entity_attacked_mult" float(0.0, 5.0);
    g_ai_danger_entity_death_mult: f32 = 1.0 => c"ai_danger_entity_death_mult" float(0.0, 5.0);
    g_ai_danger_corpse_mult: f32 = 1.0 => c"ai_danger_corpse_mult" float(0.0, 5.0);
    g_ai_danger_attacked_mult: f32 = 1.0 => c"ai_danger_attacked_mult" float(0.0, 5.0);
    g_ai_danger_grenade_mult: f32 = 1.0 => c"ai_danger_grenade_mult" float(0.0, 5.0);
    g_ai_danger_enemy_sound_mult: f32 = 1.0 => c"ai_danger_enemy_sound_mult" float(0.0, 5.0);
    g_ai_move_to_cover_run: i32 = 0 => c"ai_move_to_cover_run" int(0, 1);
    g_ai_enhanced_vision: i32 = 0 => c"ai_enhanced_vision" int(0, 1);
    g_ai_vision_speed_boost: f32 = 1.0 => c"ai_vision_speed_boost" float(0.1, 10.0);
    g_ai_reload_threshold: f32 = 0.5 => c"ai_reload_threshold" float(0.01, 1.0);
    g_ai_aim_fire_angle: f32 = PI_DIV_8 => c"ai_aim_fire_angle" float(0.0, PI);
    g_ai_fire_make_sense_interval: u32 = 10000 => c"ai_fire_make_sense_interval" int(0, 20000);
    g_ai_fire_range_extension: f32 = 2.5 => c"ai_fire_range_extension" float(0.0, 10.0);
    g_ai_fire_max_height_diff: f32 = 2.0 => c"ai_fire_max_height_diff" float(0.0, 8.0);
    g_ai_fire_min_dist: f32 = 2.5 => c"ai_fire_min_dist" float(0.0, 20.0);
    g_ai_cover_danger_radius: f32 = 3.0 => c"ai_cover_danger_radius" float(0.0, 15.0);
    g_ai_cover_danger_time: u32 = 120000 => c"ai_cover_danger_time" int(0, 300000);
    g_ai_cover_detour_radius: f32 = 5.0 => c"ai_cover_detour_radius" float(0.0, 15.0);
    g_ai_cover_detour_time: u32 = 120000 => c"ai_cover_detour_time" int(0, 300000);
    g_ai_cover_unknown_radius: f32 = 5.0 => c"ai_cover_unknown_radius" float(0.0, 15.0);
    g_ai_cover_unknown_time: u32 = 120000 => c"ai_cover_unknown_time" int(0, 300000);
    g_ai_close_move_distance: f32 = 1.5 => c"ai_close_move_distance" float(0.0, 6.0);
    g_ai_cover_search_near_radius: f32 = 10.0 => c"ai_cover_search_near_radius" float(1.0, 30.0);
    g_ai_cover_search_far_radius: f32 = 30.0 => c"ai_cover_search_far_radius" float(1.0, 80.0);
    g_ai_cover_pistol_max_dist: f32 = 10.0 => c"ai_cover_pistol_max_dist" float(3.0, 50.0);
    g_ai_cover_shotgun_max_dist: f32 = 5.0 => c"ai_cover_shotgun_max_dist" float(3.0, 20.0);
    g_ai_cover_sniper_min_dist: f32 = 20.0 => c"ai_cover_sniper_min_dist" float(0.0, 80.0);
    g_ai_cover_default_max_dist: f32 = 20.0 => c"ai_cover_default_max_dist" float(3.0, 50.0);
    g_ai_crouch_look_out_delta: u32 = 5000 => c"ai_crouch_look_out_delta" int(0, 12000);
    g_ai_wait_in_smart_cover_time: u32 = 30000 => c"ai_wait_in_smart_cover_time" int(0, 120000);

    ui_cursor_scale: f32 = 1.0 => c"ui_cursor_scale" float(0.1, 3.0);

    // Weapons and crosshairs
    g_nearwall: i32 = 1 => c"g_nearwall" int(0, 2);
    g_nearwall_trace: i32 = 0 => c"g_nearwall_trace" int(0, 1);
    g_auto_reload: i32 = 0 => c"g_auto_reload" int(0, 1);
    g_shotgun_finish_shell_on_cancel: i32 = 0 => c"g_shotgun_finish_shell_on_cancel" int(0, 1);
    psCrosshair_Flags: u32 = 0
        => c"g_crosshair_show_always" switch(CROSSHAIR_SHOW_ALWAYS)
        => c"g_crosshair_independent" switch(CROSSHAIR_INDEPENDENT);
    g_decouple_horz_recoil: i32 = 0 => c"g_decouple_horz_recoil" int(0, 1);
    g_launcher_dynamic_range_zoom: i32 = 1 => c"g_launcher_dynamic_range_zoom" int(0, 1);
    g_use_non_linear_inertia: i32 = 1 => c"g_use_non_linear_inertia" int(0, 1);
    g_clamp_actor_camera_collision: i32 = 0 => c"g_clamp_actor_camera_collision" int(0, 1);
    // How the camera is kept out of walls: as always, or as `physics/clear_view.rs` says, and what that goes by
    g_actor_camera_collision_mode: i32 = 0 => c"g_actor_camera_collision_mode" int(0, 2);
    g_cam_pushout_margin: f32 = 0.02 => c"g_cam_pushout_margin" float(0.0, 1.0);
    g_cam_pushout_recover_speed: f32 = 12.0 => c"g_cam_pushout_recover_speed" float(0.5, 50.0);
    g_cam_pushout_min_mass: f32 = 20.0 => c"g_cam_pushout_min_mass" float(0.0, 1000.0);
    g_cam_anchored_sweep_margin: f32 = 0.02 => c"g_cam_anchored_sweep_margin" float(0.0, 1.0);
    g_cam_anchored_sweep_recover_speed: f32 = 12.0 => c"g_cam_anchored_sweep_recover_speed" float(0.5, 50.0);
    g_cam_anchored_sweep_min_mass: f32 = 20.0 => c"g_cam_anchored_sweep_min_mass" float(0.0, 1000.0);
    recon_show_speed: f32 = 0.5 => c"g_recon_show_speed" float(0.0, 20.0);
    recon_hide_speed: f32 = 10.0 => c"g_recon_hide_speed" float(0.0, 20.0);
    recon_mindist: f32 = 2.0 => c"g_recon_mindist" float(0.0, 300.0);
    recon_maxdist: f32 = 50.0 => c"g_recon_maxdist" float(0.0, 300.0);
    recon_minspeed: f32 = 0.5 => c"g_recon_minspeed" float(0.1, 20.0);
    recon_maxspeed: f32 = 10.0 => c"g_recon_maxspeed" float(0.1, 20.0);

    // The rest
    string_table_error_msg: i32 = 0 => c"string_table_error_msg" int(0, 1);
    g_uCommonFlags: u32 = 1 => c"ai_use_torch_dynamic_lights" switch(1);
    g_console_sensitive: f32 = 0.15 => c"con_sensitive" float(0.01, 1.0);
    f_weapon_deterioration: f32 = 1.0 => c"wpn_degradation" float(0.1, 2.0);
    f_power_loss_bias: f32 = 0.25 => c"power_loss_bias" float(0.0, 1.0);
    f_power_loss_factor: f32 = 0.5 => c"power_loss_factor" float(0.1, 3.0);
    psActorSleepTime: i32 = 1 => c"g_sleep_time" int(1, 24);
    g_ai_use_old_vision: i32 = 0 => c"ai_use_old_vision" int(0, 1);
    g_ai_die_in_anomaly: i32 = 0 => c"ai_die_in_anomaly" int(0, 1);
    binoculars_dynamic_zoom_check: i32 = 0 => c"binoculars_dynamic_zoom_check" int(0, 1);
    pseudogiantCanDamageObjects: i32 = 1 => c"pseudogiant_can_damage_objects_on_stomp" int(0, 1);
    pseudogiantDodgeWhileFalling: i32 = 0 => c"pseudogiant_dodge_stomp_while_falling" int(0, 1);
    AllowAccelDuringLookOut: i32 = 0 => c"allow_accel_during_lookout" int(0, 1);
    npc_dont_drop_weapons_on_death: i32 = 0 => c"npc_dont_drop_weapons_on_death" int(0, 1);
    g_telekinetic_objects_include_corpses: i32 = 0 => c"telekinetic_objects_include_corpses" int(0, 1);
    g_npc_relaxed_idle_mode: i32 = 0 => c"npc_relaxed_idle_mode" int(0, 2);
    g_allow_weapon_control_inertion_factor: i32 = 0 => c"allow_weapon_control_inertion_factor" int(0, 1);
    g_allow_outfit_control_inertion_factor: i32 = 0 => c"allow_outfit_control_inertion_factor" int(0, 1);
    g_render_short_tracers: i32 = 1 => c"render_short_tracers" int(0, 1);
    g_fix_avelocity_spread: i32 = 0 => c"fix_avelocity_spread" int(0, 1);
    g_apply_pdm_to_ads: i32 = 0 => c"apply_pdm_to_ads" int(0, 1);
    g_smooth_ads_transition: i32 = 0 => c"smooth_ads_transition" int(0, 1);
    g_allow_silencer_hide_tracer: i32 = 0 => c"allow_silencer_hide_tracer" int(0, 1);
    g_aim_predict_time: f32 = 0.4 => c"ai_aim_predict_time" float(0.0, 10.0);
    g_head_bob_factor: f32 = 1.0 => c"head_bob_factor" float(0.0, 2.0);
    mt_UpdateWeaponSounds: i32 = 1 => c"mt_update_weapon_sounds" int(0, 1);
    mt_Scheduler: i32 = 1 => c"mt_scheduler" int(0, 1);
    mt_SchedulerRT: i32 = 0 => c"mt_schedulerRT" int(0, 1);
    mt_ph_commander: i32 = 0 => c"mt_level_call" int(0, 1);
    mt_calc_bones: i32 = 1 => c"mt_calc_bones" int(0, 1);
    mt_TaskManager: i32 = 0 => c"mt_task_manager" int(0, 1);
    mt_ui: i32 = 0 => c"mt_ui" int(0, 1);
    SchedulerBatchSize: i32 = 256 => c"scheduler_batch_size" int(32, 65536);
    SchedulerLog: i32 = 0 => c"scheduler_log" int(0, 1);
    spawn_antifreeze: i32 = 1 => c"spawn_antifreeze" int(0, 1); // new objects wait until a thread has loaded their models
    spawn_antifreeze_debug: i32 = 0 => c"spawn_antifreeze_debug" int(0, 1);
    IK_CALC_DIST: f32 = 100.0 => c"ik_calc_dist" float(50.0, 150.0);
    IK_CALC_SSA: f32 = 0.006 => c"ik_calc_ssa" float(0.001, 0.02);
    IK_ALWAYS_CALC_DIST: f32 = 20.0 => c"ik_always_calc_dist" float(10.0, 50.0);
    r_optimize_calculate_bones: i32 = 1 => c"r__optimize_calculate_bones" int(0, 1);
    r_optimize_torch: i32 = 1 => c"r__optimize_torch" int(0, 1);
    hud_frequent_updates: i32 = 1 => c"hud_frequent_updates" int(0, 1);
    progressiveStaminaCost: i32 = 0 => c"g_progressive_stamina_cost" int(0, 1);
    NPCsLookAtActor: i32 = 1 => c"g_npcs_look_at_actor" int(0, 1);
    NPCsLookAtActorMinDistance: f32 = 3.5 => c"g_npcs_look_at_actor_min_distance" float(1.0, 8.0);
    interruptFireOnAimToggle: i32 = 0 => c"g_interrupt_fire_on_aim_toggle" int(0, 1);
    RESTRICTION_REBUILD_SMOOTH_FRAMES: i32 = 20 => c"g_restriction_rebuild_frames" int(5, 60);
    fun_allowed: i32 = 0 => c"fun_allowed" int(0, 1);
    g_ai_aim_use_smooth_aim: i32 = 1 => c"ai_aim_use_smooth_aim" int(0, 1);
    g_ai_aim_min_speed: f32 = 0.24 => c"ai_aim_min_speed" float(0.0, 10.0 * PI); // PI_DIV_8 / 2 was tried
    g_ai_aim_min_angle: f32 = PI_DIV_8 / 2.0 => c"ai_aim_min_angle" float(0.0, 10.0 * PI);
    g_ai_aim_max_angle: f32 = PI_DIV_4 => c"ai_aim_max_angle" float(0.0, 10.0 * PI);
    discord_update_rate: f32 = 0.5 => c"discord_update_rate" float(0.5, 5.0);
    use_english_text_for_missing_translations: i32 = 1 => c"use_english_text_for_missing_translations" int(0, 1);

    // Death as the player sees it
    firstPersonDeath: i32 = 1 => c"first_person_death" int(0, 1);
    firstPersonDeathPositionSmoothing: i32 = 6 => c"first_person_death_position_smoothing" int(1, 30);
    firstPersonDeathDirectionSmoothing: i32 = 12 => c"first_person_death_direction_smoothing" int(1, 60);
    viewportNearOffset: f32 = 0.0 => c"first_person_death_near_plane_offset" float(-0.1, 0.5);
    firstPersonDeathHeadScale: f32 = 3.0 => c"first_person_death_head_scale" float(1.0, 10.0);

    // Map, mouse and saving
    g_legs_enabled: i32 = 0 => c"g_legs" int(0, 1);
    pda_map_zoom_in_to_mouse: i32 = 1 => c"pda_map_zoom_in_to_mouse" int(0, 1);
    pda_map_zoom_out_to_mouse: i32 = 1 => c"pda_map_zoom_out_to_mouse" int(0, 1);
    pda_show_map_labels: i32 = 1 => c"pda_show_map_labels" int(0, 1);
    mouseWheelChangeWeapon: i32 = 1 => c"mouse_wheel_change_weapon" int(0, 1);
    mouseWheelInvertChangeWeapons: i32 = 0 => c"mouse_wheel_invert_change_weapon" int(0, 1);
    mouseWheelInvertZoom: i32 = 0 => c"mouse_wheel_invert_zoom" int(0, 1);
    crash_save: i32 = 1 => c"crash_save" int(0, 1);
    crash_save_count: i32 = 10 => c"crash_save_count" int(0, 20);
    monsterStuckFix: i32 = 0 => c"monster_stuck_fix" int(0, 1);
    logTimestamps: i32 = 0 => c"log_timestamps" int(0, 1);
    f_Freelook_cam_limit: f32 = PI_DIV_2 => c"freelook_cam_limit" float(0.0, PI);
    MOUSEBUFFERSIZE: i32 = 1024 => c"mouse_buffer_size" int(64, 2048);
    KEYBOARDBUFFERSIZE: i32 = 128 => c"keyboard_buffer_size" int(64, 512);
    print_bone_warnings: i32 = 0 => c"print_bone_warnings" int(0, 1);
    print_ik_warnings: i32 = 0 => c"print_ik_warnings" int(0, 1);
    print_dltx_warnings: i32 = 0 => c"print_dltx_warnings" int(0, 1);
    alifeObjectHangingLampIgnoreMatchConfiguration: i32 = 0 => c"hanging_lamp_ignore_match_configuration" int(0, 1);
    duplicate_story_id_crash: i32 = 1 => c"duplicate_story_id_crash" int(0, 1);
    poltergeist_spawn_corpse_on_death: i32 = 1 => c"poltergeist_spawn_corpse_on_death" int(0, 1);
    useNewZoomDeltaAlgorithm: i32 = 0 => c"new_zoom_delta_algorithm" int(0, 1);
    streff: f32 = 0.0; // see DEVELOPER_COMMANDS in game_commands.rs
    zoomFlags: u32 = SDS_ZOOM | SDS_SPEED | SDS
        => c"new_zoom_enable" switch(NEW_ZOOM)
        => c"sds_zoom_enable" switch(SDS_ZOOM)
        => c"sds_speed_enable" switch(SDS_SPEED)
        => c"sds_enable" switch(SDS);
    n_zoom_step_count: f32 = 3.0 => c"zoom_step_count" float(1.0, 10.0);
    useSeparateUBGLKeybind: i32 = 1 => c"use_separate_ubgl_keybind" int(0, 1);
    g_aimmode_remember: i32 = 1 => c"aimmode_remember" int(0, 1);
    g_freelook_while_reloading: i32 = 1 => c"freelook_while_reloading" int(0, 1);
    drawPickupItemNames: i32 = 1 => c"g_draw_pickup_item_names" int(0, 1);
    showActorBody: i32 = 0 => c"show_actor_body" int(0, 2);
    disableActorBodyRotationDelay: i32 = 1 => c"disable_actor_body_rotation_delay" int(0, 1);

    // Set by commands that do more, and by those of MORE
    g_SingleGameDifficulty: u32 = 1;
    phIterations: i32 = 18;
    dltx_use_cache: i32 = 1;
    movement_manager_move_along_path_query_pos_threshold: f32 = 0.25;
    movement_manager_move_along_path_query_pos_threshold_sqr: f32 = 0.25 * 0.25;
    demo_camera_position: [f32; 3] = [0.0; 3];
    demo_camera_direction: [f32; 3] = [0.0; 3];
    death_direction: [f32; 3] = [0.0; 3];
    death_position: [f32; 3] = [0.0; 3];
    offsetH: f32 = 0.0;
    offsetP: f32 = 0.0;
    offsetB: f32 = 0.0;
    offsetX: f32 = 0.0;
    offsetY: f32 = 0.0;
    offsetZ: f32 = 0.0;
    g_dead_body_collision: u32 = 1 => c"g_dead_body_collision" choice(&DEAD_BODIES);
    g_quick_use_slots: [[u8; 32]; 4] = [[0; 32]; 4];
    g_crosshair_camera_far: Crosshair = shown::first(shown::SHOWS | shown::NAMES, c"ui\\cursor_dot", 1.0, 25.0);
    g_crosshair_camera_near: Crosshair = shown::first(shown::PICTURE, c"ui\\cursor_cross", 16.0, 0.0);
    g_crosshair_weapon_far: Crosshair = shown::first(shown::SHOWS | shown::NAMES, c"ui\\cursor_plus", 1.0, 25.0);
    g_crosshair_weapon_near: Crosshair = shown::first(shown::NAMES | shown::PICTURE, c"ui\\cursor_cross", 16.0, 0.0);
    g_crosshair_device_far: Crosshair = shown::first(shown::NAMES, c"ui\\cursor_plus", 1.0, 25.0);
    g_crosshair_device_near: Crosshair = shown::first(shown::NAMES | shown::PICTURE, c"ui\\cursor_cross", 16.0, 0.0);
}

static DEAD_BODIES: [Choice; 4] = choices([(c"full", 2), (c"actor_only", 1), (c"off", 0)]);
/// What C++ asks for the names of
#[cfg_attr(windows, unsafe(no_mangle))]
#[allow(non_upper_case_globals)]
pub static difficulty_type_token: [Choice; 5] = choices([(c"gd_novice", 0), (c"gd_stalker", 1), (c"gd_veteran", 2), (c"gd_master", 3)]);

/// What is in the quick slot
const fn slot(name: &'static std::ffi::CStr, i: usize) -> Command {
    Command::new(name, unsafe { g_quick_use_slots.as_ptr().cast::<[u8; 32]>().add(i) }.cast(), Takes::Text(32))
}

/// Commands for values of other tables and for parts of values
pub static MORE: &[Command] = &[
    psDeviceFlags2.switch(c"weapon_sway", rsAimSway),
    psDeviceFlags2.switch(c"blend_move_anims", rsBlendMoveAnims),
    psDeviceFlags2.switch(c"keypress_on_start", rsKeypress),
    psDeviceFlags2.switch(c"cl_cod_pickup_mode", rsCODPickup),
    psDeviceFlags2.switch(c"g_feel_grenade", rsFeelGrenade),
    psDeviceFlags2.switch(c"g_always_active", rsAlwaysActive),
    slot(c"slot_0", 0),
    slot(c"slot_1", 1),
    slot(c"slot_2", 2),
    slot(c"slot_3", 3),
];

/// Some commands of one crosshair: `crosshair!(value "name": part "end" takes; ...)`
macro_rules! crosshair {
    ($value:ident $name:literal: $($part:ident $end:literal $takes:expr;)*) => {
        &[$(Command::new(
            const {
                match std::ffi::CStr::from_bytes_with_nul(concat!("g_crosshair_", $name, $end, "\0").as_bytes()) {
                    Ok(name) => name,
                    Err(_) => panic!(),
                }
            },
            unsafe { &raw mut (*$value.as_ptr()).$part }.cast(),
            $takes,
        )),*]
    };
}
macro_rules! every {
    ($value:ident $name:literal) => {
        crosshair!($value $name:
            flags "" Takes::Switch(shown::SHOWS);
            flags "_recon" Takes::Switch(shown::NAMES);
            most_name_opacity "_recon_max_opacity" Takes::Float([0.0], [1.0]);
            flags "_use_shader" Takes::Switch(shown::PICTURE);
            shader "_shader" Takes::Text(32);
            texture "_texture" Takes::Text(32);
            size "_size" Takes::Float([1.0], [64.0]);
            depth "_depth" Takes::Float([0.0], [300.0]);
            color "_color" Takes::Color;
        )
    };
}
macro_rules! follows {
    ($value:ident $name:literal) => {
        crosshair!($value $name:
            flags "_distance_lerp" Takes::Switch(shown::FOLLOWS_SLOWLY);
            follow_rate "_distance_lerp_rate" Takes::Float([1.0], [100.0]);
        )
    };
}
macro_rules! can_be_hidden {
    ($value:ident $name:literal) => {
        crosshair!($value $name:
            hidden_opacity "_occluded_opacity" Takes::Float([0.0], [1.0]);
            fade_rate "_occlusion_fade_rate" Takes::Float([1.0], [100.0]);
        )
    };
}
macro_rules! line {
    ($value:ident $name:literal) => {
        crosshair!($value $name: flags "_line" Takes::Switch(shown::LINE);)
    };
}
pub static CROSSHAIRS: &[&[Command]] = &[
    every!(g_crosshair_camera_near "camera_near"),
    follows!(g_crosshair_camera_near "camera_near"),
    every!(g_crosshair_camera_far "camera_far"),
    every!(g_crosshair_weapon_near "weapon_near"),
    follows!(g_crosshair_weapon_near "weapon_near"),
    can_be_hidden!(g_crosshair_weapon_near "weapon_near"),
    line!(g_crosshair_weapon_near "weapon_near"),
    every!(g_crosshair_weapon_far "weapon_far"),
    line!(g_crosshair_weapon_far "weapon_far"),
    every!(g_crosshair_device_near "device_near"),
    follows!(g_crosshair_device_near "device_near"),
    can_be_hidden!(g_crosshair_device_near "device_near"),
    line!(g_crosshair_device_near "device_near"),
    every!(g_crosshair_device_far "device_far"),
    line!(g_crosshair_device_far "device_far"),
];

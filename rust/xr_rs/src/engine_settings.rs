//! What the player can set of the main engine and of the sound: the values as the game starts, and the console commands
//! that set them. Was in `CCC_Register` in `src/xrEngine/xr_ioc_cmd.cpp` and all over `src/xrEngine` and `src/xrSound`. C++
//! knows the values by the same names. Commands that do more than setting a value: `engine_commands.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::graphics::settings::psDeviceFlags2;
use crate::text_and_console::settings::{Command, settings};
use flags::*;

/// C++ checks them, in `xr_ioc_cmd.cpp`.
#[allow(non_upper_case_globals)]
pub mod flags {
    pub const rsFullscreen: u32 = 1 << 0;
    pub const rsClearBB: u32 = 1 << 1;
    pub const rsVSync: u32 = 1 << 2;
    pub const rsStatistic: u32 = 1 << 5;
    pub const rsDetails: u32 = 1 << 6;
    pub const rsRefresh60hz: u32 = 1 << 7;
    pub const rsConstantFPS: u32 = 1 << 8;
    pub const rsDrawStatic: u32 = 1 << 9;
    pub const rsDrawDynamic: u32 = 1 << 10;
    /// All objects take part in every frame.
    pub const rsDisableObjectsAsCrows: u32 = 1 << 11;
    pub const mtSound: u32 = 1 << 14;
    pub const mtPhysics: u32 = 1 << 15;
    pub const mtNetwork: u32 = 1 << 16;
    pub const mtParticles: u32 = 1 << 17;
    pub const rsCameraPos: u32 = 1 << 18;
    pub const rsR2: u32 = 1 << 19;
    pub const rsR3: u32 = 1 << 20;
    pub const rsR4: u32 = 1 << 21;
    pub const rsDrawPortals: u32 = 1 << 22;
    pub const rsDBGDrawPHShapes: u32 = 1 << 14;
    pub const rsDBGDrawPHBones: u32 = 1 << 15;
    pub const rsDBGDrawVisBoxes: u32 = 1 << 16;
    pub const rsDBGDrawAttCForms: u32 = 1 << 17;
    pub const ss_Hardware: u32 = 1 << 1;
    pub const ss_EFX: u32 = 1 << 2;
}

settings! {
    COMMANDS;
    // General
    dump_cvar_enable: i32 = 1 => c"dump_cvar_enable" int(0, 1);
    psDeviceFlags: u32 = rsR4 | rsFullscreen | rsDetails | mtPhysics | mtSound | mtNetwork | rsDrawStatic | rsDrawDynamic | mtParticles
        => c"mt_particles" switch(mtParticles)
        => c"rs_render_portals" switch(rsDrawPortals)
        => c"rs_v_sync" switch(rsVSync)
        => c"rs_stats" switch(rsStatistic)
        => c"rs_cam_pos" switch(rsCameraPos)
        => c"rs_refresh_60hz" switch(rsRefresh60hz);

    // The game
    hit_modifier: f32 = 1.0 => c"g_hit_pwr_modif" float(0.5, 3.0);
    g_dispersion_base: f32 = 1.0 => c"g_dispersion_base" float(0.0, 5.0);
    g_dispersion_factor: f32 = 1.0 => c"g_dispersion_factor" float(0.1, 10.0);
    g_ai_unlimited_ammo: i32 = 1 => c"g_ai_unlimited_ammo" int(0, 1);

    // The picture
    r_wallmarks_static: i32 = 1 => c"r_wallmarks_static" int(0, 1);
    r_wallmarks_dynamic: i32 = 1 => c"r_wallmarks_dynamic" int(0, 1);
    r_wallmarks_ssa_k: f32 = 0.5 => c"r_wallmarks_ssa_k" float(0.25, 10.0);
    ps_r2_sun_shafts_min: f32 = 0.0 => c"r2_sunshafts_min" float(0.0, 0.5);
    ps_r2_sun_shafts_value: f32 = 1.0 => c"r2_sunshafts_value" float(0.5, 2.0);
    psVisDistance: f32 = 1.0 => c"rs_vis_distance" float(0.4, 1.5);
    psTextureLOD: i32 = 1 => c"texture_lod" int(0, 4);
    psLoadingScreenEarly: i32 = 0 => c"g_loading_screen_early" int(0, 1);

    // Sound
    psSoundVEffects: f32 = 1.0 => c"snd_volume_eff" float(0.0, 1.0);
    psSoundVMusic: f32 = 1.0 => c"snd_volume_music" float(0.0, 1.0);
    psSoundFlags: u32 = ss_Hardware | ss_EFX
        => c"snd_acceleration" switch(ss_Hardware)
        => c"snd_efx" switch(ss_EFX);
    snd_efx_environment_change_time: f32 = 1.66 => c"snd_efx_environment_change_time" float(0.0, 3.0);
    psSoundTargets: i32 = 1024 => c"snd_targets" int(32, 1024);
    psSoundCacheSizeMB: i32 = 256 => c"snd_cache_size" int(8, 256);
    snd_distance_based_delay_power: f32 = 1.0 => c"snd_distance_based_delay_power" float(0.0, 2.0);
    snd_distance_based_delay_min_distance: f32 = 50.0 => c"snd_distance_based_delay_min_distance" float(15.0, 100.0);
    snd_pitch_variation_power: f32 = 0.0 => c"snd_pitch_variation_power" float(0.0, 4.0);
    snd_doppler_power: f32 = 1.8 => c"snd_doppler_power" float(0.0, 5.0);

    // Echoes in place of those of the level
    reverb_overwrite: i32 = 0 => c"snd_efx_reverb_overwrite" int(0, 1);
    psReverbDensity: f32 = 1.0 => c"snd_efx_reverb_overwrite_density" float(0.0, 1.0);
    psReverbDiffusion: f32 = 1.0 => c"snd_efx_reverb_overwrite_diffusion" float(0.0, 1.0);
    psReverbGain: f32 = 0.32 => c"snd_efx_reverb_overwrite_gain" float(0.0, 1.0);
    psReverbGainHF: f32 = 0.89 => c"snd_efx_reverb_overwrite_gain_hf" float(0.0, 1.0);
    psReverbGainLF: f32 = 1.0 => c"snd_efx_reverb_overwrite_gain_lf" float(0.0, 1.0);
    psReverbDecayTime: f32 = 1.49 => c"snd_efx_reverb_overwrite_decay_time" float(0.1, 20.0);
    psReverbDecayHFRatio: f32 = 0.83 => c"snd_efx_reverb_overwrite_decay_hf_ratio" float(0.1, 20.0);
    psReverbDecayLFRatio: f32 = 1.0 => c"snd_efx_reverb_overwrite_decay_lf_ratio" float(0.1, 20.0);
    psReverbReflectionsGain: f32 = 0.05 => c"snd_efx_reverb_overwrite_reflections_gain" float(0.0, 3.16);
    psReverbReflectionsDelay: f32 = 0.007 => c"snd_efx_reverb_overwrite_reflections_delay" float(0.0, 0.3);
    psReverbLateReverbGain: f32 = 1.26 => c"snd_efx_reverb_overwrite_late_reverb_gain" float(0.0, 10.0);
    psReverbLateReverbDelay: f32 = 0.011 => c"snd_efx_reverb_overwrite_late_reverb_delay" float(0.0, 0.1);
    psReverbEchoTime: f32 = 0.25 => c"snd_efx_reverb_overwrite_echo_time" float(0.075, 0.25);
    psReverbEchoDepth: f32 = 0.0 => c"snd_efx_reverb_overwrite_echo_depth" float(0.0, 1.0);
    psReverbModulationTime: f32 = 0.25 => c"snd_efx_reverb_overwrite_modulation_time" float(0.04, 4.0);
    psReverbModulationDepth: f32 = 0.0 => c"snd_efx_reverb_overwrite_modulation_depth" float(0.0, 1.0);
    psReverbAirAbsorptionGainHF: f32 = 0.994 => c"snd_efx_reverb_overwrite_air_absorption_gain_hf" float(0.892, 1.0);
    psReverbHFReference: f32 = 5000.0 => c"snd_efx_reverb_overwrite_hf_reference" float(1000.0, 20000.0);
    psReverbLFReference: f32 = 250.0 => c"snd_efx_reverb_overwrite_lf_reference" float(20.0, 1000.0);
    psReverbRoomRolloffFactor: f32 = 0.0 => c"snd_efx_reverb_overwrite_room_rolloff_factor" float(0.0, 10.0);
    psReverbDecayHFLimit: i32 = 1 => c"snd_efx_reverb_overwrite_decay_hf_limit" int(0, 1);

    // Mouse and camera
    psMouseInvert: u32 = 0 => c"mouse_invert" switch(1);
    psMouseSens: f32 = 0.12 => c"mouse_sens" float(0.001, 0.6);
    psMouseSensVerticalK: f32 = 1.0 => c"mouse_sens_vertical" float(0.1, 3.0);
    psCamInert: f32 = 0.0 => c"cam_inert" float(0.0, 1.0);
    psCamSlideInert: f32 = 0.25 => c"cam_slide_inert" float(0.0, 1.0);

    // More of the picture, and scopes
    ps_framelimiter: i32 = 0 => c"r__framelimit" int(0, 500);
    g_AimLookFactor: f32 = 1.0 => c"mouse_sens_aim" float(0.01, 5.0);
    g_freelook_z_offset: f32 = 0.0; // see DEBUG_COMMANDS in engine_commands.rs
    g_ironsights_factor: f32 = 1.25 => c"g_ironsights_zoom_factor" float(1.0, 2.0);
    ssfx_wetness_multiplier: [f32; 3] = [1.0, 0.3, 0.0] => c"ssfx_wetness_multiplier" three([0.1, 0.1, 0.0], [20.0, 20.0, 0.0]);
    scope_outerblur: f32 = 1.0 => c"scope_blur_outer" float(0.0, 1.0);
    scope_innerblur: f32 = 0.1 => c"scope_blur_inner" float(0.0, 1.0);
    scope_brightness: f32 = 1.0 => c"scope_brightness" float(0.0, 1.0);
    scope_fog_interp: f32 = 0.15 => c"scope_fog_interp" float(0.0, 1.0);
    scope_fog_travel: f32 = 0.25 => c"scope_fog_travel" float(0.0, 5.0);
    scope_fog_attack: f32 = 0.66 => c"scope_fog_swayAim" float(-999.0, 999.0);
    scope_fog_mattack: f32 = 0.25 => c"scope_fog_swayMove" float(-999.0, 999.0);
    scope_ca: f32 = 0.003 => c"scope_ca" float(0.0, 1.0);
    scope_radius: f32 = 0.0 => c"scope_radius" float(0.0, 2.0);
    scope_fog_radius: f32 = 1.25 => c"scope_fog_radius" float(0.0, 1000.0);
    scope_fog_sharp: f32 = 4.0 => c"scope_fog_sharp" float(0.0, 1000.0);
    scope_2dtexactive: i32 = 0 => c"scope_2dtexactive" int(0, 999);

    // Set by commands that do more
    psHUD_FOV: f32 = 0.45; // follows psHUD_FOV_def
    psCamAttachedFOV: f32 = 83.0;
    g_screenmode: u32 = 1;
    psCurrentVidMode: [u32; 2] = [0; 2];
    renderer_value: u32 = 0;
    // As `renderer` sets them, for a user.ltx without that line. X-Ray started with those of a renderer that is gone.
    r2_sun_static: i32 = 0;
    r2_advanced_pp: i32 = 1; // post process and effects
    ps_gamma: f32 = 1.0;
    ps_brightness: f32 = 1.0;
    ps_contrast: f32 = 1.0;
    snd_doppler_smoothing: i32 = 15;
    snd_doppler_alpha: f32 = doppler_alpha(15);
    psSoundOcclusionScale: f32 = 0.5; // from the config of the game
    scope_scrollpower: f32 = 0.66;
    g_crosshair_color: u32 = 0xffff_ffff => c"g_crosshair_color" color();
}

/// How much of a new speed counts, of as many of them
pub const fn doppler_alpha(steps: i32) -> f32 {
    2.0 / (steps + 1) as f32
}

/// Commands for values of other tables
pub static MORE: &[Command] = &[
    psDeviceFlags2.switch(c"dbg_ph_shapes", rsDBGDrawPHShapes),
    psDeviceFlags2.switch(c"dbg_ph_bones", rsDBGDrawPHBones),
    psDeviceFlags2.switch(c"dbg_vis_boxes", rsDBGDrawVisBoxes),
    psDeviceFlags2.switch(c"dbg_attachment_cforms", rsDBGDrawAttCForms),
];

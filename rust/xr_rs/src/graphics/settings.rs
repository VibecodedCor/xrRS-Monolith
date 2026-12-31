//! What the player can set of the renderer, and what else its parts keep there: the values as the game starts, and the
//! console commands that set them. Was a list of variables and `xrRender_initconsole` in
//! `src/Layers/xrRender/xrRender_console.cpp`. C++ that reads one declares it by the same name.
//! Commands that do more than setting a value: `commands.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::text_and_console::settings::{choices, settings, Choice};
use flags::*;

/// The header checks them.
#[allow(non_upper_case_globals)]
pub(super) mod flags {
    pub const R1FLAG_DLIGHTS: u32 = 1 << 0;
    pub const R1FLAG_DETAIL_TEXTURES: u32 = 1 << 23;
    pub const R2FLAG_SUN: u32 = 1 << 0;
    pub const R2FLAG_SUN_FOCUS: u32 = 1 << 1;
    pub const R2FLAG_SUN_TSM: u32 = 1 << 2;
    pub const R2FLAG_SUN_DETAILS: u32 = 1 << 3;
    pub const R2FLAG_TONEMAP: u32 = 1 << 4;
    pub const R2FLAG_AA: u32 = 1 << 5;
    pub const R2FLAG_GI: u32 = 1 << 6;
    pub const R2FLAG_FASTBLOOM: u32 = 1 << 7;
    pub const R2FLAG_ZFILL: u32 = 1 << 9;
    pub const R2FLAG_R1LIGHTS: u32 = 1 << 10;
    pub const R2FLAG_EXP_SPLIT_SCENE: u32 = 1 << 12;
    pub const R2FLAG_EXP_DONT_TEST_UNSHADOWED: u32 = 1 << 13;
    pub const R2FLAG_EXP_DONT_TEST_SHADOWED: u32 = 1 << 14;
    pub const R2FLAG_USE_NVSTENCIL: u32 = 1 << 16;
    pub const R2FLAG_EXP_MT_CALC: u32 = 1 << 17;
    pub const R2FLAG_SOFT_WATER: u32 = 1 << 18;
    pub const R2FLAG_SOFT_PARTICLES: u32 = 1 << 19;
    pub const R2FLAG_VOLUMETRIC_LIGHTS: u32 = 1 << 20;
    pub const R2FLAG_STEEP_PARALLAX: u32 = 1 << 21;
    pub const R2FLAG_DOF: u32 = 1 << 22;
    pub const R2FLAG_DETAIL_BUMP: u32 = 1 << 24;
    pub const R2FLAG_TERRAIN_PREPASS: u32 = 1 << 29;
    pub const R2FLAG_LIGHTS_DETAILS: u32 = 1 << 31;
    pub const R2FLAGEXT_SSAO_BLUR: u32 = 1 << 0;
    pub const R2FLAGEXT_SSAO_OPT_DATA: u32 = 1 << 1;
    pub const R2FLAGEXT_SSAO_HALF_DATA: u32 = 1 << 2;
    pub const R2FLAGEXT_SSAO_HBAO: u32 = 1 << 3;
    pub const R2FLAGEXT_SSAO_HDAO: u32 = 1 << 4;
    pub const R2FLAGEXT_ENABLE_TESSELLATION: u32 = 1 << 5;
    pub const R2FLAGEXT_WIREFRAME: u32 = 1 << 6;
    pub const R2FLAGEXT_SUN_ZCULLING: u32 = 1 << 8;
    pub const R2FLAGEXT_SUN_OLD: u32 = 1 << 9;
    pub const R2FLAGEXT_FAST_DETAILS_UPDATE: u32 = 1 << 10;
    pub const R2_AN_FLAG_WATER_REFLECTIONS: u32 = 1 << 0;
    pub const R2_AN_FLAG_MBLUR: u32 = 1 << 1;
    pub const R2_AN_FLAG_FLARES: u32 = 1 << 2;
    pub const R3FLAG_DYN_WET_SURF: u32 = 1 << 25;
    pub const R3FLAG_VOLUMETRIC_SMOKE: u32 = 1 << 26;
    pub const R3FLAG_USE_DX10_1: u32 = 1 << 30;
    pub const RFLAG_ACTOR_SHADOW: u32 = 1 << 0;
    pub const RFLAG_NO_RAM_TEXTURES: u32 = 1 << 0;
    pub const RFLAG_HOM_DYNAMIC: u32 = 1 << 1;
    pub const rsClearModels: u32 = 1 << 0;
    pub const rsPrecompiledShaders: u32 = 1 << 1;
    pub const rsGrassShadow: u32 = 1 << 2;
    pub const rsNoScale: u32 = 1 << 3;
    pub const rsDiscord: u32 = 1 << 5;
    pub const rsKeypress: u32 = 1 << 6;
    pub const rsOptShadowGeom: u32 = 1 << 9;
    pub const rsClearAllResources: u32 = 1 << 13;
}

static SUN_SHAFTS: [Choice; 4] = choices([(c"st_opt_low", 1), (c"st_opt_medium", 2), (c"st_opt_high", 3)]);
static SHAFTS_MODE: [Choice; 5] = choices([(c"off", 0), (c"volumetric", 1), (c"screen_space", 2), (c"combined", 3)]);
static SMAA: [Choice; 6] = choices([(c"off", 0), (c"low", 1), (c"medium", 2), (c"high", 3), (c"ultra", 4)]);
static SSAO: [Choice; 6] = choices([(c"st_opt_off", 0), (c"st_opt_low", 1), (c"st_opt_medium", 2), (c"st_opt_high", 3), (c"st_opt_ultra", 4)]);
static SUN_QUALITY: [Choice; 6] = choices([(c"st_opt_low", 0), (c"st_opt_medium", 1), (c"st_opt_high", 2), (c"st_opt_ultra", 3), (c"st_opt_extreme", 4)]);
static MSAA: [Choice; 5] = choices([(c"st_opt_off", 0), (c"2x", 1), (c"4x", 2), (c"8x", 3)]);
static MSAA_PLANTS: [Choice; 4] = choices([(c"st_opt_off", 0), (c"st_opt_atest_msaa_dx10_0", 1), (c"st_opt_atest_msaa_dx10_1", 2)]);
static MIN_MAX: [Choice; 5] = choices([(c"off", 0), (c"on", 1), (c"auto", 2), (c"autodetect", 3)]);
static SCREENSHOT: [Choice; 4] = choices([(c"jpg", 0), (c"png", 1), (c"tga", 2)]);
static ICONS_MSAA: [Choice; 4] = choices([(c"st_opt_off", 0), (c"2x", 1), (c"4x", 2)]);

settings! {
    /// For `xrRender_initconsole`
    COMMANDS;
    ps_Preset: u32 = 2;
    ps_r_ssao_mode: u32 = 2;
    ps_r_sun_shafts: u32 = 2 => c"r2_sunshafts_quality" choice(&SUN_SHAFTS);
    ps_sunshafts_mode: u32 = 2 => c"r2_sunshafts_mode" choice(&SHAFTS_MODE);
    ps_smaa_quality: u32 = 3 => c"r2_smaa" choice(&SMAA);
    ps_r_ssao: u32 = 3 => c"r2_ssao" choice(&SSAO);
    ps_r_sun_quality: u32 = 1 => c"r2_sun_quality" choice(&SUN_QUALITY); // =	0;
    ps_r3_msaa: u32 = 0 => c"r3_msaa" choice(&MSAA); // =	0;
    ps_r3_msaa_atest: u32 = 0 => c"r3_msaa_alphatest" choice(&MSAA_PLANTS); // =	0;
    ps_r3_minmax_sm: u32 = 3 => c"r3_minmax_sm" choice(&MIN_MAX); // =	0;
    ps_r_screenshot_token: u32 = 0 => c"r_screenshot_mode" choice(&SCREENSHOT);
    ps_r_dlsspreset_token: u32 = 0;
    ps_r_upscaler_token: u32 = 0;
    ps_r_nvreflex_token: u32 = 0;
    ps_r_upscaler_qual_token: u32 = 0;
    ps_r__common_flags: u32 = RFLAG_NO_RAM_TEXTURES
        => c"r__no_ram_textures" switch(RFLAG_NO_RAM_TEXTURES)
        => c"r__hom_dynamic" switch(RFLAG_HOM_DYNAMIC); // All renders
    ps_r__Detail_l_ambient: f32 = 0.9;
    ps_r__Detail_l_aniso: f32 = 0.25;
    ps_r__Detail_density: f32 = 0.3;
    ps_r__Detail_height: f32 = 1.0;
    ps_r__Tree_w_rot: f32 = 10.0;
    ps_r__Tree_w_speed: f32 = 1.0;
    ps_r__Tree_w_amp: f32 = 0.005;
    ps_r__Tree_Wave: [f32; 3] = [0.1, 0.01, 0.11];
    ps_r__Tree_SBC: f32 = 1.5; // scale bias correct
    ps_r__WallmarkTTL: f32 = 50.0 => c"r__wallmark_ttl" float(1.0, 600.0);
    ps_r__WallmarkSHIFT: f32 = 0.0001;
    ps_r__WallmarkSHIFT_V: f32 = 0.0001;
    ps_r__GLOD_ssa_start: f32 = 256.0;
    ps_r__GLOD_ssa_end: f32 = 64.0;
    ps_r__LOD: f32 = 0.75 => c"r__geometry_lod" float(0.1, 2.5);
    ps_r__ssaDISCARD: f32 = 7.0 => c"r__ssa_discard" float(0.0, 50.0);
    ps_r__ssaDISCARD_exp: f32 = 0.5 => c"r__ssa_discard_exp" float(0.1, 3.0); // demonized
    ps_r__ssaDISCARD_fade_k: f32 = 4.0 => c"r__ssa_discard_fade_k" float(1.0, 4.0); // demonized
    ps_r__ssaDONTSORT: f32 = 32.0;
    ps_r__ssaHZBvsTEX: f32 = 96.0;
    ps_r__tf_Anisotropic: i32 = 8;
    ps_r__tf_Mipbias: f32 = 0.0;
    ps_r1_ssaLOD_A: f32 = 64.0 => c"r1_ssa_lod_a" float(16.0, 96.0);
    ps_r1_ssaLOD_B: f32 = 48.0 => c"r1_ssa_lod_b" float(16.0, 64.0);
    ps_r1_flags: u32 = R1FLAG_DLIGHTS => c"r1_dlights" switch(R1FLAG_DLIGHTS);
    ps_r1_lmodel_lerp: f32 = 0.1 => c"r1_lmodel_lerp" float(0.0, 0.333);
    ps_r1_dlights_clip: f32 = 40.0 => c"r1_dlights_clip" float(10.0, 150.0);
    ps_r1_pps_u: f32 = 0.0 => c"r1_pps_u" float(-1.0, 1.0);
    ps_r1_pps_v: f32 = 0.0 => c"r1_pps_v" float(-1.0, 1.0);
    ps_r1_GlowsPerFrame: i32 = 16 => c"r1_glows_per_frame" int(2, 32);
    ps_r1_fog_luminance: f32 = 1.1 => c"r1_fog_luminance" float(0.2, 5.0);
    ps_r1_SoftwareSkinning: i32 = 0 => c"r1_software_skinning" int(0, 2);
    ps_r2_ssaLOD_A: f32 = 64.0 => c"r2_ssa_lod_a" float(16.0, 96.0);
    ps_r2_ssaLOD_B: f32 = 48.0 => c"r2_ssa_lod_b" float(32.0, 96.0);
    ps_r2_particle_dt: i32 = 0 => c"r_particles_real_dt" int(0, 1);
    ps_r2_ls_flags: u32 = R2FLAG_SUN | R2FLAG_EXP_DONT_TEST_UNSHADOWED | R2FLAG_USE_NVSTENCIL | R2FLAG_EXP_SPLIT_SCENE | R2FLAG_EXP_MT_CALC | R3FLAG_DYN_WET_SURF | R3FLAG_VOLUMETRIC_SMOKE | R2FLAG_DETAIL_BUMP | R2FLAG_SOFT_PARTICLES | R2FLAG_SOFT_WATER | R2FLAG_STEEP_PARALLAX | R2FLAG_SUN_FOCUS | R2FLAG_SUN_TSM | R2FLAG_TONEMAP | R2FLAG_VOLUMETRIC_LIGHTS
        => c"r1_detail_textures" switch(R1FLAG_DETAIL_TEXTURES)
        => c"r2_tonemap" switch(R2FLAG_TONEMAP)
        => c"r2_ls_bloom_fast" switch(R2FLAG_FASTBLOOM)
        => c"r2_zfill" switch(R2FLAG_ZFILL)
        => c"r2_allow_r1_lights" switch(R2FLAG_R1LIGHTS)
        => c"r2_mt" switch(R2FLAG_EXP_MT_CALC)
        => c"r2_sun" switch(R2FLAG_SUN)
        => c"r2_sun_details" switch(R2FLAG_SUN_DETAILS)
        => c"r2_lights_details" switch(R2FLAG_LIGHTS_DETAILS)
        => c"r2_sun_focus" switch(R2FLAG_SUN_FOCUS)
        => c"r2_exp_donttest_shad" switch(R2FLAG_EXP_DONT_TEST_SHADOWED)
        => c"r2_sun_tsm" switch(R2FLAG_SUN_TSM)
        => c"r2_aa" switch(R2FLAG_AA)
        => c"r2_terrain_z_prepass" switch(R2FLAG_TERRAIN_PREPASS)
        => c"r2_gi" switch(R2FLAG_GI)
        => c"r2_dof_enable" switch(R2FLAG_DOF)
        => c"r2_volumetric_lights" switch(R2FLAG_VOLUMETRIC_LIGHTS)
        => c"r2_steep_parallax" switch(R2FLAG_STEEP_PARALLAX)
        => c"r2_detail_bump" switch(R2FLAG_DETAIL_BUMP)
        => c"r2_soft_water" switch(R2FLAG_SOFT_WATER)
        => c"r2_soft_particles" switch(R2FLAG_SOFT_PARTICLES)
        => c"r3_use_dx10_1" switch(R3FLAG_USE_DX10_1)
        => c"r3_dynamic_wet_surfaces" switch(R3FLAG_DYN_WET_SURF)
        => c"r3_volumetric_smoke" switch(R3FLAG_VOLUMETRIC_SMOKE);
    ps_r2_ls_flags_ext: u32 = R2FLAGEXT_SSAO_HALF_DATA | R2FLAGEXT_ENABLE_TESSELLATION
        => c"r2_shadow_cascede_old" switch(R2FLAGEXT_SUN_OLD)
        => c"r__fast_details_update" switch(R2FLAGEXT_FAST_DETAILS_UPDATE)
        => c"r2_ssao_blur" switch(R2FLAGEXT_SSAO_BLUR)
        => c"r2_ssao_opt_data" switch(R2FLAGEXT_SSAO_OPT_DATA)
        => c"r2_ssao_half_data" switch(R2FLAGEXT_SSAO_HALF_DATA)
        => c"r2_ssao_hbao" switch(R2FLAGEXT_SSAO_HBAO)
        => c"r2_ssao_hdao" switch(R2FLAGEXT_SSAO_HDAO)
        => c"r4_enable_tessellation" switch(R2FLAGEXT_ENABLE_TESSELLATION)
        => c"r4_wireframe" switch(R2FLAGEXT_WIREFRAME);
    ps_r2_anomaly_flags: u32 = R2_AN_FLAG_WATER_REFLECTIONS | R2_AN_FLAG_MBLUR | R2_AN_FLAG_FLARES
        => c"r2_water_reflections" switch(R2_AN_FLAG_WATER_REFLECTIONS)
        => c"r2_mblur_enabled" switch(R2_AN_FLAG_MBLUR)
        => c"r__lens_flares" switch(R2_AN_FLAG_FLARES);
    ps_r2_df_parallax_h: f32 = 0.02 => c"r2_parallax_h" float(0.0, 0.5);
    ps_r2_df_parallax_range: f32 = 75.0;
    ps_r2_tonemap_middlegray: f32 = 1.0 => c"r2_tonemap_middlegray" float(0.0, 2.0);
    ps_r2_tonemap_adaptation: f32 = 1.0 => c"r2_tonemap_adaptation" float(0.01, 10.0);
    ps_r2_tonemap_low_lum: f32 = 0.4 => c"r2_tonemap_lowlum" float(0.0001, 1.0);
    ps_r2_tonemap_amount: f32 = 0.7 => c"r2_tonemap_amount" float(0.0, 1.0);
    ps_r2_ls_bloom_kernel_g: f32 = 3.0 => c"r2_ls_bloom_kernel_g" float(1.0, 7.0);
    ps_r2_ls_bloom_kernel_b: f32 = 0.7 => c"r2_ls_bloom_kernel_b" float(0.01, 1.0);
    ps_r2_ls_bloom_speed: f32 = 100.0 => c"r2_ls_bloom_speed" float(0.0, 100.0);
    ps_r2_ls_bloom_kernel_scale: f32 = 0.7 => c"r2_ls_bloom_kernel_scale" float(0.05, 2.0); // // gauss
    ps_r2_ls_dsm_kernel: f32 = 0.7 => c"r2_ls_dsm_kernel" float(0.1, 3.0);
    ps_r2_ls_psm_kernel: f32 = 0.7 => c"r2_ls_psm_kernel" float(0.1, 3.0);
    ps_r2_ls_ssm_kernel: f32 = 0.7 => c"r2_ls_ssm_kernel" float(0.1, 3.0);
    ps_r2_ls_bloom_threshold: f32 = 1.0 => c"r2_ls_bloom_threshold" float(0.0, 1.0);
    ps_r2_aa_barier: [f32; 3] = [0.8, 0.1, 0.0] => c"r2_aa_break" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    ps_r2_aa_weight: [f32; 3] = [0.25, 0.25, 0.0] => c"r2_aa_weight" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    ps_r2_aa_kernel: f32 = 0.5 => c"r2_aa_kernel" float(0.3, 0.7);
    ps_r2_mblur: f32 = 0.0 => c"r2_mblur" float(0.0, 1.0);
    ps_r2_GI_depth: i32 = 1 => c"r2_gi_depth" int(1, 5);
    ps_r2_GI_photons: i32 = 16 => c"r2_gi_photons" int(8, 256);
    ps_r2_GI_clip: f32 = 1.0e-3 => c"r2_gi_clip" float(1.0e-5, 0.1); // EPS
    ps_r2_GI_refl: f32 = 0.9 => c"r2_gi_refl" float(1.0e-3, 0.99);
    ps_r2_ls_depth_scale: f32 = 1.00001 => c"r2_ls_depth_scale" float(0.5, 1.5);
    ps_r2_ls_depth_bias: f32 = -0.001 => c"r2_ls_depth_bias" float(-0.5, 0.5);
    ps_r2_ls_squality: f32 = 1.0 => c"r2_ls_squality" float(0.5, 3.0);
    ps_r2_sun_tsm_projection: f32 = 0.3 => c"r2_sun_tsm_proj" float(0.001, 0.8);
    ps_r2_sun_tsm_bias: f32 = -0.01 => c"r2_sun_tsm_bias" float(-0.5, 0.5);
    ps_r2_sun_near: f32 = 20.0 => c"r2_sun_near" float(1.0, 150.0);
    ps_r2_sun_near_border: f32 = 0.75 => c"r2_sun_near_border" float(0.5, 1.0);
    ps_r2_sun_depth_far_scale: f32 = 1.0 => c"r2_sun_depth_far_scale" float(0.5, 1.5);
    ps_r2_sun_depth_far_bias: f32 = -0.00002 => c"r2_sun_depth_far_bias" float(-0.5, 0.5);
    ps_r2_sun_depth_near_scale: f32 = 1.0 => c"r2_sun_depth_near_scale" float(0.5, 1.5);
    ps_r2_sun_depth_near_bias: f32 = 0.00001 => c"r2_sun_depth_near_bias" float(-0.5, 0.5);
    ps_r2_sun_lumscale: f32 = 1.0 => c"r2_sun_lumscale" float(-1.0, 3.0);
    ps_r2_sun_lumscale_hemi: f32 = 1.0 => c"r2_sun_lumscale_hemi" float(0.0, 3.0);
    ps_r2_sun_lumscale_amb: f32 = 1.0 => c"r2_sun_lumscale_amb" float(0.0, 3.0);
    ps_r2_sun_lumscale_color: [f32; 3] = [1.0, 1.0, 1.0] => c"r2_sun_lumscale_color" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    ps_r2_gmaterial: f32 = 0.0;
    ps_r2_zfill: f32 = 0.25 => c"r2_zfill_depth" float(0.001, 0.5);
    ps_r2_dhemi_sky_scale: f32 = 0.08;
    ps_r2_dhemi_light_scale: f32 = 0.2;
    ps_r2_dhemi_light_flow: f32 = 0.1;
    ps_r2_dhemi_count: i32 = 5;
    ps_r2_shadow_omnipart_vischeck: i32 = 1 => c"r2_shadow_omnipart_vischeck" int(0, 1);
    ps_r2_wait_sleep: i32 = 0 => c"r2_wait_sleep" int(0, 1); // nothing waits like this any more, but it is in settings of players
    ps_r2_qsync: i32 = 0 => c"r2_qsync" int(0, 1);
    ps_r2_lt_smooth: f32 = 1.0;
    ps_r2_slight_fade: f32 = 0.5 => c"r2_slight_fade" float(0.2, 1.0);
    ps_r2_shadow_lod_min: f32 = 0.02 => c"r2_shadow_lod_min" float(0.0, 1.0);
    ps_r2_mask_control: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"r2_mask_control" four([0.0, 0.0, 0.0, 0.0], [10.0, 3.0, 1.0, 1.0]);
    ps_r2_drops_control: [f32; 3] = [0.0, 1.15, 0.0] => c"r2_drops_control" three([0.0, 0.0, 0.0], [1.0, 2.0, 1.0]);
    ps_r2_nightvision: i32 = 0 => c"r__nightvision" int(0, 3);
    sil_glow_max_temp: f32 = 0.15 => c"sil_glow_max_temp" float(0.0, 1.0); // Max possible weapon temperature
    sil_glow_shot_temp: f32 = 0.004 => c"sil_glow_shot_temp" float(0.0, 1.0); // Temperature added on 1 successful shot
    sil_glow_cool_temp_rate: f32 = 0.01 => c"sil_glow_cool_temp_rate" float(0.0, 1.0); // Temperature removed after 1 second
    sil_glow_color: [f32; 3] = [1.0, 0.0, 0.0] => c"sil_glow_color" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]); // Color of max temperature
    dsr_test: [f32; 3] = [0.0, 0.0, 0.0] => c"dsr_test" three([-100.0, -100.0, -100.0], [100.0, 100.0, 100.0]);
    dsr_test1: [f32; 3] = [0.0, 0.0, 0.0] => c"dsr_test1" three([-100.0, -100.0, -100.0], [100.0, 100.0, 100.0]);
    dsr_test2: [f32; 3] = [0.0, 0.0, 0.0] => c"dsr_test2" three([-100.0, -100.0, -100.0], [100.0, 100.0, 100.0]);
    ps_r2_heatvision: i32 = 0 => c"r__heatvision" int(0, 1); // heatvision shader ON/OFF
    heat_vision_mode: f32 = 0.0 => c"heat_vision_mode" float(0.0, 1.0); // heatvision mode - rgb/greyscale
    heat_vision_cooldown: i32 = 1 => c"heat_vision_cooldown" int(0, 1); // heatvision corpse cooling down ON/OFF
    heat_vision_cooldown_time: f32 = 20000.0 => c"heat_vision_cooldown_time" float(0.0, 300000.0); // heatvision corpse cooling down time (in ms
    heat_vision_zombie_cold: i32 = 0 => c"heat_vision_zombie_cold" int(0, 1); // heatvision zombies are not shown as hot objects ON/OFF
    heat_vision_steps: [f32; 4] = [0.45, 0.65, 0.76, 0.0] => c"heat_vision_steps" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    heat_vision_blurring: [f32; 4] = [15.0, 4.0, 60.0, 0.0] => c"heat_vision_blurring" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    heat_vision_args_1: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"heat_vision_args_1" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    heat_vision_args_2: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"heat_vision_args_2" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    scope_fake_enabled: i32 = 1 => c"r__fakescope" int(0, 1);
    scope_3D_fake_enabled: i32 = 0 => c"r__3Dfakescope" int(0, 1); // Redotix99: for 3D Shader Based Scopes
    ps_r2_ss_sunshafts_length: f32 = 1.0 => c"r2_ss_sunshafts_length" float(0.2, 1.5);
    ps_r2_ss_sunshafts_radius: f32 = 1.0 => c"r2_ss_sunshafts_radius" float(0.5, 2.0);
    ps_r2_tnmp_a: f32 = 0.205 => c"r2_tnmp_a" float(0.0, 20.0);
    ps_r2_tnmp_b: f32 = 0.35 => c"r2_tnmp_b" float(0.0, 20.0);
    ps_r2_tnmp_c: f32 = 0.55 => c"r2_tnmp_c" float(0.0, 20.0);
    ps_r2_tnmp_d: f32 = 0.2 => c"r2_tnmp_d" float(0.0, 20.0);
    ps_r2_tnmp_e: f32 = 0.02 => c"r2_tnmp_e" float(0.0, 20.0);
    ps_r2_tnmp_f: f32 = 0.15 => c"r2_tnmp_f" float(0.0, 20.0);
    ps_r2_tnmp_w: f32 = 7.5 => c"r2_tnmp_w" float(0.0, 20.0);
    ps_r2_tnmp_exposure: f32 = 7.0 => c"r2_tnmp_exposure" float(0.0, 20.0);
    ps_r2_tnmp_gamma: f32 = 0.25 => c"r2_tnmp_gamma" float(0.0, 20.0);
    ps_r2_tnmp_onoff: f32 = 0.0 => c"r2_tnmp_onoff" float(0.0, 1.0);
    ps_r4_full_detail_distance_scale: f32 = 0.5 => c"r4_full_detail_distance_scale" float(0.1, 1.0);
    ps_r4_hdr10_whitepoint_nits: f32 = 400.0 => c"r4_hdr10_whitepoint_nits" float(10.0, 10000.0); // default = 400 nits
    ps_r4_hdr10_ui_nits: f32 = 400.0 => c"r4_hdr10_ui_nits" float(10.0, 10000.0); // default = 400 nits
    ps_r4_hdr10_pda_intensity: f32 = 1.0 => c"r4_hdr10_pda_intensity" float(0.1, 2.0); // default = 1.0x
    ps_r4_hdr10_pda: i32 = 0; // NOTE: this is a hack to not double HDR tonemap the 3D PDA
    ps_r4_hdr10_on: i32 = 0 => c"r4_hdr10_on" int(0, 1); // default = off
    ps_r4_hdr10_colorspace: i32 = 2 => c"r4_hdr10_colorspace" int(0, 2); // default = Rec.2020
    ps_r4_hdr10_tonemapper: i32 = 0 => c"r4_hdr10_tonemapper" int(0, 8); // default = ACES (Narkowicz
    ps_r4_hdr10_tonemap_mode: i32 = 1 => c"r4_hdr10_tonemap_mode" int(0, 1); // default = Color
    ps_r4_hdr10_exposure: f32 = 0.8 => c"r4_hdr10_exposure" float(0.1, 30.0); // default = 1.0x
    ps_r4_hdr10_contrast: f32 = 0.0 => c"r4_hdr10_contrast" float(-1.0, 1.0); // default = +0%
    ps_r4_hdr10_contrast_middle_gray: f32 = 0.5 => c"r4_hdr10_contrast_middle_gray" float(0.0, 5.0); // default = 0.5
    ps_r4_hdr10_saturation: f32 = 0.1 => c"r4_hdr10_saturation" float(-1.0, 1.0); // default = +0%
    ps_r4_hdr10_brightness: f32 = 0.0 => c"r4_hdr10_brightness" float(-1.0, 1.0); // default = +0
    ps_r4_hdr10_gamma: f32 = 1.1 => c"r4_hdr10_gamma" float(0.1, 5.0); // default = 1.0
    ps_r4_hdr10_ui_saturation: f32 = 0.5 => c"r4_hdr10_ui_saturation" float(-1.0, 1.0); // default = +0%
    ps_r4_hdr10_bloom_on: i32 = 0 => c"r4_hdr10_bloom_on" int(0, 1); // default = off
    ps_r4_hdr10_bloom_blur_passes: i32 = 20 => c"r4_hdr10_bloom_blur_passes" int(1, 32); // default = 8
    ps_r4_hdr10_bloom_blur_scale: f32 = 1.0 => c"r4_hdr10_bloom_blur_scale" float(0.0, 1.0); // default = 1.0
    ps_r4_hdr10_bloom_intensity: f32 = 0.06 => c"r4_hdr10_bloom_intensity" float(0.0, 1.0); // default = 0.05
    ps_r4_hdr10_flare_on: i32 = 0 => c"r4_hdr10_flare_on" int(0, 1);
    ps_r4_hdr10_flare_threshold: f32 = 0.0 => c"r4_hdr10_flare_threshold" float(0.0, 10.0);
    ps_r4_hdr10_flare_power: f32 = 0.04 => c"r4_hdr10_flare_power" float(0.0, 5.0);
    ps_r4_hdr10_flare_ghosts: i32 = 1 => c"r4_hdr10_flare_ghosts" int(0, 10);
    ps_r4_hdr10_flare_ghost_dispersal: f32 = 0.6 => c"r4_hdr10_flare_ghost_dispersal" float(0.01, 5.0);
    ps_r4_hdr10_flare_center_falloff: f32 = 1.1 => c"r4_hdr10_flare_center_falloff" float(0.1, 10.0);
    ps_r4_hdr10_flare_halo_scale: f32 = 0.47 => c"r4_hdr10_flare_halo_scale" float(0.01, 5.0);
    ps_r4_hdr10_flare_halo_ca: f32 = 10.0 => c"r4_hdr10_flare_halo_ca" float(0.0, 20.0);
    ps_r4_hdr10_flare_ghost_ca: f32 = 3.0 => c"r4_hdr10_flare_ghost_ca" float(0.0, 20.0);
    ps_r4_hdr10_flare_blur_passes: i32 = 12 => c"r4_hdr10_flare_blur_passes" int(1, 32);
    ps_r4_hdr10_flare_blur_scale: f32 = 1.0 => c"r4_hdr10_flare_blur_scale" float(0.0, 1.0);
    ps_r4_hdr10_flare_ghost_intensity: f32 = 0.04 => c"r4_hdr10_flare_ghost_intensity" float(0.0, 1.0);
    ps_r4_hdr10_flare_halo_intensity: f32 = 0.04 => c"r4_hdr10_flare_halo_intensity" float(0.0, 1.0);
    ps_r4_hdr10_flare_lens_color: [f32; 3] = [1.0, 0.7, 1.0] => c"r4_hdr10_flare_lens_color" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    ps_r4_hdr10_sun_on: i32 = 0 => c"r4_hdr10_sun_on" int(0, 1);
    ps_r4_hdr10_sun_intensity: f32 = 80.0 => c"r4_hdr10_sun_intensity" float(1.0, 100.0);
    ps_r4_hdr10_sun_inner_radius: f32 = 0.2 => c"r4_hdr10_sun_inner_radius" float(0.01, 1.0);
    ps_r4_hdr10_sun_outer_radius: f32 = 0.4 => c"r4_hdr10_sun_outer_radius" float(0.01, 1.0);
    ps_r4_hdr10_sun_dawn_begin: f32 = 4.5 => c"r4_hdr10_sun_dawn_begin" float(0.0, 24.0); // 24 hour format
    ps_r4_hdr10_sun_dawn_end: f32 = 6.0 => c"r4_hdr10_sun_dawn_end" float(0.0, 24.0); // 24 hour format
    ps_r4_hdr10_sun_dusk_begin: f32 = 18.5 => c"r4_hdr10_sun_dusk_begin" float(0.0, 24.0); // 24 hour format
    ps_r4_hdr10_sun_dusk_end: f32 = 21.0 => c"r4_hdr10_sun_dusk_end" float(0.0, 24.0); // 24 hour format
    ps_r2_img_exposure: f32 = 1.0 => c"r__exposure" float(0.5, 4.0);
    ps_r2_img_gamma: f32 = 1.0 => c"r__gamma" float(0.5, 2.2);
    ps_r2_img_saturation: f32 = 1.0 => c"r__saturation" float(0.0, 2.0);
    ps_r2_img_cg: [f32; 3] = [0.0, 0.0, 0.0] => c"r__color_grading" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    ps_r4_atlas_resolution: f32 = 0.6666667 => c"r4_atlas_resolution" float(0.1, 1.0);
    ps_r4_atlas: i32 = 0 => c"r4_atlas" int(0, 1);
    ps_r4_atlas_width: i32 = 2048 => c"r4_atlas_width" int(256, 8192);
    ps_r4_atlas_height: i32 = 2048 => c"r4_atlas_height" int(256, 8192);
    ps_r4_atlas_msaa: u32 = 2 => c"r4_atlas_msaa" choice(&ICONS_MSAA); // Token index; sample count is 1 << index.
    ps_pp_bloom_thresh: [f32; 4] = [0.7, 0.8, 0.9, 0.0] => c"r__bloom_thresh" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]);
    ps_pp_bloom_weight: [f32; 4] = [0.33, 0.33, 0.33, 0.0] => c"r__bloom_weight" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]);
    ps_dev_param_1: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
    ps_dev_param_2: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
    ps_dev_param_3: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
    ps_dev_param_4: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
    ps_dev_param_5: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
    ps_dev_param_6: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
    ps_dev_param_7: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
    ps_dev_param_8: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
    ps_vignette_control: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"vignette_control" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]);
    ps_particle_update_coeff: f32 = 1.0 => c"particle_update_mod" float(0.04, 10.0);
    ps_markswitch_current: i32 = 0 => c"markswitch_current" int(0, 32);
    ps_markswitch_count: i32 = 0 => c"markswitch_count" int(0, 32);
    ps_markswitch_color: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"markswitch_color" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]);
    ps_s3ds_param_1: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"s3ds_param_1" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    ps_s3ds_param_2: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"s3ds_param_2" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    ps_s3ds_param_3: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"s3ds_param_3" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    ps_s3ds_param_4: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"s3ds_param_4" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    ps_reflex_param: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"reflex_param" four([0.0, 0.0, 0.0, 0.0], [1000.0, 1000.0, 1000.0, 1000.0]);
    hud_fov_aim_factor: f32 = 0.0 => c"hud_fov_aim_factor" float(0.0, 1.0);
    interpolation_based_scope_zoom: i32 = 0 => c"interpolation_based_scope_zoom" int(0, 1);
    trees_branches_cullmode: i32 = 0 => c"trees_branches_cullmode_none" int(0, 1);
    trees_trunk_alphamask: i32 = 0 => c"trees_trunk_alphamask" int(0, 1);
    ps_ssfx_flowmap_setup: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"ssfx_flowmap_setup" four([-1.0, -1.0, -1.0, -1.0], [1.0, 1.0, 1.0, 1.0]); // Scale and UV ( internal setup
    ps_ssfx_ice: [f32; 4] = [0.1, 0.35, 0.4, 2.5] => c"ssfx_ice" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 10.0]); // Transparency, Reflection, Refraction, Texture Scale
    ps_ssfx_ice_color_close: [f32; 4] = [0.6, 0.9, 1.0, 1.0] => c"ssfx_ice_color_close" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 2.0]);
    ps_ssfx_ice_color_far: [f32; 3] = [1.0, 1.0, 1.0] => c"ssfx_ice_color_far" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    ps_ssfx_reflex: i32 = 1;
    ps_ssfx_sun_delay: [f32; 3] = [0.0, 1.0, 2.0] => c"ssfx_cascades_delay" three([0.0, 0.0, 0.0], [5.0, 5.0, 5.0]);
    ps_ssfx_sun_resolution: [f32; 3] = [1536.0, 2048.0, 2560.0] => c"ssfx_cascades_resolution" three([0.0, 0.0, 0.0], [4096.0, 4096.0, 4096.0]);
    ps_ssfx_upscaler_sharp: f32 = 0.5 => c"ssfx_upscaler_sharp" float(0.0, 2.0);
    ps_ssfx_upscaler: i32 = 0;
    ps_ssfx_upscaler_automipmap: i32 = 1 => c"ssfx_upscaler_automipmap" int(0, 1);
    ps_ssfx_dev_1: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"ssfx_dev_1" four([-1000.0, -1000.0, -1000.0, -1000.0], [1000.0, 1000.0, 1000.0, 1000.0]);
    ps_ssfx_dev_2: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"ssfx_dev_2" four([-1000.0, -1000.0, -1000.0, -1000.0], [1000.0, 1000.0, 1000.0, 1000.0]);
    ps_ssfx_dev_3: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"ssfx_dev_3" four([-1000.0, -1000.0, -1000.0, -1000.0], [1000.0, 1000.0, 1000.0, 1000.0]);
    ps_ssfx_floravariation: [f32; 4] = [0.025, 0.1, 0.025, 0.05] => c"ssfx_floravariation" four([0.0, 0.0, 0.0, 0.0], [10.0, 1.0, 10.0, 1.0]); // Grass Int, Grass Freq, Foliage Int, Foliage Freq ( 0.025, 0.1, 0.03, 0.05
    ps_ssfx_motionblur: [f32; 4] = [6.0, 0.0, 0.0, 0.0] => c"ssfx_motionblur" four([1.0, 0.0, 0.0, 0.0], [16.0, 2.0, 1.0, 100.0]); // Samples, Intensity, Only HUD, -
    ps_ssfx_taa: [f32; 4] = [1.0, 0.5, 0.6, 0.0] => c"ssfx_taa" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 2.0, 1.0]); // Enable, Jitter, Sharpness, -
    ps_ssfx_fog: [f32; 4] = [8.0, 1.3, 0.1, 0.0] => c"ssfx_fog" four([0.0, 0.0, 0.0, 0.0], [20.0, 5.0, 1.0, 100.0]); // Height, Density, SunColor, -
    ps_ssfx_fog_scattering: f32 = 0.6 => c"ssfx_fog_scattering" float(0.0, 1.0); // Fog scattering intensity
    ps_ssfx_pom_refine: i32 = 0 => c"ssfx_pom_refine" int(0, 1);
    ps_ssfx_pom: [f32; 4] = [16.0, 12.0, 0.035, 0.4] => c"ssfx_pom" four([0.0, 0.0, 0.0, 0.0], [36.0, 60.0, 1.0, 1.0]); // Samples , Range, Height, AO
    ps_ssfx_terrain_grass_align: i32 = 0 => c"ssfx_terrain_grass_align" int(0, 1); // Grass align
    ps_ssfx_terrain_grass_slope: f32 = 1.0 => c"ssfx_terrain_grass_slope" float(0.0, 1.0); // Grass slope limit // Recommended 0.3f
    ps_ssfx_terrain_pom: [f32; 4] = [12.0, 20.0, 0.04, 1.0] => c"ssfx_terrain_pom" four([0.0, 0.0, 0.0, 0.0], [36.0, 60.0, 1.0, 2.0]); // Samples, Range, Height, Water Limit
    ps_ssfx_terrain_pom_refine: i32 = 0 => c"ssfx_terrain_pom_refine" int(0, 1);
    ps_ssfx_bloom_use_presets: i32 = 0 => c"ssfx_bloom_use_presets" int(0, 1);
    ps_ssfx_bloom_1: [f32; 4] = [3.5, 3.0, 0.0, 0.6] => c"ssfx_bloom_1" four([1.0, 1.0, 0.0, 0.0], [10.0, 100.0, 100.0, 10.0]); // Threshold, Exposure, -, Sky
    ps_ssfx_bloom_2: [f32; 4] = [3.0, 1.5, 1.5, 1.0] => c"ssfx_bloom_2" four([1.0, 0.0, 0.0, 0.0], [5.0, 10.0, 10.0, 10.0]); // Blur Radius, Vibrance, Lens, Dirt
    ps_ssfx_sss_quality: [f32; 4] = [12.0, 4.0, 1.0, 1.0] => c"ssfx_sss_quality" four([1.0, 1.0, 0.0, 0.0], [24.0, 12.0, 1.0, 1.0]); // Dir Samples, Omni Samples, Dir Enable, Omni Enable
    ps_ssfx_sss: [f32; 4] = [1.0, 1.0, 1.0, 1.0] => c"ssfx_sss" four([0.0, 0.0, 0.0, 0.0], [3.0, 3.0, 1.0, 2.0]); // Dir Len, Omni Len, Grass shadows, FadeDist Mul
    ps_ssfx_hud_hemi: f32 = 0.15 => c"ssfx_hud_hemi" float(0.0, 1.0); // HUD Hemi Offset
    ps_ssfx_il_quality: i32 = 32 => c"ssfx_il_quality" int(16, 64); // IL Samples
    ps_ssfx_il: [f32; 4] = [6.66, 1.0, 1.0, 5.0] => c"ssfx_il" four([0.0, 0.0, 0.0, 0.0], [8.0, 10.0, 3.0, 6.0]); // Res, Int, Vibrance, Blur
    ps_ssfx_il_setup1: [f32; 4] = [150.0, 1.0, 0.5, 0.0] => c"ssfx_il_setup1" four([0.0, 0.0, 0.0, 0.0], [300.0, 1.0, 1.0, 1.0]); // Distance, HUD, Flora, -
    ps_ssfx_ao_quality: i32 = 4 => c"ssfx_ao_quality" int(2, 8); // AO Samples
    ps_ssfx_ao: [f32; 4] = [1.0, 5.0, 1.0, 2.5] => c"ssfx_ao" four([0.0, 0.0, 0.0, 0.0], [8.0, 10.0, 1.0, 10.0]); // Res, AO int, Blur, Radius
    ps_ssfx_ao_setup1: [f32; 4] = [150.0, 1.0, 1.0, 0.0] => c"ssfx_ao_setup1" four([0.0, 0.0, 0.0, 0.0], [300.0, 1.0, 1.0, 1.0]); // Distance, HUD, Flora, Max OCC
    ps_ssfx_water: [f32; 4] = [1.0, 0.8, 1.0, 1.0] => c"ssfx_water" four([1.0, 0.0, 0.0, 0.1], [8.0, 1.0, 1.0, 5.0]); // Res, Blur, Blur Perlin, Water Scale
    ps_ssfx_water_quality: [f32; 3] = [1.0, 2.0, 0.0] => c"ssfx_water_quality" three([0.0, 0.0, 0.0], [4.0, 3.0, 0.0]); // SSR Quality, Parallax Quality, -
    ps_ssfx_water_setup1: [f32; 4] = [0.6, 3.0, 1.0, 0.05] => c"ssfx_water_setup1" four([0.0, 0.0, 0.0, 0.0], [2.0, 10.0, 3.0, 0.1]); // Distortion, Turbidity, Flow Speed, Parallax Height
    ps_ssfx_water_setup2: [f32; 4] = [0.8, 6.0, 0.3, 0.5] => c"ssfx_water_setup2" four([0.0, 0.0, 0.0, 0.0], [1.0, 10.0, 1.0, 1.0]); // Reflection, Specular, Caustics, Ripples
    ps_ssfx_ssr_quality: i32 = 0 => c"ssfx_ssr_quality" int(0, 5); // Quality
    ps_ssfx_ssr: [f32; 4] = [1.0, 0.2, 0.0, 0.0] => c"ssfx_ssr" four([1.0, 0.0, 0.0, 0.0], [2.0, 1.0, 1.0, 1.0]); // Res, Blur, Temp, Noise
    ps_ssfx_ssr_2: [f32; 4] = [0.0, 1.3, 1.0, 0.015] => c"ssfx_ssr_2" four([0.0, 0.0, 0.0, 0.0], [2.0, 2.0, 2.0, 2.0]); // Quality, Fade, Int, Wpn Int
    ps_ssfx_terrain_quality: [f32; 4] = [8.0, 0.0, 0.0, 0.0] => c"ssfx_terrain_quality" four([0.0, 0.0, 0.0, 0.0], [40.0, 0.0, 0.0, 0.0]); // HQ Distance
    ps_ssfx_terrain_offset: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"ssfx_terrain_offset" four([-1.0, -1.0, -1.0, -1.0], [1.0, 1.0, 1.0, 1.0]); // Parallax Offset ( Layer1, Layer2, Layer3, Layer4
    ps_ssfx_shadows: [f32; 3] = [256.0, 1536.0, 0.0] => c"ssfx_shadows" three([128.0, 1536.0, 0.0], [1536.0, 4096.0, 0.0]); // LOD min res, LOD max res, -
    ps_ssfx_volumetric: [f32; 4] = [1.0, 1.0, 3.0, 0.07] => c"ssfx_volumetric" four([0.0, 0.0, 1.0, 0.0], [1.0, 5.0, 5.0, 1.0]); // Force Volumetric, Vol Intensity, Vol Quality, Vol Max
    ps_ssfx_shadow_bias: [f32; 3] = [0.4, 0.03, 0.0] => c"ssfx_shadow_bias" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    ps_ssfx_lut: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"ssfx_lut" four([0.0, 0.0, 0.0, 0.0], [100.0, 100.0, 100.0, 100.0]);
    ps_ssfx_wind_grass: [f32; 4] = [9.5, 1.4, 1.5, 0.4] => c"ssfx_wind_grass" four([0.0, 0.0, 0.0, 0.0], [20.0, 5.0, 5.0, 5.0]);
    ps_ssfx_wind_trees: [f32; 4] = [11.0, 0.15, 0.5, 0.15] => c"ssfx_wind_trees" four([0.0, 0.0, 0.0, 0.0], [20.0, 5.0, 5.0, 1.0]);
    ps_ssfx_florafixes_1: [f32; 4] = [0.3, 0.21, 0.3, 0.21] => c"ssfx_florafixes_1" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]); // Flora fixes 1
    ps_ssfx_florafixes_2: [f32; 4] = [2.0, 1.0, 0.0, 0.0] => c"ssfx_florafixes_2" four([0.0, 0.0, 0.0, 0.0], [10.0, 1.0, 1.0, 1.0]); // Flora fixes 2
    ps_ssfx_wetsurfaces_1: [f32; 4] = [1.0, 1.0, 1.0, 1.0] => c"ssfx_wetsurfaces_1" four([0.01, 0.01, 0.01, 0.01], [2.0, 2.0, 2.0, 2.0]); // Wet surfaces 1
    ps_ssfx_wetsurfaces_2: [f32; 4] = [1.0, 1.0, 1.0, 1.0] => c"ssfx_wetsurfaces_2" four([0.01, 0.01, 0.01, 0.01], [2.0, 2.0, 2.0, 2.0]); // Wet surfaces 2
    ps_ssfx_is_underground: i32 = 0 => c"ssfx_is_underground" int(0, 1);
    ps_ssfx_gloss_method: i32 = 0 => c"ssfx_gloss_method" int(0, 1);
    ps_ssfx_gloss_factor: f32 = 0.5 => c"ssfx_gloss_factor" float(0.0, 1.0);
    ps_ssfx_gloss_minmax: [f32; 3] = [0.0, 0.92, 0.0] => c"ssfx_gloss_minmax" three([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]); // Gloss
    ps_ssfx_lightsetup_1: [f32; 4] = [0.35, 0.5, 0.0, 0.0] => c"ssfx_lightsetup_1" four([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]); // Spec intensity
    ps_ssfx_hud_drops_1: [f32; 4] = [1.0, 1.0, 1.0, 1.0] => c"ssfx_hud_drops_1" four([0.0, 0.0, 0.0, 0.0], [100000.0, 100.0, 100.0, 100.0]); // Anim Speed, Int, Reflection, Refraction
    ps_ssfx_hud_drops_2: [f32; 4] = [1.5, 0.85, 0.0, 2.0] => c"ssfx_hud_drops_2" four([0.0, 0.0, 0.0, 0.0], [100.0, 100.0, 100.0, 100.0]); // Density, Size, Extra Gloss, Gloss
    ps_ssfx_blood_decals: [f32; 4] = [0.6, 0.6, 0.0, 0.0] => c"ssfx_blood_decals" four([0.0, 0.0, 0.0, 0.0], [5.0, 5.0, 0.0, 0.0]);
    ps_ssfx_rain_1: [f32; 4] = [2.0, 0.1, 0.6, 2.0] => c"ssfx_rain_1" four([0.0, 0.0, 0.0, 0.0], [10.0, 5.0, 5.0, 2.0]); // Len, Width, Speed, Quality
    ps_ssfx_rain_2: [f32; 4] = [0.5, 0.1, 1.0, 0.5] => c"ssfx_rain_2" four([0.0, 0.0, 0.0, 0.0], [1.0, 10.0, 10.0, 10.0]); // Alpha, Brigthness, Refraction, Reflection
    ps_ssfx_rain_3: [f32; 4] = [0.5, 1.0, 0.0, 0.0] => c"ssfx_rain_3" four([0.0, 0.0, 0.0, 0.0], [1.0, 10.0, 10.0, 10.0]); // Alpha, Refraction ( Splashes
    ps_ssfx_rain_drops_setup: [f32; 4] = [2500.0, 15.0, 0.0, 0.0] => c"ssfx_rain_drops_setup" four([1000.0, 10.0, 0.0, 0.0], [5000.0, 50.0, 0.0, 0.0]);
    ps_ssfx_shadow_cascades: [f32; 3] = [20.0, 40.0, 160.0];
    ps_ssfx_grass_shadows: [f32; 4] = [0.0, 0.35, 30.0, 0.0] => c"ssfx_grass_shadows" four([0.0, 0.0, 0.0, 0.0], [3.0, 1.0, 100.0, 100.0]);
    ps_ssfx_grass_interactive: [f32; 4] = [0.0, 0.0, 2000.0, 1.0] => c"ssfx_grass_interactive" four([0.0, 0.0, 0.0, 0.0], [1.0, 15.0, 5000.0, 1.0]);
    ps_ssfx_int_grass_params_1: [f32; 4] = [1.0, 1.0, 1.0, 25.0] => c"ssfx_int_grass_params_1" four([0.0, 0.0, 0.0, 0.0], [5.0, 5.0, 5.0, 60.0]);
    ps_ssfx_int_grass_params_2: [f32; 4] = [1.0, 5.0, 1.0, 1.0] => c"ssfx_int_grass_params_2" four([0.0, 0.0, 0.0, 0.0], [5.0, 20.0, 1.0, 5.0]);
    ps_ssfx_wpn_dof_1: [f32; 4] = [0.0, 0.0, 0.0, 0.0] => c"ssfx_wpn_dof_1" four([-100.0, -100.0, -100.0, -100.0], [100.0, 100.0, 100.0, 100.0]);
    ps_ssfx_wpn_dof_2: f32 = 1.0 => c"ssfx_wpn_dof_2" float(0.0, 1.0);
    ps_r2_dof: [f32; 3] = [-1.25, 0.0, 600.0];
    ps_r2_dof_sky: f32 = 30.0 => c"r2_dof_sky" float(-10000.0, 10000.0); // distance to sky
    ps_r2_dof_kernel_size: f32 = 0.25 => c"r2_dof_radius" float(0.05, 1.0);
    ps_r3_dyn_wet_surf_near: f32 = 10.0 => c"r3_dynamic_wet_surfaces_near" float(10.0, 70.0);
    ps_r3_dyn_wet_surf_far: f32 = 30.0 => c"r3_dynamic_wet_surfaces_far" float(30.0, 100.0);
    ps_r3_dyn_wet_surf_sm_res: i32 = 256 => c"r3_dynamic_wet_surfaces_sm_res" int(64, 2048);
    psDeviceFlags2: u32 = rsOptShadowGeom | rsKeypress | rsDiscord
        => c"r__optimize_shadow_geom" switch(rsOptShadowGeom)
        => c"r__clear_models_on_unload" switch(rsClearModels)
        => c"r__clear_resources_on_unload" switch(rsClearAllResources)
        => c"r__use_precompiled_shaders" switch(rsPrecompiledShaders)
        => c"r__enable_grass_shadow" switch(rsGrassShadow)
        => c"r__no_scale_on_fade" switch(rsNoScale);
    ps_actor_shadow_flags: u32 = 0 => c"r__actor_shadow" switch(RFLAG_ACTOR_SHADOW); // Swartz: actor shadow
    ps_r__tex_evict_enabled: i32 = 0 => c"r__tex_evict_enabled" int(0, 1);
    ps_r__tex_evict_age_frames: i32 = 1800 => c"r__tex_evict_age_frames" int(300, 36000);
    ps_r__tex_evict_batch_size: i32 = 200 => c"r__tex_evict_batch_size" int(10, 1000);
    ps_r__tex_evict_interval: i32 = 600 => c"r__tex_evict_interval" int(60, 3600);
    ps_r__detail_radius: i32 = 50;
    dm_size: u32 = 24;
    dm_fade: f32 = 47.5; // float(2*dm_size)-.5f;
    dm_current_size: u32 = 24;
    dm_current_fade: f32 = 47.5; // float(2*dm_current_size)-.5f;
    ps_current_detail_density: f32 = 0.6 => c"r__detail_density" float(0.04, 1.0);
    ps_r__detail_hom_groups: i32 = 1 => c"r__detail_hom_groups" int(0, 1);
    // Blades of grass that are drawn at once at most
    r2_detail_instancing_buffer_size: i32 = 8192 => c"r2_detail_instancing_buffer_size" int(64, 8192);
    ps_current_detail_height: f32 = 1.0 => c"r__detail_height" float(0.5, 2.0);
    details_reload_pending: bool = false;
    ps_r2_gloss_factor: f32 = 4.0 => c"r2_gloss_factor" float(0.001, 10.0);
    ps_r2_gloss_min: f32 = 0.0 => c"r2_gloss_min" float(0.001, 1.0);
    occq_debug: i32 = 0 => c"r__occq_debug" int(0, 1); // the same
    r_blood_decals_on_objects: i32 = 0 => c"r__blood_decals_on_objects" int(0, 1);
    opt_static: i32 = 2 => c"r__optimize_static_geom" int(0, 4);
    opt_dynamic: i32 = 2 => c"r__optimize_dynamic_geom" int(0, 4);
    ps_pfx_volumetric_mode: i32 = 0 => c"pfx_volumetric_mode" int(0, 1);
    // Other threads write down what is drawn: see `renderer/recording.rs`
    ps_r2_mt_render: i32 = 0 => c"r2_mt_render" int(0, 1); // all of it
    ps_r2_mt_render_static: i32 = 1 => c"r2_mt_render_static" int(0, 1); // the level in the picture
    ps_r2_mt_render_static_workers: i32 = 3 => c"r2_mt_render_static_workers" int(2, 5);
    ps_r2_mt_render_sun_task: i32 = 1 => c"r2_mt_render_sun_task" int(0, 1); // the level in the shadow maps of the sun
    ps_r2_mt_render_lights: i32 = 0 => c"r2_mt_render_lights" int(0, 1); // and in those of lamps, which was no faster
    ps_r__portal_traverse_stats: i32 = 0 => c"r__portal_traverse_stats" int(0, 1);
    ps_r__gpu_timeline: i32 = 0;
    // Rays: see `renderer/rays.rs`
    ps_r_rt_shadows: i32 = 0 => c"r_rt_shadows" int(0, 1); // of the sun
    ps_r_rt_ambient: i32 = 0 => c"r_rt_ambient" int(0, 1); // light of the sky
    ps_r_rt_reflections: i32 = 0 => c"r_rt_reflections" int(0, 2); // what mirrors show; 2 makes a mirror of everything without Screen Space Shaders, to look at it
    ps_r_rt_quality: i32 = 1 => c"r_rt_quality" int(1, 3); // half a ray into the sky for each pixel, 1 or 2
    ps_r_rt_bounce: f32 = 1.0 => c"r_rt_bounce" float(0.0, 2.0); // light that is thrown back
    r_rain_exp: f32 = 1.0 => c"r__rain_exp" float(0.1, 5.0);
    r_rain_k: f32 = 99.0 => c"r__rain_k" float(10.0, 300.0);
    psSkeletonUpdate: i32 = 32 => c"rs_skeleton_update" int(2, 128); // after so many frames the box around a skeleton is made anew
    r__dtex_range: f32 = 50.0 => c"r__dtex_range" float(5.0, 175.0);
    // Which size in the picture counts as small, for as many pixels as it has: set each frame, see `xr_rs_scene_sizes`
    r_ssaDISCARD: f32 = 0.0;
    r_ssaLOD_A: f32 = 0.0;
    r_ssaLOD_B: f32 = 0.0;
    r_ssaGLOD_start: f32 = 0.0;
    r_ssaGLOD_end: f32 = 0.0;
    r_dtex_range: f32 = 50.0;
    ps_r__Supersample: i32 = 1 => c"r__supersample" int(1, 8); // does nothing any more
    OLES_SUN_LIMIT_27_01_07: f32 = 100.0 => c"r2_sun_far" float(51.0, 180.0); // where the light of the sun ends
}

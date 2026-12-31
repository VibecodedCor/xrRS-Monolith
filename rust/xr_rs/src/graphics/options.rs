//! What the renderer decides once, when it starts: from what the player set, what the graphics card can do and which
//! shaders are installed. `CRender::o` holds the answer.
//!
//! X-Ray had this in `CRender::create` of `r4.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::engine::engine;
use super::settings::{self, flags};
use crate::core_math::start::is_given;
use crate::engine_settings::{r2_advanced_pp, r2_sun_static};
use crate::file_system::game;
use std::ffi::CStr;

const AMD: u32 = 0x1002;
pub(crate) const NVIDIA: u32 = 0x10DE;
/// D3D_FEATURE_LEVEL_
const LEVEL_10_1: u32 = 0xA100;
const LEVEL_11_0: u32 = 0xB000;
/// D3DFMT_
const D24X8: u32 = 77;
const D32F_LOCKABLE: u32 = 82;

/// Of `ps_r2_ls_flags`. The header checks it.
const MSAA_OPT: u32 = 1 << 28;

/// How plants and fences are smoothed by MSAA, `MSAA_ATEST_`
mod plants {
    pub const NONE: u32 = 0;
    pub const OLD: u32 = 1;
    pub const NATIVE: u32 = 2;
    pub const COVERAGE: u32 = 3;
}
/// When the smallest and largest depth of a shadow map are used, `MMSM_`
mod min_max {
    pub const OFF: u32 = 0;
    pub const ON: u32 = 1;
    /// With shafts of light
    pub const WITH_SHAFTS: u32 = 2;
    /// The same on a large screen only. As a wish of the player: what suits the graphics card
    pub const DETECT: u32 = 3;
}

/// What the player and the graphics card say
struct Wishes {
    /// Of the graphics card
    vendor: u32,
    level: u32,
    /// From the command line. `-volumetric1`, 2 and 4; the last one that is there counts
    volumetric: [bool; 3],
    /// `-smap1536`, 2048, 2560, 3072 and 4096
    shadow_map: [bool; 5],
    no_shadows: bool,
    transparent_shadows: bool,
    jitter: bool,
    no_distortion: bool,
    disassemble: bool,
    skin_color: bool,
    /// Settings of the player
    no_ram_textures: bool,
    static_sun: bool,
    advanced: bool,
    hdr10: bool,
    flags: u32,
    flags_ext: u32,
    ssao: u32,
    msaa: u32,
    msaa_plants: u32,
    min_max: u32,
    sun_quality: u32,
    sun_shafts: u32,
}
impl Wishes {
    fn now(vendor: u32, level: u32) -> Self {
        Self {
            vendor,
            level,
            volumetric: ["volumetric1", "volumetric2", "volumetric4"].map(is_given),
            shadow_map: ["smap1536", "smap2048", "smap2560", "smap3072", "smap4096"].map(is_given),
            no_shadows: is_given("noshadows") || is_given("r4_dev"),
            transparent_shadows: is_given("tsh"),
            jitter: is_given("sjitter"),
            no_distortion: is_given("nodistort"),
            disassemble: is_given("disasm"),
            skin_color: is_given("skinw"),
            no_ram_textures: is_given("noramtex") || settings::ps_r__common_flags.get() & flags::RFLAG_NO_RAM_TEXTURES != 0,
            static_sun: r2_sun_static.get() != 0,
            advanced: r2_advanced_pp.get() != 0,
            hdr10: settings::ps_r4_hdr10_on.get() != 0,
            flags: settings::ps_r2_ls_flags.get(),
            flags_ext: settings::ps_r2_ls_flags_ext.get(),
            ssao: settings::ps_r_ssao.get(),
            msaa: settings::ps_r3_msaa.get(),
            msaa_plants: settings::ps_r3_msaa_atest.get(),
            min_max: settings::ps_r3_minmax_sm.get(),
            sun_quality: settings::ps_r_sun_quality.get(),
            sun_shafts: settings::ps_r_sun_shafts.get(),
        }
    }
}

/// `XrRsScreenSpaceShaders`: which parts of Screen Space Shaders are installed
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenSpaceShaders {
    /// Any version
    pub(crate) core: bool,
    /// Version 24, which works at the full size of the screen in targets of its own
    pub(crate) is_24: bool,
    pub(crate) rain: bool,
    pub(crate) blood: bool,
    pub(crate) branches: bool,
    pub(crate) hud_raindrops: bool,
    pub(crate) ssr: bool,
    pub(crate) terrain: bool,
    pub(crate) volumetric: bool,
    pub(crate) water: bool,
    pub(crate) ice: bool,
    pub(crate) ao: bool,
    pub(crate) il: bool,
    pub(crate) sss: bool,
    pub(crate) bloom: bool,
    pub(crate) taa: bool,
    pub(crate) fog: bool,
    pub(crate) motionblur: bool,
    pub(crate) motionvectors: bool,
    pub(crate) glass: bool,
}

/// `XrRsRendererOptions`. The names are those of `CRender::o`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Options {
    pub(crate) ssfx: ScreenSpaceShaders,
    pub(crate) ssao_blur_on: bool,
    pub(crate) ssao_opt_data: bool,
    pub(crate) ssao_half_data: bool,
    pub(crate) ssao_hbao: bool,
    pub(crate) ssao_hdao: bool,
    pub(crate) hbao_vectorized: bool,
    pub(crate) no_ram_textures: bool,
    pub(crate) distortion_enabled: bool,
    pub(crate) sunstatic: bool,
    pub(crate) sjitter: bool,
    pub(crate) noshadows: bool,
    pub(crate) translucent_shadows: bool,
    pub(crate) disasm: bool,
    pub(crate) forceskinw: bool,
    pub(crate) advancedpp: bool,
    pub(crate) volumetricfog: bool,
    pub(crate) dx10_msaa: bool,
    pub(crate) dx10_msaa_opt: bool,
    pub(crate) dx10_sm4_1: bool,
    pub(crate) dx11_enable_tessellation: bool,
    pub(crate) dx11_hdr10: bool,
    pub(crate) dx10_msaa_alphatest: u32,
    pub(crate) dx10_msaa_samples: u32,
    pub(crate) dx10_minmax_sm: u32,
    pub(crate) minmax_area: u32,
    pub(crate) volsize: u32,
    pub(crate) smapsize: u32,
    pub(crate) smap_format: u32,
}

impl Options {
    /// Compiled shaders are written into files that people can read.
    pub(super) fn shows_shaders(&self) -> bool {
        self.disasm
    }
    /// Screen Space Shaders draws the heights of the ground once for each level.
    pub(super) fn has_terrain_shader(&self) -> bool {
        self.ssfx.is_24 && self.ssfx.terrain
    }
    fn new(w: &Wishes, ssfx: ScreenSpaceShaders) -> Self {
        let last = |given: &[bool], sizes: &[u32], usual: u32| given.iter().zip(sizes).rev().find(|(is, _)| **is).map_or(usual, |(_, size)| *size);
        let flag = |flags: u32, flag: u32| flags & flag != 0;
        let ssao = |f: u32| w.ssao != 0 && flag(w.flags_ext, f);

        let hdao = ssao(flags::R2FLAGEXT_SSAO_HDAO);
        let hbao = !hdao && ssao(flags::R2FLAGEXT_SSAO_HBAO);
        let asked_depth = ssao(flags::R2FLAGEXT_SSAO_OPT_DATA);

        let msaa = w.msaa != 0 && !w.hdr10;
        let use_10_1 = flag(w.flags, flags::R3FLAG_USE_DX10_1) && w.level >= LEVEL_10_1;
        let msaa_opt = msaa && (w.level >= LEVEL_11_0 || flag(w.flags, MSAA_OPT) && w.level >= LEVEL_10_1);
        let msaa_hybrid = msaa && use_10_1 && !msaa_opt;
        let msaa_plants = match w.msaa_plants {
            _ if !msaa => plants::NONE,
            0 => plants::NONE,
            _ if !msaa_opt && !msaa_hybrid => plants::OLD,
            1 => plants::COVERAGE,
            2 => plants::NATIVE,
            _ => plants::NONE,
        };

        let (min_max, minmax_area) = match (w.min_max, w.vendor) {
            (min_max::DETECT, AMD) if w.sun_quality >= 3 => (min_max::WITH_SHAFTS, 1600 * 1200),
            (min_max::DETECT, AMD) if w.sun_shafts >= 2 => (min_max::DETECT, 1600 * 1200),
            (min_max::DETECT, NVIDIA) if w.sun_shafts >= 2 => (min_max::DETECT, 1280 * 1024),
            (min_max::DETECT, _) => (min_max::OFF, 1600 * 1200),
            (asked, _) => (asked, 1600 * 1200),
        };

        Self {
            ssfx,
            ssao_blur_on: ssao(flags::R2FLAGEXT_SSAO_BLUR),
            // HDAO reads the depth itself, HBAO always needs the smaller one.
            ssao_opt_data: !hdao && (hbao || asked_depth),
            ssao_half_data: asked_depth && ssao(flags::R2FLAGEXT_SSAO_HALF_DATA),
            ssao_hbao: hbao,
            ssao_hdao: hdao,
            hbao_vectorized: hbao && w.vendor == AMD,
            no_ram_textures: w.no_ram_textures,
            distortion_enabled: !w.no_distortion,
            sunstatic: w.static_sun,
            sjitter: w.jitter,
            noshadows: w.no_shadows,
            translucent_shadows: w.transparent_shadows,
            disasm: w.disassemble,
            forceskinw: w.skin_color,
            advancedpp: w.advanced,
            volumetricfog: flag(w.flags, flags::R3FLAG_VOLUMETRIC_SMOKE),
            dx10_msaa: msaa,
            dx10_msaa_opt: msaa_opt,
            dx10_sm4_1: use_10_1,
            dx11_enable_tessellation: w.level >= LEVEL_11_0 && flag(w.flags_ext, flags::R2FLAGEXT_ENABLE_TESSELLATION),
            dx11_hdr10: w.hdr10,
            dx10_msaa_alphatest: msaa_plants,
            dx10_msaa_samples: if w.hdr10 { 1 } else { 1 << w.msaa },
            dx10_minmax_sm: min_max,
            minmax_area,
            volsize: last(&w.volumetric, &[1, 2, 4], 8),
            smapsize: last(&w.shadow_map, &[1536, 2048, 2560, 3072, 4096], 2048),
            // Much faster on cards of AMD
            smap_format: if w.vendor == AMD { D32F_LOCKABLE } else { D24X8 },
        }
    }
    /// Whether the sun of this picture uses the smallest and largest depth of its shadow maps
    pub(super) fn uses_min_max(&self, area: u32, has_shafts: bool, maps: [u32; 3]) -> bool {
        // It is too small for the first or last map if that is more than 1.5 times as large as the others.
        if [maps[0], maps[2]].iter().any(|&pixels| pixels * 2 > self.smapsize * 3) {
            return false;
        }
        match self.dx10_minmax_sm {
            min_max::ON => true,
            min_max::WITH_SHAFTS => has_shafts,
            min_max::DETECT => has_shafts && area >= self.minmax_area,
            _ => false,
        }
    }
}

impl ScreenSpaceShaders {
    /// What the game finds counts, not the name of the mod.
    fn find(has: impl Fn(&str) -> bool) -> Self {
        if !has("r3\\screenspace_common.h") {
            return Self::default();
        }
        let pixel = |name: &CStr| has(&format!("{}.ps", name.to_string_lossy()));
        // Every picture of 24 goes through this one, and 23 does not have it.
        let is_24 = pixel(c"r3\\ssfx_upscale_pos");
        Self {
            core: true,
            is_24,
            rain: pixel(c"r3\\effects_rain_splash"),
            blood: pixel(c"r3\\effects_wallmark_blood"),
            branches: pixel(c"r3\\deffer_tree_branch_aref_bump-hq"),
            hud_raindrops: pixel(c"r3\\deffer_base_hud_bump"),
            ssr: pixel(c"r3\\ssfx_ssr"),
            terrain: pixel(c"r3\\deffer_terrain_high_flat_d"),
            volumetric: pixel(c"r3\\ssfx_volumetric_blur"),
            water: pixel(c"r3\\ssfx_water"),
            ice: is_24 && pixel(c"r3\\ssfx_ice"),
            ao: pixel(c"r3\\ssfx_ao"),
            il: pixel(c"r3\\ssfx_il"),
            sss: pixel(c"r3\\ssfx_sss"),
            bloom: pixel(c"r3\\ssfx_bloom"),
            taa: pixel(c"r3\\ssfx_taa"),
            fog: pixel(c"r3\\ssfx_fog_scattering"),
            motionblur: pixel(c"r3\\ssfx_motion_blur"),
            motionvectors: has("r3\\screenspace_mvectors.h"),
            glass: pixel(c"r3\\ssfx_glass"),
        }
    }
    fn lines(&self) -> Vec<String> {
        let version = if self.is_24 { "24" } else if self.core { "23" } else { "none" };
        let parts = [
            ("CORE", self.core),
            ("HUD SHADER", self.hud_raindrops),
            ("MOTION VECTORS SHADER", self.motionvectors),
            ("RAIN SHADER", self.rain),
            ("BLOOD SHADER", self.blood),
            ("BRANCHES SHADER", self.branches),
            ("SSR SHADER", self.ssr),
            ("TERRAIN SHADER", self.terrain),
            ("VOLUMETRIC SHADER", self.volumetric),
            ("WATER SHADER", self.water),
            ("ICE SHADER", self.ice),
            ("AO SHADER", self.ao),
            ("IL SHADER", self.il),
            ("SSS SHADER", self.sss),
            ("BLOOM SHADER", self.bloom),
            ("FOG SHADER", self.fog),
            ("GLASS SHADER", self.glass),
            ("MOTION BLUR SHADER", self.motionblur),
            ("TAA SHADER", self.taa),
        ];
        let first = ["- Supports SSS UPDATE 24 Hotfix1 - MT [ Release ], and SSS UPDATE 23".to_string(), format!("- SSS VERSION FOUND: {version}")];
        first.into_iter().chain(parts.map(|(part, is)| format!("- SSS {part} INSTALLED {}", is as u32))).collect()
    }
}

/// Place `index` of the row of Halton for `base`, between 0 and 1: numbers that fill the space evenly
fn halton(mut index: i32, base: i32) -> f32 {
    let (mut f, mut r) = (1.0f32, 0.0f32);
    while index > 0 {
        f /= base as f32;
        r += f * (index % base) as f32;
        index /= base;
    }
    r
}

// ---- C interface, only for rigs: xr_rs_options.h of oracle/common/last_layers.sh ----

/// `vendor`, `level`: of the graphics card. The settings and the engine are there.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_renderer_options(vendor: u32, level: u32, to: &mut Options) {
    let wishes = Wishes::now(vendor, level);
    let ssfx = ScreenSpaceShaders::find(|name| game::files().exists(Some(c"$game_shaders$"), name.as_bytes()));
    let engine = engine();
    engine.say("* HWDST/PCF supported and used");
    engine.say(if wishes.no_ram_textures { "* Managed textures disabled" } else { "* Managed textures enabled" });
    for line in ssfx.lines() {
        engine.say(line);
    }
    *to = Options::new(&wishes, ssfx);
}
/// `area`: of the screen in pixels
#[no_mangle]
pub extern "C" fn xr_rs_renderer_uses_min_max(options: &Options, area: u32, has_shafts: bool) -> bool {
    options.uses_min_max(area, has_shafts, [0; 3])
}
/// So many pictures are taken in other places before it begins again.
const PLACES: usize = 72;
/// Where within a pixel the picture of this frame is taken, for smoothing over time
pub(super) fn jitter(frame: u32) -> [f32; 2] {
    let i = (frame % PLACES as u32) as i32 + 1;
    [halton(i, 2) - 0.5, halton(i, 3) - 0.5]
}
/// All of these places, for the shaders
#[no_mangle]
pub extern "C" fn xr_rs_renderer_jitter(to: &mut [[f32; 2]; PLACES]) {
    for (frame, to) in (0..).zip(to) {
        *to = jitter(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size_of::<Options>(), 72);
    }
    #[test]
    fn places_fill_evenly() {
        assert_eq!([1, 2, 3, 4].map(|i| halton(i, 2)), [0.5, 0.25, 0.75, 0.125]);
    }
}

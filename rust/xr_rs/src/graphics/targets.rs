//! The pictures that the renderer draws into, and the shaders it draws whole pictures and lights with: which of them there
//! are with the settings of now, how large they are and what they are made of.
//! Ported from the constructor of `CRenderTarget`, which begins with the table of all of them, [`Kept`]: by their numbers,
//! those of `passes::canvas`, and after them those that no pass asks for ([`MoreTarget`], [`MoreShader`]). `renderer/screen_things.rs`
//! has it.

use super::blenders::effects::Effect;
use super::options::{NVIDIA, Options};
use super::passes::canvas::{Shader, Target};
use super::library::{xr_rs_shader_effect, xr_rs_shader_get};
use super::shared::Held;
use super::target::{self, Wish};
use crate::gpu::dx11::card_orders::Orders;
use crate::math::{Matrix, Vec3};
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};

/// They follow the last [`Target`].
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MoreTarget {
    MsaaDepth = Target::Screen as u32 + 1,
    UpscaledDepth,
    SecondView,
    FakeScope,
    Page,
    IconsDepth,
    LampShadows,
    SunShadows0,
    SunShadows1,
    SunShadows2,
    LumOld,
}
/// They follow the last [`Shader`]. Those that end with a 0 are eight in a row,
/// one for each sample of a pixel.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MoreShader {
    Sun = Shader::Menu as u32 + 1,
    SunBeams,
    SunBeamsMinMax,
    LampPoint,
    LampSpot,
    LampReflected,
    LampBeams,
    Rain,
    SssWaterMirror,
    ScopeMask,
    ScopeBorder,
    SssIce,
    Sun0,
    LampMask0 = MoreShader::Sun0 as u32 + 8,
    LampPoint0 = MoreShader::Sun0 as u32 + 16,
    LampSpot0 = MoreShader::Sun0 as u32 + 24,
    LampReflected0 = MoreShader::Sun0 as u32 + 32,
    Rain0 = MoreShader::Sun0 as u32 + 40,
}

/// `D3DFORMAT`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    /// `A8R8G8B8`
    Plain = 21,
    /// `A2R10G10B10`, which here stands for the `R10G10B10A2_UNORM` of a screen with HDR
    Screen10 = 35,
    /// `L8`
    Gray = 50,
    /// `D24S8`
    DepthStencil = 75,
    /// `D24X8`
    Depth = 77,
    /// `D32F_LOCKABLE`
    DepthFloat = 82,
    /// `R16F`
    Half1 = 111,
    /// `G16R16F`
    Half2 = 112,
    /// `A16B16G16R16F`
    Half4 = 113,
    /// `R32F`
    Float1 = 114,
}

/// `XrRsTargetsAsk`: what decides
#[repr(C)]
pub struct Ask<'a> {
    pub options: &'a Options,
    /// `Device.dwWidth` and `dwHeight`
    pub screen: [u32; 2],
    /// What the scene is drawn with, and what it is made as large as in the end
    pub real: [u32; 2],
    pub target: [u32; 2],
    /// Of the picture with the icons of items. No samples: it is not used
    pub icons: [u32; 2],
    pub icons_samples: u32,
    /// Of the graphics card
    pub vendor: u32,
    /// How much is done for the shade in corners. It may change without new options.
    pub ssao: u32,
    /// 0 or less: as large as the shadows of lamps
    pub sun_shadow_sizes: [f32; 3],
}
const SMALLER_ONES: u32 = u32::MAX;
/// `XrRsNewShader`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NewShader {
    /// `RenderEffect`, or -1: a shader of a script or of shaders.xr, by its name
    effect: i32,
    /// Of a pixel, -1 for all
    sample: i32,
    name: *const c_char,
    picture: *const c_char,
}
/// One that is not there with the settings of now is null.
#[repr(C)]
pub struct Kept {
    targets: [*mut target::Target; TARGETS],
    shaders: [*mut super::shaders::Shader; SHADERS],
    /// Of what is drawn to now
    pub size: [u32; 2],
    /// From in front of the camera to the last picture; the projection of now; from in front of the camera then to now
    pub previous: Matrix,
    pub current: Matrix,
    pub previous_to_current: Matrix,
    pub camera_before: Vec3,
}
const TARGETS: usize = MoreTarget::LumOld as usize + 1;
const SHADERS: usize = MoreShader::Rain0 as usize + 8;

impl Kept {
    /// Nothing is there yet.
    fn none() -> Box<Self> {
        // SAFETY: addresses that may be null, and numbers
        unsafe { Box::new(core::mem::zeroed()) }
    }
    /// Another shader instead of the one that was there
    pub(super) fn set_shader(&mut self, number: u32, shader: Held<super::shaders::Shader>) {
        let before = core::mem::replace(&mut self.shaders[number as usize], shader.give());
        // SAFETY: the table has a count of each.
        drop(unsafe { Held::over(before) });
    }
    /// All are given back.
    /// # Safety
    /// Nobody draws, and `host` is as for [`Ask::make`].
    pub(super) unsafe fn free(&mut self, host: &target::Host) {
        for shader in &mut self.shaders {
            drop(Held::over(core::mem::replace(shader, null_mut())));
        }
        for target in &mut self.targets {
            target::drop_one(host, core::mem::replace(target, null_mut()));
        }
    }
    /// By the number of a [`Target`] or a [`MoreTarget`]
    /// # Safety
    /// Not longer than until the renderer goes
    pub unsafe fn target<'a>(&self, number: u32) -> Option<&'a target::Target> {
        self.targets[number as usize].as_ref()
    }
    /// Each is the other from now on.
    pub fn swap(&mut self, a: u32, b: u32) {
        self.targets.swap(a as usize, b as usize);
    }
    /// By the number of a [`Shader`] or a [`MoreShader`]
    /// # Safety
    /// As [`Kept::target`]
    pub unsafe fn shader<'a>(&self, number: u32) -> Option<&'a super::shaders::Shader> {
        self.shaders[number as usize].as_ref()
    }
}

/// `XrRsTargetsHost`: makes them
#[repr(C)]
pub struct Host<'a> {
    kept: *mut Kept,
    targets: &'a target::Host,
    card: Orders,
    /// Counted for us
    shader: extern "C-unwind" fn(what: &NewShader) -> *mut super::shaders::Shader,
}

impl Host<'_> {
    fn shader(&self, number: u32, effect: Option<(Effect, i32)>, name: &'static CStr, picture: Option<&'static CStr>) {
        let (effect, sample) = effect.map_or((-1, -1), |(effect, sample)| (effect as i32, sample));
        let what = NewShader {
            effect,
            sample,
            name: name.as_ptr(),
            picture: picture.map_or(null(), CStr::as_ptr),
        };
        let made = (self.shader)(&what);
        // SAFETY: the table is C++'s, and nobody else has it before the constructor has ended
        unsafe { (*self.kept).shaders[number as usize] = made }
    }
    fn effect(&self, number: Shader, effect: Effect, name: &'static CStr) {
        self.shader(number as u32, Some((effect, -1)), name, None);
    }
    fn named(&self, number: u32, name: &'static CStr) {
        self.shader(number, None, name, None);
    }
    fn target(&self, number: u32, name: &'static CStr, size: [u32; 2], format: Format, samples: u32) {
        self.make(number, name, size, format, samples, false);
    }
    fn make(&self, number: u32, name: &'static CStr, size: [u32; 2], format: Format, samples: u32, unordered: bool) {
        // SAFETY: as for shaders
        unsafe { (*self.kept).targets[number as usize] = target::make(self.targets, name, &Wish { size, format: format as u32, samples, unordered, mips: false }) }
    }
}

/// By its effect, or by its name
extern "C-unwind" fn made(what: &NewShader) -> *mut super::shaders::Shader {
    // SAFETY: the names are ours.
    unsafe {
        match u32::try_from(what.effect) {
            Ok(effect) => xr_rs_shader_effect(effect, what.sample, what.picture),
            Err(_) => xr_rs_shader_get(what.name, what.picture),
        }
    }
}

impl Ask<'_> {
    /// All targets, then all shaders, whose passes ask for the targets by name
    pub(super) fn make(&self, targets: &target::Host, card: Orders) -> Box<Kept> {
        let mut kept = Kept::none();
        xr_rs_targets_make(self, &Host { kept: &mut *kept, targets, card, shader: made });
        kept
    }
    fn msaa(&self) -> bool {
        self.options.dx10_msaa
    }
    /// Of a pixel of the scene
    fn samples(&self) -> u32 {
        if self.msaa() { self.options.dx10_msaa_samples } else { 1 }
    }
    /// The shade in corners comes from a compute shader.
    fn computes_ssao(&self) -> bool {
        self.options.ssao_hdao && self.ssao > 3
    }
    /// How many shaders it takes to draw all samples of a pixel
    fn samples_apart(&self) -> i32 {
        match (self.msaa(), self.options.dx10_msaa_opt) {
            (false, _) => 0,
            (true, true) => 1,
            (true, false) => self.samples() as i32,
        }
    }

    fn targets(&self, host: &Host) {
        use Format::*;
        use MoreTarget as M;
        use Target as T;
        let (real, target, samples) = (self.real, self.target, self.samples());
        let part = |n: u32| [real[0] / n, real[1] / n];
        let colors = if self.options.dx11_hdr10 { Half4 } else { Plain };
        let shown = if self.options.dx11_hdr10 { Screen10 } else { Plain };
        let one = |number: Target, name, size, format| host.target(number as u32, name, size, format, 1);
        let all = |number: Target, name, format| host.target(number as u32, name, real, format, samples);

        all(T::Position, c"$user$position", Half4);
        if self.msaa() {
            host.target(M::MsaaDepth as u32, c"$user$msaadepth", real, DepthStencil, samples);
        }
        host.target(M::UpscaledDepth as u32, c"$user$temp_zb", target, DepthStencil, 1);
        all(T::Color, c"$user$albedo", colors);
        all(T::Accumulator, c"$user$accum", Half4);
        one(T::Generic0, c"$user$generic0", real, colors);
        one(T::Generic1, c"$user$generic1", real, colors);
        one(T::Generic, c"$user$generic", real, colors);
        host.target(M::FakeScope as u32, c"$user$scopeRT", real, Plain, 1);
        all(T::Heat, c"$user$heat", Plain);
        all(T::GenericTemp, c"$user$generic_temp", colors);
        one(T::Dof, c"$user$dof", target, colors);
        host.target(M::SecondView as u32, c"$user$viewport2", real, shown, 1);
        host.target(M::Page as u32, c"$user$ui", target, shown, 1);

        if self.icons_samples > 0 {
            one(T::Icons, c"$user$ui_3d_icons", self.icons, Plain);
            one(T::IconsRaw, c"$user$ui_3d_icons_raw", self.icons, Plain);
            if self.icons_samples > 1 {
                host.target(T::IconsRawMsaa as u32, c"$user$ui_3d_icons_raw_msaa", self.icons, Plain, self.icons_samples);
            }
            host.target(M::IconsDepth as u32, c"$user$ui_3d_icons_depth", self.icons, DepthStencil, self.icons_samples);
        }
        if self.options.dx11_hdr10 {
            one(T::Hdr0, c"$user$hdr10_halfres0", part(2), Half4);
            one(T::Hdr1, c"$user$hdr10_halfres1", part(2), Half4);
        }
        one(T::Sunshafts0, c"$user$sun_shafts0", real, Plain);
        one(T::Sunshafts1, c"$user$sun_shafts1", real, Plain);
        one(T::BlurH2, c"$user$blur_h_2", part(2), Plain);
        one(T::Blur2, c"$user$blur_2", part(2), Plain);
        one(T::BlurH4, c"$user$blur_h_4", part(4), Plain);
        one(T::Blur4, c"$user$blur_4", part(4), Plain);
        one(T::BlurH8, c"$user$blur_h_8", part(8), Plain);
        one(T::Blur8, c"$user$blur_8", part(8), Plain);
        one(T::PpBloom, c"$user$pp_bloom", real, Plain);

        self.sss_targets(host);

        if self.msaa() {
            all(T::Generic0Msaa, c"$user$generic0_r", colors);
            all(T::Generic1Msaa, c"$user$generic1_r", colors);
        }
        if self.options.advancedpp {
            all(T::Generic2, c"$user$generic2", Half4);
        }

        let shadows = [self.options.smapsize; 2];
        let depth = if self.options.smap_format == DepthFloat as u32 { DepthFloat } else { Depth };
        host.target(M::LampShadows as u32, c"$user$smap_depth", shadows, depth, 1);
        if self.options.ssfx.is_24 {
            // The first part of the shadows of the sun is what is near.
            let parts = [(M::SunShadows0, c"$user$sun_smap_depth0"), (M::SunShadows1, c"$user$sun_smap_depth1"), (M::SunShadows2, c"$user$sun_smap_depth2")];
            for ((number, name), wished) in parts.into_iter().zip(self.sun_shadow_sizes) {
                let size = if wished > 0. { [(wished as u32).clamp(512, 4096); 2] } else { shadows };
                host.target(number as u32, name, size, depth, 1);
            }
        }
        if self.options.dx10_minmax_sm != 0 {
            one(T::MinMax, c"$user$smap_depth_minmax", [self.options.smapsize / 4; 2], Float1);
        }

        one(T::Bloom1, c"$user$bloom1", [256; 2], Plain);
        one(T::Bloom2, c"$user$bloom2", [256; 2], Plain);
        one(T::SmaaEdges, c"$user$smaa_edgetex", self.screen, Plain);
        one(T::SmaaBlend, c"$user$smaa_blendtex", self.screen, Plain);
        one(T::Lum64, c"$user$lum_t64", [64; 2], Half4);
        one(T::Lum8, c"$user$lum_t8", [8; 2], Half4);
        // They take turns: how bright the last picture was, and this one
        host.target(M::LumOld as u32, c"$user$luminance_0", [1; 2], Float1, 1);
        one(T::LumNew, c"$user$luminance_1", [1; 2], Float1);
        if self.options.ssao_opt_data {
            let format = if self.vendor == NVIDIA { Float1 } else { Half1 };
            let smaller = 1 + self.options.ssao_half_data as u32;
            one(T::HalfDepth, c"$user$half_depth", self.screen.map(|n| n / smaller), format);
        }
        if self.computes_ssao() {
            host.make(T::Ssao as u32, c"$user$ssao_temp", self.screen, Half1, 1, true);
        }
    }

    /// Screen Space Shaders. Many are there without them too: shaders of other mods ask for them by name.
    fn sss_targets(&self, host: &Host) {
        use Format::*;
        use Target as T;
        let (real, target, samples) = (self.real, self.target, self.samples());
        let part = |n: u32| [real[0] / n, real[1] / n];
        let colors = if self.options.dx11_hdr10 { Half4 } else { Plain };
        let one = |number: Target, name, size, format| host.target(number as u32, name, size, format, 1);
        let all = |number: Target, name, format| host.target(number as u32, name, real, format, samples);

        if self.options.ssfx.is_24 {
            one(T::SceneFinal, c"$user$scene_final", target, colors);
            // What enlarges the picture is a compute shader.
            host.make(T::SceneAa as u32, c"$user$scene_aa", target, colors, 1, true);
            one(T::UpscaledPos, c"$user$upscaled_pos", target, Half4);
            one(T::UpscaledHeat, c"$user$upscaled_heat", target, Plain);
            // Place, depth and heat; hands and how long something moves
            one(T::UpscaledPosBefore, c"$user$upscaled_pos_pv", target, Half4);
            one(T::UpscaledDataBefore, c"$user$upscaled_data_pv", target, Plain);
            one(T::ScopeMask, c"$user$3dssmask", target, Gray);
        }
        if self.options.ssfx.core {
            host.target(T::SssTaaData as u32, c"$user$ssfx_rt_ssfx_taa_data", target, Half4, samples);
            one(T::SssTaaBefore, c"$user$ssfx_taa_pv_frame", real, colors);
        }
        all(T::MotionVectors, c"$user$ssfx_motion_vectors", Half4);
        one(T::Sss, c"$user$ssfx", real, Plain);
        one(T::SssTemp, c"$user$ssfx_temp", real, Plain);
        one(T::SssTemp2, c"$user$ssfx_temp2", real, Plain);
        one(T::SssTemp3, c"$user$ssfx_temp3", real, Plain);
        one(T::SssPosSpecial, c"$user$ssfx_pos_special", real, Half4);
        all(T::SssAccum, c"$user$ssfx_accum", Half4);
        one(T::SssSsr, c"$user$ssfx_ssr", real, Plain);
        one(T::SssWater, c"$user$ssfx_water", real, Plain);
        one(T::SssAo, c"$user$ssfx_ao", real, Plain);
        one(T::SssIl, c"$user$ssfx_il", real, Plain);
        if self.options.ssfx.sss {
            one(T::SssShadows, c"$user$ssfx_sss", real, Plain);
            one(T::SssLamps, c"$user$ssfx_sss_ext", real, Plain);
            one(T::SssLamps2, c"$user$ssfx_sss_ext2", real, Plain);
            one(T::SssLampsTemp, c"$user$ssfx_sss_tmp", real, Plain);
        }
        if self.options.ssfx.bloom {
            one(T::SssBloom1, c"$user$ssfx_bloom1", part(2), Half4);
            all(T::SssBloomEmissive, c"$user$ssfx_bloom_emissive", Plain);
            one(T::SssBloomLens, c"$user$ssfx_bloom_lens", part(4), Plain);
            // Smaller and smaller, and back again
            one(T::SssBloom2, c"$user$ssfx_bloom_tmp2", part(2), Half4);
            one(T::SssBloom4, c"$user$ssfx_bloom_tmp4", part(4), Half4);
            one(T::SssBloom8, c"$user$ssfx_bloom_tmp8", part(8), Half4);
            one(T::SssBloom16, c"$user$ssfx_bloom_tmp16", part(16), Half4);
            one(T::SssBloom32, c"$user$ssfx_bloom_tmp32", part(32), Half4);
            one(T::SssBloom64, c"$user$ssfx_bloom_tmp64", part(64), Half4);
            one(T::SssBloom32Up, c"$user$ssfx_bloom_tmp32_2", part(32), Half4);
            one(T::SssBloom16Up, c"$user$ssfx_bloom_tmp16_2", part(16), Half4);
            one(T::SssBloom8Up, c"$user$ssfx_bloom_tmp8_2", part(8), Half4);
            one(T::SssBloom4Up, c"$user$ssfx_bloom_tmp4_2", part(4), Half4);
        }
        one(T::SssVolumetric, c"$user$ssfx_volumetric", part(8), Half4);
        one(T::SssVolumetricTemp, c"$user$ssfx_volumetric_tmp", part(8), Half4);
        one(T::SssRain, c"$user$ssfx_rain", part(8), Plain);
        one(T::SssRipplesBefore, c"$user$ssfx_rain_ripples_prev", [512; 2], Half2);
        host.target(T::SssRipples as u32, c"$user$ssfx_rain_ripples", [512; 2], Half2, SMALLER_ONES);
        host.target(T::SssTerrainHeight as u32, c"$user$ssfx_terrain_h", [2048; 2], Plain, SMALLER_ONES);
        let (waves, waves_samples) = if self.options.ssfx.is_24 { ([256; 2], SMALLER_ONES) } else { ([512; 2], 1) };
        host.target(T::SssWaves as u32, c"$user$ssfx_water_waves", waves, Plain, waves_samples);
        one(T::SssWavesTemp, c"$user$ssfx_water_waves_tmp", [256; 2], Plain);
        all(T::SssPosBefore, c"$user$ssfx_prev_p", Half4);
    }

    fn shaders(&self, host: &Host) {
        use Effect as E;
        use MoreShader as M;
        use Shader as S;
        const SPOT: &CStr = c"lights\\lights_spot01";
        for (number, effect, name) in [
            (S::HdrBloomDown, E::HdrBloomDown, c"hdr10_bloom_downsample"),
            (S::HdrBloomBlur, E::HdrBloomBlur, c"hdr10_bloom_blur"),
            (S::HdrBloomUp, E::HdrBloomUp, c"hdr10_bloom_upsample"),
            (S::HdrFlareDown, E::HdrFlareDown, c"hdr10_lens_flare_downsample"),
            (S::HdrFlareMake, E::HdrFlareGhosts, c"hdr10_lens_flare_fgen"),
            (S::HdrFlareBlur, E::HdrFlareBlur, c"hdr10_lens_flare_blur"),
            (S::HdrFlareUp, E::HdrFlareUp, c"hdr10_lens_flare_upsample"),
            (S::Sunshafts, E::SunShafts, c"r2\\sunshafts"),
            (S::Blur, E::Blur, c"r2\\blur"),
            (S::PpBloom, E::ColorBloom, c"r2\\pp_bloom"),
            (S::Dof, E::Focus, c"r2\\dof"),
            (S::Drops, E::MaskDrops, c"r2\\gasmask_drops"),
            (S::Dudv, E::MaskGlass, c"r2\\gasmask_dudv"),
            (S::NightVision, E::NightVision, c"r2\\nightvision"),
            (S::FakeScope, E::FakeScope, c"r2\\fakescope"),
            (S::HeatVision, E::HeatVision, c"r2\\heatvision"),
            (S::Lut, E::ColorTable, c"r2\\lut"),
        ] {
            host.effect(number, effect, name);
        }
        if self.icons_samples > 0 {
            host.named(S::Icons as u32, c"ui_icons_pp");
        }
        host.effect(S::Occlusion, E::LampSeen, c"r2\\occq");

        host.named(S::SssPosSpecial as u32, c"ssfx_special_pos");
        for (number, effect, name) in [
            (S::SssFog, E::SsfxFog, c"ssfx_fog_scattering"),
            (S::SssMotionBlur, E::SsfxMotionBlur, c"ssfx_motion_blur"),
            (S::SssTaa, E::SsfxTaa, c"ssfx_taa"),
            (S::SssRain, E::SsfxRain, c"ssfx_rain"),
            (S::SssBloom, E::SsfxBloom, c"ssfx_bloom"),
            (S::SssBloomLens, E::SsfxBloomLens, c"ssfx_bloom_flares"),
            (S::SssBloomDown, E::SsfxBloomDown, c"ssfx_bloom_downsample"),
            (S::SssBloomUp, E::SsfxBloomUp, c"ssfx_bloom_upsample"),
            (S::SssLamps, E::SsfxContactMore, c"ssfx_sss_ext"),
            (S::SssShadows, E::SsfxContact, c"ssfx_sss"),
            (S::SssSsr, E::SsfxMirror, c"ssfx_ssr"),
            (S::SssVolumetric, E::SsfxBeams, c"ssfx_volumetric_blur"),
        ] {
            host.effect(number, effect, name);
        }
        host.named(M::SssWaterMirror as u32, c"ssfx_water_ssr");
        host.effect(S::SssWater, E::SsfxWater, c"ssfx_water_blur");
        host.effect(S::SssAo, E::SsfxShade, c"ssfx_ao");
        host.named(M::ScopeMask as u32, c"ssfx_3dss_mask");
        host.named(M::ScopeBorder as u32, c"ssfx_3dss_border");
        host.effect(S::SssUpscale, E::SsfxUpscale, c"ssfx_upscale_pos");
        if self.options.ssfx.ice {
            host.named(M::SssIce as u32, c"ssfx_ice");
        }

        // The sun
        let apart = self.samples_apart();
        let whole = |number: MoreShader, effect, name, picture| host.shader(number as u32, Some((effect, -1)), name, picture);
        let sample = |first: MoreShader, i: i32, effect, name, picture| host.shader(first as u32 + i as u32, Some((effect, i)), name, picture);
        if self.options.dx10_minmax_sm != 0 {
            host.effect(S::MinMax, E::ShadowsRange, c"null");
        }
        host.effect(S::LampMask, E::LampMask, c"r3\\accum_mask");
        whole(M::Sun, E::Sun, c"r3\\accum_direct", None);
        for i in 0..apart {
            sample(M::Sun0, i, E::Sun, c"r3\\accum_direct", None);
            sample(M::LampMask0, i, E::LampMask, c"r3\\accum_direct", None);
        }
        if self.options.advancedpp {
            host.named(M::SunBeams as u32, c"accum_volumetric_sun_nomsaa");
            if self.options.dx10_minmax_sm != 0 {
                host.named(M::SunBeamsMinMax as u32, c"accum_volumetric_sun_nomsaa_minmax");
            }
        }

        whole(M::Rain, E::Rain, c"null", None);
        for i in 0..apart {
            sample(M::Rain0, i, E::Rain, c"null", None);
            sample(M::LampSpot0, i, E::LampSpot, c"r2\\accum_spot_s", Some(SPOT));
            sample(M::LampPoint0, i, E::LampPoint, c"r2\\accum_point_s", None);
            host.shader(S::CombineMsaa0 as u32 + i as u32, Some((E::Combine, i)), c"r2\\combine", None);
        }
        if self.msaa() {
            host.effect(S::MsaaEdges, E::MsaaEdges, c"null");
        }

        // Lamps
        whole(M::LampPoint, E::LampPoint, c"r2\\accum_point_s", None);
        whole(M::LampSpot, E::LampSpot, c"r2\\accum_spot_s", Some(SPOT));
        host.shader(M::LampBeams as u32, None, c"accum_volumetric", Some(SPOT));
        whole(M::LampReflected, E::LampReflected, c"r2\\accum_refl", None);
        for i in 0..apart {
            sample(M::LampReflected0, i, E::LampReflected, c"null", None);
        }

        host.effect(S::Bloom, E::Bloom, c"r2\\bloom");
        if self.msaa() {
            host.effect(S::BloomMsaa, E::Bloom, c"r2\\bloom");
            host.effect(S::PostMsaa, E::Postprocess, c"r2\\post");
        }
        host.effect(S::Smaa, E::Smaa, c"r3\\smaa");
        host.effect(S::Luminance, E::Luminance, c"r2\\luminance");
        if self.options.ssao_opt_data {
            host.effect(S::Ssao, E::Ssao, c"r2\\ssao");
        }
        if self.computes_ssao() {
            host.effect(S::Hdao, E::SsaoCompute, c"r2\\ssao");
            if self.msaa() {
                host.effect(S::HdaoMsaa, E::SsaoComputeMsaa, c"r2\\ssao");
            }
        }
        host.effect(S::Combine, E::Combine, c"r2\\combine");
        host.named(S::CombineVolumetric as u32, c"combine_volumetric");
        host.named(S::Post as u32, c"postprocess");
        host.named(S::Menu as u32, c"distort");
    }
}

const _: () = assert!(size_of::<Ask>() == 64 && size_of::<NewShader>() == 24 && size_of::<Host>() == 32);
const _: () = assert!(size_of::<Kept>() == 8 * (TARGETS + SHADERS) + 8 + 3 * 64 + 12 + 4);

/// See [`Ask::make`]. The rig calls it with a host of its own.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_targets_make(ask: &Ask, host: &Host) {
    ask.targets(host);
    ask.shaders(host);
    // Nothing is known yet of how bright a picture was.
    const GRAY: f32 = 127.0 / 255.0;
    for number in [MoreTarget::LumOld as u32, Target::LumNew as u32] {
        // SAFETY: they were just made
        unsafe {
            if let Some(target) = (*host.kept).target(number) {
                host.card.clear_colours(target.is.colours, [GRAY; 4]);
            }
        }
    }
}

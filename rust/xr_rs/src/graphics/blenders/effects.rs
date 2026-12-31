//! What the renderer draws by itself: light, sky, bloom, fog, water, and all that is done to the whole
//! screen. Ported from `src/Layers/xrRenderPC_R4/blender_*.cpp`, `dx10RainBlender.cpp`,
//! `dx10MSAABlender.cpp` and `dx103DFluidBlenders.cpp`.
//!
//! A shader that has no use for one of the names is not told of it, so an effect can list more than a
//! mod's shader reads.

use super::names::*;
use super::options::{BLEND_LIGHT, MSAA, SSFX_24};
use super::*;

macro_rules! effects {
    ($($name:ident)*) => {
        /// `Effect` in `xr_rs_blenders.h`, in the same order
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum Effect { $($name),* }
        impl Effect {
            pub const ALL: &'static [Effect] = &[$(Effect::$name),*];
        }
    };
}
effects! {
    LampSeen LampMask Sun LampPoint LampSpot LampReflected LampBeams
    Bloom Postprocess Luminance Combine Ssao SsaoCompute SsaoComputeMsaa ShadowsRange MsaaEdges Rain
    SunShafts Blur ColorBloom Focus MaskDrops MaskGlass NightVision FakeScope HeatVision ColorTable Smaa
    HdrBloomDown HdrBloomBlur HdrBloomUp HdrFlareDown HdrFlareGhosts HdrFlareBlur HdrFlareUp
    SsfxFog SsfxMotionBlur SsfxTaa SsfxRain SsfxWater SsfxBloom SsfxBloomLens SsfxBloomDown SsfxBloomUp
    SsfxContactMore SsfxContact SsfxMirror SsfxBeams SsfxShade SsfxUpscale SsfxGround
    Sky HiddenDepth
    FogAdvect FogVelocity FogSimulate FogObstacles FogEmitter FogBack FogDraw
}

const PLACE: Picture = (c"s_position", POSITION);
const DIFFUSE: Picture = (c"s_diffuse", COLOR);
const SHINES: Picture = (c"s_material", MATERIAL);
const LIT: Picture = (c"s_accumulator", LIGHT);
const MOVES: Picture = (c"s_motion_vectors", MOTION);
const BEFORE: Picture = (c"s_prev_pos", POSITION_BEFORE);
const BLURRED: [Picture; 3] = [(c"s_blur_2", BLUR_2), (c"s_blur_4", BLUR_4), (c"s_blur_8", BLUR_8)];
const SKIES: [Picture; 4] = [(c"env_s0", CUBE_0), (c"env_s1", CUBE_1), (c"sky_s0", SKY_0), (c"sky_s1", SKY_1)];
const COLOR_TABLES: Picture = (c"s_lut_atlas", c"shaders\\lut_atlas");
const BLUE_NOISE: &CStr = c"fx\\blue_noise";

/// The usual three
const SCREEN: [&CStr; 3] = [BASE, NEAREST, TARGET];
const SMOOTH_3: [&CStr; 3] = [TARGET, NEAREST, LINEAR];
const SMOOTH_4: [&CStr; 4] = [POINT, LINEAR, TARGET, NEAREST];

impl<'a> Recorder<'a> {
    /// A pass with these, and nothing else to say
    fn draw(&mut self, pass: Pass, pictures: &[Picture], samplers: &[&CStr]) {
        self.pass(pass);
        self.textures(pictures);
        self.samplers(samplers);
        self.end();
    }
    /// `jitter()`
    fn grain(&mut self) {
        self.textures(&[
            (c"jitter0", GRAIN),
            (c"jitter1", c"$user$jitter_1"),
            (c"jitter2", c"$user$jitter_2"),
            (c"jitter3", c"$user$jitter_3"),
            (c"jitter4", c"$user$jitter_4"),
            (c"jitterMipped", c"$user$jitter_mipped"),
        ]);
        self.sampler(GRAINS);
    }
    /// The picture so far, after edges were smoothed or the picture was made larger, if that is done
    fn scene(&self) -> &'static CStr {
        if self.has(SSFX_24) {
            SMOOTH
        } else {
            SCENE
        }
    }
    fn scene_position(&self) -> &'static CStr {
        if self.has(SSFX_24) {
            LARGE_POSITION
        } else {
            POSITION
        }
    }
    /// The sun's shadows: near, middle, far
    fn sun_shadows(&self, part: usize) -> &'static CStr {
        if self.has(SSFX_24) {
            SUN_SHADOWS[part]
        } else {
            SHADOWS
        }
    }
}

/// Tells the recorder of one of the six ways to draw an effect. Most have fewer.
pub(super) fn make(r: &mut Recorder, effect: Effect) {
    use Effect::*;
    match effect {
        LampSeen => lamp_seen(r),
        LampMask => lamp_mask(r),
        Sun => sun(r),
        LampPoint => lamp(r, false),
        LampSpot => lamp(r, true),
        LampReflected => lamp_reflected(r),
        LampBeams => lamp_beams(r),
        Bloom => bloom(r),
        Postprocess => postprocess(r),
        Luminance => luminance(r),
        Combine => combine(r),
        Ssao => ssao(r),
        SsaoCompute => ssao_compute(r, c"ssao_hdao"),
        SsaoComputeMsaa => ssao_compute(r, c"ssao_hdao_msaa"),
        ShadowsRange => shadows_range(r),
        MsaaEdges => msaa_edges(r),
        Rain => rain(r),
        SunShafts => sun_shafts(r),
        Blur => blur(r),
        ColorBloom => color_bloom(r),
        Focus => focus(r),
        MaskDrops => mask_drops(r),
        MaskGlass => mask_glass(r),
        NightVision => night_vision(r),
        FakeScope => fake_scope(r),
        HeatVision => heat_vision(r),
        ColorTable => color_table(r),
        Smaa => smaa(r),
        HdrBloomDown => hdr_down(r, c"hdr10_bloom_downsample"),
        HdrBloomBlur => hdr_blur(r, c"hdr10_bloom_blur"),
        HdrBloomUp => hdr_up(r, c"hdr10_bloom_upsample"),
        HdrFlareDown => hdr_down(r, c"hdr10_lens_flare_downsample"),
        HdrFlareGhosts => hdr_blur(r, c"hdr10_lens_flare_fgen"),
        HdrFlareBlur => hdr_blur(r, c"hdr10_lens_flare_blur"),
        HdrFlareUp => hdr_up(r, c"hdr10_lens_flare_upsample"),
        SsfxFog => ssfx_fog(r),
        SsfxMotionBlur => ssfx_motion_blur(r),
        SsfxTaa => ssfx_taa(r),
        SsfxRain => ssfx_rain(r),
        SsfxWater => ssfx_water(r),
        SsfxBloom => ssfx_bloom(r),
        SsfxBloomLens => ssfx_bloom_lens(r),
        SsfxBloomDown => ssfx_bloom_down(r),
        SsfxBloomUp => ssfx_bloom_up(r),
        SsfxContactMore => ssfx_contact_more(r),
        SsfxContact => ssfx_contact(r),
        SsfxMirror => ssfx_mirror(r),
        SsfxBeams => ssfx_beams(r),
        SsfxShade => ssfx_shade(r),
        SsfxUpscale => ssfx_upscale(r),
        SsfxGround => ssfx_ground(r),
        Sky => sky(r),
        HiddenDepth => {
            r.pass(Pass::solid(c"stub_screen_space", c"bus_hidden_resolve"));
            r.textures(&[PLACE]);
            r.end();
        }
        FogAdvect | FogVelocity | FogSimulate | FogObstacles | FogEmitter | FogBack | FogDraw => fog(r, effect),
    }
}

// ---- Light ---------------------------------------------------------------------------------------------

/// `CBlender_light_occq`: whether a lamp is seen, and clearing the marks in the stencil
fn lamp_seen(r: &mut Recorder) {
    match r.number() {
        0 => r.pass(Pass::seen(c"dumb", c"dumb")),
        n @ (1 | 2) => {
            r.pass(Pass::flat(c"stub_notransform_t", c"dumb"));
            r.colors(NO_COLOR);
            r.cull(cull::NONE);
            if n == 1 {
                r.stencil(compare::UP_TO, 0xFF, 0, [mark::KEEP; 3]);
            } else {
                // The top bit marks edges for MSAA.
                let write = if r.has(MSAA) { 0x7E } else { 0xFE };
                r.stencil(compare::ALWAYS, 0, write, [mark::ZERO; 3]);
            }
        }
        _ => return,
    }
    r.end();
}

/// `CBlender_accum_direct_mask`: marks where a light can be, and copies light from one target to another
fn lamp_mask(r: &mut Recorder) {
    match r.number() {
        // In the volume of a spot or a point lamp
        0 | 1 => {
            r.pass(Pass::seen(c"accum_mask", c"dumb"));
            r.colors(NO_COLOR);
        }
        // Where the sun can be
        2 => {
            let pixel = r.either(c"accum_sun_mask_nomsaa", c"accum_sun_mask_msaa");
            r.pass(Pass::flat(c"stub_notransform_t", pixel).blend(blend::ZERO, blend::ONE).holes(1));
            r.textures(&[PLACE, DIFFUSE]);
            r.sampler(NEAREST);
            r.colors(NO_COLOR);
        }
        n @ 3..=5 => {
            let (vertex, pixel, from) = match n {
                3 => (c"accum_volume", r.either(c"copy_p_nomsaa", c"copy_p_msaa"), LIGHT_OTHER),
                4 => (c"stub_notransform_t", r.either(c"copy_nomsaa", c"copy_msaa"), LIGHT_OTHER),
                _ => (c"stub_notransform_t", c"copy_nomsaa", LIGHT),
            };
            r.pass(Pass::flat(vertex, pixel));
            r.texture(c"s_generic", from);
            r.sampler(NEAREST);
        }
        _ => return,
    }
    r.end();
}

/// `CBlender_accum_direct`: the sun near, in the middle, far, its shine, and near with the range of its shadows
fn sun(r: &mut Recorder) {
    let n = r.number();
    if n > 4 {
        return;
    }
    if n == 3 {
        r.pass(Pass::flat(c"stub_notransform_aa_AA", r.either(c"accum_sun_nomsaa", c"accum_sun_msaa")));
        r.cull(cull::NONE);
        r.textures(&[PLACE, DIFFUSE, SHINES, (c"s_smap", SCENE)]);
        r.samplers(&[NEAREST, SHINE]);
        r.grain();
        return r.end();
    }
    let pixel = match n {
        2 => r.either(c"accum_sun_far_nomsaa", c"accum_sun_far_msaa"),
        4 => r.either(c"accum_sun_near_nomsaa_minmax", c"accum_sun_near_msaa_minmax"),
        _ => r.either(c"accum_sun_near_nomsaa_nominmax", c"accum_sun_near_msaa_nominmax"),
    };
    r.pass(Pass::seen(c"accum_sun", pixel));
    r.cull(cull::NONE);
    if n != 2 {
        r.behind();
    }
    let shadows = match n {
        4 if r.msaa() => SHADOWS,
        4 => r.sun_shadows(0),
        _ => r.sun_shadows(n as usize),
    };
    r.textures(&[PLACE, DIFFUSE, SHINES, LIT, (c"s_lmap", SUN_MASK), (c"s_smap", shadows)]);
    if n == 4 || (n != 2 && !r.msaa()) {
        r.texture(c"s_smap_minmax", SHADOWS_RANGE);
    }
    if n != 4 {
        r.texture(c"s_ssfx_sss", CONTACT);
    }
    r.samplers(&[NEAREST, SHINE, LINEAR]);
    r.grain();
    if let (Some(place), 2) = (r.sampler(SHADOW), n) {
        // There is light beyond the last shadows.
        r.address(place, sampling::BORDER);
        r.sampling(place, sampling::BORDER_COLOR, u32::MAX);
    }
    r.end();
}

/// A pass that adds light, if the target can be blended. Otherwise the shader adds what was there.
fn adds_light<'a>(r: &Recorder, pixel: &'a CStr) -> Pass<'a> {
    let pass = Pass::flat(c"accum_volume", pixel);
    if r.has(BLEND_LIGHT) {
        pass.blend(blend::ONE, blend::ONE)
    } else {
        pass
    }
}

/// `CBlender_accum_point` and `CBlender_accum_spot`: a picture for the lamp, then light without shadows, with them,
/// in full size, and through colored things
fn lamp(r: &mut Recorder, spot: bool) {
    let n = r.number();
    let pixel = match (n, spot) {
        (0, _) => {
            r.pass(Pass::flat(c"stub_notransform", r.either(c"copy_nomsaa", c"copy_msaa")));
            r.texture_given(c"s_base", 0);
            r.sampler(NEAREST);
            return r.end();
        }
        (1, false) => r.either(c"accum_omni_unshadowed_nomsaa", c"accum_omni_unshadowed_msaa"),
        (1, true) => r.either(c"accum_spot_unshadowed_nomsaa", c"accum_spot_unshadowed_msaa"),
        (2 | 3, false) => r.either(c"accum_omni_normal_nomsaa", c"accum_omni_normal_msaa"),
        (4, false) => r.either(c"accum_omni_transluent_nomsaa", c"accum_omni_transluent_msaa"),
        (2, true) => r.either(c"accum_spot_normal_nomsaa", c"accum_spot_normal_msaa"),
        (3 | 4, true) => r.either(c"accum_spot_fullsize_nomsaa", c"accum_spot_fullsize_msaa"),
        _ => return,
    };
    r.pass(adds_light(r, pixel));
    r.textures(&[PLACE, DIFFUSE, SHINES, LIT]);
    r.texture_given(c"s_lmap", 0);
    r.samplers(&[NEAREST, SHINE, TARGET]);
    if n != 1 {
        r.textures(&[(c"s_smap", SHADOWS), (c"s_ssfx_sss", CONTACT_OTHER)]);
        r.grain();
        r.sampler(SHADOW);
    }
    r.end();
}

/// `CBlender_accum_reflected`
fn lamp_reflected(r: &mut Recorder) {
    let pixel = r.either(c"accum_indirect_nomsaa", c"accum_indirect_msaa");
    r.draw(adds_light(r, pixel), &[PLACE, DIFFUSE, SHINES, LIT], &[NEAREST, SHINE]);
}

/// `CBlender_accum_volumetric_msaa`. Without MSAA a script of the game says it.
fn lamp_beams(r: &mut Recorder) {
    if r.number() != 0 {
        return;
    }
    r.pass(Pass::flat(c"accum_volumetric", c"accum_volumetric_msaa"));
    r.texture_given(c"s_lmap", 0);
    r.textures(&[(c"s_smap", SHADOWS), (c"s_noise", c"fx\\fx_noise")]);
    r.samplers(&[TARGET, SHADOW, LINEAR]);
    r.end();
}

/// `CBlender_createminmax`
fn shadows_range(r: &mut Recorder) {
    if r.number() == 0 {
        let shadows = r.sun_shadows(0);
        r.draw(Pass::flat(c"stub_notransform_2uv", c"create_minmax_sm"), &[(c"s_smap", shadows)], &[NEAREST]);
    }
}

/// `CBlender_msaa`
fn msaa_edges(r: &mut Recorder) {
    if r.number() == 0 {
        r.draw(Pass::flat(c"stub_notransform_2uv", c"mark_msaa_edges"), &[PLACE], &[NEAREST]);
    }
}

/// `CBlender_rain`: a layer of water, then its normals, putting them into the scene, and its shine. For one
/// sample of a pixel there is no layer of water, so all the others come one earlier.
fn rain(r: &mut Recorder) {
    let n = r.number() + u32::from(r.msaa());
    let pixel = match n {
        0 => c"rain_layer",
        1 => r.either(c"rain_patch_normal_nomsaa", c"rain_patch_normal_msaa"),
        2 => r.either(c"rain_apply_normal_nomsaa", c"rain_apply_normal_msaa"),
        3 => r.either(c"rain_apply_gloss_nomsaa", c"rain_apply_gloss_msaa"),
        _ => return,
    };
    let pass = Pass::seen(c"stub_notransform_2uv", pixel);
    r.pass(if n == 3 { pass.blend(blend::ONE, blend::ONE) } else { pass });
    r.behind();
    r.textures(&[PLACE, SHINES, (c"s_lmap", SUN_MASK), (c"s_smap", SHADOWS)]);
    r.samplers(&[NEAREST, SHINE, LINEAR]);
    r.grain();
    r.sampler(SHADOW);
    match n {
        0 => r.textures(&[LIT, (c"s_water", c"water\\water_normal")]),
        1 => {
            r.textures(&[DIFFUSE, (c"s_waterFall", c"water\\water_flowing_nmap")]);
            r.sampler(BASE);
            // Only the shader of Screen Space Shaders 24 takes a flat picture.
            let flat = r.has(SSFX_24) && !r.msaa();
            r.texture(c"s_water", if flat { RIPPLES } else { c"water\\water_SBumpVolume" });
            if !r.msaa() {
                r.texture(c"s_hud_mask", MOTION);
            }
        }
        _ => r.texture(c"s_patched_normal", LIGHT),
    }
    if n == 2 {
        r.colors(RED_GREEN);
    }
    if n == 3 {
        r.states(&[(state::FROM, blend::ZERO), (state::TO, blend::COLOR)]);
    }
    r.end();
}

// ---- Putting the picture together -----------------------------------------------------------------------

/// `CBlender_combine`: colors, light and sky, then the last pass in four kinds, and beams of light
fn combine(r: &mut Recorder) {
    match r.number() {
        0 => {
            let pixel = r.either(c"combine_1_nomsaa", c"combine_1_msaa");
            r.pass(Pass::flat(c"combine_1", pixel).blend(blend::REST, blend::ALPHA));
            // Not where nothing was drawn, which is the sky
            r.marked(compare::UP_TO, 0xFF, 1);
            r.textures(&[PLACE, DIFFUSE, LIT, SHINES, MOVES]);
            r.textures(&SKIES);
            r.textures(&[
                (c"s_depth", DEPTH),
                (c"s_tonemap", BRIGHT),
                (c"s_occ", SHADE),
                (c"s_half_depth", HALF_DEPTH),
                (c"ssfx_ao", SSFX_1),
                (c"ssfx_il", SSFX_2),
                (c"s_ssfx_sss", CONTACT),
            ]);
            r.grain();
            r.samplers(&[LINEAR, NEAREST, SHINE, TARGET]);
            r.end();
        }
        n @ 1..=4 => {
            // With edges smoothed or not, without and with distortion
            let pixel = [c"combine_2_AA", c"combine_2_NAA", c"combine_2_AA_D", c"combine_2_NAA_D"][n as usize - 1];
            let pass = Pass::flat(c"stub_notransform_aa_AA", pixel);
            r.pass(Pass { write: r.msaa() && n % 2 == 0, ..pass });
            r.textures(&BLURRED);
            r.textures(&[
                PLACE,
                MOVES,
                COLOR_TABLES,
                (c"s_image", r.scene()),
                (c"s_bloom", BLOOM_1),
                (c"s_bloom_new", BLOOM),
                (c"s_distort", r.either(DISTORT, DISTORT_WHOLE)),
                (c"s_debug", c"$user$3dssmask"),
                (c"s_debug2", r.either(CONTACT_OTHER, c"$user$temp_zb")),
                (c"s_debug5", RIPPLES),
                (c"s_lens_dirt", c"shaders\\lens_dirt"),
                (c"s_noise_1", c"shaders\\noise\\noise_tex"),
                (c"s_ssfx_sss", CONTACT),
                (c"s_ssfx_bloom", GLOW),
            ]);
            if !r.msaa() {
                r.texture(c"ssfx_ao", SSFX_SHADE);
            }
            r.samplers(&[LINEAR, NEAREST, TARGET]);
            r.end();
        }
        5 if !r.msaa() => {
            let pass = Pass::flat(c"pfx_volumetric_light", c"pfx_volumetric_light").blend(blend::ONE, blend::ONE);
            r.draw(pass, &[PLACE, (c"s_smap", SHADOWS)], &[TARGET, SHADOW, NEAREST]);
        }
        _ => {}
    }
}

/// `CBlender_SSAO_noMSAA`: shade in corners, and depth in half size
fn ssao(r: &mut Recorder) {
    let n = r.number();
    if n > 1 {
        return;
    }
    r.pass(Pass::flat(c"combine_1", if n == 0 { c"ssao_calc_nomsaa" } else { c"depth_downs" }));
    if n == 0 {
        r.marked(compare::UP_TO, 0xFF, 1);
        r.texture(c"s_half_depth", HALF_DEPTH);
        r.grain();
    }
    r.cull(cull::NONE);
    r.textures(&[PLACE, (c"s_tonemap", BRIGHT)]);
    r.samplers(&[NEAREST, SHINE, TARGET]);
    r.end();
}

/// `CBlender_CS_HDAO`
fn ssao_compute(r: &mut Recorder, shader: &CStr) {
    if r.number() == 0 {
        r.compute(shader);
        r.textures(&[PLACE]);
        r.sampler(NEAREST);
        r.end();
    }
}

/// `CBlender_bloom_build`: what is bright, then the filter across and down, and a fast one
fn bloom(r: &mut Recorder) {
    let (vertex, pixel, picture) = match r.number() {
        0 => (c"stub_notransform_build", c"bloom_build", (c"s_image", DISTORT)),
        1 => (c"stub_notransform_filter", c"bloom_filter", (c"s_bloom", BLOOM_1)),
        2 => (c"stub_notransform_filter", c"bloom_filter", (c"s_bloom", BLOOM_2)),
        3 => (c"stub_notransform_build", c"bloom_filter_f", (c"s_bloom", BLOOM_1)),
        4 => (c"stub_notransform_build", c"bloom_filter_f", (c"s_bloom", BLOOM_2)),
        _ => return,
    };
    r.draw(Pass::flat(vertex, pixel), &[picture], &[TARGET]);
}

/// `CBlender_postprocess_msaa`: without and with changed colors. Without MSAA a script of the game says it.
fn postprocess(r: &mut Recorder) {
    let changed = match r.number() {
        0 => false,
        4 => true,
        _ => return,
    };
    r.pass(Pass::flat(c"stub_notransform_postpr", if changed { c"postprocess_CM" } else { c"postprocess" }));
    r.textures(&[(c"s_base0", LAST), (c"s_base1", LAST), (c"s_noise", c"fx\\fx_noise2")]);
    if changed {
        r.textures(&[(c"s_grad0", c"$user$cmap0"), (c"s_grad1", c"$user$cmap1")]);
    }
    r.samplers(&[TARGET, LINEAR]);
    r.end();
}

/// `CBlender_luminance`: how bright the picture is, in three steps
fn luminance(r: &mut Recorder) {
    match r.number() {
        0 => r.draw(Pass::flat(c"stub_notransform_build", c"bloom_luminance_1"), &[(c"s_image", BLOOM_1)], &[TARGET]),
        1 => r.draw(Pass::flat(c"stub_notransform_filter", c"bloom_luminance_2"), &[(c"s_image", BRIGHT_64)], &[TARGET]),
        2 => {
            let pictures = [(c"s_image", BRIGHT_8), (c"s_tonemap", BRIGHT_BEFORE)];
            r.draw(Pass::flat(c"stub_notransform_filter", c"bloom_luminance_3"), &pictures, &[TARGET, NEAREST]);
        }
        _ => {}
    }
}

// ---- On the whole screen --------------------------------------------------------------------------------

/// `CBlender_sunshafts`: where the sun shines through, three times a blur, and putting it into the scene
fn sun_shafts(r: &mut Recorder) {
    let screen = |pixel| Pass::flat(c"ssss_notransform", pixel);
    match r.number() {
        0 => r.draw(screen(c"ogse_sunshafts_mask"), &[PLACE, (c"s_image", SCENE)], &SCREEN),
        1 => r.draw(screen(c"ogse_sunshafts_blur"), &[(c"s_sun_shafts", SHAFTS_0)], &SCREEN),
        2 => r.draw(screen(c"ogse_sunshafts_blur"), &[(c"s_sun_shafts", SHAFTS_1)], &SCREEN),
        3 => r.draw(screen(c"ogse_sunshafts_blur"), &[(c"s_sun_shafts", SHAFTS_0)], &[TARGET]),
        4 => {
            r.pass(screen(c"ogse_sunshafts_final"));
            r.textures(&[PLACE, (c"s_sun_shafts", SHAFTS_1), (c"s_image", SCENE)]);
            r.grain();
            r.samplers(&[NEAREST, TARGET]);
            r.end();
        }
        _ => {}
    }
}

/// `CBlender_blur`: in half, fourth and eighth size, each across and down
fn blur(r: &mut Recorder) {
    let from = match r.number() {
        0 | 2 | 4 => r.scene(),
        1 => BLUR_ACROSS_2,
        3 => BLUR_ACROSS_4,
        5 => BLUR_ACROSS_8,
        _ => return,
    };
    r.draw(Pass::screen(c"pp_blur"), &[PLACE, COLOR_TABLES, (c"s_image", from)], &[NEAREST, TARGET]);
}

/// `CBlender_pp_bloom`
fn color_bloom(r: &mut Recorder) {
    if r.number() == 0 {
        r.pass(Pass::screen(c"pp_bloom"));
        r.texture(c"s_image", r.scene());
        r.textures(&BLURRED);
        r.samplers(&SCREEN);
        r.end();
    }
}

/// `CBlender_dof`
fn focus(r: &mut Recorder) {
    match r.number() {
        0 => {
            let pictures = [PLACE, (c"s_image", r.scene()), (c"s_blur_2", BLUR_2)];
            r.draw(Pass::screen(c"depth_of_field"), &pictures, &SCREEN);
        }
        1 => r.draw(Pass::screen(c"post_processing"), &[(c"samplero_pepero", FOCUS)], &SCREEN),
        _ => {}
    }
}

/// `CBlender_gasmask_drops`
fn mask_drops(r: &mut Recorder) {
    let pictures = [(c"s_image", r.scene()), (c"s_noise", c"shaders\\gasmasks\\mask_noise")];
    r.draw(Pass::screen(c"gasmask_drops"), &pictures, &[BASE, NEAREST, TARGET, LINEAR]);
}

/// `CBlender_gasmask_dudv`
fn mask_glass(r: &mut Recorder) {
    let pictures = [
        (c"s_image", r.scene()),
        (c"s_mask_droplets", c"shaders\\gasmasks\\mask_droplets"),
        (c"s_mask_nm_1", c"shaders\\gasmasks\\mask_nm_1"),
        (c"s_mask_nm_2", c"shaders\\gasmasks\\mask_nm_2"),
        (c"s_mask_nm_3", c"shaders\\gasmasks\\mask_nm_3"),
        (c"s_mask_nm_4", c"shaders\\gasmasks\\mask_nm_4"),
        (c"s_mask_nm_5", c"shaders\\gasmasks\\mask_nm_5"),
        (c"s_mask_nm_6", c"shaders\\gasmasks\\mask_nm_6"),
        (c"s_mask_nm_7", c"shaders\\gasmasks\\mask_nm_7"),
        (c"s_mask_nm_8", c"shaders\\gasmasks\\mask_nm_8"),
        (c"s_mask_nm_9", c"shaders\\gasmasks\\mask_nm_9"),
        (c"s_mask_nm_10", c"shaders\\gasmasks\\mask_nm_10"),
    ];
    r.draw(Pass::screen(c"gasmask_dudv"), &pictures, &SCREEN);
}

/// What the player sees through a device
fn seen_through(r: &mut Recorder, shader: &CStr, image: &CStr, more: Picture) {
    r.pass(Pass::screen(shader));
    r.textures(&[(c"s_position", r.scene_position()), (c"s_image", image), (c"s_bloom_new", BLOOM), more]);
    r.textures(&BLURRED);
    r.samplers(&SCREEN);
    r.end();
}

/// `CBlender_nightvision`: a copy of the scene, and three kinds of device
fn night_vision(r: &mut Recorder) {
    let shader = match r.number() {
        0 => return r.draw(Pass::screen(c"copy_nomsaa"), &[(c"s_generic", r.scene())], &SCREEN),
        1 => c"nightvision_gen_1",
        2 => c"nightvision_gen_2",
        3 => c"nightvision_gen_3",
        _ => return,
    };
    seen_through(r, shader, r.scene(), (c"s_heat", HEAT));
}

/// `CBlender_fakescope`
fn fake_scope(r: &mut Recorder) {
    seen_through(r, c"fakescope", r.scene(), (c"s_scope", SCOPE));
}

/// `CBlender_heatvision`
fn heat_vision(r: &mut Recorder) {
    match r.number() {
        0 => r.draw(Pass::screen(c"copy_nomsaa"), &[(c"s_generic", SCENE)], &SCREEN),
        1 => {
            let heat = if r.has(SSFX_24) { LARGE_HEAT } else { HEAT };
            seen_through(r, c"heatvision", SCENE, (c"s_heat", heat));
        }
        _ => {}
    }
}

/// `CBlender_lut`
fn color_table(r: &mut Recorder) {
    let pictures = [(c"s_image", r.scene()), (c"debug_noise", BLUE_NOISE), COLOR_TABLES];
    r.draw(Pass::screen(c"pp_lut"), &pictures, &[BASE, NEAREST, TARGET, LINEAR]);
}

/// `CBlender_smaa`: finds edges, how much to blend, and blends
fn smaa(r: &mut Recorder) {
    let image = (c"s_image", SCENE);
    let samplers = [NEAREST, TARGET];
    match r.number() {
        0 => r.draw(Pass::flat(c"pp_smaa_ed", c"pp_smaa_ed"), &[image], &samplers),
        1 => {
            let areas = (c"s_areatex", c"shaders\\smaa\\area_tex_dx11");
            let search = (c"s_searchtex", c"shaders\\smaa\\search_tex");
            r.draw(Pass::flat(c"pp_smaa_bc", c"pp_smaa_bc"), &[image, (c"s_edgetex", EDGES), areas, search], &samplers);
        }
        2 => r.draw(Pass::flat(c"pp_smaa_nb", c"pp_smaa_nb"), &[image, (c"s_blendtex", EDGE_BLEND)], &samplers),
        _ => {}
    }
}

/// The scene in half size
fn hdr_down(r: &mut Recorder, shader: &CStr) {
    r.pass(Pass::screen(shader));
    if r.number() == 0 {
        r.texture(c"s_hdr10_game", SCENE);
    }
    r.sampler(TARGET);
    r.end();
}
/// From one of the two targets in half size
fn hdr_half(r: &mut Recorder, shader: &CStr) {
    r.pass(Pass::screen(shader));
    match r.number() {
        0 => r.texture(c"s_hdr10_halfres", HALF_0),
        1 => r.texture(c"s_hdr10_halfres", HALF_1),
        _ => {}
    }
    r.sampler(TARGET);
}
fn hdr_blur(r: &mut Recorder, shader: &CStr) {
    hdr_half(r, shader);
    r.end();
}
fn hdr_up(r: &mut Recorder, shader: &CStr) {
    hdr_half(r, shader);
    r.texture(c"s_hdr10_game", SCENE);
    r.end();
}

// ---- Screen Space Shaders -------------------------------------------------------------------------------

/// `CBlender_ssfx_fog_scattering`
fn ssfx_fog(r: &mut Recorder) {
    match r.number() {
        0 => {
            let pictures = [PLACE, (c"s_image", SCENE), (c"s_blur_2", BLUR_2)];
            r.draw(Pass::screen(c"ssfx_fog_scattering"), &pictures, &[NEAREST, LINEAR]);
        }
        2 => r.draw(Pass::screen(c"ssfx_fog_scattering_blur"), &[(c"s_image", SCENE)], &[TARGET]),
        3 => r.draw(Pass::screen(c"ssfx_fog_scattering_blur"), &[(c"s_image", BLUR_4)], &[TARGET]),
        _ => {}
    }
}

/// `CBlender_ssfx_motion_blur`
fn ssfx_motion_blur(r: &mut Recorder) {
    let motion = (c"ssfx_motion_vectors", MOTION);
    let shader = Pass::screen(c"ssfx_motion_blur");
    match r.number() {
        0 => r.draw(shader, &[PLACE, (c"s_image", SCENE), motion], &[NEAREST, LINEAR]),
        1 => r.draw(shader, &[PLACE, (c"s_image", SSFX_1), motion], &[NEAREST, TARGET, LINEAR]),
        _ => {}
    }
}

/// `CBlender_ssfx_taa`: smooths edges over several frames. Prepares, blends, sharpens.
fn ssfx_taa(r: &mut Recorder) {
    match r.number() {
        0 => r.draw(Pass::screen(c"ssfx_taa_prepare"), &[(c"s_ssfx_taa", STILL), PLACE, MOVES], &SMOOTH_4),
        1 => {
            let pictures = [
                (c"s_current", SCENE),
                (c"s_previous", STILL_BEFORE),
                (c"s_motion_vectors", STILL),
                (c"s_mv", MOTION),
                (c"s_depth", POSITION),
                (c"s_previous_depth", POSITION_BEFORE),
                (c"s_ssfx_temp", SSFX_1),
            ];
            r.draw(Pass::screen(c"ssfx_taa"), &pictures, &SMOOTH_4);
        }
        2 => r.draw(Pass::screen(c"ssfx_taa_sharp"), &[(c"s_current", STILL_BEFORE), MOVES], &SMOOTH_4),
        _ => {}
    }
}

/// `CBlender_ssfx_dlss`: sharpens what was made larger, and makes the positions larger too
fn ssfx_upscale(r: &mut Recorder) {
    match r.number() {
        1 => r.draw(Pass::screen(c"ssfx_taa_sharp"), &[(c"s_current", SMOOTH)], &SMOOTH_4),
        3 => {
            let pictures = [
                (c"s_pos", POSITION),
                (c"s_pos_prev", LARGE_POSITION_BEFORE),
                (c"s_heat", HEAT),
                (c"s_data_prev", LARGE_BEFORE),
                (c"s_mv", MOTION),
                (c"s_fullres_hud", STILL),
            ];
            r.draw(Pass::screen(c"ssfx_upscale_pos"), &pictures, &[BASE, NEAREST, TARGET, POINT]);
        }
        4 => {
            let pictures = [(c"s_pos", LARGE_POSITION), (c"s_data", LARGE_HEAT)];
            r.draw(Pass::screen(c"ssfx_upscale_pos_pack"), &pictures, &[NEAREST]);
        }
        _ => {}
    }
}

/// `CBlender_ssfx_rain`: drops, with the scene in one of two targets, and ripples on water, one from the other
fn ssfx_rain(r: &mut Recorder) {
    let n = r.number();
    match n {
        0 | 1 => {
            let pictures = [
                PLACE,
                (c"ssfx_color_buffer", if n == 0 { SCENE } else { SCENE_WHOLE }),
                (c"volumetric_buffer", HAZE),
                (c"bloom_buffer", GLOW),
            ];
            r.draw(Pass::screen(c"ssfx_rain"), &pictures, &[TARGET, NEAREST]);
        }
        2 | 3 => {
            let before = if n == 2 { RIPPLES_BEFORE } else { RIPPLES };
            r.draw(Pass::screen(c"ssfx_rain_ripples"), &[(c"ripples_prev", before)], &[LINEAR, NEAREST]);
        }
        4 => r.draw(Pass::screen(c"ssfx_rain_ripples_build"), &[(c"ripples", RIPPLES_BEFORE)], &[LINEAR, NEAREST]),
        _ => {}
    }
}

/// `CBlender_ssfx_water_blur`
fn ssfx_water(r: &mut Recorder) {
    let samplers = [NEAREST, LINEAR];
    match r.number() {
        0 => r.draw(Pass::screen(c"ssfx_water_blur"), &[(c"water_buffer", SSFX_1)], &samplers),
        1 => r.draw(Pass::screen(c"ssfx_water_blur"), &[(c"water_buffer", SSFX_2)], &samplers),
        2 => r.draw(Pass::screen(c"ssfx_water_noblur"), &[(c"water_buffer", SSFX_2)], &samplers),
        4 => {
            let pictures = [(c"water_waves", SSFX_WAVES), (c"water_n0", c"fx\\water_normal"), (c"water_n1", c"water\\water_normal")];
            r.draw(Pass::screen(c"ssfx_water_waves_build"), &pictures, &[LINEAR]);
        }
        5 => {
            let pictures = [(c"water_waves", c"fx\\water_height"), (c"water_n0", c"fx\\water_normal")];
            r.draw(Pass::screen(c"ssfx_water_waves"), &pictures, &[LINEAR]);
        }
        _ => {}
    }
}

/// `CBlender_ssfx_bloom_build`
fn ssfx_bloom(r: &mut Recorder) {
    match r.number() {
        0 => {
            let pictures = [PLACE, (c"s_scene", BLUR_2), (c"s_emissive", GLOWING), (c"s_hud_mask", MOTION)];
            r.draw(Pass::screen(c"ssfx_bloom"), &pictures, &SMOOTH_3);
        }
        1 => {
            let pictures = [
                (c"s_bloom", GLOW_2),
                (c"s_emissive", GLOWING),
                (c"s_ssfx_lensdirt", c"fx\\lens_dirt"),
                (c"s_starburst", c"fx\\starburst"),
                (c"s_bloom_lens", GLOW_LENS),
                (c"s_lenscolors", c"fx\\lens_colors"),
            ];
            r.draw(Pass::screen(c"ssfx_bloom_combine"), &pictures, &SMOOTH_4);
        }
        _ => {}
    }
}

/// One step up in size
fn glow_up(r: &mut Recorder, small: &CStr, sum: &CStr, samplers: &[&CStr]) {
    r.draw(Pass::screen(c"ssfx_bloom_upsample"), &[(c"s_downsample", small), (c"s_bloom", sum)], samplers);
}

/// `CBlender_ssfx_bloom_lens`
fn ssfx_bloom_lens(r: &mut Recorder) {
    match r.number() {
        0 => {
            let pictures = [(c"s_emissive", GLOWING), (c"s_lenscolors", c"fx\\lens_colors")];
            r.draw(Pass::screen(c"ssfx_bloom_flares"), &pictures, &SMOOTH_3);
        }
        1 => glow_up(r, GLOW_4, GLOW_4, &SMOOTH_3),
        2 => glow_up(r, GLOW_UP_4, GLOW_UP_4, &SMOOTH_3),
        _ => {}
    }
}

/// `CBlender_ssfx_bloom_downsample`
fn ssfx_bloom_down(r: &mut Recorder) {
    let n = r.number() as usize;
    if let Some(from) = [GLOW, GLOW_2, GLOW_4, GLOW_8, GLOW_16, GLOW_32].get(n) {
        let samplers: &[&CStr] = if n < 2 { &SMOOTH_3 } else { &[LINEAR, TARGET] };
        r.draw(Pass::screen(c"ssfx_bloom_downsample"), &[(c"s_bloom", from)], samplers);
    }
}

/// `CBlender_ssfx_bloom_upsample`
fn ssfx_bloom_up(r: &mut Recorder) {
    let (small, sum) = match r.number() {
        0 => (GLOW_64, GLOW_64),
        1 => (GLOW_32, GLOW_UP_32),
        2 => (GLOW_16, GLOW_UP_16),
        3 => (GLOW_8, GLOW_UP_8),
        4 => (GLOW_4, GLOW_UP_4),
        _ => return,
    };
    glow_up(r, small, sum, &[LINEAR, TARGET]);
}

/// `CBlender_ssfx_sss_ext`: shadows of small things for two more lamps
fn ssfx_contact_more(r: &mut Recorder) {
    let own = match r.number() {
        0 => CONTACT_1,
        1 => CONTACT_2,
        2 => {
            let pictures = [(c"sss_image_1", CONTACT_1), (c"sss_image_2", CONTACT_2)];
            return r.draw(Pass::screen(c"ssfx_sss_ext_combine"), &pictures, &[NEAREST, LINEAR]);
        }
        _ => return,
    };
    let pictures = [PLACE, MOVES, BEFORE, (c"s_pos_special", SSFX_SPECIAL), (c"sss_image", own)];
    r.draw(Pass::screen(c"ssfx_sss_ext"), &pictures, &[NEAREST, LINEAR, GRAINS]);
}

/// `CBlender_ssfx_sss`: the same for the sun
fn ssfx_contact(r: &mut Recorder) {
    match r.number() {
        0 => {
            let pictures =
                [PLACE, MOVES, BEFORE, (c"s_pos_special", SSFX_SPECIAL), (c"sss_image", CONTACT), (c"jitter0", GRAIN)];
            r.draw(Pass::screen(c"ssfx_sss"), &pictures, &[TARGET, NEAREST, LINEAR, GRAINS]);
        }
        1 => r.draw(Pass::screen(c"ssfx_sss_blur"), &[(c"sss_image", SSFX_0)], &[NEAREST, LINEAR, GRAINS]),
        2 => r.draw(Pass::screen(c"ssfx_sss_blur"), &[(c"sss_image", if r.has(SSFX_24) { SSFX_2 } else { SSFX_1 })], &[NEAREST, LINEAR, GRAINS]),
        _ => {}
    }
}

/// `CBlender_ssfx_ssr`: reflections
fn ssfx_mirror(r: &mut Recorder) {
    let copy = (c"s_rimage", SCENE_COPY);
    let gloss = (c"s_gloss_data", SSFX_3);
    match r.number() {
        0 => {
            let pictures = [PLACE, MOVES, BEFORE, copy, gloss, (c"ssr_image", SSFX_MIRROR), (c"blue_noise", BLUE_NOISE)];
            r.draw(Pass::screen(c"ssfx_ssr"), &pictures, &SMOOTH_3);
        }
        1 => r.draw(Pass::screen(c"ssfx_ssr_blur"), &[(c"ssr_image", SSFX_0), DIFFUSE], &[NEAREST]),
        2 => r.draw(Pass::screen(c"ssfx_ssr_blur"), &[(c"ssr_image", SSFX_1), DIFFUSE], &[NEAREST]),
        3 => {
            let pictures = [PLACE, copy, gloss, (c"ssr_image", SSFX_2)];
            r.draw(Pass::screen(c"ssfx_ssr_combine"), &pictures, &[LINEAR, NEAREST]);
        }
        4 => r.draw(Pass::screen(c"ssfx_ssr_noblur"), &[(c"ssr_image", SSFX_0)], &[NEAREST]),
        5 => {
            r.pass(Pass::screen(c"ssfx_ssr_gloss"));
            r.textures(&[PLACE, DIFFUSE, MOVES]);
            r.textures(&SKIES);
            r.sampler(NEAREST);
            r.end();
        }
        _ => {}
    }
}

/// `CBlender_ssfx_volumetric_blur`
fn ssfx_beams(r: &mut Recorder) {
    let from = match r.number() {
        0 => HAZE,
        1 => HAZE_OTHER,
        2 => BEAMS,
        3 => SSFX_LIGHT,
        5 => {
            let pictures = [(c"vol_buffer", BEAMS), (c"vol_point", HAZE)];
            return r.draw(Pass::screen(c"ssfx_volumetric_combine"), &pictures, &SMOOTH_3);
        }
        _ => return,
    };
    r.draw(Pass::screen(c"ssfx_volumetric_blur"), &[(c"vol_buffer", from)], &SMOOTH_3);
}

/// `CBlender_ssfx_ao`: shade in corners, and light from things that are lit, each with a blur across and down
fn ssfx_shade(r: &mut Recorder) {
    let grain = (c"jitter0", GRAIN);
    match r.number() {
        0 => {
            let pictures = [PLACE, MOVES, BEFORE, grain, (c"s_pos_special", SSFX_SPECIAL), (c"ssfx_ao", SSFX_SHADE)];
            r.draw(Pass::screen(c"ssfx_ao"), &pictures, &[TARGET, NEAREST, LINEAR, GRAINS]);
        }
        1 => r.draw(Pass::screen(c"ssfx_ao_blur"), &[(c"ao_image", SSFX_1), MOVES, PLACE], &SMOOTH_3),
        2 => r.draw(Pass::screen(c"ssfx_ao_blur"), &[(c"ao_image", SSFX_3), MOVES, PLACE], &SMOOTH_3),
        3 => {
            let pictures = [PLACE, MOVES, BEFORE, grain, LIT, (c"ssfx_ao", SSFX_BOUNCED)];
            r.draw(Pass::screen(c"ssfx_il"), &pictures, &[NEAREST, LINEAR, GRAINS]);
        }
        4 => r.draw(Pass::screen(c"ssfx_il_blur"), &[(c"ao_image", SSFX_2), MOVES], &SMOOTH_3),
        5 => r.draw(Pass::screen(c"ssfx_il_blur"), &[(c"ao_image", SSFX_3), MOVES], &SMOOTH_3),
        _ => {}
    }
}

/// `CBlender_ssfx_terrain`: the height of the ground, from the pictures of the last material for ground
fn ssfx_ground(r: &mut Recorder) {
    if r.number() != 0 {
        return;
    }
    r.pass(Pass::screen(c"ssfx_terrain_build"));
    if let Some(pictures) = materials::last_ground() {
        const HEIGHTS: [&CStr; 4] = [c"s_height1", c"s_height2", c"s_height3", c"s_height4"];
        for (name, picture) in HEIGHTS.into_iter().zip(&pictures) {
            r.texture(name, &join(&[picture, c"_height"]));
        }
        for (name, picture) in materials::GROUND_PICTURES.into_iter().zip(&pictures) {
            r.texture(name, picture);
        }
    }
    r.sampler(LINEAR);
    r.end();
}

// ---- Sky and fog ----------------------------------------------------------------------------------------

/// `CBlender_skybox`: the sky, and how it moves on the screen
fn sky(r: &mut Recorder) {
    match r.number() {
        0 => {
            let pictures = [(c"s_sky0", c"$null"), (c"s_sky1", c"$null"), (c"s_tonemap", BRIGHT)];
            r.draw(Pass::flat(c"sky2", c"sky2"), &pictures, &[TARGET]);
        }
        1 => r.draw(Pass::flat(c"ssfx_sky_mv", c"ssfx_sky_mv"), &[], &[]),
        _ => {}
    }
}

/// `CBlender_fluid_*`: fog in a box that flows. An element without a shader keeps that of the one before.
fn fog(r: &mut Recorder, effect: Effect) {
    let n = r.number() as usize;
    let grid = |pixel| {
        let pass = Pass::flat(c"fluid_grid", pixel);
        Pass { stages: Stages { geometry: Some(c"fluid_array"), ..pass.stages }, ..pass }
    };
    // A box that is turned
    let turned = |vertex, geometry, pixel| {
        let pass = Pass::flat(vertex, pixel);
        Pass { stages: Stages { geometry: Some(geometry), ..pass.stages }, ..pass }
    };
    let whole = |vertex, pixel| turned(vertex, c"null", pixel);
    let quad = |pixel| whole(c"fluid_raycast_quad", pixel);
    let over = |pixel| quad(pixel).blend(blend::ALPHA, blend::REST);
    let mut side = Some(cull::NONE);
    match (effect, n) {
        (Effect::FogAdvect, 0) => r.pass(grid(c"fluid_advect")),
        (Effect::FogAdvect, 1) => r.pass(grid(c"fluid_advect_bfecc")),
        (Effect::FogAdvect, 2) => r.pass(grid(c"fluid_advect_temp")),
        (Effect::FogAdvect, 3) => r.pass(grid(c"fluid_advect_bfecc_temp")),
        (Effect::FogAdvect, 4) | (Effect::FogVelocity, 0) => r.pass(grid(c"fluid_advect_vel")),
        (Effect::FogVelocity, 1) => r.pass(grid(c"fluid_advect_vel_g")),
        (Effect::FogSimulate, 0) => r.pass(grid(c"fluid_vorticity")),
        (Effect::FogSimulate, 1) => r.pass(grid(c"fluid_confinement").blend(blend::ONE, blend::ONE)),
        (Effect::FogSimulate, 2) => r.pass(grid(c"fluid_divergence")),
        (Effect::FogSimulate, 3) => r.pass(grid(c"fluid_jacobi")),
        (Effect::FogSimulate, 4) => r.pass(grid(c"fluid_project")),
        (Effect::FogObstacles, 0) => r.pass(turned(c"fluid_grid_oobb", c"fluid_array_oobb", c"fluid_obst_static_oobb")),
        (Effect::FogObstacles, 1) => {
            r.pass(turned(c"fluid_grid_dyn_oobb", c"fluid_array_dyn_oobb", c"fluid_obst_dynamic_oobb"));
        }
        (Effect::FogEmitter, 0) => {
            r.pass(grid(c"fluid_gaussian").blend(blend::ALPHA, blend::REST));
            r.states(&[(state::TO_ALPHA, blend::ONE), (state::FROM_ALPHA, blend::ONE)]);
        }
        (Effect::FogBack, 0) => {
            r.pass(whole(c"fluid_raydata_back", c"fluid_raydata_back"));
            side = Some(cull::FRONT);
        }
        (Effect::FogBack, 1) => {
            // How deep the box is: the old minus the new in alpha. Color becomes the new.
            r.pass(whole(c"fluid_raydata_front", c"fluid_raydata_front").blend(blend::ONE, blend::ONE));
            const OLD_MINUS_NEW: u32 = 3;
            r.states(&[(state::TO, blend::ZERO), (state::BLEND, OLD_MINUS_NEW), (state::BLEND_ALPHA, OLD_MINUS_NEW)]);
            side = Some(cull::BACK);
        }
        (Effect::FogBack, 2) => {
            r.pass(quad(c"fluid_raydatacopy_quad"));
            side = Some(cull::BACK);
        }
        (Effect::FogDraw, 0) => r.pass(whole(c"fluid_edge_detect", c"fluid_edge_detect")),
        (Effect::FogDraw, 1..=4) => {
            r.pass(match n {
                1 => quad(c"fluid_raycast_quad"),
                2 => over(c"fluid_raycastcopy_quad"),
                3 => quad(c"fluid_raycast_quad_fire"),
                _ => over(c"fluid_raycastcopy_quad_fire"),
            });
            if n % 2 == 0 {
                r.colors(NO_ALPHA);
            }
            side = Some(cull::BACK);
        }
        (Effect::FogBack | Effect::FogDraw, _) => side = None,
        _ => {}
    }
    if let Some(side) = side {
        r.cull(side);
    }
    r.fog_constants();

    use sampling::{CLAMP, LINEAR as SMOOTH, POINT as SHARP, WRAP};
    for (name, address, filter) in [
        (c"samPointClamp", CLAMP, SHARP),
        (c"samLinear", CLAMP, SMOOTH),
        (c"samLinearClamp", CLAMP, SMOOTH),
        (c"samRepeat", WRAP, SMOOTH),
    ] {
        if let Some(place) = r.sampler(name) {
            r.address(place, address);
            for size in [sampling::FAR, sampling::LEVEL, sampling::NEAR] {
                r.sampling(place, size, filter);
            }
        }
    }
    r.textures(&[
        (c"Texture_velocity1", c"$user$Texture_velocity1"),
        (c"Texture_color_out", c"$user$Texture_color_out"),
        (c"Texture_obstacles", c"$user$Texture_obstacles"),
        (c"Texture_obstvelocity", c"$user$Texture_obstvelocity"),
        (c"Texture_tempscalar", c"$user$Texture_tempscalar"),
        (c"Texture_tempvector", c"$user$Texture_tempvector"),
        (c"Texture_velocity0", c"$user$Texture_velocity0"),
        (c"Texture_pressure", c"$user$Texture_pressure"),
        (c"Texture_color", c"$user$Texture_color"),
        (c"sceneDepthTex", POSITION),
        (c"colorTex", c"$user$Texture_color"),
        (c"jitterTex", c"$user$NVjitterTex"),
        (c"HHGGTex", c"$user$NVHHGGTex"),
        (c"fireTransferFunction", c"internal\\internal_fireTransferFunction"),
        (c"rayDataTex", c"$user$rayDataTex"),
        (c"rayDataTexSmall", c"$user$rayDataTexSmall"),
        (c"rayCastTex", c"$user$rayCastTex"),
        (c"edgeTex", c"$user$edgeTex"),
    ]);
    r.end();
}

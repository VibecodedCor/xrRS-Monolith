//! Passes of Screen Space Shaders, the module that Anomaly and most mod packs come with.

use super::canvas::*;
use crate::math::{scalar::clamp, Vec4};
use Target::*;

/// Mirrors: as many pixels as the settings say, blurred, over the picture
pub fn ssr(c: &Canvas) {
    let v = c.view;
    let smaller = clamp(v.ssr.x, 1.0, 2.0);
    let (w, h) = (c.w / smaller, c.h / smaller);
    let far = [1.0 / smaller; 2];
    let depth = Depth::Screen;
    c.over(SssTemp3, depth, BLACK, Shader::SssSsr, 5).finish(); // how smooth things are

    c.over_part(Sss, depth, far, Shader::SssSsr, 0);
    if smaller > 1.0 {
        c.size(w, h);
    }
    // `::Random.randF(-1, 1)`, the last argument first
    let random = || -1.0 + c.random(0x8000) as f32 / 32767.0 * 2.0;
    let y = random();
    c.movement().number(c"cam_pos", random(), y, 0.0, 0.0).vector(c"ssr_setup", &v.ssr).finish();
    c.ask(Ask::Mirrors);
    c.copy(SssSsr, Sss);

    c.over_part(SssTemp, depth, far, Shader::SssSsr, 1);
    c.number(c"blur_params", 1.0, 0.0, w, h).vector(c"ssr_setup", &v.ssr).finish();
    c.over_part(SssTemp2, depth, far, Shader::SssSsr, 2);
    c.number(c"blur_params", 0.0, 1.0, c.w, c.h).vector(c"ssr_setup", &v.ssr).finish();

    if smaller > 1.0 {
        c.full_size();
    }
    c.over(if v.msaa != 0 { Generic0Msaa } else { Generic0 }, Depth::None, BLACK, Shader::SssSsr, 3);
    c.vector(c"ssr_setup", &v.ssr).finish();
}

/// Light that is seen in the air, blurred
pub fn volumetric(c: &Canvas) {
    let v = c.view;
    // Nothing was drawn there, so it has what was there before.
    if v.volume == 0 {
        c.clear(Generic2);
    }
    if v.volume_lamps == 0 {
        c.clear(SssVolumetric);
        return;
    }
    let size = v.volume_size as f32;
    let (w, h) = (c.w / size, c.h / size);
    c.size(w, h);
    for (i, (pixels, scale)) in [(0.0, 2.0), (1.0, 0.5), (1.0, 2.0), (2.0, 0.5)].into_iter().enumerate() {
        c.over([SssVolumetricTemp, SssVolumetric][i % 2], Depth::None, BLACK, Shader::SssVolumetric, (i % 2) as u32);
        c.number(c"blur_setup", w, h, pixels, scale).finish();
    }
    c.full_size();
    c.over(SssAccum, Depth::None, BLACK, Shader::SssVolumetric, 5).finish();
    c.copy(Generic2, SssAccum);
}

pub fn water_blur(c: &Canvas) {
    let v = c.view;
    let pass = |to, element, x, y, by| {
        c.over_part(to, Depth::None, [0.5; 2], Shader::SssWater, element).number(c"blur_setup", x, y, 0.0, by).finish();
    };
    c.size(c.w / 2.0, c.h / 2.0);
    if v.water.y > 0.0 {
        pass(SssTemp2, 0, 1.0, 0.0, 2.0 / v.water.x);
        pass(SssTemp, 1, 0.0, 1.0, 1.0);
    } else {
        c.copy(SssTemp2, SssTemp);
        pass(SssTemp, 2, 0.0, 0.0, 2.0 / v.water.x);
    }
    c.full_size();
}
pub fn waves(c: &Canvas) {
    let v = c.view;
    if !v.enlarges() {
        c.size(512.0, 512.0);
        c.over(SssWaves, Depth::None, BLACK, Shader::SssWater, 5).number(c"wind_setup", v.wind_place, v.wind_speed, 0.0, 0.0).finish();
        return c.full_size();
    }
    c.size(256.0, 256.0);
    for (to, element) in [(SssWavesTemp, 5), (SssWaves, 4)] {
        c.over(to, Depth::None, BLACK, Shader::SssWater, element);
        c.number(c"wind_setup", v.wind_place, v.wind_speed, 0.0, 0.0).finish();
    }
    c.mips(SssWaves);
    c.full_size();
}
/// Rings on water and puddles
pub fn ripples(c: &Canvas) {
    if c.view.rain < 0.001 {
        return;
    }
    c.size(512.0, 512.0);
    // Twice makes it faster. The last one is what the shaders of water read.
    for (to, element) in [(SssRipples, 2), (SssRipplesBefore, 3), (SssRipples, 4)] {
        c.over(to, Depth::None, BLACK, Shader::SssRain, element).finish();
    }
    c.mips(SssRipples);
    c.full_size();
}
/// A small picture that drops of rain show
pub fn rain(c: &Canvas) {
    c.size(c.w / 8.0, c.h / 8.0);
    c.over(SssRain, Depth::None, BLACK, Shader::SssRain, (c.view.msaa != 0) as u32).finish();
    c.full_size();
}

/// Small shadows of the sun
pub fn shadows(c: &Canvas) {
    c.over(Sss, Depth::None, WHITE, Shader::SssShadows, 0);
    c.movement().matrix(c"m_prev_to_curr", WhichMatrix::PreviousToCurrent).vector(c"ssfx_sss", &c.view.shadows).finish();
    if !c.view.enlarges() {
        c.over(SssTemp, Depth::None, WHITE, Shader::SssShadows, 1).number(c"blur_setup", 0.0, 1.0, 0.0, 0.0).finish();
        c.over(SssTemp2, Depth::None, WHITE, Shader::SssShadows, 2).number(c"blur_setup", 1.0, 0.0, 2.0, 0.0).finish();
        return c.copy(SssShadows, SssTemp2);
    }
    c.over(SssTemp2, Depth::None, WHITE, Shader::SssShadows, 1).finish();
    c.over(SssShadows, Depth::None, WHITE, Shader::SssShadows, 2).number(c"blur_setup", 1.0, 0.0, 2.0, 0.0).finish();
}

/// Fog blurs what is far away.
pub fn fog(c: &Canvas) {
    for (to, smaller, element) in [(Blur4, 4.0, 2), (Blur2, 2.0, 3)] {
        let (w, h) = (c.w / smaller, c.h / smaller);
        c.size(w, h);
        c.over(to, Depth::None, WHITE, Shader::SssFog, element).number(c"blur_setup", w, h, 0.0, 0.0).finish();
    }
    c.full_size();
    let beside = c.view.beside();
    c.over(beside, Depth::None, WHITE, Shader::SssFog, 0).number(c"ssfx_scattering_setup", c.view.sss_fog, 0.0, 0.0, 0.0).finish();
    c.copy(Generic0, beside);
}
pub fn motion_blur(c: &Canvas) {
    let beside = c.view.beside();
    c.over(beside, Depth::None, WHITE, Shader::SssMotionBlur, 0).movement().finish();
    c.copy(Generic0, beside);
}

/// Mixes the picture with those before it, and makes it sharper.
pub fn taa(c: &Canvas) {
    c.over(SssAccum, Depth::None, WHITE, Shader::SssTaa, 0).finish();
    c.copy(SssTaaData, SssAccum);
    let beside = c.view.beside();
    c.over(beside, Depth::None, WHITE, Shader::SssTaa, 1).finish();
    c.copy(SssTaaBefore, beside);
    let to = if c.view.enlarges() { SceneAa } else { Generic0 };
    c.over(to, Depth::None, WHITE, Shader::SssTaa, 2).vector(c"taa_setup", &c.view.taa).finish();
}
/// Positions and heat for the picture after it was made larger, and the same for the next one
pub fn upscale(c: &Canvas) {
    for (to, element) in [([UpscaledPos, UpscaledHeat, None], 3), ([UpscaledPosBefore, UpscaledDataBefore, None], 4)] {
        c.over_all(to, BLACK, Shader::SssUpscale, element).finish();
    }
}
/// After DLSS or FSR
pub fn sharpen(c: &Canvas) {
    let by = c.view.sharpness;
    if by <= 0.0 {
        return;
    }
    c.over(SceneFinal, Depth::None, 0, Shader::SssUpscale, 1).number(c"taa_setup", 0.0, 0.0, by, 0.0).finish();
    c.copy(SceneAa, SceneFinal);
}
pub fn special_positions(c: &Canvas) {
    c.over(SssPosSpecial, Depth::None, BLACK, Shader::SssPosSpecial, 0).finish();
}
/// How high the ground is
pub fn terrain(c: &Canvas) {
    c.size(2048.0, 2048.0);
    c.over(SssTerrainHeight, Depth::None, WHITE, Shader::SssTerrain, 0).finish();
    c.mips(SssTerrainHeight);
    c.full_size();
}

/// Smaller and smaller pictures of what is bright, and back up to half the screen
pub fn bloom(c: &Canvas) {
    let v = c.view;
    let pass = |to, shader, element| c.over(to, Depth::None, 0, shader, element);
    c.size(c.w / 2.0, c.h / 2.0);
    pass(SssBloom1, Shader::SssBloom, 0).finish();
    if v.mask.x > 0.0 {
        // On the glass of the mask
        let (w, h) = (c.w / 4.0, c.h / 4.0);
        c.size(w, h);
        pass(SssBloom4, Shader::SssBloomLens, 0).finish();
        pass(SssBloom4Up, Shader::SssBloomLens, 1).number(c"blur_setup", w, h, 0.0, 2.0).finish();
        pass(SssBloomLens, Shader::SssBloomLens, 2).number(c"blur_setup", w, h, 0.0, 5.0).finish();
    }
    let sized = |to, smaller: u32, shader, element: usize| {
        let (w, h) = (c.w / smaller as f32, c.h / smaller as f32);
        c.size(w, h);
        pass(to, shader, element as u32).number(c"blur_setup", w, h, 0.0, v.sss_bloom_size).finish();
    };
    for (i, to) in [SssBloom2, SssBloom4, SssBloom8, SssBloom16, SssBloom32, SssBloom64].into_iter().enumerate() {
        sized(to, 2 << i, Shader::SssBloomDown, i);
    }
    for (i, to) in [SssBloom32Up, SssBloom16Up, SssBloom8Up, SssBloom4Up, SssBloom2].into_iter().enumerate() {
        sized(to, 32 >> i, Shader::SssBloomUp, i);
    }
    pass(SssBloom1, Shader::SssBloom, 1).vector(c"mask_control", &v.mask).finish();
    c.full_size();
}

/// Four times over the picture; `first` is the first number of the first time.
fn blur_four_times(c: &Canvas, to: [Target; 2], far: f32, element: u32, first: f32, (w, h): (f32, f32), setup: &Vec4) {
    for i in 0..4 {
        c.over_part(to[i % 2], Depth::None, [far; 2], Shader::SssAo, element + i as u32 % 2);
        c.number(c"blur_setup", if i == 0 { first } else { 1.0 }, (i + 1) as f32 * 0.25, w, h).vector(c"ao_setup", setup).finish();
    }
}
/// Shadows in corners
pub fn ao(c: &Canvas) {
    let setup = &c.view.ao;
    let smaller = clamp(setup.x, 1.0, 8.0);
    let (w, h) = (c.w / smaller, c.h / smaller);
    c.over_part(SssTemp, Depth::None, [1.0 / smaller; 2], Shader::SssAo, 0);
    c.size(w, h);
    c.vector(c"ao_setup", setup).matrix(c"m_prev_to_curr", WhichMatrix::PreviousToCurrent).movement().finish();
    c.copy(SssAo, SssTemp);
    c.full_size();
    blur_four_times(c, [SssTemp3, SssTemp], 1.0, 1, setup.x, (w, h), setup);
    c.full_size();
}
/// Light from things that are lit
pub fn il(c: &Canvas) {
    let setup = &c.view.il;
    let smaller = clamp(setup.x, 1.0, 8.0);
    let (w, h) = (c.w / smaller, c.h / smaller);
    c.over_part(SssTemp2, Depth::None, [1.0 / smaller; 2], Shader::SssAo, 3);
    c.size(w, h);
    c.vector(c"ao_setup", setup).movement().finish();
    c.copy(SssIl, SssTemp2);
    blur_four_times(c, [SssTemp3, SssTemp2], 1.0 / smaller, 4, 1.0, (w, h), setup);
    c.full_size();
}

//! Passes over the whole screen: what each of them reads, writes and tells its shader, and in which order.
//! Ported from the `r4_rendertarget_phase_*.cpp`, `rendertarget_phase_*.cpp` and other files of `CRenderTarget`,
//! which are gone. `CRenderTarget::pass` calls this, and `phase_combine` says which pass comes when.

pub(super) mod canvas;
pub(super) mod combine;
mod lamps;
mod light;
mod screen;
mod sss;

pub(super) use lamps::forget as forget_lamp;
use super::frame;

use crate::math::{Vec3, Vec4};
use canvas::{Canvas, Depth, Host, Target};

/// `XrRsView`: the settings, the weather and the screen, as they are when a pass begins
#[repr(C)]
#[derive(Clone, Copy)]
pub struct View {
    /// `Device.dwWidth` and `dwHeight`
    pub(in crate::graphics) screen: [u32; 2],
    /// Of what was drawn to last
    pub(in crate::graphics) target: [u32; 2],
    /// Of the picture with the icons
    pub(in crate::graphics) icons: [u32; 2],
    pub(in crate::graphics) msaa: u32,
    /// Which Screen Space Shaders are installed: 0 for none, else 23 or 24
    pub(in crate::graphics) sss: u32,
    pub(in crate::graphics) sss_bloom: u32,
    pub(in crate::graphics) half_depth: u32,
    /// Light that is seen in the air: how much smaller, and whether there is some
    pub(in crate::graphics) volume_size: u32,
    pub(in crate::graphics) volume: u32,
    pub(in crate::graphics) volume_lamps: u32,
    pub(in crate::graphics) menu: u32,
    pub(in crate::graphics) fast_bloom: u32,
    pub(in crate::graphics) tonemap: u32,
    pub(in crate::graphics) ssao: u32,
    pub(in crate::graphics) night_vision: i32,
    pub(in crate::graphics) heat_vision: i32,
    pub(in crate::graphics) hdr_bloom_passes: i32,
    pub(in crate::graphics) hdr_flare_passes: i32,
    pub(in crate::graphics) hdr_bloom_scale: f32,
    pub(in crate::graphics) hdr_flare_scale: f32,
    pub(in crate::graphics) time: f32,
    /// Of the camera, in degrees
    pub(in crate::graphics) angle: f32,
    pub(in crate::graphics) rain: f32,
    pub(in crate::graphics) wind_place: f32,
    pub(in crate::graphics) wind_speed: f32,
    pub(in crate::graphics) sunshafts: f32,
    pub(in crate::graphics) sunshafts_length: f32,
    pub(in crate::graphics) sunshafts_radius: f32,
    pub(in crate::graphics) sss_fog: f32,
    pub(in crate::graphics) sharpness: f32,
    pub(in crate::graphics) sss_bloom_size: f32,
    pub(in crate::graphics) dof_size: f32,
    pub(in crate::graphics) dof_sky: f32,
    pub(in crate::graphics) bloom_threshold: f32,
    pub(in crate::graphics) bloom_speed: f32,
    pub(in crate::graphics) bloom_fast: f32,
    pub(in crate::graphics) bloom_radius: f32,
    pub(in crate::graphics) bloom_scale: f32,
    pub(in crate::graphics) tonemap_speed: f32,
    pub(in crate::graphics) tonemap_amount: f32,
    pub(in crate::graphics) tonemap_middle: f32,
    pub(in crate::graphics) tonemap_low: f32,
    /// `r1_pps_u` and `v`: moves the picture
    pub(in crate::graphics) moved: [f32; 2],
    pub(in crate::graphics) dof: Vec3,
    pub(in crate::graphics) drops: Vec3,
    pub(in crate::graphics) mask: Vec4,
    pub(in crate::graphics) pp_bloom_threshold: Vec4,
    pub(in crate::graphics) pp_bloom_weight: Vec4,
    pub(in crate::graphics) ssr: Vec4,
    pub(in crate::graphics) water: Vec4,
    pub(in crate::graphics) shadows: Vec4,
    pub(in crate::graphics) taa: Vec4,
    pub(in crate::graphics) ao: Vec4,
    pub(in crate::graphics) il: Vec4,
}
/// `XrRsPostEffects`: what scripts and the game ask of the last pass
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PostEffects {
    pub(in crate::graphics) blur: f32,
    pub(in crate::graphics) gray: f32,
    pub(in crate::graphics) dual: [f32; 2],
    pub(in crate::graphics) noise: f32,
    pub(in crate::graphics) noise_scale: f32,
    pub(in crate::graphics) noise_fps: f32,
    pub(in crate::graphics) base_color: u32,
    pub(in crate::graphics) gray_color: u32,
    pub(in crate::graphics) add_color: Vec3,
    /// How much another table of colors counts, and between which two it is
    pub(crate) map: f32,
    pub(in crate::graphics) map_between: f32,
}
impl PostEffects {
    /// Of all effects of the camera together. A noise that never changes would divide by 0.
    pub(crate) fn new(look: &crate::camera::Effect, least_fps: f32) -> Self {
        let color = |[r, g, b]: [f32; 3]| {
            let [r, g, b] = [r, g, b].map(|v| crate::math::scalar::clamp_i(crate::math::scalar::i_floor(v * 255.0 + 0.5), 0, 255) as u32);
            crate::math::color::rgba(r, g, b, 0)
        };
        let [r, g, b] = look.color_add;
        PostEffects {
            blur: look.blur,
            gray: look.gray,
            dual: look.duality.map(f32::abs),
            noise: look.noise[0],
            noise_scale: look.noise[1],
            noise_fps: look.noise[2].abs() + least_fps,
            base_color: color(look.color_base),
            gray_color: color(look.color_gray),
            add_color: Vec3::new(r, g, b),
            map: look.map_influence,
            map_between: look.map_blend,
        }
    }
}
/// `XrRsEye`: what stays from one picture to the next
#[repr(C)]
pub struct Eye {
    pub(in crate::graphics) bloom: f32,
    pub(in crate::graphics) brightness: f32,
    /// Until the noise moves
    pub(in crate::graphics) noise_time: f32,
    pub(in crate::graphics) noise_at: [u32; 2],
}
impl PostEffects {
    /// The picture stays as it is.
    pub(in crate::graphics) const NONE: Self = Self {
        blur: 0.0,
        gray: 0.0,
        dual: [0.0; 2],
        noise: 0.0,
        noise_scale: 1.0,
        noise_fps: 25.0,
        base_color: 0x007F_7F7F,
        gray_color: 0x0055_5555,
        add_color: Vec3::ZERO,
        map: 0.0,
        map_between: 0.0,
    };
}
const _: () = assert!(size_of::<View>() == 356 && size_of::<PostEffects>() == 56 && size_of::<Eye>() == 20);

impl View {
    /// Screen Space Shaders 24 work on the finished picture at the size of the screen, in targets of their own. Their older
    /// versions do it in those of the game.
    fn enlarges(&self) -> bool {
        self.sss >= 24
    }
    /// Where passes that read the picture put the new one, before it is copied back
    fn beside(&self) -> Target {
        if self.msaa != 0 { Target::Generic } else { Target::Color }
    }
    fn depth(&self) -> Depth {
        if self.msaa != 0 { Depth::Msaa } else { Depth::Screen }
    }
}

/// `XrRsPass` of rigs, in the same order
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[rustfmt::skip]
pub enum Pass {
    Blur, PpBloom, Dof, Dudv, Drops, Lut, NightVision, FakeScope, HeatVision, Smaa, Sunshafts, Post, Icons, Reticle,
    Occlusion, MsaaEdges, MinMax, Wallmarks, CombineVolumetric,
    Bloom, HdrBloom, HdrFlare, HalfDepth, Ssao, Hdao,
    SssSsr, SssVolumetric, SssWaterBlur, SssWaves, SssShadows, SssFog, SssMotionBlur, SssTaa, SssUpscale, SssSharpen, SssPosSpecial,
    SssTerrain, SssRipples, SssRain, SssBloom, SssAo, SssIl, MinMax1, MinMax2,
}

#[no_mangle]
pub extern "C-unwind" fn xr_rs_pass_run(pass: Pass, host: &Host, view: &View, post: &PostEffects, eye: &mut Eye) {
    let c = &Canvas::new(host, view);
    match pass {
        Pass::Blur => screen::blur(c),
        Pass::PpBloom => screen::bloom(c),
        Pass::Dof => screen::dof(c),
        Pass::Dudv => screen::dudv(c),
        Pass::Drops => screen::drops(c),
        Pass::Lut => screen::lut(c),
        Pass::NightVision => screen::night_vision(c),
        Pass::FakeScope => screen::fake_scope(c),
        Pass::HeatVision => screen::heat_vision(c),
        Pass::Smaa => screen::smaa(c),
        Pass::Sunshafts => screen::sunshafts(c),
        Pass::Post => screen::post(c, post, eye),
        Pass::Icons => screen::icons(c),
        Pass::Reticle => screen::reticle(c),
        Pass::Occlusion => screen::occlusion(c),
        Pass::MsaaEdges => screen::msaa_edges(c),
        Pass::MinMax => screen::min_max(c, 0),
        Pass::MinMax1 => screen::min_max(c, 1),
        Pass::MinMax2 => screen::min_max(c, 2),
        Pass::Wallmarks => screen::wallmarks(c),
        Pass::CombineVolumetric => screen::combine_volumetric(c),
        Pass::Bloom => light::bloom(c, eye),
        Pass::HdrBloom => light::hdr_bloom(c),
        Pass::HdrFlare => light::hdr_flare(c),
        Pass::HalfDepth => light::half_depth(c),
        Pass::Ssao => light::ssao(c),
        Pass::Hdao => light::hdao(c),
        Pass::SssSsr => sss::ssr(c),
        Pass::SssVolumetric => sss::volumetric(c),
        Pass::SssWaterBlur => sss::water_blur(c),
        Pass::SssWaves => sss::waves(c),
        Pass::SssShadows => sss::shadows(c),
        Pass::SssFog => sss::fog(c),
        Pass::SssMotionBlur => sss::motion_blur(c),
        Pass::SssTaa => sss::taa(c),
        Pass::SssUpscale => sss::upscale(c),
        Pass::SssSharpen => sss::sharpen(c),
        Pass::SssPosSpecial => sss::special_positions(c),
        Pass::SssTerrain => sss::terrain(c),
        Pass::SssRipples => sss::ripples(c),
        Pass::SssRain => sss::rain(c),
        Pass::SssBloom => sss::bloom(c),
        Pass::SssAo => sss::ao(c),
        Pass::SssIl => sss::il(c),
    }
}

/// Everything from the shadows in corners to the last pass, `CRenderTarget::phase_combine`
///
/// # Safety
/// `post` and the pointers in `a` must be valid. Drawings in between may change what `post` points to.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pass_combine(host: &Host, view: &View, a: &combine::Combine, post: *const PostEffects, eye: &mut Eye) {
    combine::run(host, *view, a, post, eye);
}

/// `CRenderTarget::phase_ssfx_sss_ext`, for the lamps of this picture
///
/// # Safety
/// The thread that draws calls it.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pass_small_shadows(host: &Host, view: &View) {
    frame::with_shadows(|lights, camera, frame| lamps::small_shadows(host, view, &lamps::Lamps { lights, frame, view: camera.view, camera: camera.position }));
}

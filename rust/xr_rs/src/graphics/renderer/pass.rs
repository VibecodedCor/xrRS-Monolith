//! What passes over the whole screen draw with: four corners each. Which passes there are is in [`passes`](crate::graphics::passes).

use super::{act, NO_MATRIX, card, is, kept, lights, made, models, numbers, options, parts, picture, rays, show, target, things, weather, with_picture_of};
use super::{Act as GameAct, Ask as GameAsk, Mine};
use crate::graphics::backend::{self, Transform};
use crate::graphics::bus::game as bus;
use crate::graphics::constants::Constant;
use crate::graphics::lamp::level::xr_rs_sun;
use crate::graphics::lighting;
use crate::graphics::painter::{Format, BYTES, COLOR, FLOAT2, FLOAT4, POSITION_ON_SCREEN, TEXCOORD};
use crate::graphics::passes::canvas::{Act, Ask, Host, MoreTarget, Scope, State, Stencil, Step, Target};
use crate::graphics::passes::combine::{Combine, Kept as CombineKept};
use crate::graphics::passes::{xr_rs_pass_combine, xr_rs_pass_run, xr_rs_pass_small_shadows, Pass, View};
use crate::graphics::scene::draw::{Step as SceneStep, HAS_AFTER_UPSCALING, HAS_BENT, HAS_LENSES, HAS_WATER};
use crate::graphics::scene::Scene;
use crate::graphics::settings::{flags::*, *};
use crate::graphics::shader_make::Element9;
use crate::graphics::shaders::Element;
use crate::math::{Matrix, Vec3, Vec4};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;

/// What was written last into the buffers that are filled anew all the time
#[derive(Default)]
pub(super) struct To {
    pub vertices: u32,
    pub indices: u32,
}

/// By `Form::FORM`
static FORMS: [&Format; 7] = [&CORNERS, &CORNERS_TWO, &ONE, &FOUR, &EIGHT, &LAST, &AROUND];
/// `FVF::TL`, `FVF::TL2uv`
static CORNERS: Format =
    Format::new(&[Element9::new(0, FLOAT4, POSITION_ON_SCREEN, 0), Element9::new(16, BYTES, COLOR, 0), Element9::new(20, FLOAT2, TEXCOORD, 0)], 28);
static CORNERS_TWO: Format = Format::new(
    &[Element9::new(0, FLOAT4, POSITION_ON_SCREEN, 0), Element9::new(16, BYTES, COLOR, 0), Element9::new(20, FLOAT2, TEXCOORD, 0), Element9::new(28, FLOAT2, TEXCOORD, 1)],
    36,
);
static ONE: Format = Format::new(&[Element9::new(0, FLOAT4, POSITION_ON_SCREEN, 0), Element9::new(16, FLOAT2, TEXCOORD, 0)], 24);
static FOUR: Format = Format::new(
    &[
        Element9::new(0, FLOAT4, POSITION_ON_SCREEN, 0),
        Element9::new(16, FLOAT2, TEXCOORD, 0),
        Element9::new(24, FLOAT2, TEXCOORD, 1),
        Element9::new(32, FLOAT2, TEXCOORD, 2),
        Element9::new(40, FLOAT2, TEXCOORD, 3),
    ],
    48,
);
static EIGHT: Format = Format::new(
    &[
        Element9::new(0, FLOAT4, POSITION_ON_SCREEN, 0),
        Element9::new(16, FLOAT4, TEXCOORD, 0),
        Element9::new(32, FLOAT4, TEXCOORD, 1),
        Element9::new(48, FLOAT4, TEXCOORD, 2),
        Element9::new(64, FLOAT4, TEXCOORD, 3),
        Element9::new(80, FLOAT4, TEXCOORD, 4),
        Element9::new(96, FLOAT4, TEXCOORD, 5),
        Element9::new(112, FLOAT4, TEXCOORD, 6),
        Element9::new(128, FLOAT4, TEXCOORD, 7),
    ],
    144,
);
static LAST: Format = Format::new(
    &[
        Element9::new(0, FLOAT4, POSITION_ON_SCREEN, 0),
        Element9::new(16, BYTES, COLOR, 0),
        Element9::new(20, BYTES, COLOR, 1),
        Element9::new(24, FLOAT2, TEXCOORD, 0),
        Element9::new(32, FLOAT2, TEXCOORD, 1),
        Element9::new(40, FLOAT2, TEXCOORD, 2),
    ],
    48,
);
static AROUND: Format = Format::new(
    &[
        Element9::new(0, FLOAT4, POSITION_ON_SCREEN, 0),
        Element9::new(16, FLOAT2, TEXCOORD, 0),
        Element9::new(24, FLOAT2, TEXCOORD, 1),
        Element9::new(32, FLOAT2, TEXCOORD, 2),
        Element9::new(40, FLOAT2, TEXCOORD, 3),
        Element9::new(48, FLOAT2, TEXCOORD, 4),
        Element9::new(56, FLOAT4, TEXCOORD, 5),
        Element9::new(72, FLOAT4, TEXCOORD, 6),
    ],
    88,
);
/// All that only the renderer uses, for [`painter`](crate::graphics::painter)
pub(in crate::graphics) static FORMATS: [&Format; 9] = [&CORNERS, &CORNERS_TWO, &ONE, &FOUR, &EIGHT, &LAST, &AROUND, &lights::PLACES, &lights::BOX];

/// The next triangles are fours of these.
pub(super) unsafe fn corners_geometry(form: u32) {
    let format = FORMS[form as usize];
    card().frame_vertices(format.layouts(), format.stride, true);
}

extern "C-unwind" fn step(to: *mut c_void, s: &Step) {
    unsafe {
        let r = card();
        if s.set_targets != 0 {
            (0..3).for_each(|i| r.target(i, s.targets[i as usize]));
        }
        if s.set_fourth != 0 {
            r.target(3, s.targets[3]);
        }
        if s.set_depth != 0 {
            r.depth(s.depth);
        }
        if s.plain != 0 {
            r.state(backend::State::Cull, 1);
            r.stencil(&backend::Stencil::OFF);
        }
        if !s.vertices.is_null() {
            let stride = FORMS[s.form as usize].stride;
            let room = r.fill(4, stride, &mut (*to.cast::<To>()).vertices);
            if !room.is_null() {
                core::ptr::copy_nonoverlapping(s.vertices.cast(), room, 4 * stride as usize);
                r.filled(4, stride);
            }
        }
        if let Some(element) = s.element.as_ref() {
            r.element(element, 0);
        }
    }
}
extern "C-unwind" fn draw(to: *mut c_void, form: u32) {
    unsafe {
        corners_geometry(form);
        card().triangles((*to.cast::<To>()).vertices, 4, 0, 2);
    }
}

unsafe fn named(name: *const c_char) -> Constant {
    card().named(CStr::from_ptr(name))
}
extern "C-unwind" fn number(_: *mut c_void, name: *const c_char, v: &Vec4) {
    unsafe { card().row(named(name), &models::row(v)) }
}
extern "C-unwind" fn single(_: *mut c_void, name: *const c_char, v: f32) {
    unsafe { card().number(named(name), v) }
}
extern "C-unwind" fn whole_number(_: *mut c_void, name: *const c_char, v: i32) {
    unsafe { card().bits(named(name), v as u32) }
}
extern "C-unwind" fn row(_: *mut c_void, name: *const c_char, at: u32, v: &Vec4) {
    unsafe { card().row_at(named(name), at, &models::row(v)) }
}
extern "C-unwind" fn matrix(_: *mut c_void, name: *const c_char, m: &Matrix) {
    unsafe { card().matrix(named(name), m) }
}
extern "C-unwind" fn memory(_: *mut c_void, name: *const c_char, bytes: u32) -> *mut c_void {
    unsafe { card().memory(named(name), crate::gpu::dx11::binding::PIXEL, bytes).cast() }
}
extern "C-unwind" fn state(_: *mut c_void, what: State, to: u32) {
    let what = match what {
        State::Cull => backend::State::Cull,
        State::DepthTest => backend::State::DepthTest,
        State::DepthFunc => backend::State::DepthFunc,
        State::Colors => backend::State::Colors,
        State::Samples => backend::State::Samples,
    };
    unsafe { card().state(what, to) }
}
extern "C-unwind" fn stencil(_: *mut c_void, s: &Stencil) {
    let to = backend::Stencil {
        enable: s.on,
        compare: s.compare,
        reference: s.value,
        mask: s.mask,
        write_mask: s.write_mask,
        fail: s.fail,
        pass: s.pass,
        depth_fail: s.depth_fail,
    };
    unsafe { card().stencil(&to) }
}
extern "C-unwind" fn computes(_: *mut c_void, element: &Element) {
    unsafe { card().compute_pass(&*element.pass(0)) }
}
extern "C-unwind" fn compute(_: *mut c_void, x: u32, y: u32) {
    unsafe { card().compute(x, y, 1) };
}
extern "C-unwind" fn picture_size(_: *mut c_void, stage: u32, out: &mut [u32; 2]) {
    unsafe {
        *out = crate::graphics::painter::size(card().texture(stage));
    }
}
extern "C-unwind" fn random(_: *mut c_void, below: i32) -> i32 {
    crate::graphics::painter::random().rand_i_range(0, below)
}
extern "C-unwind" fn scope(_: *mut c_void, name: Scope, part: extern "C-unwind" fn(*mut c_void), data: *mut c_void) {
    unsafe { (parts().scope)(name, part, data) }
}
extern "C-unwind" fn ask(_: *mut c_void, what: Ask) -> u32 {
    if let Ask::Mirrors = what {
        return unsafe { rays::mirrors() }.into();
    }
    let has = unsafe { Scene::has(parts().scene) };
    has & match what {
        Ask::Water => HAS_WATER,
        Ask::Distort => HAS_BENT,
        Ask::ScopeFix => HAS_LENSES,
        Ask::AfterUpscaling => HAS_AFTER_UPSCALING,
        Ask::Mirrors => 0,
    }
}

/// What `$user$..` that shaders know shows
unsafe fn brightness(on: bool) {
    let m = made();
    for (texture, which) in (*m).brightness.iter().zip([MoreTarget::LumOld as u32, Target::LumNew as u32]) {
        let (Some(texture), Some(target)) = (texture, (*kept()).target(which)) else { continue };
        if !on {
            show(texture.address(), null_mut());
        } else if texture.address() != target.texture.cast() {
            show(texture.address(), target.is.surface);
        }
    }
}
/// The stages of the bus of mods: `ShaderBus::stage_`
pub(super) const FRAME: u32 = 0;
pub(super) const SOLID: u32 = 1;
const LIGHTING: u32 = 2;
const SCENE: u32 = 3;
const POST: u32 = 4;
/// `ShaderBus::readback_`
const READ_LIGHT: u32 = 1;
const READ_SCENE: u32 = 2;
const READ_SHOWN: u32 = 3;
pub(super) unsafe fn stage(stage: u32) {
    bus::stage(stage);
}
unsafe fn read_back(source: u32, from: Target) {
    bus::read_from(source, target(from).map_or(null_mut(), |t| t.is.surface));
}

extern "C-unwind" fn does(_: *mut c_void, what: Act) {
    unsafe {
        let p = parts();
        let draw = |step| things::draw(p.scene, step);
        match what {
            Act::AfterLights => {
                read_back(READ_LIGHT, Target::Accumulator);
                stage(LIGHTING);
            }
            Act::AfterScene => {
                stage(SCENE);
                read_back(READ_SCENE, Target::Generic0);
            }
            Act::BeforeLast => stage(POST),
            Act::AfterAll => bus::read_from(READ_SHOWN, null_mut()),

            Act::BrightnessBegin => brightness(true),
            Act::BrightnessEnd => {
                (*kept()).swap(MoreTarget::LumOld as u32, Target::LumNew as u32);
                brightness(false);
            }
            Act::Sky => act(GameAct::Sky),
            Act::SkyPictures => {
                let mut now = [null_mut(); 2];
                (p.sky)(&mut now);
                for (to, from) in (*made()).sky.iter().zip(now) {
                    with_picture_of(from, |picture| show(to.as_ref().map_or(null_mut(), |t| t.address()), picture));
                }
            }
            Act::Last => act(GameAct::Last),
            Act::Flares => act(GameAct::Flares),
            Act::WaterMirrors => {
                card().transform(Transform::World, &Matrix::IDENTITY);
                draw(SceneStep::WaterMirrors);
            }
            Act::Water => {
                card().transform(Transform::World, &Matrix::IDENTITY);
                draw(if options().ssfx.ice { SceneStep::Ice } else { SceneStep::Water });
            }
            Act::Forward => {
                picture::forward();
                act(GameAct::MenuPicture);
            }
            Act::Distort => {
                draw(SceneStep::Bend);
                act(GameAct::MenuDistort);
            }
            Act::HudFull => draw(SceneStep::HudAgain),
            Act::AfterUpscaling => draw(SceneStep::AfterUpscaling),
            Act::ScopeMarks => draw(SceneStep::Scopes),
            Act::ScopeMask => draw(SceneStep::LensMask),
            Act::ScopeBorder => draw(SceneStep::LensEdge),
            Act::ForgetHud => draw(SceneStep::ForgetHud),
            Act::Fsr => super::screen_things::upscale(crate::graphics::upscaler::FSR),
            Act::Dlss => super::screen_things::upscale(crate::graphics::upscaler::DLSS),
        }
    }
}

pub(super) unsafe fn host(to: &mut To) -> Host {
    let screen = &*card().screen();
    Host {
        to: (&raw mut *to).cast(),
        kept: kept(),
        card: card().orders(),
        shown: screen.base_rt.0,
        shown_depth: screen.base_zb.0,
        screen: parts().screen,
        camera: parts().camera_to_world,
        step,
        draw,
        number,
        single,
        row,
        matrix,
        state,
        stencil,
        computes,
        compute,
        picture_size,
        random,
        act: does,
        ask,
        scope,
        whole_number,
        memory,
    }
}

fn three([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}
fn four([x, y, z, w]: [f32; 4]) -> Vec4 {
    Vec4::new(x, y, z, w)
}
fn on(flag: u32) -> u32 {
    (ps_r2_ls_flags.get() & flag != 0).into()
}
/// The settings and the weather. `focus`: it is asked where the picture is sharp.
unsafe fn view_now(focus: bool) -> View {
    let (p, o, n, w, lights) = (parts(), options(), numbers(), weather(), &(*made()).light_kept);
    let there = w.far >= 0.0;
    let mut dof = Vec3::ZERO;
    if focus {
        (p.focus)(&mut dof);
    }
    View {
        screen: *p.screen,
        target: (*kept()).size,
        icons: target(Target::Icons).map_or([0; 2], |t| t.size),
        msaa: o.dx10_msaa.into(),
        sss: if o.ssfx.is_24 { 24 } else if o.ssfx.core { 23 } else { 0 },
        sss_bloom: o.ssfx.bloom.into(),
        half_depth: o.ssao_half_data.into(),
        volume_size: o.volsize,
        volume: lights.beams,
        volume_lamps: lights.lamp_beams,
        menu: is(GameAsk::Menu).into(),
        fast_bloom: on(R2FLAG_FASTBLOOM),
        tonemap: on(R2FLAG_TONEMAP),
        ssao: ps_r_ssao.get(),
        night_vision: ps_r2_nightvision.get(),
        heat_vision: ps_r2_heatvision.get(),
        hdr_bloom_passes: ps_r4_hdr10_bloom_blur_passes.get(),
        hdr_flare_passes: ps_r4_hdr10_flare_blur_passes.get(),
        hdr_bloom_scale: ps_r4_hdr10_bloom_blur_scale.get(),
        hdr_flare_scale: ps_r4_hdr10_flare_blur_scale.get(),
        time: *p.time_step,
        angle: (*n).fov,
        rain: if there { w.rain } else { 0.0 },
        wind_place: if there { w.wind_place } else { 0.0 },
        wind_speed: if there { w.wind_speed } else { 0.0 },
        sunshafts: if there { w.sunshafts } else { 0.0 },
        sunshafts_length: ps_r2_ss_sunshafts_length.get(),
        sunshafts_radius: ps_r2_ss_sunshafts_radius.get(),
        sss_fog: ps_ssfx_fog_scattering.get(),
        sharpness: ps_ssfx_upscaler_sharp.get(),
        sss_bloom_size: ps_ssfx_bloom_2.get()[0],
        dof_size: ps_r2_dof_kernel_size.get(),
        dof_sky: ps_r2_dof_sky.get(),
        bloom_threshold: ps_r2_ls_bloom_threshold.get(),
        bloom_speed: ps_r2_ls_bloom_speed.get(),
        bloom_fast: ps_r2_ls_bloom_kernel_b.get(),
        bloom_radius: ps_r2_ls_bloom_kernel_g.get(),
        bloom_scale: ps_r2_ls_bloom_kernel_scale.get(),
        tonemap_speed: ps_r2_tonemap_adaptation.get(),
        tonemap_amount: ps_r2_tonemap_amount.get(),
        tonemap_middle: ps_r2_tonemap_middlegray.get(),
        tonemap_low: ps_r2_tonemap_low_lum.get(),
        moved: [ps_r1_pps_u.get(), ps_r1_pps_v.get()],
        dof,
        drops: three(ps_r2_drops_control.get()),
        mask: four(ps_r2_mask_control.get()),
        pp_bloom_threshold: four(ps_pp_bloom_thresh.get()),
        pp_bloom_weight: four(ps_pp_bloom_weight.get()),
        ssr: four(ps_ssfx_ssr.get()),
        water: four(ps_ssfx_water.get()),
        shadows: four(ps_ssfx_sss.get()),
        taa: four(ps_ssfx_taa.get()),
        ao: four(ps_ssfx_ao.get()),
        il: four(ps_ssfx_il.get()),
    }
}

/// `CRenderTarget::pass`
pub(super) extern "C-unwind" fn run(which: Pass) {
    unsafe {
        let m = made();
        xr_rs_pass_run(which, &host(&mut To::default()), &view_now(which == Pass::Dof), &*super::screen_things::post(), &mut (*m).eye);
    }
}
/// `ps_sunshafts_mode`: seen in the air, over the finished picture, or both
pub(super) const SHAFTS_IN_AIR: u32 = 1;
const SHAFTS_ON_SCREEN: u32 = 2;
pub(super) const SHAFTS_BOTH: u32 = 3;

/// Puts the picture together: shadows in corners, sky, light, water, what is seen through, and then everything that is done to the
/// finished picture.
pub(super) unsafe fn combine() {
    static KEPT: Mine<CombineKept> = Mine::new(CombineKept { full: NO_MATRIX, camera: Vec3::ZERO });
    let (p, o, n, w, m) = (parts(), options(), numbers(), weather(), made());
    let sss = &o.ssfx;
    let focus = on(R2FLAG_DOF) != 0;
    let view = view_now(focus);
    let shafts = ps_sunshafts_mode.get();
    let [sun_color, sun_direction] = match xr_rs_sun().as_ref().filter(|_| view.menu == 0) {
        Some(sun) => lighting::sun(&lights::now(), sun.color, sun.direction),
        None => [Vec4::default(); 2],
    };
    let k = kept();
    let a = Combine {
        hdao: target(Target::Ssao).is_some().into(),
        shadows_half: o.ssao_opt_data.into(),
        shadows_old: o.ssao_blur_on.into(),
        ao: (sss.ao && view.ao.y > 0.0).into(),
        il: (sss.il && view.il.y > 0.0).into(),
        ssr: sss.ssr.into(),
        water: sss.water.into(),
        ice: sss.ice.into(),
        rain: sss.rain.into(),
        glass: sss.glass.into(),
        volumetric: sss.volumetric.into(),
        fog_far: (sss.fog && view.sss_fog > 0.0).into(),
        motion_blur: (sss.motionblur && ps_ssfx_motionblur.get()[1] > 0.0).into(),
        taa: (sss.taa && view.taa.x > 0.0).into(),
        msaa_opt: o.dx10_msaa_opt.into(),
        msaa_samples: o.dx10_msaa_samples,
        distort: o.distortion_enabled.into(),
        hdr_bloom: (o.dx11_hdr10 && ps_r4_hdr10_bloom_on.get() != 0).into(),
        hdr_flare: (o.dx11_hdr10 && ps_r4_hdr10_flare_on.get() != 0).into(),
        second: is(GameAsk::Second).into(),
        sunshafts: (shafts == SHAFTS_ON_SCREEN || shafts == SHAFTS_BOTH).into(),
        dof: focus.into(),
        smooth: on(R2FLAG_AA),
        flares: (ps_r2_anomaly_flags.get() & R2_AN_FLAG_FLARES != 0 && view.heat_vision == 0).into(),
        smaa: ps_smaa_quality.get(),
        scope_3d: (scope_3D_fake_enabled.get() != 0).into(),
        scope_fake: (scope_fake_enabled.get() != 0).into(),
        upscaler: ps_ssfx_upscaler.get(),
        target_size: *p.target_size,
        real_size: *p.real_size,
        blur_strength: ps_r2_mblur.get(),
        weight: w.weight,
        ambient_scale: ps_r2_sun_lumscale_amb.get() + w.light_scale,
        hemi_scale: ps_r2_sun_lumscale_hemi.get(),
        ambient: w.ambient,
        hemi: w.sky,
        fog: w.fog,
        sun_color,
        sun_direction,
        aa_barrier: three(ps_r2_aa_barier.get()),
        aa_weight: three(ps_r2_aa_weight.get()),
        aa_kernel: ps_r2_aa_kernel.get(),
        tones: [
            ps_r2_tnmp_a.get(),
            ps_r2_tnmp_b.get(),
            ps_r2_tnmp_c.get(),
            ps_r2_tnmp_d.get(),
            ps_r2_tnmp_e.get(),
            ps_r2_tnmp_f.get(),
            ps_r2_tnmp_w.get(),
            ps_r2_tnmp_exposure.get(),
            ps_r2_tnmp_gamma.get(),
            ps_r2_tnmp_onoff.get(),
        ],
        projection: (*n).project,
        full: (*n).full,
        camera_to_world: *p.camera_to_world,
        camera: (*n).position,
        previous: &raw mut (*k).previous,
        current: &raw mut (*k).current,
        camera_before: &raw mut (*k).camera_before,
        kept: KEPT.at(),
    };
    xr_rs_pass_combine(&host(&mut To::default()), &view, &a, super::screen_things::post(), &mut (*m).eye);
}
/// Lamps with small shadows of Screen Space Shaders
pub(super) unsafe fn small_shadows() {
    xr_rs_pass_small_shadows(&host(&mut To::default()), &view_now(false));
}

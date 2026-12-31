//! Puts the picture together, `CRenderTarget::phase_combine`: shadows in corners, sky, light, water, what is seen through, and
//! then everything that is done to the finished picture. Things of the level are still drawn by C++ in between ([`Act`]).

use super::super::effects::{self, ColorsInput};
use super::canvas::*;
use super::{light, screen, sss, Eye, PostEffects, View};
use crate::math::{crt, scalar, Matrix, Vec2, Vec3, Vec4};

/// `XrRsCombineKept`: of the last picture
#[repr(C)]
pub struct Kept {
    pub(in crate::graphics) full: Matrix,
    pub(in crate::graphics) camera: Vec3,
}
/// `XrRsCombine`: the settings, the weather and the camera
#[repr(C)]
pub struct Combine {
    /// Three ways to make shadows in corners without Screen Space Shaders
    pub(in crate::graphics) hdao: u32,
    pub(in crate::graphics) shadows_half: u32,
    pub(in crate::graphics) shadows_old: u32,
    /// Modules of Screen Space Shaders that are there and turned on
    pub(in crate::graphics) ao: u32,
    pub(in crate::graphics) il: u32,
    pub(in crate::graphics) ssr: u32,
    pub(in crate::graphics) water: u32,
    pub(in crate::graphics) ice: u32,
    pub(in crate::graphics) rain: u32,
    pub(in crate::graphics) glass: u32,
    pub(in crate::graphics) volumetric: u32,
    pub(in crate::graphics) fog_far: u32,
    pub(in crate::graphics) motion_blur: u32,
    pub(in crate::graphics) taa: u32,
    pub(in crate::graphics) msaa_opt: u32,
    pub(in crate::graphics) msaa_samples: u32,
    pub(in crate::graphics) distort: u32,
    pub(in crate::graphics) hdr_bloom: u32,
    pub(in crate::graphics) hdr_flare: u32,
    /// This picture is for a scope.
    pub(in crate::graphics) second: u32,
    pub(in crate::graphics) sunshafts: u32,
    pub(in crate::graphics) dof: u32,
    pub(in crate::graphics) smooth: u32,
    pub(in crate::graphics) flares: u32,
    pub(in crate::graphics) smaa: u32,
    pub(in crate::graphics) scope_3d: u32,
    pub(in crate::graphics) scope_fake: u32,
    /// None, FSR, DLSS
    pub(in crate::graphics) upscaler: i32,
    /// After it was made larger
    pub(in crate::graphics) target_size: [u32; 2],
    pub(in crate::graphics) real_size: [u32; 2],
    pub(in crate::graphics) blur_strength: f32,
    /// Of the second weather
    pub(in crate::graphics) weight: f32,
    pub(in crate::graphics) ambient_scale: f32,
    pub(in crate::graphics) hemi_scale: f32,
    pub(in crate::graphics) ambient: Vec3,
    pub(in crate::graphics) hemi: Vec3,
    pub(in crate::graphics) fog: Vec3,
    pub(in crate::graphics) sun_color: Vec4,
    pub(in crate::graphics) sun_direction: Vec4,
    pub(in crate::graphics) aa_barrier: Vec3,
    pub(in crate::graphics) aa_weight: Vec3,
    pub(in crate::graphics) aa_kernel: f32,
    /// a, b, c, d, e, f, w, exposure, gamma and whether the colors are changed at all
    pub(in crate::graphics) tones: [f32; 10],
    pub(in crate::graphics) projection: Matrix,
    pub(in crate::graphics) full: Matrix,
    pub(in crate::graphics) camera_to_world: Matrix,
    pub(in crate::graphics) camera: Vec3,
    /// `Matrix_previous`, `Matrix_current` and `Position_previous`, which water reads too
    pub(in crate::graphics) previous: *mut Matrix,
    pub(in crate::graphics) current: *mut Matrix,
    pub(in crate::graphics) camera_before: *mut Vec3,
    pub(in crate::graphics) kept: *mut Kept,
}
const _: () = assert!(size_of::<Combine>() == 520 && core::mem::offset_of!(Combine, projection) == 280);

/// `post` is read late, as drawing the interface may still change it.
pub unsafe fn run(host: &Host, mut view: View, a: &Combine, post: *const PostEffects, eye: &mut Eye) {
    let c = &Canvas::new(host, &view);
    c.act(Act::AfterLights);
    c.act(Act::BrightnessBegin);
    corner_shadows(c, a);
    let blur = unsafe { movement(a) };
    if a.second == 0 {
        c.clear_to(Target::SssTemp, 0.0, 0.0, 0.0, 1.0);
        c.clear_to(Target::SssTemp2, 0.0, 0.0, 0.0, 1.0);
        if a.ao != 0 {
            c.scope(Scope::phase_ssfx_ao, || sss::ao(c));
        }
        if a.il != 0 {
            c.scope(Scope::phase_ssfx_il, || sss::il(c));
        }
    }

    let s = Scene::new(c);
    s.sky();
    if view.menu == 0 {
        c.scope(Scope::combine_1, || s.light(a));
    }
    c.scope(Scope::copy_generic_temp, || c.copy(Target::GenericTemp, s.picture));
    s.water(a);
    s.forward(a);
    let distort = s.finish(a, eye);

    // From here on things are done to the picture as a whole.
    if a.sunshafts != 0 && view.menu == 0 {
        c.scope(Scope::phase_sunshafts, || screen::sunshafts(c));
    }
    if a.fog_far != 0 {
        c.scope(Scope::phase_ssfx_fog_scattering, || sss::fog(c));
    }
    if a.motion_blur != 0 {
        c.scope(Scope::phase_ssfx_motion_blur, || sss::motion_blur(c));
    }
    if !view.enlarges() {
        if a.scope_3d != 0 {
            c.scope(Scope::phase_3DSSReticle, || scope_marks(c));
        }
        // With Screen Space Shaders 23 the picture for a scope leaves the blurred ones as they are.
        if view.sss == 0 || a.second == 0 {
            c.scope(Scope::phase_blur, || screen::blur(c));
        }
        if view.sss_bloom == 0 {
            c.scope(Scope::phase_pp_bloom, || screen::bloom(c));
        } else if a.second == 0 {
            c.scope(Scope::phase_ssfx_bloom, || sss::bloom(c));
        } else {
            c.clear(Target::SssBloom1);
        }
        glasses(c, a);
        if a.smaa != 0 {
            c.scope(Scope::SMAA, || screen::smaa(c));
            c.stencil(Stencil::off());
        }
        if a.taa != 0 {
            c.scope(Scope::phase_ssfx_taa, || sss::taa(c));
        }
        keep_positions(c, a);
    } else {
        enlarge(host, &mut view, a);
        glasses(&Canvas::new(host, &view), a);
    }

    let c = &Canvas::new(host, &view);
    colors(c, a, distort, blur);
    if a.hdr_bloom != 0 {
        c.scope(Scope::phase_hdr10_bloom, || {
            c.copy(Target::Generic0, Target::Color);
            light::hdr_bloom(c);
        });
    }
    if a.hdr_flare != 0 {
        c.scope(Scope::phase_hdr10_lens_flare, || {
            c.copy(Target::Generic0, Target::Color);
            light::hdr_flare(c);
        });
    }
    if a.flares != 0 {
        c.scope(Scope::render_flares, || c.act(Act::Flares));
    }
    c.act(Act::BeforeLast);
    // Safety: the caller's pointer; nothing is drawn by the game while it is borrowed.
    let post = unsafe { &*post };
    c.scope(Scope::phase_pp, || screen::post(c, post, eye));
    c.stencil(Stencil::off());
    c.act(Act::BrightnessEnd);
    c.act(Act::AfterAll);
}

fn corner_shadows(c: &Canvas, a: &Combine) {
    if a.hdao != 0 {
        if c.view.ssao > 0 {
            // Its groups go by the target that was drawn to last.
            let view = View { target: c.target_size(), ..*c.view };
            c.scope(Scope::phase_hdao, || light::hdao(&c.with(&view)));
        }
    } else if a.shadows_half != 0 {
        c.scope(Scope::phase_downsamp, || light::half_depth(c));
    } else if a.shadows_old != 0 {
        c.scope(Scope::phase_ssao, || light::ssao(c));
    }
}

/// Where the camera was in the last picture, and how far things are blurred that move. A picture for a scope changes nothing.
unsafe fn movement(a: &Combine) -> Vec2 {
    if a.second == 0 {
        // Safety: the caller's pointers, to different things that only this thread uses
        let kept = unsafe { &mut *a.kept };
        unsafe {
            *a.camera_before = kept.camera;
            *a.previous = kept.full.mul(&a.camera_to_world);
            *a.current = a.projection;
        }
        *kept = Kept { full: a.full, camera: a.camera };
    }
    let scale = a.blur_strength / 2.0;
    Vec2::new(scale, -scale).div(12.0)
}

/// The things of the level that are not solid, over what the lights have made
struct Scene<'a> {
    c: &'a Canvas<'a>,
    msaa: bool,
    /// The picture, with all samples if there is MSAA
    picture: Target,
    /// What bends the picture behind it
    bends: Target,
}
impl<'a> Scene<'a> {
    fn new(c: &'a Canvas<'a>) -> Self {
        let msaa = c.view.msaa != 0;
        let [picture, bends] = if msaa { [Target::Generic0Msaa, Target::Generic1Msaa] } else { [Target::Generic0, Target::Generic1] };
        Self { c, msaa, picture, bends }
    }
    fn draw_to(&self, targets: [Target; 3]) {
        self.c.targets(targets, self.c.view.depth());
    }

    fn sky(&self) {
        let c = self.c;
        c.clear(self.picture);
        c.clear(self.bends);
        self.draw_to([self.picture, self.bends, Target::Heat]);
        c.state(State::Cull, CULL_NONE);
        c.stencil(Stencil::off());
        c.scope(Scope::combine_sky, || c.act(Act::Sky));

        // Only where something is
        c.stencil(Stencil::only(1, LESS_EQUAL, 1, 0xFF));
    }

    /// Light of the sky and the sun, fog, and what lamps have added up
    fn light(&self, a: &Combine) {
        let c = self.c;
        let colors = effects::colors(&ColorsInput { ambient: a.ambient, hemi: a.hemi, weight: a.weight, ambient_scale: a.ambient_scale, hemi_scale: a.hemi_scale });
        let shadows = effects::ssao(crt::tanf(scalar::deg2rad(67.5 / 2.0)), scalar::deg2rad(c.view.angle / 2.0));
        c.vertices(&light::between(light::noise(c.w, c.h)));
        c.act(Act::SkyPictures);

        c.element(Shader::Combine, 0);
        c.matrix(c"m_v2w", WhichMatrix::Camera).vector(c"L_ambient", &colors.ambient);
        c.vector(c"Ldynamic_color", &a.sun_color).vector(c"Ldynamic_dir", &a.sun_direction);
        c.vector(c"env_color", &colors.hemi).number(c"fog_color", a.fog.x, a.fog.y, a.fog.z, 0.0);
        c.single(c"ssao_noise_tile_factor", shadows.x).single(c"ssao_kernel_size", shadows.y);
        if !self.msaa {
            return c.finish();
        }
        // Pixels whose samples differ have 0x80 in the stencil, and are done for each sample.
        c.stencil(Stencil::only(1, EQUAL, 1, 0x81));
        c.finish();
        let edges = || {
            c.stencil(Stencil::only(1, EQUAL, 0x81, 0x81));
            c.finish();
        };
        if a.msaa_opt != 0 {
            c.element(Shader::CombineMsaa0, 0);
            edges();
        } else {
            use Shader::*;
            let shaders = [CombineMsaa0, CombineMsaa1, CombineMsaa2, CombineMsaa3, CombineMsaa4, CombineMsaa5, CombineMsaa6, CombineMsaa7];
            for (sample, shader) in shaders.into_iter().enumerate().take(a.msaa_samples as usize) {
                c.element(shader, 0);
                c.state(State::Samples, 1 << sample);
                edges();
            }
            c.state(State::Samples, u32::MAX);
        }
        c.stencil(Stencil::only(0, EQUAL, 1, 0xFF));
    }

    fn water(&self, a: &Combine) {
        let c = self.c;
        if a.ssr != 0 && a.second == 0 {
            c.scope(Scope::phase_ssfx_ssr, || sss::ssr(c));
        } else if a.second == 0 {
            c.ask(Ask::Mirrors);
        }
        if a.water != 0 && a.second == 0 {
            c.scope(Scope::phase_ssfx_water, || self.water_mirrors(a));
        }
        let over = [self.picture, Target::None, Target::MotionVectors];
        // Water of Screen Space Shaders 23 does not say how it moves.
        self.draw_to(if c.view.sss == 23 { [self.picture, Target::None, Target::None] } else { over });
        c.scope(Scope::render_water, || c.act(Act::Water));
        if a.rain != 0 {
            c.scope(Scope::phase_ssfx_rain, || sss::rain(c));
            self.draw_to(over);
        }
        c.scope(Scope::render_last, || c.act(Act::Last));
        if a.glass != 0 {
            c.scope(Scope::copy_glass, || c.copy(Target::GenericTemp, self.picture));
        }
    }
    fn water_mirrors(&self, a: &Combine) {
        let c = self.c;
        c.clear_to(Target::SssTemp, 0.0, 0.0, 0.0, 1.0);
        c.clear_to(Target::SssTemp2, 0.0, 0.0, 0.0, 1.0);
        c.targets([Target::SssTemp, Target::None, Target::None], Depth::None);
        c.size(c.w / c.view.water.x, c.h / c.view.water.x);
        c.act(Act::WaterMirrors);
        c.full_size();
        c.copy(Target::SssWater, Target::SssTemp);
        if c.view.enlarges() {
            sss::ripples(c);
        }
        if a.ice == 0 && c.ask(Ask::Water) != 0 {
            c.scope(Scope::phase_ssfx_water_blur, || sss::water_blur(c));
            c.scope(Scope::phase_ssfx_water_waves, || sss::waves(c));
        }
    }

    /// Things that have their light already: glass, smoke, what shines, and the interface
    fn forward(&self, a: &Combine) {
        let c = self.c;
        c.scope(Scope::Forward_rendering, || {
            self.draw_to([self.picture, Target::Heat, Target::MotionVectors]);
            self.as_usual();
            c.act(Act::Forward);
        });
        if c.view.volume != 0 || a.volumetric != 0 && c.view.volume_lamps != 0 {
            screen::combine_volumetric(c);
        }
    }
    /// States for things of the level
    fn as_usual(&self) {
        let c = self.c;
        c.state(State::Cull, CULL_CCW);
        c.stencil(Stencil::off());
        c.state(State::Colors, ALL_COLORS);
    }

    /// Bloom, and what bends the picture. Says whether anything does.
    fn finish(&self, a: &Combine, eye: &mut Eye) -> bool {
        let c = self.c;
        c.stencil(Stencil::off());
        if self.msaa {
            c.scope(Scope::resolve_msaa, || {
                c.resolve(Target::Generic1, Target::Generic1Msaa);
                c.resolve(Target::Generic0, Target::Generic0Msaa);
            });
        }
        c.act(Act::AfterScene);
        c.scope(Scope::phase_bloom, || light::bloom(c, eye));

        let distort = a.distort != 0 && (c.view.menu != 0 || c.ask(Ask::Distort) != 0);
        if distort {
            c.scope(Scope::render_distort_objects, || {
                const STRAIGHT: f32 = 127.0 / 255.0;
                self.draw_to([self.bends, Target::None, Target::None]);
                c.clear_to(self.bends, STRAIGHT, STRAIGHT, 0.0, STRAIGHT);
                self.as_usual();
                c.act(Act::Distort);
            });
        }
        c.stencil(Stencil::off());
        distort
    }
}

fn scope_marks(c: &Canvas) {
    screen::reticle(c);
    c.act(Act::ScopeMarks);
}

/// Everything one can look through or that the eye does
fn glasses(c: &Canvas, a: &Combine) {
    let v = c.view;
    if a.dof != 0 {
        c.scope(Scope::phase_dof, || screen::dof(c));
    }
    c.scope(Scope::phase_lut, || screen::lut(c));
    if v.mask.x > 0.0 {
        c.scope(Scope::phase_gasmask, || {
            screen::dudv(c);
            if v.drops.x > 0.0 {
                screen::drops(c);
            }
        });
    }
    if v.night_vision > 0 {
        c.scope(Scope::phase_nightvision, || screen::night_vision(c));
    }
    if v.heat_vision > 0 {
        c.scope(Scope::phase_heatvision, || screen::heat_vision(c));
    }
    if a.scope_fake != 0 {
        c.scope(Scope::phase_fakescope, || screen::fake_scope(c));
    }
}

/// For what looks where things were in the last picture
fn keep_positions(c: &Canvas, a: &Combine) {
    if a.second == 0 && (a.ssr != 0 || a.ao != 0 || a.il != 0) {
        c.scope(Scope::copy_prev_pos, || c.copy(Target::SssPosBefore, Target::Position));
    }
}

/// Screen Space Shaders 24: from the size that was drawn to that of the screen, with DLSS, FSR, TAA or nothing, into `SceneAa`.
/// `view` has the size of the screen afterwards.
fn enlarge(host: &Host, view: &mut View, a: &Combine) {
    use Target::*;
    let resize = |view: &mut View, size: [u32; 2]| {
        view.screen = size;
        let c = Canvas::new(host, view);
        c.resize_screen(size);
        c.full_size();
    };
    resize(view, a.target_size);
    let v = *view;
    let c = &Canvas::new(host, &v);
    if a.upscaler <= 0 || v.msaa != 0 {
        if a.taa != 0 {
            c.scope(Scope::phase_ssfx_taa, || sss::taa(c));
        } else {
            c.copy(SceneAa, Generic0);
        }
    } else {
        c.keep_depth();
        if let Some(act) = match a.upscaler {
            1 => Some(Act::Fsr),
            2 => Some(Act::Dlss),
            _ => Option::None,
        } {
            c.act(act);
            sss::sharpen(c);
        }
    }

    // Stencil and depth of what the player holds, at full size and without the small movements of the camera
    c.scope(Scope::SSFX_FULLRES_STENCIL, || {
        c.clear(SssTaaData);
        c.clear_depth_of(MoreTarget::UpscaledDepth);
        c.targets([SssTaaData, None, None], Depth::Upscaled);
        c.no_fourth_target();
        c.act(Act::HudFull);
        if a.scope_3d != 0 {
            c.act(Act::ScopeMask);
        }
    });
    c.scope(Scope::SSFX_POS_UPSCALE, || sss::upscale(c));
    if a.scope_3d != 0 && c.ask(Ask::ScopeFix) != 0 {
        c.scope(Scope::SCOPE_RENDERING_3DSS, || {
            c.clear(ScopeMask);
            c.targets([ScopeMask, None, None], Depth::Upscaled);
            c.act(Act::ScopeMask);
            c.targets([SceneAa, None, None], Depth::None);
            c.act(Act::ScopeBorder);
            scope_marks(c);
        });
    }
    c.act(Act::ForgetHud);

    keep_positions(c, a);
    if c.ask(Ask::AfterUpscaling) != 0 {
        c.targets([SceneAa, None, None], Depth::Upscaled);
        c.act(Act::AfterUpscaling);
    }
    if a.second != 0 {
        return;
    }
    // Blur and bloom at the size of the window
    resize(view, a.real_size);
    let real = &Canvas::new(host, view);
    screen::blur(real);
    if v.sss_bloom != 0 {
        real.scope(Scope::phase_ssfx_bloom, || sss::bloom(real));
    }
    resize(view, a.target_size);
    if v.sss_bloom == 0 {
        screen::bloom(c);
    }
}

/// Colors as the settings want them, smooth edges, blur of what moves, and what bends the picture
fn colors(c: &Canvas, a: &Combine, distort: bool, blur: Vec2) {
    let v = c.view;
    c.targets([if v.enlarges() { Target::SceneFinal } else { v.beside() }, Target::None, Target::None], Depth::Screen);
    c.state(State::Cull, CULL_NONE);
    c.stencil(Stencil::off());
    c.scope(Scope::combine_2, || {
        c.vertices(&effects::around(c.w, c.h));
        let shader = if v.msaa != 0 { Shader::CombineMsaa0 } else { Shader::Combine };
        c.element(shader, if a.smooth != 0 { 1 } else { 2 } + if distort { 2 } else { 0 });
        let three = |name, v: &Vec3| {
            c.number(name, v.x, v.y, v.z, 0.0);
        };
        three(c"e_barrier", &a.aa_barrier);
        three(c"e_weights", &a.aa_weight);
        three(c"e_kernel", &Vec3::new(a.aa_kernel, a.aa_kernel, a.aa_kernel));
        c.movement().number(c"m_blur", blur.x, blur.y, 0.0, 0.0).vector(c"mask_control", &v.mask);
        let names = [c"tnmp_a", c"tnmp_b", c"tnmp_c", c"tnmp_d", c"tnmp_e", c"tnmp_f", c"tnmp_w", c"tnmp_exposure", c"tnmp_gamma", c"tnmp_onoff"];
        for (name, x) in names.into_iter().zip(a.tones) {
            c.single(name, x);
        }
        c.draw::<effects::Around>();
    });
    c.stencil(Stencil::off());
}

//! What a pass draws with: its targets, its shader, the numbers for that shader and four corners.
//! The targets and shaders are in [`Kept`]. [`super::super::backend`] binds and draws, as it knows what is bound already.

use super::View;
use crate::gpu::dx11::card_orders::Orders;
use crate::gpu::dx11::context::Object;
use crate::graphics::shaders::{self, Element};
use crate::graphics::target;
pub use crate::graphics::targets::{Kept, MoreTarget};
use crate::math::Matrix;
use crate::math::color::rgba;
use crate::math::{Vec2, Vec4, EPS_S};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use std::sync::OnceLock;

/// Rigs know them by number, so new ones go at the end. Not all of them are there with all settings.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[rustfmt::skip]
pub enum Target {
    None, Generic, Generic0, Generic1, Generic2, GenericTemp, Generic0Msaa, Generic1Msaa, Color, Position, SceneAa, SceneFinal,
    BlurH2, Blur2, BlurH4, Blur4, BlurH8, Blur8, Dof, PpBloom, SmaaEdges, SmaaBlend, Sunshafts0, Sunshafts1,
    Bloom1, Bloom2, Lum64, Lum8, LumNew, Hdr0, Hdr1, HalfDepth, Ssao, MinMax, Icons,
    UpscaledPos, UpscaledHeat, UpscaledPosBefore, UpscaledDataBefore,
    Sss, SssTemp, SssTemp2, SssTemp3, SssPosSpecial, SssTerrainHeight, SssAccum, SssSsr, SssWaves, SssWavesTemp, SssAo, SssIl, SssShadows,
    SssBloom1, SssBloomLens, SssBloom2, SssBloom4, SssBloom8, SssBloom16, SssBloom32, SssBloom64,
    SssBloom32Up, SssBloom16Up, SssBloom8Up, SssBloom4Up,
    SssRain, SssRipples, SssRipplesBefore, SssVolumetric, SssVolumetricTemp, SssTaaBefore, SssTaaData,
    Heat, MotionVectors, SssWater, SssPosBefore, ScopeMask,
    SssLampsTemp, SssLamps, SssLamps2,
    Accumulator, SssBloomEmissive, IconsRaw, IconsRawMsaa,
    /// The picture that is shown
    Screen,
}
/// Rigs know them by number, so new ones go at the end.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[rustfmt::skip]
pub enum Shader {
    None, Occlusion, Sunshafts, Ssao, Hdao, HdaoMsaa, Blur, Dof, PpBloom, Drops, Dudv, NightVision, FakeScope, HeatVision, Smaa, Lut,
    MinMax, MsaaEdges, Bloom, BloomMsaa, HdrBloomDown, HdrBloomBlur, HdrBloomUp, HdrFlareDown, HdrFlareMake, HdrFlareBlur, HdrFlareUp,
    Luminance, CombineVolumetric, Post, PostMsaa, Icons,
    SssPosSpecial, SssFog, SssMotionBlur, SssTaa, SssRain, SssBloom, SssBloomLens, SssBloomUp, SssBloomDown, SssShadows, SssSsr, SssVolumetric,
    SssUpscale, SssTerrain, SssWater, SssAo,
    Combine, CombineMsaa0, CombineMsaa1, CombineMsaa2, CombineMsaa3, CombineMsaa4, CombineMsaa5, CombineMsaa6, CombineMsaa7,
    SssLamps, LampMask, Menu,
}
/// Names that profilers show
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
#[rustfmt::skip]
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
pub enum Scope {
    phase_hdao, phase_downsamp, phase_ssao, phase_ssfx_ao, phase_ssfx_il, combine_sky, combine_1, copy_generic_temp,
    phase_ssfx_ssr, phase_ssfx_water, phase_ssfx_water_blur, phase_ssfx_water_waves, render_water, phase_ssfx_rain, render_last, copy_glass,
    Forward_rendering, resolve_msaa, phase_bloom, render_distort_objects, phase_sunshafts, phase_ssfx_fog_scattering,
    phase_ssfx_motion_blur, phase_3DSSReticle, phase_blur, phase_pp_bloom, phase_dof, phase_lut, phase_gasmask, phase_nightvision,
    phase_heatvision, phase_fakescope, SMAA, phase_ssfx_taa, SSFX_FULLRES_STENCIL, SSFX_POS_UPSCALE, SCOPE_RENDERING_3DSS, copy_prev_pos,
    phase_ssfx_bloom, combine_2, phase_hdr10_bloom, phase_hdr10_lens_flare, render_flares, phase_pp, accum_direct_volumetric,
    render_rain, SE_SUN_SMAP, SE_SUN_SMAP_GRASS, SE_SUN_NEAR_MINMAX_GENERATE, SE_SUN_LIGHT,
    SHADOWED_LIGHTS, PHASE_VIS_UPDATE, PHASE_CALC_POOLS, GENERATE_SHMAPS, RENDER_SHADOWS, SPOT_LIGHTS_ACCUM_SH, ACCUM_VOLUMETRIC,
    UNSHADOWED_LIGHTS, POINT_LIGHTS_ACCUM_UNSH, SPOT_LIGHTS_ACCUM_UNSH,
    render_menu, phase_scene_prepare, DEFER_SKY_MVECTORS, DEFER_PART0_SPLIT, DEFER_SCOPE_ZB_COPY, DEFER_TEST_LIGHT_VIS, DEFER_PART1_SPLIT,
    DEFER_WALLMARKS, MARK_MSAA_EDGES, phase_ssfx_special_pos, DEFER_RAIN, phase_ssfx_sss, phase_ssfx_sss_ext, DEFER_SUN, DEFER_SELF_ILLUM,
    DEFER_EMISSIVE_BLOOM, DEFER_LIGHT_NO_OCCQ, DEFER_LIGHT_OCCQ, phase_ssfx_volumetric_blur, DEFER_LIGHT_COMBINE, phase_bus, UPSCALER_FSR, UPSCALER_DLSS,
    fog_volume,
}
const SCOPES: usize = Scope::fog_volume as usize + 1;
impl Scope {
    /// As profilers want its name
    pub(crate) fn wide(self) -> &'static [u16] {
        static ALL: [OnceLock<Vec<u16>>; SCOPES] = [const { OnceLock::new() }; SCOPES];
        ALL[self as usize].get_or_init(|| format!("{self:?}\0").encode_utf16().collect())
    }
    /// The larger parts of a picture have colors, the others 0.
    pub(crate) fn color(self) -> u32 {
        use Scope::*;
        match self {
            phase_scene_prepare | DEFER_PART0_SPLIT | DEFER_PART1_SPLIT => 0xff4c_8bf5,
            DEFER_SUN | DEFER_SELF_ILLUM | DEFER_LIGHT_NO_OCCQ | DEFER_LIGHT_OCCQ | DEFER_LIGHT_COMBINE => 0xfff5_b74c,
            combine_1 | combine_2 => 0xff5f_c27e,
            phase_bloom | phase_ssfx_bloom | phase_pp => 0xffb0_6fd6,
            _ => 0,
        }
    }
}
/// What the rest of the renderer does in between
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
#[rustfmt::skip]
pub enum Act {
    AfterLights, BrightnessBegin, Sky, SkyPictures, WaterMirrors, Water, Last, Forward, AfterScene, Distort, ScopeMarks,
    Fsr, Dlss, HudFull, ScopeMask, ScopeBorder, ForgetHud, AfterUpscaling, Flares, BeforeLast,
    BrightnessEnd, AfterAll,
}
/// `XrRsAsk`: what the renderer has found by now
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum Ask {
    /// Water is seen
    Water,
    /// Something that bends what is behind it, like hot air
    Distort,
    /// A scope in 3D has a gap to close
    ScopeFix,
    AfterUpscaling,
    /// Rays put what mirrors show over what the shader of Screen Space Shaders has found, or without those over the picture.
    Mirrors,
}
/// The buffer of depth and stencil
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Depth {
    None,
    Screen,
    Msaa,
    /// `rt_tempzb`: of the picture after it was made larger
    Upscaled,
    /// Of the pictures of items
    Icons,
}
#[derive(Clone, Copy, Debug)]
pub enum WhichMatrix {
    Current,
    Previous,
    PreviousToCurrent,
    /// From the camera to the world
    Camera,
}
/// `XrRsPassState`
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum State {
    Cull,
    DepthTest,
    DepthFunc,
    Colors,
    /// Which samples of MSAA are written
    Samples,
}
/// D3DCULL_
pub const CULL_NONE: u32 = 1;
pub const CULL_CW: u32 = 2;
pub const CULL_CCW: u32 = 3;
/// D3DCMP_
pub const LESS: u32 = 2;
pub const EQUAL: u32 = 3;
pub const LESS_EQUAL: u32 = 4;
pub const GREATER_EQUAL: u32 = 7;
pub const ALWAYS: u32 = 8;
/// D3DSTENCILOP_
pub const KEEP: u32 = 1;
pub const ZERO: u32 = 2;
const REPLACE: u32 = 3;
/// D3DCOLORWRITEENABLE_
pub const ALL_COLORS: u32 = 15;
pub const WITHOUT_ALPHA: u32 = 7;

/// `XrRsPassStep`: what one drawing needs, all in one call. A part that is not said stays as it was.
#[repr(C)]
pub(in crate::graphics) struct Step {
    /// Three, if `set_targets`; the fourth if `set_fourth`
    pub(in crate::graphics) targets: [Object; 4],
    pub(in crate::graphics) depth: Object,
    pub(in crate::graphics) vertices: *const c_void,
    /// Null for none
    pub(in crate::graphics) element: *mut Element,
    pub(in crate::graphics) set_targets: u32,
    pub(in crate::graphics) set_fourth: u32,
    pub(in crate::graphics) set_depth: u32,
    /// Both sides of triangles, no stencil
    pub(in crate::graphics) plain: u32,
    pub(in crate::graphics) form: u32,
}
pub(in crate::graphics) const NO_STEP: Step =
    Step { targets: [null_mut(); 4], depth: null_mut(), vertices: null(), element: null_mut(), set_targets: 0, set_fourth: 0, set_depth: 0, plain: 0, form: 0 };

/// `XrRsPassHost`: the graphics card and what C++ does.
#[repr(C)]
pub struct Host {
    pub(in crate::graphics) to: *mut c_void,
    pub(in crate::graphics) kept: *mut Kept,
    pub(in crate::graphics) card: Orders,
    /// The picture that is shown, and its depth
    pub(in crate::graphics) shown: Object,
    pub(in crate::graphics) shown_depth: Object,
    /// `Device.dwWidth` and `dwHeight`
    pub(in crate::graphics) screen: *mut [u32; 2],
    /// From the camera to the world
    pub(in crate::graphics) camera: *const Matrix,
    pub(in crate::graphics) step: extern "C-unwind" fn(*mut c_void, &Step),
    /// Four corners of that form, those that were written last
    pub(in crate::graphics) draw: extern "C-unwind" fn(*mut c_void, form: u32),
    pub(in crate::graphics) number: extern "C-unwind" fn(*mut c_void, name: *const c_char, &Vec4),
    pub(in crate::graphics) single: extern "C-unwind" fn(*mut c_void, name: *const c_char, f32),
    pub(in crate::graphics) row: extern "C-unwind" fn(*mut c_void, name: *const c_char, row: u32, &Vec4),
    pub(in crate::graphics) matrix: extern "C-unwind" fn(*mut c_void, name: *const c_char, &Matrix),
    pub(in crate::graphics) state: extern "C-unwind" fn(*mut c_void, State, u32),
    pub(in crate::graphics) stencil: extern "C-unwind" fn(*mut c_void, &Stencil),
    /// All that a compute shader reads, and then the shader itself
    pub(in crate::graphics) computes: extern "C-unwind" fn(*mut c_void, &Element),
    pub(in crate::graphics) compute: extern "C-unwind" fn(*mut c_void, x: u32, y: u32),
    /// Of the picture that the shader has there
    pub(in crate::graphics) picture_size: extern "C-unwind" fn(*mut c_void, stage: u32, out: &mut [u32; 2]),
    /// `::Random.randI`: below that
    pub(in crate::graphics) random: extern "C-unwind" fn(*mut c_void, below: i32) -> i32,
    pub(in crate::graphics) act: extern "C-unwind" fn(*mut c_void, Act),
    pub(in crate::graphics) ask: extern "C-unwind" fn(*mut c_void, Ask) -> u32,
    /// Does the part, and profilers show it by that name
    pub(in crate::graphics) scope: extern "C-unwind" fn(*mut c_void, Scope, part: extern "C-unwind" fn(*mut c_void), data: *mut c_void),
    pub(in crate::graphics) whole_number: extern "C-unwind" fn(*mut c_void, name: *const c_char, i32),
    pub(in crate::graphics) memory: extern "C-unwind" fn(*mut c_void, name: *const c_char, bytes: u32) -> *mut c_void,
}
const _: () = assert!(size_of::<Step>() == 80 && size_of::<Host>() == 192);

/// In the order of `CBackend::set_Stencil`
#[repr(C)]
#[derive(Default)]
pub struct Stencil {
    pub(in crate::graphics) on: u32,
    pub(in crate::graphics) compare: u32,
    pub(in crate::graphics) value: u32,
    pub(in crate::graphics) mask: u32,
    pub(in crate::graphics) write_mask: u32,
    pub(in crate::graphics) fail: u32,
    pub(in crate::graphics) pass: u32,
    pub(in crate::graphics) depth_fail: u32,
}
impl Stencil {
    pub fn off() -> Self {
        Self::only(0, ALWAYS, 0, 0)
    }
    /// Draws only where the stencil says so, and leaves it
    pub fn only(on: u32, compare: u32, value: u32, mask: u32) -> Self {
        Self { on, compare, value, mask, write_mask: 0, fail: KEEP, pass: KEEP, depth_fail: KEEP }
    }
    /// Draws where the stencil says so, and marks what is behind something
    pub fn mark_behind(compare: u32, value: u32, mask: u32, write_mask: u32) -> Self {
        Self { on: 1, compare, value, mask, write_mask, fail: KEEP, pass: KEEP, depth_fail: REPLACE }
    }
    /// Draws where the stencil says so, and does `pass` with it
    pub fn then(compare: u32, value: u32, mask: u32, write_mask: u32, pass: u32) -> Self {
        Self { on: 1, compare, value, mask, write_mask, fail: KEEP, pass, depth_fail: KEEP }
    }
    pub fn write(on: u32, compare: u32, value: u32, mask: u32, write_mask: u32) -> Self {
        Self { on, compare, value, mask, write_mask, fail: KEEP, pass: REPLACE, depth_fail: KEEP }
    }
}

/// What the vertices are made of: which geometry of `CRenderTarget`
pub trait Form {
    const FORM: u32;
}
/// `FVF::TL`
#[repr(C)]
pub struct Corner {
    pub p: Vec4,
    pub color: u32,
    pub uv: Vec2,
}
impl Form for Corner {
    const FORM: u32 = 0;
}
/// `FVF::TL2uv`
#[repr(C)]
pub struct CornerTwo {
    pub p: Vec4,
    pub color: u32,
    pub uv: [Vec2; 2],
}
impl Form for CornerTwo {
    const FORM: u32 = 1;
}
impl Form for super::super::effects::One {
    const FORM: u32 = 2;
}
impl Form for super::super::effects::Four {
    const FORM: u32 = 3;
}
impl Form for super::super::effects::Eight {
    const FORM: u32 = 4;
}
impl Form for super::super::effects::Around {
    const FORM: u32 = 6;
}
/// `TL_2c3uv`: the last pass
#[repr(C)]
pub struct CornerPost {
    pub p: Vec4,
    pub colors: [u32; 2],
    pub uv: [Vec2; 3],
}
impl Form for CornerPost {
    const FORM: u32 = 5;
}
const _: () = assert!(size_of::<Corner>() == 28 && size_of::<CornerTwo>() == 36 && size_of::<CornerPost>() == 48);

/// Left below, left above, right below, right above; `make` gets right and below as 0 or 1.
pub fn corners<T>(make: impl Fn(f32, f32) -> T) -> [T; 4] {
    [make(0.0, 1.0), make(0.0, 0.0), make(1.0, 1.0), make(1.0, 0.0)]
}

pub const BLACK: u32 = rgba(0, 0, 0, 255);
pub const WHITE: u32 = rgba(255, 255, 255, 255);

/// Draws, without knowing the screen
#[derive(Clone, Copy)]
pub struct Brush<'a> {
    host: &'a Host,
}
impl<'a> Brush<'a> {
    pub fn new(host: &'a Host) -> Self {
        Self { host }
    }
    /// SAFETY of this and of all that is done with it: C++ made the host for this pass, and what it points to stays until the pass
    /// has ended. Only the thread that draws has it, and no reference to it is kept while C++ is called.
    fn kept(&self) -> *mut Kept {
        self.host.kept
    }
    /// One that is made for the settings of now
    fn target(&self, target: Target) -> Option<&'a target::Target> {
        unsafe { (*self.kept()).target(target as u32) }
    }
    fn more(&self, target: MoreTarget) -> Option<&'a target::Target> {
        unsafe { (*self.kept()).target(target as u32) }
    }
    fn depth(&self, depth: Depth) -> Option<&'a target::Target> {
        self.more(match depth {
            Depth::None | Depth::Screen => return None,
            Depth::Msaa => MoreTarget::MsaaDepth,
            Depth::Upscaled => MoreTarget::UpscaledDepth,
            Depth::Icons => MoreTarget::IconsDepth,
        })
    }
    fn depth_view(&self, depth: Depth) -> Object {
        if depth == Depth::Screen { self.host.shown_depth } else { self.depth(depth).map_or(null_mut(), |t| t.is.depth) }
    }
    fn shader(&self, shader: Shader, element: u32) -> *mut Element {
        if shader == Shader::None {
            return null_mut();
        }
        let shader: Option<&shaders::Shader> = unsafe { (*self.kept()).shader(shader as u32) };
        shader.map_or(null_mut(), |s| s.element(element))
    }
    fn now_as_large_as(&self, size: [u32; 2]) {
        unsafe { (*self.kept()).size = size }
    }
    /// How large what is drawn to is
    pub fn target_size(&self) -> [u32; 2] {
        unsafe { (*self.kept()).size }
    }
    fn screen(&self) -> [u32; 2] {
        unsafe { *self.host.screen }
    }
    /// From now on, all takes the screen for as large as this
    pub fn resize_screen(&self, size: [u32; 2]) {
        unsafe { *self.host.screen = size }
    }

    /// The step in which these are the targets. What is drawn is as large as the first one, or else as the depth.
    fn into(&self, targets: [Target; 3], depth: Depth) -> Step {
        let view = |target| self.target(target).map_or(null_mut(), |t| t.is.colours);
        let views = if targets[0] == Target::Screen {
            self.now_as_large_as(self.screen());
            [self.host.shown, null_mut(), null_mut(), null_mut()]
        } else {
            if let Some(first) = self.target(targets[0]).or(self.depth(depth)) {
                self.now_as_large_as(first.size);
            }
            [view(targets[0]), view(targets[1]), view(targets[2]), null_mut()]
        };
        Step { targets: views, depth: self.depth_view(depth), set_targets: 1, set_depth: 1, ..NO_STEP }
    }
    pub fn targets(&self, targets: [Target; 3], depth: Depth) {
        self.step(self.into(targets, depth));
    }
    /// The same, and what is drawn is as large as the screen. They may all be nothing.
    pub fn screen_targets(&self, targets: [Target; 3], depth: Depth) {
        let step = self.into(targets, depth);
        self.now_as_large_as(self.screen());
        self.step(step);
    }
    pub fn four_targets(&self, [a, b, c, fourth]: [Target; 4], depth: Depth) {
        let mut step = self.into([a, b, c], depth);
        if let Some(fourth) = self.target(fourth) {
            step.targets[3] = fourth.is.colours;
            step.set_fourth = 1;
        }
        self.step(step);
    }
    /// The targets stay.
    pub fn only_depth(&self, depth: Depth) {
        self.step(Step { depth: self.depth_view(depth), set_depth: 1, ..NO_STEP });
    }
    pub fn no_fourth_target(&self) {
        self.step(Step { set_fourth: 1, ..NO_STEP });
    }
    /// Draws into this depth and nothing else
    pub fn depth_only(&self, target: MoreTarget) {
        let target = self.more(target);
        if let Some(target) = target {
            self.now_as_large_as(target.size);
        }
        self.step(Step { depth: target.map_or(null_mut(), |t| t.is.depth), set_targets: 1, set_depth: 1, ..NO_STEP });
    }
    /// The next drawings use this shader.
    pub fn element(&self, shader: Shader, element: u32) {
        self.step(Step { element: self.shader(shader, element), ..NO_STEP });
    }
    pub fn vertices<T: Form>(&self, vertices: &[T; 4]) {
        self.step(Step { vertices: vertices.as_ptr().cast(), form: T::FORM, ..NO_STEP });
    }
    /// The targets, the corners and the shader. `plain`: also both sides of triangles, and no stencil.
    pub fn begin<T: Form>(&self, to: Target, depth: Depth, plain: bool, vertices: &[T; 4], shader: Shader, element: u32) {
        self.begin_all([to, Target::None, Target::None], depth, plain, vertices, shader, element);
    }
    fn begin_all<T: Form>(&self, targets: [Target; 3], depth: Depth, plain: bool, vertices: &[T; 4], shader: Shader, element: u32) {
        let element = self.shader(shader, element);
        self.step(Step { plain: plain as u32, vertices: vertices.as_ptr().cast(), form: T::FORM, element, ..self.into(targets, depth) });
    }
    fn step(&self, step: Step) {
        (self.host.step)(self.host.to, &step);
    }
    /// Draws the corners that were written last.
    pub fn draw<T: Form>(&self) {
        (self.host.draw)(self.host.to, T::FORM);
    }

    pub fn finish(&self) {
        self.draw::<Corner>();
    }

    // ---- Numbers for the shader. One that it does not have is left out.

    pub fn number(&self, name: &CStr, x: f32, y: f32, z: f32, w: f32) -> &Self {
        self.vector(name, &Vec4::new(x, y, z, w))
    }
    pub fn vector(&self, name: &CStr, v: &Vec4) -> &Self {
        (self.host.number)(self.host.to, name.as_ptr(), v);
        self
    }
    pub fn single(&self, name: &CStr, v: f32) -> &Self {
        (self.host.single)(self.host.to, name.as_ptr(), v);
        self
    }
    pub fn whole_number(&self, name: &CStr, v: i32) -> &Self {
        (self.host.whole_number)(self.host.to, name.as_ptr(), v);
        self
    }
    /// Where the numbers of an array go, or null if the shader has none
    pub fn memory(&self, name: &CStr, bytes: u32) -> *mut c_void {
        (self.host.memory)(self.host.to, name.as_ptr(), bytes)
    }
    pub fn row(&self, name: &CStr, row: u32, v: &Vec4) -> &Self {
        (self.host.row)(self.host.to, name.as_ptr(), row, v);
        self
    }
    pub fn matrix(&self, name: &CStr, which: WhichMatrix) -> &Self {
        let m = unsafe {
            let kept = &*self.kept();
            match which {
                WhichMatrix::Current => kept.current,
                WhichMatrix::Previous => kept.previous,
                WhichMatrix::PreviousToCurrent => kept.previous_to_current,
                WhichMatrix::Camera => *self.host.camera,
            }
        };
        self.set_matrix(name, &m)
    }
    pub fn set_matrix(&self, name: &CStr, m: &Matrix) -> &Self {
        (self.host.matrix)(self.host.to, name.as_ptr(), m);
        self
    }
    /// Where the camera is and where it was, in the last picture
    pub fn movement(&self) -> &Self {
        self.matrix(c"m_current", WhichMatrix::Current).matrix(c"m_previous", WhichMatrix::Previous)
    }

    // ---- The rest

    /// Draws only to so much of the targets
    pub fn size(&self, w: f32, h: f32) {
        self.part([0.0, 0.0, w, h]);
    }
    /// Draws only there: left, top, width and height
    pub fn part(&self, part: [f32; 4]) {
        unsafe { self.host.card.part(part) }
    }
    /// Draws to all of the targets
    pub fn whole_view(&self) {
        let [w, h] = self.target_size().map(|n| n as f32);
        self.size(w, h);
    }
    /// The light alone, without depth, until the targets are set again
    pub fn only_accumulator(&self) {
        if let Some(target) = self.target(Target::Accumulator) {
            unsafe { self.host.card.draw_only_to(target.is.colours) }
        }
    }
    pub fn clear(&self, target: Target) {
        self.clear_to(target, 0.0, 0.0, 0.0, 0.0);
    }
    pub fn clear_to(&self, target: Target, r: f32, g: f32, b: f32, a: f32) {
        if let Some(target) = self.target(target) {
            unsafe { self.host.card.clear_colours(target.is.colours, [r, g, b, a]) }
        }
    }
    /// With the stencil
    pub fn clear_depth(&self, depth: Depth) {
        let view = self.depth_view(depth);
        if !view.is_null() {
            unsafe { self.host.card.clear_depth(view, true) }
        }
    }
    /// Without the stencil
    pub fn clear_depth_of(&self, target: MoreTarget) {
        if let Some(target) = self.more(target) {
            unsafe { self.host.card.clear_depth(target.is.depth, false) }
        }
    }
    pub fn copy(&self, to: Target, from: Target) {
        if let (Some(to), Some(from)) = (self.target(to), self.target(from)) {
            unsafe { self.host.card.copy(to.is.surface, from.is.surface) }
        }
    }
    /// The depth of the screen, for the upscalers
    pub fn keep_depth(&self) {
        if let Some(to) = self.more(MoreTarget::UpscaledDepth) {
            unsafe { self.host.card.copy_seen(to.is.surface, self.host.shown_depth) }
        }
    }
    /// The smaller versions of a picture
    pub fn mips(&self, target: Target) {
        if let Some(target) = self.target(target) {
            unsafe { self.host.card.make_mips(target.seen) }
        }
    }
    /// The samples of MSAA to one
    pub fn resolve(&self, to: Target, from: Target) {
        if let (Some(to), Some(from)) = (self.target(to), self.target(from)) {
            unsafe { self.host.card.resolve(to.is.surface, from.is.surface) }
        }
    }
    pub fn state(&self, what: State, value: u32) {
        (self.host.state)(self.host.to, what, value);
    }
    pub fn stencil(&self, stencil: Stencil) {
        (self.host.stencil)(self.host.to, &stencil);
    }
    pub fn compute(&self, shader: Shader, to: Target, x: u32, y: u32) {
        let (element, Some(to)) = (self.shader(shader, 0), self.target(to)) else { return };
        let Some(element) = (unsafe { element.as_ref() }) else { return };
        (self.host.computes)(self.host.to, element);
        unsafe {
            let off = self.host.card.take_off();
            self.host.card.compute_into(to.is.unordered);
            (self.host.compute)(self.host.to, x, y);
            self.host.card.compute_into(null_mut());
            self.host.card.put_back(off);
        }
    }
    pub fn picture_size(&self, stage: u32) -> [u32; 2] {
        let mut size = [0; 2];
        (self.host.picture_size)(self.host.to, stage, &mut size);
        size
    }
    pub fn random(&self, below: i32) -> i32 {
        (self.host.random)(self.host.to, below)
    }
    pub fn act(&self, what: Act) {
        (self.host.act)(self.host.to, what);
    }
    pub fn ask(&self, what: Ask) -> u32 {
        (self.host.ask)(self.host.to, what)
    }
    pub fn scope<F: FnMut()>(&self, name: Scope, mut part: F) {
        extern "C-unwind" fn run<F: FnMut()>(part: *mut c_void) {
            // Safety: `scope` of the host calls this at once, with what it got.
            unsafe { (*part.cast::<F>())() }
        }
        (self.host.scope)(self.host.to, name, run::<F>, (&raw mut part).cast());
    }
}

pub struct Canvas<'a> {
    brush: Brush<'a>,
    pub view: &'a View,
    /// Of the screen, `Device.dwWidth` and `dwHeight`
    pub w: f32,
    pub h: f32,
}
impl<'a> core::ops::Deref for Canvas<'a> {
    type Target = Brush<'a>;
    fn deref(&self) -> &Brush<'a> {
        &self.brush
    }
}
impl<'a> Canvas<'a> {
    pub fn new(host: &'a Host, view: &'a View) -> Self {
        Self { brush: Brush::new(host), view, w: view.screen[0] as f32, h: view.screen[1] as f32 }
    }
    pub fn with(&self, view: &'a View) -> Self {
        Self::new(self.host, view)
    }

    // ---- The whole screen

    /// All of the screen, with the picture up to `far`
    pub fn whole(&self, w: f32, h: f32, color: u32, far: [f32; 2]) -> [Corner; 4] {
        corners(|x, y| Corner { p: Vec4::new(x * w, y * h, EPS_S, 1.0), color, uv: Vec2::new(x * far[0], y * far[1]) })
    }
    /// Begins a pass over the screen; `finish` draws it.
    pub fn over(&self, to: Target, depth: Depth, color: u32, shader: Shader, element: u32) -> &Self {
        self.begin(to, depth, true, &self.whole(self.w, self.h, color, [1.0; 2]), shader, element);
        self
    }
    /// The same with only a part of the picture that is read
    pub fn over_part(&self, to: Target, depth: Depth, far: [f32; 2], shader: Shader, element: u32) -> &Self {
        self.begin(to, depth, true, &self.whole(self.w, self.h, BLACK, far), shader, element);
        self
    }
    /// The same for several targets
    pub fn over_all(&self, targets: [Target; 3], color: u32, shader: Shader, element: u32) -> &Self {
        let vertices = self.whole(self.w, self.h, color, [1.0; 2]);
        self.begin_all(targets, Depth::None, true, &vertices, shader, element);
        self
    }
    /// All of the screen again
    pub fn full_size(&self) {
        self.size(self.w, self.h);
    }
}

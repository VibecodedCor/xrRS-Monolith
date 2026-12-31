//! What happens to the finished picture: blur, bloom, masks, night vision, sharp edges, and the last pass.

use super::super::effects::{self, NoiseInput, ScreenInput};
use super::canvas::*;
use super::{Eye, PostEffects};
use crate::math::{Vec2, Vec4, EPS_S};

/// `phase_blur`: the picture in three sizes, each blurred
pub fn blur(c: &Canvas) {
    use Target::*;
    for (i, (part, to)) in [(0.5, [BlurH2, Blur2]), (0.25, [BlurH4, Blur4]), (0.125, [BlurH8, Blur8])].into_iter().enumerate() {
        let (w, h) = (c.w * part, c.h * part);
        for (down, to) in to.into_iter().enumerate() {
            c.begin(to, Depth::None, true, &c.whole(w, h, BLACK, [1.0; 2]), Shader::Blur, (i * 2 + down) as u32);
            c.number(c"blur_params", 1.0 - down as f32, down as f32, w, h).finish();
        }
    }
}
pub fn bloom(c: &Canvas) {
    c.over(Target::PpBloom, Depth::Screen, BLACK, Shader::PpBloom, 0);
    c.vector(c"pp_bloom_thresh", &c.view.pp_bloom_threshold).vector(c"pp_bloom_weight", &c.view.pp_bloom_weight).finish();
}

/// The picture is read, and what the shader makes of it is the picture afterwards. `numbers` are for the shader.
fn change(c: &Canvas, shader: Shader, element: u32, numbers: impl FnOnce()) {
    let (beside, picture) = if c.view.enlarges() { (Target::SceneFinal, Target::SceneAa) } else { (c.view.beside(), Target::Generic0) };
    c.over(beside, Depth::None, BLACK, shader, element);
    numbers();
    c.finish();
    c.copy(picture, beside);
}
pub fn dof(c: &Canvas) {
    let v = c.view;
    c.over(Target::Dof, Depth::Screen, BLACK, Shader::Dof, 0);
    c.number(c"dof_params", v.dof.x, v.dof.y, v.dof.z, v.dof_sky);
    c.number(c"dof_kernel", 0.5 / c.w * v.dof_size, 0.5 / c.h * v.dof_size, v.dof_size, 0.0).finish();
    change(c, Shader::Dof, 1, || ());
}
pub fn dudv(c: &Canvas) {
    change(c, Shader::Dudv, 0, || {
        c.vector(c"mask_control", &c.view.mask);
    });
}
pub fn drops(c: &Canvas) {
    let v = c.view;
    change(c, Shader::Drops, 0, || {
        c.number(c"drops_control", v.drops.x, v.drops.y, v.drops.z, 0.0).vector(c"mask_control", &v.mask);
    });
}
pub fn lut(c: &Canvas) {
    change(c, Shader::Lut, 0, || ());
}
pub fn night_vision(c: &Canvas) {
    change(c, Shader::NightVision, c.view.night_vision as u32, || ());
}
pub fn fake_scope(c: &Canvas) {
    change(c, Shader::FakeScope, c.view.night_vision as u32, || ());
}
pub fn heat_vision(c: &Canvas) {
    change(c, Shader::HeatVision, c.view.heat_vision as u32, || ());
}

/// Finds edges, how much both sides count, and mixes them.
pub fn smaa(c: &Canvas) {
    for (to, element, compare) in [(Target::SmaaEdges, 0, ALWAYS), (Target::SmaaBlend, 1, EQUAL)] {
        c.targets([to, Target::None, Target::None], Depth::None);
        c.state(State::Cull, CULL_NONE);
        c.stencil(Stencil::write(1, compare, 1, 0, 0));
        c.clear(to);
        c.vertices(&c.whole(c.w, c.h, BLACK, [1.0; 2]));
        c.element(Shader::Smaa, element);
        c.finish();
    }
    let beside = c.view.beside();
    c.over(beside, Depth::None, BLACK, Shader::Smaa, 2).finish();
    c.copy(Target::Generic0, beside);
}

/// Rays around things in front of the sun: a mask, blurred three times, over the picture
pub fn sunshafts(c: &Canvas) {
    let v = c.view;
    if v.sunshafts as f64 <= 0.001 {
        return;
    }
    let strength = if v.sunshafts < 1.0 { v.sunshafts * 2.0 } else { 1.0 };
    let corners = effects::whole(c.w, c.h);
    use Target::{Generic, Generic0, Sunshafts0, Sunshafts1};
    let steps = [(Sunshafts0, None), (Sunshafts1, Some(1.0)), (Sunshafts0, Some(0.7)), (Sunshafts1, Some(0.3)), (Generic, Some(0.0))];
    for (element, (to, part)) in steps.into_iter().enumerate() {
        c.begin(to, Depth::Screen, true, &corners, Shader::Sunshafts, element as u32);
        if let Some(part) = part {
            c.number(c"c_sunshafts", strength, v.sunshafts_length, part, v.sunshafts_radius);
        }
        c.draw::<effects::One>();
        if element >= 3 {
            c.stencil(Stencil::off());
        }
    }
    c.copy(Generic0, Generic);
}

/// `phase_pp`: noise, double sight and colors, into the picture that is shown
pub fn post(c: &Canvas, post: &PostEffects, eye: &mut Eye) {
    let v = c.view;
    c.targets([Target::Screen, Target::None, Target::None], Depth::Screen);
    c.element(if v.msaa != 0 { Shader::PostMsaa } else { Shader::Post }, if post.map > 0.001 { 4 } else { 0 });

    // Where in its picture the noise starts changes from time to time.
    let noise = effects::noise(&NoiseInput { time: eye.noise_time, passed: v.time, fps: post.noise_fps, scale: post.noise_scale, size: c.picture_size(2) });
    eye.noise_time = noise.time;
    if noise.moved {
        eye.noise_at = noise.size.map(|pixels| c.random(if pixels != 0 { pixels } else { 1 }) as u32);
    }
    let at = effects::screen(&ScreenInput {
        size: Vec2::new(c.w, c.h),
        blur: post.blur,
        gray: post.gray,
        noise: post.noise,
        dual: Vec2::new(post.dual[0], post.dual[1]),
        moved: Vec2::new(v.moved[0], v.moved[1]),
        screen: v.screen,
        noise_size: noise.size.map(|pixels| pixels as u32),
        noise_at: eye.noise_at,
        base_color: post.base_color,
        gray_color: post.gray_color,
    });
    c.vertices::<CornerPost>(&std::array::from_fn(|i| CornerPost { p: Vec4::new(at.p[i].x, at.p[i].y, EPS_S, 1.0), colors: [at.color, at.gray], uv: at.uv[i] }));
    c.number(c"c_brightness", post.add_color.x, post.add_color.y, post.add_color.z, 0.0);
    c.number(c"c_colormap", post.map, post.map_between, 0.0, 0.0);
    c.draw::<CornerPost>();
}

/// Icons of things in 3D. The shader wants places on the screen, however large the picture with the icons is.
pub fn icons(c: &Canvas) {
    c.targets([Target::Icons, Target::None, Target::None], Depth::None);
    c.size(c.view.icons[0] as f32, c.view.icons[1] as f32);
    c.vertices(&c.whole(c.w, c.h, WHITE, [1.0; 2]));
    c.element(Shader::Icons, 0);
    c.finish();
}
/// Before the marks of scopes in 3D are drawn into the picture, which they also read
pub fn reticle(c: &Canvas) {
    use Target::*;
    if c.view.enlarges() {
        c.copy(SceneFinal, SceneAa);
        c.targets([SceneAa, None, None], Depth::Upscaled);
    } else {
        c.copy(Generic2, Position);
        c.copy(GenericTemp, Generic0);
        c.targets([Generic0, Position, None], Depth::Screen);
    }
    c.state(State::Cull, CULL_CCW);
    c.stencil(Stencil::off());
    c.state(State::Colors, ALL_COLORS);
}

// ---- The stencil, and what other drawings start with

/// Before boxes are drawn to see whether anything of them is seen
pub fn occlusion(c: &Canvas) {
    c.targets([if c.view.msaa != 0 { Target::None } else { Target::Screen }, Target::None, Target::None], c.view.depth());
    c.element(Shader::Occlusion, 0);
    c.state(State::Cull, CULL_CCW);
    c.stencil(Stencil::only(1, LESS_EQUAL, 1, 0xFF));
    c.state(State::Colors, 0);
}
/// For the two passes that do not go by pixels
fn everywhere() -> [CornerTwo; 4] {
    let corner = |x: f32, y: f32, z: f32| CornerTwo { p: Vec4::new(x, y, z, 1.0), color: WHITE, uv: [Vec2::new((x + 1.0) / 2.0, (1.0 - y) / 2.0), Vec2::new(0.0, 0.0)] };
    [corner(-1.0, -1.0, 0.0), corner(-1.0, 1.0, EPS_S), corner(1.0, -1.0, EPS_S), corner(1.0, 1.0, EPS_S)]
}
fn draw_everywhere(c: &Canvas, stencil: u32, colors: u32) {
    c.stencil(Stencil::write(stencil, ALWAYS, 0x80, 0xFF, 0x80));
    c.state(State::Colors, colors);
    c.state(State::DepthFunc, ALWAYS);
    c.state(State::DepthTest, 0);
    c.state(State::Cull, CULL_NONE);
    c.draw::<CornerTwo>();
    c.state(State::Colors, ALL_COLORS);
}
/// Marks the pixels where the samples of MSAA differ.
pub fn msaa_edges(c: &Canvas) {
    c.begin(Target::None, Depth::Msaa, false, &everywhere(), Shader::MsaaEdges, 0);
    draw_everywhere(c, 1, 0);
}
/// The nearest and the farthest in each part of the shadows of the sun
/// `part`: of the sun's shadow maps
pub fn min_max(c: &Canvas, part: u32) {
    c.begin(Target::MinMax, Depth::None, false, &everywhere(), Shader::MinMax, part);
    draw_everywhere(c, 0, ALL_COLORS);
}
/// Before marks on walls are drawn, only where something is
pub fn wallmarks(c: &Canvas) {
    c.targets([Target::Color, Target::None, Target::None], c.view.depth());
    c.stencil(Stencil::only(1, LESS_EQUAL, 1, 0xFF));
    c.state(State::Cull, CULL_CCW);
    c.state(State::Colors, WITHOUT_ALPHA);
}
/// Light that is seen in the air, over the picture
pub fn combine_volumetric(c: &Canvas) {
    use Target::*;
    let to = if c.view.msaa != 0 { [Generic0Msaa, Generic1Msaa, None] } else { [Generic0, Generic1, None] };
    c.targets(to, c.view.depth());
    c.state(State::Colors, WITHOUT_ALPHA);
    c.vertices(&super::light::between([1.0; 2]));
    c.element(Shader::CombineVolumetric, 0);
    c.finish();
    c.state(State::Colors, ALL_COLORS);
}

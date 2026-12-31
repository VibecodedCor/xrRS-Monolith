//! Draws one model of whatever kind, `dxRender_Visual::Render`: those with bones, particles, and what all trees share.

use super::view::{self, Camera};
use super::{card, numbers, options, parts, weather, Mine};
use crate::graphics::backend::recorder::trees_now;
use crate::graphics::backend::{QuickName, Renderer, State, Transform};
use crate::graphics::draw_list::VisualPtr;
use crate::graphics::drawing::{Drawing, DrawingNow};
use crate::graphics::geometry::Geometry;
use crate::graphics::model::{kind, Visual};
use crate::graphics::model_file::{xr_rs_tree_wind, Wind, WindInput};
use crate::graphics::painter::Range;
use crate::graphics::particle_model::ParticleModel;
use crate::graphics::settings::*;
use crate::graphics::skin_draw;
use crate::math::{Matrix, Vec3, Vec4};
use crate::particles;
use crate::particles::def::effect_flags;
use crate::particles::draw::Scene as Sprites;
use core::mem::MaybeUninit;

/// Of the numbers in the vertices of trees: `FTreeVisual_quant`
const TREE_STEPS: i32 = 32768 / 16;

/// From where the shaders in use have what all trees share
static SHARED_CAMERA: Mine<Vec3> = Mine::new(Vec3::ZERO);

/// The graphics card, and what is the same for all models that are drawn now
pub(super) unsafe fn drawing() -> Drawing {
    let p = parts();
    let (shadows, shared_camera) = trees_now().map_or_else(|| (*p.phase == SHADOWS, SHARED_CAMERA.at()), |(shadows, camera, _)| (shadows, camera));
    card().drawing(&DrawingNow {
        camera: &raw const (*p.numbers).position,
        shared_camera,
        share,
        frame: *p.frame,
        shadows,
        tree_light: ps_r__Tree_SBC.get(),
    })
}
/// `PHASE_NORMAL`, `PHASE_SMAP`
pub(super) const PICTURE: u32 = 0;
pub(super) const SHADOWS: u32 = 1;

/// The wind of this picture. Only the thread that draws may ask.
pub(super) unsafe fn wind_now() -> Wind {
    let p = parts();
    let [x, y, z] = ps_r__Tree_Wave.get();
    let input = WindInput {
        time: *p.time,
        turn: ps_r__Tree_w_rot.get(),
        strength: weather().tree_strength,
        wave: Vec3::new(x, y, z),
        wave_speed: ps_r__Tree_w_speed.get(),
        steps: TREE_STEPS,
    };
    let mut wind = MaybeUninit::uninit();
    xr_rs_tree_wind(&input, *p.frame, &mut *wind.as_mut_ptr());
    wind.assume_init()
}
/// Tells the shaders what all trees share.
unsafe fn share() {
    static WAVE_BEFORE: QuickName = QuickName::new(c"prev_wave");
    static WIND_BEFORE: QuickName = QuickName::new(c"prev_wind");
    let p = parts();
    let (shared_camera, wind) = trees_now().map_or_else(|| (SHARED_CAMERA.at(), wind_now()), |(_, camera, wind)| (camera, wind));
    *shared_camera = (*p.numbers).position;

    let r = card();
    let [scale, wave, blows] = r.trees_share(*p.frame);
    r.row(scale, &[wind.scale, wind.scale, 0.0, 0.0]);
    r.row(wave, &row(&wind.wave));
    r.row(blows, &row(&wind.wind));
    r.row(r.quick(&WAVE_BEFORE), &row(&wind.wave_before));
    r.row(r.quick(&WIND_BEFORE), &row(&wind.wind_before));
    super::grass::tell_benders();
}
pub(super) fn row(v: &Vec4) -> [f32; 4] {
    [v.x, v.y, v.z, v.w]
}

pub(super) unsafe extern "C-unwind" fn draw(visual: VisualPtr, detail: f32) {
    let v = &*visual;
    if let Some(particles) = v.particles.as_ref() {
        return sprites(v, particles);
    }
    if !v.whole.is_null() {
        let in_picture = *parts().phase == PICTURE;
        let skins = card().skins(options().ssfx.motionvectors, in_picture, *parts().phase == SHADOWS, v);
        return skin_draw::part(&drawing(), &skins, v, detail);
    }
    drawing().any_model(visual, detail);
}
/// The same with volumes of fog
pub(super) unsafe extern "C-unwind" fn draw_any(visual: VisualPtr, detail: f32) {
    if (*visual).kind > kind::TREE_LEVELS {
        return crate::graphics::fog::game::draw(visual.cast_mut());
    }
    draw(visual, detail);
}

/// `D3DCULL_`
const CULL_NONE: u32 = 1;
const CULL_CW: u32 = 2;
const CULL_CCW: u32 = 3;

/// Where a thing is in the picture, for shaders that look behind it
unsafe fn tell_place_in_picture(r: Renderer) {
    let half = Matrix {
        i: Vec3::new(0.5, 0.0, 0.0),
        j: Vec3::new(0.0, -0.5, 0.0),
        c: Vec3::new(0.5, 0.5, 0.0),
        ..Matrix::IDENTITY
    };
    r.matrix(r.named(c"mVPTexgen"), &half.mul(&(*numbers()).full));
}

unsafe fn sprites(v: &Visual, p: &ParticleModel) {
    let (count, flags) = (p.count(), p.effect_flags());
    if count == 0 || flags & effect_flags::SPRITE == 0 {
        return;
    }
    let (r, n, geometry) = (card(), numbers(), v.mesh.geometry.cast::<Geometry>());
    let stride = (*geometry).stride;
    let mut first = 0;
    // Direct3D gives no memory only if the graphics card is gone.
    let to = r.fill(count * 4 * 4, stride, &mut first);
    if to.is_null() {
        return;
    }
    let (thing, redraw) = r.thing_now();
    // An effect with its own obj_tint value multiplies its vertex colours by it.
    let mut tint = Vec4::new(1.0, 1.0, 1.0, 1.0);
    let is_tinted = !thing.is_null() && (parts().tint)(thing, &mut tint);
    let place = |v: Vec3| particles::Vec3 { x: v.x, y: v.y, z: v.z };
    let mut scene = Sprites {
        run_flags: 0,
        xform: particles::Matrix::IDENTITY,
        camera_position: place((*n).position),
        camera_direction: place((*n).direction),
        camera_top: place((*n).top),
        camera_right: place((*n).right),
        fog_distance: weather().fog_distance,
        time_delta: *parts().time_step,
        redraw: redraw as u32,
        tinted: is_tinted as u32,
        tint: if is_tinted { row(&tint) } else { [1.0; 4] },
    };
    let is_seen = p.sprites(&mut scene, to.cast());
    r.filled(count * 4, stride);
    if !is_seen {
        return;
    }

    let mut scene_camera = None;
    if p.in_hands() {
        scene_camera = Some(Camera::hands());
        view::range(Range::Near);
        tell_place_in_picture(r);
    }
    r.transform(Transform::World, &Matrix::IDENTITY);
    r.geometry(geometry);
    let cull = match (flags & effect_flags::CULLING != 0, flags & effect_flags::CULL_CCW != 0) {
        (false, _) => CULL_NONE,
        (true, true) => CULL_CCW,
        (true, false) => CULL_CW,
    };
    r.state(State::Cull, cull);
    r.triangles(first, count * 4, 0, count * 2);
    r.state(State::Cull, CULL_CCW);
    if let Some(camera) = scene_camera {
        view::range(Range::All);
        camera.back();
        tell_place_in_picture(r);
    }
}

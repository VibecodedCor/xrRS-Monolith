//! The steps of a picture. Their order is in [`frame::picture`](crate::graphics::frame::picture).

use super::pass::{self, To};
use super::view::{self};
use super::{act, grass, marks, rays, NO_MATRIX, card, finds, is, kept, lights, made, maps, numbers, options, parts, recording, target, things, Act as GameAct, Ask, Mine};
use super::models::PICTURE;
use crate::graphics::backend::{State, Transform};
use crate::graphics::frame::picture::{
    xr_rs_frame_forward, xr_rs_frame_icons_begin, xr_rs_frame_icons_end, xr_rs_frame_picture, Act, Host, Icons, IconsKept, Kept, Part, Picture,
};
use crate::graphics::frame::xr_rs_frame_lamps_start;
use crate::graphics::hom;
use crate::graphics::lamp::level::xr_rs_sun;
use crate::graphics::painter::Range;
use crate::graphics::passes::canvas::Target;
use crate::graphics::picture_list::{xr_rs_pictures_begin, xr_rs_pictures_collects, xr_rs_pictures_end};
use crate::graphics::scene::draw::Step;
use crate::graphics::scene::xr_rs_scene_begin;
use crate::graphics::settings::{flags::*, *};
use crate::graphics::texture_budget as budget;
use crate::gpu::dx11::drawing_states::xr_rs_states_anisotropy;
use crate::math::{Matrix, Vec3};
use crate::reactions::shown::xr_rs_shown_wait;
use core::ffi::c_void;

static KEPT: Mine<Kept> = Mine::new(Kept { after_reset: 0, terrain: 0, shadows_sun: 0, shadows_lamps: 0, view: NO_MATRIX, full: NO_MATRIX });
static ICONS: Mine<IconsKept> = Mine::new(IconsKept { active: 0, project: NO_MATRIX, full: NO_MATRIX });

pub(super) unsafe fn again() {
    (*KEPT.at()).after_reset = 1;
}
pub(super) unsafe fn new_ground() {
    (*KEPT.at()).terrain = 1;
}


unsafe fn begin() {
    let p = parts();
    let mut tags = [0; 4];
    (p.tags)(&mut tags);
    xr_rs_scene_begin(p.scene, &tags, is(Ask::Second));
    view::range(Range::All);
}
unsafe fn anisotropy(most: u32) {
    xr_rs_states_anisotropy((*card().screen()).device, most);
}
extern "C-unwind" fn does(what: Act) {
    unsafe {
        let p = parts();
        let (scene, sss) = (p.scene, &options().ssfx);
        let draw = |step| things::draw(scene, step);
        match what {
            Act::Begin => begin(),
            Act::MenuPicture => act(GameAct::MenuPicture),
            Act::MenuDistort => act(GameAct::MenuDistort),
            Act::LampsStart => xr_rs_frame_lamps_start(),
            Act::ForgetTextures => act(GameAct::ForgetTextures),
            Act::Start => {
                rays::begin();
                pass::stage(pass::FRAME);
            }
            Act::BusScene => pass::stage(pass::SOLID),
            Act::BusMask => draw(Step::Mask),

            Act::SunBegin => maps::begin_sun(),
            Act::Sun => {
                rays::light(true);
                maps::draw_sun();
                rays::after_sun();
            }
            Act::RainBegin => maps::begin_rain(),
            Act::Rain => maps::draw_rain(),
            Act::SmallShadows => pass::small_shadows(),
            Act::Accumulate => {
                rays::light(false);
                *p.phase = PICTURE;
                lights::accumulate();
            }
            Act::LampsKnown => maps::draw_lamps(false),
            Act::LampsAsked => maps::draw_lamps(true),
            Act::FindLamps => maps::find_lamps(),

            Act::Look => {
                maps::camera_view(&(*numbers()).full);
                hom::draw_frame();
                // Nothing yet in the pictures for light in the air
                let lights = &mut (*made()).light_kept;
                (lights.beams, lights.lamp_beams) = (0, 0);
            }
            Act::Find => {
                *p.phase = PICTURE;
                maps::find_picture();
            }
            Act::FromCamera => {
                card().transform(Transform::Project, &(*numbers()).project);
                card().transform(Transform::View, &(*numbers()).view);
            }
            Act::Anisotropy => anisotropy(ps_r__tf_Anisotropic.get() as u32),
            Act::NoAnisotropy => anisotropy(1),

            Act::SkyMoves => {
                act(GameAct::SkyMoves);
                card().start_anew();
                card().transform(Transform::World, &Matrix::IDENTITY);
            }
            Act::Solid => {
                // Both are solid, so it makes no difference which come first.
                let is_beside = recording::level_beside(scene, || things::draw_things(scene, false));
                things::draw_level(scene, false, false);
                if !is_beside {
                    things::draw_things(scene, false);
                }
            }
            Act::IceWater => draw(if sss.ice { Step::Ice } else { Step::Water }),
            Act::Grass => grass::draw(99999.0),
            Act::GrassDone => grass::clear(),
            // And what is far away
            Act::Hud => {
                finds(|| act(GameAct::FindHands));
                draw(Step::Hud);
                draw(Step::Trees);
            }
            // As if they were part of the walls
            Act::Wallmarks => marks::draw(),
            // Kept for the next one
            Act::Emissive => draw(if sss.bloom { Step::GlowKept } else { Step::Glow }),
            Act::EmissiveBloom => draw(Step::Glow),
            Act::Combine => {
                *p.phase = PICTURE;
                pass::combine();
            }

            Act::LevelSecond => {
                *p.phase = PICTURE;
                things::draw_level(scene, true, false);
            }
            Act::ThingsSecond => {
                xr_rs_shown_wait();
                things::draw_things(scene, true);
            }
            Act::Faded => things::draw_fade(scene),
            Act::Sorted => draw(Step::Sorted),
            // On items and beside the camera, so that glass nearer than that covers it
            Act::HudUi => {
                if is(Ask::HandsScreen) {
                    things::draw_screens(true);
                }
                if is(Ask::CameraScreen) {
                    things::draw_screens(false);
                }
            }
            Act::HudSorted => draw(Step::HudSorted),
            Act::Icons => things::draw_icons(),
        }
    }
}
extern "C-unwind" fn timed(_: Part, part: extern "C-unwind" fn(*mut c_void), data: *mut c_void) {
    part(data)
}
unsafe fn host(to: &mut To) -> Host {
    Host { pass: pass::host(to), act: does, run: pass::run, timed }
}

unsafe fn settings() -> Picture {
    let (p, o, n, k) = (parts(), options(), numbers(), kept());
    let sss = &o.ssfx;
    let sun = xr_rs_sun().as_ref();
    let on = |flag: u32| ps_r2_ls_flags.get() & flag != 0;
    let [_, _, shadows_sun, shadows_lamps] = ps_ssfx_sss_quality.get();
    Picture {
        menu: is(Ask::Menu).into(),
        scene: is(Ask::Scene).into(),
        frame: *p.frame,
        forget_textures: {
            // More often when there is little memory left
            const OFTEN: u32 = 60;
            let is_due = (*p.frame).is_multiple_of(OFTEN) && ps_r__tex_evict_enabled.get() != 0;
            if is_due && budget::is_on() && budget::is_in_a_hurry() { OFTEN } else { ps_r__tex_evict_interval.get() as u32 }
        },
        target_size: *p.target_size,
        real_size: *p.real_size,
        sun: (sun.is_some() && on(R2FLAG_SUN) && !o.sunstatic && !is(Ask::NoSun)).into(),
        wet: on(R3FLAG_DYN_WET_SURF).into(),
        second: is(Ask::Second).into(),
        msaa: o.dx10_msaa.into(),
        scope_3d: (scope_3D_fake_enabled.get() != 0).into(),
        wallmarks: marks::game().is_some().into(),
        sss_24: sss.is_24.into(),
        sss_moves: sss.motionvectors.into(),
        sss_ice: sss.ice.into(),
        sss_terrain: sss.terrain.into(),
        sss_bloom: sss.bloom.into(),
        sss_volumetric: (sss.volumetric && o.advancedpp).into(),
        shadows: sss.sss.into(),
        shadows_sun: (shadows_sun > 0.0).into(),
        shadows_lamps: (shadows_lamps > 0.0).into(),
        gloss: lights::gloss(),
        sun_color: sun.map_or(Vec3::ZERO, |sun| sun.color),
        view: &raw const (*n).view,
        camera_to_world: p.camera_to_world,
        project: &raw const (*n).project,
        full: &raw const (*n).full,
        previous: &raw mut (*k).previous,
        current: &raw mut (*k).current,
        previous_to_current: &raw mut (*k).previous_to_current,
    }
}
pub(super) unsafe fn draw() {
    xr_rs_frame_picture(&host(&mut To::default()), &settings(), &mut *KEPT.at());
}
/// Things that are seen through, and what is drawn on them
pub(super) unsafe fn forward() {
    xr_rs_frame_forward(&host(&mut To::default()));
}

// ---- icons of items ----

/// Straight onto the screen
pub(super) unsafe fn icons_now() {
    // What models show on themselves must not wait until something else is set.
    let collects = xr_rs_pictures_collects();
    xr_rs_pictures_end();
    let (r, screen) = (card(), &*card().screen());
    r.orders().clear_depth(screen.base_zb.0, true);
    r.state(State::DepthTest, 0);
    r.target(0, screen.base_rt.0);
    things::draw_icons();
    if collects {
        xr_rs_pictures_begin();
    }
}
unsafe fn wants_icons() -> bool {
    ps_r4_atlas.get() != 0 && !made().is_null()
}
/// All in one picture: None if there is none
unsafe fn icons() -> Option<Icons> {
    let whole = target(Target::Icons)?;
    let (p, n) = (parts(), numbers());
    Some(Icons {
        size: whole.size,
        screen: *p.screen,
        msaa: target(Target::IconsRawMsaa).is_some().into(),
        view: &raw const (*n).view,
        project: &raw mut (*n).project_icons,
        full: &raw mut (*n).full_icons,
    })
}
pub(super) unsafe fn icons_size(size: &mut [u32; 2], resolution: &mut f32) -> bool {
    let Some(icons) = wants_icons().then(|| icons()).flatten() else { return false };
    *size = icons.size;
    *resolution = ps_r4_atlas_resolution.get().clamp(0.1, 1.0);
    true
}
pub(super) unsafe fn icons_begin() -> bool {
    if (*ICONS.at()).active != 0 || !wants_icons() {
        return false;
    }
    let Some(icons) = icons() else { return false };
    xr_rs_frame_icons_begin(&host(&mut To::default()), &icons, &mut *ICONS.at());
    true
}
pub(super) unsafe fn icons_end() {
    if (*ICONS.at()).active == 0 {
        return;
    }
    if let Some(icons) = icons() {
        xr_rs_frame_icons_end(&host(&mut To::default()), &icons, &mut *ICONS.at());
    }
}

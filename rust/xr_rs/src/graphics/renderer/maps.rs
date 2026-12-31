//! What the shadow maps of the sun, the rain and the lamps show, and how it gets there. Where they are and what is drawn when is
//! said by [`frame`](crate::graphics::frame).

use super::grass;
use super::pass::{self, To, SHAFTS_BOTH, SHAFTS_IN_AIR};
use super::{rays, recording, card, finds, lights, made, more_target, numbers, options, parts, things, view, weather, Mine, Weather};
use super::models::SHADOWS;
use crate::frustum::{P_BOTTOM, P_FAR, P_LEFT, P_RIGHT, P_TOP};
use crate::graphics::{hom, sector};
use crate::graphics::backend::Transform;
use crate::graphics::frame::beside::Jobs;
use crate::graphics::frame::lamps::Lamps;
use crate::graphics::frame::rain::{Rain, RainMap};
use crate::graphics::frame::sun::{Sun, SunMap, MAPS};
use crate::graphics::frame::volume::Volume;
use crate::graphics::frame::*;
use crate::graphics::lamp::level::xr_rs_sun;
use crate::graphics::lamp::{Lamp, Thing};
use crate::graphics::passes::canvas::MoreTarget;
use crate::graphics::passes::Pass;
use crate::graphics::scene::draw::{Step, HAS_SEEN_THROUGH, HAS_SOLID};
use crate::graphics::scene::Scene;
use crate::graphics::settings::{flags::*, *};
use crate::math::{Matrix, Vec3};
use core::ffi::c_void;
use core::ptr::null;

/// What other threads do
#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Beside {
    Sun,
    Rain,
    Lamps,
    /// The level in the picture
    Level,
}
static RUNS: Mine<[bool; 4]> = Mine::new([false; 4]);
/// `data` stays until [`wait`].
unsafe fn begin(which: Beside, work: extern "C-unwind" fn(*mut c_void), data: *mut c_void) {
    (*RUNS.at())[which as usize] = true;
    (parts().begin)(which as u32, work, data);
}
/// False if it was not begun
pub(super) unsafe fn wait(which: Beside) -> bool {
    if !core::mem::take(&mut (*RUNS.at())[which as usize]) {
        return false;
    }
    finds(|| (parts().wait)(which as u32));
    true
}
pub(super) unsafe fn wait_for_all() {
    *EARLY.at() = Early { sun_was_beside: false, last_map: None };
    for which in [Beside::Sun, Beside::Rain] {
        wait(which);
    }
    for s in parts().sun {
        Scene::forget_drawn(s);
    }
}
/// The numbers about rooms, if they are wanted, count for all threads.
pub(super) extern "C-unwind" fn may_work_beside() -> u32 {
    (ps_r__portal_traverse_stats.get() == 0).into()
}

/// What rays needed of the sun before it was its turn
struct Early {
    /// The other thread is done with its maps.
    sun_was_beside: bool,
    /// What there is to draw in the last map, if it was found
    last_map: Option<u32>,
}
static EARLY: Mine<Early> = Mine::new(Early { sun_was_beside: false, last_map: None });
const LAST_MAP: List = MAPS as List - 1;
/// All that throws a shadow of the sun around the camera: the things of the last map. After [`begin_sun`], before [`draw_sun`]
pub(super) unsafe fn things_for_rays() -> *mut Scene {
    let was = (*EARLY.at()).sun_was_beside;
    *EARLY.at() = Early { sun_was_beside: wait(Beside::Sun) || was, last_map: None };
    let s = scene(LAST_MAP);
    if (&(*maps()).sun)[LAST_MAP as usize].draw != 0 {
        (*EARLY.at()).last_map = Some(find(LAST_MAP));
    } else {
        // Screen Space Shaders 24 keep the map, so nobody has looked where its things are.
        finds(|| {
            *parts().phase = SHADOWS;
            let (outdoors, at) = (sector::outdoors(), volume(LAST_MAP));
            if let Some(rooms) = sector::game().filter(|_| outdoors != sector::NONE) {
                Scene::look(s, outdoors, hom::game(), rooms, &at.frustum, at.from, &at.xform);
            }
            Scene::find_things(s, core::ptr::null_mut());
        });
    }
    s
}
/// The maps of the sun without shadows, as bits: rays have found them. Grass is not known to rays, so it stays in the first ones.
unsafe fn maps_by_rays() -> u32 {
    if !rays::has_sun() {
        return 0;
    }
    let [with_grass, ..] = ps_ssfx_grass_shadows.get();
    let grass = |i: List| grass_throws_shadows() && (i as f32) < with_grass;
    (0..LAST_MAP).filter(|&i| !grass(i)).fold(1 << LAST_MAP, |all, i| all | 1 << i)
}
/// Such a map has nothing in it but grass.
unsafe fn is_for_grass(list: List) -> bool {
    list < LAST_MAP && rays::has_sun()
}

/// Of the last picture that had some
struct Kept {
    sun: [SunMap; MAPS],
    rain: RainMap,
}
static KEPT: Mine<Option<Box<Kept>>> = Mine::new(None);
unsafe fn maps() -> *mut Kept {
    // SAFETY of the zeroes: they are numbers, and no map was drawn before the first picture.
    &raw mut **(*KEPT.at()).get_or_insert_with(|| Box::new(core::mem::zeroed()))
}

unsafe fn scene(list: List) -> *mut Scene {
    let p = parts();
    if list == RAIN_LIST { p.rain } else { p.sun[list as usize] }
}
unsafe fn volume<'a>(list: List) -> &'a Volume {
    let maps = maps();
    if list == RAIN_LIST { &(*maps).rain.volume } else { &(&(*maps).sun)[list as usize].volume }
}
unsafe fn find_level_beside(list: List) {
    let at = volume(list);
    let rooms = sector::game().map_or(null(), |r| r);
    Scene::find_beside(scene(list), sector::outdoors(), hom::game(), rooms, &at.frustum, at.from, &at.xform);
}

extern "C-unwind" fn begin_beside(which: Maps) {
    extern "C-unwind" fn rain(_: *mut c_void) {
        unsafe { find_level_beside(RAIN_LIST) }
    }
    extern "C-unwind" fn sun(drawer: *mut c_void) {
        unsafe {
            // SAFETY: null, or what it was started with
            let mut drawer = (!drawer.is_null()).then(|| Box::from_raw(drawer.cast::<recording::Sun>()));
            for i in 0..MAPS {
                let map = &(&(*maps()).sun)[i];
                if map.draw != 0 {
                    find_level_beside(i as List);
                    if let Some(drawer) = &mut drawer {
                        drawer.draw(i, scene(i as List), &map.drawn);
                    }
                }
            }
            if let Some(drawer) = drawer {
                drawer.end();
            }
        }
    }
    unsafe {
        match which {
            Maps::Rain => begin(Beside::Rain, rain, core::ptr::null_mut()),
            _ => {
                let wanted = core::array::from_fn(|i| (&(*maps()).sun)[i].draw != 0 && !is_for_grass(i as List));
                let drawer = recording::Sun::begin(wanted).map_or(core::ptr::null_mut(), Box::into_raw);
                begin(Beside::Sun, sun, drawer.cast());
            }
        }
    }
}
extern "C-unwind" fn wait_beside(which: Maps) -> u32 {
    unsafe {
        wait(match which {
            Maps::Sun => {
                let was = core::mem::take(&mut (*EARLY.at()).sun_was_beside);
                return (wait(Beside::Sun) || was).into();
            }
            Maps::Rain => Beside::Rain,
            Maps::Lamps => {
                recording::wait_for_lamps();
                Beside::Lamps
            }
        })
        .into()
    }
}
extern "C-unwind" fn find(list: List) -> u32 {
    unsafe {
        if is_for_grass(list) {
            Scene::take_beside(scene(list));
            return if maps_by_rays() >> list & 1 != 0 { 0 } else { SOLID };
        }
        if list == LAST_MAP {
            if let Some(found) = (*EARLY.at()).last_map.take() {
                *parts().phase = SHADOWS;
                return found;
            }
        }
        finds(|| {
            *parts().phase = SHADOWS;
            let s = scene(list);
            if !Scene::take_beside(s) {
                let (outdoors, at) = (sector::outdoors(), volume(list));
                Scene::clear_level(s);
                if let Some(rooms) = sector::game().filter(|_| outdoors != sector::NONE) {
                    Scene::look(s, outdoors, hom::game(), rooms, &at.frustum, at.from, &at.xform);
                }
                Scene::find_level(s);
            }
            if list != RAIN_LIST {
                Scene::find_things(s, core::ptr::null_mut());
            }
            let has = Scene::has(s);
            let when = |bit, is| if has & bit != 0 { is } else { 0 };
            when(HAS_SOLID, SOLID) | when(HAS_SEEN_THROUGH, SEEN_THROUGH)
        })
    }
}
extern "C-unwind" fn draw(list: List, priority: u32) {
    unsafe {
        if is_for_grass(list) {
            return Scene::forget_drawn(scene(list));
        }
        things::draw_level(scene(list), priority != 0, false);
        things::draw_things(scene(list), priority != 0);
    }
}
extern "C-unwind" fn draw_sorted(list: List) {
    unsafe { things::draw(scene(list), Step::Sorted) }
}
extern "C-unwind" fn draw_grass(fade: f32) {
    unsafe { grass::draw(fade) }
}
extern "C-unwind" fn see_from(view: &Matrix, project: &Matrix) {
    unsafe { view::world_from(view, project) }
}
extern "C-unwind" fn see_from_camera() {
    unsafe { view::world() }
}
extern "C-unwind" fn minmax(part: u32) {
    pass::run([Pass::MinMax, Pass::MinMax1, Pass::MinMax2][part.min(2) as usize]);
}
extern "C-unwind" fn stand(place: &Matrix) {
    unsafe { card().transform(Transform::World, place) }
}
extern "C-unwind" fn begin_lamps(jobs: &Jobs) {
    extern "C-unwind" fn work(jobs: *mut c_void) {
        unsafe { (*jobs.cast::<Jobs>()).work(|_| ()) }
    }
    if unsafe { recording::begin_lamps(jobs) } {
        return;
    }
    unsafe { begin(Beside::Lamps, work, (&raw const *jobs).cast_mut().cast()) }
}
extern "C-unwind" fn shadow_phase() {
    unsafe { *parts().phase = SHADOWS }
}
extern "C-unwind" fn show(thing: Thing, scene: *mut Scene) {
    unsafe { (parts().show)(thing, scene) }
}
extern "C-unwind" fn draw_scene(scene: *mut Scene, priority: u32) {
    unsafe {
        things::draw_level(scene, priority != 0, true); // kept while the lamp does not move
        things::draw_things(scene, priority != 0);
    }
}
extern "C-unwind" fn draw_scene_sorted(scene: *mut Scene) {
    unsafe { things::draw(scene, Step::Sorted) }
}
extern "C-unwind" fn draw_grass_for_lamp(lamp: *const Lamp) {
    unsafe { grass::draw_for(&*lamp) }
}

unsafe fn host(to: &mut To) -> Host {
    Host {
        light: lights::host(to),
        may_work_beside,
        begin_beside,
        wait_beside,
        find,
        draw,
        draw_sorted,
        draw_grass,
        see_from,
        see_from_camera,
        minmax,
        stand,
        begin_lamps,
        shadow_phase,
        show,
        draw_scene,
        draw_scene_sorted,
        draw_grass_for_lamp,
    }
}

fn grass_throws_shadows() -> bool {
    psDeviceFlags2.get() & rsGrassShadow != 0 && grass::is_there()
}
/// `need_to_render_sunshafts`
fn has_shafts(w: &Weather) -> bool {
    options().advancedpp && ps_sunshafts_mode.get() != 0 && f64::from(w.sunshafts) >= 0.0001
}
fn three([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}
/// None without a level
unsafe fn sun<'a>() -> Option<Sun<'a>> {
    let light = &*xr_rs_sun().as_ref()?;
    let (o, n, w) = (options(), numbers(), weather());
    let own = [MoreTarget::SunShadows0, MoreTarget::SunShadows1, MoreTarget::SunShadows2];
    let shafts = has_shafts(&w);
    let pixels = own.map(|map| more_target(map).filter(|_| o.ssfx.is_24).map_or(o.smapsize, |t| t.size[0]));
    let [width, height] = (*card().screen()).size();
    let [grass_maps, grass_part, ..] = ps_ssfx_grass_shadows.get();
    Some(Sun {
        project: &(*n).project,
        camera: (*n).position,
        camera_direction: (*n).direction,
        position: light.position,
        direction: light.direction,
        color: light.color,
        sizes: three(ps_ssfx_shadow_cascades.get()),
        delays: three(ps_ssfx_sun_delay.get()),
        pixels,
        grass: grass_throws_shadows().into(),
        grass_maps,
        grass_distance: dm_fade.get(),
        grass_part,
        shafts: shafts.into(),
        range_near: ps_r2_sun_depth_near_scale.get(),
        range: ps_r2_sun_depth_far_scale.get(),
        moved: ps_r2_sun_tsm_bias.get(),
        far: OLES_SUN_LIMIT_27_01_07.get(),
        minmax: o.uses_min_max(width * height, shafts, pixels).into(),
        depth_test: (ps_r2_ls_flags_ext.get() & R2FLAGEXT_SUN_ZCULLING != 0).into(),
        beams: (o.advancedpp && matches!(ps_sunshafts_mode.get(), SHAFTS_IN_AIR | SHAFTS_BOTH)).into(),
        wind_direction: w.wind_direction,
        wind_speed: w.wind_speed,
        time: *parts().time_step,
        by_rays: maps_by_rays(),
    })
}
unsafe fn rain() -> Rain {
    let (n, w) = (numbers(), weather());
    Rain {
        camera: (*n).position,
        camera_direction: (*n).direction,
        fov: (*n).fov,
        aspect: (*n).aspect,
        near_plane: (*n).near,
        density: w.rain,
        wetness: w.wetness,
        near: ps_r3_dyn_wet_surf_near.get(),
        far: ps_r3_dyn_wet_surf_far.get(),
        pixels: (options().smapsize as i32).min(ps_r3_dyn_wet_surf_sm_res.get()),
    }
}
unsafe fn lamps<'a>() -> Lamps<'a> {
    let (o, n) = (options(), numbers());
    let on = |flag: u32| ps_r2_ls_flags.get() & flag != 0;
    let [grass_maps, _, grass_reach, _] = ps_ssfx_grass_shadows.get();
    Lamps {
        view: &*parts().view,
        camera: (*n).position,
        camera_direction: (*n).direction,
        fov: (*n).fov,
        aspect: (*n).aspect,
        near: (*n).near,
        unasked: [on(R2FLAG_EXP_DONT_TEST_UNSHADOWED), on(R2FLAG_EXP_DONT_TEST_SHADOWED)].map(u32::from),
        quality: ps_r2_ls_squality.get(),
        beams: on(R2FLAG_VOLUMETRIC_LIGHTS).into(),
        beams_seen: (o.advancedpp && on(R2FLAG_VOLUMETRIC_LIGHTS)).into(),
        whole_beams: (ps_pfx_volumetric_mode.get() == 1).into(),
        beams_smaller: o.volsize,
        grass: (grass_throws_shadows() && on(R2FLAG_LIGHTS_DETAILS)).into(),
        grass_maps,
        grass_reach,
        mirrors: on(R2FLAG_GI).into(),
        mirrors_least: ps_r2_GI_clip.get(),
        fog: weather().fog_distance,
        no_shadows: o.noshadows.into(),
    }
}

/// The view of the camera, `ViewBase`
pub(super) unsafe fn camera_view(full: &Matrix) {
    (*parts().view).create_from_matrix(full, P_LEFT | P_RIGHT | P_TOP | P_BOTTOM | P_FAR);
}

/// Before anything of the picture is drawn, while that goes on: what their maps show
pub(super) unsafe fn begin_sun() {
    if let Some(sun) = sun() {
        xr_rs_frame_sun_begin(&host(&mut To::default()), &lights::now(), &mut (*maps()).sun, &sun);
    }
}
pub(super) unsafe fn begin_rain() {
    xr_rs_frame_rain_begin(&host(&mut To::default()), &lights::now(), &mut (*maps()).rain, &rain());
}
/// The maps, and what the sun lights
pub(super) unsafe fn draw_sun() {
    (*parts().lamps).drawn += 1;
    if let Some(sun) = sun() {
        xr_rs_frame_sun(&host(&mut To::default()), &lights::now(), &mut (*made()).light_kept, &mut (*maps()).sun, &sun);
    }
}
pub(super) unsafe fn draw_rain() {
    xr_rs_frame_rain(&host(&mut To::default()), &lights::now(), &mut (*maps()).rain, &rain());
}
pub(super) unsafe fn find_lamps() {
    finds(|| xr_rs_frame_find_lamps(&host(&mut To::default()), &lights::now(), &lamps(), parts().scene));
}
/// `waiting`: those for which the graphics card was asked, not those that are known to be seen
pub(super) unsafe fn draw_lamps(waiting: bool) {
    xr_rs_frame_lamps(&host(&mut To::default()), &lights::now(), &mut (*made()).light_kept, &lamps(), waiting, &mut *parts().lamps);
}

/// What is seen of the level and the things in it
pub(super) unsafe fn find_picture() {
    extern "C-unwind" fn level(scene: *mut c_void) {
        unsafe { Scene::find_level(scene.cast()) }
    }
    finds(|| {
        let (p, n, room) = (parts(), numbers(), sector::of_camera());
        let s = p.scene;
        if let Some(rooms) = sector::game().filter(|_| room != sector::NONE) {
            Scene::look(s, room, hom::game(), rooms, &*p.view, (*n).position, &(*n).full);
        }
        // The level and the things in it go into different lists, and neither looks at those of the other.
        let beside = may_work_beside() != 0;
        if beside {
            begin(Beside::Level, level, s.cast());
        } else {
            Scene::find_level(s);
        }
        Scene::find_things(s, core::ptr::null_mut());
        if beside {
            (*RUNS.at())[Beside::Level as usize] = false;
            (p.wait)(Beside::Level as u32);
        }
    });
}

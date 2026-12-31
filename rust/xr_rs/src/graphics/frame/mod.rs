//! The order in which a picture is made: what comes when (`picture`), the shadow maps of the sun, the rain and the lamps, and what
//! these do with them. Ported from `r4_R_render.cpp`, `R_sun.cpp`, `r4_R_rain.cpp`, `r4_rendertarget_phase_smap_D.cpp`, `_S.cpp`,
//! `lights_render.cpp` and `light_vis.cpp`; of these only the first is still there and does the steps.
//!
//! Which parts of the level and which things a map shows is found by `CDSGraphManager`; C++ asks it, also on another thread.
//! C++'s side is `oracle/common/xr_rs_frame.h` and `xr_rs_picture.h`.

pub(super) mod beside;
pub(super) mod lamps;
pub(super) mod picture;
pub(super) mod rain;
mod shared_map;
pub(super) mod sun;
pub(super) mod volume;

use super::lamp::{Lamp, Thing};
use super::lighting::{Host as LightHost, Kept as LightKept, Now, Painter};
use super::scene::Scene;
use super::passes::canvas::{MoreTarget, Scope, State, Stencil, ALL_COLORS};
use crate::math::Matrix;
use beside::Jobs;
use lamps::Lamps;
pub(super) use lamps::with_shadows;
use rain::{Rain, RainMap};
use sun::{Sun, SunMap};

/// `XrRsFrameHost`: what C++ does.
#[repr(C)]
pub struct Host {
    pub(in crate::graphics) light: LightHost,
    /// Whether another thread may look for what the maps show while this one goes on
    pub(in crate::graphics) may_work_beside: extern "C-unwind" fn() -> u32,
    /// Begins that, for what is in `SunMap::volume` or `RainMap::volume`
    pub(in crate::graphics) begin_beside: extern "C-unwind" fn(Maps),
    /// Waits for it; 0 if it was not begun
    pub(in crate::graphics) wait_beside: extern "C-unwind" fn(Maps) -> u32,
    /// Finds what a map shows, or takes what was found beside: bits of `NEAR_THINGS` and `SEEN_THROUGH`
    pub(in crate::graphics) find: extern "C-unwind" fn(List) -> u32,
    /// The things with that priority: 0 or 1
    pub(in crate::graphics) draw: extern "C-unwind" fn(List, priority: u32),
    /// What must be drawn from back to front
    pub(in crate::graphics) draw_sorted: extern "C-unwind" fn(List),
    /// With `CDetailManager::fade_distance`
    pub(in crate::graphics) draw_grass: extern "C-unwind" fn(fade: f32),
    /// The world as it is put into a map; or as the camera sees it again
    pub(in crate::graphics) see_from: extern "C-unwind" fn(view: &Matrix, project: &Matrix),
    pub(in crate::graphics) see_from_camera: extern "C-unwind" fn(),
    /// The smallest and largest depths of the shared map, for shafts of light
    pub(in crate::graphics) minmax: extern "C-unwind" fn(part: u32),

    // ---- Of lamps
    /// Where the body of a lamp is, for a question to the graphics card
    pub(in crate::graphics) stand: extern "C-unwind" fn(place: &Matrix),
    /// Has another thread do `Jobs::work`, until `wait_beside`
    pub(in crate::graphics) begin_lamps: extern "C-unwind" fn(&Jobs),
    /// What is looked for from now on is for a shadow map.
    pub(in crate::graphics) shadow_phase: extern "C-unwind" fn(),
    /// Has a thing add what it shows
    pub(in crate::graphics) show: extern "C-unwind" fn(Thing, *mut Scene),
    /// The parts of the level, which are kept while the lamp does not move, then the things
    pub(in crate::graphics) draw_scene: extern "C-unwind" fn(*mut Scene, priority: u32),
    pub(in crate::graphics) draw_scene_sorted: extern "C-unwind" fn(*mut Scene),
    pub(in crate::graphics) draw_grass_for_lamp: extern "C-unwind" fn(*const Lamp),
}
const _: () = assert!(size_of::<Host>() == 248 + 17 * 8);

/// Whose maps
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Maps {
    Sun,
    Rain,
    Lamps,
}
/// `CDSGraphManager`s: three for the sun, then the one for the rain
pub(super) type List = u32;
pub(super) const RAIN_LIST: List = 3;
/// Bits of what `find` found
pub(super) const SOLID: u32 = 1;
pub(super) const SEEN_THROUGH: u32 = 2;
/// Not one of the sun's own
const SHARED_MAP: MoreTarget = MoreTarget::LampShadows;

impl Host {
    /// `phase_smap_direct`
    fn begin_map(&self, painter: &Painter, map: MoreTarget, corner: Option<u32>) {
        painter.depth_only(map);
        painter.clear_depth_of(map);
        match corner {
            None => painter.whole_view(),
            Some(pixels) => painter.size(pixels as f32, pixels as f32),
        }
        painter.stencil(Stencil::off());
    }
}

// ---- C interface, declared in oracle/common/xr_rs_frame.h --------------------------------

/// Before anything of the picture is drawn, if the sun shines
#[no_mangle]
pub extern "C-unwind" fn xr_rs_frame_sun_begin(host: &Host, now: &Now, maps: &mut [SunMap; sun::MAPS], sun: &Sun) {
    if (host.may_work_beside)() != 0 {
        sun::place(now, maps, sun);
        (host.begin_beside)(Maps::Sun);
    }
}
/// The maps, and what the sun lights
#[no_mangle]
pub extern "C-unwind" fn xr_rs_frame_sun(host: &Host, now: &Now, kept: &mut LightKept, maps: &mut [SunMap; sun::MAPS], sun: &Sun) {
    if (host.wait_beside)(Maps::Sun) == 0 {
        sun::place(now, maps, sun);
    }
    sun::draw(host, &Painter::new(&host.light, now), kept, maps, sun);
}
/// Before anything of the picture is drawn, if ground may be wet
#[no_mangle]
pub extern "C-unwind" fn xr_rs_frame_rain_begin(host: &Host, now: &Now, map: &mut RainMap, rain: &Rain) {
    if (host.may_work_beside)() != 0 && rain::place(now, map, rain) {
        (host.begin_beside)(Maps::Rain);
    }
}
/// The map, and what is wet
#[no_mangle]
pub extern "C-unwind" fn xr_rs_frame_rain(host: &Host, now: &Now, map: &mut RainMap, rain: &Rain) {
    if (host.wait_beside)(Maps::Rain) != 0 || rain::place(now, map, rain) {
        rain::draw(host, &Painter::new(&host.light, now), map, rain);
    }
}
/// Which lamps the camera may see, and whether they are seen or the graphics card has to be asked
///
/// # Safety
/// The scene is a living one of C++. The thread that draws calls it, for this and the next one.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_frame_find_lamps(host: &Host, now: &Now, set: &Lamps, scene: *mut Scene) {
    lamps::find(host, &Painter::new(&host.light, now), set, scene);
}
/// `CRender::render_lights`. `waiting`: not those that are known to be seen, but those for which the graphics card was asked
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_frame_lamps(host: &Host, now: &Now, kept: &mut LightKept, set: &Lamps, waiting: bool, count: &mut lamps::Counts) {
    lamps::draw(host, &Painter::new(&host.light, now), kept, set, waiting, count);
}
/// Their shadow maps are not there any more.
#[no_mangle]
pub extern "C" fn xr_rs_frame_lamps_start() {
    Lamp::maps_are_empty();
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// What `begin_lamps` runs on another thread
#[cfg(not(windows))]
#[no_mangle]
pub extern "C-unwind" fn xr_rs_frame_lamps_beside(jobs: &Jobs) {
    jobs.work(|_| ());
}

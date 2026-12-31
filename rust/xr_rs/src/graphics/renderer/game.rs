//! What the renderer has from the game and does in it: fills [`Parts`]. Ported from `xr_rs_renderer.cpp`.

use crate::drawn;
use crate::object::Object as Known;
use super::*;
use crate::physics::owned::fog as fog_near;
use crate::engine_core::configs::settings;
use crate::core_math::start::is_given;
use crate::engine_device::data;
use crate::environment::{xr_rs_environment_draw, Environment, Part};
use crate::graphics::game::beside::beside;
use crate::graphics::game::face::{self, form};
use crate::graphics::game::screen::{Foreign, Shared};
use crate::graphics::game::{find_hands, forget_old, give_targets, it, make_levels, marked, scenes};
use crate::graphics::light_track::xr_rs_track_smooth;
use crate::graphics::settings::sil_glow_color;
use crate::interface::main_menu::xr_rs_main_menu_is_seen;
use crate::interface::overlay::{
    xr_rs_overlay_camera_has_screen, xr_rs_overlay_draw_screen_of_camera, xr_rs_overlay_draw_screen_of_hands, xr_rs_overlay_hands_have_screen,
    xr_rs_overlay_is_there,
};
use crate::level_space::xr_rs_level_solid;
use crate::materials;
use crate::shader_bus_ffi::{
    self as bus, xr_rs_sb_allowed, xr_rs_sb_declared, xr_rs_sb_frame, xr_rs_sb_masks_live, xr_rs_sb_particle_lane, xr_rs_sb_read, xr_rs_sb_register,
    xr_rs_sb_set, Texts,
};
use crate::shader_bus_lanes::{Lane, ObjectValues};
use crate::stats::counted;
use crate::workers::Group;
use core::arch::asm;
use core::ptr::null;
use std::sync::OnceLock;

/// Before the renderer starts
pub(in crate::graphics) fn begin() {
    static ALL: OnceLock<Shared<Parts>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let (d, scenes) = (data(), scenes());
        // SAFETY: only addresses
        Shared(unsafe {
            Parts {
                numbers: &raw mut (*d).numbers,
                camera_to_world: face::the().from_view,
                picture_to_world: face::the().from_project,
                frame: &raw const (*d).frame,
                screen: &raw mut (*d).size,
                target_size: &raw const (*d).target,
                real_size: &raw const (*d).real,
                time_step: &raw const (*d).time.delta,
                time: &raw const (*d).time.global,
                phase: &raw mut (*it()).phase,
                lamps: lamps(),
                view: &raw mut (*it()).view,
                scene: scenes.picture,
                sun: scenes.sun,
                rain: scenes.rain,
                icons: scenes.icons,
                weather: tell_weather,
                ask,
                act: do_it,
                focus,
                sky,
                lit,
                tint,
                number_of,
                draw_screen,
                show,
                bodies,
                targets: give_targets,
                level: solid,
                bends,
                passable,
                grass_setting,
                grass_beside: beside,
                measure,
                marks_seen,
                tags,
                mask_wants,
                mask_is,
                begin: start,
                wait,
                scope,
                point_mips: make_levels,
                precache_left: &raw const (*d).hidden_left,
                milliseconds: &raw const (*d).time.delta_ms,
            }
        })
    });
    // SAFETY: it stays.
    unsafe { ffi::xr_rs_renderer_parts(&all.0) }
}

/// How many lamps there are and were drawn, for the page of numbers
pub(in crate::graphics) fn lamps() -> *mut Counts {
    static ALL: Mine<Counts> = // SAFETY: zeros are none.
        Mine::new(unsafe { core::mem::zeroed() });
    ALL.at()
}

// ---- weather ----

fn environment() -> *const Environment {
    // SAFETY: only looked up
    unsafe { face::now() }.map_or(null(), |game| game.weather)
}
unsafe extern "C-unwind" fn tell_weather(to: &mut Weather) {
    *to = Weather { far: -1.0, ..Weather::default() };
    let Some(game) = face::now() else { return };
    let Some(e) = game.weather.as_ref() else { return };
    let Some(look) = e.look() else { return };
    *to = Weather {
        far: look.far_plane,
        rain: look.rain_density,
        wind_place: e.wind_anim().w,
        wind_direction: look.wind_direction,
        wind_speed: look.wind_velocity,
        sunshafts: look.sun_shafts_intensity,
        fog_distance: look.fog_distance,
        weight: e.weight(),
        wetness: *e.wetness(),
        tree_strength: look.tree_amplitude_intensity,
        light_scale: *game.light_scale,
        ambient: look.ambient,
        sky: Vec3::new(look.hemi_color.x, look.hemi_color.y, look.hemi_color.z),
        fog: look.fog_color,
        sun_direction: look.sun_dir,
        sun_color: look.sun_color,
    };
}
unsafe extern "C-unwind" fn focus(to: &mut Vec3) {
    crate::game_around::focus_now(to);
}
unsafe extern "C-unwind" fn sky(to: &mut [*mut Texture; 2]) {
    if let Some(e) = environment().as_ref() {
        *to = e.reflected();
    }
}

// ---- what there is to draw ----

unsafe extern "C-unwind" fn ask(asked: u32) -> u32 {
    let mut is = 0;
    let mut when = |what: Ask, is_so: &dyn Fn() -> bool| {
        if asked & what as u32 != 0 && is_so() {
            is |= what as u32;
        }
    };
    when(Ask::Menu, &|| crate::interface::main_menu::is_magnified());
    when(Ask::Scene, &|| crate::engine_device::has_level() && xr_rs_overlay_is_there() && !xr_rs_main_menu_is_seen());
    when(Ask::Second, &|| face::is_for_scope());
    when(Ask::SecondReady, &|| *face::the().scope_is_ready);
    when(Ask::NoSun, &|| is_given("r4_dev"));
    when(Ask::HandsScreen, &|| xr_rs_overlay_hands_have_screen());
    when(Ask::CameraScreen, &|| xr_rs_overlay_camera_has_screen());
    is
}
unsafe extern "C-unwind" fn do_it(what: Act) {
    static FOREIGN: Mine<Option<Foreign>> = Mine::new(None);
    let draw = |part| xr_rs_environment_draw(environment().cast_mut(), part);
    match what {
        Act::MenuPicture => crate::interface::main_menu::draw_magnified(),
        Act::MenuDistort => crate::interface::main_menu::draw_magnifier(),
        Act::SkyMoves => draw(Part::SkyMoves),
        Act::Sky => draw(Part::SkyAndClouds),
        Act::Last => draw(Part::Last),
        Act::Flares => draw(Part::Flares),
        Act::FindHands => find_hands(),
        Act::HandsScreen => xr_rs_overlay_draw_screen_of_hands(),
        Act::CameraScreen => xr_rs_overlay_draw_screen_of_camera(),
        Act::ForgetTextures => forget_old(),
        Act::ForeignBegin => *FOREIGN.at() = Some(Foreign::begin()),
        Act::ForeignEnd => *FOREIGN.at() = None,
    }
}

// ---- things ----

type Object = *mut c_void;

/// What an object has on this lane, and whether that is its own; or what somebody forces on all
unsafe fn on_lane(lane: *mut Lane, own: *const ObjectValues) -> Option<([f32; 4], bool)> {
    let lane = lane.as_ref()?;
    if lane.bound_forced {
        return Some((lane.bound.map(f32::from_bits), false));
    }
    own.as_ref()?.all().iter().find_map(|value| value.on(lane)).map(|value| (value, true))
}
unsafe fn values_of(thing: Object) -> *const ObjectValues {
    (*form(thing)).bus_values.cast()
}
unsafe extern "C-unwind" fn lit(thing: Object, to: &mut Drawn) {
    let light = face::light(thing);
    let values = values_of(thing);
    *to = Drawn { object: thing, values, light: light.cast_const().cast(), heat: 0.0, transparency: 0.0, glow: [0.0; 4], own_heat: false };
    if light.is_null() {
        return;
    }
    xr_rs_track_smooth(light, thing);
    let looks = drawn::looks(thing);
    let lane = on_lane((*xr_rs_sb_frame(bus::game())).hotness, values);
    (to.heat, to.own_heat) = lane.map_or((looks.x, false), |(value, is_own)| (value[0], is_own));
    to.transparency = looks.y;
    let [r, g, b] = sil_glow_color.get();
    to.glow = [r, g, b, looks.z];
}
unsafe extern "C-unwind" fn tint(thing: Object, to: &mut Vec4) -> bool {
    let value = on_lane((*xr_rs_sb_frame(bus::game())).tint, values_of(thing));
    if let Some(([x, y, z, w], _)) = value {
        *to = Vec4 { x, y, z, w };
    }
    value.is_some()
}
unsafe extern "C-unwind" fn number_of(thing: Object) -> u32 {
    const NONE: u32 = 0xffff;
    match drawn::number(thing) {
        NONE => 0,
        id => id + 1,
    }
}
unsafe extern "C-unwind" fn draw_screen(thing: Object) {
    drawn::show_screens(thing);
}
unsafe extern "C-unwind" fn show(thing: Object, scene: *mut Scene) {
    drawn::show_object(Known::new(thing).expect("an object"), scene);
}
extern "C-unwind" fn bodies(center: &Vec3, size: &Vec3, to: &mut fog::Bodies) {
    // SAFETY: the level is there.
    unsafe { crate::game_object::body::stir_fog(center, size, to) }
}
unsafe extern "C-unwind" fn solid() -> *const LevelModel {
    xr_rs_level_solid()
}

// ---- grass ----

unsafe extern "C-unwind" fn bends(to: &mut MaybeUninit<Bends>) {
    /// `m_blender_mode.w`
    const IS_GRASS: usize = 3;
    let game = face::now().expect("grass bends in a game");
    to.write(Bends {
        is_grass: (&raw mut (**game.scripts).mode).cast::<f32>().add(IS_GRASS),
        wind: (*game.weather).wind_strength(),
    });
}
unsafe extern "C" fn passable(index: u32) -> bool {
    /// `SGameMtl::flPassable`
    const PASSABLE: u32 = 1 << 7;
    materials::at(index as u16).is_some_and(|m| m.numbers().flags & PASSABLE != 0)
}
unsafe extern "C-unwind" fn grass_setting(name: *const c_char) -> f32 {
    crate::configs::xr_rs_config_float(settings(), c"details".as_ptr(), name)
}

// ---- numbers of a frame ----

unsafe extern "C" fn measure(what: Measured, begins: bool) {
    let all = &mut *counted();
    let timer = match what {
        Measured::GrassSeen => &mut all.details_seen,
        Measured::GrassDrawn => &mut all.details_drawn,
        Measured::Marks => &mut all.wallmarks,
    };
    if begins { timer.start() } else { timer.stop() }
}
unsafe extern "C" fn marks_seen(seen: &InView) {
    let all = &mut *counted();
    (all.wallmarks_static, all.wallmarks_dynamic, all.wallmark_triangles) = (seen.level, seen.models, seen.triangles);
}

// ---- the bus of mods ----

unsafe extern "C-unwind" fn tags(to: &mut [u32; 4]) {
    let mut ways = [0; 3];
    let live = xr_rs_sb_masks_live(bus::game(), &mut ways);
    *to = [live, ways[0], ways[1], ways[2]];
}
/// Lanes that the renderer fills: whether there is a mask of the hands, and one of objects
unsafe fn own_lanes() -> [u32; 2] {
    static ALL: OnceLock<[u32; 2]> = OnceLock::new();
    /// `XrRsBusEngine`
    const ENGINE: u32 = 0;
    let lane = |id: &'static CStr, description: &'static CStr| {
        let engine = c"engine".as_ptr();
        // SAFETY: the texts stay.
        unsafe { xr_rs_sb_register(bus::game(), &Texts { id: id.as_ptr(), owner: engine, description: description.as_ptr(), source: engine }, ENGINE) }
    };
    *ALL.get_or_init(|| {
        let hands = lane(c"engine_hud_mask", c"x is 1 while the mask target holds this frame's HUD bits, else 0");
        [hands, lane(c"engine_mask_ids", c"x is 1 while the id target holds this frame's object ids, else 0")]
    })
}
use core::ffi::CStr;

unsafe extern "C-unwind" fn mask_wants(to: &mut Wants) -> bool {
    // `XrRsBusMask`, `XrRsBusMaskMsaa`
    const MASK: u32 = 3;
    const MSAA: u32 = 4;
    // `XrRsBusRead`
    const COVER: u32 = 7;
    const IDS: u32 = 8;
    const PARTICLES: u32 = 16;
    let bus = bus::game();
    if xr_rs_sb_allowed(bus, MASK) == 0 {
        return false;
    }
    let mut bits = [0; 4];
    tags(&mut bits);
    let read = xr_rs_sb_read(bus);
    *to = Wants {
        hands: xr_rs_sb_declared(bus, own_lanes()[0]).into(),
        live: bits[0],
        layer: bits[1],
        hidden: bits[2],
        forward: bits[3],
        ids: (read & IDS != 0).into(),
        particles: (read & PARTICLES != 0).into(),
        cover: read & COVER,
        msaa: (xr_rs_sb_allowed(bus, MSAA) != 0).into(),
    };
    true
}
unsafe extern "C-unwind" fn mask_is(wants: &Wants, hands: bool, ids: bool, particles: bool) {
    let bus = bus::game();
    let tell = |lane, is: bool| {
        xr_rs_sb_set(bus, lane, &[f32::from(u8::from(is)), 0.0, 0.0, 0.0]);
    };
    let [of_hands, of_ids] = own_lanes();
    if wants.hands != 0 {
        tell(of_hands, hands);
    }
    if xr_rs_sb_declared(bus, of_ids) {
        tell(of_ids, ids);
    }
    let of_particles = xr_rs_sb_particle_lane(bus);
    if of_particles != 0 {
        tell(of_particles, particles);
    }
}

// ---- other threads ----

static WORK: [Group; 4] = [const { Group::new() }; 4];

/// How this thread calculates: `MXCSR`
fn mode() -> u32 {
    let mut mode = 0u32;
    // SAFETY: it is only read.
    unsafe { asm!("stmxcsr [{}]", in(reg) &mut mode, options(nostack)) };
    mode
}
/// Whoever does the work rounds as the one who asked for it.
unsafe fn set_mode(mode: u32) {
    asm!("ldmxcsr [{}]", in(reg) &mode, options(nostack));
}
unsafe extern "C-unwind" fn start(which: u32, work: Work, with: *mut c_void) {
    let (asked, with) = (mode(), with as usize);
    WORK[which as usize].start(move || {
        let before = mode();
        // SAFETY: what is worked on stays until somebody has waited for it.
        unsafe { set_mode(asked) };
        work(with as *mut c_void);
        unsafe { set_mode(before) };
    });
}
unsafe extern "C-unwind" fn wait(which: u32) {
    WORK[which as usize].wait();
}
unsafe extern "C-unwind" fn scope(name: Scope, work: Work, with: *mut c_void) {
    marked(name.wide(), name.color(), || work(with));
}
const _: () = assert!(size_of::<Lane>() == 224);

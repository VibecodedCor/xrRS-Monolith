//! What scripts ask the level: its places (`level.vertex_position` and the like), the time, how loud it is, and the weather that is on
//! now (`weather.*`).

use super::bind::offer::{free, offer_in, Answer, New, Nothing, Text};
use super::lua::{lua, State};
use super::weather::{self, Fog, Wishes};
use super::surroundings::say;
use super::world;
use crate::game_logic::date_time::{split_time, DateTime};
use crate::math::scalar::clamp;
use crate::math::{Vec3, Vec4};
use crate::navigation::here;
use crate::navigation::level_graph::LevelGraph;
use crate::alife::game as alife;
use crate::engine_settings::{ps_r2_sun_shafts_min, ps_r2_sun_shafts_value, psVisDistance};
use crate::environment::{self, xr_rs_environment_change_time, Environment};
use crate::sound::engine::game::{VOLUME_OF_EFFECTS, VOLUME_OF_MUSIC};
use crate::the_game::{self, Time};
use crate::thunderbolt::Wanted;
use core::ffi::{c_int, CStr};

/// No place at all
const NOWHERE: u32 = u32::MAX;

/// Asks the graph about a place, if there is one with this number.
unsafe fn at_place<R>(id: u32, ask: impl FnOnce(&LevelGraph) -> R) -> Option<R> {
    on_level(|graph| graph.valid(id).then(|| ask(graph))).flatten()
}

unsafe fn on_level<R>(ask: impl FnOnce(&LevelGraph) -> R) -> Option<R> {
    here::level(|graph, _| ask(graph))
}

/// Numbers of places and of days, as Lua has them
fn whole(number: u32) -> f64 {
    f64::from(number)
}

unsafe fn cover(id: u32, way: Vec3, high: bool) -> f32 {
    at_place(id, |graph| graph.cover_in_direction(way.hp().0, id, high)).unwrap_or(0.0)
}

/// The last place on the way that can be stood on. Who cannot go there at all stays.
unsafe fn end_of_way(id: u32, way: Vec3, distance: f32) -> u32 {
    at_place(id, |graph| end_on(graph, id, way, distance, false)).unwrap_or(NOWHERE)
}

/// `minds_zones`: the border of somebody's zones may be closed to searches now.
pub(super) fn end_on(graph: &LevelGraph, id: u32, way: Vec3, distance: f32, minds_zones: bool) -> u32 {
    let from = graph.position(id);
    let mut last = NOWHERE;
    graph.farthest_in_direction(id, from, world::end_of_way(from, way, distance), minds_zones, &mut |place| last = place);
    if graph.valid(last) {
        last
    } else {
        id
    }
}

/// A table with the numbers of the places around, each of them `true`
struct PlacesAround {
    middle: Vec3,
    radius: f32,
}

impl Answer for PlacesAround {
    unsafe fn give(self, l: *mut State) -> c_int {
        let lua = lua();
        (lua.createtable)(l, 0, 0);
        on_level(|graph| {
            graph.nearby_vertices(self.middle, self.radius, &mut |place| {
                (lua.pushnumber)(l, whole(place));
                (lua.pushboolean)(l, 1);
                (lua.rawset)(l, -3);
            });
        });
        1
    }
}

unsafe fn date() -> DateTime {
    split_time(the_game::time(Time::Game).unwrap_or_else(|| if alife::life().is_null() { 0 } else { alife::time() }))
}

unsafe fn pass_time(days: u32, hours: u32, minutes: u32) {
    let seconds = world::seconds(days, hours, minutes);
    if the_game::pass_time(seconds.wrapping_mul(1000)) {
        xr_rs_environment_change_time(environment::now(), seconds as f32);
    }
}

unsafe fn name<'a>(text: Text) -> &'a [u8] {
    if text.0.is_null() {
        b""
    } else {
        CStr::from_ptr(text.0).to_bytes()
    }
}

/// Tells who writes scripts that a part of the weather has another name.
unsafe fn unknown(function: &str, called: Text, what: &str) {
    let called: &[u8] = if called.0.is_null() { b"(null)" } else { name(called) };
    let parts = [b"~xrGame\\level_script.cpp (", function.as_bytes(), b" [", called, b"] is not a valid ", what.as_bytes()];
    say(&parts);
}

unsafe fn set_number(called: Text, value: f32) {
    let wishes = Wishes { vis_distance: psVisDistance.get(), shafts_min: ps_r2_sun_shafts_min.get(), shafts_value: ps_r2_sun_shafts_value.get() };
    let fog = &mut *(&raw mut Environment::extra().fog_near).cast::<Fog>(); // the far one is behind it
    if !weather::set_number(Environment::look_now(), fog, &wishes, name(called), value) {
        unknown("set_weather_value_numric) |", called, "numric weather parameter to set");
    }
}

unsafe fn set_color(called: Text, color: Vec4) {
    if !weather::set_color(Environment::look_now(), name(called), color) {
        unknown("set_weather_value_vector) |", called, "vector weather parameter to set");
    }
}

unsafe fn boost(called: Text, value: f32) {
    if !weather::set_boost(Environment::boost(), name(called), value) {
        unknown("boost_weather_value)|", called, "weather parameter to boost");
    }
}

/// The sun of some minutes after an hour. Hours go round, so 24 is midnight.
unsafe fn sun_time(hour: i32, minute: i32) {
    let sun = |hour: i32| Environment::suns()[hour.rem_euclid(24) as usize];
    Environment::look_now().sun_dir = world::sun(sun(hour), sun(hour.rem_euclid(24) + 1), minute);
}

/// # Safety
/// The modules `level` and `weather` are registered.
pub(super) unsafe fn offer(l: *mut State) {
    offer_in(
        l,
        c"level",
        &[
            (c"get_time_days", free(|| whole(date().days))),
            (c"get_time_hours", free(|| whole(date().hours))),
            (c"get_time_minutes", free(|| whole(date().minutes))),
            (
                c"change_game_time",
                free(|days: u32, hours: u32, minutes: u32| {
                    pass_time(days, hours, minutes);
                    Nothing
                }),
            ),
            // Only the lowest byte of the number of a neighbour counts.
            (
                c"vertex_link",
                free(|id: u32, side: i32| {
                    let side = u32::from(side as u8);
                    whole(at_place(id, |graph| if side < 4 { graph.vertex(id).link(side) } else { NOWHERE }).unwrap_or(NOWHERE))
                }),
            ),
            (c"high_cover_in_direction", free(|id: u32, way: Vec3| cover(id, way, true))),
            (c"low_cover_in_direction", free(|id: u32, way: Vec3| cover(id, way, false))),
            (c"vertex_in_direction", free(|id: u32, way: Vec3, distance: f32| whole(end_of_way(id, way, distance)))),
            (c"vertex_position", free(|id: u32| New(at_place(id, |graph| graph.position(id)).unwrap_or(Vec3::ZERO)))),
            (c"vertex_id", free(|at: Vec3| whole(on_level(|graph| graph.vertex_id(at)).unwrap_or(NOWHERE)))),
            (c"get_nearby_vertices", free(|middle: Vec3, radius: f32| PlacesAround { middle, radius })),
            (c"rain_factor", free(|| Environment::look_now().rain_density)),
            (c"rain_wetness", free(|| *Environment::wetness_now())),
            (
                c"set_rain_wetness",
                free(|value: f32| {
                    *Environment::wetness_now() = clamp(value, 0.0, 1.0);
                    Nothing
                }),
            ),
            (c"get_snd_volume", free(|| VOLUME_OF_EFFECTS)),
            (
                c"set_snd_volume",
                free(|value: f32| {
                    VOLUME_OF_EFFECTS = clamp(value, 0.0, 1.0);
                    Nothing
                }),
            ),
            (c"get_music_volume", free(|| VOLUME_OF_MUSIC)),
            (
                c"set_music_volume",
                free(|value: f32| {
                    VOLUME_OF_MUSIC = clamp(value, 0.0, 1.0);
                    Nothing
                }),
            ),
        ],
    );
    offer_in(
        l,
        c"weather",
        &[
            (c"get_value_numric", free(|called: Text| weather::number(Environment::look_now(), name(called)))),
            (c"get_value_vector", free(|called: Text| New(weather::color(Environment::look_now(), name(called))))),
            (
                c"set_value_numric",
                free(|called: Text, value: f32| {
                    set_number(called, value);
                    Nothing
                }),
            ),
            (
                c"set_value_vector",
                free(|called: Text, x: f32, y: f32, z: f32, w: f32| {
                    set_color(called, Vec4 { x, y, z, w });
                    Nothing
                }),
            ),
            (
                c"boost_value",
                free(|called: Text, value: f32| {
                    boost(called, value);
                    Nothing
                }),
            ),
            (
                c"boost_reset",
                free(|| {
                    weather::no_boost(Environment::boost());
                    Nothing
                }),
            ),
            (
                c"thunderbolt",
                free(|collection: Text, point: Vec3, height: f32, flash: f32, glow: f32, duration: f32, is_heard: bool| {
                    let wanted = Wanted { point, height, flash, glow, duration, is_heard };
                    unsafe { Environment::wants_bolt(collection.c_str(), &wanted) }
                }),
            ),
            (
                c"sun_time",
                free(|hour: i32, minute: i32| {
                    sun_time(hour, minute);
                    Nothing
                }),
            ),
            (
                c"pause",
                free(|paused: bool| {
                    *Environment::paused() = paused;
                    Nothing
                }),
            ),
            (c"is_paused", free(|| *Environment::paused())),
        ],
    );
}

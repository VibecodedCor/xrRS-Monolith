//! What surrounds the player, as scripts ask for it and change it: the weather and its effects, the sun, the rain, how fast time goes, how
//! hard the game is (module `level`), the textures of the sky (`weather`), and who likes whom (`relation_registry`). The weather is in
//! [`crate::environment`], the clocks in [`crate::the_game`].

use super::bind::offer::{free, offer_in, only_read, overload, Choice, New, Nothing, Pointer, Text};
use super::bind::whole::Whole;
use super::lua::State;
use super::owners::Try;
use super::world;
use crate::math::{Color, Vec3};
use crate::rules::relations::{self as people, By};
use crate::environment::{self, Environment, Mixed as Weather};
use crate::game_settings::g_SingleGameDifficulty;
use crate::graphics::lamp::level::{xr_rs_sun, Sun};
use crate::graphics::renderer::sun_is_seen;
use crate::object::Object;
use crate::{the_game, the_level};
use core::ffi::{c_void, CStr};
use core::ptr::null;
use core::sync::atomic::Ordering::Relaxed;

super::bind::offer::known!(Environment = "CEnvironment@", Weather = "CEnvDescriptor@");

pub(super) const NO_LEVEL: &str = "there is no level now";

/// There is a level.
pub(super) fn level() -> Try<()> {
    if the_level::is_there() { Ok(()) } else { Err(NO_LEVEL) }
}

pub(super) fn say(parts: &[&[u8]]) {
    crate::engine_cpp::say(parts.concat());
}

unsafe fn sun<'a>() -> Option<&'a Sun> {
    xr_rs_sun().as_ref()
}

/// What the engine writes into a place
pub(super) fn told<T>(mut it: T, tell: impl FnOnce(&mut T)) -> T {
    tell(&mut it);
    it
}

/// How much of the sky is seen, and how loud the rain is. None without weather
unsafe fn rain() -> Option<(f32, f32)> {
    let (mut light, mut volume) = (0.0, 0.0);
    environment::xr_rs_environment_rain(environment::now(), &mut light, &mut volume).then_some((light, volume))
}

/// `rain_hemi`: without weather, the light on whom the player looks through
unsafe fn rain_light() -> Try<f32> {
    if let Some((light, _)) = rain() {
        return Ok(light);
    }
    level()?;
    let seen = Object::new(crate::things::xr_rs_players[1].load(Relaxed));
    // `IRender_ObjectSpecific` begins with it.
    let light = seen.and_then(|seen| (*seen.form()).light.cast::<[f32; 6]>().as_ref());
    Ok(light.map_or(0.0, world::light_from_above))
}

unsafe fn is(called: Text, name: &CStr) -> bool {
    !called.0.is_null() && CStr::from_ptr(called.0) == name
}

/// `weather.get_value_string`
unsafe fn part(called: Text) -> Text {
    let has = [c"clouds_texture", c"sky_texture", c"ambient"].into_iter().any(|name| is(called, name));
    Text(if has { environment::xr_rs_environment_text(environment::now(), called.0) } else { c"".as_ptr() })
}

/// `weather.set_value_string`
unsafe fn set_part(called: Text, value: Text) {
    if !environment::xr_rs_environment_set_text(environment::now(), called.0, value.0) {
        let called = if called.0.is_null() { b"(null)" } else { CStr::from_ptr(called.0).to_bytes() };
        say(&[b"~xrGame\\level_script.cpp (set_weather_value_string) | [", called, b"] is not a valid string weather parameter to set"]);
    }
}

// ---- who likes whom ----

unsafe fn community(name: Text) -> i32 {
    people::xr_rs_people_find(By::Community, name.0)
}

unsafe extern "C-unwind" fn belongs_to_the_engine(_: *mut c_void) {}

fn done(_: ()) -> Nothing {
    Nothing
}

/// The classes of the weather
///
/// # Safety
/// Lua is there.
pub(super) unsafe fn offer(l: *mut State) {
    use environment::*;
    Whole::<Weather>::new(c"CEnvDescriptor")
        .destroyed_by(belongs_to_the_engine)
        .fields(vec![
            only_read(c"fog_density", |it: *mut Weather| unsafe { Environment::look_of(it).fog_density }),
            only_read(c"far_plane", |it: *mut Weather| unsafe { Environment::look_of(it).far_plane }),
        ])
        .register(l, None);
    Whole::<Environment>::new(c"CEnvironment")
        .destroyed_by(belongs_to_the_engine)
        .functions(vec![(c"current", vec![overload(|all: *mut Environment| Pointer(unsafe { Environment::mixed(all) }))])])
        .register(l, None);

    offer_in(
        l,
        c"level",
        &[
            (c"get_sun_pos", free(|| New(unsafe { sun() }.map_or(Vec3::ZERO, |sun| sun.position)))),
            (c"get_sun_color", free(|| New(unsafe { sun() }.map_or(Color::new(0.0, 0.0, 0.0, 0.0), Sun::color)))),
            (c"get_sun_intensity", free(|| unsafe { sun() }.map_or(0.0, |sun| (sun.color.x + sun.color.y + sun.color.z) / 3.0))),
            (c"is_sun_visible", free(sun_is_seen)),
            (c"get_weather", free(|| Text(unsafe { xr_rs_environment_weather(now()) }))),
            (
                c"set_weather",
                free(|name: Text, forced: bool| {
                    unsafe { xr_rs_environment_set_weather(now(), name.0, forced) };
                    Nothing
                }),
            ),
            (
                c"set_weather_smooth",
                free(|name: Text| {
                    unsafe {
                        xr_rs_environment_set_weather(now(), name.0, false);
                        xr_rs_environment_select_next(now());
                    }
                    Nothing
                }),
            ),
            (c"set_weather_fx", free(|name: Text| unsafe { xr_rs_environment_start_effect(now(), name.0, null()) })),
            (c"start_weather_fx_from_time", free(|name: Text, time: f32| unsafe { xr_rs_environment_start_effect(now(), name.0, &time) })),
            (c"is_wfx_playing", free(|| unsafe { Environment::effect_left().0 })),
            (c"get_wfx_time", free(|| unsafe { Environment::effect_left().1 })),
            (
                c"stop_weather_fx",
                free(|| {
                    unsafe { xr_rs_environment_stop_effect(now()) };
                    Nothing
                }),
            ),
            (c"get_weather_weight", free(|| unsafe { Environment::extra().weight })),
            (
                c"set_weather_weight",
                free(|weight: f32| {
                    unsafe { xr_rs_environment_set_weight(now(), weight) };
                    Nothing
                }),
            ),
            (c"environment", free(|| Pointer(now()))),
            (
                c"set_time_factor",
                free(|factor: f32| unsafe {
                    level()?;
                    the_game::set_factor(factor);
                    Try::Ok(Nothing)
                }),
            ),
            (c"get_time_factor", free(|| unsafe { level().map(|()| the_game::factor(false)) })),
            (
                c"set_game_difficulty",
                free(|Choice(difficulty): Choice| {
                    level()?;
                    g_SingleGameDifficulty.set(difficulty as u32);
                    crate::game_commands::difficulty_changed();
                    Try::Ok(Nothing)
                }),
            ),
            (c"get_game_difficulty", free(|| f64::from(g_SingleGameDifficulty.get() as i32))),
            (c"rain_hemi", free(|| unsafe { rain_light() })),
            (c"get_rain_volume", free(|| unsafe { rain() }.map_or(0.0, |(_, volume)| volume))),
        ],
    );
    offer_in(
        l,
        c"weather",
        &[
            (c"get_value_string", free(|called: Text| unsafe { part(called) })),
            (
                c"set_value_string",
                free(|called: Text, value: Text| {
                    unsafe { set_part(called, value) };
                    Nothing
                }),
            ),
            (
                c"reload",
                free(|| {
                    unsafe { xr_rs_environment_reload(now()) };
                    Nothing
                }),
            ),
        ],
    );
    // Only the lower half of a number of somebody counts.
    offer_in(
        l,
        c"relation_registry",
        &[
            (
                c"community_goodwill",
                free(|name: Text, who: i32| unsafe { f64::from(people::community_goodwill(community(name), who as u16)) }),
            ),
            (
                c"set_community_goodwill",
                free(|name: Text, who: i32, goodwill: i32| unsafe { done(people::set_community_goodwill(community(name), who as u16, goodwill)) }),
            ),
            (
                c"change_community_goodwill",
                free(|name: Text, who: i32, more: i32| unsafe { done(people::change_community_goodwill(community(name), who as u16, more)) }),
            ),
            (
                c"community_relation",
                free(|from: Text, to: Text| unsafe {
                    f64::from(people::between_communities(community(from), community(to)))
                }),
            ),
            (
                c"set_community_relation",
                free(|from: Text, to: Text, goodwill: i32| unsafe {
                    people::set_between_communities(community(from), community(to), goodwill);
                    Nothing
                }),
            ),
            (c"get_general_goodwill_between", free(|from: u16, to: u16| unsafe { f64::from(people::goodwill_between(from, to)) })),
        ],
    );
}

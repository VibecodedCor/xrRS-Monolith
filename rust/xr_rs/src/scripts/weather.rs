//! The weather that is on now, by the names that scripts use for its parts (`level.get_weather_value_numric` and the like).

use crate::math::scalar::{clamp, deg2rad};
use crate::math::{Vec3, Vec4};
use crate::weather::{Boost, Look};

/// Besides the weather itself, only what the player has set counts.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Wishes {
    /// How far the player wants to see: `psVisDistance`
    pub vis_distance: f32,
    /// The least of the sun shafts, and how strong they are wanted
    pub shafts_min: f32,
    pub shafts_value: f32,
}

/// The fog near and far, which stand next to the [`Look`] of a mixed weather
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub near: f32,
    pub far: f32,
}

fn number_named<'a>(look: &'a mut Look, name: &[u8]) -> Option<&'a mut f32> {
    Some(match name {
        b"sky_rotation" => &mut look.sky_rotation,
        b"far_plane" => &mut look.far_plane,
        b"fog_density" => &mut look.fog_density,
        b"fog_distance" => &mut look.fog_distance,
        b"rain_density" => &mut look.rain_density,
        b"thunderbolt_period" => &mut look.bolt_period,
        b"thunderbolt_duration" => &mut look.bolt_duration,
        b"wind_velocity" => &mut look.wind_velocity,
        b"wind_direction" => &mut look.wind_direction,
        b"sun_shafts_intensity" => &mut look.sun_shafts_intensity,
        b"water_intensity" => &mut look.water_intensity,
        b"tree_amplitude_intensity" => &mut look.tree_amplitude_intensity,
        b"volumetric_intensity_factor" => &mut look.volumetric_intensity_factor,
        b"volumetric_distance_factor" => &mut look.volumetric_distance_factor,
        b"bloom_threshold" => &mut look.bloom_threshold,
        b"bloom_exposure" => &mut look.bloom_exposure,
        b"bloom_sky_intensity" => &mut look.bloom_sky_intensity,
        _ => return None,
    })
}

/// 0 for a name that means nothing
pub fn number(look: &Look, name: &[u8]) -> f32 {
    number_named(&mut { *look }, name).map_or(0.0, |number| *number)
}

/// False if there is no such number.
pub fn set_number(look: &mut Look, fog: &mut Fog, wishes: &Wishes, name: &[u8], value: f32) -> bool {
    let value = match name {
        b"far_plane" => value * wishes.vis_distance,
        b"fog_distance" => clamp(value, 1.0, look.far_plane - 10.0),
        b"wind_direction" => deg2rad(value),
        b"sun_shafts_intensity" => {
            let more_than_least = value * (1.0 - wishes.shafts_min) + wishes.shafts_min;
            clamp(more_than_least * wishes.shafts_value, 0.0, 1.0)
        }
        b"bloom_threshold" => clamp(value, 1.0, 10.0),
        _ => value,
    };
    let Some(number) = number_named(look, name) else { return false };
    *number = value;
    if matches!(name, b"fog_density" | b"fog_distance") {
        fog.near = (1.0 - look.fog_density) * 0.85 * look.fog_distance;
    }
    if name == b"fog_distance" {
        fog.far = 0.99 * look.fog_distance;
    }
    true
}

/// Black for a name that means nothing
pub fn color(look: &Look, name: &[u8]) -> Vec3 {
    let first_three = |v: Vec4| Vec3::new(v.x, v.y, v.z);
    match name {
        b"sky_color" => look.sky_color,
        b"fog_color" => look.fog_color,
        b"rain_color" => look.rain_color,
        b"ambient_color" => look.ambient,
        b"sun_color" => look.sun_color,
        b"sun_dir" => look.sun_dir,
        b"clouds_color" => first_three(look.clouds_color),
        b"hemisphere_color" => first_three(look.hemi_color),
        _ => Vec3::new(0.0, 0.0, 0.0),
    }
}

/// False if there is no such color. The sun's direction can only be read.
pub fn set_color(look: &mut Look, name: &[u8], color: Vec4) -> bool {
    let rgb = Vec3::new(color.x, color.y, color.z);
    match name {
        b"sky_color" => look.sky_color = rgb,
        b"fog_color" => look.fog_color = rgb,
        b"rain_color" => look.rain_color = rgb,
        b"ambient_color" => look.ambient = rgb,
        b"sun_color" => look.sun_color = rgb,
        b"clouds_color" => look.clouds_color = color,
        b"hemisphere_color" => look.hemi_color = color,
        _ => return false,
    }
    true
}

/// What is added to a color from now on. False if there is no such color.
pub fn set_boost(boost: &mut Boost, name: &[u8], value: f32) -> bool {
    *match name {
        b"ambient_color" => &mut boost.ambient,
        b"hemisphere_color" => &mut boost.hemi,
        b"fog_color" => &mut boost.fog_color,
        b"rain_color" => &mut boost.rain_color,
        b"sky_color" => &mut boost.sky_color,
        b"clouds_color" => &mut boost.clouds_color,
        b"sun_color" => &mut boost.sun_color,
        _ => return false,
    } = value;
    true
}

/// `boost_weather_reset`, which has always left the clouds as they are
pub fn no_boost(boost: &mut Boost) {
    *boost = Boost { clouds_color: boost.clouds_color, ..Boost::default() };
}

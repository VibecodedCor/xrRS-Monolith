//! What the weather reads from its config files: the numbers of `CEnvDescriptor::load`, `CEnvAmbient`,
//! `mods_load_ltx`, `load_sun` and of `environment.ltx`. From `src/xrEngine/Environment_misc.cpp` and
//! `Environment.cpp`. Names, textures and sounds are still taken there. Also the kinds of lightning
//! (`thunderbolt.cpp`) and of sun flares (`xr_efflensflare.cpp`).
//!
//! The files themselves are asked through the game (`CInifile`), which stops with its own message if a
//! line is missing that must be there.

use crate::game_sound::{item, item_count};
use crate::materials::is_true;
use crate::math::scalar::{clamp, deg2rad, i_floor, max, min};
use crate::math::{Vec2, Vec3, Vec4, EPS_S};
use crate::num;
use crate::stop::if_thrown;
use crate::weather::{parse_clouds_color, Look, Modifier};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;

/// A config file, as the game has it
#[repr(C)]
pub struct Config {
    ctx: *mut c_void,
    /// The text of a line, null if it is not there. If it is `needed`, the game stops then. 1 as an address:
    /// the game threw.
    line: unsafe extern "C" fn(*mut c_void, section: *const c_char, key: *const c_char, needed: i32) -> *const c_char,
}

/// One section of it
#[derive(Clone, Copy)]
pub struct Section<'a> {
    config: &'a Config,
    name: &'a CStr,
}

impl Config {
    /// For what asks the game for more than one file: a function that the game has given, and what it wants to be told with
    pub(crate) fn new(
        ctx: *mut c_void, line: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, i32) -> *const c_char,
    ) -> Self {
        Self { ctx, line }
    }

    /// A config that Rust has. It stays as long as this is used.
    pub(crate) fn over(config: &crate::configs::Config) -> Self {
        unsafe extern "C" fn line(config: *mut c_void, section: *const c_char, key: *const c_char, needed: i32) -> *const c_char {
            unsafe { crate::configs::xr_rs_config_value(config.cast(), section, key, needed) }
        }
        Self { ctx: core::ptr::from_ref(config).cast_mut().cast(), line }
    }
}

impl<'a> Section<'a> {
    pub(crate) fn new(config: &'a Config, name: &'a CStr) -> Self {
        Self { config, name }
    }

    pub(crate) fn name(&self) -> &'a CStr {
        self.name
    }

    /// Another section of the same file
    pub(crate) fn other(&self, name: &'a CStr) -> Self {
        Self { name, ..*self }
    }

    pub(crate) fn ask_text(&self, key: &CStr, needed: bool) -> Option<&'a CStr> {
        // SAFETY: the C++ gave the function and its context. The texts belong to the file, which outlives the call.
        unsafe {
            let text = (self.config.line)(self.config.ctx, self.name.as_ptr(), key.as_ptr(), needed.into());
            if_thrown(text.addr() == 1);
            (!text.is_null()).then(|| CStr::from_ptr(text))
        }
    }

    /// A name of something. A line without a text is a null `shared_str` for C++, so it names nothing.
    pub(crate) fn ask_name(&self, key: &CStr, needed: bool) -> Option<&'a CStr> {
        self.ask_text(key, needed).filter(|name| !name.is_empty())
    }

    fn ask(&self, key: &CStr, needed: bool) -> Option<&'a [u8]> {
        self.ask_text(key, needed).map(CStr::to_bytes)
    }

    /// For C++, which takes a text from the file itself
    fn address(&self, key: &CStr) -> *const c_char {
        self.ask(key, true).map_or(c"".as_ptr(), |text| text.as_ptr().cast())
    }

    /// `r_bool`
    pub(crate) fn yes(&self, key: &CStr) -> bool {
        is_true(self.text(key))
    }

    pub(crate) fn text(&self, key: &CStr) -> &'a [u8] {
        self.ask(key, true).unwrap_or_default()
    }

    pub(crate) fn float(&self, key: &CStr) -> f32 {
        num::atof(self.text(key)) as f32
    }

    /// None if there is no such line.
    pub(crate) fn float_if(&self, key: &CStr) -> Option<f32> {
        self.ask(key, false).map(|text| num::atof(text) as f32)
    }

    fn floats<const N: usize>(&self, key: &CStr) -> [f32; N] {
        let mut v = [0.0; N];
        num::scan_floats(self.text(key), &mut v);
        v
    }

    pub(crate) fn vec2_if(&self, key: &CStr) -> Option<Vec2> {
        let [x, y] = self.ask(key, false).map(|_| self.floats(key))?;
        Some(Vec2::new(x, y))
    }

    pub(crate) fn vec2(&self, key: &CStr) -> Vec2 {
        let [x, y] = self.floats(key);
        Vec2::new(x, y)
    }

    pub(crate) fn vec3(&self, key: &CStr) -> Vec3 {
        let [x, y, z] = self.floats(key);
        Vec3::new(x, y, z)
    }

    fn vec4(&self, key: &CStr) -> Vec4 {
        let [x, y, z, w] = self.floats(key);
        Vec4::new(x, y, z, w)
    }
}

/// `CEnvDescriptor::load`. `look` has the values of a new descriptor, which stay where the file says nothing.
pub(crate) fn read_look(from: &Section, bolts: bool, look: &mut Look) {
    look.clouds_color = parse_clouds_color(from.text(c"clouds_color"), look.clouds_color);
    look.sky_color = from.vec3(c"sky_color");
    look.sky_rotation = from.float_if(c"sky_rotation").map_or(0.0, deg2rad);
    look.far_plane = from.float(c"far_plane");
    look.fog_color = from.vec3(c"fog_color");
    look.fog_density = from.float(c"fog_density");
    look.fog_distance = from.float(c"fog_distance");
    look.rain_density = clamp(from.float(c"rain_density"), 0.0, 1.0);
    look.rain_color = from.vec3(c"rain_color");
    look.wind_velocity = from.float(c"wind_velocity");
    look.wind_direction = deg2rad(from.float(c"wind_direction"));
    look.ambient = from.vec3(c"ambient_color");
    look.hemi_color = from.vec4(c"hemisphere_color");
    look.sun_color = from.vec3(c"sun_color");
    look.bolt_period = if bolts { from.float(c"thunderbolt_period") } else { 0.0 };
    look.bolt_duration = if bolts { from.float(c"thunderbolt_duration") } else { 0.0 };
    for (key, to) in [
        (c"sun_shafts_intensity", &mut look.sun_shafts_intensity),
        (c"water_intensity", &mut look.water_intensity),
        (c"hemi_vibrance", &mut look.hemi_vibrance),
        (c"hemi_contrast", &mut look.hemi_contrast),
        (c"wet_surface_factor", &mut look.wet_surfaces),
        (c"volumetric_intensity_factor", &mut look.volumetric_intensity_factor),
        (c"volumetric_distance_factor", &mut look.volumetric_distance_factor),
        (c"tree_amplitude_intensity", &mut look.tree_amplitude_intensity),
    ] {
        *to = from.float_if(key).unwrap_or(*to);
    }
    look.bloom_threshold = from.float_if(c"bloom_threshold").unwrap_or(3.5);
    look.bloom_exposure = from.float_if(c"bloom_exposure").unwrap_or(3.0);
    look.bloom_sky_intensity = from.float_if(c"bloom_sky_intensity").unwrap_or(0.6);
}

/// The colours that look like a mistake, as bits: clouds, sky, fog, rain, ambient, hemisphere, sun (`C_CHECK`)
pub(crate) fn odd_colors(look: &Look) -> u32 {
    let clouds = Vec3::new(look.clouds_color.x, look.clouds_color.y, look.clouds_color.z);
    let hemi = Vec3::new(look.hemi_color.x, look.hemi_color.y, look.hemi_color.z);
    let all = [clouds, look.sky_color, look.fog_color, look.rain_color, look.ambient, hemi, look.sun_color];
    let odd = |v: f32| v < 0.0 || v > 5.0;
    all.iter().enumerate().map(|(i, c)| u32::from(odd(c.x) || odd(c.y) || odd(c.z)) << i).sum()
}

/// `strtoul(text, nullptr, 0)` of Microsoft's library, where a long has 32 bits
fn strtoul(text: &[u8]) -> u32 {
    let text = text.trim_ascii_start(); // as isspace, but for \v
    let (minus, text) = match text {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, text),
    };
    let (base, digits) = match text {
        [b'0', b'x' | b'X', rest @ ..] => (16, rest),
        [b'0', rest @ ..] => (8, rest),
        _ => (10, text),
    };
    let mut value = 0u32;
    for digit in digits.iter().map_while(|&c| (c as char).to_digit(base)) {
        match value.checked_mul(base).and_then(|v| v.checked_add(digit)) {
            Some(v) => value = v,
            None => return u32::MAX,
        }
    }
    if minus { value.wrapping_neg() } else { value }
}

/// One entry of `mods_load_ltx`
pub(crate) fn read_modifier(from: &Section) -> Modifier {
    Modifier {
        position: from.vec3(c"position"),
        radius: from.float(c"radius"),
        power: from.float(c"power"),
        far_plane: from.float(c"far_plane"),
        fog_color: from.vec3(c"fog_color"),
        fog_density: from.float(c"fog_density"),
        ambient: from.vec3(c"ambient"),
        sky_color: from.vec3(c"sky_color"),
        hemi_color: from.vec3(c"hemi_color"),
        use_flags: from.ask(c"use_flags", false).map_or(u16::MAX, |text| strtoul(text) as u16),
    }
}

/// `_valid(float)`: neither infinite, nor not a number, nor denormal
fn valid(v: f32) -> bool {
    v == 0.0 || v.is_normal()
}

/// `load_sun`: height and direction of the sun at every hour. False if one is not a usable number.
pub(crate) fn read_sun(config: &Config, to: &mut [Vec2; 24]) -> bool {
    to.iter_mut().enumerate().all(|(hour, at)| {
        let name = [b'0' + hour as u8 / 10, b'0' + hour as u8 % 10, b':', b'0', b'0', b':', b'0', b'0', 0];
        let from = Section { config, name: CStr::from_bytes_until_nul(&name).unwrap_or_default() };
        *at = Vec2 { x: from.float(c"sun_altitude"), y: from.float(c"sun_longitude") };
        valid(at.x) && valid(at.y)
    })
}

/// How lightning comes, from `environment.ltx`: `p_var_alt` to `p_fog_color` of `CEnvironment`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Storm {
    pub altitude: f32,
    pub longitude: f32,
    pub min_dist: f32,
    pub tilt: f32,
    pub second: f32,
    pub sky: f32,
    pub sun: f32,
    pub fog: f32,
}

pub fn read_storm(from: &Section) -> Storm {
    Storm {
        altitude: deg2rad(from.float(c"altitude")),
        longitude: deg2rad(from.float(c"delta_longitude")),
        min_dist: min(0.95, from.float(c"min_dist_factor")),
        tilt: deg2rad(from.float(c"tilt")),
        second: clamp(from.float(c"second_propability"), 0.0, 1.0),
        sky: from.float(c"sky_color"),
        sun: from.float(c"sun_color"),
        fog: from.float(c"fog_color"),
    }
}

/// The numbers of `CEnvAmbient::SEffect`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effect {
    /// In milliseconds
    pub life_time: u32,
    /// Of its particles, from the camera
    pub offset: Vec3,
    pub gust: f32,
    pub blast_in: f32,
    pub blast_out: f32,
    pub blast: f32,
    pub blast_direction: Vec3,
}

fn milliseconds(seconds: f32) -> i32 {
    i_floor(seconds * 1000.0)
}

/// `create_effect`
pub(crate) fn read_effect(from: &Section) -> Effect {
    let mut e = Effect {
        life_time: milliseconds(from.float(c"life_time")) as u32,
        offset: from.vec3(c"offset"),
        gust: from.float(c"wind_gust_factor"),
        blast_direction: Vec3::new(0.0, 0.0, 1.0),
        ..Effect::default()
    };
    if let Some(blast) = from.float_if(c"wind_blast_strength") {
        e.blast = blast;
        e.blast_direction = Vec3::from_hp(deg2rad(from.float(c"wind_blast_longitude")), 0.0);
        e.blast_in = from.float(c"wind_blast_in_time");
        e.blast_out = from.float(c"wind_blast_out_time");
    }
    e
}

/// The numbers of `CEnvAmbient::SSndChannel`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Channel {
    /// Least and most
    pub distance: [f32; 2],
    /// Least and most silence before the first sound, then after one, in milliseconds
    pub period: [i32; 4],
}

/// `SSndChannel::load`
pub(crate) fn read_channel(from: &Section) -> Channel {
    let period = |key| num::atoi(from.text(key));
    Channel {
        distance: [from.float(c"min_distance"), from.float(c"max_distance")],
        period: [period(c"period0"), period(c"period1"), period(c"period2"), period(c"period3")],
    }
}

/// Least and most time between two effects, in milliseconds
pub(crate) fn read_periods(from: &Section) -> [i32; 2] {
    [milliseconds(from.float(c"min_effect_period")), milliseconds(from.float(c"max_effect_period"))]
}

/// A glow of a lightning, at its top or its centre: `SThunderboltDesc::SFlare`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Glow {
    pub shader: *const c_char,
    pub texture: *const c_char,
    pub radius: Vec2,
    pub opacity: f32,
    pub zero: i32,
}

/// `create_top_gradient` and `create_center_gradient`
pub fn read_glow(from: &Section, center: bool) -> Glow {
    let [shader, texture, radius, opacity] = if center {
        [c"gradient_center_shader", c"gradient_center_texture", c"gradient_center_radius", c"gradient_center_opacity"]
    } else {
        [c"gradient_top_shader", c"gradient_top_texture", c"gradient_top_radius", c"gradient_top_opacity"]
    };
    let (shader, texture, [x, y]) = (from.address(shader), from.address(texture), from.floats(radius));
    Glow { shader, texture, radius: Vec2 { x, y }, opacity: from.float(opacity), zero: 0 }
}

/// A kind of sun flares: `CLensFlareDescriptor`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Flare {
    pub sun_shader: *const c_char,
    pub sun_texture: *const c_char,
    pub flare_shader: *const c_char,
    /// Lists with commas
    pub flare_textures: *const c_char,
    pub flare_radius: *const c_char,
    pub flare_opacity: *const c_char,
    pub flare_position: *const c_char,
    pub gradient_shader: *const c_char,
    pub gradient_texture: *const c_char,
    /// Is there one? If not its values are 0.
    pub sun: i32,
    pub flares: i32,
    pub gradient: i32,
    pub sun_radius: f32,
    pub sun_ignore_color: i32,
    pub gradient_radius: f32,
    pub gradient_opacity: f32,
    pub up_speed: f32,
    pub down_speed: f32,
    /// Of `flare_textures`
    pub count: u32,
}

impl Flare {
    /// Entry `number` of its lists: radius, opacity, position, and the name of the texture
    /// # Safety
    /// The file it was read from is still there.
    pub unsafe fn part(&self, number: u32) -> ([f32; 3], &[u8]) {
        let part = |list: *const c_char| item(CStr::from_ptr(list).to_bytes(), number as usize, 256);
        ([self.flare_radius, self.flare_opacity, self.flare_position].map(|list| num::atof(part(list)) as f32), part(self.flare_textures))
    }
}

/// `CLensFlareDescriptor::load`, line after line in its order
pub fn read_flare(from: &Section) -> Flare {
    let none = null();
    let mut f = Flare {
        sun_shader: none,
        sun_texture: none,
        flare_shader: none,
        flare_textures: none,
        flare_radius: none,
        flare_opacity: none,
        flare_position: none,
        gradient_shader: none,
        gradient_texture: none,
        sun: from.yes(c"sun").into(),
        flares: 0,
        gradient: 0,
        sun_radius: 0.0,
        sun_ignore_color: 0,
        gradient_radius: 0.0,
        gradient_opacity: 0.0,
        up_speed: 0.0,
        down_speed: 0.0,
        count: 0,
    };
    if f.sun != 0 {
        f.sun_shader = from.address(c"sun_shader");
        f.sun_texture = from.address(c"sun_texture");
        f.sun_radius = from.float(c"sun_radius");
        f.sun_ignore_color = from.yes(c"sun_ignore_color").into();
    }
    f.flares = from.yes(c"flares").into();
    if f.flares != 0 {
        f.flare_shader = from.address(c"flare_shader");
        f.flare_textures = from.address(c"flare_textures");
        f.flare_radius = from.address(c"flare_radius");
        f.flare_opacity = from.address(c"flare_opacity");
        f.flare_position = from.address(c"flare_position");
        f.count = item_count(from.text(c"flare_textures")) as u32;
    }
    // `IsBOOL` itself, unlike `r_bool`, takes only small letters.
    f.gradient = matches!(from.text(c"gradient"), b"on" | b"yes" | b"true" | b"1").into();
    if f.gradient != 0 {
        f.gradient_shader = from.address(c"gradient_shader");
        f.gradient_texture = from.address(c"gradient_texture");
        f.gradient_radius = from.float(c"gradient_radius");
        f.gradient_opacity = from.float(c"gradient_opacity");
    }
    let speed = |key| 1.0 / (max(from.float(key), 0.0) + EPS_S);
    f.up_speed = speed(c"blend_rise_time");
    f.down_speed = speed(c"blend_down_time");
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stop::until_thrown;

    unsafe extern "C" fn line(ctx: *mut c_void, _: *const c_char, key: *const c_char, needed: i32) -> *const c_char {
        let lines = &*(ctx as *const Vec<(&CStr, &CStr)>);
        let found = lines.iter().find(|(k, _)| *k == CStr::from_ptr(key)).map(|(_, v)| v.as_ptr());
        found.unwrap_or(if needed != 0 { core::ptr::without_provenance(1) } else { core::ptr::null() })
    }

    #[test]
    fn numbers_with_a_base() {
        let numbers = [(&b"63"[..], 63), (b" 0x3F", 63), (b"077 ", 63), (b"-1", u32::MAX), (b"99999999999", u32::MAX), (b"0", 0), (b"x", 0), (b"08", 0)];
        numbers.iter().for_each(|(text, value)| assert_eq!(strtoul(text), *value));
    }

    #[test]
    fn an_effect_and_a_missing_line() {
        let mut lines = vec![(c"life_time", c"1.5"), (c"offset", c"1, 2,3"), (c"wind_gust_factor", c"0.5")];
        let read = |lines: &Vec<(&'static CStr, &'static CStr)>| {
            let config = Config { ctx: lines as *const _ as *mut c_void, line };
            let mut e = Effect { life_time: 7, ..Effect::default() };
            until_thrown(|| e = read_effect(&Section::new(&config, c"effect")));
            e
        };
        let e = read(&lines);
        assert_eq!((e.life_time, e.offset, e.blast_direction), (1500, Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 0.0, 1.0)));
        lines.push((c"wind_blast_strength", c"4")); // and nothing else about it: the game throws
        assert_eq!(read(&lines).life_time, 7);
    }

    #[test]
    fn a_line_without_a_text_names_nothing() {
        let lines = vec![(c"idle_particles", c""), (c"hit_particles", c"a\\b")];
        let config = Config { ctx: &lines as *const _ as *mut c_void, line };
        let from = Section::new(&config, c"zone");
        assert_eq!(from.ask_text(c"idle_particles", false), Some(c""));
        assert_eq!([c"idle_particles", c"hit_particles", c"other"].map(|key| from.ask_name(key, false)), [None, Some(c"a\\b"), None]);
        assert_eq!(from.ask_name(c"idle_particles", true), None);
    }

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Config>(), size_of::<Storm>()], [16, 32]);
        assert_eq!([size_of::<Glow>(), size_of::<Flare>()], [32, 112]);
    }
}

//! Weather and time of day: the arithmetic of `CEnvironment`, `CEnvDescriptorMixer` and
//! `CEnvModifier` (`src/xrEngine/Environment.cpp`, `Environment_misc.cpp`) and the one-dimensional
//! noise the wind is made of (`CPerlinNoise1D` in `perlin.cpp`).
//!
//! A weather is a list of [`Env`], one per time of day. Every frame the engine picks the two around
//! the clock, mixes them by the time between them, adds what the level changes near the camera
//! ([`Modifier`]) and moves the sun and the wind. The weather as a whole is in [`crate::environment`].
//!
//! The order of the float operations is the C++ order. Where C++ reads outside its tables the
//! result here is something harmless instead; each such place says so.

use crate::math::scalar::{clamp, deg2rad, is_zero, lerp, max, trunc};
use crate::math::{crt, Vec2, Vec3, Vec4, EPS, PI_DIV_2};
use crate::num;

/// Seconds in a day.
pub const DAY_LENGTH: f32 = 86400.0;
/// `WFX_TRANS_TIME`: real seconds from the weather to a weather effect and back.
const FX_CHANGE_TIME: f32 = 5.0;
/// `WETNESS_CHANGE_TIME`: seconds to get fully wet or dry.
const WETNESS_CHANGE_TIME: f32 = 166.0;

// ---- Time of day ---------------------------------------------------------------------------

/// `NormalizeTime`: one day is added or taken off, not more.
#[inline]
pub fn normalize_time(tm: f32) -> f32 {
    if tm < 0.0 {
        tm + DAY_LENGTH
    } else if tm > DAY_LENGTH {
        tm - DAY_LENGTH
    } else {
        tm
    }
}

/// `TimeDiff`: from `prev` forward to `cur`, over midnight if need be.
#[inline]
pub fn time_diff(prev: f32, cur: f32) -> f32 {
    if prev > cur {
        (DAY_LENGTH - prev) + cur
    } else {
        cur - prev
    }
}

/// `TimeWeight`: how far `val` is on the way from `min_t` to `max_t`, 0 if it is not between them.
#[inline]
pub fn time_weight(val: f32, min_t: f32, max_t: f32) -> f32 {
    let length = time_diff(min_t, max_t);
    if is_zero(length, EPS) {
        return 0.0;
    }
    let between = if min_t > max_t { val >= min_t || val <= max_t } else { val >= min_t && val <= max_t };
    clamp(if between { time_diff(min_t, val) / length } else { 0.0 }, 0.0, 1.0)
}

/// The start of `CEnvDescriptor`: when it applies, in seconds of the day.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Env {
    pub exec_time: f32,
    /// The time from the config; `exec_time` of a weather effect depends on when it starts.
    pub exec_time_loaded: f32,
}

/// `std::lower_bound` over the times: the first that is not before `gt`. Written out, because the
/// list need not be in order after [`set_weight`], and then the steps decide the result.
fn lower_bound(count: usize, gt: f32, time: impl Fn(usize) -> f32) -> usize {
    let (mut first, mut left) = (0, count);
    while left > 0 {
        let half = left / 2;
        if time(first + half) < gt {
            first += half + 1;
            left -= half + 1;
        } else {
            left = half;
        }
    }
    first
}

/// `SelectEnv`: number of the first entry from `gt` on, or of the first of the next day.
pub fn select_env(count: usize, gt: f32, time: impl Fn(usize) -> f32) -> usize {
    let i = lower_bound(count, gt, time);
    if i == count {
        0
    } else {
        i
    }
}

/// `SelectEnvs`: the entries before and after `gt`. The list must not be empty.
pub fn select_envs(count: usize, gt: f32, time: impl Fn(usize) -> f32) -> (usize, usize) {
    let i = lower_bound(count, gt, time);
    (if i == 0 { count - 1 } else { i - 1 }, if i == count { 0 } else { i })
}

/// Whether the clock has left the span between the two current entries.
pub fn has_passed(t0: f32, t1: f32, gt: f32) -> bool {
    if t0 > t1 {
        gt > t1 && gt < t0
    } else {
        gt > t1
    }
}

/// `set_lerp`: new times for the two current entries, as far apart as before, so that the clock
/// is at `weight` between them. None if they are at the same time.
pub fn set_weight(gt: f32, weight: f32, t0: f32, t1: f32) -> Option<(f32, f32)> {
    let length = time_diff(t0, t1);
    if is_zero(length, EPS) {
        return None;
    }
    let t0 = normalize_time(gt - clamp(weight, 0.0, 1.0) * length);
    Some((t0, normalize_time(t0 + length)))
}

/// Sorts `order` by `key` as `std::sort` does. Microsoft's sorts lists of up to 32 by insertion,
/// which keeps the order of equal ones; so does this, for any length.
pub(crate) fn sort_by_time<T: Copy>(order: &mut [T], key: impl Fn(T) -> f32) {
    for i in 1..order.len() {
        let item = order[i];
        let time = key(item);
        // Compared with the first one before all others: with NaN in the list it matters.
        let mut to = i;
        if time < key(order[0]) {
            to = 0;
        } else {
            while to > 0 && time < key(order[to - 1]) {
                to -= 1;
            }
        }
        order.copy_within(to..i, to + 1);
        order[to] = item;
    }
}

/// What [`start_effect`] needs besides the lists.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct EffectStart {
    pub game_time: f32,
    /// Game seconds per real second.
    pub time_factor: f32,
    /// Times of the two entries that are mixed now.
    pub current: [f32; 2],
}

/// What becomes of the lists when a weather effect starts.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EffectPlan {
    /// The first two and the last entry of the effect. They get the contents of the two current
    /// entries and of `end[0]`.
    pub first: u32,
    pub second: u32,
    pub last: u32,
    /// Numbers in the ordinary weather of the entries to go on with afterwards.
    pub end: [u32; 2],
    /// `wfx_time`: how long the effect lasts.
    pub length: f32,
}

/// The arithmetic of `SetWeatherFX`. `loaded` has the `exec_time_loaded` of the effect's entries.
/// `times` gets their new `exec_time`, `order` the numbers of the entries in their new order.
/// `weather_time` gives the times of the ordinary weather's `weather_count` entries.
///
/// None for an effect of less than three entries or an empty weather, where C++ runs off its list.
pub fn start_effect(
    start: &EffectStart,
    loaded: &[f32],
    weather_count: usize,
    weather_time: impl Fn(usize) -> f32,
    times: &mut [f32],
    order: &mut [u32],
) -> Option<EffectPlan> {
    let n = loaded.len();
    if n < 3 || weather_count == 0 || times.len() != n || order.len() != n {
        return None;
    }
    for (i, o) in order.iter_mut().enumerate() {
        *o = i as u32;
    }
    sort_by_time(order, |i| loaded[i as usize]);
    let (first, second, last) = (order[0], order[1], order[n - 1]);
    let before_last = order[n - 2];

    let gt = start.game_time;
    let [t0, t1] = start.current;
    let rewind = FX_CHANGE_TIME * start.time_factor;
    let start_time = gt + rewind;
    let current_length = time_diff(t0, t1);
    times[first as usize] = normalize_time(gt - ((rewind / (t1 - gt)) * current_length - rewind));
    times[second as usize] = normalize_time(start_time);
    for &i in &order[2..n - 1] {
        times[i as usize] = normalize_time(start_time + loaded[i as usize]);
    }
    let end_time = times[before_last as usize];
    let end0 = select_env(weather_count, end_time, &weather_time);
    let end1 = select_env(weather_count, weather_time(end0) + 0.5, &weather_time);
    let last_time = normalize_time(end_time + rewind);
    times[last as usize] = last_time;

    sort_by_time(order, |i| times[i as usize]);
    let end = [end0 as u32, end1 as u32];
    Some(EffectPlan { first, second, last, end, length: time_diff(gt, last_time) })
}

// ---- What the level changes near the camera --------------------------------------------------

/// `EEnvModUsedParams`
pub mod uses {
    pub const VIEW_DIST: u16 = 1 << 0;
    pub const FOG_COLOR: u16 = 1 << 1;
    pub const FOG_DENSITY: u16 = 1 << 2;
    pub const AMBIENT: u16 = 1 << 3;
    pub const SKY_COLOR: u16 = 1 << 4;
    pub const HEMI_COLOR: u16 = 1 << 5;
}

/// `CEnvModifier`: a ball in the level that changes the weather inside it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modifier {
    pub position: Vec3,
    pub radius: f32,
    pub power: f32,
    pub far_plane: f32,
    pub fog_color: Vec3,
    pub fog_density: f32,
    pub ambient: Vec3,
    pub sky_color: Vec3,
    pub hemi_color: Vec3,
    pub use_flags: u16,
}

impl Modifier {
    /// Changes nothing.
    pub const NONE: Modifier = Modifier {
        position: Vec3::ZERO,
        radius: 0.0,
        power: 0.0,
        far_plane: 0.0,
        fog_color: Vec3::ZERO,
        fog_density: 0.0,
        ambient: Vec3::ZERO,
        sky_color: Vec3::ZERO,
        hemi_color: Vec3::ZERO,
        use_flags: 0,
    };

    /// `load`: one entry of `level.env_mod`. None if the data ends early.
    pub fn load(data: &[u8], version: u32) -> Option<Modifier> {
        let mut at = 0;
        let mut f = || {
            let bytes = data.get(at..at + 4)?;
            at += 4;
            Some(f32::from_le_bytes(bytes.try_into().ok()?))
        };
        let mut m = Modifier { use_flags: u16::MAX, ..Modifier::NONE };
        m.position = Vec3::new(f()?, f()?, f()?);
        m.radius = f()?;
        m.power = f()?;
        m.far_plane = f()?;
        m.fog_color = Vec3::new(f()?, f()?, f()?);
        m.fog_density = f()?;
        m.ambient = Vec3::new(f()?, f()?, f()?);
        m.sky_color = Vec3::new(f()?, f()?, f()?);
        m.hemi_color = Vec3::new(f()?, f()?, f()?);
        if version >= 0x16 {
            m.use_flags = u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?);
        }
        Some(m)
    }

    /// `sum`: adds what `m` does at `view`. Returns how strongly it applies there.
    pub fn sum(&mut self, m: &Modifier, view: Vec3) -> f32 {
        let dist_sq = view.distance_to_sqr(m.position);
        if dist_sq >= m.radius * m.radius {
            return 0.0;
        }
        let power = m.power * (1.0 - dist_sq.sqrt() / m.radius);
        if m.use_flags & uses::VIEW_DIST != 0 {
            self.far_plane += m.far_plane * power;
        }
        if m.use_flags & uses::FOG_COLOR != 0 {
            self.fog_color = self.fog_color.mad(m.fog_color, power);
        }
        if m.use_flags & uses::FOG_DENSITY != 0 {
            self.fog_density += m.fog_density * power;
        }
        if m.use_flags & uses::AMBIENT != 0 {
            self.ambient = self.ambient.mad(m.ambient, power);
        }
        if m.use_flags & uses::SKY_COLOR != 0 {
            self.sky_color = self.sky_color.mad(m.sky_color, power);
        }
        if m.use_flags & uses::HEMI_COLOR != 0 {
            self.hemi_color = self.hemi_color.mad(m.hemi_color, power);
        }
        self.use_flags |= m.use_flags & 0x3f;
        power
    }
}

/// All modifiers together at `view`, and the sum of their strengths.
pub fn sum_modifiers(modifiers: &[Modifier], view: Vec3) -> (Modifier, f32) {
    let mut sum = Modifier::NONE;
    let mut power = 0.0;
    for m in modifiers {
        power += sum.sum(m, view);
    }
    (sum, power)
}

// ---- The mixer ---------------------------------------------------------------------------------

/// The numbers of `CEnvDescriptor`, from `clouds_color` to `bloom_sky_intensity`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub clouds_color: Vec4,
    pub sky_color: Vec3,
    pub sky_rotation: f32,
    pub far_plane: f32,
    pub fog_color: Vec3,
    pub fog_density: f32,
    pub fog_distance: f32,
    pub rain_density: f32,
    pub rain_color: Vec3,
    pub bolt_period: f32,
    pub bolt_duration: f32,
    pub wind_velocity: f32,
    pub wind_direction: f32,
    pub volumetric_intensity_factor: f32,
    pub volumetric_distance_factor: f32,
    pub ambient: Vec3,
    pub hemi_color: Vec4,
    pub sun_color: Vec3,
    pub sun_dir: Vec3,
    pub sun_shafts_intensity: f32,
    pub water_intensity: f32,
    pub hemi_vibrance: f32,
    pub hemi_contrast: f32,
    pub wet_surfaces: f32,
    pub tree_amplitude_intensity: f32,
    pub bloom_threshold: f32,
    pub bloom_exposure: f32,
    pub bloom_sky_intensity: f32,
}

impl Look {
    /// Of a new description
    pub const NEW: Look = Look {
        clouds_color: Vec4 { x: 1.0, y: 1.0, z: 1.0, w: 1.0 },
        sky_color: Vec3 { x: 1.0, y: 1.0, z: 1.0 },
        sky_rotation: 0.0,
        far_plane: 400.0,
        fog_color: Vec3 { x: 1.0, y: 1.0, z: 1.0 },
        fog_density: 0.0,
        fog_distance: 400.0,
        rain_density: 0.0,
        rain_color: Vec3::ZERO,
        bolt_period: 0.0,
        bolt_duration: 0.0,
        wind_velocity: 0.0,
        wind_direction: 0.0,
        volumetric_intensity_factor: 1.0,
        volumetric_distance_factor: 1.0,
        ambient: Vec3::ZERO,
        hemi_color: Vec4 { x: 1.0, y: 1.0, z: 1.0, w: 1.0 },
        sun_color: Vec3 { x: 1.0, y: 1.0, z: 1.0 },
        sun_dir: Vec3 { x: 0.0, y: -1.0, z: 0.0 },
        sun_shafts_intensity: 0.0,
        water_intensity: 1.0,
        hemi_vibrance: 1.0,
        hemi_contrast: 1.0,
        wet_surfaces: 0.0,
        tree_amplitude_intensity: 0.01,
        bloom_threshold: 3.5,
        bloom_exposure: 3.0,
        bloom_sky_intensity: 0.6,
    };
}

/// `CEnvironment::boost_values`: added to the colours, 0 for no change.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Boost {
    pub ambient: f32,
    pub hemi: f32,
    pub clouds_color: f32,
    pub fog_color: f32,
    pub rain_color: f32,
    pub sky_color: f32,
    pub sun_color: f32,
}

/// The console variables and the frame time that [`mix`] reads.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    /// `psVisDistance`
    pub vis_distance: f32,
    /// `ps_r2_sun_shafts_min`, `ps_r2_sun_shafts_value`
    pub sun_shafts_min: f32,
    pub sun_shafts_value: f32,
    /// `ssfx_wetness_multiplier.x` and `.y`
    pub wetting: f32,
    pub drying: f32,
    /// `Device.fTimeDelta`
    pub time_delta: f32,
    pub boost: Boost,
}

/// What the mixer has besides a [`Look`]: the end of `CEnvDescriptorMixer`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MixerExtra {
    pub weight: f32,
    pub fog_near: f32,
    pub fog_far: f32,
}

/// `CEnvDescriptorMixer::lerp` with `boost`, without the textures: `f` of the way from `a` to `b`,
/// changed by the modifiers `m` of total strength `m_power`. `out.sun_dir` is left alone.
#[allow(clippy::too_many_arguments)]
pub fn mix(
    a: &Look,
    b: &Look,
    f: f32,
    m: &Modifier,
    m_power: f32,
    set: &Settings,
    out: &mut Look,
    extra: &mut MixerExtra,
    wetness: &mut f32,
) {
    // The environment itself counts as 1.
    let share = 1.0 / (m_power + 1.0);
    let fi = 1.0 - f;
    let blend = |a: f32, b: f32| fi * a + f * b;
    let used = |flag: u16| m.use_flags & flag != 0;

    extra.weight = f;
    out.clouds_color = a.clouds_color.lerp(b.clouds_color, f);
    out.sky_rotation = blend(a.sky_rotation, b.sky_rotation);

    let far = blend(a.far_plane, b.far_plane);
    out.far_plane = if used(uses::VIEW_DIST) {
        (far + m.far_plane) * set.vis_distance * share
    } else {
        far * set.vis_distance
    };

    let modified = |color: Vec3, flag: u16, by: Vec3| {
        if used(flag) {
            color.add(by).mul(share)
        } else {
            color
        }
    };
    out.fog_color = modified(a.fog_color.lerp(b.fog_color, f), uses::FOG_COLOR, m.fog_color);
    out.fog_density = blend(a.fog_density, b.fog_density);
    if used(uses::FOG_DENSITY) {
        out.fog_density += m.fog_density;
        out.fog_density *= share;
    }
    out.fog_distance = clamp(blend(a.fog_distance, b.fog_distance), 1.0, out.far_plane - 10.0);
    extra.fog_near = (1.0 - out.fog_density) * 0.85 * out.fog_distance;
    extra.fog_far = 0.99 * out.fog_distance;

    out.rain_density = blend(a.rain_density, b.rain_density);
    out.rain_color = a.rain_color.lerp(b.rain_color, f);
    out.bolt_period = blend(a.bolt_period, b.bolt_period);
    out.bolt_duration = blend(a.bolt_duration, b.bolt_duration);
    out.wind_velocity = blend(a.wind_velocity, b.wind_velocity);
    out.wind_direction = blend(a.wind_direction, b.wind_direction);

    let mut shafts = blend(a.sun_shafts_intensity, b.sun_shafts_intensity);
    shafts *= 1.0 - set.sun_shafts_min;
    shafts += set.sun_shafts_min;
    shafts *= set.sun_shafts_value;
    out.sun_shafts_intensity = clamp(shafts, 0.0, 1.0);
    out.water_intensity = blend(a.water_intensity, b.water_intensity);

    out.hemi_vibrance = blend(a.hemi_vibrance, b.hemi_vibrance);
    out.hemi_contrast = blend(a.hemi_contrast, b.hemi_contrast);
    out.wet_surfaces = blend(a.wet_surfaces, b.wet_surfaces);
    out.volumetric_intensity_factor = blend(a.volumetric_intensity_factor, b.volumetric_intensity_factor);
    out.volumetric_distance_factor = blend(a.volumetric_distance_factor, b.volumetric_distance_factor);
    out.tree_amplitude_intensity = blend(a.tree_amplitude_intensity, b.tree_amplitude_intensity);
    out.bloom_threshold = blend(a.bloom_threshold, b.bloom_threshold);
    out.bloom_exposure = blend(a.bloom_exposure, b.bloom_exposure);
    out.bloom_sky_intensity = blend(a.bloom_sky_intensity, b.bloom_sky_intensity);

    out.sky_color = modified(a.sky_color.lerp(b.sky_color, f), uses::SKY_COLOR, m.sky_color);
    out.ambient = modified(a.ambient.lerp(b.ambient, f), uses::AMBIENT, m.ambient);
    let hemi = a.hemi_color.lerp(b.hemi_color, f);
    let c = modified(Vec3::new(hemi.x, hemi.y, hemi.z), uses::HEMI_COLOR, m.hemi_color);
    out.hemi_color = Vec4::new(c.x, c.y, c.z, hemi.w);
    out.sun_color = a.sun_color.lerp(b.sun_color, f);

    if out.rain_density > 0.0 {
        *wetness += out.rain_density * set.wetting * set.time_delta / WETNESS_CHANGE_TIME;
    } else {
        *wetness -= set.drying * set.time_delta / WETNESS_CHANGE_TIME;
    }
    *wetness = clamp(*wetness, 0.0, 1.0);

    apply_boost(out, &set.boost);
}

/// `CEnvDescriptorMixer::boost`
fn apply_boost(look: &mut Look, boost: &Boost) {
    let brighter = |color: &mut Vec3, by: f32| {
        if by != 0.0 {
            *color = color.add_s(by).clamp(Vec3::ZERO, Vec3::splat(1.0));
        }
    };
    brighter(&mut look.sky_color, boost.sky_color);
    brighter(&mut look.ambient, boost.ambient);
    brighter(&mut look.sun_color, boost.sun_color);
    brighter(&mut look.rain_color, boost.rain_color);
    brighter(&mut look.fog_color, boost.fog_color);
    if boost.clouds_color != 0.0 {
        let one = Vec4::new(1.0, 1.0, 1.0, 1.0);
        look.clouds_color =
            look.clouds_color.add_s(boost.clouds_color).clamp(Vec4::new(0.0, 0.0, 0.0, 0.0), one);
    }
    let h = look.hemi_color;
    let mut hemi = Vec3::new(h.x, h.y, h.z);
    brighter(&mut hemi, boost.hemi);
    look.hemi_color = Vec4::new(hemi.x, hemi.y, hemi.z, h.w);
}

// ---- Sun ---------------------------------------------------------------------------------------

/// `calculate_config_sun_dir`: the sun's direction from a table of altitude and longitude in
/// degrees, one entry per hour.
///
/// Midnight can reach this as 86400 instead of 0, because the clock's milliseconds are rounded.
/// C++ then reads the 25th entry of its 24. Here an hour outside the table is the first one.
pub fn config_sun_dir(game_time: f32, table: &[Vec2; 24]) -> Vec3 {
    let current = game_time / (DAY_LENGTH / 24.0);
    let hour = trunc(current.floor());
    let weight = current - hour as f32;
    let (hour, next) = match hour {
        0..=22 => (hour as usize, hour as usize + 1),
        23 => (23, 0),
        _ => (0, 1),
    };
    let (mut alt, mut long) = (table[hour].x, table[hour].y);
    if weight > 0.0 {
        alt = lerp(alt, table[next].x, weight);
        long = lerp(long, table[next].y, weight);
    }
    Vec3::from_hp(deg2rad(alt), deg2rad(long))
}

// ---- Wind --------------------------------------------------------------------------------------

/// Moves `wind_anim`, the offset of the waves in grass and trees, by one frame. `least` is
/// `ps_ssfx_wind_trees.w`.
///
/// The speed is cut to a whole number: `_max(WindVel, 200)` in C++ has a float and an int, and of
/// all the overloads of `_max` the one for ints fits best.
pub fn move_wind(anim: Vec4, velocity: f32, direction: f32, least: f32, dt: f32) -> Vec4 {
    let vel = trunc(max(velocity, least * 1000.0)).max(200) as f32 * 0.001;
    let dir = -direction + PI_DIV_2;
    let (x, y) = (crt::cosf(dir), crt::sinf(dir));
    Vec4::new(
        anim.x + vel * x * dt,
        anim.y + vel * y * dt,
        anim.z + clamp(vel * 1.33, 0.0, 1.0) * dt,
        anim.w + 1.0 * dt,
    )
}

/// `SAMPLE_SIZE`
const NOISE: usize = 256;
/// Length of the noise tables: twice the numbers, and two more.
pub const NOISE_TABLE: usize = NOISE + NOISE + 2;

mod c {
    extern "C" {
        pub fn srand(seed: u32);
        pub fn rand() -> i32;
    }
}

/// `CPerlinNoise1D::init` and the `srand` before it. The numbers come from the C runtime, whose
/// `rand` starts again from `seed` for everyone else on this thread too, as in C++.
pub fn noise_tables(seed: i32, p: &mut [i32; NOISE_TABLE], g: &mut [f32; NOISE_TABLE]) {
    // SAFETY: both only touch the runtime's own state.
    let rand = || unsafe { c::rand() };
    unsafe { c::srand(seed as u32) };
    for i in 0..NOISE {
        p[i] = i as i32;
        g[i] = ((rand() % (NOISE + NOISE) as i32) - NOISE as i32) as f32 / NOISE as f32;
    }
    for i in (1..NOISE).rev() {
        p.swap(i, rand() as usize % NOISE);
    }
    for i in 0..NOISE + 2 {
        p[NOISE + i] = p[i];
        g[NOISE + i] = g[i];
    }
}

/// `CPerlinNoise1D::noise`
fn noise(p: &[i32; NOISE_TABLE], g: &[f32; NOISE_TABLE], arg: f32) -> f32 {
    let t = arg + 4096.0;
    let whole = trunc(t);
    let b0 = whole as usize % NOISE;
    let b1 = (b0 + 1) % NOISE;
    let r0 = t - whole as f32;
    let r1 = r0 - 1.0;
    let s = r0 * r0 * (3.0 - 2.0 * r0);
    let grad = |b: usize| g[p[b] as usize % NOISE_TABLE];
    let (u, v) = (r0 * grad(b0), r1 * grad(b1));
    u + s * (v - u)
}

/// The members of `CPerlinNoise1D` that change from call to call or are set from outside.
pub struct Noise<'a> {
    pub p: &'a [i32; NOISE_TABLE],
    pub g: &'a [f32; NOISE_TABLE],
    pub frequency: f32,
    pub amplitude: f32,
}

impl Noise<'_> {
    /// `Get`
    pub fn get(&self, octaves: usize, mut v: f32) -> f32 {
        let (mut result, mut amp) = (0.0, self.amplitude);
        v *= self.frequency;
        for _ in 0..octaves {
            result += noise(self.p, self.g, v) * amp;
            v *= 2.0;
            amp *= 0.5;
        }
        result
    }

    /// `GetContinious`: `v` is a clock. `times` has a place per octave, moved on by the time since
    /// the last call, so that the frequency can change without a jump.
    pub fn get_continuous(&self, times: &mut [f32], prev: &mut f32, mut v: f32) -> f32 {
        let now = v;
        if *prev != 0.0 {
            v -= *prev;
        }
        *prev = now;
        let (mut result, mut amp) = (0.0, self.amplitude);
        v *= self.frequency;
        for time in times {
            *time += v;
            result += noise(self.p, self.g, *time) * amp;
            v *= 2.0;
            amp *= 0.5;
        }
        result
    }
}

// ---- Numbers from the configs ------------------------------------------------------------------

/// The time of day in the name of a section, such as `[05:30:00]`, in seconds. None if it is not a
/// time. Parts that are missing are 0, as with `sscanf(text, "%d:%d:%d", ...)`.
pub fn parse_time(text: &[u8]) -> Option<f32> {
    // `scan_ints` wants commas. Neither character means anything else to it.
    let swapped: Vec<u8> = text
        .iter()
        .map(|&b| match b {
            b':' => b',',
            b',' => b':',
            b => b,
        })
        .collect();
    let mut t = [0i32; 3];
    num::scan_ints(&swapped, &mut t);
    let [h, m, s] = t;
    ((0..24).contains(&h) && (0..60).contains(&m) && (0..60).contains(&s))
        .then(|| h as f32 * 3600.0 + m as f32 * 60.0 + s as f32)
}

/// `clouds_color`: red, green, blue, alpha, and a factor for the first three. `color` keeps what
/// the text does not have.
pub fn parse_clouds_color(text: &[u8], color: Vec4) -> Vec4 {
    let mut v = [color.x, color.y, color.z, color.w, 0.0];
    num::scan_floats(text, &mut v);
    let c = Vec4::new(v[0], v[1], v[2], v[3]).mul(0.5 * v[4]);
    Vec4::new(c.x, c.y, c.z, v[3])
}

/// A `CPerlinNoise1D`: a curve that wanders. The tables are filled when the curve is first asked for.
pub struct Curve {
    seed: i32,
    tables: Option<([i32; NOISE_TABLE], [f32; NOISE_TABLE])>,
    /// Where each octave is
    times: Vec<f32>,
    /// The clock at the last call
    before: f32,
    pub frequency: f32,
    pub amplitude: f32,
}

impl Curve {
    pub fn new(seed: i32, octaves: usize, amplitude: f32) -> Curve {
        Curve { seed, tables: None, times: vec![0.0; octaves], before: 0.0, frequency: 1.0, amplitude }
    }

    fn noise(&mut self) -> (Noise<'_>, &mut [f32], &mut f32) {
        let seed = self.seed;
        let (p, g) = self.tables.get_or_insert_with(|| {
            let mut tables = ([0; NOISE_TABLE], [0.0; NOISE_TABLE]);
            noise_tables(seed, &mut tables.0, &mut tables.1);
            tables
        });
        let noise = Noise { p, g, frequency: self.frequency, amplitude: self.amplitude };
        (noise, &mut self.times, &mut self.before)
    }

    /// `Get`: the curve at one place
    pub fn at(&mut self, v: f32) -> f32 {
        if self.times.is_empty() {
            return 0.0;
        }
        let (noise, times, _) = self.noise();
        noise.get(times.len(), v)
    }

    /// `GetContinious`: `v` is a clock.
    pub fn go_on(&mut self, v: f32) -> f32 {
        if self.times.is_empty() {
            self.before = v;
            return 0.0;
        }
        let (noise, times, before) = self.noise();
        noise.get_continuous(times, before, v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Env>(), size_of::<Modifier>(), size_of::<Look>()], [8, 80, 184]);
        assert_eq!([size_of::<Settings>(), size_of::<MixerExtra>()], [52, 12]);
        assert_eq!([size_of::<EffectStart>(), size_of::<EffectPlan>()], [16, 24]);
        assert_eq!(core::mem::offset_of!(Look, sun_dir), 136);
    }

    #[test]
    fn times_over_midnight() {
        assert_eq!(time_weight(0.0, 82800.0, 3600.0), 0.5);
        assert_eq!(time_weight(43200.0, 82800.0, 3600.0), 0.0);
        assert_eq!(time_weight(5.0, 5.0, 5.0), 0.0);
        let hours = |i: usize| i as f32 * 3600.0;
        assert_eq!(select_envs(24, 1800.0, hours), (0, 1));
        assert_eq!(select_envs(24, 0.0, hours), (23, 0));
        assert_eq!(select_envs(24, 86000.0, hours), (23, 0));
        assert!(has_passed(82800.0, 0.0, 1.0) && !has_passed(82800.0, 0.0, 86000.0));
        let (t0, t1) = set_weight(1000.0, 0.5, 82800.0, 3600.0).unwrap();
        assert_eq!((t0, t1), (83800.0, 4600.0));
        assert_eq!(time_weight(1000.0, t0, t1), 0.5);
    }

    #[test]
    fn effect_leads_in_and_out() {
        let start = EffectStart { game_time: 5400.0, time_factor: 10.0, current: [3600.0, 7200.0] };
        // As loaded: 00:00:00, two entries of the config, 24:00:00.
        let loaded = [0.0, 100.0, 600.0, DAY_LENGTH];
        let (mut times, mut order) = ([0.0; 4], [0; 4]);
        let hours = |i: usize| i as f32 * 3600.0;
        let plan = start_effect(&start, &loaded, 24, hours, &mut times, &mut order).unwrap();
        assert_eq!(times, [5350.0, 5450.0, 6050.0, 6100.0]);
        assert_eq!(order, [0, 1, 2, 3]);
        assert_eq!(plan, EffectPlan { first: 0, second: 1, last: 3, end: [2, 3], length: 700.0 });
        assert!(start_effect(&start, &loaded[..2], 24, hours, &mut times[..2], &mut order[..2]).is_none());
    }

    #[test]
    fn the_sun_at_24_o_clock_is_the_sun_at_midnight() {
        let mut table = [Vec2::new(0.0, 0.0); 24];
        for (i, v) in table.iter_mut().enumerate() {
            *v = Vec2::new(i as f32 * 15.0 + 10.0, -40.0);
        }
        assert_eq!(config_sun_dir(DAY_LENGTH, &table), config_sun_dir(0.0, &table));
        assert!(config_sun_dir(f32::NAN, &table).is_valid());
    }

    #[test]
    fn numbers_from_text() {
        assert_eq!(parse_time(b"05:30:10"), Some(19810.0));
        assert_eq!(parse_time(b"7"), Some(25200.0));
        assert_eq!(parse_time(b"07,30"), Some(25200.0));
        assert_eq!(parse_time(b"24:00:00"), None);
        assert_eq!(parse_time(b"default"), Some(0.0));
        let one = Vec4::new(1.0, 1.0, 1.0, 1.0);
        assert_eq!(parse_clouds_color(b"0.5, 0.25, 1.0, 0.75, 2.0", one), Vec4::new(0.5, 0.25, 1.0, 0.75));
        assert_eq!(parse_clouds_color(b"0.5, 0.25", one), Vec4::new(0.0, 0.0, 0.0, 1.0));
    }
}

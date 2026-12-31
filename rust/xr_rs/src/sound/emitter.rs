//! One playing sound, ported from `SoundRender_Emitter.cpp`, `_FSM.cpp`, `_StartStop.cpp` and
//! `_streamer.cpp`.
//!
//! The game holds a pointer to it, as `CSound_emitter`. An emitter goes through the states of the C++ ([`state`]): waiting to start, playing on an OpenAL
//! voice (a "target"), or "simulating", which means that time passes but nobody can hear it.
//! [`update`] runs once per frame for every emitter.
//!
//! Whatever reaches beyond the emitter's own numbers (voices, ray casts, the sound's owner in the
//! game) is a [`Step`] that [`super::engine::sounds`] takes for it. A step may change the emitter.
//!
//! Odd behaviour of the C++ that is kept on purpose:
//!
//! * a sound that is waiting to start is only delayed by its distance if it has a position and a
//!   single channel, and `need_preplay` stays set while the listener is close;
//! * `calc_cursor` moves the caller's clock back by whole loops, so the test for the next AI event
//!   at the end of the same update uses the earlier time;
//! * the last part of a looped sound is read from the absolute position, not from the one inside
//!   the current file.

use super::engine::sounds::Owner;
use super::source;
use crate::cdb::{std_max, std_min, Vec3};
use crate::net_packet::i_floor;
use core::mem::offset_of;

const EPS_S: f32 = 0.0000001;
const EPS_L: f32 = 0.001;

/// `SOUND_TYPE_WORLD_AMBIENT`: these sounds are never muffled by walls.
pub const WORLD_AMBIENT: i32 = 0x0800_0080;

/// `CSoundRender_Emitter::State`.
pub mod state {
    pub const STOPPED: u32 = 0;
    pub const STARTING_DELAYED: u32 = 1;
    pub const STARTING_LOOPED_DELAYED: u32 = 2;
    pub const STARTING: u32 = 3;
    pub const STARTING_LOOPED: u32 = 4;
    pub const PLAYING: u32 = 5;
    pub const PLAYING_LOOPED: u32 = 6;
    pub const SIMULATING: u32 = 7;
    pub const SIMULATING_LOOPED: u32 = 8;
}

/// `CSoundRender_Emitter`. The order of the first fields, up to `occluder`, is known to `oracle/sound/engine`.
#[repr(C)]
pub struct Emitter {
    pub state: u32,
    /// Position in the decoded sound in bytes, counted over all files played in a row.
    pub cursor: u32,
    /// Where the current file starts, on the same scale.
    pub file_cursor: u32,
    /// The count of pauses when it was paused, or 0.
    pub paused: i32,
    pub moved: u32,
    pub is_2d: u32,
    pub stopping: u32,
    pub rewind: u32,
    pub need_preplay: u32,

    pub starting_delay: f32,
    pub priority_scale: f32,
    pub smooth_volume: f32,
    pub occluder_volume: f32,
    pub fade_volume: f32,
    pub time_started: f32,
    pub time_to_stop: f32,
    pub time_to_propagate: f32,

    // From here to `pitch_variation` this is `CSound_params`, which the game reads.
    /// Has it been given a position?
    pub placed: u32,
    pub position: Vec3,
    pub velocity: Vec3,
    pub cur_velocity: Vec3,
    pub prev_velocity: Vec3,
    pub acc_velocity: Vec3,
    pub base_volume: f32,
    pub volume: f32,
    pub freq: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub max_ai_distance: f32,
    pub pitch_variation: f32,

    /// The triangle that was in the way last time.
    pub occluder: [Vec3; 3],
    /// Music and films: without the reverb of the place.
    pub intro: bool,
    /// The number of the frame that updated it last.
    pub frame: u32,
    /// The number of its voice.
    pub voice: Option<usize>,
    pub owner: *mut Owner,

    // What `Emitter::look_at_owner` found.
    pub has_owner: bool,
    /// `esound_type`: 0 for effects, anything else is music.
    pub sound_type: i32,
    pub game_type: i32,
    pub length_sec: f32,
    /// Of all files played in a row.
    pub bytes_total: u32,
    /// Of the current file.
    pub file_bytes: u32,
    /// Another file follows the current one.
    pub has_next_file: bool,
    pub sample_rate: u32,
    pub channels: u32,
}

const _: () = assert!(offset_of!(Emitter, pitch_variation) - offset_of!(Emitter, placed) == 88);

impl Emitter {
    /// `CSoundRender_Emitter::CSoundRender_Emitter`: not started yet.
    pub fn new(pitch_variation: f32) -> Emitter {
        Emitter {
            state: state::STOPPED,
            cursor: 0,
            file_cursor: 0,
            paused: 0,
            moved: 1,
            is_2d: 0,
            stopping: 0,
            rewind: 0,
            need_preplay: 1,
            starting_delay: 0.0,
            priority_scale: 1.0,
            smooth_volume: 1.0,
            occluder_volume: 1.0,
            fade_volume: 1.0,
            time_started: 0.0,
            time_to_stop: 0.0,
            time_to_propagate: 0.0,
            placed: 0,
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            cur_velocity: Vec3::ZERO,
            prev_velocity: Vec3::ZERO,
            acc_velocity: Vec3::ZERO,
            base_volume: 0.0,
            volume: 0.0,
            freq: 0.0,
            min_distance: 0.0,
            max_distance: 0.0,
            max_ai_distance: 0.0,
            pitch_variation,
            occluder: [Vec3::ZERO; 3],
            intro: false,
            frame: 0,
            voice: None,
            owner: core::ptr::null_mut(),
            has_owner: false,
            sound_type: 0,
            game_type: 0,
            length_sec: 0.0,
            bytes_total: 0,
            file_bytes: 0,
            has_next_file: false,
            sample_rate: 0,
            channels: 0,
        }
    }
}

/// The settings and clock of the sound manager.
#[derive(Clone, Copy, Debug)]
pub struct World {
    pub time: f32,
    pub time_delta: f32,
    pub listener: Vec3,
    pub speed_of_sound: f32,
    pub volume_effects: f32,
    pub volume_effects_factor: f32,
    pub volume_music: f32,
    pub volume_music_factor: f32,
    pub cull: f32,
    pub rolloff: f32,
    pub delay_power: f32,
    pub delay_min_distance: f32,
    pub velocity_power: f32,
    pub velocity_alpha: f32,
    pub max_distance_multiplier: f32,
    pub max_ai_distance_multiplier: f32,
}

/// What an emitter asks the engine to do. The names are those of the C++.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `SoundRender->i_start(this)`
    StartTarget,
    /// `SoundRender->i_stop(this)`
    StopTarget,
    /// `SoundRender->i_rewind(this)`
    RewindTarget,
    /// `SoundRender->i_allow_play(this)`: 1 if a voice can be had
    AllowPlay,
    /// `SoundRender->get_occlusion` from the emitter: 1 for a free path, less behind walls
    Occlusion,
    /// `set_cursor`, which also moves on to the next file
    SetCursor(u32),
    /// `Event_Propagade`: let the game's AI hear the sound
    Propagate,
    /// `i_stop`
    Stop,
    /// Cut the ties to the sound's owner
    ReleaseOwner,
    /// `fill_data`: decoded sound from `offset` on, `size` bytes, to `at` in the buffer
    Fill { at: u32, offset: u32, size: u32 },
    /// Silence
    Zero { at: u32, size: u32 },
    /// The start time is not a number: the C++ stops the game here
    BadTime,
}

pub trait Host {
    fn step(&mut self, e: &mut Emitter, step: Step) -> f32;
}

fn clamp(v: f32, low: f32, high: f32) -> f32 {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

fn valid(p: Vec3) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    a.distance_to_sqr(b).sqrt()
}

/// Float to `int` as the processor does it: everything out of range becomes `INT_MIN`.
pub(super) fn to_int(v: f32) -> i32 {
    if v >= -2147483648.0 && v < 2147483648.0 {
        v as i32
    } else {
        i32::MIN
    }
}

/// `CalculateSmoothSoundDelay`: sound takes time to arrive, but nearby sounds should not feel
/// late, so the delay fades in over `ramp_range` metres from `ramp_start` on.
fn distance_delay(distance: f32, speed: f32, ramp_start: f32, ramp_range: f32) -> f32 {
    if distance <= ramp_start {
        return 0.0;
    }
    let delay = distance / speed;
    let t = clamp((distance - ramp_start) / ramp_range, 0.0, 1.0);
    let smooth = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    delay * smooth
}

/// `volume_lerp`: moves `c` towards `t`, at most `s * dt`.
fn approach(c: &mut f32, t: f32, s: f32, dt: f32) {
    let diff = t - *c;
    let size = diff.abs();
    if size < EPS_S {
        return;
    }
    let mut step = s * dt;
    if step > size {
        step = size;
    }
    *c += (diff / size) * step;
}

/// `getSmoothedValue`.
fn smoothed(target: f32, current: f32, alpha: f32) -> f32 {
    current + alpha * (target - current)
}

/// Smooths a speed, given the way made since the last frame. The listener does the same.
pub(super) fn smooth_velocity(way: Vec3, old: Vec3, power: f32, alpha: f32, dt: f32) -> Vec3 {
    let p = to_int(power) as f32;
    Vec3::new(
        smoothed(way.x * p / dt, old.x, alpha),
        smoothed(way.y * p / dt, old.y, alpha),
        smoothed(way.z * p / dt, old.z, alpha),
    )
}

impl World {
    /// The player's volume setting for this kind of sound.
    fn volume_setting(&self, e: &Emitter) -> f32 {
        if e.sound_type == 0 {
            self.volume_effects * self.volume_effects_factor
        } else {
            self.volume_music * self.volume_music_factor
        }
    }
}

/// `calc_cursor`: the byte that plays at `time`. Moves `time` back into the first loop.
///
/// A sound without length is always at its start.
fn cursor_at(e: &mut Emitter, time: &mut f32, host: &mut dyn Host) -> u32 {
    if *time < e.time_started {
        *time = e.time_started;
    }
    if !(*time - e.time_started >= 0.0) {
        host.step(e, Step::BadTime);
    }
    if e.length_sec <= 0.0 {
        return 0;
    }
    while *time - e.time_started > e.length_sec {
        *time -= e.length_sec;
    }
    let sample = i_floor((*time - e.time_started) * e.sample_rate as f32) as u32;
    sample.wrapping_mul(2).wrapping_mul(e.channels)
}

fn begin(e: &mut Emitter, w: &World, host: &mut dyn Host, looped: bool) {
    e.time_started = w.time;
    e.time_to_stop = if looped { u32::MAX as f32 } else { w.time + (e.length_sec / w.speed_of_sound) };
    e.time_to_propagate = w.time;
    e.fade_volume = 1.0;
    e.occluder_volume = host.step(e, Step::Occlusion);
    let occluder = if e.is_2d != 0 { 1.0 } else { e.occluder_volume };
    e.smooth_volume = e.base_volume * e.volume * w.volume_setting(e) * occluder;
}

fn shift_times(e: &mut Emitter, delta: f32, looped: bool) {
    e.time_started += delta;
    if !looped {
        e.time_to_stop += delta;
    }
    e.time_to_propagate += delta;
}

/// `CSoundRender_Emitter::update`.
pub fn update(e: &mut Emitter, w: &World, dt: f32, host: &mut dyn Host) {
    let mut time = w.time;

    if e.rewind != 0 {
        if e.voice.is_some() {
            host.step(e, Step::RewindTarget);
        }
        e.rewind = 0;
    }

    if e.state != state::STOPPED && !valid(e.position) {
        if e.voice.is_some() {
            host.step(e, Step::StopTarget);
        }
        e.state = state::STOPPED;
    }

    if e.need_preplay != 0 && e.state < state::PLAYING && e.starting_delay == 0.0 {
        delay_by_distance(e, w);
    } else {
        e.need_preplay = 0;
    }

    match e.state {
        state::STARTING_DELAYED | state::STARTING_LOOPED_DELAYED => {
            if e.paused == 0 {
                e.starting_delay -= dt;
                if e.starting_delay <= 0.0 {
                    let looped = e.state == state::STARTING_LOOPED_DELAYED;
                    e.state = if looped { state::STARTING_LOOPED } else { state::STARTING };
                }
            }
        }
        state::STARTING | state::STARTING_LOOPED => {
            if e.paused == 0 {
                let looped = e.state == state::STARTING_LOOPED;
                begin(e, w, host, looped);
                if update_culling(e, w, dt, host) {
                    e.state = if looped { state::PLAYING_LOOPED } else { state::PLAYING };
                    host.step(e, Step::SetCursor(0));
                    host.step(e, Step::StartTarget);
                } else {
                    e.state = if looped { state::SIMULATING_LOOPED } else { state::SIMULATING };
                }
            }
        }
        state::PLAYING | state::PLAYING_LOOPED => {
            let looped = e.state == state::PLAYING_LOOPED;
            let simulating = if looped { state::SIMULATING_LOOPED } else { state::SIMULATING };
            if e.paused != 0 {
                if e.voice.is_some() {
                    host.step(e, Step::StopTarget);
                    e.state = simulating;
                }
                shift_times(e, w.time_delta, looped);
            } else if !looped && time >= e.time_to_stop {
                e.state = state::STOPPED;
                host.step(e, Step::StopTarget);
            } else if !update_culling(e, w, dt, host) {
                e.state = simulating;
                host.step(e, Step::StopTarget);
            } else if e.moved != 0 {
                e.acc_velocity = smooth_velocity(e.cur_velocity, e.acc_velocity, w.velocity_power, w.velocity_alpha, dt);
                e.velocity = e.acc_velocity;
            }
        }
        state::SIMULATING => {
            if e.paused != 0 {
                shift_times(e, w.time_delta, false);
            } else if time >= e.time_to_stop {
                e.state = state::STOPPED;
            } else {
                let cursor = cursor_at(e, &mut time, host);
                host.step(e, Step::SetCursor(cursor));
                if update_culling(e, w, dt, host) {
                    e.state = state::PLAYING;
                    host.step(e, Step::StartTarget);
                }
            }
        }
        state::SIMULATING_LOOPED => {
            if e.paused != 0 {
                shift_times(e, w.time_delta, true);
            } else if update_culling(e, w, dt, host) {
                e.state = state::PLAYING_LOOPED;
                let cursor = cursor_at(e, &mut time, host);
                host.step(e, Step::SetCursor(cursor));
                host.step(e, Step::StartTarget);
            }
        }
        _ => {}
    }

    // A sound that was told to fade out has done so.
    if e.stopping != 0 && e.fade_volume.abs() < EPS_S {
        host.step(e, Step::Stop);
    }

    e.moved = 0;
    if e.state != state::STOPPED {
        if time >= e.time_to_propagate {
            host.step(e, Step::Propagate);
        }
    } else if e.has_owner {
        host.step(e, Step::ReleaseOwner);
    }
}

/// Lets a sound that is about to start wait for as long as it would take to arrive.
fn delay_by_distance(e: &mut Emitter, w: &World) {
    const SPEED: f32 = 343.0;
    const RAMP: f32 = 60.0;
    if !valid(e.position) || e.position.similar(Vec3::new(0.0, 0.0, 0.0), EPS_L) || !e.has_owner || e.channels != 1 {
        return;
    }
    let mut delay = distance_delay(distance(e.position, w.listener), SPEED, w.delay_min_distance, RAMP);
    delay = clamp(delay, 0.0, 3.5);
    delay *= w.delay_power;
    if delay > 0.0 {
        if e.state == state::STARTING || e.state == state::STARTING_LOOPED {
            e.starting_delay = delay;
            e.state = if e.state == state::STARTING { state::STARTING_DELAYED } else { state::STARTING_LOOPED_DELAYED };
            // Match explicit delays: the AI hears it from now on, not from zero.
            e.time_to_propagate = w.time;
        } else {
            e.starting_delay += delay;
        }
        e.need_preplay = 0;
    }
}

/// `update_culling`: works out the volume. True if the sound can be heard and has a voice or can
/// get one.
pub fn update_culling(e: &mut Emitter, w: &World, dt: f32, host: &mut dyn Host) -> bool {
    let attenuated;
    if e.is_2d != 0 {
        e.occluder_volume = 1.0;
        e.fade_volume += dt * 10.0 * if e.stopping != 0 { -1.0 } else { 1.0 };
        attenuated = e.volume;
    } else {
        let dist = distance(w.listener, e.position);
        if dist > e.max_distance {
            e.smooth_volume = 0.0;
            return false;
        }
        attenuated = distance_volume(e.min_distance, e.max_distance, e.volume, dist);

        let quiet = e.base_volume * e.volume * w.volume_setting(e) < w.cull;
        e.fade_volume += dt * 10.0 * if e.stopping != 0 || quiet { -1.0 } else { 1.0 };

        let occlusion = if e.game_type == WORLD_AMBIENT { 1.0 } else { host.step(e, Step::Occlusion) };
        approach(&mut e.occluder_volume, occlusion, 1.0, dt);
        e.occluder_volume = clamp(e.occluder_volume, 0.0, 1.0);
    }
    e.fade_volume = clamp(e.fade_volume, 0.0, 1.0);

    e.smooth_volume = e.base_volume * attenuated * w.volume_setting(e) * e.occluder_volume * e.fade_volume;
    if e.smooth_volume < w.cull {
        return false;
    }
    e.voice.is_some() || host.step(e, Step::AllowPlay) != 0.0
}

/// Volume falls in a straight line from the minimum to the maximum distance.
fn distance_volume(min_distance: f32, max_distance: f32, volume: f32, dist: f32) -> f32 {
    let span = max_distance - min_distance;
    clamp((max_distance - dist) / span, 0.0, volume)
}

/// `priority`: sounds with a higher one take voices from those with a lower one.
pub fn priority(e: &Emitter, listener: Vec3, rolloff: f32) -> f32 {
    let dist = distance(listener, e.position);
    let attenuated = if e.is_2d != 0 {
        clamp(e.min_distance / (rolloff * dist), 0.0, 1.0)
    } else {
        distance_volume(e.min_distance, e.max_distance, e.volume, dist)
    };
    e.smooth_volume * attenuated * e.priority_scale
}

/// `set_position`: a sound in stereo has none. The speed is that between two positions.
pub fn set_position(e: &mut Emitter, position: Vec3) {
    if e.channels == 1 {
        if e.placed != 0 {
            e.prev_velocity = e.acc_velocity;
            e.cur_velocity = position.sub(e.position);
        } else {
            e.placed = 1;
        }
        e.position = position;
    } else {
        e.position = Vec3::ZERO;
    }
    e.moved = 1;
}

/// `set_frequency`: playback speed. Short sounds get their random variation of pitch here.
pub fn set_frequency(e: &mut Emitter, w: &World, scale: f32) {
    e.freq = scale;
    if e.length_sec < 10.0 {
        e.freq *= 1.0 + e.pitch_variation;
    }
    if e.time_to_stop != 0.0 {
        e.time_to_stop = w.time + ((e.length_sec - (w.time - e.time_started)) / (scale * w.speed_of_sound));
    }
}

/// `CSoundRender_Core::ai_range`: the limits scripts set for a type of sound. A limit of 0 or less
/// is none.
pub fn ai_range(limits: Option<(f32, f32)>, mut distance: f32) -> f32 {
    if let Some((min, max)) = limits {
        if min > 0.0 {
            distance = std_max(distance, min);
        }
        if max > 0.0 {
            distance = std_min(distance, max);
        }
    }
    distance
}

/// `start`, after the emitter got its owner. `now` is the real time, not that of the last update.
pub fn start(e: &mut Emitter, w: &World, src: &source::Params, looped: bool, delay: f32, now: f32, ai: Option<(f32, f32)>) {
    // There is nothing to repeat in a sound without length.
    let looped = looped && !(e.length_sec <= 0.0);
    e.starting_delay = delay;
    e.position = Vec3::new(0.0, 0.0, 0.0);
    e.min_distance = src.min_distance;
    e.max_distance = src.max_distance * w.max_distance_multiplier;
    e.base_volume = src.base_volume;
    e.volume = 1.0;
    set_frequency(e, w, 1.0);
    e.max_ai_distance = ai_range(ai, src.max_ai_distance * w.max_ai_distance_multiplier);
    if delay.abs() < EPS_L {
        e.state = if looped { state::STARTING_LOOPED } else { state::STARTING };
    } else {
        e.state = if looped { state::STARTING_LOOPED_DELAYED } else { state::STARTING_DELAYED };
        e.time_to_propagate = now;
    }
    e.stopping = 0;
    e.rewind = 0;
}

/// `rewind`: play from the beginning again. The voice follows at the next update.
pub fn rewind(e: &mut Emitter, now: f32, host: &mut dyn Host) {
    e.stopping = 0;
    let passed = now - e.time_started;
    e.time_started += passed;
    e.time_to_stop += passed;
    e.time_to_propagate = now;
    host.step(e, Step::SetCursor(0));
    e.rewind = 1;
}

/// `play_time` in milliseconds.
pub fn play_time(e: &Emitter, time: f32) -> u32 {
    if (state::PLAYING..=state::SIMULATING_LOOPED).contains(&e.state) {
        i_floor((time - e.time_started) * 1000.0) as u32
    } else {
        0
    }
}

/// How far the game's AI hears the sound (`Event_Propagade`), or `None` if not at all.
pub fn event_range(e: &Emitter) -> Option<f32> {
    let range = std_min(e.max_ai_distance, e.max_ai_distance * e.volume);
    // Written this way round for NaN, which counts as a range.
    if range < 0.1 {
        None
    } else {
        Some(range)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillError {
    /// "SOUND: Invalid emitter state"
    State,
    /// The current file ends, but the sound does not, and there is no next file.
    NoNextFile,
}

/// `fill_block`: the next `size` bytes of sound for OpenAL, over the end of a file or a loop.
pub fn fill_block(e: &mut Emitter, size: u32, host: &mut dyn Host) -> Result<(), FillError> {
    let (mut at, mut size) = (0u32, size);
    loop {
        let total = e.bytes_total;
        if e.cursor.wrapping_add(size) > total {
            return fill_end(e, at, size, total, host);
        }
        let file_end = e.file_cursor.wrapping_add(e.file_bytes);
        if e.cursor.wrapping_add(size) <= file_end {
            fill(e, at, e.cursor.wrapping_sub(e.file_cursor), size, host);
            advance(e, size, host);
            return Ok(());
        }
        // The rest of this file, then on with the next one.
        if !e.has_next_file {
            return Err(FillError::NoNextFile);
        }
        if file_end > e.cursor {
            let rest = file_end - e.cursor;
            fill(e, at, e.cursor.wrapping_sub(e.file_cursor), rest, host);
            advance(e, rest, host);
            at += rest;
            size -= rest;
        } else {
            // The current file has no sound left, or never had any.
            advance(e, 0, host);
        }
    }
}

/// The part of [`fill_block`] that reaches the end of the sound.
fn fill_end(e: &mut Emitter, at: u32, size: u32, total: u32, host: &mut dyn Host) -> Result<(), FillError> {
    match e.state {
        state::PLAYING => {
            if e.cursor >= total {
                host.step(e, Step::Zero { at, size });
            } else {
                let data = total - e.cursor;
                let silence = e.cursor.wrapping_add(size).wrapping_sub(total);
                fill(e, at, e.cursor.wrapping_sub(e.file_cursor), data, host);
                host.step(e, Step::Zero { at: at + data, size: silence });
            }
            advance(e, size, host);
        }
        state::PLAYING_LOOPED => {
            let mut done = 0;
            loop {
                let part = (size - done).min(total.wrapping_sub(e.cursor));
                fill(e, at + done, e.cursor, part, host);
                done += part;
                advance(e, part, host);
                host.step(e, Step::SetCursor(e.cursor % total));
                if done == size {
                    break;
                }
            }
        }
        _ => return Err(FillError::State),
    }
    Ok(())
}

fn fill(e: &mut Emitter, at: u32, offset: u32, size: u32, host: &mut dyn Host) {
    host.step(e, Step::Fill { at, offset, size });
}

/// `move_cursor`.
fn advance(e: &mut Emitter, bytes: u32, host: &mut dyn Host) {
    host.step(e, Step::SetCursor(e.cursor.wrapping_add(bytes)));
}

/// `fill_data`: splits a stretch of sound into cache lines. `copy` gets the line, the first byte
/// in it, how many bytes, and where they go.
pub fn split_lines(offset: u32, mut size: u32, line_bytes: u32, mut copy: impl FnMut(u32, u32, u32, u32)) {
    let mut line = offset / line_bytes;
    let mut from = offset - line * line_bytes;
    let mut to = 0;
    while size != 0 {
        let part = size.min(line_bytes - from);
        copy(line, from, part, to);
        line = line.wrapping_add(1);
        size -= part;
        to += part;
        from = 0;
    }
}

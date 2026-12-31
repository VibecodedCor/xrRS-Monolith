//! The game for one player, as its server and as its level know it: its time and how fast that goes. Takes the place of `game_GameState`,
//! `game_cl_GameState`, `game_cl_Single` and of these parts of `game_sv_GameState` and `game_sv_Single` in `src/xrGame`.
//!
//! While there is A-Life, its clock is the game's. Without it both sides have clocks of their own, and the level has another one for the
//! weather.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::alife::game::clock as life;
use crate::engine_cpp::{time as real_time, Which};
use crate::engine_device::data;
use crate::net_packet::{NetPacket, Result};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What a new clock shows
const NOON: u64 = 12 * 60 * 60 * 1000;

/// How much faster than ours the time of a new game goes, as bits
static FIRST_FACTOR: AtomicU32 = AtomicU32::new(10.0f32.to_bits());

/// The settings say it when the program begins.
pub(crate) fn new_games_go_at(factor: f32) {
    FIRST_FACTOR.store(factor.to_bits(), Relaxed);
}

/// A float as `u64`, as x64 code does it: one below zero wraps around
fn to_u64(v: f32) -> u64 {
    const HALF: f32 = 9_223_372_036_854_775_808.0;
    if v >= HALF {
        (v - HALF) as i64 as u64 ^ 1 << 63
    } else {
        v as i64 as u64
    }
}

/// Times are in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Clock {
    /// When it was set
    set_at: u64,
    /// The time of the game then
    time: u64,
    factor: f32,
}

impl Clock {
    fn new() -> Clock {
        Clock { set_at: now().into(), time: NOON, factor: f32::from_bits(FIRST_FACTOR.load(Relaxed)) }
    }

    fn at(&self, now: u32) -> u64 {
        self.time.wrapping_add(to_u64(self.factor * u64::from(now).wrapping_sub(self.set_at) as f32))
    }
}

/// `XrRsGameTime`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Time {
    /// When the game began
    Start,
    Game,
    Weather,
}

/// `game_cl_Single`: the game as the level knows it
#[derive(Clone, Copy)]
struct Heard {
    /// The server has told of it.
    runs: bool,
    clock: Clock,
    weather: Clock,
}

static ON_SERVER: Mutex<Option<Clock>> = Mutex::new(None);
static ON_LEVEL: Mutex<Option<Heard>> = Mutex::new(None);

fn locked<T>(which: &'static Mutex<T>) -> MutexGuard<'static, T> {
    which.lock().unwrap_or_else(PoisonError::into_inner)
}

/// It goes on during a frame.
fn now() -> u32 {
    real_time(Which::Game)
}

fn frame_time() -> u32 {
    // SAFETY: a number that changes between frames
    unsafe { (*data()).time.global_ms }
}

// ---- on the server ----

pub(crate) fn begin_on_server() {
    *locked(&ON_SERVER) = Some(Clock::new());
}
pub(crate) fn end_on_server() {
    *locked(&ON_SERVER) = None;
}

/// The time of the game and of its weather, each with how fast it goes
pub(crate) fn write(p: &mut NetPacket) -> Result<()> {
    let own = locked(&ON_SERVER).unwrap_or_else(Clock::new);
    let time = life().map_or_else(|| own.at(now()), |life| life.time(frame_time()));
    let factor = life().map_or(own.factor, |life| life.factor);
    // The server never knew how fast the time of the weather goes.
    for (time, factor) in [(time, factor), (time, own.factor)] {
        p.w_u64(time)?;
        p.w_float(factor)?;
    }
    Ok(())
}

/// The time goes on from here with another speed.
pub(crate) fn set_factor(factor: f32) {
    if let Some(life) = life() {
        life.stop_by(frame_time());
        life.factor = factor;
    } else if let Some(clock) = &mut *locked(&ON_SERVER) {
        let now = now();
        *clock = Clock { set_at: now.into(), time: clock.at(now), factor };
    }
}

// ---- on the level ----

/// False if it had begun already
pub(crate) fn begin_on_level() -> bool {
    let mut heard = locked(&ON_LEVEL);
    if heard.is_some() {
        return false;
    }
    let clock = Clock::new();
    *heard = Some(Heard { runs: false, clock, weather: clock });
    true
}
pub(crate) fn end_on_level() {
    *locked(&ON_LEVEL) = None;
}
pub(crate) fn has_begun() -> bool {
    locked(&ON_LEVEL).is_some()
}

/// What the server tells. True: the time of the weather went back.
pub(crate) fn read(p: &mut NetPacket) -> Result<bool> {
    let (time, factor) = (p.r_u64()?, p.r_float()?);
    set_clock(false, time, factor);
    let (time, factor) = (p.r_u64()?, p.r_float()?);
    let before = time_of(Time::Weather);
    set_clock(true, time, factor);
    if let Some(heard) = &mut *locked(&ON_LEVEL) {
        heard.runs = true;
    }
    Ok(before > time)
}

/// Sets a clock that is not A-Life's.
fn set_clock(of_weather: bool, time: u64, factor: f32) {
    let clock = Clock { set_at: now().into(), time, factor };
    if let Some(heard) = &mut *locked(&ON_LEVEL) {
        *if of_weather { &mut heard.weather } else { &mut heard.clock } = clock;
    }
}

fn time_of(which: Time) -> u64 {
    if let Some(life) = life() {
        return if which == Time::Start { life.start } else { life.time(frame_time()) };
    }
    let Some(heard) = *locked(&ON_LEVEL) else { return 0 };
    match which {
        Time::Start => heard.clock.time,
        Time::Game => heard.clock.at(now()),
        Time::Weather => heard.weather.at(now()),
    }
}

/// Without a level there is none.
pub(crate) fn time(which: Time) -> Option<u64> {
    has_begun().then(|| time_of(which))
}
/// `change_game_time`: the clock of the game's world goes on by so many milliseconds. False: there is none.
pub(crate) fn pass_time(milliseconds: u32) -> bool {
    life().map(|life| life.time = life.time.wrapping_add(milliseconds.into())).is_some()
}

/// How fast the time goes. 1 without a level
pub(crate) fn factor(of_weather: bool) -> f32 {
    let own = || locked(&ON_LEVEL).map_or(1.0, |heard| if of_weather { heard.weather.factor } else { heard.clock.factor });
    life().map_or_else(own, |life| life.factor)
}

// ---- for C++: src/xrGame/xr_rs_the_game.h ----

/// The clock of the game, in ms. 0 without a level
pub(crate) fn clock() -> u64 {
    if has_begun() { time_of(Time::Game) } else { 0 }
}
/// Does the level have it?
#[no_mangle]
pub extern "C" fn xr_rs_game_has_begun() -> bool {
    has_begun()
}
/// Has the server told of it?
#[no_mangle]
pub extern "C" fn xr_rs_game_runs() -> bool {
    locked(&ON_LEVEL).is_some_and(|heard| heard.runs)
}
#[no_mangle]
pub extern "C" fn xr_rs_game_time(which: Time) -> u64 {
    time_of(which)
}
#[no_mangle]
pub extern "C" fn xr_rs_game_factor(of_weather: bool) -> f32 {
    factor(of_weather)
}
/// The time goes on from here with it.
#[no_mangle]
pub extern "C" fn xr_rs_game_set_factor(factor: f32) {
    set_factor(factor);
}
/// The clocks that are heard without A-Life
#[no_mangle]
pub extern "C" fn xr_rs_game_set_clock(of_weather: bool, time: u64, factor: f32) {
    set_clock(of_weather, time, factor);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks() {
        let at = |factor| Clock { set_at: 100, time: 1000, factor }.at(600);
        assert_eq!((at(10.0), at(-1.0)), (6000, 500));
        assert_eq!(to_u64(1.5e19), 1.5e19_f32 as u64);
    }
}

//! What the weather consists of and which part of it is on: the lists of `CEnvironment`
//! (`src/xrEngine/Environment.cpp`, `Environment_misc.cpp`) with its cycles, weather effects, changes inside a level
//! and sounds around the player, the two current descriptions, and the time of day.
//!
//! Here are only the addresses of the descriptions, which [`crate::environment`] makes and frees. Of a description only its two
//! times are read and written, in place.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::ambients::{Ambient, Contents};
use crate::core_code::stream::Reader;
use crate::math::Vec3;
use crate::weather::{has_passed, normalize_time, select_env, select_envs, set_weight, start_effect, sum_modifiers, time_diff, time_weight, EffectStart, Env, Modifier};
use core::ffi::CStr;
use core::ptr::null_mut;
use std::collections::BTreeMap;
use std::ffi::CString;

/// What is on now. The engine reads it. Keep in step with `CEnvironment::Now`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// The descriptions that are mixed: both null, or neither
    pub(crate) current: [*mut Env; 2],
    /// With which the cycle goes on after a weather effect
    pub(crate) end: [*mut Env; 2],
    /// Seconds of the day
    pub(crate) game_time: f32,
    /// Seconds of the game in a real one
    pub(crate) time_factor: f32,
    /// How long the weather effect still lasts, in seconds of the game
    pub(crate) effect_left: f32,
    /// Is one on?
    pub(crate) effect: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cycles,
    Effects,
}

/// Why something was not done
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Done,
    NoName,
    Unknown,
    /// The effect or the weather before it has too few entries
    NoEntries,
    /// There is an effect already
    Busy,
}

/// The answer to [`Lists::start_effect`]: descriptions that get the contents of others, in this order. They keep
/// their own times.
#[derive(Clone, Copy, Debug)]
pub struct Started {
    pub(crate) copies: [[*mut Env; 2]; 3], // to, from
    pub(crate) status: Status,
}

/// What a frame is mixed of
#[derive(Clone, Copy, Debug)]
pub struct Mix {
    pub(crate) from: [*mut Env; 2],
    pub(crate) weight: f32,
    /// How strong the changes of the level are here
    pub(crate) power: f32,
    pub(crate) status: Status,
    pub(crate) modifier: Modifier,
}

pub struct Lists {
    pub(crate) now: Now,
    all: [BTreeMap<CString, Vec<*mut Env>>; 2],
    /// The list that is on
    on: Option<(Kind, CString)>,
    /// Its name. Stays when the lists change.
    name: Option<CString>,
    /// The cycle that was asked for last, also while an effect is on
    cycle: Option<CString>,
    modifiers: Vec<Modifier>,
    /// They stay where they are until the lists are cleared.
    ambients: Vec<Box<Ambient>>,
}

fn time_of(list: &[*mut Env], i: usize) -> f32 {
    unsafe { (*list[i]).exec_time }
}

impl Lists {
    pub fn new() -> Self {
        let now = Now { current: [null_mut(); 2], end: [null_mut(); 2], game_time: 0.0, time_factor: 12.0, effect_left: 0.0, effect: 0 };
        Lists { now, all: Default::default(), on: None, name: None, cycle: None, modifiers: Vec::new(), ambients: Vec::new() }
    }

    /// Appends a description to the list `name`, or only makes the list. The description stays until
    /// [`Lists::clear`].
    pub(crate) fn add(&mut self, kind: Kind, name: &CStr, env: Option<*mut Env>) {
        self.all[kind as usize].entry(name.into()).or_default().extend(env);
    }

    /// The name of the first list of a kind
    pub(crate) fn first(&self, kind: Kind) -> Option<&CStr> {
        self.all[kind as usize].keys().next().map(|name| name.as_c_str())
    }

    /// All descriptions of a kind, list after list
    pub(crate) fn all(&self, kind: Kind) -> impl Iterator<Item = *mut Env> + '_ {
        self.all[kind as usize].values().flatten().copied()
    }

    /// The name of the weather or the effect that is on
    pub(crate) fn name(&self) -> Option<&CStr> {
        self.name.as_deref()
    }

    /// All changes inside the level
    pub(crate) fn modifiers(&mut self) -> &mut Vec<Modifier> {
        &mut self.modifiers
    }

    /// The sounds and effects of this name, and whether they are new and have no contents yet. They stay where they are until the
    /// lists are cleared.
    pub(crate) fn ambient_of(&mut self, name: &CStr) -> (*const Ambient, bool) {
        let there = self.ambients.iter().position(|a| a.name.as_c_str() == name);
        if there.is_none() {
            self.ambients.push(Box::new(Ambient::new(name.into(), Contents::default())));
        }
        (&raw const *self.ambients[there.unwrap_or(self.ambients.len() - 1)], there.is_none())
    }

    pub(crate) fn ambients(&self) -> impl Iterator<Item = &Ambient> {
        self.ambients.iter().map(|a| &**a)
    }

    /// The entries that are on. Empty if there are none.
    pub(crate) fn entries(&self) -> &[*mut Env] {
        self.on.as_ref().and_then(|(kind, name)| self.all[*kind as usize].get(name)).map_or(&[], |list| list)
    }

    /// Puts each list in the order of its times. Returns the name of one that is too short.
    pub(crate) fn sort(&mut self, kind: Kind) -> Option<&CStr> {
        for (name, list) in &mut self.all[kind as usize] {
            if list.len() < 2 {
                return Some(name);
            }
            crate::weather::sort_by_time(list, |env| unsafe { (*env).exec_time_loaded });
        }
        None
    }

    pub(crate) fn invalidate(&mut self) {
        self.now.effect = 0;
        self.now.current = [null_mut(); 2];
    }

    /// `SetWeather`. While an effect is on, the cycle waits for its end.
    pub(crate) fn set_weather(&mut self, name: &CStr, forced: bool) -> Status {
        if name.is_empty() {
            return Status::NoName;
        }
        if !self.all[Kind::Cycles as usize].contains_key(name) {
            return Status::Unknown;
        }
        self.cycle = Some(name.into());
        if forced {
            self.invalidate();
        }
        if self.now.effect == 0 {
            self.on = Some((Kind::Cycles, name.into()));
            self.name = Some(name.into());
        }
        if forced {
            self.advance();
        }
        Status::Done
    }

    /// `SelectEnvs`: moves the two current descriptions on with the clock.
    pub(crate) fn advance(&mut self) {
        let (list, gt) = (self.entries(), self.now.game_time);
        if list.is_empty() {
            return;
        }
        let time = |i| time_of(list, i);
        let [a, b] = self.now.current;
        if a.is_null() || b.is_null() {
            let (a, b) = select_envs(list.len(), gt, time);
            self.now.current = [list[a], list[b]];
        } else if unsafe { has_passed((*a).exec_time, (*b).exec_time, gt) } {
            self.now.current = [b, list[select_env(list.len(), gt, time)]];
        }
    }

    /// For a cycle that is to come without a jump: only the second description becomes one of the new list.
    pub(crate) fn select_next(&mut self) {
        let list = self.entries();
        if !list.is_empty() && !self.now.current[1].is_null() {
            self.now.current[1] = list[select_env(list.len(), self.now.game_time, |i| time_of(list, i))];
        }
    }

    /// `SetWeatherFX`
    pub(crate) fn start_effect(&mut self, name: &CStr) -> Started {
        let not = |status| Started { copies: [[null_mut(); 2]; 3], status };
        if self.now.effect != 0 {
            return not(Status::Busy);
        }
        if name.is_empty() {
            return not(Status::NoName);
        }
        let Some(effect) = self.all[Kind::Effects as usize].get(name) else { return not(Status::Unknown) };
        let current = self.now.current;
        if current.iter().any(|e| e.is_null()) {
            return not(Status::NoEntries);
        }
        let start = unsafe { EffectStart { game_time: self.now.game_time, time_factor: self.now.time_factor, current: current.map(|e| (*e).exec_time) } };
        let weather = self.entries();
        let loaded: Vec<f32> = effect.iter().map(|&e| unsafe { (*e).exec_time_loaded }).collect();
        let (mut times, mut order) = (vec![0.0; loaded.len()], vec![0; loaded.len()]);
        let Some(plan) = start_effect(&start, &loaded, weather.len(), |i| time_of(weather, i), &mut times, &mut order) else {
            return not(Status::NoEntries);
        };
        let [first, second, last] = [plan.first, plan.second, plan.last].map(|i| effect[i as usize]);
        let end = plan.end.map(|i| weather[i as usize]);
        for (&e, time) in effect.iter().zip(times) {
            unsafe { (*e).exec_time = time };
        }
        let sorted = order.iter().map(|&i| effect[i as usize]).collect();
        self.all[Kind::Effects as usize].insert(name.into(), sorted);
        self.on = Some((Kind::Effects, name.into()));
        self.name = Some(name.into());
        self.now = Now { current: [first, second], end, effect_left: plan.length, effect: 1, ..self.now };
        Started { copies: [[first, current[0]], [second, current[1]], [last, end[0]]], status: Status::Done }
    }

    /// `StartWeatherFXFromTime`, after the start: `left` seconds are left of the effect.
    pub(crate) fn shift_effect(&mut self, left: f32) {
        for &e in self.entries() {
            unsafe { (*e).exec_time = normalize_time((*e).exec_time - self.now.effect_left + left) };
        }
        self.now.effect_left = left;
    }

    /// `StopWFX`
    pub(crate) fn stop_effect(&mut self) -> Status {
        self.now.effect = 0;
        let cycle = self.cycle.clone().unwrap_or_default();
        let status = self.set_weather(&cycle, false);
        self.now.current = self.now.end;
        status
    }

    pub(crate) fn set_time(&mut self, time: f32, factor: f32) {
        if self.now.effect != 0 {
            self.now.effect_left -= time_diff(self.now.game_time, time);
        }
        self.now.game_time = time;
        self.now.time_factor = factor;
    }

    /// `set_lerp`: changes the times of the two current descriptions.
    pub(crate) fn set_weight(&mut self, weight: f32) {
        let [a, b] = self.now.current;
        if a.is_null() || b.is_null() {
            return;
        }
        unsafe {
            if let Some((t0, t1)) = set_weight(self.now.game_time, weight, (*a).exec_time, (*b).exec_time) {
                (*a).exec_time = t0;
                (*b).exec_time = t1;
            }
        }
    }

    /// `lerp` but for the mixing: ends an effect whose time is over, moves on, and says what is to be mixed.
    pub(crate) fn frame(&mut self, view: Vec3) -> Mix {
        let over = self.now.effect != 0 && self.now.effect_left <= 0.0;
        let status = if over { self.stop_effect() } else { Status::Done };
        self.advance();
        let from @ [a, b] = self.now.current;
        let weight = if a.is_null() || b.is_null() { 0.0 } else { unsafe { time_weight(self.now.game_time, (*a).exec_time, (*b).exec_time) } };
        let (modifier, power) = sum_modifiers(&self.modifiers, view);
        Mix { from, weight, power, status, modifier }
    }

    /// Forgets everything but the time and the cycle that was asked for. Frees no description.
    pub(crate) fn clear(&mut self) {
        self.all = Default::default();
        self.ambients.clear();
        self.on = None;
        self.name = None;
        self.invalidate();
        self.now.end = [null_mut(); 2];
    }
}

impl Default for Lists {
    fn default() -> Self {
        Self::new()
    }
}

/// The chunks of `level.env_mod`. What a file that is cut short does not have is 0.
pub(crate) fn load_modifiers(file: &[u8]) -> Vec<Modifier> {
    let (mut all, mut version) = (Vec::new(), 0x15);
    let Ok(mut from) = Reader::new(file) else { return all };
    for id in 0.. {
        let Some(found) = from.find_chunk(id) else { break };
        let data = &file[(from.tell() as usize).min(file.len())..];
        match found.size {
            0 => break,
            4 if id == 0 => version = data.first_chunk().map_or(version, |v| u32::from_le_bytes(*v)),
            _ => {
                let mut bytes = [0; 78];
                let there = data.len().min(bytes.len());
                bytes[..there].copy_from_slice(&data[..there]);
                all.extend(Modifier::load(&bytes, version));
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists(envs: &mut [Env], kind: Kind, name: &CStr, l: &mut Lists) {
        for e in envs {
            l.add(kind, name, Some(e));
        }
        assert!(l.sort(kind).is_none());
    }

    fn hours<const N: usize>(times: [f32; N]) -> [Env; N] {
        times.map(|h| Env { exec_time: h * 3600.0, exec_time_loaded: h * 3600.0 })
    }

    #[test]
    fn an_effect_comes_and_goes() {
        let (mut day, mut other) = (hours([12.0, 0.0, 6.0, 18.0]), hours([3.0, 15.0]));
        let mut storm = hours([0.0, 0.5, 1.0, 24.0]);
        let mut l = Lists::new();
        lists(&mut day, Kind::Cycles, c"clear", &mut l);
        lists(&mut other, Kind::Cycles, c"rain", &mut l);
        lists(&mut storm, Kind::Effects, c"storm", &mut l);
        assert_eq!(l.set_weather(c"snow", false), Status::Unknown);
        assert_eq!(l.set_weather(c"", false), Status::NoName);
        assert_eq!(l.start_effect(c"storm").status, Status::NoEntries); // nothing is on yet
        l.set_time(7.0 * 3600.0, 10.0);
        assert_eq!(l.set_weather(c"clear", true), Status::Done);
        let time = |e: *mut Env| unsafe { (*e).exec_time_loaded / 3600.0 };
        assert_eq!(l.now.current.map(time), [6.0, 12.0]);

        let before = l.now.current;
        let started = l.start_effect(c"storm");
        assert_eq!(started.status, Status::Done);
        assert_eq!(started.copies.map(|c| c[1]), [before[0], before[1], l.now.end[0]]);
        assert_eq!(l.start_effect(c"storm").status, Status::Busy);
        assert_eq!(l.name.as_deref(), Some(c"storm"));
        assert_eq!(l.set_weather(c"rain", false), Status::Done); // waits
        assert_eq!(l.name.as_deref(), Some(c"storm"));

        l.set_time(7.0 * 3600.0 + l.now.effect_left + 1.0, 10.0);
        let mix = l.frame(Vec3 { x: 0.0, y: 0.0, z: 0.0 });
        assert_eq!((mix.status, l.now.effect), (Status::Done, 0));
        assert_eq!(l.name.as_deref(), Some(c"rain"));
        l.clear();
        assert!(l.entries().is_empty() && l.now.current[0].is_null());
        assert_eq!(l.cycle.as_deref(), Some(c"rain"));
    }

    #[test]
    fn too_short() {
        let mut l = Lists::new();
        let mut one = hours([1.0]);
        l.add(Kind::Cycles, c"b", Some(&mut one[0]));
        assert_eq!(l.sort(Kind::Cycles), Some(c"b"));
    }
}

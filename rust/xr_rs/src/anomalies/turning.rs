//! How an artefact turns into an anomaly, from `SArtefactActivation`: it starts, flies up, waits a moment, and then the
//! anomaly is there and the artefact is gone. Every state has a look, which the config describes in one line:
//! seconds, sound, red, green, blue, how far the light reaches, particles, animation.

use crate::game_sound::item;
use crate::handles::{Light, Sound, ONCE};
use crate::math::color::Color;
use crate::math::scalar::i_floor;
use crate::math::Vec3;
use crate::num::atof;
use crate::object::Object;
use crate::weather_config::Section;
use core::ffi::CStr;
use std::ffi::CString;

const FLYING: usize = 2;
const SPAWNS: usize = 4;
/// Names of the states in the config. The first one is nothing: before, and after the last one.
const STATES: [Option<&CStr>; 5] = [None, Some(c"starting"), Some(c"flying"), Some(c"idle_before_spawning"), Some(c"spawning")];

/// What is to be seen on the artefact now
pub struct Look {
    pub particles: Option<CString>,
    /// Of the particles
    pub millis: i32,
    pub animation: Option<CString>,
}

/// A new state, and what comes with it
pub struct Turn {
    pub look: Look,
    /// The artefact leaves the game.
    pub is_over: bool,
    /// The anomaly comes.
    pub spawns: bool,
}

#[derive(Default)]
struct State {
    seconds: f32,
    sound: Option<CString>,
    color: Color,
    range: f32,
    particles: Option<CString>,
    animation: Option<CString>,
}

/// `clear_brackets`: a name without the marks around it. None if it is empty
fn name(text: &[u8]) -> Option<CString> {
    let mut text = text;
    if text.contains(&b'"') {
        text = text.strip_suffix(b"\"").unwrap_or(text);
        text = text.strip_prefix(b"\"").unwrap_or(text);
    }
    (!text.is_empty()).then(|| CString::new(text).expect("a part of a line"))
}

impl State {
    fn read(line: &[u8]) -> State {
        let item = |i| item(line, i, 128);
        let float = |i| atof(item(i)) as f32;
        State {
            seconds: float(0),
            sound: name(item(1)),
            color: Color::new(float(2), float(3), float(4), 1.0),
            range: float(5),
            particles: name(item(6)),
            animation: name(item(7)),
        }
    }

    fn look(&self) -> Look {
        Look { particles: self.particles.clone(), millis: i_floor(self.seconds * 1000.0), animation: self.animation.clone() }
    }
}

pub struct Turning {
    states: [State; 5],
    artefact: Object,
    light: Light,
    sound: Option<Sound>,
    state: usize,
    /// Seconds since it began
    time: f32,
    goes_on: bool,
    /// Who had the artefact
    pub owner: u16,
}

impl Turning {
    /// `from`: the section of the artefact, which names another one as its `artefact_activation_seq`
    pub fn new(from: &Section, artefact: Object, owner: u16) -> Turning {
        let light = Light::new();
        light.set_shadow(true);
        let from = from.other(from.ask_text(c"artefact_activation_seq", true).unwrap_or_default());
        let states = STATES.map(|state| state.map_or_else(State::default, |state| State::read(from.text(state))));
        Turning { states, artefact, light, sound: None, state: 0, time: 0.0, goes_on: false, owner }
    }

    pub fn goes_on(&self) -> bool {
        self.goes_on
    }

    /// What lifts it now, where `gravity` pulls it down: a bit more than that while it flies, else nothing
    pub fn lift(&self, gravity: f32) -> f32 {
        if self.state == FLYING { gravity * 1.1 } else { 0.0 }
    }

    fn show(&mut self, at: &Vec3) -> Look {
        let state = &self.states[self.state];
        if let Some(old) = self.sound.as_ref().filter(|sound| sound.plays()) {
            old.stop();
        }
        if let Some(name) = &state.sound {
            // SAFETY: it is the artefact that turns.
            unsafe { self.sound.insert(Sound::new(name)).play_from(self.artefact.address(), at, ONCE) };
        }
        self.light.set_range(state.range);
        self.light.set_color(&state.color);
        state.look()
    }

    pub fn start(&mut self, at: &Vec3) -> Look {
        self.light.shine(true);
        (self.state, self.time, self.goes_on) = (1, 0.0, true);
        self.show(at)
    }

    /// A frame. None: it is as it was.
    pub fn update(&mut self, seconds: f32, at: &Vec3) -> Option<Turn> {
        if !self.goes_on {
            return None;
        }
        self.time += seconds;
        let turns = self.time >= self.states[self.state].seconds;
        let turn = turns.then(|| {
            self.time = 0.0;
            self.state = (self.state + 1) % STATES.len();
            Turn { look: self.show(at), is_over: self.state == 0, spawns: self.state == SPAWNS }
        });
        if let Some(sound) = self.sound.as_ref().filter(|sound| sound.plays()) {
            sound.move_to(at);
        }
        self.light.move_to(at);
        turn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_is_one_line() {
        let state = State::read(b"1.5, \"anomaly\\start\", 0.1, 0.2, 0.3, 7, \"\", idle");
        assert_eq!((state.seconds, state.color.r, state.color.b, state.range), (1.5, 0.1, 0.3, 7.0));
        assert_eq!((state.sound.as_deref(), state.particles.as_deref(), state.animation.as_deref()), (Some(c"anomaly\\start"), None, Some(c"idle")));
    }
}

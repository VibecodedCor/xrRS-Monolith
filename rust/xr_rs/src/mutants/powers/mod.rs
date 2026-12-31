//! What only some mutants can do. The C++ classes have the state here as their first members, so both sides read it without
//! asking; what happens in the game, and what only the game knows, is an answer of the mutant.
//!
//! Port of `energy_holder.cpp`, `monster_aura.cpp`, `telekinesis.cpp`, `telekinetic_object.cpp`, the folder
//! `poltergeist` and the mutants themselves in the folders `burer`, `bloodsucker`, `controller`, `dog`, `pseudodog`, `pseudogigant`, `snork` and
//! `zombie` of `src/xrGame/ai/monsters`.

pub mod aura;
pub mod bloodsucker;
pub mod burer;
pub mod controller;
pub mod dog;
pub mod energy;
pub mod flames;
pub mod ghost;
pub mod giant;
pub mod lifted;
pub mod psy_dog;
pub mod snork;
pub mod telekinesis;
pub mod throws;
pub mod zombie;

use crate::math::scalar::similar;
use crate::math::EPS;

/// `float(now - then) / 1000.f`
fn seconds(then: u32, now: u32) -> f32 {
    now.wrapping_sub(then) as f32 / 1000.0
}

/// Is it over by `now`, what began `since` and takes so long? Not yet in the last moment.
fn is_over(since: u32, time: u32, now: u32) -> bool {
    since.wrapping_add(time) < now
}

/// Less with the distance, for a flame and for a stomp
pub(super) fn fades(power: f32, distance: f32, farthest: f32) -> f32 {
    power - power * distance / farthest
}

/// `def_lerp`: towards the target, as far as it gets at such a speed.
pub fn approach(now: f32, target: f32, speed: f32, dt: f32) -> f32 {
    if similar(now, target, EPS) {
        now
    } else if target > now {
        let next = now + speed * dt;
        if next > target { target } else { next }
    } else {
        let next = now - speed * dt;
        if next < target { target } else { next }
    }
}

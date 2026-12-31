//! Mutants: port of `src/xrGame/ai/monsters`.
//!
//! The mutants themselves, their animations, sounds, physics and scripts, are C++. They gather the
//! numbers and do what the rules here decide.

pub mod ability;
pub mod beast;
pub mod body;
pub mod common;
pub mod control;
pub mod controls;
pub mod fight;
pub mod home;
pub mod kind;
pub mod knows;
pub mod memory;
pub mod powers;
pub mod rats;
pub mod settings;
pub mod squad;
pub mod squads;
pub mod states;
pub mod tables;
pub mod zones;

pub(crate) use beast::{aims, tells};

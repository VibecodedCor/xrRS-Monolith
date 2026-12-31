//! The world simulation away from the player (A-Life), from `src/xrGame/alife_*`: which objects go
//! online near the player and offline far from it, who is updated when, who is at which place of the
//! game graph, and how NPCs, monsters and squads travel while they are offline.
//!
//! The objects stay in C++, and the lists of them are in [`life`]. All others work on both, and ask through
//! [`host`] only what a script may answer, as often and in the same order as the C++ did. The game graph is
//! Rust's own ([`crate::navigation`]).

pub mod coming;
pub mod ffi;
pub mod game;
pub mod group;
pub mod host;
pub mod known;
pub mod life;
pub mod making;
pub mod orders;
pub mod restrictions;
mod save_file;
pub mod saving;
pub mod simulator;
pub mod spawns;
pub mod squad;
pub mod switching;
pub mod tasks;
pub mod templates;
pub mod travel;
pub mod world;

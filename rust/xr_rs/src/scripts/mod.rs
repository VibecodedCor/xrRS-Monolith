//! What the engine works out itself when scripts ask it something, from `level_script.cpp`,
//! and `script_game_object*.cpp`: places on the screen and in the world ([`screen`]), and numbers of the weather, the sun, time and money
//! ([`world`]).
//!
//! And the script engine around Lua: [`start`] makes Lua ready, [`engine`] finds, loads and looks up scripts, [`threads`] runs those of a level
//! or of the game, [`errors`] tells what went wrong, [`file_text`] is what is done to a file before Lua gets it.
//!
//! `game_object`, function by function: [`objects`] is who, what and where one is, [`senses`] what somebody sees, hears and remembers,
//! [`movement`] how somebody walks, stands and looks,
//! [`stalkers`] what stalkers do with animations, sounds, weapons and covers.
//!
//! [`bind`] is what scripts see of the engine's classes and functions. The values they use are classes of Rust as a whole: [`vectors`],
//! [`matrices`], [`shapes`] with whether these touch ([`touch`]), [`flags`], [`times`] and [`tokens`].
//!
//! [`imgui`] and [`implot`] are windows and diagrams that scripts make with libraries of C++, whose functions they get nearly as they are
//! ([`pass_on`]).
//!
//! What scripts see of Lua, and the calls that only pass on, stay in C++.

pub mod ask;
pub mod basics;
pub mod bind;
pub mod bound;
pub mod calls;
pub(crate) mod cleaning;
pub mod class_list;
pub mod class_makers;
pub mod condition;
pub mod configs;
pub mod commands;
pub mod covers;
pub mod creatures;
pub mod console;
pub mod crossroads;
pub mod device;
pub mod controls;
pub mod engine;
pub mod errors;
pub mod everything;
pub mod face;
pub mod file_text;
pub mod files;
pub mod flags;
pub mod game_class;
pub mod added_motions;
pub mod gear;
pub mod goals;
pub mod hands;
pub mod imgui;
pub mod imgui_numbers;
pub mod implot;
pub mod keys;
pub mod layouts;
pub mod level;
pub mod listeners;
pub mod lights;
pub mod lists;
pub mod lua;
pub mod maps;
pub mod markers;
pub mod matrices;
pub mod models;
pub mod journeys;
pub mod movement;
pub mod objects;
pub mod offline;
pub mod marks;
pub mod names;
pub mod on_level;
pub mod ordered;
pub mod orders;
pub mod packets;
pub mod owners;
pub mod particles;
pub mod pass_on;
pub mod patrols;
pub mod people;
pub mod planners;
pub mod player_windows;
pub mod quests;
pub mod ratings;
pub mod rays;
pub mod readers;
pub mod remembered;
#[cfg(test)]
mod roll;
pub mod records;
pub mod saved_games;
pub mod screen;
pub mod senses;
pub mod deeds;
pub mod level_classes;
pub mod server_classes;
pub mod shader_bus;
pub mod shapes;
pub mod shaders;
pub mod sight;
pub mod simulator;
pub mod solid_bodies;
pub mod sounds;
pub mod stalker_ids;
pub mod stage;
pub mod start;
pub mod stalkers;
pub mod surroundings;
pub mod things;
pub mod threads;
pub mod times;
pub mod tokens;
pub mod touch;
pub mod vectors;
pub mod windows;
pub mod worn;
pub mod xml;
pub mod weather;
pub mod world;
pub mod bodies;
pub mod player;
pub mod zones;

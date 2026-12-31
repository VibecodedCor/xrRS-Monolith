//! What a new game starts with, as mods change it: `spawn_overlays.ltx`, files with objects and paths of single
//! levels, and packs of whole levels. Port of `src/xrGame/spawn_overlays.cpp`, `spawn_packs.cpp` and
//! `spawn_templates.cpp`.
//!
//! - [`course`]: what happens in which order, and the sections of the config
//! - [`packs`]: which levels a pack adds or builds anew, and what the log says of it in the end
//! - [`records`]: the objects and paths in files and packs, and where they are put
//! - [`lines`]: what the lines of `[spawn_patch@]` and `[spawn_add@]` make of one object
//! - [`templates`]: the list of all objects
//! - [`rules`]: how lines are read, and small rules
//! - [`assembly`]: the map of all levels while it changes
//! - [`host`]: files, settings and the objects themselves
//!
//! [`crate::alife::templates`] does this when a game is loaded.

mod assembly;
pub mod course;
pub mod host;
pub mod lines;
pub mod packs;
pub mod records;
pub mod rules;
pub mod templates;

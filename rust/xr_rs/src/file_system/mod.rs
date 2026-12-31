//! The game's virtual file system, ported from `CLocatorAPI` (`src/xrCore/LocatorAPI.cpp`,
//! `LocatorAPI_defs.cpp`), and its streams (`FS.cpp`).
//!
//! [`index`] is the list of every file and folder the game can open, loose or in an archive,
//! with everything that searches or changes it. [`paths`] reads `fsgame.ltx` and puts folder names
//! together, [`scan`] reads the folders on disk. `system` has all that together with the archives, the folders and
//! the locks. [`crate::engine_core::files`] is what C++ calls, and [`game`] what the rest
//! of Rust asks for files.
//!
//! [`open`] opens files on disk and [`writer`] writes files. Streams in memory are in [`crate::core_code::stream`].

pub mod game;
pub mod index;
pub mod open;
pub mod paths;
pub mod read_ffi;
pub mod scan;
#[cfg(windows)]
pub mod system;
pub mod writer;

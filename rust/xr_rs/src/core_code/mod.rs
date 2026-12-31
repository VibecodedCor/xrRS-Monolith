//! Pieces of xrCore (`src/xrCore`) that the other areas build on.
//!
//! [`stream`] is the chunk reader and writer (`IReader`, `CMemoryWriter`)
//! behind nearly every binary file of the game. [`strings`] is the store of shared
//! strings (`str_container`), the names that every system of the engine uses.
//! [`text`] are the small tools for lists and texts in config values, and [`log`] is
//! the log file and who else gets its lines (`xrLogger`).

pub mod log;
#[cfg(any(not(windows), feature = "rigs"))]
mod log_ffi;
pub mod stream;
pub mod strings;
mod strings_ffi;
pub mod text;
mod text_ffi;

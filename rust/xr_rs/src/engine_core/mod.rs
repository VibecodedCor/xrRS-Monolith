//! The objects of `src/xrCore` that all of the engine uses: memory, locks, the log, clocks, threads, files, configs, shared
//! strings, packets, and the start and end of all that. C++ calls them by the names of its own classes ([`crate::cpp`]); the
//! headers that declare those for it go when no C++ is left that needs them.
//!
//! What such an object does is mostly in [`crate::core_code`], [`crate::core_math`], [`crate::file_system`] and
//! [`crate::configs`], which know nothing of the engine. Here is what puts them together.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![cfg_attr(not(windows), allow(dead_code))]

pub mod clipboard;
pub mod clocks;
pub mod configs;
pub mod crt;
#[cfg(windows)]
pub mod files;
pub mod lock;
pub mod memory;
pub mod profiler;
#[cfg(windows)]
pub mod program;
#[cfg(not(windows))]
#[path = "program_none.rs"]
pub mod program;
pub mod say;
pub mod streams;
pub mod texts;
pub mod threads;

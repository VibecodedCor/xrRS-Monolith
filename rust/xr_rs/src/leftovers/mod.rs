//! Small rules that were still in C++ after everything around them had moved.
//!
//! [`rules`] are those of the game (`src/xrGame`), [`calls`] its calls that wait, [`contacts`] what bodies leave
//! on the level, [`spawn_waits`] who waits for an object to appear.

pub mod calls;
pub mod contacts;
pub mod rules;
pub mod spawn_waits;

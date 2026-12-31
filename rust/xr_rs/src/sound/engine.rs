//! The sound engine as the game knows it. There is no C++ behind it, and none to compare with in the game: that is
//! what `oracle/sound/engine` is for.
//!
//! * [`files`]: sound files: finding, opening, decoding, and the cache of decoded sound
//! * [`output`]: the device, its reverb, the listener and the voices
//! * [`sounds`]: all sounds together, the frame, the AI, the level
//! * [`al`]: OpenAL, called without linking it
//! * [`host`]: what it asks the rest of the engine
//! * [`game`]: the classes that C++ calls it by, declared in `src/xrSound/Sound.h`, and `notify`: what Windows says about devices

pub mod al;
#[cfg(any(not(windows), feature = "rigs"))]
pub mod ffi;
pub mod files;
#[cfg(windows)]
pub mod game;
#[cfg(not(windows))]
#[path = "engine/no_game.rs"]
pub mod game;
pub mod host;
#[cfg(windows)]
mod notify;
pub mod output;
pub mod sounds;

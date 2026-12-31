//! What is seen and heard on bodies and things, from `src/xrGame`: effects on bones ([`effects`]) and
//! footsteps ([`steps`]). How a body moves when hit and falls when killed is in [`crate::ragdoll`].
//!
//! As in [`crate::anomalies`], the objects, their bones, animations, sounds and scripts stay in C++.
//! The code here gets numbers and says what is to happen; only [`bone_effects`] holds a list of its own and calls the game.

pub mod bone_effects;
pub mod effects;
pub mod shown;
pub mod ffi;
pub mod steps;
pub mod walking;

/// `BI_NONE`: no bone.
pub const NONE: u16 = u16::MAX;

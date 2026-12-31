//! Bodies that follow an animation: the dying ([`death`]), until the body meets something and is let go ([`dying`]), and
//! whoever an animation leads through the world ([`leader`], [`led`]). From `src/xrGame`: `imotion_position.cpp`,
//! `interactive_animation.cpp`, `animation_movement_controller.cpp` and `poses_blending.cpp`.
//!
//! C++ holds a [`death::Death`] or a [`leader::Leader`] for each of them and only calls the functions here on it.

// The comparisons are written the way C++ has them: that decides what a NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod death;
pub mod dying;
pub mod ffi;
pub mod leader;
pub mod led;

/// `SAMPLE_SPF`: the time between two poses of an animation
const SAMPLE: f32 = 1.0 / 30.0;

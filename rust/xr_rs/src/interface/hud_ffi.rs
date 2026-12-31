//! C interface of [`super::hud`], declared for C++ in `src/xrGame/xr_rs_uihud.h`.
#![allow(clippy::missing_safety_doc)]


/// What only `oracle/hud` calls
#[cfg(feature = "rigs")]
mod rig {
    use crate::interface::hud::*;
    use crate::math::{Rect, Vec2};
    use core::ffi::{c_char, CStr};

}

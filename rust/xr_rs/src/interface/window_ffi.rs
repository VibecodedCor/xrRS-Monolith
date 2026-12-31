//! C interface of [`super::window`] and [`super::window_tree`], for `UIWindow.cpp` and `ui_base.cpp`.
//! Its types are in `src/xrGame/xr_rs_uiwnd.h`.
#![allow(clippy::missing_safety_doc)]

use super::window_tree::*;

// The windows given here exist. Only `Face` may be none.

#[no_mangle]
pub extern "C" fn xr_rs_wnd_mouse_holders() -> u32 {
    mouse_holders() as u32
}


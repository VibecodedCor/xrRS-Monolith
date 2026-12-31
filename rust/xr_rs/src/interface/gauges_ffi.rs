//! C interface of [`super::gauges`], declared for C++ in `src/xrGame/xr_rs_gauges.h`.
#![allow(clippy::missing_safety_doc)]

use super::gauges::*;
use core::mem::{offset_of, size_of};

const _: () = assert!(size_of::<Gauge>() == 80 && offset_of!(Gauge, colors) == 28);
const _: () = assert!(size_of::<Scale>() == 20);


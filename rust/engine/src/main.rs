//! The program itself. Windows calls `WinMain`, which is in `xr_rs/src/program_order.rs`. What it links is in `build.rs`.
//!
//! xrEngine.vcxproj builds the same program with Visual Studio.

#![no_main]

/// So that the linker takes `WinMain` out of it
extern crate xr_rs;

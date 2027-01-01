//! The graphics card: all calls to it go through here in the end.
//! Everybody uses [`api`], and only what is beside it here may know Direct3D or Vulkan: `dx11`, `dx12` or `vulkan` all of it, the rest what every version has in common.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub mod api;
#[cfg(not(all(any(feature = "dx12", feature = "vulkan"), windows)))]
mod dx11;
#[cfg(all(feature = "dx12", windows))]
mod dx12;
pub mod marks;
pub mod objects;
pub mod reflection;
pub mod renderdoc;
pub mod timeline;
#[cfg(all(feature = "vulkan", windows))]
mod vulkan;

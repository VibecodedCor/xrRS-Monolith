//! The graphics card: all calls to it go through here in the end.
//! Only `dx11` may know about Direct3D, `timeline`, which asks it for times, and `marks`, which names parts of a frame for tools.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub mod dx11;
pub mod dx12;
pub mod marks;
pub mod renderdoc;
pub mod timeline;

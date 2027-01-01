//! Direct3D 12, through the `windows` crate: the other back end of [`api`](super::api), built in with the feature `dx12`.
//!
//! Nothing here asks Direct3D 11 for anything. What the engine holds are [`thing`]s of our own; [`line`] writes down what is bound
//! and turns that into pipelines, tables and barriers right before something is drawn.
//!
//! Three files have no Direct3D in them and are those of `dx11`.

pub mod binding;
#[path = "../dx11/bound.rs"]
pub mod bound;
pub mod buffers;
pub mod card;
pub mod card_memory;
pub mod card_orders;
pub mod card_pictures;
pub mod card_texture;
mod code;
pub mod d3dx;
pub mod drawing_states;
pub mod editor_windows;
pub mod events;
mod fitting;
mod gpu;
mod heaps;
pub mod libraries;
mod line;
pub mod lists;
pub mod making;
mod memory;
pub mod objects;
mod picture;
mod picture_files;
mod pipelines;
pub mod questions;
pub mod read_back;
pub mod record;
pub mod rows;
pub mod screen;
#[path = "../dx11/screen_colors.rs"]
pub mod screen_colors;
pub mod shaders;
pub mod texture_load;
#[path = "../dx11/texture_queue.rs"]
pub mod texture_queue;
mod thing;
mod times;
pub mod upscaling;

/// What `bound` wants to know of `dx11`
mod context {
    pub use super::objects::Object;
}
mod state {
    /// Vertex, pixel, geometry, hull, domain, compute
    pub const STAGES: usize = 6;
    pub const SAMPLERS: usize = 16;
}
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "../vulkan/dxbc.rs"]
mod dxbc;
#[cfg(test)]
#[path = "../vulkan/tests_same.rs"]
mod tests_same;

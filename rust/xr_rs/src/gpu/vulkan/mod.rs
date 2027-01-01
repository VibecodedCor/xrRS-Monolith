//! Vulkan, through the crate `ash`: the third back end of [`api`](super::api), built in with the feature `vulkan`.
//!
//! No Direct3D draws anything here. The game's shaders come as Microsoft's machine code, and [`translate`] makes SPIR-V of them.
//! What the engine holds are [`thing`]s of our own, as with Direct3D 12; [`line`] writes down what is bound and tells the graphics card
//! right before something is drawn.
//!
//! - Pictures and samplers are never bound: each has its place in one large table for as long as it lives ([`heaps`]), and shaders are
//!   told the numbers of these places.
//! - Most settings (depth, stencil, sides) belong to the orders and not to a pipeline, so that far fewer pipelines are made while the
//!   game runs.
//! - Files of `dx11` and `dx12` that have no Direct3D in them are used as they are.
//!
//! DXGI is only asked for graphics cards, monitors and their sizes. Proton has it too.

#[path = "../dx12/binding.rs"]
pub mod binding;
#[path = "../dx11/bound.rs"]
pub mod bound;
pub mod buffers;
#[path = "../dx12/card.rs"]
pub mod card;
#[path = "../dx12/card_memory.rs"]
pub mod card_memory;
#[path = "../dx12/card_orders.rs"]
pub mod card_orders;
#[path = "../dx12/card_pictures.rs"]
pub mod card_pictures;
#[path = "../dx12/card_texture.rs"]
pub mod card_texture;
mod code;
#[path = "../dx12/d3dx.rs"]
pub mod d3dx;
#[path = "../dx12/drawing_states.rs"]
pub mod drawing_states;
mod dxbc;
#[path = "../dx12/editor_windows.rs"]
pub mod editor_windows;
#[path = "../dx12/events.rs"]
pub mod events;
mod formats;
mod gpu;
mod heaps;
pub mod libraries;
mod line;
#[path = "../dx12/lists.rs"]
pub mod lists;
pub mod making;
mod memory;
#[path = "../dx12/objects.rs"]
pub mod objects;
mod picture;
#[path = "../dx12/picture_files.rs"]
mod picture_files;
mod pipelines;
pub mod questions;
pub mod read_back;
#[path = "../dx12/record.rs"]
pub mod record;
pub mod rows;
pub mod screen;
pub mod screen_colors;
#[path = "../dx12/shaders.rs"]
pub mod shaders;
mod spirv;
#[path = "../dx12/texture_load.rs"]
pub mod texture_load;
#[path = "../dx11/texture_queue.rs"]
pub mod texture_queue;
#[path = "../dx12/thing.rs"]
mod thing;
mod times;
mod translate;
#[path = "../dx12/upscaling.rs"]
pub mod upscaling;
mod window;

/// What `bound` wants to know of `dx11`
mod context {
    pub use super::objects::Object;
}
mod state {
    /// Vertex, pixel, geometry, hull, domain, compute
    pub const STAGES: usize = 6;
    pub const SAMPLERS: usize = 16;
}
/// The same pictures have to come out as with Direct3D 12.
#[cfg(test)]
#[path = "../dx12/tests.rs"]
mod tests;
#[cfg(test)]
mod tests_same;

//! Direct3D 11: its functions, declared here and not taken from a crate, and what checks our use of them.

pub mod binding;
pub mod bound;
pub mod buffers;
pub mod card;
pub mod card_memory;
pub mod card_orders;
pub mod card_pictures;
pub mod card_texture;
pub mod context;
#[cfg(windows)]
pub mod d3dx;
pub mod drawing_states;
pub mod editor_windows;
pub mod events;
#[cfg(windows)]
pub mod libraries;
pub mod lists;
pub mod making;
pub mod objects;
pub mod questions;
pub mod read_back;
pub mod record;
pub mod rows;
pub mod screen;
pub mod screen_colors;
pub mod shaders;
pub mod state;
pub mod texture_load;
pub mod texture_queue;
pub mod upscaling;

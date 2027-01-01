//! The shared layer: everything that the engine may ask of the graphics card. Nothing outside of `gpu` knows whether a Direct3D or Vulkan answers.
//!
//! This list is what a back end has to have. There are three with the same names: `dx11` and, with the features
//! `dx12` and `vulkan`, those; [`back_end`] says which of them is built in. There is no choice while the game runs, so no call costs anything more.
//!
//! What the engine gets from here it only holds and hands back: an [`Object`] is a counted thing that only the back end looks into.
//! It may [`hold`](making::hold) and [`release`](making::release) one. Formats are numbers of `DXGI_FORMAT`, which every Direct3D
//! has in common. The functions of Direct3D itself can't be called from outside: the compiler does not let anybody see them.

#[cfg(not(all(any(feature = "dx12", feature = "vulkan"), windows)))]
use super::dx11 as back_end;
#[cfg(all(feature = "dx12", windows))]
use super::dx12 as back_end;
#[cfg(all(feature = "vulkan", windows))]
use super::vulkan as back_end;

pub use super::objects::{Adapter1 as Adapter, Answer, Any, Id, Object, SwapChain3 as Chain};
pub use back_end::card::{Card, Owned};
pub use back_end::objects::Device1 as Device;

/// Counting, and pictures of simple forms
pub mod making {
    pub use super::back_end::making::{flat, hold, picture_of, release, row_of_halves, seen, shown_next, tell_name, Deep};
}
/// Shaders, textures, buffers and targets that are bound, and drawing
pub mod binding {
    pub use super::back_end::binding::{
        all_plain, blob, buffers, compute, draw, forget_buffers, indices, list, shader, target, texture, textures, unbind, vertices, view, xr_rs_layouts_delete, xr_rs_layouts_forget,
        xr_rs_layouts_new, Binding, BufferRecord, Card, Draw, Layouts, Numbers, TextureRecord, COMPUTE, DOMAIN, GEOMETRY, HULL, INDEXED, INSTANCED, KINDS, NUMBERS, PIXEL, PLAIN, VERTEX,
    };
    pub use super::back_end::bound::Bound;
}
/// How it is drawn: blending, depth, sides of triangles, samplers
pub mod states {
    pub use super::back_end::drawing_states::{
        apply, blend, blend_factor, colors, cull_mode, depth, depth_func, depth_write, fill_mode, keep_scissor, plain_samplers, reset, sample_mask, scissor, shader, stencil, stencil_ref,
        xr_rs_states_anisotropy, xr_rs_states_blend_new, xr_rs_states_clear, xr_rs_states_mip_bias, xr_rs_states_shader_free, xr_rs_states_shader_new, Blending, Now, ShaderStates,
    };
}
/// Orders for whole targets
pub mod orders {
    pub use super::back_end::card_orders::Orders;
}
/// Vertices, indices and numbers for shaders
pub mod buffers {
    pub use super::back_end::buffers::{lock, make_quads, map_anew, map_picture, unlock, unmap, xr_rs_buffers_make, Kind, Stream};
}
/// Buffers that shaders read row by row
pub mod rows {
    pub use super::back_end::rows::{Form, Rows, Things};
}
/// Targets, and pictures that the engine makes itself
pub mod pictures {
    pub use super::back_end::card_pictures::{
        xr_rs_card_animate, xr_rs_card_materials, xr_rs_card_picture, xr_rs_card_target, AnimatedTime, Ask, Frame, Kind, Target,
    };
}
/// Textures of files
pub mod textures {
    #[cfg(windows)]
    pub use super::back_end::d3dx as through;
    pub use super::back_end::card_texture::{drop_all, loaded, play, see, sequence, set, settle, Texture};
    pub use super::back_end::texture_load::{load, D3dx, How, Info, Look, Make, ThroughD3dx, Wish};
    pub use super::back_end::texture_queue::QUEUE;
}
/// What the graphics card made, for the processor
pub mod read_back {
    pub use super::back_end::read_back::{ask, end, for_bytes, for_picture, for_pixels, look, wait, Look, Memory, Read};
}
/// Shaders of their machine code
pub mod shaders {
    pub use super::back_end::shaders::{has_places_for, make};
    pub use crate::gpu::reflection::*;
}
/// The time, and how much was drawn
pub mod questions {
    pub use super::back_end::questions::{answer, begin, end, flush, make, Question, Ticks};
}
/// Orders that other threads write down
pub mod lists {
    pub use super::back_end::lists::{finish, new, replay};
}
/// Names of parts of a frame, for tools
pub mod events {
    pub use super::back_end::events::{begin, end, is_heard};
}
/// How much memory of the card is used for what
pub mod memory {
    pub use super::back_end::card_memory::{xr_rs_card_memory_add, xr_rs_card_memory_remove, xr_rs_card_memory_used, Kind};
}
/// The window, the device and the pictures for the monitor
pub mod screen {
    #[cfg(windows)]
    pub use super::back_end::libraries::{create_device, create_factory};
    #[cfg(windows)]
    pub use super::back_end::screen::calls;
    pub use super::back_end::screen::{Host, Screen};
    #[cfg(windows)]
    pub use super::back_end::screen_colors::windows::xr_rs_screen_show_colors;
    pub use super::back_end::screen_colors::xr_rs_screen_set_colors;
}
/// The windows of Dear ImGui
pub mod editor_windows {
    pub use super::back_end::editor_windows::{xr_rs_windows_draw, xr_rs_windows_forget, xr_rs_windows_free, xr_rs_windows_make, xr_rs_windows_new};
}
/// Writes down and compares all calls, for `-xr_rs_gpu_check`
pub mod record {
    pub use super::back_end::record::{xr_rs_gpu_forget, xr_rs_gpu_report, xr_rs_gpu_watch};
}
/// What the upscalers want to know of the back end
pub mod upscaling {
    /// Whether DLSS and FSR can be started with this back end
    pub const ARE_THERE: bool = cfg!(not(all(any(feature = "dx12", feature = "vulkan"), windows)));
    pub use super::back_end::upscaling::*;
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The compiler keeps everybody away from the insides of a back end, but not from naming Direct3D's libraries themselves.
    #[test]
    fn nobody_else_knows_direct3d_11() {
        const NOT_OUTSIDE: [&str; 5] = ["fn D3D11", "fn D3DX11", "fn ffxGetInterfaceDX11", "c\"D3D11CreateDevice\"", "c\"d3d11.dll\""];
        fn look(folder: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if !path.ends_with("src/gpu") {
                        look(&path, found);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    found.extend(NOT_OUTSIDE.iter().filter(|name| text.contains(*name)).map(|name| format!("{}: {name}", path.display())));
                }
            }
        }
        let mut found = vec![];
        look(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(found.is_empty(), "{found:?}");
    }
}

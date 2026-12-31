//! The renderer. [`game`] is what the engine and the game call.
//!
//! The calls to Direct3D itself are in [`crate::gpu`].

pub mod animation;
pub mod backend;
pub mod blenders;
pub mod bus;
pub mod bus_mask;
pub mod bus_passes;
pub mod choice;
pub mod color_maps;
pub mod commands;
pub mod constant_table;
pub mod constants;
pub mod debug_lines;
pub mod detail;
pub mod detail_draw;
pub mod detail_model;
pub mod detail_wind;
pub mod device;
pub mod draw_list;
pub mod drawing;
pub mod editor_windows;
pub mod effects;
pub mod engine;
pub mod fill;
pub mod fog;
#[cfg(windows)]
pub(crate) mod game;
/// A texture is loaded ahead of time. `name`: a text
pub(crate) unsafe fn prefetch_texture(name: *const core::ffi::c_char) {
    #[cfg(windows)]
    game::textures::prefetch(name);
    #[cfg(not(windows))]
    let _ = name;
}
/// Marks on the level and on models, for the game
pub(crate) mod marking {
    #[cfg(windows)]
    pub(crate) use super::game::{mark_level, mark_object, xr_rs_mark_wall};
    #[cfg(not(windows))]
    pub(crate) use nothing::*;
    #[cfg(not(windows))]
    mod nothing {
        use crate::graphics::shaders::Shader;
        use crate::{cdb::Tri, math::Vec3, object::Object};
        pub(crate) unsafe fn mark_level(_: &[*mut Shader], _: &Vec3, _: f32, _: i32) {}
        pub(crate) unsafe fn mark_object(_: &[*mut Shader], _: Object, _: &Vec3, _: &Vec3, _: f32) {}
        pub(crate) unsafe fn xr_rs_mark_wall(_: *mut Shader, _: &Vec3, _: f32, _: *const Tri, _: f32, _: *const f32) {}
    }
}
/// The picture of the world and icons, for the interface
pub(crate) mod showing {
    #[cfg(windows)]
    pub(crate) use super::game::{draw_seen, icons, keep_picture, look_around};
    #[cfg(not(windows))]
    pub(crate) use nothing::*;
    #[cfg(not(windows))]
    mod nothing {
        pub(crate) unsafe fn look_around() {}
        pub(crate) unsafe fn draw_seen() {}
        pub(crate) unsafe fn keep_picture(_: Option<&core::ffi::CStr>) {}
        pub(crate) mod icons {
            use crate::graphics::hands::Look;
            pub(crate) unsafe fn picture() -> Option<([u32; 2], f32)> {
                None
            }
            pub(crate) unsafe fn begin() -> bool {
                false
            }
            pub(crate) unsafe fn end() {}
            pub(crate) unsafe fn collect(_: bool) {}
            pub(crate) unsafe fn no_owner() {}
            pub(crate) unsafe fn add(_: Look, _: &crate::math::Matrix) {}
            pub(crate) unsafe fn draw_direct() {}
            pub(crate) unsafe fn model(_: &core::ffi::CStr) -> Look {
                core::ptr::null_mut()
            }
            pub(crate) unsafe fn drop_model(_: Look) {}
        }
    }
}
pub mod geometry;
pub mod gif;
pub mod frame;
pub mod hands;
pub mod hom;
pub mod level_geometry;
pub mod level_lists;
pub mod level_load;
pub mod moving_lists;
pub mod kept_shaders;
pub mod lamp;
pub mod library;
pub mod light;
pub mod light_draw;
pub mod light_track;
pub mod lighting;
pub mod model;
pub mod model_file;
pub mod model_part;
pub mod model_pool;
pub mod model_verts;
pub(crate) mod models_of_hands;
pub mod motion_file;
pub mod occ_raster;
pub mod options;
pub mod scene;
pub mod sector;
pub mod outdoors;
pub mod painter;
pub mod particle_library;
pub mod particle_model;
pub mod passes;
pub mod picture_list;
pub mod picture_size;
pub mod rays;
pub(crate) mod renderer;
pub mod resources;
pub mod seen;
pub mod screenshot;
pub mod settings;
pub mod shader_code;
pub mod shader_compile;
pub mod loading;
pub mod made_pictures;
pub mod shader_make;
pub mod shaders;
mod shared;
pub mod skeleton;
pub mod skin;
pub mod skin_draw;
pub mod states;
pub mod target;
pub mod targets;
pub mod texture;
pub mod texture_budget;
pub mod texture_files;
pub mod texture_upkeep;
pub mod textures;
pub mod textures_ahead;
pub mod thing_lists;
pub mod upscaler;
pub mod values;
pub mod wallmark;

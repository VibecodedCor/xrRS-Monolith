//! The rain: a shadow map from above says where it falls.

use super::volume::{self, Volume};
use super::{Host, Now, Painter, Scope, RAIN_LIST, SHARED_MAP};
use crate::graphics::lighting::{self, Wet};
use crate::math::{Matrix, Vec3, EPS_L};

/// `XrRsRainMap`: from when it is placed until it is drawn
#[repr(C)]
pub struct RainMap {
    pub(in crate::graphics) volume: Volume,
}
/// `XrRsFrameRain`: the weather and the settings, as they are now
#[repr(C)]
pub struct Rain {
    pub(in crate::graphics) camera: Vec3,
    pub(in crate::graphics) camera_direction: Vec3,
    /// From top to bottom, in degrees
    pub(in crate::graphics) fov: f32,
    pub(in crate::graphics) aspect: f32,
    pub(in crate::graphics) near_plane: f32,
    pub(in crate::graphics) density: f32,
    /// How wet the ground is
    pub(in crate::graphics) wetness: f32,
    /// Where wet ground begins to fade, and where it ends
    pub(in crate::graphics) near: f32,
    pub(in crate::graphics) far: f32,
    /// How much of the map is used
    pub(in crate::graphics) pixels: i32,
}
const _: () = assert!(size_of::<Rain>() == 56 && size_of::<RainMap>() == 320);

/// Straight down
const FALLS: Vec3 = Vec3::new(0.0, -1.0, 0.0);
/// How high above the camera it comes from
const HEIGHT: f32 = 10_000.0;

/// False if it does not rain
pub(super) fn place(now: &Now, map: &mut RainMap, rain: &Rain) -> bool {
    let strength = if now.gloss.is_new() { rain.wetness } else { rain.density };
    if strength < EPS_L {
        return false;
    }
    let at = volume::Rain {
        view: *now.view,
        camera: rain.camera,
        camera_dir: rain.camera_direction,
        direction: FALLS,
        position: Vec3::new(rain.camera.x, rain.camera.y + HEIGHT, rain.camera.z),
        fov: rain.fov,
        aspect: rain.aspect,
        near: rain.near_plane,
        far: rain.far,
        used: rain.pixels as f32,
        texel_offset: 0.5 / now.map_size as f32,
    };
    map.volume = volume::rain(&at);
    true
}

pub(super) fn draw(host: &Host, p: &Painter, map: &RainMap, rain: &Rain) {
    let combine = &map.volume.xform;
    p.scope(Scope::render_rain, || {
        if (host.find)(RAIN_LIST) != 0 {
            host.begin_map(p, SHARED_MAP, Some(rain.pixels as u32));
            (host.see_from)(&Matrix::IDENTITY, combine);
            (host.draw)(RAIN_LIST, 0);
        }
        (host.see_from_camera)();
        let wet = Wet { combine, camera: rain.camera, camera_direction: rain.camera_direction, direction: FALLS, density: rain.density, near: rain.near, far: rain.far, pixels: rain.pixels };
        lighting::draw_wet(p, &wet);
    });
}

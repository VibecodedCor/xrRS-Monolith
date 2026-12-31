//! How large the shadow map of a lamp is, and where it goes in the picture that all lamps share. Ported from `light.cpp`,
//! `lights_render.cpp` and `SMAP_Allocator.h`.

use super::lamps::Lamps;
use crate::graphics::lamp::{Lamp, LARGEST_MAP as MOST};
use crate::math::crt::powf;
use crate::math::scalar::{clamp, deg2rad, i_ceil, i_floor};

/// `SMAP_adapt_*`: the least pixels along a side, and those of a lamp of 8 metres that fills the screen
const LEAST: u32 = 768;
const USUAL: u32 = 768;

/// `optimize_smap_size`
pub(super) fn wanted_size(lamp: &Lamp, set: &Lamps) -> u32 {
    let distance = set.camera.distance_to_sqr(lamp.bounds.p);
    let radius = lamp.bounds.r * lamp.bounds.r;
    // How much of the screen it fills, how much it faces the camera, how far and how wide it shines
    let screen = if distance < radius { 1.0 } else { clamp(lamp.range * lamp.range / (1.0 + (distance - radius)), 0.0, 1.0) };
    let facing = 1.0 - 0.5 * set.camera_direction.dot(lamp.direction);
    let reach = lamp.range / 8.0;
    let wide = lamp.cone / deg2rad(90.0);
    let factor = set.quality * powf(screen, 0.5) * powf(facing, 0.25) * powf(reach, 0.25) * powf(wide, 0.5);
    // A negative number counts as very large, as in the C++.
    let size = (i_floor(factor * USUAL as f32) as u32).max(LEAST).min(MOST);
    // Small changes are not worth it.
    let before = lamp.map.size;
    if (size as i32).wrapping_sub(before as i32).wrapping_abs() >= i_ceil(size as f32 * 0.01) {
        size
    } else {
        before
    }
}

/// Squares in one square picture. A new one goes to the right of or below another, at the first such corner where it fits.
#[derive(Default)]
struct Picture {
    size: i32,
    /// First and last pixel
    used: Vec<[i32; 4]>,
    corners: Vec<(i32, i32)>,
}
impl Picture {
    fn push(&mut self, size: u32) -> Option<(i32, i32)> {
        let square = |(x, y): (i32, i32)| {
            let last = size.wrapping_sub(1) as i32;
            [x, y, x.wrapping_add(last), y.wrapping_add(last)]
        };
        let at = if self.used.is_empty() {
            (0, 0)
        } else {
            let found = self.corners.iter().position(|&corner| {
                let [x0, y0, x1, y1] = square(corner);
                x1 < self.size && y1 < self.size && !self.used.iter().any(|u| u[2] >= x0 && u[3] >= y0 && u[0] <= x1 && u[1] <= y1)
            })?;
            self.corners.remove(found)
        };
        let [x0, y0, x1, y1] = square(at);
        self.used.push([x0, y0, x1, y1]);
        for (x, y) in [(x1.wrapping_add(1), y0), (x0, y1.wrapping_add(1))] {
            if x < self.size && y < self.size {
                self.corners.push((x, y));
            }
        }
        Some(at)
    }
}

/// Gives every lamp its place, the largest first, and says which filling of the picture it is in. As many fillings as it takes. The
/// result is back to front, because lamps are then taken from the end.
///
/// # Safety
/// They are living lamps, each only once.
pub(super) unsafe fn pack(mut lamps: Vec<*mut Lamp>, size: u32) -> Vec<*mut Lamp> {
    lamps.sort_by_key(|&lamp| core::cmp::Reverse((*lamp).map.size));
    let mut placed = Vec::with_capacity(lamps.len());
    let mut picture = Picture { size: size as i32, ..Picture::default() };
    let mut filling = 0u16;
    while !lamps.is_empty() {
        picture.used.clear();
        picture.corners.clear();
        lamps.retain(|&lamp| {
            let map = &mut (*lamp).map;
            let Some((x, y)) = picture.push(map.size) else { return true };
            (map.x, map.y) = (x as u32, y as u32);
            (*lamp).seen.map = filling;
            placed.push(lamp);
            false
        });
        filling = filling.wrapping_add(1);
    }
    placed.reverse();
    placed
}

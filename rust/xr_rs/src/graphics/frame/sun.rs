//! The sun: three shadow maps from the camera outwards, each drawn and then used at once.

use super::volume::{self, Ray, Volume};
use super::{Host, LightKept, MoreTarget, Now, Painter, Scope, State, ALL_COLORS, SEEN_THROUGH, SHARED_MAP, SOLID};
use crate::graphics::lighting::{self, SunPart};
use crate::math::{Matrix, Vec3};

pub(in crate::graphics) const MAPS: usize = 3;

/// `XrRsSunMap`: from one picture to the next
#[repr(C)]
pub struct SunMap {
    pub(in crate::graphics) volume: Volume,
    /// Of the map as it was drawn last
    pub(in crate::graphics) drawn: Matrix,
    /// The last picture that it is kept for
    pub(in crate::graphics) kept_until: u32,
    /// It is drawn in this picture.
    pub(in crate::graphics) draw: u32,
}
const _: () = assert!(size_of::<SunMap>() == 392);

/// `XrRsFrameSun`: the sun and the settings, as they are now
#[repr(C)]
pub struct Sun<'a> {
    pub(in crate::graphics) project: &'a Matrix,
    pub(in crate::graphics) camera: Vec3,
    pub(in crate::graphics) camera_direction: Vec3,
    pub(in crate::graphics) position: Vec3,
    pub(in crate::graphics) direction: Vec3,
    pub(in crate::graphics) color: Vec3,
    /// `ps_ssfx_shadow_cascades`: how wide the maps are, in metres
    pub(in crate::graphics) sizes: Vec3,
    /// `ps_ssfx_sun_delay`: how many pictures the maps are kept for
    pub(in crate::graphics) delays: Vec3,
    /// Of the maps
    pub(in crate::graphics) pixels: [u32; MAPS],
    /// There is grass that throws shadows; in so many of the maps, and how far it is seen
    pub(in crate::graphics) grass: u32,
    pub(in crate::graphics) grass_maps: f32,
    pub(in crate::graphics) grass_distance: f32,
    pub(in crate::graphics) grass_part: f32,
    /// `need_to_render_sunshafts`: the last map starts at the eye.
    pub(in crate::graphics) shafts: u32,
    /// For the depths in the first map and in the others
    pub(in crate::graphics) range_near: f32,
    pub(in crate::graphics) range: f32,
    pub(in crate::graphics) moved: f32,
    pub(in crate::graphics) far: f32,
    pub(in crate::graphics) minmax: u32,
    pub(in crate::graphics) depth_test: u32,
    /// The light is seen in the air.
    pub(in crate::graphics) beams: u32,
    pub(in crate::graphics) wind_direction: f32,
    pub(in crate::graphics) wind_speed: f32,
    pub(in crate::graphics) time: f32,
    /// Bits of the maps that throw no shadow, as rays have found it
    pub(in crate::graphics) by_rays: u32,
}
const _: () = assert!(size_of::<Sun>() == 168);

fn each(v: Vec3) -> [f32; MAPS] {
    [v.x, v.y, v.z]
}

/// Where the maps are, and which of them are drawn again. All of them before the first one is drawn: each starts where the one
/// before it ends.
pub(super) fn place(now: &Now, maps: &mut [SunMap; MAPS], sun: &Sun) {
    // The edges of the view, from where the next map starts
    let mut rays = [Ray::default(); 4];
    for (i, map) in maps.iter_mut().enumerate() {
        let at = volume::Cascade {
            project: *sun.project,
            view: *now.view,
            camera: sun.camera,
            camera_dir: sun.camera_direction,
            sun_direction: sun.direction,
            sun_position: sun.position,
            size: each(sun.sizes)[i],
            map_size: sun.pixels[i] as f32,
            first: (i == 0 || i == MAPS - 1 && sun.shafts != 0).into(),
        };
        map.volume = volume::cascade(&at, &mut rays);
        // Only Screen Space Shaders 24 have a map for each, so that one can be used again.
        let draw = now.sss_24 == 0 || now.frame > map.kept_until;
        if now.sss_24 != 0 && draw {
            map.kept_until = (now.frame as f32 + each(sun.delays)[i]) as u32;
        }
        if draw {
            map.drawn = map.volume.xform;
        }
        map.draw = draw.into();
    }
}

pub(super) fn draw(host: &Host, p: &Painter, kept: &mut LightKept, maps: &[SunMap; MAPS], sun: &Sun) {
    for (i, map) in maps.iter().enumerate() {
        if map.draw != 0 {
            draw_map(host, p, map, i, sun);
        }
        p.accumulate(kept);
        if sun.minmax != 0 {
            p.scope(Scope::SE_SUN_NEAR_MINMAX_GENERATE, || (host.minmax)(i as u32));
        }
        let part = SunPart {
            map: &map.drawn,
            part: &map.volume.xform,
            part_before: &maps[i.saturating_sub(1)].volume.xform,
            number: i as u32,
            direction: sun.direction,
            color: sun.color,
            range: if i == 0 { sun.range_near } else { sun.range },
            bias: each(sun.sizes)[i] * -0.000_002_5,
            moved: sun.moved,
            far: sun.far,
            map_size: sun.pixels[i],
            minmax: sun.minmax != 0,
            depth_test: sun.depth_test != 0,
            shafts: sun.beams != 0,
            by_rays: sun.by_rays >> i & 1 != 0,
            wind_direction: sun.wind_direction,
            wind_speed: sun.wind_speed,
            time: sun.time,
        };
        p.scope(Scope::SE_SUN_LIGHT, || lighting::draw_sun(p, kept, &part));
    }
    p.next_marker(kept);
}

const OWN_MAPS: [MoreTarget; MAPS] = [MoreTarget::SunShadows0, MoreTarget::SunShadows1, MoreTarget::SunShadows2];
fn draw_map(host: &Host, p: &Painter, map: &SunMap, number: usize, sun: &Sun) {
    let list = number as u32;
    let found = (host.find)(list);
    p.scope(Scope::SE_SUN_SMAP, || {
        host.begin_map(p, if p.now.sss_24 != 0 { OWN_MAPS[number] } else { SHARED_MAP }, None);
        // Also a map without anything in it is emptied, or it would keep the shadows of before.
        if found & (SOLID | SEEN_THROUGH) == 0 {
            return;
        }
        (host.see_from)(&Matrix::IDENTITY, &map.drawn);
        (host.draw)(list, 0);
        if sun.grass != 0 && (number as f32) < sun.grass_maps {
            p.scope(Scope::SE_SUN_SMAP_GRASS, || (host.draw_grass)(sun.grass_distance * sun.grass_distance * sun.grass_part));
        }
        if found & SEEN_THROUGH != 0 {
            p.state(State::Colors, ALL_COLORS);
            p.whole_view();
            (host.draw)(list, 1);
            (host.draw_sorted)(list);
        }
    });
}

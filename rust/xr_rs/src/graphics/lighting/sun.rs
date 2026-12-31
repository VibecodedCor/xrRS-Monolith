//! The sun: three parts of what is seen, each with its own shadow map, from the camera outwards.

use super::host::LightShader;
use super::numbers::{self, color, into_picture, mask_rect, SunNumbers};
use super::{canvas, Kept, Painter, State, Stencil, Target};
use crate::math::{Matrix, Vec3, Vec4};

/// The sun, for one part of what is seen
pub struct SunPart<'a> {
    /// From the world to the shadow map
    pub map: &'a Matrix,
    /// The part, and the one before it
    pub part: &'a Matrix,
    pub part_before: &'a Matrix,
    /// 0 is near, 2 the last
    pub number: u32,
    pub direction: Vec3,
    pub color: Vec3,
    /// For the depths in the map
    pub range: f32,
    pub bias: f32,
    /// How far the shadows of the last part are moved along the light
    pub moved: f32,
    /// Where the last part ends, in metres
    pub far: f32,
    /// How wide the map is
    pub map_size: u32,
    /// The smallest and largest depths of the map are known.
    pub minmax: bool,
    /// `R2FLAGEXT_SUN_ZCULLING`
    pub depth_test: bool,
    /// The light is seen in the air.
    pub shafts: bool,
    /// Rays have found the shadows: the map throws none.
    pub by_rays: bool,
    pub wind_direction: f32,
    pub wind_speed: f32,
    /// Of this picture
    pub time: f32,
}

/// `SE_MASK_DIRECT`
const MASK: u32 = 2;
/// `SE_SUN_NEAR_MINMAX`
const NEAR_MINMAX: u32 = 4;

/// Of a box
#[rustfmt::skip]
const FACES: [[u16; 3]; 12] = [
    [3, 2, 1], [3, 1, 0], [7, 6, 5], [5, 6, 4], [3, 5, 2], [4, 2, 5], [1, 6, 7], [7, 0, 1],
    [5, 3, 0], [7, 5, 0], [1, 4, 6], [2, 4, 1],
];

pub fn draw(p: &Painter, kept: &mut Kept, sun: &SunPart) {
    let (near, last) = (sun.number == 0, sun.number == 2);
    p.accumulate(kept);
    let light = color(p.now, sun.color, sun.direction, Default::default(), 1.0);
    let marker = kept.marker;

    // What faces the sun, once for all parts
    if near {
        p.vertices(&mask_rect(p.now.screen));
        let against = numbers::against_sun(light.direction, light.color);
        let (value, mask, write) = if p.msaa() { (canvas::EQUAL, 0x81, 0x7F) } else { (canvas::LESS_EQUAL, 1, 0xFF) };
        p.draw_all(
            LightShader::Mask,
            None,
            MASK,
            || {
                p.vector(c"Ldynamic_dir", &against.with_w(0.0));
            },
            |edges| {
                if edges != 0 {
                    p.state(State::Cull, canvas::CULL_NONE);
                }
                p.stencil(Stencil::write(1, value, marker | edges, mask, write));
                p.draw::<canvas::Corner>();
            },
        );
    }

    let SunNumbers { shadow, clouds, corners, across } = numbers::sun(p.now, sun, light.direction, &mut kept.clouds);
    // With a depth of 0 all is in front of what is in the map. The rest of the numbers has other uses in shaders of mods.
    let mut in_light = shadow;
    if sun.by_rays {
        (in_light.i.z, in_light.j.z, in_light.k.z, in_light.c.z) = (0.0, 0.0, 0.0, 0.0);
    }
    let picture = into_picture(&p.world(&Matrix::IDENTITY));
    (p.host.set_box)(p.host.canvas.to, &corners, &FACES);

    // What a part has lit is not lit again: its marks are taken away. The last one leaves them.
    let (depth, write, pass) = match sun.number {
        0 | 1 => (canvas::GREATER_EQUAL, 0xFE, canvas::ZERO),
        _ => (if sun.depth_test { canvas::LESS } else { canvas::ALWAYS }, 0, canvas::KEEP),
    };
    let compare = if p.msaa() { canvas::EQUAL } else { canvas::LESS_EQUAL };
    let element = if near && sun.minmax { NEAR_MINMAX } else { sun.number };
    p.draw_all(
        LightShader::Sun,
        None,
        element,
        || {
            p.set_matrix(c"m_texgen", &picture);
            p.vector(c"Ldynamic_dir", &light.direction.with_w(0.0));
            p.vector(c"Ldynamic_color", &light.color.with_w(light.gloss));
            p.set_matrix(c"m_shadow", &in_light);
            p.set_matrix(c"m_sunmask", &clouds);
            if p.now.sss_24 != 0 {
                p.number(c"m_SMAP_res", sun.map_size as f32, 0.0, 0.0, 0.0);
            }
            p.number(c"m_cascade_id", (sun.number + 1) as f32, 0.0, 0.0, 0.0);
            if last {
                p.vector(c"view_shadow_proj", &across);
            }
        },
        |edges| {
            p.state(State::DepthFunc, depth);
            p.stencil(Stencil::then(compare, marker | edges, 0xFF, write, pass));
            if edges != 0 {
                p.state(State::Cull, canvas::CULL_NONE);
            }
            (p.host.draw_box)(p.host.canvas.to);
        },
    );
    if p.msaa() {
        p.stencil(Stencil::only(1, canvas::LESS_EQUAL, marker, 0xFF));
    }

    if last && sun.shafts {
        p.scope(canvas::Scope::accum_direct_volumetric, || {
            p.into_beams(kept);
            let shader = if sun.minmax { LightShader::SunShaftsMinmax } else { LightShader::SunShafts };
            (p.host.give_map)(p.host.canvas.to, shader);
            p.element(shader, None, -1, 0);
            p.state(State::Cull, canvas::CULL_CCW);
            p.vector(c"Ldynamic_color", &light.color.with_w(0.0));
            p.set_matrix(c"m_shadow", &shadow);
            p.set_matrix(c"m_texgen", &picture);
            p.vector(c"volume_range", &Vec4::new(0.0, sun.far, 0.0, 0.0));
            p.state(State::DepthFunc, canvas::ALWAYS);
            (p.host.draw_box)(p.host.canvas.to);
        });
    }
}
impl Painter<'_> {
    /// The picture for light in the air
    pub(super) fn into_beams(&self, kept: &mut Kept) {
        if self.now.sss_beams != 0 {
            self.targets([Target::Generic2, Target::None, Target::None], canvas::Depth::None);
        } else {
            self.into(Target::Generic2);
        }
        if kept.beams == 0 {
            kept.beams = 1;
            self.clear(Target::Generic2);
        }
    }
}

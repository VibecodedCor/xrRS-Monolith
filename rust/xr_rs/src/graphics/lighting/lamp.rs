//! What lamps light

use super::host::{Kind, LightShader};
use super::numbers::{color, into_noise, into_picture, into_picture_half, mask_rect, reaches_camera, shadow, LightColor};
use super::{canvas, Corner, Kept, Lamp, Painter, State, Stencil};
use crate::math::{Matrix, Sphere, Vec3};

/// `SE_MASK_*`
const MASK_SPOT: u32 = 0;
const MASK_POINT: u32 = 1;
/// `SE_L_UNSHADOWED`, `_NORMAL`, `_FULLSIZE` and `_TRANSLUENT`
const UNSHADOWED: u32 = 1;
const NORMAL: u32 = 2;
const WHOLE_MAP: u32 = 3;
const TRANSLUCENT: u32 = 4;

fn element(lamp: &Lamp, map_size: u32) -> u32 {
    match lamp {
        _ if !lamp.shadow => UNSHADOWED,
        _ if lamp.map.translucent => TRANSLUCENT,
        _ if lamp.map.size == map_size => WHOLE_MAP,
        _ => NORMAL,
    }
}

impl Painter<'_> {
    /// Marks what is inside the body of a lamp: first what is in front of its far side, then takes away what is in front of its near side.
    fn mark(&self, lamp: &Lamp, marker: u32, mask: u32) {
        let bits = if self.msaa() { 0x7F } else { 0xFF };
        self.element(LightShader::Mask, None, -1, mask);
        self.state(State::Cull, canvas::CULL_CW);
        self.stencil(Stencil::mark_behind(canvas::LESS_EQUAL, marker, 1, bits));
        self.draw_volume(lamp.kind);
        self.state(State::Cull, canvas::CULL_CCW);
        self.stencil(Stencil::mark_behind(canvas::LESS_EQUAL, 1, bits, bits));
        self.draw_volume(lamp.kind);
    }
    fn set_light(&self, light: &LightColor) {
        self.vector(c"Ldynamic_pos", &light.position.with_w(light.falloff));
        self.vector(c"Ldynamic_color", &light.color.with_w(light.gloss));
    }
    fn set_small_shadow(&self, lamp: &Lamp) {
        self.whole_number(c"sss_id", if self.now.second == 0 { lamp.mark.slot.into() } else { -1 });
    }
    /// The way into the shadow map, and into the picture that the lamp throws
    pub(super) fn set_maps(&self, shadow: &Matrix, picture: &Matrix) {
        self.set_matrix(c"m_shadow", shadow);
        let [i, j, k, c] = picture.rows();
        for row in 0..2 {
            self.row(c"m_lmap", row as u32, &[i[row], j[row], k[row], c[row]].into());
        }
    }
}

pub fn point(p: &Painter, kept: &mut Kept, lamp: &Lamp) {
    p.accumulate(kept);
    let marker = kept.marker;
    let picture = into_picture(&p.world(&lamp.place));
    p.mark(lamp, marker, MASK_POINT);

    let light = color(p.now, lamp.color, lamp.direction, lamp.position, lamp.range * 0.95);
    p.draw_all(
        LightShader::Point,
        Some(lamp),
        element(lamp, p.now.map_size),
        || {
            p.set_light(&light);
            p.set_matrix(c"m_texgen", &picture);
            p.set_small_shadow(lamp);
        },
        |edges| {
            p.stencil(Stencil::only(1, canvas::EQUAL, marker | edges, 0xFF));
            p.state(State::Cull, canvas::CULL_CW);
            p.draw_volume(lamp.kind);
        },
    );
    if p.msaa() {
        p.stencil(Stencil::only(1, canvas::EQUAL, marker, 0xFF));
    }
    p.next_marker(kept);
}

pub fn cone(p: &Painter, kept: &mut Kept, lamp: &Lamp) {
    p.accumulate(kept);
    let marker = kept.marker;
    let full = p.world(&lamp.place);
    p.mark(lamp, marker, MASK_SPOT);

    let maps = shadow(p.now, lamp, false);
    let light = color(p.now, lamp.color.mul(lamp.fade), lamp.direction, lamp.position, lamp.range * 0.95);
    let element = element(lamp, p.now.map_size);
    let compare = if p.msaa() { canvas::EQUAL } else { canvas::LESS_EQUAL };
    p.draw_all(
        if lamp.kind == Kind::Side { LightShader::Point } else { LightShader::Spot },
        Some(lamp),
        element,
        || {
            p.set_light(&light);
            p.set_matrix(c"m_texgen", &into_picture(&full));
            p.set_matrix(c"m_texgen_J", &into_noise(p.now.screen, &full));
            p.set_maps(if element == UNSHADOWED { &maps.picture } else { &maps.shadow }, &maps.picture);
            p.set_small_shadow(lamp);
        },
        |edges| {
            p.stencil(Stencil::only(1, compare, marker | edges, 0xFF));
            p.state(State::Cull, canvas::CULL_CW);
            p.draw_volume(lamp.kind);
        },
    );
    if p.msaa() {
        p.stencil(Stencil::only(1, canvas::LESS_EQUAL, marker, 0xFF));
    }
    p.next_marker(kept);
}

/// Light that comes back from a wall
pub struct Mirror {
    pub place: Matrix,
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub range: f32,
}
/// Without marks: all that is seen gets it
pub fn mirror(p: &Painter, kept: &mut Kept, lamp: &Mirror) {
    p.accumulate(kept);
    let picture = into_picture_half(p.now.screen, &p.world(&lamp.place));
    let light = color(p.now, lamp.color, lamp.direction, lamp.position, lamp.range);
    let (compare, mask) = if p.msaa() { (canvas::EQUAL, 0x81) } else { (canvas::LESS_EQUAL, 0xFF) };
    let seen = if reaches_camera(p.now.full, &Sphere::new(lamp.position, lamp.range)) { canvas::CULL_CW } else { canvas::CULL_CCW };
    p.draw_all(
        LightShader::Mirror,
        None,
        0,
        || {
            p.set_light(&light);
            p.vector(c"direction", &light.direction.with_w(0.0));
            p.set_matrix(c"m_texgen", &picture);
        },
        |edges| {
            p.stencil(Stencil::only(1, compare, 1 | edges, mask));
            // The first drawing has the sides that its shader says.
            if edges != 0 {
                p.state(State::Cull, seen);
            }
            p.draw_volume(Kind::Reflected);
        },
    );
    if p.msaa() {
        p.stencil(Stencil::only(1, canvas::LESS_EQUAL, 1, 0xFF));
    }
}

/// What is seen through in the shadow map of a lamp colors its light: begins with the picture that the lamp throws.
/// The six sides of a lamp have none.
pub fn tint(p: &Painter, lamp: &Lamp) {
    p.state(State::Colors, canvas::ALL_COLORS);
    if lamp.kind != Kind::Side {
        p.element(LightShader::Spot, Some(lamp), -1, 0);
        p.vertices(&mask_rect([lamp.map.size; 2]));
        p.draw::<Corner>();
    }
}

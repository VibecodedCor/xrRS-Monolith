//! The numbers that shaders get for a light. All in the order of the C++, so that every bit is the same.

use super::canvas::{Corner, WHITE};
use super::host::{Kind, Now};
use super::{Lamp, LampMap};
use super::SunPart;
use crate::frustum::{Frustum, P_BOTTOM, P_FAR, P_LEFT, P_NEAR, P_RIGHT, P_TOP};
use crate::graphics::light_draw::{into_map, Color};
use crate::math::scalar::{clamp, trunc};
use crate::math::{Matrix, Plane, Sphere, Vec2, Vec3, Vec4, EPS, EPS_S};

pub use crate::graphics::light_draw::Color as LightColor;

/// `TEX_jitter`: how wide the picture with noise is
const NOISE: f32 = 64.0;

/// From a corner to the picture
pub fn into_picture(full: &Matrix) -> Matrix {
    into_map(1.0, 0.0, 0.0, 0.0, 1.0, 0.0).mul(full)
}
/// The same half a pixel further
pub fn into_picture_half([w, h]: [u32; 2], full: &Matrix) -> Matrix {
    let mut m = into_map(1.0, 0.0, 0.0, 0.0, 1.0, 0.0);
    m.c.x = 0.5 + 0.5 / w as f32;
    m.c.y = 0.5 + 0.5 / h as f32;
    m.mul(full)
}
/// From a corner to the noise, which is repeated over the picture
pub fn into_noise([w, h]: [u32; 2], full: &Matrix) -> Matrix {
    Matrix::scale(Vec3::new(w as f32 / NOISE, h as f32 / NOISE, 1.0)).mul(&into_picture(full))
}
/// All of the picture, in pixels
pub fn mask_rect(screen: [u32; 2]) -> [Corner; 4] {
    let [w, h] = screen.map(|x| x as f32);
    super::canvas::corners(|right, below| {
        let at = |far: f32, size: f32| if far != 0.0 { (size + EPS, (size + 0.5) / size) } else { (EPS, 0.5 / size) };
        let ((x, u), (y, v)) = (at(right, w), at(below, h));
        Corner { p: Vec4::new(x, y, EPS_S, 1.0), color: WHITE, uv: Vec2::new(u, v) }
    })
}

pub fn color(now: &Now, color: Vec3, direction: Vec3, position: Vec3, range: f32) -> Color {
    Color::new(now.view, &now.gloss, color, direction, position, range)
}

pub struct Shadow {
    pub shadow: Matrix,
    /// The same as if the lamp had the map for itself: for the picture that it throws
    pub picture: Matrix,
}
/// `in_world`: the shader has places in the world, not in front of the camera.
pub fn shadow(now: &Now, lamp: &Lamp, in_world: bool) -> Shadow {
    let map_size = now.map_size as f32;
    let half = 0.5 / map_size;
    let part = |pixels: u32| pixels as f32 / map_size;
    let place = if in_world { lamp.map.view } else { lamp.map.view.mul(now.camera_to_world) };
    let through = |m: Matrix| m.mul(&lamp.map.project).mul(&place);
    let LampMap { size, x, y, .. } = &lamp.map;
    Shadow {
        // One pixel is left free at each side.
        shadow: through(into_map(part(size.wrapping_sub(2)), part(x.wrapping_add(1)), part(y.wrapping_add(1)), half, now.map_range, now.map_bias)),
        picture: through(into_map(1.0, 0.0, 0.0, half, now.map_range, now.map_bias)),
    }
}

/// Whether a light reaches the plane in front of the camera
pub fn reaches_camera(m: &Matrix, s: &Sphere) -> bool {
    let n = Vec3::new(-(m.iw + m.i.z), -(m.jw + m.j.z), -(m.kw + m.k.z));
    let by = -1.0 / (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
    Plane::new(n.mul(by), -(m.cw + m.c.z) * by).classify(s.p) - s.r <= 0.0
}

/// A beam that is drawn in slices
pub struct Beam {
    /// Of the light, for points of the picture
    pub planes: [Vec4; 6],
    pub min: Vec3,
    pub max: Vec3,
    pub color: Vec3,
    pub slices: u32,
}
const SLICES: f32 = super::SLICES as f32;
/// Of the player, or one side of a lamp that shines everywhere
const WEAK: f32 = 0.2;

pub fn beam(now: &Now, a: &Lamp) -> Beam {
    let mut frustum = Frustum::default();
    frustum.create_from_matrix(&a.map.project.mul(&a.map.view), P_LEFT | P_RIGHT | P_TOP | P_BOTTOM | P_FAR | P_NEAR);
    let mut sides = [Plane::default(); 6];
    for (to, from) in sides.iter_mut().zip(frustum.planes()) {
        *to = from.plane;
    }
    // Far and near: the beam ends before the light does.
    sides[4].d -= (sides[4].d + sides[5].d) * (1.0 - a.beam_length);
    let to_picture = now.picture_to_world.transpose();
    let planes = sides.map(|p| to_picture.transform_4(p.n.with_w(p.d)).mul(-1.0));

    let radius = Vec3::splat(a.bounds.r * a.beam_length);
    let middle = now.view.transform(a.bounds.p.sub(a.position).mul(a.beam_length).add(a.position));
    let (min, mut max) = (middle.sub(radius), middle.add(radius));

    let color = a.color.mul(a.beam_length);
    let (slices, quality, color) = if now.beams.x > 0.0 {
        let wanted = now.beams.z;
        let slices = trunc(24.0 * wanted);
        let weaker = if a.kind == Kind::Side || a.player { WEAK } else { 1.0 };
        (slices, slices as f32 / 120.0, color.mul(a.beam_strength * weaker).mul(1.0 / wanted))
    } else {
        let slices = trunc(SLICES * a.beam_quality).max(10);
        let quality = slices as f32 / SLICES;
        (slices, quality, color.mul(a.beam_strength).mul(1.0 / quality))
    };
    // Fewer slices reach further, so that they stay as far apart.
    max.z = min.z + (max.z - min.z) / quality;
    Beam { planes, min, max, color: color.mul(a.fade), slices: slices as u32 }
}

/// A beam that is drawn as a whole
pub struct WholeBeam {
    pub color: Vec3,
    pub direction: Vec3,
    pub falloff: f32,
    pub cone: f32,
}
pub fn beam_whole(a: &Lamp) -> WholeBeam {
    let range = a.beam_length * a.range * 0.95;
    WholeBeam {
        // A third, to be about as bright as the beams with slices
        color: a.color.mul(a.beam_strength).mul(a.beam_length).mul(a.fade).mul(0.33),
        direction: a.direction.normalize(),
        falloff: 1.0 / (range * range),
        cone: -(a.cone as f64 * 0.5).cos() as f32,
    }
}

pub struct SunNumbers {
    pub shadow: Matrix,
    pub clouds: Matrix,
    /// Of the box around what is drawn
    pub corners: [Vec4; 8],
    /// Where the view goes in the shadow map
    pub across: Vec4,
}
/// Of the far part of the view. The far side comes later in the order of the triangles.
const CORNERS: [[f32; 3]; 8] =
    [[-1.0, -1.0, 0.7], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [-1.0, 1.0, 0.7], [1.0, 1.0, 1.0], [1.0, 1.0, 0.7], [1.0, -1.0, 1.0], [1.0, -1.0, 0.7]];

/// `direction`: in front of the camera. `moved`: how far the wind has moved the clouds, a little more each time.
pub fn sun(now: &Now, a: &SunPart, direction: Vec3, moved: &mut f32) -> SunNumbers {
    let last = a.number == 2;
    let mut shadow = into_map(1.0, 0.0, 0.0, 0.0, a.range, a.bias).mul(a.map).mul(now.camera_to_world);
    if last {
        shadow = shadow.mul(&Matrix::translate(direction.mul(a.moved)));
    }

    let speed = clamp(a.wind_speed * 0.001, 0.1, 1.0);
    *moved -= 0.005 * speed * a.time;
    let wind = Vec3::from_hp(-a.wind_direction, 0.0);
    let light = Matrix::camera_dir(Vec3::ZERO, a.direction, wind);
    let along = light.transform_dir(wind).normalize();
    let small = Matrix::scale(Vec3::new(0.002, 0.002, 1.0)).mul(&light.mul(now.camera_to_world));

    let back = if last { a.part_before } else { a.part }.invert();
    let across = shadow.transform_dir(Vec3::new(0.0, 0.0, 1.0));
    SunNumbers {
        shadow,
        clouds: Matrix::translate(along.mul(*moved)).mul(&small),
        corners: CORNERS.map(|c| back.transform(c.into()).with_w(1.0)),
        across: Vec4::new(across.x, across.y, 0.0, 0.0).normalize(),
    }
}
/// Against the light, as long as the sun is bright: only what faces it is marked.
pub fn against_sun(direction: Vec3, color: Vec3) -> Vec3 {
    let bright = 0.3 * color.x + 0.48 * color.y + 0.22 * color.z;
    direction.normalize().mul(-(bright + EPS).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_and_far_lights() {
        let m = Matrix::projection(1.0, 1.0, 0.2, 100.0);
        let at = |z: f32| Sphere { p: Vec3::new(0.0, 0.0, z), r: 1.0 };
        assert!(reaches_camera(&m, &at(0.5)) && !reaches_camera(&m, &at(3.0)));
    }
}

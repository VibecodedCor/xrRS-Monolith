//! The numbers of the steps that work on the whole picture: brightness, bloom, the colors of the weather,
//! noise and double sight, and where the corners of what is drawn lie in the picture.
//! Ported from the `r4_rendertarget_phase_*.cpp` and `rendertarget_phase_*.cpp`, for `passes`.

use crate::math::scalar::{clamp, clamp_i, i_ceil, i_floor, max};
use crate::math::{crt, Matrix, Vec2, Vec3, Vec4, EPS, EPS_S};

/// The corners of what is drawn, always in this order: left below, left above, right below, right above.
/// `make` gets whether a corner is right and whether it is below.
fn corners<T>(make: impl Fn(bool, bool) -> T) -> [T; 4] {
    [make(false, true), make(false, false), make(true, true), make(true, false)]
}
/// On the screen, moved a bit so that no pixel is left out.
fn on_screen(size: Vec2, eps: f32, right: bool, below: bool) -> Vec4 {
    Vec4::new(if right { size.x + eps } else { eps }, if below { size.y + eps } else { eps }, eps, 1.0)
}
/// The middle of the first pixel, or of the one behind the last.
fn pixel(size: Vec2, right: bool, below: bool) -> Vec2 {
    let at = |far: bool, size: f32| if far { (size + 0.5) / size } else { 0.5 / size };
    Vec2::new(at(right, size.x), at(below, size.y))
}
fn next(far: bool, x: f32) -> f32 {
    if far { 1.0 + x } else { x }
}

/// Four places in a picture for each corner.
#[repr(C)]
pub struct Four {
    p: Vec4,
    uv: [Vec2; 4],
}
/// Two places in each, xy and wz.
#[repr(C)]
pub struct Eight {
    p: Vec4,
    uv: [Vec4; 8],
}
/// The place, its neighbours across the corners, and those at the sides.
#[repr(C)]
pub struct Around {
    p: Vec4,
    middle: Vec2,
    across: [Vec2; 4],
    beside: [Vec4; 2],
}
#[repr(C)]
pub struct One {
    p: Vec4,
    uv: Vec2,
}

/// From a picture of `width` x `height` to a smaller one
pub(super) fn bloom_corners(width: f32, height: f32, to_width: f32, to_height: f32) -> [Four; 4] {
    let one = Vec2::new((1.0 / width) * (width / 2.0 / to_width), (1.0 / height) * (height / 2.0 / to_height));
    four(Vec2::new(to_width, to_height), EPS, Vec2::new(0.5 / width, 0.5 / height), one)
}
/// Four pixels of the bloom for one of 64 x 64
pub(super) fn brightness_corners(width: f32, height: f32) -> [Four; 4] {
    four(Vec2::new(64.0, 64.0), 0.0, Vec2::new(1.0 / width, 1.0 / height), Vec2::new(2.0 / width, 2.0 / height))
}
/// The fast blur
pub(super) fn blur_corners(width: f32, height: f32, strength: f32) -> [Four; 4] {
    let size = Vec2::new(width, height);
    let step = Vec2::new((1.0 / width) * strength, (1.0 / height) * strength);
    corners(|right, below| Four { p: on_screen(size, EPS, right, below), uv: across(pixel(size, right, below), step) })
}
/// The whole screen
pub(super) fn whole(width: f32, height: f32) -> [One; 4] {
    let size = Vec2::new(width, height);
    corners(|right, below| One { p: on_screen(size, EPS, right, below), uv: pixel(size, right, below) })
}
/// The whole screen, every pixel with those around it
pub(super) fn around(width: f32, height: f32) -> [Around; 4] {
    let size = Vec2::new(width, height);
    let step = Vec2::new(1.0 / width, 1.0 / height);
    corners(|right, below| {
        let p = pixel(size, right, below);
        Around {
            p: on_screen(size, EPS, right, below),
            middle: p,
            across: across(p, step),
            beside: [Vec4::new(p.x - step.x, p.y, p.y, p.x + step.x), Vec4::new(p.x, p.y - step.y, p.y + step.y, p.x)],
        }
    })
}
fn four(size: Vec2, eps: f32, half: Vec2, one: Vec2) -> [Four; 4] {
    let places = [half, Vec2::new(half.x + one.x, half.y), Vec2::new(half.x, half.y + one.y), half.add(one)];
    corners(|right, below| Four {
        p: on_screen(size, eps, right, below),
        uv: places.map(|a| Vec2::new(next(right, a.x), next(below, a.y))),
    })
}
/// The neighbours of a place across its corners
fn across(p: Vec2, d: Vec2) -> [Vec2; 4] {
    [p.sub(d), p.add(d), Vec2::new(p.x + d.x, p.y - d.y), Vec2::new(p.x - d.x, p.y + d.y)]
}
/// The better blur: the middle and 7 places at each side, all but the first between two pixels.
pub(super) fn blur_filter(size: Vec2, down: bool) -> [Eight; 4] {
    let half = Vec2::new(0.5 / size.x, 0.5 / size.y);
    let (first, one, two) = if down { (half.y, 1.0 / size.y, 2.0 / size.y) } else { (half.x, 1.0 / size.x, 2.0 / size.x) };
    let (mut back, mut on) = (first, first);
    let places: [Vec4; 8] = std::array::from_fn(|i| {
        match i {
            0 => {}
            1 if down => (back, on) = (back - one - first, first + one + on),
            1 => (back, on) = (back - one - first, on + one + first),
            _ => (back, on) = (back - two, on + two),
        }
        if down { Vec4::new(half.x, back, on, half.x) } else { Vec4::new(back, half.y, half.y, on) }
    });
    corners(|right, below| {
        let mut uv = places.map(|a| Vec4::new(next(right, a.x), next(below, a.y), next(below, a.z), next(right, a.w)));
        (uv[0].z, uv[0].w) = (0.0, 0.0);
        Eight { p: on_screen(size, EPS, right, below), uv }
    })
}
/// 16 places of a picture of `from` pixels for one of `to` pixels
pub(super) fn brightness_filter(to: f32, from: f32) -> [Eight; 4] {
    let place = |k: usize| Vec2::new((k * 2 + 1) as f32 % 8.0, (k / 4 * 2 + 1) as f32).div(from);
    corners(|right, below| Eight {
        p: on_screen(Vec2::new(to, to), 0.0, right, below),
        uv: std::array::from_fn(|t| {
            let (a, b) = (place(t), place(t + 8));
            let next = |far: bool, x: f32| if far { x + 1.0 } else { x };
            Vec4::new(next(right, a.x), next(below, a.y), next(below, b.y), next(right, b.x))
        }),
    })
}

/// `CalcGauss_k7`: how much the middle and its 7 neighbours at one side count.
fn gauss(radius: f32, sum: f32) -> [f32; 8] {
    let w: [f32; 8] = std::array::from_fn(|i| crt::expf(-((i * i) as f32) / (2.0 * radius * radius)));
    let all = w[1..].iter().fold(w[0], |all, w| all + 2.0 * w);
    w.map(|w| sum * w / all)
}
/// `CalcGauss_wave`: a wide curve and a narrow one. 1 to 4, and 5 to 7 with the middle at the end.
pub(super) fn weights(radius: f32, sum: f32) -> [Vec4; 2] {
    let (wide, narrow) = (gauss(radius, sum), gauss(radius / 3.0, sum));
    let at = |i: usize| wide[i] + narrow[i];
    [Vec4::new(at(1), at(2), at(3), at(4)), Vec4::new(at(5), at(6), at(7), at(0))]
}

pub(super) struct BrightnessInput {
    /// How far the eye has got
    pub adapt: f32,
    pub time: f32,
    pub speed: f32,
    pub amount: f32,
    pub middle: f32,
    pub low: f32,
}
pub(super) fn brightness(a: &BrightnessInput) -> Vec4 {
    let tone = Vec3::new(1.0, 0.0, 1.0).lerp(Vec3::new(a.middle, 1.0, a.low), a.amount);
    Vec4::new(tone.x, tone.y, tone.z, 0.9 * a.adapt + 0.1 * a.time * a.speed)
}

/// Of the weather
pub(super) struct ColorsInput {
    pub ambient: Vec3,
    pub hemi: Vec3,
    pub weight: f32,
    pub ambient_scale: f32,
    pub hemi_scale: f32,
}
pub(super) struct Colors {
    pub ambient: Vec4,
    pub hemi: Vec4,
}
pub(super) fn colors(a: &ColorsInput) -> Colors {
    let ambient = |x: f32| max(x * 2.0, 0.001);
    let hemi = |x: f32| (x * 2.0 + EPS) * (2.0 * a.hemi_scale);
    Colors {
        ambient: Vec4::new(ambient(a.ambient.x), ambient(a.ambient.y), ambient(a.ambient.z), 0.0).mul(a.ambient_scale),
        hemi: Vec4::new(hemi(a.hemi.x), hemi(a.hemi.y), hemi(a.hemi.z), a.weight),
    }
}

/// Of the last pass
pub(super) struct NoiseInput {
    pub time: f32,
    pub passed: f32,
    pub fps: f32,
    pub scale: f32,
    /// Of its picture
    pub size: [u32; 2],
}
#[derive(Debug, PartialEq)]
pub(super) struct Noise {
    pub time: f32,
    pub size: [i32; 2],
    /// Time for another place
    pub moved: bool,
}
pub(super) fn noise(a: &NoiseInput) -> Noise {
    let size = |pixels: u32| i_ceil(pixels as f32 * a.scale + EPS_S);
    let mut time = a.time - a.passed;
    let moved = time < 0.0;
    if moved {
        let step = 1.0 / a.fps;
        while time < 0.0 {
            time += step;
        }
    }
    Noise { time, size: a.size.map(size), moved }
}

/// Of the last pass
pub(super) struct ScreenInput {
    /// Of the picture that is taken
    pub size: Vec2,
    pub blur: f32,
    pub gray: f32,
    pub noise: f32,
    /// Double sight
    pub dual: Vec2,
    pub moved: Vec2,
    pub screen: [u32; 2],
    pub noise_size: [u32; 2],
    pub noise_at: [u32; 2],
    pub base_color: u32,
    pub gray_color: u32,
}
pub(super) struct Screen {
    pub p: [Vec2; 4],
    pub uv: [[Vec2; 3]; 4],
    pub color: u32,
    pub gray: u32,
}
pub(super) fn screen(a: &ScreenInput) -> Screen {
    // `subst_alpha`
    let faded = |color: u32, by: f32| color & 0x00FF_FFFF | (clamp_i(i_floor((1.0 - by) * 255.0), 0, 255) as u32) << 24;
    let shift = Vec2::new(0.5 / a.size.x, 0.5 / a.size.y).mul(a.blur);
    let dual = Vec2::new(a.dual.x * 0.5, a.dual.y * 0.5);
    let grain = |i: usize, far: bool| {
        let start = (a.noise_at[i] as f32 + 0.5) / a.noise_size[i] as f32;
        if far { start + (a.screen[i] / a.noise_size[i]) as f32 + 1.0 } else { start }
    };
    Screen {
        p: corners(|right, below| {
            let to = |far: bool, i: usize| if far { a.screen[i] as f32 } else { 0.0 };
            Vec2::new(a.moved.x + to(right, 0), a.moved.y + to(below, 1))
        }),
        uv: corners(|right, below| {
            let at = pixel(a.size, right, below).add(shift);
            [
                Vec2::new(if right { at.x - dual.x } else { at.x }, if below { at.y - dual.y } else { at.y }),
                Vec2::new(if right { at.x } else { at.x + dual.x }, if below { at.y } else { at.y + dual.y }),
                Vec2::new(grain(0, right), grain(1, below)),
            ]
        }),
        color: faded(a.base_color, a.noise),
        gray: faded(a.gray_color, a.gray),
    }
}

/// Noise and size of the shadows in corners. `usual` is the tangent of the angle that the settings are made for.
pub(super) fn ssao(usual: f32, angle: f32) -> Vec2 {
    let tan = crt::tanf(angle);
    Vec2::new(2.0 * usual / tan, 150.0 * usual / tan)
}

/// A lamp with small shadows
pub(super) struct LightInput {
    pub view: Matrix,
    pub position: Vec3,
    pub distance: f32,
    pub eye_distance: f32,
    pub range: f32,
    pub reach: f32,
}
/// Where it is in front of the camera, and how much it has faded out (1: not seen).
pub(super) fn light(a: &LightInput) -> Vec4 {
    let p = a.view.transform_tiny(a.position);
    let far = 1.0 - clamp((a.distance - 780.0) / -100.0, 0.0, 1.0);
    let out_of_range = 1.0 - clamp((a.eye_distance - a.range * (a.reach * 0.95)) / -(a.range / a.reach), 0.0, 1.0);
    Vec4::new(p.x, p.y, p.z, if far < out_of_range { out_of_range } else { far })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_add_up() {
        let [near, far] = weights(3.0, 0.7);
        let all = far.w + 2.0 * (near.x + near.y + near.z + near.w + far.x + far.y + far.z);
        assert!((all - 1.4).abs() < 1e-5, "{all}");
    }
    #[test]
    fn noise_moves_when_its_time_is_over() {
        let a = NoiseInput { time: 0.1, passed: 0.25, fps: 10.0, scale: 0.5, size: [128, 100] };
        let n = noise(&a);
        assert!(n.moved && (n.time - 0.05).abs() < 1e-6 && n.size == [64, 50]);
        assert!(!noise(&NoiseInput { time: 0.3, ..a }).moved);
    }
}

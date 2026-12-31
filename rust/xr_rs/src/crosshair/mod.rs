//! The crosshair: where it is on the screen, how it follows the aim, how large and how bright it is, when
//! the name of what is under it shows, and the corners of tracers. Port of the numbers of
//! `src/xrGame/HUDTarget.cpp`, `HUDCrosshair.cpp`, `HUDRecon.cpp` and `Tracer.cpp`. The crosshairs themselves are in [`shown`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub mod shown;

use crate::math::color;
use crate::math::scalar::{clamp, i_floor};
use crate::math::{Matrix, Vec2, Vec3};

/// `lerp` of HUDTarget.cpp, which rounds otherwise than the one of the engine
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    let t = clamp(t, 0.0, 1.0);
    a * (1.0 - t) + b * t
}

/// Of the target of rendering, in points: from -1..1, with y up
fn on_screen(x: f32, y: f32, size: Vec2) -> Vec2 {
    Vec2::new((x + 1.0) * 0.5 * size.x, (-y + 1.0) * 0.5 * size.y)
}

/// `CHUDCrosshair`: where the corners go. The crosshair keeps its place while it turns with `at`.
struct Drawn {
    whole: Matrix,
    middle: Vec2,
    size: Vec2,
    scale: f32,
}

impl Drawn {
    fn new(view: &Matrix, at: &Matrix, size: Vec2, scale: f32) -> Drawn {
        let whole = view.mul(at);
        let (c, w) = (whole.c, whole.cw);
        Drawn { whole, middle: Vec2::new((c.x / w + 1.0) * 0.5 * size.x, (-(c.y / w) + 1.0) * 0.5 * size.y), size, scale }
    }

    fn corner(&self, x: f32, y: f32) -> Vec2 {
        let v = self.whole.transform(Vec3::new(x, y, 0.0).mul(self.scale));
        Vec2::new(v.x * (self.size.x / self.size.y) + self.middle.x, v.y * -1.0 + self.middle.y)
    }

    /// Two triangles for the picture
    fn picture(&self, far: f32) -> [Vec2; 4] {
        [self.corner(-far, -far), self.corner(-far, far), self.corner(far, -far), self.corner(far, far)]
    }

    /// Four lines from `near` to `far`, and a dot in the middle
    fn lines(&self, near: f32, far: f32) -> [Vec2; 10] {
        let at = |x, y| self.corner(x, y);
        let dot = |by| Vec2::new(self.middle.x + by, self.middle.y);
        [
            at(near, 0.0),
            at(far, 0.0),
            at(-near, 0.0),
            at(-far, 0.0),
            at(0.0, near),
            at(0.0, far),
            at(0.0, -near),
            at(0.0, -far),
            dot(-0.5),
            dot(0.5),
        ]
    }
}

/// How the crosshair goes after what is aimed at, if it does so slowly
#[derive(Clone, Copy)]
struct Slow {
    range: f32,
    rate: f32,
    dt: f32,
}

/// `IntegratePosition`: `pos` is seen from the camera, `barrel` is in the world.
fn follow(pos: Vec3, barrel: &Matrix, view: &Matrix, dist: f32, slow: Option<&Slow>) -> Vec3 {
    if !barrel.is_valid() {
        return pos;
    }
    let dist = if dist < 0.0 { 0.0 } else { dist };
    let target = view.transform_tiny(barrel.c).add(view.transform_dir(barrel.k).mul(dist));
    let Some(slow) = slow else { return target };
    let part = 1.0 - target.z / slow.range;
    pos.lerp(target, clamp(slow.dt * (part + slow.rate), 0.0, 1.0))
}

/// The crosshair in the world, facing the camera
fn facing(camera: &Matrix, pos: Vec3) -> Matrix {
    Matrix::IDENTITY.mul_43(camera).mul_43(&Matrix::translate(pos))
}

/// Tilted as the weapon is
fn tilted(at: &Matrix, barrel: &Matrix, camera: &Matrix) -> Matrix {
    at.mul_43(&Matrix::from_hpb(0.0, 0.0, barrel.hpb().2 - camera.hpb().2))
}

const RGB: u32 = 0x00ff_ffff;

fn with_opacity(c: u32, opacity: f32) -> u32 {
    color::subst_alpha(c, i_floor(255.0 * opacity) as u32)
}

/// The color of what is under the crosshair if it has one, or its `own`, times the one for `all`
fn tint(found: u32, own: u32, all: u32, opacity: f32) -> u32 {
    let c = if found & RGB == RGB { own } else { found };
    let part = |of: fn(u32) -> u32| (((of(c) as f32 / 255.0) * (of(all) as f32 / 255.0)) * 255.0) as u32;
    with_opacity(color::rgba(part(color::get_r), part(color::get_g), part(color::get_b), 0), opacity)
}

/// `is_occluded`: the ray from the eye that must be free, nearly as far as the point at `dist`
fn look(eye: Vec3, start: Vec3, dir: Vec3, dist: f32) -> (Vec3, f32) {
    let way = start.add(dir.mul(dist)).sub(eye);
    (way.normalize(), way.magnitude() * 0.99)
}

/// What the crosshairs near and far look like
#[derive(Clone, Copy)]
struct Size {
    size: f32,
    depth: f32,
}

/// How much larger it is drawn, so that it does not shrink with the distance. The near one gets the size
/// of the far one on the way there.
fn scale(view: &Matrix, at: &Matrix, own: Size, far: Option<(&Size, f32)>, fov: f32) -> f32 {
    let w = view.mul(at).cw;
    let size = match far {
        Some((far, end)) => {
            let (from, to) = (own.depth / end, far.depth / end);
            lerp(own.size, far.size, (w / end - from) / (to - from) * (1.0 - 0.0) + 0.0)
        }
        None => own.size,
    };
    w * size * (fov / 90.0)
}

/// Whose name shows
#[derive(Clone, Copy, Debug, PartialEq)]
enum Who {
    /// Nothing to see
    Nobody,
    /// Something without a name
    Other,
    Person,
    Item,
}

/// How fast names come and go: `XrRsAimSpeeds`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Speeds {
    pub(crate) show: f32,
    pub(crate) hide: f32,
}

/// `CHUDRecon::Update`: how far the name has come, from 0 to 1. True if it is there.
fn recognize(known: &mut f32, who: Who, dt: f32, s: &Speeds) -> bool {
    let before = *known;
    match who {
        Who::Nobody => *known -= s.hide * dt,
        Who::Other => {}
        Who::Person | Who::Item => *known += s.show * dt,
    }
    let shows = match who {
        Who::Nobody | Who::Other => false,
        Who::Person => before > 0.5,
        Who::Item => *known > 0.5,
    };
    *known = clamp(*known, 0.0, 1.0);
    shows
}

/// A flat thing with these half sides around a point, for two triangles
fn sheet(middle: Vec3, side: Vec3, up: Vec3) -> [Vec3; 4] {
    let (a, b) = (up.sub(side), up.add(side));
    [b.neg(), a, a.neg(), b].map(|v| v.add(middle))
}

// ---- for C++ ----

/// The glow of the player's own bullet. `k` is from the config.
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_tracer_glow(pos: &Vec3, right: &Vec3, top: &Vec3, speed: f32, width: f32, k: f32, out: &mut [Vec3; 4]) {
    let size = speed / 1000.0 * width * k;
    *out = sheet(*pos, right.mul(size), top.mul(size))
}

/// The trace of a bullet, turned to the camera that looks along `look`
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_tracer_trace(
    middle: &Vec3, dir: &Vec3, look: &Vec3, width: f32, length: f32, k: f32, out: &mut [Vec3; 4],
) {
    let side = dir.cross(*look).normalize_safe();
    *out = sheet(*middle, side.mul(width * 0.5), dir.mul(length * 0.5 * k))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEEDS: Speeds = Speeds { show: 0.5, hide: 10.0 };

    #[test]
    fn stands_in_the_middle_of_the_screen() {
        let drawn = Drawn::new(&Matrix::IDENTITY, &Matrix::IDENTITY, Vec2::new(200.0, 100.0), 10.0);
        let [right, .., dot, _] = drawn.lines(0.5, 1.0);
        assert_eq!((right.x, right.y), (110.0, 50.0));
        assert_eq!((dot.x, dot.y), (99.5, 50.0));
        assert_eq!(drawn.picture(1.0)[0], Vec2::new(80.0, 60.0));
    }

    #[test]
    fn follows_slowly_or_at_once() {
        let id = Matrix::IDENTITY;
        assert_eq!(follow(Vec3::ZERO, &id, &id, 8.0, None), Vec3::new(0.0, 0.0, 8.0));
        let slow = Slow { range: 8.0, rate: 5.0, dt: 0.05 };
        assert_eq!(follow(Vec3::ZERO, &id, &id, 8.0, Some(&slow)), Vec3::new(0.0, 0.0, 2.0));
        let broken = Matrix::translate(Vec3::new(f32::NAN, 0.0, 0.0));
        assert_eq!(follow(Vec3::ZERO, &broken, &id, 8.0, None), Vec3::ZERO);
    }

    #[test]
    fn takes_the_color_of_what_is_there() {
        assert_eq!(tint(0x80ff_ffff, 0xff00_ff00, 0xffff_ffff, 1.0), 0xff00_ff00);
        assert_eq!(tint(0x80ff_0000, 0xff00_ff00, 0xffff_ffff, 0.0), 0x00ff_0000);
    }

    #[test]
    fn names_come_slowly_and_go_fast() {
        let mut known = 0.0;
        assert!(!recognize(&mut known, Who::Person, 1.25, &SPEEDS)); // there from the next frame on
        assert_eq!(known, 0.625);
        assert!(recognize(&mut known, Who::Person, 0.0, &SPEEDS));
        assert!(!recognize(&mut known, Who::Other, 1.0, &SPEEDS));
        assert_eq!(known, 0.625);
        recognize(&mut known, Who::Nobody, 1.0, &SPEEDS);
        assert_eq!(known, 0.0);
        assert!(recognize(&mut known, Who::Item, 1.25, &SPEEDS));
    }

    #[test]
    fn trace_faces_the_camera() {
        let mut p = [Vec3::ZERO; 4];
        let (x, z) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        xr_rs_tracer_trace(&Vec3::ZERO, &x, &z, 2.0, 8.0, 0.5, &mut p);
        assert_eq!(p[1], Vec3::new(2.0, 1.0, 0.0));
        assert_eq!(p[0], p[3].neg());
    }
}

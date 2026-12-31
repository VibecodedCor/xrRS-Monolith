//! Flat shapes with a texture, and cutting off what is outside of planes. From `C2DFrustum::ClipPoly` in
//! `src/xrGame/ui_base.cpp`.

use super::{Plane2, Rect, Vec2, EPS_S};
use core::mem::MaybeUninit;

/// A corner of a picture: the place on the screen and in the texture.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub pt: Vec2,
    pub uv: Vec2,
}

/// Whether [`clip`] is needed at all: `force`, or a corner is outside of the rectangle.
#[inline]
pub fn needs_clip(poly: &[Corner], rect: &Rect, force: bool) -> bool {
    force || !poly.iter().all(|c| rect.contains(c.pt))
}

/// Most corners of a cut shape, `UI_FRUSTUM_SAFE`.
const MOST_CORNERS: usize = 48;

/// Room for a shape that is being cut. Pictures are cut all the time, so it takes no memory from the
/// heap and is not filled before use.
struct Shape {
    corners: [MaybeUninit<Corner>; MOST_CORNERS],
    count: usize,
}

impl Shape {
    fn new() -> Self {
        Shape { corners: [const { MaybeUninit::uninit() }; MOST_CORNERS], count: 0 }
    }
    /// What does not fit is left out. (The C++ writes past the end.)
    #[inline]
    fn push(&mut self, c: Corner) {
        if let Some(place) = self.corners.get_mut(self.count) {
            place.write(c);
            self.count += 1;
        }
    }
    fn get(&self) -> &[Corner] {
        // SAFETY: push has written the first `count`.
        unsafe { core::slice::from_raw_parts(self.corners.as_ptr().cast(), self.count) }
    }
}

/// What is left of a shape on the inner side of a plane.
fn cut(poly: &[Corner], plane: &Plane2, out: &mut Shape) {
    out.count = 0;
    let Some(first) = poly.first() else { return };
    let from_plane = plane.classify(first.pt);
    let mut da = from_plane;
    for (j, a) in poly.iter().enumerate() {
        let (b, db) = match poly.get(j + 1) {
            Some(b) => (b, plane.classify(b.pt)),
            None => (first, from_plane),
        };
        let from = da;
        da = db;
        if a.pt.similar(b.pt, EPS_S) {
            continue;
        }
        let inside = from < 0.0;
        if inside {
            out.push(*a);
        }
        if inside && db >= 0.0 || !inside && db < 0.0 {
            let (pt, uv) = (b.pt.sub(a.pt), b.uv.sub(a.uv));
            let toward = plane.n.dot(pt);
            if toward != 0.0 {
                let t = -from / toward;
                out.push(Corner { pt: a.pt.mad(pt, t), uv: a.uv.mad(uv, t) });
            }
        }
    }
}

/// `C2DFrustum::ClipPoly`: cuts off what is outside of the planes, and gives `left` what is left. If
/// that is nothing, `left` gets no corners.
pub fn clip<R>(poly: &[Corner], planes: &[Plane2], left: impl FnOnce(&[Corner]) -> R) -> R {
    let (mut a, mut b) = (Shape::new(), Shape::new());
    let (mut from, mut to) = (&mut a, &mut b);
    let mut now = poly;
    for plane in planes {
        cut(now, plane, to);
        if to.count < 3 {
            return left(&[]);
        }
        core::mem::swap(&mut from, &mut to);
        now = from.get();
    }
    left(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        let planes = [(r.lt(), Vec2::new(-1.0, 0.0)), (r.lt(), Vec2::new(0.0, -1.0)), (r.rb(), Vec2::new(1.0, 0.0)), (r.rb(), Vec2::new(0.0, 1.0))]
            .map(|(p, n)| Plane2::from_point_normal(p, n));
        let square = |x: f32| [(x, 1.0), (x + 4.0, 1.0), (x + 4.0, 5.0), (x, 5.0)].map(|(x, y)| Corner { pt: Vec2::new(x, y), uv: Vec2::ZERO });
        assert!(!needs_clip(&square(1.0), &r, false) && needs_clip(&square(8.0), &r, false));
        let clip = |x| clip(&square(x), &planes, |left| left.to_vec());
        assert_eq!(clip(1.0), square(1.0));
        assert!(clip(8.0).len() == 4 && clip(8.0).iter().all(|c| c.pt.x <= 10.0));
        assert!(clip(20.0).is_empty());
    }
}

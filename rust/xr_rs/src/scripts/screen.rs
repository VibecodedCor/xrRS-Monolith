//! From places in the world to places on the screen, and back: `world2ui` and `ui2world` in
//! `level_script.cpp`. Places on the screen are those of windows, 1024 to 768.

use crate::math::matrix::Rows;
use crate::math::{Matrix, Vec2, Vec3};

pub const SCREEN: Vec2 = Vec2::new(1024.0, 768.0);
/// Where something is said to be that is not on the screen.
const NOWHERE: Vec3 = Vec3::new(-9999.0, 0.0, 0.0);

#[derive(Clone, Copy)]
pub struct ToScreen {
    /// From the world to what is seen.
    pub seen: Matrix,
    pub at: Vec3,
    /// In pixels
    pub size: [u32; 2],
    pub anywhere: u32,
    /// Answer: the place, and how far away it is, less than 0 behind the eye.
    pub place: Vec3,
}

impl ToScreen {
    pub fn decide(&mut self) {
        let t = self.seen.mul(&Matrix::translate(self.at)).rows()[3];
        let w = t[3];
        let (x, y, z) = (t[0] / w, t[1] / w, t[2] / w);
        if self.anywhere == 0 && (z < 0.0 || w < 0.0 || x.abs() > 1.0 || y.abs() > 1.0) {
            self.place = NOWHERE;
            return;
        }
        let [width, height] = self.size.map(|s| s as f32);
        let x = (1.0 + x) / 2.0 * width / (width / SCREEN.x);
        let y = (1.0 - y) / 2.0 * height / (height / SCREEN.y);
        self.place = Vec3::new(x, y, w);
    }
}

#[derive(Clone, Copy)]
pub struct ToWorld {
    pub seen: Matrix,
    pub at: Vec2,
    pub eye: Vec3,
    /// Nothing that is nearer to the eye is seen.
    pub near: f32,
    /// Answers: far away behind the place on the screen, the way there, and where to begin to look for
    /// what is in between.
    pub place: Vec3,
    pub way: Vec3,
    pub start: Vec3,
}

impl ToWorld {
    pub fn decide(&mut self) {
        let x = 2.0 * self.at.x / SCREEN.x - 1.0;
        let y = 1.0 - 2.0 * self.at.y / SCREEN.y;
        let e = inverse(&self.seen);
        let along = |i: usize| e[0][i] * x + e[1][i] * y + e[2][i] + e[3][i];
        let w = 1.0 / along(3);
        self.place = Vec3::new(along(0) * w, along(1) * w, along(2) * w);
        self.way = self.place.sub(self.eye).normalize();
        self.start = self.eye.mad(self.way, self.near);
    }
}

/// The inverse of all four columns; `Matrix::invert` leaves out the last.
fn inverse(m: &Matrix) -> Rows {
    let m = m.rows();
    let part = |i: usize, j: usize, sign: f32| {
        let left = |without: usize| [0, 1, 2, 3].into_iter().filter(move |&n| n != without);
        let (mut rows, mut columns) = (left(i), left(j));
        let r = [(); 3].map(|_| m[rows.next().unwrap()]);
        let c = [(); 3].map(|_| columns.next().unwrap());
        let of = |a: usize, b: usize, d: usize| sign * r[0][c[a]] * r[1][c[b]] * r[2][c[d]];
        of(0, 1, 2) + of(1, 2, 0) + of(2, 0, 1) - of(2, 1, 0) - of(1, 0, 2) - of(0, 2, 1)
    };
    let det = m[0][0] * part(0, 0, 1.0) - m[1][0] * part(1, 0, 1.0) + m[2][0] * part(2, 0, 1.0) - m[3][0] * part(3, 0, 1.0);
    let by = 1.0 / det;
    [0, 1, 2, 3].map(|i| [0, 1, 2, 3].map(|j| part(j, i, if (i + j) % 2 == 0 { 1.0 } else { -1.0 }) * by))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let eye = Vec3::new(3.0, 2.0, 1.0);
        let view = Matrix::camera_dir(eye, Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0));
        let seen = Matrix::projection(1.2, 0.75, 0.2, 300.0).mul(&view);
        let at = Vec3::new(5.0, 3.0, 12.0);
        let mut there = ToScreen { seen, at, size: [1920, 1080], anywhere: 0, place: Vec3::ZERO };
        there.decide();
        assert!((there.place.z - 11.0).abs() < 1e-4, "{:?}", there.place);
        let mut back = ToWorld {
            seen,
            at: Vec2::new(there.place.x, there.place.y),
            eye,
            near: 0.005,
            place: Vec3::ZERO,
            way: Vec3::ZERO,
            start: Vec3::ZERO,
        };
        back.decide();
        assert!(back.way.similar(at.sub(eye).normalize(), 1e-3), "{:?}", back.way);
        there.at = Vec3::new(3.0, 2.0, -5.0);
        there.decide();
        assert_eq!(there.place, NOWHERE);
    }
}

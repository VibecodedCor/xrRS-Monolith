//! Particle actions and the particle pool, a port of `src/xrParticles`.
//!
//! An effect ([`Effect`]) is a pool of particles. An action list ([`ActionList`]) is the
//! program that moves them: spawn from a source, apply gravity, bounce off a plane, fade a
//! colour, kill the old ones. Every step runs each action over the whole pool, in order.
//!
//! C++ originals: `particle_core.cpp` ([`Domain`]), `particle_actions_collection.cpp` and
//! `particle_actions_collection_io.cpp` ([`Action`]), `particle_effect.cpp` ([`Effect`]),
//! `noise.cpp` ([`Noise`]), and the action list half of `particle_manager.cpp`.
//!
//! The arithmetic is kept operation for operation, because floating point results depend on
//! the order: `v / s` multiplies by `1 / s`, and sums run left to right. Things the C++ gets
//! wrong are kept too and marked "as in C++". Where the C++ reads memory it never wrote, this
//! module uses zero.
//!
//! [`run`] is what drives an effect or a group of them from frame to frame.
//!
//! All of it was compared with the C++ on random effects.

// comparisons are written so that NaN takes the same branch as in C++
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_range_contains)]

use simd::{word, F4};
use std::arch::x86_64::*;
use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Sub, SubAssign};
use std::sync::OnceLock;

pub mod def;
pub mod draw;
pub mod ffi;
pub mod run;
pub mod run_ffi;
mod simd;

/// "No limit" for a radius; compared with squared radii too, as in C++.
const P_MAXFLOAT: f32 = 1.0e16;
const EPS_S: f32 = 0.000_000_1;
const EPS: f32 = 0.000_01;
const ONE_OVER_SQRT_2PI: f32 = 1.0 / 2.506_628_3;
const PI: f32 = std::f32::consts::PI;

// ---------------------------------------------------------------------------------------------
// Vectors, matrices and number conversions

/// `pVector`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

const fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

impl Vec3 {
    #[inline]
    fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    fn cross(self, o: Vec3) -> Vec3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }

    #[inline]
    fn length2(self) -> f32 {
        self.dot(self)
    }

    #[inline]
    fn length(self) -> f32 {
        self.length2().sqrt()
    }

    /// Unit length, or unchanged when too short to normalise.
    #[inline]
    fn normalize_safe(self) -> Vec3 {
        let m = self.length2();
        if m > f32::MIN_POSITIVE {
            self * (1.0 / m).sqrt()
        } else {
            self
        }
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    #[inline]
    fn add(self, o: Vec3) -> Vec3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    #[inline]
    fn sub(self, o: Vec3) -> Vec3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Vec3;
    #[inline]
    fn mul(self, s: f32) -> Vec3 {
        v3(self.x * s, self.y * s, self.z * s)
    }
}

impl Div<f32> for Vec3 {
    type Output = Vec3;
    /// Multiplies by the inverse, which rounds differently from dividing.
    #[inline]
    fn div(self, s: f32) -> Vec3 {
        self * (1.0 / s)
    }
}

impl AddAssign for Vec3 {
    #[inline]
    fn add_assign(&mut self, o: Vec3) {
        *self = *self + o;
    }
}

impl SubAssign for Vec3 {
    #[inline]
    fn sub_assign(&mut self, o: Vec3) {
        *self = *self - o;
    }
}

impl MulAssign<f32> for Vec3 {
    #[inline]
    fn mul_assign(&mut self, s: f32) {
        *self = *self * s;
    }
}

/// `Fmatrix`: rows `i`, `j`, `k` and the translation `c`, each padded to four floats.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix(pub [[f32; 4]; 4]);

impl Matrix {
    pub const IDENTITY: Matrix =
        Matrix([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);

    fn row(&self, r: usize) -> Vec3 {
        let r = &self.0[r];
        v3(r[0], r[1], r[2])
    }

    /// Only the translation of `self`.
    fn translation(&self) -> Matrix {
        Matrix::IDENTITY.moved_to(self.row(3))
    }

    fn without_translation(&self) -> Matrix {
        self.moved_to(Vec3::default())
    }

    /// With another translation.
    fn moved_to(&self, c: Vec3) -> Matrix {
        let mut m = *self;
        m.0[3][..3].copy_from_slice(&[c.x, c.y, c.z]);
        m
    }

    /// `transform_dir`
    fn dir(&self, v: Vec3) -> Vec3 {
        let m = &self.0;
        let at = |c: usize| v.x * m[0][c] + v.y * m[1][c] + v.z * m[2][c];
        v3(at(0), at(1), at(2))
    }

    /// `transform_tiny`
    fn point(&self, v: Vec3) -> Vec3 {
        self.dir(v) + self.row(3)
    }
}

/// A C++ `int(x)` on x64: anything that does not fit gives `i32::MIN`, where Rust's `as` would
/// saturate.
#[inline]
fn trunc_i32(x: f32) -> i32 {
    if (-2_147_483_648.0..2_147_483_648.0).contains(&x) {
        x as i32
    } else {
        i32::MIN
    }
}

/// The engine's `iFloor`, on the bits of the float. Not a true floor for huge values, and shift
/// counts wrap at 32 as they do on x64.
#[inline]
fn i_floor(x: f32) -> i32 {
    let mut a = x.to_bits() as i32;
    let mut exponent = (127 + 31) - ((a >> 23) & 0xff);
    let mut r = (((a as u32) << 8) | (1 << 31)).wrapping_shr(exponent as u32) as i32;
    exponent += 31 - 127;
    let imask = ((1i32.wrapping_shl(exponent as u32).wrapping_sub(1) >> 8) & a == 0) as i32;
    exponent -= (31 - 127) + 32;
    exponent >>= 31;
    a >>= 31;
    r = r.wrapping_sub(imask & a);
    r &= exponent;
    r ^ a
}

/// `color_argb_f`
fn color_argb(a: f32, r: f32, g: f32, b: f32) -> u32 {
    let byte = |v: f32| i_floor(v * 255.0).clamp(0, 255) as u32;
    byte(a) << 24 | byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// The channels of a packed colour as `[r, g, b, a]` floats.
fn color_floats(argb: u32) -> [f32; 4] {
    const F: f32 = 1.0 / 255.0;
    [16, 8, 0, 24].map(|shift| F * ((argb >> shift) & 0xff) as f32)
}

// ---------------------------------------------------------------------------------------------
// Random numbers

/// The two random generators particle code draws from. They are shared with the rest of the
/// engine, so both the values and the number of draws matter.
pub trait Dice {
    /// `::Random.randI()`: 0 to 32767.
    fn random_i(&mut self) -> i32;
    /// The C runtime's `rand()`.
    fn crt_rand(&mut self) -> i32;
    /// The C runtime's `srand()`.
    fn crt_srand(&mut self, seed: u32);
}

/// Two expressions in the C++ draw several random numbers without saying which is drawn first;
/// the compiler picks. These say what it picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawOrder {
    /// `pVector(drand48(), drand48(), drand48())` draws z first and x last.
    pub vector_z_first: bool,
    /// `p1 + u * drand48() + v * drand48()` draws for `v` first.
    pub rectangle_v_first: bool,
}

/// What an update needs from outside the effect.
pub struct Context<'a, D: Dice> {
    pub dice: &'a mut D,
    pub order: DrawOrder,
    /// `ps_particle_update_coeff`, the `particle_update_mod` console variable.
    pub update_coeff: f32,
    /// The turbulence tables, made the first time they are needed.
    pub noise: &'a OnceLock<Noise>,
    pub events: &'a mut dyn Events,
}

/// Told about every birth and death in an effect.
pub trait Events {
    /// `OnBirthParticleCB`: particle `index` is about to join the pool. May change it.
    fn birth(&mut self, _particle: &mut Particle, _index: usize, _dice: &mut dyn Dice) {}
    /// `OnDeadParticleCB`: particle `index` is about to leave the pool.
    fn death(&mut self, _particle: &mut Particle, _index: usize) {}
}

/// Does nothing about births and deaths.
pub struct NoEvents;

impl Events for NoEvents {}

impl<D: Dice> Context<'_, D> {
    /// `drand48()`: 0 to 1, both included.
    #[inline]
    fn unit(&mut self) -> f32 {
        self.dice.random_i() as f32 / 32767.0
    }

    fn unit_vec(&mut self) -> Vec3 {
        let (a, b, c) = (self.unit(), self.unit(), self.unit());
        if self.order.vector_z_first {
            v3(c, b, a)
        } else {
            v3(a, b, c)
        }
    }

    /// `NRand`: roughly normally distributed around 0.
    fn normal(&mut self, sigma: f32) -> f32 {
        const ONE_OVER_SIGMA_EXP: f32 = 1.0 / 0.7975;
        if sigma == 0.0 {
            return 0.0;
        }
        let y = loop {
            let y = -self.unit().ln();
            let d = y - 1.0;
            if !(self.unit() > (-(d * d) * 0.5).exp()) {
                break y;
            }
        };
        let y = if self.dice.crt_rand() & 1 != 0 { y } else { -y };
        y * sigma * ONE_OVER_SIGMA_EXP
    }
}

// ---------------------------------------------------------------------------------------------
// Domains

/// `PDomainEnum`
pub mod domain_type {
    pub const POINT: u32 = 0;
    pub const LINE: u32 = 1;
    pub const TRIANGLE: u32 = 2;
    pub const PLANE: u32 = 3;
    pub const BOX: u32 = 4;
    pub const SPHERE: u32 = 5;
    pub const CYLINDER: u32 = 6;
    pub const CONE: u32 = 7;
    pub const BLOB: u32 = 8;
    pub const DISC: u32 = 9;
    pub const RECTANGLE: u32 = 10;
}
use domain_type as dt;

/// `pDomain`: a region of space to pick points from or test points against. Effect files hold
/// it in exactly this layout. What the fields mean depends on `kind`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Domain {
    /// One of [`domain_type`].
    pub kind: u32,
    pub p1: Vec3,
    pub p2: Vec3,
    pub u: Vec3,
    pub v: Vec3,
    pub radius1: f32,
    pub radius2: f32,
    pub radius1_sqr: f32,
    pub radius2_sqr: f32,
}

/// Size of a [`Domain`] in an effect file.
const DOMAIN_BYTES: usize = 68;
const _: () = assert!(size_of::<Domain>() == DOMAIN_BYTES);

/// The larger one first, as the C++ constructor sorts radii.
fn outer_inner(a: f32, b: f32) -> (f32, f32) {
    if a > b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Two unit vectors at right angles to the unit vector `n` and to each other.
fn frame_around(n: Vec3) -> (Vec3, Vec3) {
    let mut basis = v3(1.0, 0.0, 0.0);
    // compared as double in C++
    if basis.dot(n).abs() as f64 > 0.999 {
        basis = v3(0.0, 1.0, 0.0);
    }
    let u = (basis - n * basis.dot(n)).normalize_safe();
    (u, n.cross(u))
}

impl Domain {
    /// Builds a domain from the nine numbers an effect author enters.
    pub fn new(kind: u32, a: [f32; 9]) -> Domain {
        let (a012, a345, a678) = (v3(a[0], a[1], a[2]), v3(a[3], a[4], a[5]), v3(a[6], a[7], a[8]));
        let mut d = Domain { kind, ..Domain::default() };
        match kind {
            dt::POINT => d.p1 = a012,
            dt::LINE => {
                d.p1 = a012;
                d.p2 = a345 - a012;
            }
            dt::BOX => {
                let sort = |a: f32, b: f32| if a < b { (a, b) } else { (b, a) };
                (d.p1.x, d.p2.x) = sort(a[0], a[3]);
                (d.p1.y, d.p2.y) = sort(a[1], a[4]);
                (d.p1.z, d.p2.z) = sort(a[2], a[5]);
            }
            dt::TRIANGLE | dt::RECTANGLE => {
                d.p1 = a012;
                // a triangle is given by its corners, a rectangle by a corner and two edges
                (d.u, d.v) = if kind == dt::TRIANGLE { (a345 - a012, a678 - a012) } else { (a345, a678) };
                d.radius1_sqr = d.u.length();
                d.radius2_sqr = d.v.length();
                d.p2 = (d.u / d.radius1_sqr).cross(d.v / d.radius2_sqr).normalize_safe();
                d.radius1 = -d.p1.dot(d.p2);
            }
            dt::PLANE => {
                d.p1 = a012;
                d.p2 = a345.normalize_safe();
                d.radius1 = -d.p1.dot(d.p2);
            }
            dt::SPHERE => {
                d.p1 = a012;
                (d.radius1, d.radius2) = outer_inner(a[3], a[4]);
                d.radius1_sqr = d.radius1 * d.radius1;
                d.radius2_sqr = d.radius2 * d.radius2;
            }
            dt::CONE | dt::CYLINDER => {
                d.p1 = a012;
                d.p2 = a345 - a012;
                (d.radius1, d.radius2) = outer_inner(a[6], a[7]);
                d.radius1_sqr = d.radius1 * d.radius1;
                let len2 = d.p2.length2();
                d.radius2_sqr = if len2 != 0.0 { 1.0 / len2 } else { 0.0 };
                (d.u, d.v) = frame_around(d.p2.normalize_safe());
            }
            dt::BLOB => {
                d.p1 = a012;
                d.radius1 = a[3];
                let inv = 1.0 / d.radius1;
                d.radius2_sqr = -0.5 * (inv * inv);
                d.radius2 = ONE_OVER_SQRT_2PI * inv;
            }
            dt::DISC => {
                d.p1 = a012;
                d.p2 = a345.normalize_safe();
                (d.radius1, d.radius2) = outer_inner(a[6], a[7]);
                (d.u, d.v) = frame_around(d.p2);
                d.radius1_sqr = -d.p1.dot(d.p2);
            }
            _ => {}
        }
        d
    }

    /// Zeroes the fields this kind has no use for. The C++ constructor leaves whatever was in memory
    /// there, and compiled effects hold it.
    fn clear_unused(&mut self) {
        let old = std::mem::replace(self, Domain { kind: self.kind, ..Domain::default() });
        if self.kind > dt::RECTANGLE {
            return;
        }
        self.p1 = old.p1;
        if !matches!(self.kind, dt::POINT | dt::SPHERE | dt::BLOB) {
            self.p2 = old.p2;
        }
        if matches!(self.kind, dt::TRIANGLE | dt::RECTANGLE | dt::CONE | dt::CYLINDER | dt::DISC) {
            (self.u, self.v, self.radius1_sqr) = (old.u, old.v, old.radius1_sqr);
        }
        if !matches!(self.kind, dt::POINT | dt::LINE | dt::BOX) {
            self.radius1 = old.radius1;
        }
        match self.kind {
            dt::SPHERE | dt::CONE | dt::CYLINDER | dt::BLOB => {
                (self.radius2, self.radius2_sqr) = (old.radius2, old.radius2_sqr);
            }
            dt::TRIANGLE | dt::RECTANGLE => self.radius2_sqr = old.radius2_sqr,
            dt::DISC => self.radius2 = old.radius2,
            _ => {}
        }
        if self.kind == dt::SPHERE {
            self.radius1_sqr = old.radius1_sqr;
        }
    }

    /// Whether `pos` is inside. Shapes without a volume contain nothing. A blob decides at
    /// random, more likely the closer to its centre.
    fn within<D: Dice>(&self, pos: Vec3, cx: &mut Context<D>) -> bool {
        match self.kind {
            dt::BOX => {
                !(pos.x < self.p1.x
                    || pos.x > self.p2.x
                    || pos.y < self.p1.y
                    || pos.y > self.p2.y
                    || pos.z < self.p1.z
                    || pos.z > self.p2.z)
            }
            dt::PLANE => pos.dot(self.p2) >= -self.radius1,
            dt::SPHERE => {
                let r2 = (pos - self.p1).length2();
                r2 <= self.radius1_sqr && r2 >= self.radius2_sqr
            }
            dt::CYLINDER | dt::CONE => {
                let x = pos - self.p1;
                // how far along the axis, 0 to 1
                let dist = self.p2.dot(x) * self.radius2_sqr;
                if dist < 0.0 || dist > 1.0 {
                    return false;
                }
                let r2 = (x - self.p2 * dist).length2();
                if self.kind == dt::CONE {
                    let (outer, inner) = (dist * self.radius1, dist * self.radius2);
                    r2 <= outer * outer && r2 >= inner * inner
                } else {
                    r2 <= self.radius1_sqr && r2 >= self.radius2 * self.radius2
                }
            }
            dt::BLOB => {
                let gx = ((pos - self.p1).length2() * self.radius2_sqr).exp() * self.radius2;
                cx.unit() < gx
            }
            _ => false,
        }
    }

    /// A random point in the domain.
    fn generate<D: Dice>(&self, cx: &mut Context<D>) -> Vec3 {
        let (p1, p2) = (self.p1, self.p2);
        match self.kind {
            dt::POINT | dt::PLANE => p1,
            dt::LINE => p1 + p2 * cx.unit(),
            dt::BOX => {
                let x = p1.x + (p2.x - p1.x) * cx.unit();
                let y = p1.y + (p2.y - p1.y) * cx.unit();
                let z = p1.z + (p2.z - p1.z) * cx.unit();
                v3(x, y, z)
            }
            dt::TRIANGLE => {
                let r1 = cx.unit();
                let r2 = cx.unit();
                if r1 + r2 < 1.0 {
                    p1 + self.u * r1 + self.v * r2
                } else {
                    p1 + self.u * (1.0 - r1) + self.v * (1.0 - r2)
                }
            }
            dt::RECTANGLE => {
                let (first, second) = (cx.unit(), cx.unit());
                let (ru, rv) = if cx.order.rectangle_v_first { (second, first) } else { (first, second) };
                p1 + self.u * ru + self.v * rv
            }
            dt::SPHERE => {
                let dir = (cx.unit_vec() - v3(0.5, 0.5, 0.5)).normalize_safe();
                if self.radius1 == self.radius2 {
                    p1 + dir * self.radius1
                } else {
                    p1 + dir * (self.radius2 + cx.unit() * (self.radius1 - self.radius2))
                }
            }
            dt::CYLINDER | dt::CONE => {
                let dist = cx.unit();
                let (mut x, mut y) = self.ring(cx);
                if self.kind == dt::CONE {
                    x *= dist;
                    y *= dist;
                }
                p1 + p2 * dist + self.u * x + self.v * y
            }
            dt::BLOB => {
                let x = p1.x + cx.normal(self.radius1);
                let y = p1.y + cx.normal(self.radius1);
                let z = p1.z + cx.normal(self.radius1);
                v3(x, y, z)
            }
            dt::DISC => {
                let (x, y) = self.ring(cx);
                p1 + self.u * x + self.v * y
            }
            _ => Vec3::default(),
        }
    }

    /// A random point between the inner and outer radius, along `u` and `v`.
    fn ring<D: Dice>(&self, cx: &mut Context<D>) -> (f32, f32) {
        let theta = cx.unit() * 2.0 * PI;
        let r = self.radius2 + cx.unit() * (self.radius1 - self.radius2);
        (r * theta.cos(), r * theta.sin())
    }

    /// Sets this domain to `local` moved by `m`. Radii stay as they are, and so does the plane
    /// distance of triangles, rectangles and discs, as in C++.
    fn transform(&mut self, local: &Domain, m: &Matrix) {
        match self.kind {
            dt::BOX => (self.p1, self.p2) = transform_box(local.p1, local.p2, m),
            dt::PLANE => {
                self.p1 = m.point(local.p1);
                self.p2 = m.dir(local.p2);
                self.radius1 = -self.p1.dot(self.p2);
            }
            dt::POINT | dt::SPHERE | dt::BLOB => self.p1 = m.point(local.p1),
            dt::LINE => {
                self.p1 = m.point(local.p1);
                self.p2 = m.dir(local.p2);
            }
            dt::CYLINDER | dt::CONE | dt::RECTANGLE | dt::TRIANGLE | dt::DISC => {
                self.p1 = m.point(local.p1);
                self.p2 = m.dir(local.p2);
                self.u = m.dir(local.u);
                self.v = m.dir(local.v);
            }
            _ => {}
        }
    }

    /// The same for a domain of directions, which only rotates.
    fn transform_dir(&mut self, local: &Domain, m: &Matrix) {
        self.transform(local, &m.without_translation());
    }
}

/// `Fbox::xform`: the axis-aligned box around a box moved by `m`.
fn transform_box(min: Vec3, max: Vec3, m: &Matrix) -> (Vec3, Vec3) {
    let edges = [m.row(0) * (max.x - min.x), m.row(1) * (max.y - min.y), m.row(2) * (max.z - min.z)];
    let mut lo = m.point(min);
    let mut hi = lo;
    let grow = |lo: &mut f32, hi: &mut f32, by: f32| if by < 0.0 { *lo += by } else { *hi += by };
    for e in edges {
        grow(&mut lo.x, &mut hi.x, e.x);
        grow(&mut lo.y, &mut hi.y, e.y);
        grow(&mut lo.z, &mut hi.z, e.z);
    }
    (lo, hi)
}

// ---------------------------------------------------------------------------------------------
// Turbulence noise

/// Perlin noise tables, filled from the C runtime's `rand()` with seed 1.
pub struct Noise {
    p: [i32; Noise::B * 2 + 2],
    /// three numbers and a zero
    g: [[f32; 4]; Noise::B * 2 + 2],
}

impl Noise {
    const B: usize = 256;

    /// `noise3Init`. Reseeds the C runtime's generator, as in C++.
    pub fn new(dice: &mut impl Dice) -> Noise {
        const B: usize = Noise::B;
        let mut n = Noise { p: [0; B * 2 + 2], g: [[0.0; 4]; B * 2 + 2] };
        dice.crt_srand(1);
        for g in &mut n.g[..B] {
            let (v, s) = loop {
                let mut v = [0.0f32; 3];
                for c in &mut v {
                    *c = (dice.crt_rand() % (B + B) as i32 - B as i32) as f32 / B as f32;
                }
                let s = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
                if !(s > 1.0) {
                    break (v, s);
                }
            };
            let s = s.sqrt();
            *g = [v[0] / s, v[1] / s, v[2] / s, 0.0];
        }
        for (i, p) in n.p[..B].iter_mut().enumerate() {
            *p = i as i32;
        }
        // starts one past the shuffled part, so p[256] (still 0) gets mixed in, as in C++
        for i in (2..=B).rev().step_by(2) {
            let j = (dice.crt_rand() % B as i32) as usize;
            n.p.swap(i, j);
        }
        for i in 0..B + 2 {
            n.p[B + i] = n.p[i];
            n.g[B + i] = n.g[i];
        }
        n
    }

    /// `noise3` at four points, given by their x, their y and their z.
    #[inline(always)]
    fn at(&self, [x, y, z]: [F4; 3]) -> F4 {
        // cell index, next cell index, and the distances from both
        let setup = |c: F4| {
            let t = c + F4::all(10000.0);
            // SAFETY, here and below: SSE2, which every x64 processor has
            let (cell, whole) = unsafe {
                let cell = _mm_cvttps_epi32(t.0);
                (_mm_and_si128(cell, _mm_set1_epi32(0xff)), F4(_mm_cvtepi32_ps(cell)))
            };
            let r0 = t - whole;
            (cell, r0, r0 - F4::all(1.0))
        };
        let (bx, rx0, rx1) = setup(x);
        let (by, ry0, ry1) = setup(y);
        let (bz, rz0, rz1) = setup(z);

        // for each point where the gradients of the four edges along z start, and which two are its
        let edges = |[x, y, z]: [i32; 3]| {
            let (x0, y0, z0) = (x as usize & 0xff, y as usize & 0xff, z as usize & 0xff);
            let (x1, y1, z1) = ((x0 + 1) & 0xff, (y0 + 1) & 0xff, (z0 + 1) & 0xff);
            let (i, j) = (self.p[x0] as usize, self.p[x1] as usize);
            ([self.p[i + y0], self.p[j + y0], self.p[i + y1], self.p[j + y1]], [z0, z1])
        };
        let numbers = |v: __m128i| -> [i32; 4] { unsafe { std::mem::transmute(v) } };
        let (nx, ny, nz) = (numbers(bx), numbers(by), numbers(bz));
        let first = edges([nx[0], ny[0], nz[0]]);
        // mostly all four points are in one cell
        let together = [nx, ny, nz].iter().all(|n| n[1] == n[0] && n[2] == n[0] && n[3] == n[0]);
        let cells: [_; 4] = std::array::from_fn(|n| if together { first } else { edges([nx[n], ny[n], nz[n]]) });

        let curve = |t: F4| t * t * (F4::all(3.0) - F4::all(2.0) * t);
        let lerp = |t: F4, a: F4, b: F4| a + t * (b - a);
        let corner = |edge: usize, side: usize, rx: F4, ry: F4, rz: F4| {
            let row = |n: usize| {
                let (starts, z): ([i32; 4], [usize; 2]) = cells[n];
                unsafe { _mm_loadu_ps(self.g[starts[edge] as usize + z[side]].as_ptr()) }
            };
            if together {
                let q = F4(row(0));
                return rx * q.xxxx() + ry * q.yyyy() + rz * q.zzzz();
            }
            let (mut a, mut b, mut c, mut d) = (row(0), row(1), row(2), row(3));
            unsafe { _MM_TRANSPOSE4_PS(&mut a, &mut b, &mut c, &mut d) };
            rx * F4(a) + ry * F4(b) + rz * F4(c)
        };
        let (sx, sy, sz) = (curve(rx0), curve(ry0), curve(rz0));
        let slice = |side: usize, rz: F4| {
            let a = lerp(sx, corner(0, side, rx0, ry0, rz), corner(1, side, rx1, ry0, rz));
            let b = lerp(sx, corner(2, side, rx0, ry1, rz), corner(3, side, rx1, ry1, rz));
            lerp(sy, a, b)
        };
        F4::all(1.5) * lerp(sz, slice(0, rz0), slice(1, rz1))
    }

    /// `fractalsum3` at four points.
    fn fractal_sum(&self, [x, y, z]: [F4; 3], mut freq: f32, octaves: i32) -> F4 {
        let boost = freq;
        let mut sum = F4::all(0.0);
        for _ in 0..octaves {
            let f = F4::all(freq);
            sum = sum + self.at([x * f, y * f, z * f]) / f;
            freq *= 2.059;
        }
        sum * F4::all(boost)
    }
}

// ---------------------------------------------------------------------------------------------
// Particles and the pool

/// `Particle`. The renderer reads these directly, so the layout is shared with C++.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Particle {
    pub rot: f32,
    pub rot_i: f32,
    pub pos: Vec3,
    pub pos_i: Vec3,
    pub pos_b: Vec3,
    pub vel: Vec3,
    pub vel_i: Vec3,
    pub size: Vec3,
    pub size_i: Vec3,
    pub color_r: f32,
    pub color_g: f32,
    pub color_b: f32,
    pub color_a: f32,
    pub age: f32,
    pub frame: u16,
    pub flags: u16,
}

const _: () = assert!(size_of::<Particle>() == 116);

/// `ParticleEffect`: a pool with a fixed maximum. The first `count` particles are alive.
pub struct Effect {
    /// As long as the largest maximum so far; never shrinks, as in C++.
    particles: Vec<Particle>,
    count: usize,
    max: usize,
}

impl Effect {
    pub fn new(max: u32) -> Effect {
        Effect { particles: vec![Particle::default(); max as usize], count: 0, max: max as usize }
    }

    /// The live particles.
    pub fn particles(&self) -> &[Particle] {
        &self.particles[..self.count]
    }

    pub fn particles_mut(&mut self) -> &mut [Particle] {
        &mut self.particles[..self.count]
    }

    /// Changes the maximum. Particles beyond a smaller one are dropped without a callback.
    pub fn resize(&mut self, max: u32) {
        self.max = max as usize;
        if self.particles.len() < self.max {
            self.particles.resize(self.max, Particle::default());
        }
        self.count = self.count.min(self.max);
    }

    /// Drops every particle without a callback.
    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// Kills particle `i`; the last one takes its place.
    pub fn remove(&mut self, i: usize, events: &mut dyn Events) {
        if self.count == 0 || i >= self.particles.len() {
            return;
        }
        events.death(&mut self.particles[i], i);
        self.count -= 1;
        self.particles[i] = self.particles[self.count];
    }

    /// Adds a particle, unless the pool is full.
    #[allow(clippy::too_many_arguments)]
    fn add<D: Dice>(&mut self, cx: &mut Context<D>, pos: Vec3, pos_b: Vec3, size: Vec3, rot: f32, vel: Vec3, argb: u32, age: f32) {
        if self.count >= self.max {
            return;
        }
        let [color_r, color_g, color_b, color_a] = color_floats(argb);
        let p = &mut self.particles[self.count];
        *p = Particle {
            rot,
            rot_i: rot,
            pos,
            pos_i: pos,
            pos_b,
            vel,
            vel_i: vel,
            size,
            size_i: size,
            color_r,
            color_g,
            color_b,
            color_a,
            age,
            frame: 0,
            flags: 0,
        };
        cx.events.birth(p, self.count, cx.dice);
        self.count += 1;
    }

    /// Kills every particle `kill` says yes to, from the last to the first.
    fn remove_if<D: Dice>(&mut self, cx: &mut Context<D>, mut kill: impl FnMut(&Particle, &mut Context<D>) -> bool) {
        for i in (0..self.count).rev() {
            if kill(&self.particles[i], cx) {
                self.remove(i, cx.events);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Actions

/// `PActionEnum`
pub mod action_type {
    pub const AVOID: u32 = 0;
    pub const BOUNCE: u32 = 1;
    pub const COPY_VERTEX_B: u32 = 3;
    pub const DAMPING: u32 = 4;
    pub const EXPLOSION: u32 = 5;
    pub const FOLLOW: u32 = 6;
    pub const GRAVITATE: u32 = 7;
    pub const GRAVITY: u32 = 8;
    pub const JET: u32 = 9;
    pub const KILL_OLD: u32 = 10;
    pub const MATCH_VELOCITY: u32 = 11;
    pub const MOVE: u32 = 12;
    pub const ORBIT_LINE: u32 = 13;
    pub const ORBIT_POINT: u32 = 14;
    pub const RANDOM_ACCEL: u32 = 15;
    pub const RANDOM_DISPLACE: u32 = 16;
    pub const RANDOM_VELOCITY: u32 = 17;
    pub const RESTORE: u32 = 18;
    pub const SINK: u32 = 19;
    pub const SINK_VELOCITY: u32 = 20;
    pub const SOURCE: u32 = 21;
    pub const SPEED_LIMIT: u32 = 22;
    pub const TARGET_COLOR: u32 = 23;
    pub const TARGET_SIZE: u32 = 24;
    pub const TARGET_ROTATE: u32 = 25;
    pub const TARGET_ROTATE_D: u32 = 26;
    pub const TARGET_VELOCITY: u32 = 27;
    pub const TARGET_VELOCITY_D: u32 = 28;
    pub const VORTEX: u32 = 29;
    pub const TURBULENCE: u32 = 30;
    pub const SCATTER: u32 = 31;
}
use action_type as at;

/// Bits of [`Action::flags`].
pub mod action_flags {
    /// The action turns with the effect's parent instead of only moving with it.
    pub const ALLOW_ROTATE: u32 = 1 << 1;
    /// Source: use the x size for all three axes.
    pub const SINGLE_SIZE: u32 = 1 << 29;
    /// Source: switched off.
    pub const SILENT: u32 = 1 << 30;
    /// Source: a new particle's previous position is its position.
    pub const VERTEX_B_TRACKS: u32 = 1 << 31;
}
use action_flags as fl;

/// Something with a place or direction: as loaded, relative to the parent (`local`), and where
/// it is now (`world`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed<T> {
    pub local: T,
    pub world: T,
}

impl<T: Copy> Placed<T> {
    fn new(v: T) -> Placed<T> {
        Placed { local: v, world: v }
    }
}

impl Placed<Vec3> {
    fn move_point(&mut self, m: &Matrix) {
        self.world = m.point(self.local);
    }

    fn move_dir(&mut self, m: &Matrix) {
        self.world = m.dir(self.local);
    }
}

impl Placed<Domain> {
    fn move_points(&mut self, m: &Matrix) {
        self.world.transform(&self.local, m);
    }

    fn move_dirs(&mut self, m: &Matrix) {
        self.world.transform_dir(&self.local, m);
    }
}

/// A force that fades with distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pull {
    pub magnitude: f32,
    /// Added to the squared distance so that close encounters stay finite.
    pub epsilon: f32,
    pub max_radius: f32,
}

impl Pull {
    /// The squared radius to test against, or `None` for no limit.
    fn limit(&self) -> Option<f32> {
        let sqr = self.max_radius * self.max_radius;
        (sqr < P_MAXFLOAT).then_some(sqr)
    }
}

/// Whether a squared distance is inside [`Pull::limit`].
#[inline]
fn in_reach(r2: f32, limit: Option<f32>) -> bool {
    limit.is_none_or(|l| r2 < l)
}

/// `PASource`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub position: Placed<Domain>,
    pub velocity: Placed<Domain>,
    pub rot: Domain,
    pub size: Domain,
    pub color: Domain,
    pub alpha: f32,
    /// Particles per second.
    pub rate: f32,
    pub age: f32,
    pub age_sigma: f32,
    pub parent_vel: Vec3,
    /// How much of the parent's velocity new particles get.
    pub parent_motion: f32,
}

/// What an action does, with its settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Steer away from the domain before reaching it.
    Avoid { position: Placed<Domain>, look_ahead: f32, magnitude: f32, epsilon: f32 },
    /// Bounce off the domain.
    Bounce { position: Placed<Domain>, one_minus_friction: f32, resilience: f32, cutoff_sqr: f32 },
    /// Remember the current position as the previous one.
    CopyVertexB { copy_pos: u32 },
    /// Slow down particles in a range of speeds.
    Damping { damping: Vec3, v_low_sqr: f32, v_high_sqr: f32 },
    /// A shock wave travelling out from the centre.
    Explosion { center: Placed<Vec3>, velocity: f32, magnitude: f32, stdev: f32, age: f32, epsilon: f32 },
    /// Accelerate towards the next particle in the pool.
    Follow(Pull),
    /// Accelerate towards every other particle.
    Gravitate(Pull),
    /// Accelerate in one direction. The direction never turns, even with `ALLOW_ROTATE`, as in C++.
    Gravity { direction: Vec3 },
    /// Accelerate particles near the centre in a random direction from `acc`.
    Jet { center: Placed<Vec3>, acc: Placed<Domain>, pull: Pull },
    /// Kill particles by age.
    KillOld { age_limit: f32, kill_less_than: u32 },
    /// Take on the velocity of nearby particles.
    MatchVelocity(Pull),
    /// Move by velocity, and age.
    Move,
    /// Accelerate towards a line.
    OrbitLine { p: Placed<Vec3>, axis: Placed<Vec3>, pull: Pull },
    /// Accelerate towards a point.
    OrbitPoint { center: Placed<Vec3>, pull: Pull },
    RandomAccel { domain: Placed<Domain> },
    RandomDisplace { domain: Placed<Domain> },
    RandomVelocity { domain: Placed<Domain> },
    /// Return to the previous positions within `time_left`.
    Restore { time_left: f32 },
    /// Accelerate away from the centre.
    Scatter { center: Placed<Vec3>, pull: Pull },
    /// Kill particles by position.
    Sink { kill_inside: u32, position: Placed<Domain> },
    /// Kill particles by velocity.
    SinkVelocity { kill_inside: u32, velocity: Placed<Domain> },
    /// Create particles.
    Source(Box<Source>),
    SpeedLimit { min: f32, max: f32 },
    /// Fade towards a colour during part of a particle's life.
    TargetColor { color: Vec3, alpha: f32, scale: f32, time_from: f32, time_to: f32 },
    TargetSize { size: Vec3, scale: Vec3 },
    TargetRotate { rot: Vec3, scale: f32 },
    TargetVelocity { velocity: Placed<Vec3>, scale: f32 },
    /// Swirl around an axis.
    Vortex { center: Placed<Vec3>, axis: Placed<Vec3>, pull: Pull },
    /// Push around with noise, keeping the speed.
    Turbulence { frequency: f32, octaves: i32, magnitude: f32, epsilon: f32, offset: Vec3, age: f32 },
}

/// One action of a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    /// See [`action_flags`].
    pub flags: u32,
    /// The type number stored with the action, one of [`action_type`]. Two kinds go by two
    /// numbers, so it is kept for saving.
    pub type_id: u32,
    pub kind: Kind,
}

/// The inverse of the frame `u`, `v`, `u × v`: dotting an offset with the two results gives its
/// position along `u` and `v`.
fn plane_inverse(u: Vec3, v: Vec3) -> (Vec3, Vec3) {
    let w = u.cross(v);
    let det = 1.0
        / (w.z * u.x * v.y - w.z * u.y * v.x - u.z * w.x * v.y - u.x * v.z * w.y + v.z * w.x * u.y + u.z * v.x * w.y);
    // written out in C++, with the same operations as a cross product
    (v.cross(w) * det, u.cross(w) * -det)
}

/// Where a particle moving by `step` crosses the plane `normal · p + d = 0` this step, as an
/// offset from `origin`, with the time of the crossing. `None` if it stays on its side.
#[inline]
fn cross_plane(m: &Particle, step: Vec3, normal: Vec3, d: f32, origin: Vec3) -> Option<(f32, Vec3)> {
    let old = m.pos.dot(normal) + d;
    let new = (m.pos + step).dot(normal) + d;
    if old * new >= 0.0 {
        return None;
    }
    let t = -old / normal.dot(m.vel);
    Some((t, (m.pos + m.vel * t) - origin))
}

/// Blends a push `s` into the direction of `vel`, keeping its speed.
#[inline]
fn steer(vel: Vec3, s: Vec3, strength: f32) -> Vec3 {
    let speed = vel.length();
    let turned = s * strength + vel / speed;
    turned * (speed / turned.length())
}

/// From `offset` to the nearest point on the line through the origin along the unit vector `n`.
#[inline]
fn to_line(offset: Vec3, n: Vec3) -> Vec3 {
    n * n.dot(offset) - offset
}

fn avoid<D: Dice>(e: &mut Effect, _cx: &mut Context<D>, dom: &Domain, dt_: f32, look_ahead: f32, magnitude: f32, epsilon: f32) {
    let magdt = magnitude * dt_;
    let particles = e.particles_mut();
    match dom.kind {
        dt::PLANE => {
            for m in particles {
                let dist = m.pos.dot(dom.p2) + dom.radius1;
                if !(look_ahead < P_MAXFLOAT) || dist < look_ahead {
                    m.vel = steer(m.vel, dom.p2, magdt / (dist * dist + epsilon));
                }
            }
        }
        dt::RECTANGLE | dt::TRIANGLE => {
            let triangle = dom.kind == dt::TRIANGLE;
            let (u, v) = (dom.u, dom.v);
            let un = u / dom.radius1_sqr;
            let vn = v / dom.radius2_sqr;
            // the third edge of a triangle
            let fnorm = (v - u).normalize_safe();
            let (s1, s2) = plane_inverse(u, v);
            for m in particles {
                let step = m.vel * dt_ * look_ahead;
                let Some((t, offset)) = cross_plane(m, step, dom.p2, dom.radius1, dom.p1) else { continue };
                let (upos, vpos) = (offset.dot(s1), offset.dot(s2));
                if upos < 0.0 || vpos < 0.0 {
                    continue;
                }
                if if triangle { upos + vpos > 1.0 } else { upos > 1.0 || vpos > 1.0 } {
                    continue;
                }
                // head for the nearest edge
                let to_u = to_line(offset, un);
                let to_v = to_line(offset, vn);
                let (u2, v2) = (to_u.length2(), to_v.length2());
                // C++ measures the rectangle's third and fourth edge both along `u`, so they are
                // always the same and one is enough
                let to_f = if triangle { to_line(offset - u, fnorm) } else { to_line((u + v) - offset, un) };
                let f2 = to_f.length2();
                let s = if u2 <= v2 && u2 <= f2 {
                    to_u
                } else if v2 <= f2 {
                    to_v
                } else {
                    to_f
                };
                m.vel = steer(m.vel, s.normalize_safe(), magdt / (t * t + epsilon));
            }
        }
        dt::DISC => {
            let (outer, inner) = (dom.radius1 * dom.radius1, dom.radius2 * dom.radius2);
            for m in particles {
                let step = m.vel * dt_ * look_ahead;
                // for a disc radius1_sqr is the plane distance
                let Some((t, offset)) = cross_plane(m, step, dom.p2, dom.radius1_sqr, dom.p1) else { continue };
                let r2 = offset.length2();
                if r2 > outer || r2 < inner {
                    continue;
                }
                m.vel = steer(m.vel, offset.normalize_safe(), magdt / (t * t + epsilon));
            }
        }
        dt::SPHERE => {
            let r2 = dom.radius1 * dom.radius1;
            for m in particles {
                let speed = m.vel.length();
                let dir = m.vel / speed;
                let l = dom.p1 - m.pos;
                let v = l.dot(dir);
                let disc = r2 - l.dot(l) + v * v;
                if disc < 0.0 {
                    continue; // not heading for it
                }
                let t = v - disc.sqrt();
                if t < 0.0 || t > speed * look_ahead {
                    continue;
                }
                let c = dir.cross(l).normalize_safe();
                m.vel = steer(m.vel, dir.cross(c), magdt / (t * t + epsilon));
            }
        }
        _ => {}
    }
}

fn bounce<D: Dice>(e: &mut Effect, cx: &mut Context<D>, dom: &Domain, dt_: f32, one_minus_friction: f32, resilience: f32, cutoff_sqr: f32) {
    // the velocity after hitting a surface: `vn` is the part of `vel` along its normal
    let reflect = |vel: Vec3, vn: Vec3| {
        let vt = vel - vn;
        // no friction for slow sliding
        if vt.length2() <= cutoff_sqr {
            vt - vn * resilience
        } else {
            vt * one_minus_friction - vn * resilience
        }
    };
    let particles = e.particles_mut();
    match dom.kind {
        dt::TRIANGLE | dt::RECTANGLE => {
            let triangle = dom.kind == dt::TRIANGLE;
            let (s1, s2) = plane_inverse(dom.u, dom.v);
            for m in particles {
                let Some((_, offset)) = cross_plane(m, m.vel * dt_, dom.p2, dom.radius1, dom.p1) else { continue };
                let (upos, vpos) = (offset.dot(s1), offset.dot(s2));
                if upos < 0.0 || vpos < 0.0 {
                    continue;
                }
                if if triangle { upos + vpos > 1.0 } else { upos > 1.0 || vpos > 1.0 } {
                    continue;
                }
                m.vel = reflect(m.vel, dom.p2 * dom.p2.dot(m.vel));
            }
        }
        dt::DISC => {
            let (outer, inner) = (dom.radius1 * dom.radius1, dom.radius2 * dom.radius2);
            for m in particles {
                let Some((_, offset)) = cross_plane(m, m.vel * dt_, dom.p2, dom.radius1_sqr, dom.p1) else { continue };
                let r2 = offset.length2();
                if r2 > outer || r2 < inner {
                    continue;
                }
                m.vel = reflect(m.vel, dom.p2 * dom.p2.dot(m.vel));
            }
        }
        dt::PLANE => {
            for m in particles {
                if cross_plane(m, m.vel * dt_, dom.p2, dom.radius1, dom.p1).is_some() {
                    m.vel = reflect(m.vel, dom.p2 * m.vel.dot(dom.p2));
                }
            }
        }
        dt::SPHERE => {
            for m in particles {
                if !dom.within(m.pos + m.vel * dt_, cx) {
                    continue;
                }
                let n = (m.pos - dom.p1).normalize_safe();
                let nmag = m.vel.dot(n);
                let vn = n * nmag;
                if !dom.within(m.pos, cx) {
                    m.vel = reflect(m.vel, vn);
                } else if nmag < 0.0 {
                    // already inside and heading further in: push it out
                    m.vel = (m.vel - vn) - vn;
                }
            }
        }
        _ => {}
    }
}

/// Runs `f` on every pair of particles, the earlier one first.
fn for_each_pair(particles: &mut [Particle], mut f: impl FnMut(&mut Particle, &mut Particle)) {
    for i in 0..particles.len() {
        let (head, tail) = particles.split_at_mut(i + 1);
        for other in tail {
            f(&mut head[i], other);
        }
    }
}

fn vortex(particles: &mut [Particle], center: Vec3, axis: Vec3, pull: &Pull, dt_: f32) {
    let magdt = pull.magnitude * dt_;
    let limit = pull.limit();
    for m in particles {
        let offset = m.pos - center;
        let r2 = offset.length2();
        if limit.is_some_and(|l| r2 > l) {
            continue;
        }
        let r = r2.sqrt();
        let dir = offset / r;
        // the parts along the axis (w) and across it (u), and the third direction (v)
        let w = axis * dir.dot(axis);
        let u = dir - w;
        let v = axis.cross(u);
        let theta = magdt / (r2 + pull.epsilon);
        let (s, c) = (theta.sin(), theta.cos());
        m.pos = (u * c + v * s + w) * r + center;
    }
}

fn restore(particles: &mut [Particle], t: f32, dt_: f32) {
    if t <= 0.0 {
        for m in particles {
            m.pos = m.pos_b;
            m.vel = Vec3::default();
        }
        return;
    }
    let b_scale = dt_ * 2.0 / (t * t);
    let a_scale = dt_ * dt_ * 3.0 / (t * t * t);
    // follows a curve that arrives at `goal` with no speed after `t`
    let axis = |vel: &mut f32, goal: f32, pos: f32| {
        let b = (-2.0 * t * *vel + 3.0 * goal - 3.0 * pos) * b_scale;
        let a = (t * *vel - goal - goal + pos + pos) * a_scale;
        *vel += a + b;
    };
    for m in particles {
        axis(&mut m.vel.x, m.pos_b.x, m.pos.x);
        axis(&mut m.vel.y, m.pos_b.y, m.pos.y);
        axis(&mut m.vel.z, m.pos_b.z, m.pos.z);
    }
}

fn emit<D: Dice>(e: &mut Effect, cx: &mut Context<D>, flags: u32, s: &Source, dt_: f32) {
    if flags & fl::SILENT != 0 {
        return;
    }
    let mut rate = trunc_i32((s.rate * dt_).floor());
    // the fraction of a particle becomes a chance of one more
    if cx.unit() < s.rate * dt_ - rate as f32 {
        rate = rate.wrapping_add(1);
    }
    let (count, max) = (e.count as u32, e.max as u32);
    if count.wrapping_add(rate as u32) > max {
        rate = max.wrapping_sub(count) as i32;
    }
    for _ in 0..rate {
        let pos = s.position.world.generate(cx);
        let mut size = s.size.generate(cx);
        if flags & fl::SINGLE_SIZE != 0 {
            size = v3(size.x, size.x, size.x);
        }
        let rot = s.rot.generate(cx).x;
        let vel = s.velocity.world.generate(cx) + s.parent_vel;
        let col = s.color.generate(cx);
        let age = s.age + cx.normal(s.age_sigma);
        // without the flag C++ passes a vector it never set
        let pos_b = if flags & fl::VERTEX_B_TRACKS != 0 { pos } else { Vec3::default() };
        e.add(cx, pos, pos_b, size, rot, vel, color_argb(s.alpha, col.x, col.y, col.z), age);
    }
}

#[allow(clippy::too_many_arguments)]
fn target_color(particles: &mut [Particle], color: Vec3, alpha: f32, scale: f32, from: f32, to: f32, dt_: f32) {
    const STEP_DEFAULT: f32 = 0.033;
    let coeff = STEP_DEFAULT / dt_;
    let t = scale * STEP_DEFAULT;
    let inv = 1.0 - t;
    let target = F4::new(color.x * t, color.y * t, color.z * t, alpha * t);
    for m in particles {
        if m.age < from || m.age > to {
            continue;
        }
        let old = F4::of::<{ word::COLOR }>(m);
        let new = (old * F4::all(inv) + target).through_color();
        (old - (old - new) / F4::all(coeff)).store_all::<{ word::COLOR }>(m);
    }
}

#[allow(clippy::too_many_arguments)]
fn turbulence(particles: &mut [Particle], noise: &Noise, frequency: f32, octaves: i32, magnitude: f32, epsilon: f32, drift: Vec3) {
    for m in particles {
        let p = m.pos + drift;
        // the noise here and a step along each axis, for its slope
        let (x, y, z) = (p.x, p.y, p.z);
        let points = [F4::new(x, x + epsilon, x, x), F4::new(y, y, y + epsilon, y), F4::new(z, z, z, z + epsilon)];
        let [d, dx, dy, dz] = noise.fractal_sum(points, frequency, octaves).to_array();
        let push = v3(dx - d, dy - d, dz - d) * magnitude;
        // summed in the order of the C++ vector code: x, z, y
        let speed = |v: Vec3| (v.x * v.x + v.z * v.z + v.y * v.y).sqrt();
        let vel = m.vel + push;
        m.vel = vel * (speed(m.vel) / speed(vel));
    }
}

impl Action {
    /// Runs the action on every particle. `life` is how long particles live, as far as known:
    /// `KillOld` sets it and `TargetColor` uses it.
    pub fn execute<D: Dice>(&mut self, e: &mut Effect, cx: &mut Context<D>, dt_: f32, life: &mut f32) {
        match &mut self.kind {
            Kind::Avoid { position, look_ahead, magnitude, epsilon } => {
                avoid(e, cx, &position.world, dt_, *look_ahead, *magnitude, *epsilon)
            }
            Kind::Bounce { position, one_minus_friction, resilience, cutoff_sqr } => {
                bounce(e, cx, &position.world, dt_, *one_minus_friction, *resilience, *cutoff_sqr)
            }
            Kind::CopyVertexB { copy_pos } => {
                if *copy_pos != 0 {
                    for m in e.particles_mut() {
                        m.pos_b = m.pos;
                    }
                }
            }
            Kind::Damping { damping, v_low_sqr, v_high_sqr } => {
                let one = v3(1.0, 1.0, 1.0);
                let scale = one - (one - *damping) * dt_;
                for m in e.particles_mut() {
                    let v2 = m.vel.length2();
                    if v2 >= *v_low_sqr && v2 <= *v_high_sqr {
                        m.vel = v3(m.vel.x * scale.x, m.vel.y * scale.y, m.vel.z * scale.z);
                    }
                }
            }
            Kind::Explosion { center, velocity, magnitude, stdev, age, epsilon } => {
                let radius = *velocity * *age;
                let magdt = *magnitude * dt_;
                let one_over_sigma = 1.0 / *stdev;
                let in_exp = -0.5 * (one_over_sigma * one_over_sigma);
                let out_exp = ONE_OVER_SQRT_2PI * one_over_sigma;
                for m in e.particles_mut() {
                    let dir = m.pos - center.world;
                    let dist2 = dir.length2();
                    let dist = dist2.sqrt();
                    let from_wave = radius - dist;
                    let gd = (from_wave * from_wave * in_exp).exp() * out_exp;
                    m.vel += dir * (gd * magdt / ((dist + EPS) * (dist2 + *epsilon)));
                }
                *age += dt_;
            }
            Kind::Follow(pull) => {
                let magdt = pull.magnitude * dt_;
                let limit = pull.limit();
                let particles = e.particles_mut();
                // C++ runs off the end of the pool when it is empty; here nothing happens
                for i in 1..particles.len() {
                    let to_next = particles[i].pos - particles[i - 1].pos;
                    let r2 = to_next.length2();
                    if in_reach(r2, limit) {
                        particles[i - 1].vel += to_next * (magdt / (r2.sqrt() * (r2 + pull.epsilon)));
                    }
                }
            }
            Kind::Gravitate(pull) => {
                let magdt = pull.magnitude * dt_;
                let limit = pull.limit();
                for_each_pair(e.particles_mut(), |m, mj| {
                    let to_other = mj.pos - m.pos;
                    let r2 = to_other.length2() + EPS_S;
                    if in_reach(r2, limit) {
                        let acc = to_other * (magdt / (r2.sqrt() * (r2 + pull.epsilon)));
                        m.vel += acc;
                        mj.vel -= acc;
                    }
                });
            }
            Kind::Gravity { direction } => {
                let step = *direction * dt_;
                for m in e.particles_mut() {
                    m.vel += step;
                }
            }
            Kind::Jet { center, acc, pull } => {
                let magdt = pull.magnitude * dt_;
                let limit = pull.limit();
                for m in e.particles_mut() {
                    let r2 = (m.pos - center.world).length2();
                    if in_reach(r2, limit) {
                        m.vel += acc.world.generate(cx) * (magdt / (r2 + pull.epsilon));
                    }
                }
            }
            Kind::KillOld { age_limit, kill_less_than } => {
                *life = *age_limit;
                e.remove_if(cx, |m, _| (m.age < *age_limit) as u32 == *kill_less_than);
            }
            Kind::MatchVelocity(pull) => {
                let magdt = pull.magnitude * dt_;
                let limit = pull.limit();
                for_each_pair(e.particles_mut(), |m, mj| {
                    let r2 = (mj.pos - m.pos).length2();
                    if in_reach(r2, limit) {
                        let acc = mj.vel * (magdt / (r2 + pull.epsilon));
                        m.vel += acc;
                        mj.vel -= acc;
                    }
                });
            }
            Kind::Move => {
                for m in e.particles_mut() {
                    m.age += dt_;
                    m.pos_b = m.pos;
                    m.pos += m.vel * dt_;
                }
            }
            Kind::OrbitLine { p, axis, pull } => {
                let magdt = pull.magnitude * dt_;
                let limit = pull.limit();
                for m in e.particles_mut() {
                    let f = m.pos - p.world;
                    let into = axis.world * f.dot(axis.world) - f;
                    let r2 = into.length2();
                    if in_reach(r2, limit) {
                        m.vel += into * (magdt / (r2.sqrt() + (r2 + pull.epsilon)));
                    }
                }
            }
            Kind::OrbitPoint { center, pull } => {
                let magdt = pull.magnitude * dt_;
                let limit = pull.limit();
                for m in e.particles_mut() {
                    let dir = center.world - m.pos;
                    let r2 = dir.length2();
                    if in_reach(r2, limit) {
                        m.vel += dir * (magdt / (r2.sqrt() + (r2 + pull.epsilon)));
                    }
                }
            }
            Kind::RandomAccel { domain } => {
                for m in e.particles_mut() {
                    m.vel += domain.world.generate(cx) * dt_;
                }
            }
            Kind::RandomDisplace { domain } => {
                for m in e.particles_mut() {
                    m.pos += domain.world.generate(cx) * dt_;
                }
            }
            Kind::RandomVelocity { domain } => {
                for m in e.particles_mut() {
                    m.vel = domain.world.generate(cx);
                }
            }
            Kind::Restore { time_left } => {
                restore(e.particles_mut(), *time_left, dt_);
                *time_left -= dt_;
            }
            Kind::Scatter { center, pull } => {
                let magdt = pull.magnitude * dt_;
                let limit = pull.limit();
                for m in e.particles_mut() {
                    let dir = m.pos - center.world;
                    let r2 = dir.length2();
                    if in_reach(r2, limit) {
                        m.vel += dir / r2.sqrt() * (magdt / (r2 + pull.epsilon));
                    }
                }
            }
            Kind::Sink { kill_inside, position } => {
                e.remove_if(cx, |m, cx| position.world.within(m.pos, cx) as u32 == *kill_inside);
            }
            Kind::SinkVelocity { kill_inside, velocity } => {
                e.remove_if(cx, |m, cx| velocity.world.within(m.vel, cx) as u32 == *kill_inside);
            }
            Kind::Source(source) => emit(e, cx, self.flags, source, dt_),
            Kind::SpeedLimit { min, max } => {
                let (min_sqr, max_sqr) = (*min * *min, *max * *max);
                for m in e.particles_mut() {
                    let v2 = m.vel.length2();
                    if v2 < min_sqr && v2 != 0.0 {
                        m.vel *= *min / v2.sqrt();
                    } else if v2 > max_sqr {
                        m.vel *= *max / v2.sqrt();
                    }
                }
            }
            Kind::TargetColor { color, alpha, scale, time_from, time_to } => {
                target_color(e.particles_mut(), *color, *alpha, *scale, *time_from * *life, *time_to * *life, dt_)
            }
            Kind::TargetSize { size, scale } => {
                let scale = *scale * dt_;
                for m in e.particles_mut() {
                    let dif = *size - m.size;
                    m.size += v3(dif.x * scale.x, dif.y * scale.y, dif.z * scale.z);
                }
            }
            Kind::TargetRotate { rot, scale } => {
                let scale = *scale * dt_;
                let r = rot.x.abs();
                for m in e.particles_mut() {
                    let sign = if m.rot >= 0.0 { scale } else { -scale };
                    m.rot += (r - m.rot.abs()) * sign;
                }
            }
            Kind::TargetVelocity { velocity, scale } => {
                let scale = *scale * dt_;
                for m in e.particles_mut() {
                    m.vel += (velocity.world - m.vel) * scale;
                }
            }
            Kind::Vortex { center, axis, pull } => vortex(e.particles_mut(), center.world, axis.world, pull, dt_),
            Kind::Turbulence { frequency, octaves, magnitude, epsilon, offset, age } => {
                let noise = cx.noise.get_or_init(|| Noise::new(cx.dice));
                *age += dt_;
                turbulence(
                    e.particles_mut(),
                    noise,
                    *frequency,
                    *octaves,
                    *magnitude * cx.update_coeff,
                    *epsilon,
                    *offset * *age,
                );
            }
        }
    }

    /// Moves the action with its parent.
    pub fn transform(&mut self, m: &Matrix) {
        match &mut self.kind {
            Kind::Avoid { position, .. } | Kind::Bounce { position, .. } | Kind::Sink { position, .. } => {
                position.move_points(m)
            }
            Kind::SinkVelocity { velocity, .. } => velocity.move_dirs(m),
            Kind::Explosion { center, .. } | Kind::OrbitPoint { center, .. } | Kind::Scatter { center, .. } => {
                center.move_point(m)
            }
            Kind::Jet { center, acc, .. } => {
                center.move_point(m);
                acc.move_dirs(m);
            }
            Kind::OrbitLine { p: point, axis, .. } | Kind::Vortex { center: point, axis, .. } => {
                point.move_point(m);
                axis.move_dir(m);
            }
            Kind::RandomAccel { domain } | Kind::RandomDisplace { domain } | Kind::RandomVelocity { domain } => {
                domain.move_dirs(m)
            }
            Kind::Source(s) => {
                s.position.move_points(m);
                s.velocity.move_dirs(m);
            }
            Kind::TargetVelocity { velocity, .. } => velocity.move_dir(m),
            Kind::CopyVertexB { .. }
            | Kind::Damping { .. }
            | Kind::Follow(_)
            | Kind::Gravitate(_)
            | Kind::Gravity { .. }
            | Kind::KillOld { .. }
            | Kind::MatchVelocity(_)
            | Kind::Move
            | Kind::Restore { .. }
            | Kind::SpeedLimit { .. }
            | Kind::TargetColor { .. }
            | Kind::TargetSize { .. }
            | Kind::TargetRotate { .. }
            | Kind::Turbulence { .. } => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Reading and writing

/// Why an action list could not be read. The C++ reads on regardless, past the end of the data
/// or through a bad pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The data ends inside an action.
    Truncated,
    /// No such action type.
    UnknownAction(u32),
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn u32(&mut self) -> Result<u32, LoadError> {
        let (head, rest) = self.0.split_first_chunk::<4>().ok_or(LoadError::Truncated)?;
        self.0 = rest;
        Ok(u32::from_le_bytes(*head))
    }

    fn f32(&mut self) -> Result<f32, LoadError> {
        self.u32().map(f32::from_bits)
    }

    fn vec3(&mut self) -> Result<Vec3, LoadError> {
        Ok(v3(self.f32()?, self.f32()?, self.f32()?))
    }

    fn domain(&mut self) -> Result<Domain, LoadError> {
        Ok(Domain {
            kind: self.u32()?,
            p1: self.vec3()?,
            p2: self.vec3()?,
            u: self.vec3()?,
            v: self.vec3()?,
            radius1: self.f32()?,
            radius2: self.f32()?,
            radius1_sqr: self.f32()?,
            radius2_sqr: self.f32()?,
        })
    }

    fn placed_vec3(&mut self) -> Result<Placed<Vec3>, LoadError> {
        self.vec3().map(Placed::new)
    }

    fn placed_domain(&mut self) -> Result<Placed<Domain>, LoadError> {
        self.domain().map(Placed::new)
    }

    fn pull(&mut self) -> Result<Pull, LoadError> {
        Ok(Pull { magnitude: self.f32()?, epsilon: self.f32()?, max_radius: self.f32()? })
    }
}

struct Writer<'a>(&'a mut Vec<u8>);

impl Writer<'_> {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn f32s(&mut self, v: &[f32]) {
        for f in v {
            self.u32(f.to_bits());
        }
    }

    fn vec3(&mut self, v: Vec3) {
        self.f32s(&[v.x, v.y, v.z]);
    }

    fn domain(&mut self, d: &Domain) {
        self.u32(d.kind);
        for v in [d.p1, d.p2, d.u, d.v] {
            self.vec3(v);
        }
        self.f32s(&[d.radius1, d.radius2, d.radius1_sqr, d.radius2_sqr]);
    }

    fn pull(&mut self, p: &Pull) {
        self.f32s(&[p.magnitude, p.epsilon, p.max_radius]);
    }
}

impl Action {
    /// Reads one action: the type number that picks the kind, then what `ParticleAction::Load`
    /// reads, which starts with the flags and the type number again.
    fn load(r: &mut Reader) -> Result<Action, LoadError> {
        let kind_id = r.u32()?;
        let flags = r.u32()?;
        let type_id = r.u32()?;
        // fields are evaluated in the order written, which is the order in the file
        let kind = match kind_id {
            at::AVOID => {
                Kind::Avoid { position: r.placed_domain()?, look_ahead: r.f32()?, magnitude: r.f32()?, epsilon: r.f32()? }
            }
            at::BOUNCE => Kind::Bounce {
                position: r.placed_domain()?,
                one_minus_friction: r.f32()?,
                resilience: r.f32()?,
                cutoff_sqr: r.f32()?,
            },
            at::COPY_VERTEX_B => Kind::CopyVertexB { copy_pos: r.u32()? },
            at::DAMPING => Kind::Damping { damping: r.vec3()?, v_low_sqr: r.f32()?, v_high_sqr: r.f32()? },
            at::EXPLOSION => Kind::Explosion {
                center: r.placed_vec3()?,
                velocity: r.f32()?,
                magnitude: r.f32()?,
                stdev: r.f32()?,
                age: r.f32()?,
                epsilon: r.f32()?,
            },
            at::FOLLOW => Kind::Follow(r.pull()?),
            at::GRAVITATE => Kind::Gravitate(r.pull()?),
            at::GRAVITY => Kind::Gravity { direction: r.vec3()? },
            at::JET => Kind::Jet { center: r.placed_vec3()?, acc: r.placed_domain()?, pull: r.pull()? },
            at::KILL_OLD => Kind::KillOld { age_limit: r.f32()?, kill_less_than: r.u32()? },
            at::MATCH_VELOCITY => Kind::MatchVelocity(r.pull()?),
            at::MOVE => Kind::Move,
            at::ORBIT_LINE => Kind::OrbitLine { p: r.placed_vec3()?, axis: r.placed_vec3()?, pull: r.pull()? },
            at::ORBIT_POINT => Kind::OrbitPoint { center: r.placed_vec3()?, pull: r.pull()? },
            at::RANDOM_ACCEL => Kind::RandomAccel { domain: r.placed_domain()? },
            at::RANDOM_DISPLACE => Kind::RandomDisplace { domain: r.placed_domain()? },
            at::RANDOM_VELOCITY => Kind::RandomVelocity { domain: r.placed_domain()? },
            at::RESTORE => Kind::Restore { time_left: r.f32()? },
            at::SCATTER => Kind::Scatter { center: r.placed_vec3()?, pull: r.pull()? },
            at::SINK => Kind::Sink { kill_inside: r.u32()?, position: r.placed_domain()? },
            at::SINK_VELOCITY => Kind::SinkVelocity { kill_inside: r.u32()?, velocity: r.placed_domain()? },
            at::SOURCE => Kind::Source(Box::new(Source {
                position: r.placed_domain()?,
                velocity: r.placed_domain()?,
                rot: r.domain()?,
                size: r.domain()?,
                color: r.domain()?,
                alpha: r.f32()?,
                rate: r.f32()?,
                age: r.f32()?,
                age_sigma: r.f32()?,
                parent_vel: r.vec3()?,
                parent_motion: r.f32()?,
            })),
            at::SPEED_LIMIT => Kind::SpeedLimit { min: r.f32()?, max: r.f32()? },
            at::TARGET_COLOR => Kind::TargetColor {
                color: r.vec3()?,
                alpha: r.f32()?,
                scale: r.f32()?,
                time_from: r.f32()?,
                time_to: r.f32()?,
            },
            at::TARGET_SIZE => Kind::TargetSize { size: r.vec3()?, scale: r.vec3()? },
            at::TARGET_ROTATE | at::TARGET_ROTATE_D => Kind::TargetRotate { rot: r.vec3()?, scale: r.f32()? },
            at::TARGET_VELOCITY | at::TARGET_VELOCITY_D => {
                Kind::TargetVelocity { velocity: r.placed_vec3()?, scale: r.f32()? }
            }
            at::VORTEX => Kind::Vortex { center: r.placed_vec3()?, axis: r.placed_vec3()?, pull: r.pull()? },
            at::TURBULENCE => Kind::Turbulence {
                frequency: r.f32()?,
                octaves: r.u32()? as i32,
                magnitude: r.f32()?,
                epsilon: r.f32()?,
                offset: r.vec3()?,
                // not in the file, and not set by C++ until the effect is played
                age: 0.0,
            },
            other => return Err(LoadError::UnknownAction(other)),
        };
        Ok(Action { flags, type_id, kind })
    }

    /// Calls `f` for every domain as it is now.
    fn for_each_domain(&mut self, mut f: impl FnMut(&mut Domain)) {
        match &mut self.kind {
            Kind::Avoid { position: d, .. }
            | Kind::Bounce { position: d, .. }
            | Kind::Jet { acc: d, .. }
            | Kind::RandomAccel { domain: d }
            | Kind::RandomDisplace { domain: d }
            | Kind::RandomVelocity { domain: d }
            | Kind::Sink { position: d, .. }
            | Kind::SinkVelocity { velocity: d, .. } => f(&mut d.world),
            Kind::Source(s) => {
                [&mut s.position.world, &mut s.velocity.world, &mut s.rot, &mut s.size, &mut s.color].into_iter().for_each(f)
            }
            _ => {}
        }
    }

    /// `ParticleAction::Save`. Writes where things are now, not where they were loaded.
    fn save(&self, w: &mut Writer) {
        w.u32(self.flags);
        w.u32(self.type_id);
        match &self.kind {
            Kind::Avoid { position, look_ahead, magnitude, epsilon } => {
                w.domain(&position.world);
                w.f32s(&[*look_ahead, *magnitude, *epsilon]);
            }
            Kind::Bounce { position, one_minus_friction, resilience, cutoff_sqr } => {
                w.domain(&position.world);
                w.f32s(&[*one_minus_friction, *resilience, *cutoff_sqr]);
            }
            Kind::CopyVertexB { copy_pos } => w.u32(*copy_pos),
            Kind::Damping { damping, v_low_sqr, v_high_sqr } => {
                w.vec3(*damping);
                w.f32s(&[*v_low_sqr, *v_high_sqr]);
            }
            Kind::Explosion { center, velocity, magnitude, stdev, age, epsilon } => {
                w.vec3(center.world);
                w.f32s(&[*velocity, *magnitude, *stdev, *age, *epsilon]);
            }
            Kind::Follow(pull) | Kind::Gravitate(pull) | Kind::MatchVelocity(pull) => w.pull(pull),
            Kind::Gravity { direction } => w.vec3(*direction),
            Kind::Jet { center, acc, pull } => {
                w.vec3(center.world);
                w.domain(&acc.world);
                w.pull(pull);
            }
            Kind::KillOld { age_limit, kill_less_than } => {
                w.f32s(&[*age_limit]);
                w.u32(*kill_less_than);
            }
            Kind::Move => {}
            Kind::OrbitLine { p: point, axis, pull } | Kind::Vortex { center: point, axis, pull } => {
                w.vec3(point.world);
                w.vec3(axis.world);
                w.pull(pull);
            }
            Kind::OrbitPoint { center, pull } | Kind::Scatter { center, pull } => {
                w.vec3(center.world);
                w.pull(pull);
            }
            Kind::RandomAccel { domain } | Kind::RandomDisplace { domain } | Kind::RandomVelocity { domain } => {
                w.domain(&domain.world)
            }
            Kind::Restore { time_left } => w.f32s(&[*time_left]),
            Kind::Sink { kill_inside, position: domain } | Kind::SinkVelocity { kill_inside, velocity: domain } => {
                w.u32(*kill_inside);
                w.domain(&domain.world);
            }
            Kind::Source(s) => {
                for d in [&s.position.world, &s.velocity.world, &s.rot, &s.size, &s.color] {
                    w.domain(d);
                }
                w.f32s(&[s.alpha, s.rate, s.age, s.age_sigma]);
                w.vec3(s.parent_vel);
                w.f32s(&[s.parent_motion]);
            }
            Kind::SpeedLimit { min, max } => w.f32s(&[*min, *max]),
            Kind::TargetColor { color, alpha, scale, time_from, time_to } => {
                w.vec3(*color);
                w.f32s(&[*alpha, *scale, *time_from, *time_to]);
            }
            Kind::TargetSize { size, scale } => {
                w.vec3(*size);
                w.vec3(*scale);
            }
            Kind::TargetRotate { rot, scale } => {
                w.vec3(*rot);
                w.f32s(&[*scale]);
            }
            Kind::TargetVelocity { velocity, scale } => {
                w.vec3(velocity.world);
                w.f32s(&[*scale]);
            }
            Kind::Turbulence { frequency, octaves, magnitude, epsilon, offset, .. } => {
                w.f32s(&[*frequency]);
                w.u32(*octaves as u32);
                w.f32s(&[*magnitude, *epsilon]);
                w.vec3(*offset);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Action lists

/// `ParticleActions`, with what `CParticleManager` does to one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionList {
    pub actions: Vec<Action>,
}

/// What [`ActionList::compare`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    /// The same bytes.
    Same,
    /// Only fields differ that a domain of that kind has no use for.
    OnlyUnused,
    /// This action is the first that differs.
    Different(usize),
}

impl ActionList {
    /// `LoadActions`: reads the action list chunk of an effect. Empty data is an empty list,
    /// and data after the last action is ignored.
    pub fn load(data: &[u8]) -> Result<ActionList, LoadError> {
        let mut list = ActionList::default();
        if !data.is_empty() {
            let mut r = Reader(data);
            for _ in 0..r.u32()? {
                list.actions.push(Action::load(&mut r)?);
            }
        }
        Ok(list)
    }

    /// `SaveActions`. Leaves out the type number in front of each action, so [`load`] cannot
    /// read the result back, as in C++.
    ///
    /// [`load`]: ActionList::load
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut w = Writer(&mut out);
        w.u32(self.actions.len() as u32);
        for a in &self.actions {
            a.save(&mut w);
        }
        out
    }

    /// Compares two action lists as effects hold them, for the check mode of the engine.
    pub fn compare(a: &[u8], b: &[u8]) -> Comparison {
        if a == b {
            return Comparison::Same;
        }
        let (Ok(a), Ok(b)) = (ActionList::load(a), ActionList::load(b)) else { return Comparison::Different(0) };
        let bytes = |mut action: Action| {
            action.for_each_domain(Domain::clear_unused);
            let mut out = Vec::new();
            action.save(&mut Writer(&mut out));
            out
        };
        let (count, other) = (a.actions.len(), b.actions.len());
        let differs = a.actions.into_iter().zip(b.actions).position(|(a, b)| bytes(a) != bytes(b));
        match differs {
            Some(i) => Comparison::Different(i),
            None if count != other => Comparison::Different(count.min(other)),
            None => Comparison::OnlyUnused,
        }
    }

    /// `PlayEffect`: switches the sources on and restarts the clocks.
    pub fn play(&mut self) {
        for a in &mut self.actions {
            match &mut a.kind {
                Kind::Source(_) => a.flags &= !fl::SILENT,
                Kind::Explosion { age, .. } | Kind::Turbulence { age, .. } => *age = 0.0,
                _ => {}
            }
        }
    }

    /// The part of `StopEffect` that switches the sources off.
    pub fn stop(&mut self) {
        for a in &mut self.actions {
            if let Kind::Source(_) = a.kind {
                a.flags |= fl::SILENT;
            }
        }
    }

    /// `Transform`: moves the actions to where the parent is now.
    pub fn transform(&mut self, full: &Matrix, velocity: Vec3) {
        let only_move = full.translation();
        for a in &mut self.actions {
            a.transform(if a.flags & fl::ALLOW_ROTATE != 0 { full } else { &only_move });
            if let Kind::Source(s) = &mut a.kind {
                s.parent_vel = velocity * s.parent_motion;
            }
        }
    }

    /// `Update`: one step of `dt` seconds.
    pub fn update<D: Dice>(&mut self, e: &mut Effect, cx: &mut Context<D>, dt: f32) {
        let mut life = 3.0;
        for a in &mut self.actions {
            a.execute(e, cx, dt, &mut life);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Microsoft's `rand()` for both generators, as on Windows.
    pub(super) struct TestDice {
        pub random: i32,
        pub crt: u32,
    }

    impl Dice for TestDice {
        fn random_i(&mut self) -> i32 {
            self.random = self.random.wrapping_mul(214_013).wrapping_add(2_531_011);
            (self.random >> 16) & 0x7fff
        }
        fn crt_rand(&mut self) -> i32 {
            self.crt = self.crt.wrapping_mul(214_013).wrapping_add(2_531_011);
            (self.crt >> 16) as i32 & 0x7fff
        }
        fn crt_srand(&mut self, seed: u32) {
            self.crt = seed;
        }
    }

    fn with_context<T>(run: impl FnOnce(&mut Context<TestDice>) -> T) -> T {
        run(&mut Context {
            dice: &mut TestDice { random: 1, crt: 1 },
            order: DrawOrder::default(),
            update_coeff: 1.0,
            noise: &OnceLock::new(),
            events: &mut NoEvents,
        })
    }

    fn update(list: &mut ActionList, e: &mut Effect, dt: f32) {
        with_context(|cx| list.update(e, cx, dt));
    }

    fn placed(d: Domain) -> Placed<Domain> {
        Placed::new(d)
    }

    fn point(x: f32, y: f32, z: f32) -> Domain {
        Domain::new(dt::POINT, [x, y, z, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0])
    }

    pub(super) fn source(rate: f32) -> Action {
        let kind = Kind::Source(Box::new(Source {
            position: placed(point(0.0, 2.0, 0.0)),
            velocity: placed(point(1.0, 0.0, 0.0)),
            rot: point(0.0, 0.0, 0.0),
            size: point(1.0, 1.0, 1.0),
            color: point(1.0, 0.5, 0.0),
            alpha: 1.0,
            rate,
            age: 0.0,
            age_sigma: 0.0,
            parent_vel: Vec3::default(),
            parent_motion: 0.0,
        }));
        Action { flags: 0, type_id: at::SOURCE, kind }
    }

    /// The action list chunk of an effect: like `save`, plus the type in front of each action.
    pub(super) fn chunk(actions: &[Action]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut w = Writer(&mut out);
        w.u32(actions.len() as u32);
        for a in actions {
            w.u32(a.type_id);
            a.save(&mut w);
        }
        out
    }

    #[test]
    fn loads_what_an_effect_file_holds() {
        let list = [source(5.0), Action { flags: 2, type_id: at::MOVE, kind: Kind::Move }];
        let data = chunk(&list);
        assert_eq!(ActionList::load(&data).unwrap().actions, list);
        assert_eq!(ActionList::load(&[]).unwrap().actions, []);
        for len in 1..data.len() {
            assert_eq!(ActionList::load(&data[..len]), Err(LoadError::Truncated), "{len} bytes");
        }
    }

    #[test]
    fn comparing_overlooks_only_what_a_domain_does_not_use() {
        let with = |change: fn(&mut Source)| {
            let mut action = source(5.0);
            let Kind::Source(s) = &mut action.kind else { unreachable!() };
            change(s);
            chunk(&[Action { flags: 2, type_id: at::MOVE, kind: Kind::Move }, action])
        };
        let list = with(|_| {});
        assert_eq!(ActionList::compare(&list, &list), Comparison::Same);
        assert_eq!(ActionList::compare(&list, &with(|s| s.size.radius1 = 1.0)), Comparison::OnlyUnused);
        assert_eq!(ActionList::compare(&list, &with(|s| s.size.p1.z = 2.0)), Comparison::Different(1));
        assert_eq!(ActionList::compare(&list, &chunk(&[])), Comparison::Different(0));
        assert_eq!(ActionList::compare(&list, &[]), Comparison::Different(0));
    }

    #[test]
    fn refuses_unknown_actions_and_absurd_counts() {
        // 2 is a type the engine no longer has
        for bad in [2u32, 32, u32::MAX] {
            let data: Vec<u8> = [1, bad, 0, bad].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
            assert_eq!(ActionList::load(&data), Err(LoadError::UnknownAction(bad)));
        }
        assert_eq!(ActionList::load(&u32::MAX.to_le_bytes()), Err(LoadError::Truncated));
    }

    #[test]
    fn a_source_fills_the_pool_and_stops_when_told() {
        let mut list = ActionList { actions: vec![source(1000.0)] };
        let mut e = Effect::new(1);
        e.resize(10);
        update(&mut list, &mut e, 1.0);
        assert_eq!(e.particles().len(), 10);
        let p = e.particles()[0];
        assert_eq!((p.pos, p.vel), (v3(0.0, 2.0, 0.0), v3(1.0, 0.0, 0.0)));
        assert_eq!([p.color_r, p.color_g, p.color_b, p.color_a], [1.0, 127.0 * (1.0 / 255.0), 0.0, 1.0]);

        e.clear();
        list.stop();
        update(&mut list, &mut e, 1.0);
        assert_eq!(e.particles().len(), 0);
        list.play();
        update(&mut list, &mut e, 1.0);
        assert_eq!(e.particles().len(), 10);
    }

    #[test]
    fn particles_fall_and_bounce_off_the_floor() {
        let floor = Domain::new(dt::PLANE, [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
        let action = |type_id, kind| Action { flags: 0, type_id, kind };
        let mut list = ActionList {
            actions: vec![
                action(at::GRAVITY, Kind::Gravity { direction: v3(0.0, -10.0, 0.0) }),
                action(
                    at::BOUNCE,
                    Kind::Bounce { position: placed(floor), one_minus_friction: 1.0, resilience: 0.5, cutoff_sqr: 0.0 },
                ),
                action(at::MOVE, Kind::Move),
            ],
        };
        let mut e = Effect::new(1);
        update(&mut ActionList { actions: vec![source(9.0)] }, &mut e, 1.0);
        let mut bounced = false;
        for _ in 0..200 {
            update(&mut list, &mut e, 0.033);
            bounced |= e.particles()[0].vel.y > 0.0;
            assert!(e.particles()[0].pos.y > 0.0);
        }
        assert!(bounced);
    }

    #[test]
    fn removing_moves_the_last_particle_into_the_gap() {
        let mut e = Effect::new(3);
        with_context(|cx| {
            for i in 0..4 {
                e.add(cx, v3(i as f32, 0.0, 0.0), Vec3::default(), Vec3::default(), 0.0, Vec3::default(), 0, 0.0);
            }
        });
        e.remove(0, &mut NoEvents);
        e.remove(99, &mut NoEvents);
        assert_eq!(e.particles().iter().map(|p| p.pos.x).collect::<Vec<_>>(), [2.0, 1.0]);
        e.resize(1);
        assert_eq!(e.particles().len(), 1);
    }

    #[test]
    fn follow_leaves_an_empty_pool_alone() {
        let pull = Pull { magnitude: 1.0, epsilon: 0.0, max_radius: 1.0 };
        let mut list = ActionList { actions: vec![Action { flags: 0, type_id: at::FOLLOW, kind: Kind::Follow(pull) }] };
        update(&mut list, &mut Effect::new(4), 0.1);
    }

    #[test]
    fn conversions_match_x64() {
        for x in [0.0, 0.3, 1.0, 254.999, 255.0, -0.5, -1.0, -1.5, 8_388_609.0] {
            assert_eq!(i_floor(x), x.floor() as i32, "{x}");
        }
        assert_eq!(trunc_i32(-1.9), -1);
        for x in [f32::NAN, f32::INFINITY, 2_147_483_648.0, -3e9] {
            assert_eq!(trunc_i32(x), i32::MIN);
        }
    }
}

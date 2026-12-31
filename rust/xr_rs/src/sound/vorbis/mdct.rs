//! From the spectrum of a block back to samples (`mdct.c`, the backward half).
//!
//! The order of every sum and product is that of the C, so that every sample has the same bits.

// Rounded to 32 bits, as the C has it: the Microsoft headers only define pi on request, and the value
// the library then uses is a `float`.
use core::arch::x86_64::*;
use core::ops::{Add, AddAssign, Mul, Sub};
use std::f32::consts::PI;

const COS_3_8: f32 = 0.382_683_43;
const COS_2_8: f32 = 0.707_106_77;
const COS_1_8: f32 = 0.923_879_5;

/// Of `a` two numbers, then of `b` two
macro_rules! shuffle {
    ($a:expr, $b:expr, $i:literal, $j:literal, $k:literal, $l:literal) => {
        // SAFETY: every x64 processor has SSE.
        unsafe { _mm_shuffle_ps::<{ $i | $j << 2 | $k << 4 | $l << 6 }>($a, $b) }
    };
}
/// `mdct_lookup` for blocks of one size.
#[derive(Debug)]
pub struct Mdct {
    n: usize,
    trig: Vec<f32>,
    /// Pairs of places for the reordering.
    places: Vec<[u16; 2]>,
}

impl Mdct {
    /// `mdct_init`. `n` is a power of two from 64 to 8192.
    pub fn new(n: usize) -> Mdct {
        let mut trig = Vec::with_capacity(n + n / 4);
        let (whole, half) = (PI / n as f32, PI / (2 * n) as f32);
        for i in 0..n / 4 {
            let angle = (whole * (4 * i) as f32) as f64;
            trig.extend([angle.cos() as f32, -angle.sin() as f32]);
        }
        for i in 0..n / 4 {
            let angle = (half * (2 * i + 1) as f32) as f64;
            trig.extend([angle.cos() as f32, angle.sin() as f32]);
        }
        for i in 0..n / 8 {
            let angle = (whole * (4 * i + 2) as f32) as f64;
            trig.extend([(angle.cos() * 0.5) as f32, (-angle.sin() * 0.5) as f32]);
        }
        let bits = n.ilog2() - 3;
        let mask = n / 2 - 1;
        let places = (0..n / 8)
            .map(|i| {
                let swapped = (i.reverse_bits() >> (usize::BITS - bits)) << 2;
                [((!swapped & mask) - 1) as u16, swapped as u16]
            })
            .collect();
        Mdct { n, trig, places }
    }

    /// `mdct_backward`: the first half of `block` is the spectrum. All of it becomes samples.
    pub fn backward(&self, block: &mut [f32]) {
        let n4 = self.n / 4;
        let (low, high) = block[..self.n].split_at_mut(self.n / 2);

        let (first, second) = high.split_at_mut(n4);
        let turn = &self.trig[n4..];
        let spectrum = low.as_chunks::<8>().0;
        for ((o, i), t) in first.as_chunks_mut::<4>().0.iter_mut().rev().zip(spectrum.iter().rev()).zip(turn.as_chunks::<4>().0) {
            let (i, t) = (odd(load(&i[..4]), load(&i[4..])), load(t));
            let a = mul(shuffle!(i, i, 1, 0, 3, 2), shuffle!(t, t, 3, 3, 1, 1));
            let b = mul(i, shuffle!(t, t, 2, 2, 0, 0));
            store(o, sub(flip(a, [true, false, true, false]), b));
        }
        let turn = self.trig[..n4].as_chunks::<4>().0;
        for ((o, i), t) in second.as_chunks_mut::<4>().0.iter_mut().zip(spectrum.iter().rev()).zip(turn.iter().rev()) {
            let (l, h, t) = (load(&i[..4]), load(&i[4..]), load(t));
            let a = mul(shuffle!(h, l, 0, 0, 0, 0), shuffle!(t, t, 3, 2, 1, 0));
            let b = mul(shuffle!(h, l, 2, 2, 2, 2), shuffle!(t, t, 2, 3, 0, 1));
            store(o, add(a, flip(b, [false, true, false, true])));
        }

        self.butterflies(high);
        self.reorder(high, low);

        let (first, second) = high.split_at_mut(n4);
        let turn = self.trig[2 * n4..].as_chunks::<8>().0;
        let outer = first.as_chunks_mut::<4>().0.iter_mut().rev().zip(second.as_chunks_mut::<4>().0);
        for ((o1, o2), (i, t)) in outer.zip(low.as_chunks::<8>().0.iter().zip(turn)) {
            let (i0, i1, t0, t1) = (load(&i[..4]), load(&i[4..]), load(&t[..4]), load(&t[4..]));
            let (a, b, c, s) = (even(i0, i1), odd(i0, i1), even(t0, t1), odd(t0, t1));
            let v = sub(mul(a, s), mul(b, c));
            store(o1, shuffle!(v, v, 3, 2, 1, 0));
            store(o2, flip(add(mul(a, c), mul(b, s)), [true; 4]));
        }
        let (left, right) = low.split_at_mut(n4);
        for ((l, r), &v) in left.iter_mut().rev().zip(right).zip(first.iter().rev()) {
            *l = v;
            *r = -v;
        }
        for (a, &b) in first.iter_mut().rev().zip(second.iter()) {
            *a = b;
        }
    }

    /// `mdct_butterflies`
    fn butterflies(&self, x: &mut [f32]) {
        let mut size = x.len();
        let mut step = 4;
        while size > 32 {
            for part in x.chunks_exact_mut(size) {
                self.butterfly(part, step);
            }
            size /= 2;
            step *= 2;
        }
        // Four parts at once, or one after the other in a short block
        let (fours, rest) = x.as_chunks_mut::<128>();
        for four in fours {
            butterfly_4_times_32(four);
        }
        for part in rest.as_chunks_mut::<32>().0 {
            butterfly_32(part);
        }
    }

    /// `mdct_butterfly_first` and `mdct_butterfly_generic`, two pairs at a time from the end
    fn butterfly(&self, x: &mut [f32], step: usize) {
        let (low, high) = x.split_at_mut(x.len() / 2);
        let pairs = high.as_chunks_mut::<4>().0.iter_mut().zip(low.as_chunks_mut::<4>().0).rev();
        for ((h, l), t) in pairs.zip(self.trig.chunks(2 * step)) {
            let t = two_pairs([t[step], t[step + 1]], [t[0], t[1]]);
            let (h0, l0) = (load(h), load(l));
            let r = sub(h0, l0);
            store(h, add(h0, l0));
            let a = mul(shuffle!(r, r, 1, 1, 3, 3), shuffle!(t, t, 1, 0, 3, 2));
            let b = mul(shuffle!(r, r, 0, 0, 2, 2), t);
            store(l, add(a, flip(b, [false, true, false, true])));
        }
    }

    /// `mdct_bitreverse`, two pairs at a time
    fn reorder(&self, x: &[f32], out: &mut [f32]) {
        let (low, high) = out.split_at_mut(out.len() / 2);
        let turn = self.trig[self.n..].as_chunks::<4>().0;
        let pairs = low.as_chunks_mut::<4>().0.iter_mut().zip(high.as_chunks_mut::<4>().0.iter_mut().rev());
        let half = splat(0.5);
        for (((w0, w1), &[p, q]), t) in pairs.zip(self.places.as_chunks::<2>().0).zip(turn) {
            let from = |i: usize| two_pairs_at(x, p[i] as usize, q[i] as usize);
            let (x0, x1, t) = (from(0), from(1), load(t));
            let (sum, difference) = (add(x0, x1), sub(x0, x1));
            let a = mul(shuffle!(sum, sum, 0, 0, 2, 2), t);
            let b = mul(shuffle!(difference, difference, 1, 1, 3, 3), shuffle!(t, t, 1, 0, 3, 2));
            let turned = add(a, flip(b, [false, true, false, true]));
            let mixed = shuffle!(sum, difference, 1, 3, 0, 2);
            let straight = mul(shuffle!(mixed, mixed, 0, 2, 1, 3), half);
            store(w0, add(straight, turned));
            let (plus, minus) = (sub(straight, turned), sub(turned, straight));
            // The other way round: the pairs of `w1` go down.
            let mixed = shuffle!(plus, minus, 0, 2, 1, 3);
            store(w1, shuffle!(mixed, mixed, 1, 3, 0, 2));
        }
    }
}

// ---- four numbers at a time ----

// SAFETY of the functions below: every x64 processor has SSE, and the lengths are checked.

#[inline(always)]
fn load(v: &[f32]) -> __m128 {
    unsafe { _mm_loadu_ps(v[..4].as_ptr()) }
}
#[inline(always)]
fn store(to: &mut [f32], v: __m128) {
    unsafe { _mm_storeu_ps(to[..4].as_mut_ptr(), v) }
}
#[inline(always)]
fn splat(v: f32) -> __m128 {
    unsafe { _mm_set1_ps(v) }
}
#[inline(always)]
fn add(a: __m128, b: __m128) -> __m128 {
    unsafe { _mm_add_ps(a, b) }
}
#[inline(always)]
fn sub(a: __m128, b: __m128) -> __m128 {
    unsafe { _mm_sub_ps(a, b) }
}
#[inline(always)]
fn mul(a: __m128, b: __m128) -> __m128 {
    unsafe { _mm_mul_ps(a, b) }
}
#[inline(always)]
fn even(a: __m128, b: __m128) -> __m128 {
    shuffle!(a, b, 0, 2, 0, 2)
}
#[inline(always)]
fn odd(a: __m128, b: __m128) -> __m128 {
    shuffle!(a, b, 1, 3, 1, 3)
}
/// Changes the sign of some.
#[inline(always)]
fn flip(v: __m128, which: [bool; 4]) -> __m128 {
    let [a, b, c, d] = which.map(|w| if w { -0.0 } else { 0.0 });
    unsafe { _mm_xor_ps(v, _mm_setr_ps(a, b, c, d)) }
}
#[inline(always)]
fn two_pairs(a: [f32; 2], b: [f32; 2]) -> __m128 {
    unsafe { _mm_setr_ps(a[0], a[1], b[0], b[1]) }
}
#[inline(always)]
fn two_pairs_at(x: &[f32], a: usize, b: usize) -> __m128 {
    let (a, b) = (&x[a..][..2], &x[b..][..2]);
    unsafe { _mm_castpd_ps(_mm_loadh_pd(_mm_load_sd(a.as_ptr().cast()), b.as_ptr().cast())) }
}

/// One number, or four that go the same way
trait Number: Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + AddAssign {
    fn of(v: f32) -> Self;
}

impl Number for f32 {
    #[inline(always)]
    fn of(v: f32) -> f32 {
        v
    }
}

#[derive(Clone, Copy)]
struct Four(__m128);

impl Number for Four {
    #[inline(always)]
    fn of(v: f32) -> Four {
        Four(splat(v))
    }
}
impl Add for Four {
    type Output = Four;
    #[inline(always)]
    fn add(self, v: Four) -> Four {
        Four(add(self.0, v.0))
    }
}
impl Sub for Four {
    type Output = Four;
    #[inline(always)]
    fn sub(self, v: Four) -> Four {
        Four(sub(self.0, v.0))
    }
}
impl Mul for Four {
    type Output = Four;
    #[inline(always)]
    fn mul(self, v: Four) -> Four {
        Four(mul(self.0, v.0))
    }
}
impl AddAssign for Four {
    #[inline(always)]
    fn add_assign(&mut self, v: Four) {
        *self = *self + v;
    }
}

/// [`butterfly_32`] for four parts that lie one behind the other
fn butterfly_4_times_32(x: &mut [f32; 128]) {
    let mut all = [Four::of(0.0); 32];
    for (i, all) in all.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *all = turn_around([0, 1, 2, 3].map(|part| load(&x[32 * part + 4 * i..]))).map(Four);
    }
    butterfly_32(&mut all);
    for (i, all) in all.as_chunks::<4>().0.iter().enumerate() {
        for (part, v) in turn_around(all.map(|v| v.0)).into_iter().enumerate() {
            store(&mut x[32 * part + 4 * i..], v);
        }
    }
}

/// Rows become columns.
#[inline(always)]
fn turn_around([a, b, c, d]: [__m128; 4]) -> [__m128; 4] {
    let (ab, cd) = (shuffle!(a, b, 0, 1, 0, 1), shuffle!(c, d, 0, 1, 0, 1));
    let (ab2, cd2) = (shuffle!(a, b, 2, 3, 2, 3), shuffle!(c, d, 2, 3, 2, 3));
    [even(ab, cd), odd(ab, cd), even(ab2, cd2), odd(ab2, cd2)]
}

#[inline(always)]
fn butterfly_8<T: Number>(x: &mut [T]) {
    let x = &mut x[..8];
    let r0 = x[6] + x[2];
    let r1 = x[6] - x[2];
    let r2 = x[4] + x[0];
    let r3 = x[4] - x[0];
    x[6] = r0 + r2;
    x[4] = r0 - r2;

    let r0 = x[5] - x[1];
    let r2 = x[7] - x[3];
    x[0] = r1 + r0;
    x[2] = r1 - r0;

    let r0 = x[5] + x[1];
    let r1 = x[7] + x[3];
    x[3] = r2 + r3;
    x[1] = r2 - r3;
    x[7] = r1 + r0;
    x[5] = r1 - r0;
}

#[inline(always)]
fn butterfly_16<T: Number>(x: &mut [T]) {
    let x = &mut x[..16];
    let r0 = x[1] - x[9];
    let r1 = x[0] - x[8];
    x[8] += x[0];
    x[9] += x[1];
    x[0] = (r0 + r1) * T::of(COS_2_8);
    x[1] = (r0 - r1) * T::of(COS_2_8);

    let r0 = x[3] - x[11];
    let r1 = x[10] - x[2];
    x[10] += x[2];
    x[11] += x[3];
    x[2] = r0;
    x[3] = r1;

    let r0 = x[12] - x[4];
    let r1 = x[13] - x[5];
    x[12] += x[4];
    x[13] += x[5];
    x[4] = (r0 - r1) * T::of(COS_2_8);
    x[5] = (r0 + r1) * T::of(COS_2_8);

    let r0 = x[14] - x[6];
    let r1 = x[15] - x[7];
    x[14] += x[6];
    x[15] += x[7];
    x[6] = r0;
    x[7] = r1;

    butterfly_8(&mut x[..8]);
    butterfly_8(&mut x[8..]);
}

#[inline(always)]
fn butterfly_32<T: Number>(x: &mut [T; 32]) {
    let r0 = x[30] - x[14];
    let r1 = x[31] - x[15];
    x[30] += x[14];
    x[31] += x[15];
    x[14] = r0;
    x[15] = r1;

    let r0 = x[28] - x[12];
    let r1 = x[29] - x[13];
    x[28] += x[12];
    x[29] += x[13];
    x[12] = r0 * T::of(COS_1_8) - r1 * T::of(COS_3_8);
    x[13] = r0 * T::of(COS_3_8) + r1 * T::of(COS_1_8);

    let r0 = x[26] - x[10];
    let r1 = x[27] - x[11];
    x[26] += x[10];
    x[27] += x[11];
    x[10] = (r0 - r1) * T::of(COS_2_8);
    x[11] = (r0 + r1) * T::of(COS_2_8);

    let r0 = x[24] - x[8];
    let r1 = x[25] - x[9];
    x[24] += x[8];
    x[25] += x[9];
    x[8] = r0 * T::of(COS_3_8) - r1 * T::of(COS_1_8);
    x[9] = r1 * T::of(COS_3_8) + r0 * T::of(COS_1_8);

    let r0 = x[22] - x[6];
    let r1 = x[7] - x[23];
    x[22] += x[6];
    x[23] += x[7];
    x[6] = r1;
    x[7] = r0;

    let r0 = x[4] - x[20];
    let r1 = x[5] - x[21];
    x[20] += x[4];
    x[21] += x[5];
    x[4] = r1 * T::of(COS_1_8) + r0 * T::of(COS_3_8);
    x[5] = r1 * T::of(COS_3_8) - r0 * T::of(COS_1_8);

    let r0 = x[2] - x[18];
    let r1 = x[3] - x[19];
    x[18] += x[2];
    x[19] += x[3];
    x[2] = (r1 + r0) * T::of(COS_2_8);
    x[3] = (r1 - r0) * T::of(COS_2_8);

    let r0 = x[0] - x[16];
    let r1 = x[1] - x[17];
    x[16] += x[0];
    x[17] += x[1];
    x[0] = r1 * T::of(COS_3_8) + r0 * T::of(COS_1_8);
    x[1] = r1 * T::of(COS_1_8) - r0 * T::of(COS_3_8);

    butterfly_16(&mut x[..16]);
    butterfly_16(&mut x[16..]);
}

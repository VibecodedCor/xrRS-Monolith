// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `matrix.cpp`, `fastdot.c`, `fastldlt.c`, `fastlsolve.c` and `fastltsolve.c`: products of matrices,
//! and equations with symmetric ones.
//!
//! A matrix is stored by rows, and a row starts `skip` numbers after the one before. The last row may
//! end where its numbers do. `skip` is [`pad`] of the length of a row where nobody says otherwise.
//!
//! The C++ adds the parts of a sum one after the other, and so does this. Where several sums can grow side
//! by side the order of the loops is another one, but not the order inside any sum. The solvers take
//! numbers in groups of 2 and 4. That decides how they round, so the groups are the C++ ones.

use std::arch::x86_64::*;
use std::mem::{transmute, MaybeUninit};
use std::slice::from_raw_parts;

/// `M_SQRT1_2`
const HALF_ROOT: f32 = 0.707_106_77;

/// `dPAD`: rounded up to a multiple of 4, but 1 stays 1.
pub fn pad(n: usize) -> usize {
    if n > 1 { (n + 3) & !3 } else { n }
}

/// How many numbers a matrix takes from its first to its last one
pub fn extent(rows: usize, columns: usize, skip: usize) -> usize {
    if rows == 0 { 0 } else { (rows - 1) * skip + columns }
}

/// Calls `work` with `n` zeros: on the stack if they are few. The C++ uses `alloca`.
fn with_scratch<R>(n: usize, work: impl FnOnce(&mut [f32]) -> R) -> R {
    const FEW: usize = 128;
    if n <= FEW {
        work(&mut [0.0; FEW][..n])
    } else {
        work(&mut vec![0.0; n])
    }
}

/// `dDot`
#[inline]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = 0.0;
    for (a, b) in a.iter().zip(b) {
        sum += a * b;
    }
    sum
}

/// `to += from * factor`
#[inline(always)]
fn add_scaled(to: &mut [f32], from: &[f32], factor: f32) {
    for (to, from) in to.iter_mut().zip(from) {
        *to += factor * from;
    }
}

/// `dMultiply0`: `a = b * c`. Sizes: `a` p*r, `b` p*q, `c` q*r
pub fn multiply0(a: &mut [f32], b: &[f32], c: &[f32], p: usize, q: usize, r: usize) {
    let (qskip, rskip) = (pad(q), pad(r));
    if r == 1 {
        for (i, a) in a.iter_mut().enumerate() {
            *a = dot(&b[i * qskip..][..q], c);
        }
        return;
    }
    for i in 0..p {
        let row = &mut a[i * rskip..][..r];
        row.fill(0.0);
        for (k, &b) in b[i * qskip..][..q].iter().enumerate() {
            add_scaled(row, &c[k * rskip..][..r], b);
        }
    }
}

/// `dMultiply1`: `a = b^T * c`. Sizes: `a` p*r, `b` q*p, `c` q*r
pub fn multiply1(a: &mut [f32], b: &[f32], c: &[f32], p: usize, q: usize, r: usize) {
    let (pskip, rskip) = (pad(p), pad(r));
    if r == 1 {
        a.fill(0.0);
        for (k, &c) in c.iter().enumerate() {
            add_scaled(a, &b[k * pskip..][..p], c);
        }
        return;
    }
    for i in 0..p {
        let row = &mut a[i * rskip..][..r];
        row.fill(0.0);
        for k in 0..q {
            add_scaled(row, &c[k * rskip..][..r], b[i + k * pskip]);
        }
    }
}

/// `dMultiply2`: `a = b * c^T`. Sizes: `a` p*r, `b` p*q, `c` r*q
pub fn multiply2(a: &mut [f32], b: &[f32], c: &[f32], p: usize, q: usize, r: usize) {
    let (qskip, rskip) = (pad(q), pad(r));
    for i in 0..p {
        let b = &b[i * qskip..][..q];
        for j in 0..r {
            a[i * rskip + j] = dot(b, &c[j * qskip..][..q]);
        }
    }
}

/// `dFactorCholesky`: turns the lower half of `a` into `l` with `l * l^T = a`. False, and `a` left half
/// done, if `a` is not positive definite.
pub fn factor_cholesky(a: &mut [f32], n: usize) -> bool {
    let skip = pad(n);
    with_scratch(n, |recip| {
        for i in 0..n {
            let (above, rest) = a.split_at_mut(i * skip);
            let row = &mut rest[..=i];
            for j in 0..i {
                let other = &above[j * skip..][..j];
                let mut sum = row[j];
                for (a, b) in row[..j].iter().zip(other) {
                    sum -= a * b;
                }
                row[j] = sum * recip[j];
            }
            let mut sum = row[i];
            for a in &row[..i] {
                sum -= a * a;
            }
            if sum <= 0.0 {
                return false;
            }
            row[i] = sum.sqrt();
            recip[i] = 1.0 / row[i];
        }
        true
    })
}

/// `dSolveCholesky`: `x` with `l * l^T * x = b`, in the place of `b`
pub fn solve_cholesky(l: &[f32], b: &mut [f32], n: usize) {
    let skip = pad(n);
    with_scratch(n, |y| {
        for i in 0..n {
            let row = &l[i * skip..][..=i];
            y[i] = (b[i] - dot(&row[..i], y)) / row[i];
        }
        for i in (0..n).rev() {
            let mut sum = 0.0;
            for k in i + 1..n {
                sum += l[k * skip + i] * b[k];
            }
            b[i] = (y[i] - sum) / l[i * skip + i];
        }
    });
}

/// `dInvertPDMatrix`: false, and `inverse` left alone, if `a` is not positive definite
pub fn invert(a: &[f32], inverse: &mut [f32], n: usize) -> bool {
    let skip = pad(n);
    with_scratch(n * skip, |l| {
        l[..a.len()].copy_from_slice(a);
        if !factor_cholesky(l, n) {
            return false;
        }
        inverse.fill(0.0);
        with_scratch(n, |x| {
            for i in 0..n {
                x.fill(0.0);
                x[i] = 1.0;
                solve_cholesky(l, x, n);
                for (j, &x) in x.iter().enumerate() {
                    inverse[j * skip + i] = x;
                }
            }
        });
        true
    })
}

/// `dIsPositiveDefinite`
pub fn is_positive_definite(a: &[f32], n: usize) -> bool {
    with_scratch(a.len(), |copy| {
        copy.copy_from_slice(a);
        factor_cholesky(copy, n)
    })
}

// ---- several sums side by side -----------------------------------------------------------
//
// A sum that must grow number by number leaves the processor waiting: each addition needs the one before. So
// from [`MANY`] rows on the solvers let 8 or 16 sums grow at once. Each still adds the same numbers in the same order.

/// Where that starts to pay
const MANY: usize = 12;

#[inline(always)]
fn add_product(sums: __m128, a: __m128, b: __m128) -> __m128 {
    // SAFETY: every x64 processor can do this.
    unsafe { _mm_add_ps(sums, _mm_mul_ps(a, b)) }
}

/// Adds `rows[..][j] * with[j]` for `j` in `from..to`, in this order, to the sum of each row.
///
/// # Safety
/// All must have `to` numbers.
#[inline(always)]
unsafe fn add_products<const QUADS: usize>(sums: &mut [__m128; QUADS], rows: &[[*const f32; 4]; QUADS], with: *const f32, from: usize, to: usize) {
    let mut j = from;
    while j + 4 <= to {
        let by = [0, 1, 2, 3].map(|k| _mm_load1_ps(with.add(j + k)));
        for q in 0..QUADS {
            let mut c = rows[q].map(|row| _mm_loadu_ps(row.add(j)));
            let [c0, c1, c2, c3] = &mut c;
            _MM_TRANSPOSE4_PS(c0, c1, c2, c3);
            for k in 0..4 {
                sums[q] = add_product(sums[q], c[k], by[k]);
            }
        }
        j += 4;
    }
    while j < to {
        for q in 0..QUADS {
            let [r0, r1, r2, r3] = rows[q].map(|row| *row.add(j));
            sums[q] = add_product(sums[q], _mm_setr_ps(r0, r1, r2, r3), _mm_load1_ps(with.add(j)));
        }
        j += 1;
    }
}

/// [`dot`] of each row with `with`. `row(i)` is where row `i` starts.
///
/// # Safety
/// The rows must have as many numbers as `with`.
pub unsafe fn dots(out: &mut [f32], row: impl Fn(usize) -> *const f32, with: &[f32]) {
    let (count, n) = (out.len(), with.len());
    let mut i = 0;
    if n >= 4 {
        // Where there are not enough left the last one is taken more than once.
        let quad = |i: usize| [0, 1, 2, 3].map(|k| row((i + k).min(count - 1)));
        while count - i > 4 {
            let mut sums = [_mm_setzero_ps(); 2];
            add_products(&mut sums, &[quad(i), quad(i + 4)], with.as_ptr(), 0, n);
            let some = (count - i).min(8);
            out[i..i + some].copy_from_slice(&transmute::<[__m128; 2], [f32; 8]>(sums)[..some]);
            i += some;
        }
        if count - i > 1 {
            let mut sums = [_mm_setzero_ps()];
            add_products(&mut sums, &[quad(i)], with.as_ptr(), 0, n);
            out[i..].copy_from_slice(&transmute::<[__m128; 1], [f32; 4]>(sums)[..count - i]);
            return;
        }
    }
    for i in i..count {
        out[i] = dot(from_raw_parts(row(i), n), with);
    }
}

/// The end of a group of 4 rows in [`solve_l1`]: `sums` are those over all rows before `i`.
#[inline(always)]
unsafe fn finish_four(l: *const f32, b: *mut f32, sums: __m128, i: usize, skip: usize) {
    let sums: [f32; 4] = transmute(sums);
    let b = b.add(i);
    for k in 0..4 {
        let mut x = *b.add(k) - sums[k];
        for before in 0..k {
            x -= *l.add((i + k) * skip + i + before) * *b.add(before);
        }
        *b.add(k) = x;
    }
}

/// `dSolveL1` with one right side and groups of `GROUP` rows, from row `i` on for the whole groups in `n`. Returns
/// the rows done.
#[inline(always)]
fn solve_groups<const GROUP: usize>(l: &[f32], b: &mut [f32], mut i: usize, n: usize, skip: usize) -> usize {
    while i + GROUP <= n {
        let rows: [&[f32]; GROUP] = std::array::from_fn(|k| &l[(i + k) * skip..][..i + k]);
        let (done, group) = b.split_at_mut(i);
        let lines: [&[f32]; GROUP] = std::array::from_fn(|k| &rows[k][..i]);
        let mut sums = [0.0; GROUP];
        for j in 0..i {
            for k in 0..GROUP {
                sums[k] += lines[k][j] * done[j];
            }
        }
        for k in 0..GROUP {
            let mut x = group[k] - sums[k];
            for before in 0..k {
                x -= rows[k][i + before] * group[before];
            }
            group[k] = x;
        }
        i += GROUP;
    }
    i
}

/// `dSolveL1`: `x` with `l * x = b`, in the place of `b`. The diagonal of `l` counts as ones.
pub fn solve_l1(l: &[f32], b: &mut [f32], n: usize, skip: usize) {
    let mut i = 0;
    if n >= MANY {
        assert!(l.len() >= (n - 1) * skip + n - 1 && b.len() >= n);
        // SAFETY: as just checked. All that is read is left of the diagonal.
        unsafe {
            let (l, b) = (l.as_ptr(), b.as_mut_ptr());
            let quad = |i: usize| [0, 1, 2, 3].map(|k| l.add((i + k) * skip));
            while i + 8 <= n {
                let rows = [quad(i), quad(i + 4)];
                let mut sums = [_mm_setzero_ps(); 2];
                add_products(&mut sums, &rows, b, 0, i);
                finish_four(l, b, sums[0], i, skip);
                let mut second = [sums[1]];
                add_products(&mut second, &[rows[1]], b, i, i + 4);
                finish_four(l, b, second[0], i + 4, skip);
                i += 8;
            }
        }
    }
    i = solve_groups::<4>(l, b, i, n, skip);
    if n < MANY {
        for i in i..n {
            b[i] -= dot(&l[i * skip..][..i], b);
        }
        return;
    }
    // One by one
    let (done, rest) = b[..n].split_at_mut(i);
    let mut sums = [0.0; 3];
    for (k, sum) in sums[..n - i].iter_mut().enumerate() {
        *sum = dot(&l[(i + k) * skip..][..i], done);
    }
    for k in 0..n - i {
        for before in 0..k {
            sums[k] += l[(i + k) * skip + i + before] * rest[before];
        }
        rest[k] -= sums[k];
    }
}

/// `dSolveL1T`: `x` with `l^T * x = b`, in the place of `b`. The diagonal of `l` counts as ones.
pub fn solve_l1t(l: &[f32], b: &mut [f32], n: usize, skip: usize) {
    let mut left = n;
    if n >= MANY {
        assert!(l.len() >= (n - 1) * skip + n - 1 && b.len() >= n && skip >= n);
        while left >= 8 {
            let first = left - 8;
            // SAFETY: as just checked. All that is read is left of the diagonal.
            unsafe {
                let number = |row: usize, column: usize| l.as_ptr().add(row * skip + column);
                let mut sums = [_mm_setzero_ps(); 2];
                for row in (left..n).rev() {
                    let by = _mm_load1_ps(b.as_ptr().add(row));
                    sums[0] = add_product(sums[0], _mm_loadu_ps(number(row, first)), by);
                    sums[1] = add_product(sums[1], _mm_loadu_ps(number(row, first + 4)), by);
                }
                for q in [1, 0] {
                    let column = first + 4 * q;
                    let from: [f32; 4] = transmute(sums[q]);
                    for k in (0..4).rev() {
                        let mut x = b[column + k] - from[k];
                        for below in (k + 1..4).rev() {
                            x -= *number(column + below, column + k) * b[column + below];
                        }
                        b[column + k] = x;
                    }
                    if q == 1 {
                        for row in (column..left).rev() {
                            sums[0] = add_product(sums[0], _mm_loadu_ps(number(row, first)), _mm_load1_ps(b.as_ptr().add(row)));
                        }
                    }
                }
            }
            left = first;
        }
    }
    while left >= 4 {
        let first = left - 4;
        // From the last row up. sums[3] belongs to the last column.
        let mut sums = [0.0f32; 4];
        for row in (left..n).rev() {
            let numbers: &[f32; 4] = l[row * skip + first..][..4].try_into().unwrap();
            for k in 0..4 {
                sums[k] += numbers[k] * b[row];
            }
        }
        for k in (0..4).rev() {
            let mut x = b[first + k] - sums[k];
            for below in (k + 1..4).rev() {
                x -= l[(first + below) * skip + first + k] * b[first + below];
            }
            b[first + k] = x;
        }
        left = first;
    }
    if n < MANY {
        for i in (0..left).rev() {
            let mut sum = 0.0;
            for row in (i + 1..n).rev() {
                sum += l[row * skip + i] * b[row];
            }
            b[i] -= sum;
        }
        return;
    }
    let (rest, done) = b[..n].split_at_mut(left);
    let mut sums = [0.0f32; 3];
    for (row, by) in (left..n).zip(&*done).rev() {
        for (sum, l) in sums.iter_mut().zip(&l[row * skip..][..left]) {
            *sum += l * by;
        }
    }
    for i in (0..left).rev() {
        for row in (i + 1..left).rev() {
            sums[i] += l[row * skip + i] * rest[row];
        }
        rest[i] -= sums[i];
    }
}

/// `dSolveL1_2` of `fastldlt.c`: like [`solve_l1`] for two right sides at once, in groups of two rows.
/// `n` is even.
fn solve_l1_2(l: &[f32], b1: &mut [f32], b2: &mut [f32], n: usize, skip: usize) {
    for i in (0..n).step_by(2) {
        let upper = &l[i * skip..][..i];
        let lower = &l[(i + 1) * skip..][..i + 1];
        let mut z = [0.0f32; 4];
        for (((p1, p2), q1), q2) in upper.iter().zip(lower).zip(&b1[..i]).zip(&b2[..i]) {
            z[0] += p1 * q1;
            z[1] += p1 * q2;
            z[2] += p2 * q1;
            z[3] += p2 * q2;
        }
        b1[i] -= z[0];
        b2[i] -= z[1];
        b1[i + 1] = b1[i + 1] - z[2] - lower[i] * b1[i];
        b2[i + 1] = b2[i + 1] - z[3] - lower[i] * b2[i];
    }
}

/// Rows `i..i + 4` of [`factor_ldlt`], with all before them done. The C++ takes two rows at a time. With four the
/// numbers of each column make one `__m128`, and the third and fourth row get what the first two add at the end.
///
/// # Safety
/// `a` must have the lower halves of `i + 4` rows, `skip` apart, `d` and `x` `i + 4` numbers, and `i` be a multiple of 4.
unsafe fn factor_four(a: *mut f32, d: *mut f32, x: *mut __m128, i: usize, skip: usize) {
    let at = |row: usize, column: usize| a.add(row * skip + column);
    // `dSolveL1_2` for four right sides: x[j] is column j of the four rows
    for g in (0..i).step_by(4) {
        let mut b = [0, 1, 2, 3].map(|k| _mm_loadu_ps(at(i + k, g)));
        let [b0, b1, b2, b3] = &mut b;
        _MM_TRANSPOSE4_PS(b0, b1, b2, b3);
        let mut sums = [_mm_setzero_ps(); 4];
        for j in 0..g {
            let column = *x.add(j);
            for k in 0..4 {
                sums[k] = add_product(sums[k], _mm_load1_ps(at(g + k, j)), column);
            }
        }
        let l = |row: usize, column: usize| _mm_load1_ps(at(g + row, g + column));
        let x0 = _mm_sub_ps(b[0], sums[0]);
        let x1 = _mm_sub_ps(_mm_sub_ps(b[1], sums[1]), _mm_mul_ps(l(1, 0), x0));
        for k in [2, 3] {
            sums[k] = add_product(add_product(sums[k], l(k, 0), x0), l(k, 1), x1);
        }
        let x2 = _mm_sub_ps(b[2], sums[2]);
        let x3 = _mm_sub_ps(_mm_sub_ps(b[3], sums[3]), _mm_mul_ps(l(3, 2), x2));
        for (k, x_k) in [x0, x1, x2, x3].into_iter().enumerate() {
            *x.add(g + k) = x_k;
        }
    }
    // z[r][c]: sum of row c times row r divided by d
    let mut z = [_mm_setzero_ps(); 4];
    for g in (0..i).step_by(4) {
        let mut q = [0, 1, 2, 3].map(|k| _mm_mul_ps(*x.add(g + k), _mm_load1_ps(d.add(g + k))));
        for (k, &q) in q.iter().enumerate() {
            let p = *x.add(g + k);
            z[0] = add_product(z[0], p, _mm_shuffle_ps::<0x00>(q, q));
            z[1] = add_product(z[1], p, _mm_shuffle_ps::<0x55>(q, q));
            z[2] = add_product(z[2], p, _mm_shuffle_ps::<0xaa>(q, q));
            z[3] = add_product(z[3], p, _mm_shuffle_ps::<0xff>(q, q));
        }
        let [q0, q1, q2, q3] = &mut q;
        _MM_TRANSPOSE4_PS(q0, q1, q2, q3);
        for (k, q) in q.into_iter().enumerate() {
            _mm_storeu_ps(at(i + k, g), q);
        }
    }
    let mut z: [[f32; 4]; 4] = transmute(z);

    // The square at the end of rows r and r + 1. Returns their number below the diagonal.
    let finish = |r: usize, z: &[[f32; 4]; 4]| {
        let j = i + r;
        let z11 = *at(j, j) - z[r][r];
        let z21 = *at(j + 1, j) - z[r][r + 1];
        let z22 = *at(j + 1, j + 1) - z[r + 1][r + 1];
        *d.add(j) = 1.0 / z11;
        let q2 = z21 * *d.add(j);
        // The 0 matters if z22 is -0.
        *d.add(j + 1) = 1.0 / (z22 - (0.0 + z21 * q2));
        *at(j + 1, j) = q2;
        q2
    };
    let lower = finish(0, &z);
    let mut p = [[0.0f32; 2]; 2];
    for (k, p) in p.iter_mut().enumerate() {
        p[0] = *at(i + 2 + k, i) - z[0][2 + k];
        p[1] = *at(i + 2 + k, i + 1) - z[1][2 + k] - lower * p[0];
    }
    for c in 0..2 {
        let (p1, p2) = (p[0][c], p[1][c]);
        let (q1, q2) = (p1 * *d.add(i + c), p2 * *d.add(i + c));
        z[2][2] += p1 * q1;
        z[2][3] += p2 * q1;
        z[3][3] += p2 * q2;
        (*at(i + 2, i + c), *at(i + 3, i + c)) = (q1, q2);
    }
    finish(2, &z);
}

/// `dFactorLDLT`: turns the lower half of `a` into `l`, without its diagonal of ones, and `d`, with
/// `l * (1 / d) * l^T = a`
pub fn factor_ldlt(a: &mut [f32], d: &mut [f32], n: usize, skip: usize) {
    let mut i = 0;
    if n >= 4 {
        assert!(a.len() >= (n - 1) * skip + n && d.len() >= n && skip >= n);
        // SAFETY: as just checked, and the scratch memory is aligned for what goes there.
        let mut four = |x: *mut __m128| unsafe {
            while i + 4 <= n {
                factor_four(a.as_mut_ptr(), d.as_mut_ptr(), x, i, skip);
                i += 4;
            }
        };
        let mut few = [const { MaybeUninit::<__m128>::uninit() }; 64];
        if n <= few.len() {
            four(few.as_mut_ptr().cast());
        } else {
            four(Vec::with_capacity(n).as_mut_ptr());
        }
    }
    while i + 2 <= n {
        let (l, rows) = a.split_at_mut(i * skip);
        let (row1, row2) = rows.split_at_mut(skip);
        let (row1, row2) = (&mut row1[..=i], &mut row2[..i + 2]);
        solve_l1_2(l, row1, row2, i, skip);
        let mut z = [0.0f32; 3];
        for ((p1, p2), &d) in row1[..i].iter_mut().zip(&mut row2[..i]).zip(&d[..i]) {
            let (q1, q2) = (*p1 * d, *p2 * d);
            z[0] += *p1 * q1;
            z[1] += *p2 * q1;
            z[2] += *p2 * q2;
            (*p1, *p2) = (q1, q2);
        }
        let z11 = row1[i] - z[0];
        let z21 = row2[i] - z[1];
        let z22 = row2[i + 1] - z[2];
        d[i] = 1.0 / z11;
        let q2 = z21 * d[i];
        // The 0 matters if z22 is -0.
        d[i + 1] = 1.0 / (z22 - (0.0 + z21 * q2));
        row2[i] = q2;
        i += 2;
    }
    if i < n {
        let (l, row) = a.split_at_mut(i * skip);
        let row = &mut row[..=i];
        solve_groups::<2>(l, row, 0, i, skip);
        let mut sum = 0.0;
        for (p, &d) in row[..i].iter_mut().zip(&d[..i]) {
            let q = *p * d;
            sum += *p * q;
            *p = q;
        }
        d[i] = 1.0 / (row[i] - sum);
    }
}

/// `dVectorScale`
pub fn scale(a: &mut [f32], d: &[f32]) {
    for (a, d) in a.iter_mut().zip(d) {
        *a *= d;
    }
}

/// `dSolveLDLT`: `x` with `l * (1 / d) * l^T * x = b`, in the place of `b`
pub fn solve_ldlt(l: &[f32], d: &[f32], b: &mut [f32], n: usize, skip: usize) {
    solve_l1(l, b, n, skip);
    scale(b, d);
    solve_l1t(l, b, n, skip);
}

/// `dLDLTAddTL`: `l` and `d` for the matrix with `a` added to its first row and its first column, except
/// that their own first column and number stay as they were
pub fn ldlt_add_first(l: &mut [f32], d: &mut [f32], a: &[f32], skip: usize) {
    let n = a.len();
    if n < 2 {
        return;
    }
    with_scratch(2 * n, |both| {
        let (w1, w2) = both.split_at_mut(n);
        for j in 1..n {
            w1[j] = a[j] * HALF_ROOT;
            w2[j] = w1[j];
        }
        let w11 = (0.5 * a[0] + 1.0) * HALF_ROOT;
        let w21 = (0.5 * a[0] - 1.0) * HALF_ROOT;

        let mut dee = d[0];
        let mut alpha1 = 1.0 + (w11 * w11) * dee;
        dee /= alpha1;
        let gamma1 = w11 * dee;
        let mut alpha2 = 1.0 - (w21 * w21) * dee;
        let k1 = 1.0 - w21 * gamma1;
        let k2 = w21 * gamma1 * w11 - w21;
        for p in 1..n {
            let (w, ell) = (w1[p], l[p * skip]);
            w1[p] = w - w11 * ell;
            w2[p] = k1 * w + k2 * ell;
        }

        for j in 1..n {
            let (k1, k2) = (w1[j], w2[j]);
            let mut dee = d[j];
            let new1 = alpha1 + (k1 * k1) * dee;
            dee /= new1;
            let gamma1 = k1 * dee;
            dee *= alpha1;
            alpha1 = new1;
            let new2 = alpha2 - (k2 * k2) * dee;
            dee /= new2;
            let gamma2 = k2 * dee;
            dee *= alpha2;
            alpha2 = new2;
            d[j] = dee;
            for p in j + 1..n {
                let ell = &mut l[p * skip + j];
                w1[p] -= k1 * *ell;
                *ell += gamma1 * w1[p];
                w2[p] -= k2 * *ell;
                *ell -= gamma2 * w2[p];
            }
        }
    });
}

/// `dLDLTRemove`: `l` and `d` of a matrix with its row and column `r` taken out. `at(i, j)` is that matrix,
/// asked only for its lower half. `p`: which of its rows belongs to each row of `l`.
pub fn ldlt_remove(at: impl Fn(usize, usize) -> f32, p: &[i32], l: &mut [f32], d: &mut [f32], r: usize, skip: usize) {
    let n = p.len();
    if r == n - 1 {
        return;
    }
    let get = |i: i32, j: i32| if i > j { at(i as usize, j as usize) } else { at(j as usize, i as usize) };
    with_scratch(n, |both| {
        let (t, a) = both.split_at_mut(r);
        if r == 0 {
            for (a, &i) in a.iter_mut().zip(p) {
                *a = -get(i, p[0]);
            }
        } else {
            for (i, t) in t.iter_mut().enumerate() {
                *t = l[r * skip + i] / d[i];
            }
            for (i, a) in a.iter_mut().enumerate() {
                *a = dot(&l[(r + i) * skip..][..r], t) - get(p[r + i], p[r]);
            }
        }
        a[0] += 1.0;
        ldlt_add_first(&mut l[r * skip + r..], &mut d[r..], a, skip);
    });
    remove_row_and_column(l, n, skip, r);
    d.copy_within(r + 1..n, r);
}

/// `dRemoveRowCol`: the numbers behind move up. The last row and column stay.
pub fn remove_row_and_column(a: &mut [f32], n: usize, skip: usize, r: usize) {
    if r + 1 >= n {
        return;
    }
    for i in 0..r {
        a.copy_within(i * skip + r + 1..i * skip + n, i * skip + r);
    }
    for i in r..n - 1 {
        let next = (i + 1) * skip;
        a.copy_within(next..next + r, i * skip);
        a.copy_within(next + r + 1..next + n, i * skip + r);
    }
}

// ---- What C++ calls: src/3rd party/ode/include/ode/matrix.h ------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const A: [f32; 12] = [4.0, 2.0, 0.0, 0.0, 2.0, 5.0, 2.0, 0.0, 0.0, 2.0, 5.0, 0.0];

    #[test]
    fn cholesky_solves() {
        let mut l = A;
        assert!(factor_cholesky(&mut l, 3));
        assert_eq!((l[0], l[4], l[5], l[9], l[10]), (2.0, 1.0, 2.0, 1.0, 2.0));
        let mut b = [6.0, 9.0, 7.0];
        solve_cholesky(&l, &mut b, 3);
        assert_eq!(b, [1.0; 3]);
        assert!(!is_positive_definite(&[1.0, 0.0, 0.0, 0.0, 2.0, 1.0], 2));
    }

    #[test]
    fn ldlt_solves_and_loses_a_row() {
        let (mut l, mut d) = (A, [0.0; 3]);
        factor_ldlt(&mut l, &mut d, 3, 4);
        assert_eq!(d, [0.25; 3]);
        let mut b = [6.0, 9.0, 7.0];
        solve_ldlt(&l, &d, &mut b, 3, 4);
        assert_eq!(b, [1.0; 3]);
        // Without the first row and column: 5 2, 2 5
        ldlt_remove(|i, j| A[i * 4 + j], &[0, 1, 2], &mut l, &mut d, 0, 4);
        let mut b = [7.0, 7.0];
        solve_ldlt(&l, &d, &mut b, 2, 4);
        assert!((b[0] - 1.0).abs() < 1e-6 && (b[1] - 1.0).abs() < 1e-6);
    }
}

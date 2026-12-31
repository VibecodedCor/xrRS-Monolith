// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `lcp.cpp`: finds the forces of contacts and joints, which must stay between limits (`dSolveLCP`).
//!
//! Wanted are `x` and `w` with `a * x = b + w`, and for each of them one of these:
//!
//! * `x` is at its lower limit and `w >= 0`,
//! * `x` is at its upper limit and `w <= 0`,
//! * `x` is between the limits and `w = 0`.
//!
//! The method is Dantzig's: one unknown after the other is driven to where it fits, while those before it
//! are kept there. The unknowns change places on the way, so that the ones between their limits ("clamped",
//! set C in the C++) come first, then the ones at a limit (set N), then those not looked at yet.
//!
//! Everything passed in ends up in the state that the C++ leaves behind, with its changed places.

use super::matrix::{dot, dots, extent, factor_ldlt, ldlt_remove, pad, solve_l1, solve_l1t, solve_ldlt};
use super::scratch::Scratch;
use std::arch::x86_64::*;
use std::slice::from_raw_parts_mut;

/// What the caller has. `limited_by`: for friction, the unknown that its limits are multiplied by, or a
/// negative number.
pub struct Equations<'a> {
    pub a: &'a mut [f32],
    pub x: &'a mut [f32],
    pub b: &'a mut [f32],
    pub w: &'a mut [f32],
    pub low: &'a mut [f32],
    pub high: &'a mut [f32],
    pub limited_by: Option<&'a mut [i32]>,
}

/// `dLCP`
struct Solver<'a> {
    e: Equations<'a>,
    n: usize,
    skip: usize,
    /// How many have no limits. They are clamped from the start and stay in the first places.
    free: usize,
    /// How many are clamped, and how many are at a limit
    clamped: usize,
    held: usize,
    /// Where each row of the matrix starts. Rows change places by this alone.
    rows: &'a mut [usize],
    /// The part of the matrix for the clamped ones, factorised, and which of them each row of it belongs to
    l: &'a mut [f32],
    d: &'a mut [f32],
    order: &'a mut [i32],
    /// `Dell` and `ell`: the next row of `l`, before and after it is multiplied by `d`
    next_undivided: &'a mut [f32],
    next: &'a mut [f32],
    /// Which unknown of the caller's is in each place
    place: &'a mut [usize],
    /// For those at a limit: [`HIGH`] if it is the upper one, or else [`LOW`]
    side: &'a mut [f32],
}

/// The sign that turns a `w` or its change around at the upper limit, so that it is like at the lower one
const LOW: f32 = 0.0;
const HIGH: f32 = -0.0;

/// What stops an unknown that is being driven
#[derive(Clone, Copy)]
enum Stop {
    /// Its `w` is 0.
    Fits,
    Low,
    High,
    /// Another one that was at a limit must become clamped.
    Clamp(usize),
    /// A clamped one is at its limit.
    HoldLow(usize),
    HoldHigh(usize),
}

impl<'a> Solver<'a> {
    /// How many numbers it needs for `n` unknowns: `l`, `d`, the two next rows and the sides, which start as [`LOW`]
    fn numbers(n: usize) -> usize {
        n * pad(n) + 4 * n
    }

    /// `numbers`: [`Solver::numbers`] of 0. `places`: twice, `order`: once as many as there are unknowns
    fn new(e: Equations<'a>, free: usize, numbers: &'a mut [f32], places: &'a mut [usize], order: &'a mut [i32]) -> Solver<'a> {
        let n = e.x.len();
        let skip = pad(n);
        let (rows, place) = places.split_at_mut(n);
        for (k, (row, place)) in rows.iter_mut().zip(&mut *place).enumerate() {
            (*row, *place) = (k * skip, k);
        }
        let (l, numbers) = numbers.split_at_mut(n * skip);
        let (d, numbers) = numbers.split_at_mut(n);
        let (next_undivided, numbers) = numbers.split_at_mut(n);
        let (next, side) = numbers.split_at_mut(n);
        let mut s = Solver {
            e,
            n,
            skip,
            free,
            clamped: 0,
            held: 0,
            rows,
            l,
            d,
            order,
            next_undivided,
            next,
            place,
            side,
        };
        s.e.x.fill(0.0);

        // More without limits: also to the front. Friction does not count, its limits come later.
        for k in free..n {
            if s.e.limited_by.as_ref().is_some_and(|f| f[k] >= 0) {
                continue;
            }
            if s.e.low[k] == f32::NEG_INFINITY && s.e.high[k] == f32::INFINITY {
                s.swap(s.free, k, false);
                s.free += 1;
            }
        }
        let free = s.free;
        if free > 0 {
            for k in 0..free {
                s.l[k * skip..][..=k].copy_from_slice(&s.e.a[k * skip..][..=k]);
            }
            factor_ldlt(s.l, s.d, free, skip);
            s.e.x[..free].copy_from_slice(&s.e.b[..free]);
            solve_ldlt(s.l, &s.d[..free], &mut s.e.x[..free], free, skip);
            s.e.w[..free].fill(0.0);
            for k in 0..free {
                s.order[k] = k as i32;
            }
            s.clamped = free;
        }
        // Friction to the end
        let mut at_end = 0;
        for k in (free..n).rev() {
            if s.e.limited_by.as_ref().is_some_and(|f| f[k] >= 0) {
                s.swap(k, n - 1 - at_end, true);
                at_end += 1;
            }
        }
        s
    }

    /// `swapProblem`, `swapRowsAndCols`: two unknowns change places. `i1 <= i2`. `rows_only`: the numbers of the
    /// rows stay where they are in memory. Only the lower half of the matrix counts, but what the C++
    /// writes to the upper one is written here too.
    fn swap(&mut self, i1: usize, i2: usize, rows_only: bool) {
        if i1 == i2 {
            return;
        }
        let (a, rows, n) = (&mut *self.e.a, &mut *self.rows, self.n);
        let (row1, row2) = (rows[i1], rows[i2]);
        for (i, &row) in rows[..i2].iter().enumerate().skip(i1 + 1) {
            a[row1 + i] = a[row + i1];
            a[row + i1] = a[row2 + i];
        }
        a[row1 + i2] = a[row1 + i1];
        a[row1 + i1] = a[row2 + i1];
        a[row2 + i1] = a[row2 + i2];
        if rows_only {
            rows.swap(i1, i2);
        } else {
            let (before, from2) = a.split_at_mut(row2);
            before[row1..row1 + n].swap_with_slice(&mut from2[..n]);
        }
        for &row in &rows[i2 + 1..] {
            a.swap(row + i1, row + i2);
        }
        for v in [&mut *self.e.x, self.e.b, self.e.w, self.e.low, self.e.high] {
            v.swap(i1, i2);
        }
        self.place.swap(i1, i2);
        self.side.swap(i1, i2);
        if let Some(limited_by) = &mut self.e.limited_by {
            limited_by.swap(i1, i2);
        }
    }

    fn row(&self, i: usize) -> &[f32] {
        &self.e.a[self.rows[i]..][..self.n]
    }

    /// The places of those at a limit
    fn held_places(&self) -> std::ops::Range<usize> {
        self.clamped..self.clamped + self.held
    }

    /// First half of `solve1`: what the row of `i` would be in the factorised matrix
    fn prepare_row(&mut self, i: usize) {
        let (clamped, free) = (self.clamped, self.free);
        let row = &self.e.a[self.rows[i]..];
        let undivided = &mut self.next_undivided[..clamped];
        undivided[..free].copy_from_slice(&row[..free]);
        for (to, &c) in undivided[free..].iter_mut().zip(&self.order[free..clamped]) {
            *to = row[c as usize];
        }
        solve_l1(self.l, undivided, clamped, self.skip);
        for ((to, from), d) in self.next.iter_mut().zip(undivided).zip(&*self.d) {
            *to = *from * d;
        }
    }

    /// `solve1`: how the clamped ones change when `i` grows, or shrinks if not `up`
    fn change_of_clamped(&mut self, i: usize, up: bool, change: &mut [f32], scratch: &mut [f32]) {
        let clamped = self.clamped;
        if clamped == 0 {
            return;
        }
        self.prepare_row(i);
        scratch[..clamped].copy_from_slice(&self.next[..clamped]);
        solve_l1t(self.l, &mut scratch[..clamped], clamped, self.skip);
        for (&c, &by) in self.order[..clamped].iter().zip(&*scratch) {
            change[c as usize] = if up { -by } else { by };
        }
    }

    /// `transfer_i_to_C`: `i` becomes clamped. Its row is prepared.
    fn clamp(&mut self, i: usize) {
        let clamped = self.clamped;
        let corner = self.row(i)[i];
        self.d[clamped] = if clamped > 0 {
            self.l[clamped * self.skip..][..clamped].copy_from_slice(&self.next[..clamped]);
            1.0 / (corner - dot(&self.next[..clamped], &self.next_undivided[..clamped]))
        } else {
            1.0 / corner
        };
        self.swap(clamped, i, true);
        self.order[clamped] = clamped as i32;
        self.clamped += 1;
    }

    /// `transfer_i_from_N_to_C`
    fn clamp_held(&mut self, i: usize) {
        if self.clamped > 0 {
            self.prepare_row(i);
        }
        self.clamp(i);
        self.held -= 1;
    }

    /// `transfer_i_from_C_to_N`
    fn hold_clamped(&mut self, i: usize) {
        let clamped = self.clamped;
        let order = &mut self.order[..clamped];
        if let Some(j) = order.iter().position(|&c| c as usize == i) {
            let (a, rows) = (&*self.e.a, &*self.rows);
            ldlt_remove(|i, j| a[rows[i] + j], order, self.l, self.d, j, self.skip);
            if let Some(k) = order.iter().position(|&c| c as usize == clamped - 1) {
                order[k] = order[j];
                order.copy_within(j + 1.., j);
            }
        }
        self.swap(i, clamped - 1, true);
        self.clamped -= 1;
        self.held += 1;
    }

    /// The limits of friction, from what presses on it
    fn limit_friction(&mut self, first: usize, x: &mut [f32]) {
        for (&place, &value) in self.place.iter().zip(&*self.e.x) {
            x[place] = value;
        }
        let Some(limited_by) = &self.e.limited_by else { return };
        for k in first..self.n {
            // In the C++ an unknown that is not there is whatever lies in memory. Here nothing presses.
            let pressure = x.get(limited_by[k] as usize).copied().unwrap_or(0.0);
            if pressure == 0.0 {
                self.e.high[k] = 0.0;
                self.e.low[k] = 0.0;
            } else {
                self.e.high[k] = (self.e.high[k] * pressure).abs();
                self.e.low[k] = -self.e.high[k];
            }
        }
    }

    /// How far `i` can be driven, and what stops it. `dx`, `dw`: how everything changes on the way
    fn step(&self, i: usize, up: bool, dx: &[f32], dw: &[f32]) -> (f32, Stop) {
        let Equations { x, w, low, high, .. } = &self.e;
        let mut way = (-w[i] / dw[i], Stop::Fits);
        let shorter = |way: &mut (f32, Stop), to: f32, what: Stop| {
            if to < way.0 {
                *way = (to, what);
            }
        };
        if up {
            if high[i] < f32::INFINITY {
                shorter(&mut way, high[i] - x[i], Stop::High);
            }
        } else if low[i] > f32::NEG_INFINITY {
            shorter(&mut way, -(low[i] - x[i]), Stop::Low);
        }
        // Four at a time to see whether any could stop it, then those one by one
        let held = self.held_places();
        let mut k = held.start;
        while k < held.end {
            let four = k + 4 <= held.end;
            // SAFETY: all lists are as long as `x`, and `held` is in them.
            let any = !four || unsafe {
                let at = |list: &[f32]| _mm_loadu_ps(list.as_ptr().add(k));
                let change = at(dw);
                let leaves = _mm_cmplt_ps(_mm_xor_ps(change, at(self.side)), _mm_setzero_ps());
                let to = _mm_div_ps(_mm_xor_ps(at(w), _mm_set1_ps(-0.0)), change);
                _mm_movemask_ps(_mm_and_ps(leaves, _mm_cmplt_ps(to, _mm_set1_ps(way.0)))) != 0
            };
            let end = if four { k + 4 } else { held.end };
            if any {
                for k in k..end {
                    let leaves = if self.side[k].is_sign_negative() { dw[k] > 0.0 } else { dw[k] < 0.0 };
                    if leaves && !(low[k] == 0.0 && high[k] == 0.0) {
                        shorter(&mut way, -w[k] / dw[k], Stop::Clamp(k));
                    }
                }
            }
            k = end;
        }
        let mut k = self.free;
        while k < self.clamped {
            let four = k + 4 <= self.clamped;
            // SAFETY: as above
            let any = !four || unsafe {
                let at = |list: &[f32]| _mm_loadu_ps(list.as_ptr().add(k));
                let change = at(dx);
                let down = _mm_cmplt_ps(change, _mm_setzero_ps());
                let limit = _mm_or_ps(_mm_and_ps(down, at(low)), _mm_andnot_ps(down, at(high)));
                let to = _mm_div_ps(_mm_sub_ps(limit, at(x)), change);
                // With no change `to` can be anything, but then nothing happens below.
                _mm_movemask_ps(_mm_cmplt_ps(to, _mm_set1_ps(way.0))) != 0
            };
            let end = if four { k + 4 } else { self.clamped };
            if any {
                for k in k..end {
                    if dx[k] < 0.0 && low[k] > f32::NEG_INFINITY {
                        shorter(&mut way, (low[k] - x[k]) / dx[k], Stop::HoldLow(k));
                    }
                    if dx[k] > 0.0 && high[k] < f32::INFINITY {
                        shorter(&mut way, (high[k] - x[k]) / dx[k], Stop::HoldHigh(k));
                    }
                }
            }
            k = end;
        }
        way
    }

    /// Drives `i` to where it fits. An error is a step that goes nowhere or backwards.
    fn drive(&mut self, i: usize, dx: &mut [f32], dw: &mut [f32]) -> Result<(), f32> {
        loop {
            let up = self.e.w[i] <= 0.0;
            let sign = if up { 1.0 } else { -1.0 };
            self.change_of_clamped(i, up, dx, dw);
            let clamped = self.clamped;
            let held = self.held_places();
            // SAFETY: a row has `n` numbers, and no more than that are clamped.
            unsafe { dots(&mut dw[held.clone()], |k| self.row(held.start + k).as_ptr(), &dx[..clamped]) };
            let row = &self.e.a[self.rows[i]..];
            for (dw, by) in dw[self.held_places()].iter_mut().zip(&row[self.held_places()]) {
                *dw += sign * by;
            }
            dw[i] = dot(&row[..clamped], dx) + row[i] * sign;

            let (size, stop) = self.step(i, up, dx, dw);
            if size <= 0.0 {
                return Err(size);
            }
            let held = self.held_places();
            let Equations { x, w, low, high, .. } = &mut self.e;
            for (x, dx) in x[..clamped].iter_mut().zip(&*dx) {
                *x += size * dx;
            }
            x[i] += size * sign;
            for (w, dw) in w[held.clone()].iter_mut().zip(&dw[held]) {
                *w += size * dw;
            }
            w[i] += size * dw[i];

            match stop {
                Stop::Fits => {
                    w[i] = 0.0;
                    self.clamp(i);
                    return Ok(());
                }
                Stop::Low => {
                    x[i] = low[i];
                    self.side[i] = LOW;
                    self.held += 1;
                    return Ok(());
                }
                Stop::High => {
                    x[i] = high[i];
                    self.side[i] = HIGH;
                    self.held += 1;
                    return Ok(());
                }
                Stop::Clamp(k) => {
                    w[k] = 0.0;
                    self.clamp_held(k);
                }
                Stop::HoldLow(k) => {
                    x[k] = low[k];
                    self.side[k] = LOW;
                    self.hold_clamped(k);
                }
                Stop::HoldHigh(k) => {
                    x[k] = high[k];
                    self.side[k] = HIGH;
                    self.hold_clamped(k);
                }
            }
        }
    }
}

/// `dSolveLCP`. `free`: how many unknowns at the start have no limits. The size of a step that went nowhere is
/// returned as an error. What was found up to there is in `x` and `w` then, and the rest is 0.
pub fn solve(e: Equations, free: usize) -> Result<(), f32> {
    let n = e.x.len();
    let skip = pad(n);
    if free >= n {
        factor_ldlt(e.a, e.w, n, skip);
        solve_ldlt(e.a, e.w, e.b, n, skip);
        e.x.copy_from_slice(e.b);
        e.w.fill(0.0);
        return Ok(());
    }
    // One piece of memory for all lists of a kind: there are many small problems.
    let mut numbers = Scratch::filled(Solver::numbers(n) + 2 * n, 0.0f32);
    let (mut places, mut order) = (Scratch::filled(2 * n, 0usize), Scratch::filled(n, 0i32));
    let (changes, numbers) = numbers.split_at_mut(2 * n);
    let (dx, dw) = changes.split_at_mut(n);
    let mut s = Solver::new(e, free, numbers, &mut places, &mut order);
    let mut friction_known = false;
    let mut result = Ok(());
    for i in s.free..n {
        if !friction_known && s.e.limited_by.as_ref().is_some_and(|f| f[i] >= 0) {
            s.limit_friction(i, dw);
            friction_known = true;
        }
        let row = s.row(i);
        let held = s.held_places();
        let w = dot(&row[..s.clamped], s.e.x) + dot(&row[held.clone()], &s.e.x[held]) - s.e.b[i];
        s.e.w[i] = w;
        if s.e.low[i] == 0.0 && w >= 0.0 {
            s.held += 1;
            s.side[i] = LOW;
        } else if s.e.high[i] == 0.0 && w <= 0.0 {
            s.held += 1;
            s.side[i] = HIGH;
        } else if w == 0.0 {
            if s.clamped > 0 {
                s.prepare_row(i);
            }
            s.clamp(i);
        } else {
            result = s.drive(i, dx, dw);
            if result.is_err() {
                if i < n - 1 {
                    s.e.x[i..].fill(0.0);
                    s.e.w[i..].fill(0.0);
                }
                break;
            }
        }
    }
    // Back to the caller's places
    for v in [s.e.x, s.e.w] {
        dx.copy_from_slice(v);
        for (&place, &value) in s.place.iter().zip(&*dx) {
            v[place] = value;
        }
    }
    result
}

// ---- C interface, for the test rig ../../../oracle/physics_ode_lcp ---------------------------

/// Returns 1, or the size of a step that went nowhere (0 or less) if it gave up.
///
/// # Safety
/// `a` must be `n` rows, `pad(n)` apart, the others have `n` numbers, and none overlap. `limited_by` may be
/// null. If not, the first `free` in it are negative.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ode_solve_lcp(
    n: i32,
    a: *mut f32,
    x: *mut f32,
    b: *mut f32,
    w: *mut f32,
    free: i32,
    low: *mut f32,
    high: *mut f32,
    limited_by: *mut i32,
) -> f32 {
    let n = n.max(0) as usize;
    let equations = Equations {
        a: from_raw_parts_mut(a, extent(n, n, pad(n))),
        x: from_raw_parts_mut(x, n),
        b: from_raw_parts_mut(b, n),
        w: from_raw_parts_mut(w, n),
        low: from_raw_parts_mut(low, n),
        high: from_raw_parts_mut(high, n),
        limited_by: if limited_by.is_null() { None } else { Some(from_raw_parts_mut(limited_by, n)) },
    };
    solve(equations, free.max(0) as usize).err().unwrap_or(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of weight 2 on the ground, pushed sideways by 3 with friction of a half: it slides.
    #[test]
    fn friction_ends_at_its_limit() {
        let mut a = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let (mut x, mut w) = ([9.0; 2], [9.0; 2]);
        let (mut b, mut low, mut high, mut by) = ([2.0, -3.0], [0.0, -0.5], [f32::INFINITY, 0.5], [-1, 0]);
        let e = Equations { a: &mut a, x: &mut x, b: &mut b, w: &mut w, low: &mut low, high: &mut high, limited_by: Some(&mut by) };
        assert_eq!(solve(e, 0), Ok(()));
        assert_eq!((x, w), ([2.0, -1.0], [0.0, 2.0]));
    }
    /// Friction that depends on an unknown that is not there gets no force, and nothing breaks.
    #[test]
    fn friction_of_nothing() {
        for nowhere in [2, i32::MAX] {
            let mut a = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0];
            let (mut x, mut w) = ([9.0; 2], [9.0; 2]);
            let (mut b, mut low, mut high, mut by) = ([2.0, -3.0], [0.0, -0.5], [f32::INFINITY, 0.5], [-1, nowhere]);
            let e = Equations { a: &mut a, x: &mut x, b: &mut b, w: &mut w, low: &mut low, high: &mut high, limited_by: Some(&mut by) };
            assert_eq!(solve(e, 0), Ok(()));
            assert_eq!(x, [2.0, 0.0]);
        }
    }
}

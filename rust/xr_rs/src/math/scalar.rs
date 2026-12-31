//! Functions on single numbers, from `vector.h`, `_std_extensions.h` and `_bitwise.h`.

use super::{crt, EPS, PI_DIV_2, PI};

/// `_min`, `std::min`: the first value unless the second is smaller. Not `f32::min`, which treats
/// NaN differently.
#[inline(always)]
pub fn min(a: f32, b: f32) -> f32 {
    if b < a {
        b
    } else {
        a
    }
}

/// `_max`, `std::max`: the first value unless the second is larger.
#[inline(always)]
pub fn max(a: f32, b: f32) -> f32 {
    if a < b {
        b
    } else {
        a
    }
}

/// `clamp`, `clampr`. NaN stays NaN, and `low > high` does not panic: `low` is tried first.
#[inline(always)]
pub fn clamp(val: f32, low: f32, high: f32) -> f32 {
    if val < low {
        low
    } else if val > high {
        high
    } else {
        val
    }
}

/// `clamp`, `clampr` for whole numbers.
#[inline(always)]
pub fn clamp_i(val: i32, low: i32, high: i32) -> i32 {
    if val < low {
        low
    } else if val > high {
        high
    } else {
        val
    }
}

/// `fsimilar`. C++ uses [`EPS`] if no `cmp` is given.
#[inline(always)]
pub fn similar(a: f32, b: f32, cmp: f32) -> bool {
    (a - b).abs() < cmp
}

/// `fis_zero`. C++ uses [`EPS_S`](super::EPS_S) if no `cmp` is given.
#[inline(always)]
pub fn is_zero(val: f32, cmp: f32) -> bool {
    val.abs() < cmp
}

/// `_valid(float)`: neither infinite nor NaN.
///
/// The C++ also asks for denormals, but only after turning the number into a double, where no
/// float is one.
#[inline(always)]
pub fn is_valid(x: f32) -> bool {
    x.is_finite()
}

#[inline]
pub fn deg2rad(val: f32) -> f32 {
    val * PI / 180.0
}

#[inline]
pub fn rad2deg(val: f32) -> f32 {
    val * 180.0 / PI
}

/// `snapto`: the nearest multiple of `snap`.
#[inline]
pub fn snap_to(value: f32, snap: f32) -> f32 {
    if snap <= 0.0 {
        return value;
    }
    i_floor((value + (snap * 0.5)) / snap) as f32 * snap
}

/// `_lerp`. One of the two products is in double precision, as in C++.
#[inline]
pub fn lerp(a: f32, b: f32, factor: f32) -> f32 {
    ((a as f64 * (1.0 - factor as f64)) + (b * factor) as f64) as f32
}

/// `_lerpc`: [`lerp`] with the factor held between 0 and 1.
#[inline]
pub fn lerp_clamped(a: f32, b: f32, factor: f32) -> f32 {
    lerp(a, b, clamp(factor, 0.0, 1.0))
}

/// `_inertion`
#[inline]
pub fn inertion(cur: f32, target: f32, friction: f32) -> f32 {
    let friction_i = 1.0 - friction;
    cur * friction + target * friction_i
}

/// `_powf`: exponents close to 2, 1/2, 1 and 0 are treated as exactly those.
#[inline]
pub fn pow(x: f32, y: f32) -> f32 {
    if similar(y, 2.0, EPS) {
        return x * x;
    }
    if similar(y, 0.5, EPS) {
        return x.sqrt();
    }
    if similar(y, 1.0, EPS) {
        return x;
    }
    if similar(y, 0.0, EPS) {
        return 1.0;
    }
    crt::powf(x, y)
}

/// `are_ordered`: whether `b` is between `a` and `c`, whichever of those is larger.
#[inline]
pub fn are_ordered(a: f32, b: f32, c: f32) -> bool {
    (b >= a && b <= c) || (b <= a && b >= c)
}

/// `is_between`
#[inline]
pub fn is_between(value: f32, left: f32, right: f32) -> bool {
    are_ordered(left, value, right)
}

/// A C++ `int(x)` on x64: what does not fit, and NaN, gives `i32::MIN`. Rust's `as` gives the
/// nearest number that fits, and 0 for NaN.
#[inline]
pub fn trunc(x: f32) -> i32 {
    if x >= -2_147_483_648.0 && x < 2_147_483_648.0 {
        x as i32
    } else {
        i32::MIN
    }
}

/// `iFloor`: floor on the bits of the number. Not a true floor for huge values, and shift counts
/// wrap at 32, as they do on x64.
#[inline]
pub fn i_floor(x: f32) -> i32 {
    let a = x.to_bits() as i32;
    let (r, exact) = integer_part(a);
    let sign = a >> 31;
    (r.wrapping_sub(exact & sign)) & exponent_mask(a) ^ sign
}

/// `iCeil`
#[inline]
pub fn i_ceil(x: f32) -> i32 {
    let a = x.to_bits() as i32;
    let (r, exact) = integer_part(a);
    let sign = !(a.wrapping_sub(1) >> 31);
    ((r.wrapping_sub(exact & sign)) & exponent_mask(a) ^ sign).wrapping_neg()
}

#[inline(always)]
fn exponent_of(a: i32) -> i32 {
    (a >> 23) & 0xff
}

/// The whole part without its sign, and 1 if there is nothing after the point (`imask` in C++).
#[inline(always)]
fn integer_part(a: i32) -> (i32, i32) {
    let shift = (127 + 31) - exponent_of(a);
    let r = (((a as u32) << 8) | (1 << 31)).wrapping_shr(shift as u32) as i32;
    let fraction = 1i32.wrapping_shl((shift + 31 - 127) as u32).wrapping_sub(1) >> 8;
    (r, (fraction & a == 0) as i32)
}

/// All ones if the number is at least 1, else zero.
#[inline(always)]
fn exponent_mask(a: i32) -> i32 {
    ((127 + 31) - exponent_of(a) - 32) >> 31
}

/// `fis_gremlin`: a number too large or too small to compute with.
#[inline]
pub fn is_gremlin(f: f32) -> bool {
    ((exponent_of(f.to_bits() as i32) - 0x20) as u8) > 0xc0
}

/// `fis_denormal`. Zero counts too, as in C++.
#[inline]
pub fn is_denormal(f: f32) -> bool {
    f.to_bits() & 0x7f80_0000 == 0
}

/// `apx_InvSqrt`: about `1 / sqrt(n)`.
#[inline]
pub fn apx_inv_sqrt(n: f32) -> f32 {
    let y = f32::from_bits(((0xBE80_0000u32 as i32).wrapping_sub(n.to_bits() as i32) >> 1) as u32);
    y * (1.47 - 0.47 * n * y * y)
}

/// `apx_asin`: only for 0 to 1.
#[inline]
pub fn apx_asin(x: f32) -> f32 {
    let x2 = x * x;
    x * (0.892399 + x2 * (1.693204 + x2 * (-3.853735 + x2 * 2.838933)))
}

/// `apx_acos`: only for 0 to 1.
#[inline]
pub fn apx_acos(x: f32) -> f32 {
    PI_DIV_2 - apx_asin(x)
}

/// `btwLowestBitMask`
#[inline]
pub fn lowest_bit(v: u32) -> u32 {
    v & v.wrapping_neg()
}

/// `btwIsPow2`. Zero counts as one, as in C++.
#[inline]
pub fn is_pow2(v: u32) -> bool {
    lowest_bit(v) == v
}

/// `btwPow2_Ceil`: the next power of two, 0 for 0. C++ never returns if there is none in 32 bits;
/// here that gives 0.
#[inline]
pub fn pow2_ceil(v: u32) -> u32 {
    if v == 0 {
        0
    } else {
        v.checked_next_power_of_two().unwrap_or(0)
    }
}

/// `btwCount1`: how many bits are set.
#[inline]
pub fn count_ones(v: u32) -> u32 {
    v.count_ones()
}

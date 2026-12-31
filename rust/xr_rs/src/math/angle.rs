//! Angles in radians, from `vector.h`.

use super::scalar::{clamp, i_ceil, i_floor, is_between};
use super::{Vec3, EPS_S, PI, PI_MUL_2};

/// `angle_normalize_always`: any angle to 0..2PI.
#[inline]
pub fn normalize_always(a: f32) -> f32 {
    let div = a / PI_MUL_2;
    let rnd = if div > 0.0 { i_floor(div) } else { i_ceil(div) };
    let mut frac = div - rnd as f32;
    if frac < 0.0 {
        frac += 1.0;
    }
    frac * PI_MUL_2
}

/// `angle_normalize`: the same, but an angle already in 0..=2PI is returned as it is.
#[inline]
pub fn normalize(a: f32) -> f32 {
    if a >= 0.0 && a <= PI_MUL_2 {
        a
    } else {
        normalize_always(a)
    }
}

/// `angle_normalize_signed`: to -PI..PI.
#[inline]
pub fn normalize_signed(a: f32) -> f32 {
    if a >= -PI && a <= PI {
        return a;
    }
    let angle = normalize_always(a);
    if angle > PI {
        angle - PI_MUL_2
    } else {
        angle
    }
}

/// The short way round: a difference of two angles brought to -PI..PI.
#[inline(always)]
fn short_way(diff: f32) -> f32 {
    if diff > 0.0 {
        if diff > PI {
            return diff - PI_MUL_2;
        }
    } else if diff < -PI {
        return diff + PI_MUL_2;
    }
    diff
}

/// `angle_difference_signed`: `a - b`, -PI..PI.
#[inline]
pub fn difference_signed(a: f32, b: f32) -> f32 {
    short_way(normalize_signed(a) - normalize_signed(b))
}

/// `angle_difference`: 0..PI.
#[inline]
pub fn difference(a: f32, b: f32) -> f32 {
    difference_signed(a, b).abs()
}

/// `angle_lerp(c, t, s, dt)`: turns `current` towards `target` at `speed`. Returns true when it
/// was already there; then `current` is left alone.
#[inline]
pub fn turn(current: &mut f32, target: f32, speed: f32, dt: f32) -> bool {
    let before = *current;
    let diff = short_way(target - before);
    let diff_a = diff.abs();
    if diff_a < EPS_S {
        return true;
    }
    let mut step = speed * dt;
    if step > diff_a {
        step = diff_a;
    }
    let mut c = before + (diff / diff_a) * step;
    if !is_between(c, before, target) {
        if c < 0.0 {
            c += PI_MUL_2;
        } else if c > PI_MUL_2 {
            c -= PI_MUL_2;
        }
    }
    *current = c;
    false
}

/// `angle_lerp(A, B, f)`: for angles in 0..2PI. The result can be outside of that.
#[inline]
pub fn lerp(a: f32, b: f32, f: f32) -> f32 {
    a + short_way(b - a) * f
}

/// `angle_inertion`: [`turn`], and then no further than `limit` from the target.
#[inline]
pub fn inertion(src: f32, target: f32, speed: f32, limit: f32, dt: f32) -> f32 {
    follow(src, normalize_signed(target), speed, limit, dt)
}

/// `angle_inertion_var`: faster the further away.
#[inline]
pub fn inertion_var(src: f32, target: f32, min_speed: f32, max_speed: f32, limit: f32, dt: f32) -> f32 {
    let target = normalize_signed(target);
    let src = normalize_signed(src);
    let speed = ((max_speed - min_speed) * difference(target, src) / limit).abs() + min_speed;
    follow(src, target, speed, limit, dt)
}

#[inline(always)]
fn follow(mut src: f32, target: f32, speed: f32, limit: f32, dt: f32) -> f32 {
    turn(&mut src, target, speed, dt);
    let src = normalize_signed(src);
    let away = difference_signed(src, target);
    src - (away - clamp(away, -limit, limit))
}

/// `EulerYawPitchRollInertion`: turns three angles at once, at most `speed * dt` together.
pub fn euler_inertion(current: Vec3, target: Vec3, speed: f32, dt: f32) -> Vec3 {
    let part = |c: f32, t: f32| short_way(normalize(t) - normalize(c));
    let mut diff = Vec3::new(part(current.x, target.x), part(current.y, target.y), part(current.z, target.z));
    let length = diff.magnitude();
    if length < EPS_S {
        return current;
    }
    let max_move = speed * dt;
    if length > max_move {
        diff = diff.mul(max_move / length);
    }
    let sum = current.add(diff);
    Vec3::new(normalize(sum.x), normalize(sum.y), normalize(sum.z))
}

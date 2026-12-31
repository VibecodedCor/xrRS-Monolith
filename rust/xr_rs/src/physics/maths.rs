// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// `dNormalize3` and its slow part are translated from there. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! Vector helpers from `src/xrPhysics/MathUtilsOde.h` and ODE's `odemath.h`.

use crate::math::Vec3;

/// `accurate_normalize_epsilon`
const SHORT: f32 = 1.192_092_896e-05;

/// `dRecipSqrt`: the reciprocal of the root. `Fvector::normalize` takes the root of the
/// reciprocal, which rounds differently.
#[inline(always)]
pub fn recip_sqrt(x: f32) -> f32 {
    1.0 / x.sqrt()
}

/// `accurate_normalize`: works for very short vectors too. A zero vector gives (1, 0, 0).
///
/// Single precision throughout, unlike `Fvector::exact_normalize`.
#[inline]
pub fn accurate_normalize(a: Vec3) -> Vec3 {
    let sqr = a.square_magnitude();
    if sqr > SHORT {
        a.mul(recip_sqrt(sqr))
    } else {
        normalize_short(a)
    }
}

/// `dNormalize3` of ODE: the same, but the limit itself and NaN count as long.
#[inline]
pub fn ode_normalize(a: Vec3) -> Vec3 {
    let sqr = a.square_magnitude();
    if sqr < SHORT {
        normalize_short(a)
    } else {
        a.mul(recip_sqrt(sqr))
    }
}

/// `dNormalize3_slow`: scales by the largest component first.
#[cold]
pub fn normalize_short(a: Vec3) -> Vec3 {
    let Vec3 { x, y, z } = a;
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    if ay > ax && !(az > ay) {
        let (x, z) = (x / ay, z / ay);
        let l = recip_sqrt(x * x + z * z + 1.0);
        Vec3::new(x * l, l.copysign(y), z * l)
    } else if ay > ax || az > ax {
        let (x, y) = (x / az, y / az);
        let l = recip_sqrt(x * x + y * y + 1.0);
        Vec3::new(x * l, y * l, l.copysign(z))
    } else if ax <= 0.0 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        let (y, z) = (y / ax, z / ax);
        let l = recip_sqrt(y * y + z * z + 1.0);
        Vec3::new(l.copysign(x), y * l, z * l)
    }
}

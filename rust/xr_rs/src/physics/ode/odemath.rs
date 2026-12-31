// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! `odemath.cpp`.

use super::super::maths::recip_sqrt;
use crate::math::Vec3;

/// `M_SQRT1_2`: at least one of the first two parts of a unit vector is large enough if the third
/// is not above it.
const HALF_ROOT: f32 = 0.707_106_77;

/// `dNormalize4`. All zeros give (1, 0, 0, 0).
pub fn normalize4(a: [f32; 4]) -> [f32; 4] {
    let l = a[0] * a[0] + a[1] * a[1] + a[2] * a[2] + a[3] * a[3];
    if l > 0.0 {
        let l = recip_sqrt(l);
        [a[0] * l, a[1] * l, a[2] * l, a[3] * l]
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

/// `dPlaneSpace`: two directions across `n` and each other. `n` has the length 1.
pub fn plane_space(n: Vec3) -> (Vec3, Vec3) {
    if n.z.abs() > HALF_ROOT {
        let a = n.y * n.y + n.z * n.z;
        let k = recip_sqrt(a);
        let p = Vec3::new(0.0, -n.z * k, n.y * k);
        (p, Vec3::new(a * k, -n.x * p.z, n.x * p.y))
    } else {
        let a = n.x * n.x + n.y * n.y;
        let k = recip_sqrt(a);
        let p = Vec3::new(-n.y * k, n.x * k, 0.0);
        (p, Vec3::new(-n.z * p.y, n.z * p.x, a * k))
    }
}

// ---- What C++ calls: src/3rd party/ode/include/ode/odemath.h ------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_space_is_square() {
        assert_eq!(plane_space(Vec3::new(0.0, 0.0, 1.0)), (Vec3::new(0.0, -1.0, 0.0), Vec3::new(1.0, -0.0, -0.0)));
        assert_eq!(plane_space(Vec3::new(0.0, 1.0, 0.0)), (Vec3::new(-1.0, 0.0, 0.0), Vec3::new(-0.0, -0.0, 1.0)));
    }
}

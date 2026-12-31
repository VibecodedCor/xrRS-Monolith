//! The engine's 3D maths, for every Rust module: a port of the headers behind
//! `src/xrCore/vector.h`.
//!
//! | here | C++ | file |
//! |---|---|---|
//! | [`Vec2`], [`Vec3`], [`Vec4`] | `Fvector2`, `Fvector`, `Fvector4` | `_vector2.h`, `_vector3d.h`, `_vector3d_ext.h`, `_vector4.h` |
//! | [`Matrix`], [`Matrix33`] | `Fmatrix`, `Fmatrix33` | `_matrix.h`, `_matrix33.h` |
//! | [`Quat`] | `Fquaternion` | `_quaternion.h` |
//! | [`Box3`], [`Box2`] | `Fbox`, `Fbox2` | `_fbox.h`, `_fbox2.h` |
//! | [`Plane`], [`Plane2`] | `Fplane`, `Fplane2` | `_plane.h`, `_plane2.h` |
//! | [`Sphere`], [`Obb`], [`Cylinder`] | `Fsphere`, `Fobb`, `Fcylinder` | `_sphere.h` and `.cpp`, `_obb.h`, `_cylinder.h` |
//! | [`Rect`], [`Color`], [`Random`] | `Frect`, `Fcolor`, `CRandom` | `_rect.h`, `_color.h`, `_random.h` |
//! | [`IVec2`], [`IRect`] | `Ivector2`, `Irect` | `_vector2.h`, `_rect.h` |
//! | [`scalar`], [`angle`], [`pack`] | free functions | `vector.h`, `_std_extensions.h`, `_bitwise.h`, `_compressed_normal.cpp`, `net_utils.h` |
//!
//! # Results are the same bits as in C++
//!
//! * Every formula has the operations of the header in the order of the header. Do not simplify
//!   one: `(a + b) + c` and `a + (b + c)` round differently. Nothing here uses fused
//!   multiply-add.
//! * Comparisons keep their direction, because that decides what NaN does. [`min`](scalar::min)
//!   and [`max`](scalar::max) are `std::min` and `std::max`, not `f32::min` and `f32::max`.
//! * Sine, exponent and the like come from the C library, and only through [`crt`].
//!
//! `oracle/math` compares all of it with the headers.
//!
//! # From C++ to Rust
//!
//! * C++ writes the result into the object: `r.sub(a, b)`. Here a method returns it:
//!   `r = a.sub(b)`. `a.sub(b)` in C++ is `a = a.sub(b)`.
//! * In C++ the result can be one of the arguments, as in `v.crossproduct(v, w)`, and then the
//!   later components are made from the new earlier ones. A method here always works on the old
//!   values. Watch for such calls when porting; `crossproduct`, `transform_tiny`,
//!   `transform_dir`, `transform` and the matrix products are where it matters.
//! * `a / s` multiplies by `1 / s` and `a.div(s)` divides, exactly as in C++. They round
//!   differently.
//! * All types have the memory layout of the C++ ones, so they can cross the C interface.

// The comparisons and constants are written the way C++ has them, and the methods have C++ names.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_range_contains, clippy::excessive_precision)]
#![allow(clippy::should_implement_trait, clippy::too_many_arguments, clippy::approx_constant)]
#![allow(clippy::wrong_self_convention, clippy::suspicious_arithmetic_impl)]

pub mod angle;
pub mod boxes;
pub mod color;
pub mod crt;
pub mod cylinder;
pub mod half;
pub mod matrix;
pub mod matrix33;
pub mod obb;
pub mod pack;
pub mod plane;
pub mod quat;
pub mod random;
pub mod rect;
pub mod scalar;
pub mod shape;
pub mod sphere;
pub mod vec2;
pub mod vec3;
pub mod vec4;

pub use boxes::{Box2, Box3};
pub use color::Color;
pub use cylinder::Cylinder;
pub use matrix::Matrix;
pub use matrix33::Matrix33;
pub use obb::Obb;
pub use plane::{Plane, Plane2};
pub use quat::Quat;
pub use random::Random;
pub use rect::{IRect, Rect};
pub use sphere::Sphere;
pub use vec2::{IVec2, Vec2};
pub use vec3::Vec3;
pub use vec4::Vec4;

pub const EPS_S: f32 = 0.000_000_1;
pub const EPS: f32 = 0.000_01;
pub const EPS_L: f32 = 0.001;

pub const PI: f32 = 3.141_592_653_589_793_238_462_643_383_279_5;
pub const PI_MUL_2: f32 = 6.283_185_307_179_586_476_925_286_766_559_0;
pub const PI_MUL_3: f32 = 9.424_777_960_769_379_715_387_930_149_838_5;
pub const PI_MUL_4: f32 = 12.566_370_614_359_172_953_850_573_533_118;
pub const PI_MUL_6: f32 = 18.849_555_921_538_759_430_775_860_299_677;
pub const PI_MUL_8: f32 = 25.132_741_228_718_345_907_701_147_066_236;
pub const PI_DIV_2: f32 = 1.570_796_326_794_896_619_231_321_691_639_8;
pub const PI_DIV_3: f32 = 1.047_197_551_196_597_746_154_214_461_093_2;
pub const PI_DIV_4: f32 = 0.785_398_163_397_448_309_615_660_845_819_9;
pub const PI_DIV_6: f32 = 0.523_598_775_598_298_873_077_107_230_546_6;
pub const PI_DIV_8: f32 = 0.392_699_081_698_724_154_807_830_422_909_9;
pub const SQRT1_2: f32 = 0.707_106_781_186_547_524_400_844_362_104_8;

/// What a test of a ray against a sphere, box or cylinder found: `ERP_Result`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    None = 0,
    OriginInside = 1,
    OriginOutside = 2,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Vec2>(), size_of::<Vec3>(), size_of::<Vec4>()], [8, 12, 16]);
        assert_eq!([size_of::<Matrix>(), size_of::<Matrix33>(), size_of::<Quat>()], [64, 36, 16]);
        assert_eq!([size_of::<Box3>(), size_of::<Box2>()], [24, 16]);
        assert_eq!([size_of::<Plane>(), size_of::<Plane2>()], [16, 12]);
        assert_eq!([size_of::<Sphere>(), size_of::<Obb>(), size_of::<Cylinder>()], [16, 60, 32]);
        assert_eq!([size_of::<Rect>(), size_of::<Color>(), size_of::<Random>()], [16, 16, 4]);
        assert_eq!([size_of::<IVec2>(), size_of::<IRect>()], [8, 16]);
        assert_eq!(core::mem::offset_of!(Matrix, c), 48);
    }

    #[test]
    fn nan_goes_where_it_goes_in_cpp() {
        assert!(scalar::min(f32::NAN, 1.0).is_nan());
        assert_eq!(scalar::min(1.0, f32::NAN), 1.0);
        assert!(scalar::clamp(f32::NAN, 0.0, 1.0).is_nan());
        assert_eq!(scalar::trunc(f32::NAN), i32::MIN);
    }

    #[test]
    fn matrices_apply_the_right_one_first() {
        let turn = Matrix::rotate_y(PI_DIV_2);
        let shift = Matrix::translate(Vec3::new(1.0, 0.0, 0.0));
        let near = |a: Vec3, b: Vec3| assert!(a.similar(b, EPS_L), "{a:?} {b:?}");
        // Shifted first, then turned.
        near(turn.mul_43(&shift).transform_tiny(Vec3::ZERO), Vec3::new(0.0, 0.0, -1.0));
        near(shift.mul_43(&turn).transform_tiny(Vec3::ZERO), Vec3::new(1.0, 0.0, 0.0));
        let m = turn.mul(&shift);
        near(m.invert().transform_tiny(m.transform_tiny(Vec3::splat(2.0))), Vec3::splat(2.0));
    }

    #[test]
    fn rotations_and_back() {
        let q = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), 0.5);
        assert!(Quat::from_matrix(&Matrix::from_quat(q)).unwrap().similar(q, 0.0001));
        let (h, p, b) = Matrix::from_hpb(0.3, -0.2, 0.1).hpb();
        assert!((h - 0.3).abs() < EPS && (p + 0.2).abs() < EPS && (b - 0.1).abs() < EPS);
        let v = Vec3::from_hp(0.7, 0.2);
        let (h, p) = v.hp();
        assert!((h - 0.7).abs() < EPS && (p - 0.2).abs() < EPS);
    }

    #[test]
    fn shapes() {
        let ball = Sphere::around(&Box3::UNIT.corners());
        assert!(ball.p.magnitude() < EPS && (ball.r - 0.75f32.sqrt()).abs() < EPS);
        assert!(Sphere::around(&[]).r.is_nan());

        let start = Vec3::new(-5.0, 0.0, 0.0);
        let ahead = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(Box3::UNIT.pick2(start, ahead), (Pick::OriginOutside, Vec3::new(-0.5, 0.0, 0.0)));
        let mut dist = 100.0;
        assert!(Obb::UNIT.intersect_ray(start, ahead, &mut dist));
        assert_eq!(dist, 4.5);
        let can = Cylinder { center: Vec3::ZERO, direction: ahead, height: 2.0, radius: 1.0 };
        assert_eq!(can.intersect(start, ahead, &mut dist), Pick::OriginOutside);
        assert_eq!(dist, 4.0);
    }

    #[test]
    fn packed_directions() {
        for v in [Vec3::new(0.0, 0.0, 1.0), Vec3::new(-0.6, 0.8, 0.0), Vec3::new(0.36, -0.48, -0.8)] {
            assert!(pack::from_dir(pack::dir(v)).similar(v, 0.03));
        }
    }
}

//! Whole vectors at once, for what happens to every particle. Every step rounds like the one with single floats.

use super::{color_argb, color_floats, Particle, Vec3};
use std::arch::x86_64::*;
use std::ops::{Add, Div, Mul, Sub};

/// Four floats: a vector in the first three, and in the last whatever happened to be there.
#[derive(Clone, Copy)]
pub struct F4(pub __m128);

// SAFETY, for all intrinsics here: they are SSE and SSE2, which every x64 processor has.
#[allow(unused_unsafe)]
impl F4 {
    #[inline(always)]
    pub fn new(x: f32, y: f32, z: f32, w: f32) -> F4 {
        F4(unsafe { _mm_setr_ps(x, y, z, w) })
    }

    #[inline(always)]
    pub fn vec(v: Vec3) -> F4 {
        F4::new(v.x, v.y, v.z, 0.0)
    }

    #[inline(always)]
    pub fn all(x: f32) -> F4 {
        F4(unsafe { _mm_set1_ps(x) })
    }

    /// The four floats that start at word `at` of a particle.
    #[inline(always)]
    pub fn of<const AT: usize>(m: &Particle) -> F4 {
        const { assert!((AT + 4) * 4 <= size_of::<Particle>()) };
        F4(unsafe { _mm_loadu_ps((&raw const *m).cast::<f32>().add(AT)) })
    }

    /// Writes the vector, and not the fourth float, to word `at` of a particle.
    #[inline(always)]
    pub fn store<const AT: usize>(self, m: &mut Particle) {
        const { assert!((AT + 3) * 4 <= size_of::<Particle>()) };
        unsafe {
            let to = (&raw mut *m).cast::<f32>().add(AT);
            _mm_storel_epi64(to.cast(), _mm_castps_si128(self.0));
            _mm_store_ss(to.add(2), _mm_movehl_ps(self.0, self.0));
        }
    }

    /// Writes all four floats, the first to word `at` of a particle.
    #[inline(always)]
    pub fn store_all<const AT: usize>(self, m: &mut Particle) {
        const { assert!((AT + 4) * 4 <= size_of::<Particle>()) };
        unsafe { _mm_storeu_ps((&raw mut *m).cast::<f32>().add(AT), self.0) }
    }

    /// Without the last one.
    #[inline(always)]
    pub fn vec3(self) -> Vec3 {
        let [x, y, z, _] = self.to_array();
        Vec3 { x, y, z }
    }

    #[inline(always)]
    pub fn to_array(self) -> [f32; 4] {
        // SAFETY: both are four floats
        unsafe { std::mem::transmute(self.0) }
    }

    #[inline(always)]
    pub fn first(self) -> f32 {
        unsafe { _mm_cvtss_f32(self.0) }
    }

    #[inline(always)]
    pub fn xxxx(self) -> F4 {
        F4(unsafe { _mm_shuffle_ps::<0b00_00_00_00>(self.0, self.0) })
    }

    #[inline(always)]
    pub fn yyyy(self) -> F4 {
        F4(unsafe { _mm_shuffle_ps::<0b01_01_01_01>(self.0, self.0) })
    }

    #[inline(always)]
    pub fn zzzz(self) -> F4 {
        F4(unsafe { _mm_shuffle_ps::<0b10_10_10_10>(self.0, self.0) })
    }

    #[inline(always)]
    pub fn yzx(self) -> F4 {
        F4(unsafe { _mm_shuffle_ps::<0b11_00_10_01>(self.0, self.0) })
    }

    #[inline(always)]
    pub fn zxy(self) -> F4 {
        F4(unsafe { _mm_shuffle_ps::<0b11_01_00_10>(self.0, self.0) })
    }

    #[inline(always)]
    pub fn cross(self, o: F4) -> F4 {
        self.yzx() * o.zxy() - self.zxy() * o.yzx()
    }

    #[inline(always)]
    pub fn length2(self) -> f32 {
        let q = self * self;
        q.first() + q.yyyy().first() + q.zzzz().first()
    }

    /// `normalize`: anything but a zero vector.
    #[inline(always)]
    pub fn normalize(self) -> F4 {
        self * F4::all((1.0 / self.length2()).sqrt())
    }

    /// The processor's quick estimate, like the C++. Different processors give different last digits.
    #[inline(always)]
    pub fn inverse_sqrt(x: f32) -> F4 {
        F4(unsafe { _mm_rsqrt_ss(_mm_set_ss(x)) }).xxxx()
    }

    /// `color_rgba_f` of red, green, blue and alpha, in the last float.
    #[inline(always)]
    pub fn color(self) -> __m128 {
        unsafe {
            let v = _mm_mul_ps(self.0, _mm_set1_ps(255.0));
            // the packing limits them to 0 and 255; what is not a true floor is below 0
            let mut n = _mm_cvttps_epi32(v);
            if _mm_movemask_ps(_mm_castsi128_ps(_mm_cmpeq_epi32(n, _mm_set1_epi32(i32::MIN)))) != 0 {
                n = _mm_cvtsi32_si128(self.wild_color() as i32);
            } else {
                n = _mm_shuffle_epi32::<0b11_00_01_10>(n);
                n = _mm_packs_epi32(n, n);
                n = _mm_packus_epi16(n, n);
            }
            _mm_castsi128_ps(_mm_slli_si128::<12>(n))
        }
    }

    /// Red, green, blue and alpha rounded to a packed colour and back: `color_floats` of `color_argb`.
    #[inline(always)]
    pub fn through_color(self) -> F4 {
        unsafe {
            let n = _mm_cvttps_epi32(_mm_mul_ps(self.0, _mm_set1_ps(255.0)));
            if _mm_movemask_ps(_mm_castsi128_ps(_mm_cmpeq_epi32(n, _mm_set1_epi32(i32::MIN)))) != 0 {
                let [r, g, b, a] = color_floats(self.wild_color());
                return F4::new(r, g, b, a);
            }
            // to 16 bits, limited to 0 and 255, and back to 32 bits
            let zero = _mm_setzero_si128();
            let n = _mm_packs_epi32(n, n);
            let n = _mm_min_epi16(_mm_max_epi16(n, zero), _mm_set1_epi16(255));
            F4(_mm_mul_ps(_mm_set1_ps(1.0 / 255.0), _mm_cvtepi32_ps(_mm_unpacklo_epi16(n, zero))))
        }
    }

    /// The same for numbers that do not fit in an integer, or are none.
    #[cold]
    fn wild_color(self) -> u32 {
        let [r, g, b, a]: [f32; 4] = unsafe { std::mem::transmute(self.0) };
        color_argb(a, r, g, b)
    }

    /// The vector with the last float of `last`, where the others are 0.
    #[inline(always)]
    pub fn with(self, last: __m128) -> __m128 {
        unsafe { _mm_or_ps(_mm_and_ps(self.0, _mm_castsi128_ps(_mm_setr_epi32(-1, -1, -1, 0))), last) }
    }
}

macro_rules! each {
    ($trait:ident $method:ident $intrinsic:ident) => {
        impl $trait for F4 {
            type Output = F4;
            #[inline(always)]
            fn $method(self, o: F4) -> F4 {
                #[allow(unused_unsafe)]
                F4(unsafe { $intrinsic(self.0, o.0) })
            }
        }
    };
}
each!(Add add _mm_add_ps);
each!(Sub sub _mm_sub_ps);
each!(Mul mul _mm_mul_ps);
each!(Div div _mm_div_ps);

/// `transform_dir`
#[inline(always)]
pub fn turn(rows: &[F4; 4], v: F4) -> F4 {
    v.xxxx() * rows[0] + v.yyyy() * rows[1] + v.zzzz() * rows[2]
}

/// The smaller of two floats as `std::min(a, b)` gives it: the first when they are equal or not comparable.
#[inline(always)]
pub fn std_min(a: F4, b: F4) -> F4 {
    #[allow(unused_unsafe)]
    F4(unsafe { _mm_min_ps(b.0, a.0) })
}

/// `std::max(a, b)`
#[inline(always)]
pub fn std_max(a: F4, b: F4) -> F4 {
    #[allow(unused_unsafe)]
    F4(unsafe { _mm_max_ps(b.0, a.0) })
}

/// Words of a [`Particle`].
pub mod word {
    use super::Particle;
    use std::mem::offset_of;
    pub const POS: usize = offset_of!(Particle, pos) / 4;
    pub const POS_I: usize = offset_of!(Particle, pos_i) / 4;
    pub const VEL: usize = offset_of!(Particle, vel) / 4;
    pub const VEL_I: usize = offset_of!(Particle, vel_i) / 4;
    pub const SIZE: usize = offset_of!(Particle, size) / 4;
    pub const SIZE_I: usize = offset_of!(Particle, size_i) / 4;
    pub const COLOR: usize = offset_of!(Particle, color_r) / 4;
}

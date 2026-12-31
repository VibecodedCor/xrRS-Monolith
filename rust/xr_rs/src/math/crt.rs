//! The functions of the C maths library that the engine's maths uses. In the game this is
//! Microsoft's runtime (UCRT), the same one the C++ calls, so Rust and C++ get the same bits.
//!
//! All but [`pow`] take and return single precision. Where a header says `atan2(x, y)` with floats,
//! C++ picks the float version too.
//!
//! The square root is not here: IEEE 754 fixes its result, and `f32::sqrt` and `sqrtf` are the
//! same processor instruction.

mod c {
    extern "C" {
        pub fn sinf(x: f32) -> f32;
        pub fn cosf(x: f32) -> f32;
        pub fn tanf(x: f32) -> f32;
        pub fn acosf(x: f32) -> f32;
        pub fn asinf(x: f32) -> f32;
        pub fn atanf(x: f32) -> f32;
        pub fn atan2f(y: f32, x: f32) -> f32;
        pub fn expf(x: f32) -> f32;
        pub fn logf(x: f32) -> f32;
        pub fn powf(x: f32, y: f32) -> f32;
        pub fn pow(x: f64, y: f64) -> f64;
    }
}

/// `pow` of a float and a whole number: C++ takes doubles there.
#[inline]
pub fn pow(x: f64, y: f64) -> f64 {
    // SAFETY: takes and returns plain numbers.
    unsafe { c::pow(x, y) }
}

macro_rules! crt {
    ($($name:ident($($arg:ident),*);)*) => {$(
        #[inline]
        pub fn $name($($arg: f32),*) -> f32 {
            // SAFETY: takes and returns plain numbers.
            unsafe { c::$name($($arg),*) }
        }
    )*};
}
crt! {
    sinf(x);
    cosf(x);
    tanf(x);
    acosf(x);
    asinf(x);
    atanf(x);
    atan2f(y, x);
    expf(x);
    logf(x);
    powf(x, y);
}

/// The one of C, which every thread has for itself
pub fn rand() -> i32 {
    extern "C" {
        fn rand() -> i32;
    }
    // SAFETY: it needs nothing.
    unsafe { rand() }
}

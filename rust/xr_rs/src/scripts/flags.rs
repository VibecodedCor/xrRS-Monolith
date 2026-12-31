//! Flags of scripts, `flags16` and `flags32`

use super::bind::offer::{known, overload, Nothing};
use super::bind::whole::Whole;
use super::lua::State;

/// `Flags16` and `Flags32`
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Flags<T>(pub T);
known!(Flags<u16> = "?$_flags@G@", Flags<u32> = "?$_flags@I@");

macro_rules! flags {
    ($l:expr, $name:literal, $t:ty, $one:expr) => {
        Whole::<Flags<$t>>::new($name)
            .made_by(|| Flags::<$t>(0))
            .functions(vec![
                (c"get", vec![overload(|f: &mut Flags<$t>| f64::from(f.0))]),
                (c"zero", vec![overload(|f: &mut Flags<$t>| f.0 = 0)]),
                (c"one", vec![overload($one)]),
                (
                    c"invert",
                    vec![
                        overload(|f: &mut Flags<$t>| f.0 = !f.0),
                        overload(|f: &mut Flags<$t>, other: Flags<$t>| f.0 = !other.0),
                        overload(|f: &mut Flags<$t>, mask: $t| f.0 ^= mask),
                    ],
                ),
                (c"assign", vec![overload(|f: &mut Flags<$t>, other: Flags<$t>| *f = other), overload(|f: &mut Flags<$t>, mask: $t| f.0 = mask)]),
                (
                    c"or",
                    vec![
                        overload(|f: &mut Flags<$t>, mask: $t| f.0 |= mask),
                        overload(|f: &mut Flags<$t>, other: Flags<$t>, mask: $t| f.0 = other.0 | mask),
                    ],
                ),
                (
                    c"and",
                    vec![
                        overload(|f: &mut Flags<$t>, mask: $t| f.0 &= mask),
                        overload(|f: &mut Flags<$t>, other: Flags<$t>, mask: $t| f.0 = other.0 & mask),
                    ],
                ),
                (c"set", vec![overload(|f: &mut Flags<$t>, mask: $t, on: bool| if on { f.0 |= mask } else { f.0 &= !mask })]),
                (c"is", vec![overload(|f: &mut Flags<$t>, mask: $t| f.0 & mask == mask)]),
                (c"is_any", vec![overload(|f: &mut Flags<$t>, mask: $t| f.0 & mask != 0)]),
                (c"test", vec![overload(|f: &mut Flags<$t>, mask: $t| f.0 & mask != 0)]),
                (
                    c"equal",
                    vec![
                        overload(|f: &mut Flags<$t>, other: Flags<$t>| f.0 == other.0),
                        overload(|f: &mut Flags<$t>, other: Flags<$t>, mask: $t| f.0 & mask == other.0 & mask),
                    ],
                ),
            ])
            .register($l, None)
    };
}

/// The types are what C++ calls them.
pub unsafe fn register(l: *mut State) {
    flags!(l, c"flags16", u16, |f: &mut Flags<u16>| {
        f.0 = u16::MAX;
        Nothing // the other one gives itself back
    });
    flags!(l, c"flags32", u32, |f: &mut Flags<u32>| f.0 = u32::MAX);
}

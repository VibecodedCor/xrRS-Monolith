//! Functions of a C++ library that scripts call as they are. A table names them, and the types there say what a script has
//! to give and gets back: `fn(name: Text, is_open: *mut bool, flags: i32) -> bool` takes a text, a boolean and a number, and gives a
//! boolean and what the second argument is then (`out_value` of luabind).

use super::bind::call::{Callable, OnStack, Overload};
use super::bind::offer::{Answer, Argument, ByValue, Choice, Known, New, Nothing, Out, Text};
use super::lua::State;
use core::ffi::{c_int, c_void};

/// An argument on its way through
pub trait Passed: Sized {
    type Held;
    unsafe fn fits(l: *mut State, i: c_int) -> c_int;
    unsafe fn hold(l: *mut State, i: c_int) -> Self::Held;
    unsafe fn pass(held: &mut Self::Held) -> Self;
    /// What the script gets of it in the end, and how many values that is
    unsafe fn after(held: Self::Held, l: *mut State) -> c_int;
}

macro_rules! passed {
    ($($t:ty)*) => {$(
        impl Passed for $t {
            type Held = $t;
            unsafe fn fits(l: *mut State, i: c_int) -> c_int { <$t as Argument>::fits(l, i) }
            unsafe fn hold(l: *mut State, i: c_int) -> $t { <$t as Argument>::get(l, i) }
            unsafe fn pass(held: &mut $t) -> $t { *held }
            unsafe fn after(_: $t, _: *mut State) -> c_int { 0 }
        }
    )*};
}
passed!(Text bool i32 u32 f32 f64 Choice);

/// `T&` of the library, for which C++ gave scripts a function with `T&`: an object that may be changed
#[repr(transparent)]
pub struct Of<T>(pub *const T);

/// The same where the function for scripts took the object by its value
#[repr(transparent)]
pub struct By<T>(pub *const T);

macro_rules! passed_object {
    ($($t:ident: $as:ident),*) => {$(
        impl<T: Known + Copy> Passed for $t<T> {
            type Held = T;
            unsafe fn fits(l: *mut State, i: c_int) -> c_int { <$as<T> as Argument>::fits(l, i) }
            unsafe fn hold(l: *mut State, i: c_int) -> T { *Out::<T>::get(l, i).0 }
            unsafe fn pass(held: &mut T) -> Self { Self(held) }
            unsafe fn after(_: T, _: *mut State) -> c_int { 0 }
        }
    )*};
}
passed_object!(Of: Out, By: ByValue);

/// Something that the library may change
pub trait Changed: Copy {
    type Taken: Argument;
    fn taken(it: Self::Taken) -> Self;
    unsafe fn show(self, l: *mut State) -> c_int;
}

impl Changed for bool {
    type Taken = bool;
    fn taken(it: bool) -> bool {
        it
    }
    unsafe fn show(self, l: *mut State) -> c_int {
        self.give(l)
    }
}

impl Changed for f32 {
    type Taken = f32;
    fn taken(it: f32) -> f32 {
        it
    }
    unsafe fn show(self, l: *mut State) -> c_int {
        self.give(l)
    }
}

impl<T: Known + Copy> Changed for T {
    type Taken = ByValue<T>;
    fn taken(it: ByValue<T>) -> T {
        it.0
    }
    unsafe fn show(self, l: *mut State) -> c_int {
        New(self).give(l)
    }
}

impl<T: Changed> Passed for *mut T {
    type Held = T;
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        <T::Taken as Argument>::fits(l, i)
    }
    unsafe fn hold(l: *mut State, i: c_int) -> T {
        T::taken(T::Taken::get(l, i))
    }
    unsafe fn pass(held: &mut T) -> *mut T {
        held
    }
    unsafe fn after(held: T, l: *mut State) -> c_int {
        held.show(l)
    }
}

/// What the library gives back
pub trait Told {
    type For: Answer;
    fn told(self) -> Self::For;
}

macro_rules! told {
    ($($t:ty => $as:ty: |$it:ident| $value:expr;)*) => {$(
        impl Told for $t {
            type For = $as;
            fn told(self) -> $as { let $it = self; $value }
        }
    )*};
}
told! {
    () => Nothing: |_it| Nothing;
    bool => bool: |it| it;
    f32 => f32: |it| it;
    i32 => f64: |it| f64::from(it);
    u32 => f64: |it| f64::from(it);
    Text => Text: |it| it;
}

/// A closure without anything to remember that picks a function of the table. `A` are the arguments and what comes back.
pub trait Picks<A>: Copy + 'static {
    const ARITY: c_int;
    unsafe extern "C-unwind" fn fits(l: *mut State, data: *const c_void) -> c_int;
    unsafe extern "C-unwind" fn call(l: *mut State, data: *const c_void) -> c_int;
}

macro_rules! picks {
    ($($arg:ident $at:literal),*; $arity:literal) => {
        impl<P, R: Told, $($arg: Passed),*> Picks<(R, $($arg,)*)> for P
        where
            P: Fn() -> unsafe extern "C-unwind" fn($($arg),*) -> R + Copy + 'static,
        {
            const ARITY: c_int = $arity;
            unsafe extern "C-unwind" fn fits(_l: *mut State, _: *const c_void) -> c_int {
                let steps = 0;
                $(let more = $arg::fits(_l, $at);
                if more < 0 { return -1; }
                let steps = steps + more;)*
                steps
            }
            #[allow(non_snake_case)]
            unsafe extern "C-unwind" fn call(l: *mut State, _: *const c_void) -> c_int {
                const { assert!(size_of::<P>() == 0) };
                let function = core::mem::zeroed::<P>()();
                $(let mut $arg = $arg::hold(l, $at);)*
                let count = function($($arg::pass(&mut $arg)),*).told().give(l);
                $(let count = count + $arg::after($arg, l);)*
                count
            }
        }
    };
}
picks!(; 0);
picks!(A 1; 1);
picks!(A 1, B 2; 2);
picks!(A 1, B 2, C 3; 3);
picks!(A 1, B 2, C 3, D 4; 4);
picks!(A 1, B 2, C 3, D 4, E 5; 5);
picks!(A 1, B 2, C 3, D 4, E 5, F 6; 6);
picks!(A 1, B 2, C 3, D 4, E 5, F 6, G 7; 7);
picks!(A 1, B 2, C 3, D 4, E 5, F 6, G 7, H 8, I 9; 9);

pub fn pass_on<A, P: Picks<A>>(_: P) -> Overload {
    let callable = |run: OnStack| Callable { run: Some(run), data: [0; 4] };
    Overload {
        arity: P::ARITY,
        is_const: 0,
        fits: callable(P::fits),
        call: callable(P::call),
        call_default: Callable { run: None, data: [0; 4] },
    }
}

/// `table! { Library, library; "its name there" Begin: (Text, *mut bool) -> bool; @Draw: (); ... }`: the functions of a library under their names
/// in the program, and those that the module `own` makes of them
macro_rules! table {
    (@place [] $function:ident ($($arg:ty),*) [$($result:tt)*]) => { own::$function };
    (@place [$link:literal] $function:ident ($($arg:ty),*) [$($result:tt)*]) => {{
        #[cfg(windows)]
        extern "C-unwind" {
            #[link_name = $link]
            fn $function($(_: $arg),*) $($result)*;
        }
        #[cfg(not(windows))]
        unsafe extern "C-unwind" fn $function($(_: $arg),*) $($result)* {
            unimplemented!($link)
        }
        $function
    }};
    ($(#[$about:meta])* $name:ident, $get:ident;
        $($(#[$what:meta])* $($link:literal)? $(@$own:ident)? $($function:ident)?: ($($arg:ty),* $(,)?) $(-> $result:ty)?;)*) => {
        $(#[$about])*
        #[allow(non_snake_case)]
        struct $name {
            $($(#[$what])* $($own)? $($function)?: unsafe extern "C-unwind" fn($($arg),*) $(-> $result)?,)*
        }
        #[allow(non_snake_case)]
        static TABLE: $name = $name {
            $($($own)? $($function)?: $crate::scripts::pass_on::table!(@place [$($link)?] $($own)? $($function)? ($($arg),*) [$(-> $result)?]),)*
        };

        fn $get() -> &'static $name {
            &TABLE
        }
    };
}
pub(super) use table;

/// `as_they_are!(library; Begin, SetNamed as c"Set")`: functions of the table under their names there, or another one
macro_rules! as_they_are {
    ($get:ident; $($function:ident $(as $name:literal)?),* $(,)?) => {
        [$((as_they_are!(@name $function $($name)?), $crate::scripts::pass_on::pass_on(|| $get().$function))),*]
    };
    (@name $function:ident) => {
        const { match core::ffi::CStr::from_bytes_with_nul(concat!(stringify!($function), "\0").as_bytes()) { Ok(name) => name, Err(_) => panic!() } }
    };
    (@name $function:ident $name:literal) => { $name };
}
pub(super) use as_they_are;

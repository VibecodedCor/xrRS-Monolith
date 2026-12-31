//! Functions and variables of Rust under the names by which C++ knows its own. The C++ file with the bodies goes, and whoever
//! uses the class goes on with its header, which only declares it. The names are those of Visual Studio;
//! `oracle/compile_check/names.py` prints them, and the compile check with `--link` looks whether a header declares each.
//!
//! What to look out for:
//! - a function of an object gets the object first;
//! - none may give back a structure as its value: where Visual Studio wants it to go differs from what Rust does;
//! - references are pointers, and `BOOL` is an `i32`;
//! - a C++ exception may pass through, and takes Rust's things down on its way.

/// `"?name of Visual Studio" fn name(…) -> … { … }`, as many as wanted
macro_rules! for_cpp {
    ($($(#[$note:meta])* $name:literal fn $f:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $body:block)*) => {$(
        $(#[$note])*
        ///
        /// # Safety
        /// As the header of the class says it for C++
        #[cfg_attr(windows, export_name = $name)]
        #[allow(clippy::too_many_arguments)]
        pub unsafe extern "C-unwind" fn $f($($a: $t),*) $(-> $r)? $body
    )*};
}

/// `"?name of Visual Studio" NAME: type = value;`, as many as wanted. C++ changes some of them, so they are `static mut`.
macro_rules! variables_for_cpp {
    ($($(#[$note:meta])* $name:literal $v:ident: $t:ty = $value:expr;)*) => {$(
        $(#[$note])*
        #[cfg_attr(windows, export_name = $name)]
        #[allow(non_upper_case_globals)]
        pub static mut $v: $t = $value;
    )*};
}

/// What only C++ has, by the same names. In a test program there is none of it.
macro_rules! from_cpp {
    ($($(#[$note:meta])* $name:literal fn $f:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)?;)*) => {
        #[cfg(windows)]
        extern "C-unwind" { $($(#[$note])* #[link_name = $name] pub fn $f($($a: $t),*) $(-> $r)?;)* }
        $(
            #[cfg(not(windows))]
            #[allow(unused_variables, clippy::missing_safety_doc)]
            pub unsafe fn $f($($a: $t),*) $(-> $r)? { unimplemented!($name) }
        )*
    };
}



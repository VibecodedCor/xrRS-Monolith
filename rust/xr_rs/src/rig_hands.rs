//! Functions that Rust has for the game's things, for rigs that have no such things and make them up: there each function does what the
//! rig says.

/// Functions, and one with the name at the top, with which a rig says by their names what they do instead. See `oracle/common/rig_hands.h`
/// and `rig_models.h`. From its first call on all of them are made up.
#[macro_export]
macro_rules! hands {
    ($rig:ident $($(#[$about:meta])* fn $name:ident($($arg:ident: $kind:ty),*) $(-> $answer:ty)? $body:block)*) => {
        $(
            $(#[$about])*
            #[inline]
            pub unsafe fn $name($($arg: $kind),*) $(-> $answer)? {
                #[cfg(not(windows))]
                if RIG.is_made_up {
                    return RIG.$name.expect(stringify!($name))($($arg),*);
                }
                $body
            }
        )*

        #[cfg(not(windows))]
        struct Rig {
            is_made_up: bool,
            $($name: Option<unsafe extern "C-unwind" fn($($kind),*) $(-> $answer)?>,)*
        }

        #[cfg(not(windows))]
        static mut RIG: Rig = Rig { is_made_up: false, $($name: None),* };

        /// What a rig does for a function
        #[cfg(not(windows))]
        #[no_mangle]
        pub unsafe extern "C" fn $rig(name: *const core::ffi::c_char, act: *const core::ffi::c_void) {
            RIG.is_made_up = true;
            match core::ffi::CStr::from_ptr(name).to_str() {
                $(Ok(stringify!($name)) => RIG.$name = core::mem::transmute(act),)*
                other => panic!("no such function: {other:?}"),
            }
        }
    };
}

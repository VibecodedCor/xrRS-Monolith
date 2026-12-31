//! Classes of scripts whose objects are objects of the game, and are classes of C++ still: `CWeapon`, `CMissile`, `CArtefact`. Scripts give the
//! place of the class, and here is what Rust has of the object ([`crate::whole`]).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{known, Known};
use super::bind::registry::class_of;
use super::lua::State;
use crate::object::Object;
use crate::whole::Whole;
use core::ffi::c_void;
use core::sync::atomic::{AtomicIsize, Ordering::Relaxed};

/// `CGameObject`
struct Base;
known!(Base = "CGameObject@");

/// One of them
pub(crate) trait GameClass: Known + Sized {
    /// Where the object is in it
    fn place() -> &'static AtomicIsize;

    /// Asks what the class is derived from. Before it is offered a function
    ///
    /// # Safety
    /// `l` is a state in which it is registered.
    unsafe fn begin(l: *mut State) {
        if cfg!(test) {
            return; // no classes there, only a list of names: `scripts/roll.rs`
        }
        let class = class_of(l, Self::type_info());
        let (_, place) = (*class).cast(Base::type_info()).expect("a class of the game has an object in it");
        Self::place().store(place, Relaxed);
    }

    /// The object that a script gave, None for nil
    ///
    /// # Safety
    /// `it` is null or one of this class.
    unsafe fn object(it: *mut Self) -> Option<Object> {
        if it.is_null() { None } else { Object::new(it.cast::<c_void>().byte_offset(Self::place().load(Relaxed))) }
    }

    /// What scripts get of an object that is one of this class
    fn of(object: Object) -> *mut Self
    where
        Self: Sized,
    {
        object.address().cast::<Self>().wrapping_byte_offset(-Self::place().load(Relaxed))
    }

    /// What Rust has of it
    ///
    /// # Safety
    /// As above.
    unsafe fn whole<T: Whole>(it: *mut Self) -> Option<*mut T> {
        Self::object(it)?.whole()
    }
}

macro_rules! game_class {
    ($($(#[$note:meta])* $class:ident = $name:literal;)*) => {$(
        $(#[$note])*
        #[repr(C)]
        pub struct $class([u8; 0]);
        $crate::scripts::bind::offer::known!($class = $name);
        impl $crate::scripts::game_class::GameClass for $class {
            fn place() -> &'static core::sync::atomic::AtomicIsize {
                static PLACE: core::sync::atomic::AtomicIsize = core::sync::atomic::AtomicIsize::new(0);
                &PLACE
            }
        }
    )*};
}
pub(crate) use game_class;

/// The functions of a class: a name, and what is done then for each kind of arguments. `$of` says what Rust has of the object that a script
/// gave, or what is missing.
macro_rules! functions {
    ($class:ty, $of:expr; $($name:literal => $(|$it:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
        vec![$(($name, vec![$($crate::scripts::bind::offer::overload(|it: *mut $class $(, $a: $t)*| unsafe {
            #[allow(unused_variables)]
            let $it = $of(it)?;
            Result::<_, &'static str>::Ok($does)
        })),+])),*]
    };
}
pub(crate) use functions;

/// Something is done, and nothing comes back.
macro_rules! done {
    ($($does:tt)*) => {{
        $($does)*;
        $crate::scripts::bind::offer::Nothing
    }};
}
pub(crate) use done;

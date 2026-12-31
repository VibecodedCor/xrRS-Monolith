//! Who is told of keys and the mouse: `IInputReceiver` (`src/xrEngine/IInputReceiver.h`), a class with these functions and
//! nothing else, in this order. C++ has some, Rust has others.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{owner, Kind};
use core::ffi::c_void;

/// The address of one: it begins with the address of its [`Table`].
pub type Receiver = *mut c_void;
type Told = unsafe extern "C-unwind" fn(me: Receiver);
type ToldOne = unsafe extern "C-unwind" fn(me: Receiver, which: i32);
type ToldTwo = unsafe extern "C-unwind" fn(me: Receiver, a: i32, b: i32);

#[repr(C)]
pub struct Table {
    pub capture: Told,
    pub release: Told,
    pub deactivate: Told,
    pub activate: Told,
    /// The one right below has gone. It may be in its destructor: only its address is good for anything.
    pub released_below: unsafe extern "C-unwind" fn(me: Receiver, who: Receiver),
    pub button_press: ToldOne,
    pub button_release: ToldOne,
    pub button_hold: ToldOne,
    pub wheel: ToldOne,
    pub moves: ToldTwo,
    pub stops: ToldTwo,
    pub key_press: ToldOne,
    pub key_release: ToldOne,
    pub key_hold: ToldOne,
}

unsafe extern "C-unwind" fn nothing(_: Receiver) {}
unsafe extern "C-unwind" fn nothing_of(_: Receiver, _: Receiver) {}
unsafe extern "C-unwind" fn nothing_one(_: Receiver, _: i32) {}
unsafe extern "C-unwind" fn nothing_two(_: Receiver, _: i32, _: i32) {}
unsafe extern "C-unwind" fn capture(me: Receiver) {
    owner::capture(me);
}
unsafe extern "C-unwind" fn release(me: Receiver) {
    owner::release(me);
}

impl Table {
    /// What a receiver does that has nothing of its own
    pub const USUAL: Table = Table {
        capture,
        release,
        deactivate: xr_rs_input_let_go,
        activate: nothing,
        released_below: nothing_of,
        button_press: nothing_one,
        button_release: nothing_one,
        button_hold: nothing_one,
        wheel: nothing_one,
        moves: nothing_two,
        stops: nothing_two,
        key_press: nothing_one,
        key_release: nothing_one,
        key_hold: nothing_one,
    };
}

/// One that is Rust
#[repr(transparent)]
pub struct Own(&'static Table);
impl Own {
    pub const fn new(table: &'static Table) -> Self {
        Own(table)
    }
    pub fn address(&'static self) -> Receiver {
        core::ptr::from_ref(self).cast_mut().cast()
    }
}

/// # Safety
/// `of` is a receiver.
pub unsafe fn table<'a>(of: Receiver) -> &'a Table {
    unsafe { &**of.cast::<*const Table>() }
}

/// # Safety
/// `to` is a receiver, and this is the main thread.
pub unsafe fn tell(to: Receiver, kind: Kind, a: i32, b: i32) {
    let t = table(to);
    match kind {
        Kind::KeyPress => (t.key_press)(to, a),
        Kind::KeyRelease => (t.key_release)(to, a),
        Kind::KeyHold => (t.key_hold)(to, a),
        Kind::ButtonPress => (t.button_press)(to, a),
        Kind::ButtonRelease => (t.button_release)(to, a),
        Kind::ButtonHold => (t.button_hold)(to, a),
        Kind::Move => (t.moves)(to, a, b),
        Kind::Wheel => (t.wheel)(to, a),
        Kind::Stop => (t.stops)(to, a, b),
        Kind::Activate => (t.activate)(to),
        Kind::Deactivate => (t.deactivate)(to),
    }
}

/// One that has a single function for all it is told
#[repr(C)]
pub struct Listener {
    table: &'static Table,
    hear: unsafe extern "C-unwind" fn(&Listener, Kind, a: i32, b: i32),
    released_below: unsafe extern "C-unwind" fn(&Listener, who: Receiver),
}
impl Listener {
    pub const fn new(
        hear: unsafe extern "C-unwind" fn(&Listener, Kind, a: i32, b: i32),
        released_below: unsafe extern "C-unwind" fn(&Listener, who: Receiver),
    ) -> Self {
        Listener { table: &LISTENER, hear, released_below }
    }
    pub fn address(&self) -> Receiver {
        core::ptr::from_ref(self).cast_mut().cast()
    }
}
unsafe extern "C-unwind" fn hears<const KIND: u32>(me: Receiver) {
    hears_two::<KIND>(me, 0, 0);
}
unsafe extern "C-unwind" fn hears_one<const KIND: u32>(me: Receiver, a: i32) {
    hears_two::<KIND>(me, a, 0);
}
unsafe extern "C-unwind" fn hears_two<const KIND: u32>(me: Receiver, a: i32, b: i32) {
    let me = &*me.cast::<Listener>();
    // SAFETY: only `LISTENER` names the numbers, of `Kind`s.
    (me.hear)(me, core::mem::transmute::<u32, Kind>(KIND), a, b);
}
static LISTENER: Table = Table {
    deactivate: hears::<{ Kind::Deactivate as u32 }>,
    activate: hears::<{ Kind::Activate as u32 }>,
    released_below: {
        unsafe extern "C-unwind" fn of(me: Receiver, who: Receiver) {
            let me = &*me.cast::<Listener>();
            (me.released_below)(me, who);
        }
        of
    },
    button_press: hears_one::<{ Kind::ButtonPress as u32 }>,
    button_release: hears_one::<{ Kind::ButtonRelease as u32 }>,
    button_hold: hears_one::<{ Kind::ButtonHold as u32 }>,
    wheel: hears_one::<{ Kind::Wheel as u32 }>,
    moves: hears_two::<{ Kind::Move as u32 }>,
    stops: hears_two::<{ Kind::Stop as u32 }>,
    key_press: hears_one::<{ Kind::KeyPress as u32 }>,
    key_release: hears_one::<{ Kind::KeyRelease as u32 }>,
    key_hold: hears_one::<{ Kind::KeyHold as u32 }>,
    ..Table::USUAL
};

/// `IInputReceiver::IR_OnDeactivate`: as if everything that is down was let go
/// # Safety
/// `me` is a receiver, and this is the main thread.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_input_let_go(me: Receiver) {
    const KEYS: i32 = 256;
    const BUTTONS: i32 = 8;
    /// `DIMOFS_X` and `DIMOFS_Y`
    const AXES: [i32; 2] = [0, 4];
    for key in 0..KEYS {
        if owner::held(key) {
            (table(me).key_release)(me, key);
        }
    }
    for button in 0..BUTTONS {
        if owner::button_held(button) {
            (table(me).button_release)(me, button);
        }
    }
    for axis in AXES {
        (table(me).stops)(me, axis, 0);
    }
}

//! The C interface, declared for C++ in `src/xrGame/xr_rs_legs.h`. `C-unwind`: bones have callbacks of the game.

use super::legs::{Legs, Looked};
use super::made;
use super::world::{Animation, Frame, Ray, World};
use crate::graphics::hands::{Bones, Blend};
use core::ffi::{c_char, c_void};

/// The legs of a model, as far as it has the bones. `object` says where it is now. `line` reads its config, as in
/// [`crate::weather_config::Config`].
///
/// # Safety
/// `model` is one with bones, and `line` takes what came with it.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_legs_new(
    model: Bones, frame: &Frame, line: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, i32) -> *const c_char,
) -> Box<Legs> {
    let mut legs = Box::new(Legs::new(&frame.object, frame.now_ms, frame.now));
    made::add_all(&mut legs, model, line);
    legs
}

#[no_mangle]
pub extern "C" fn xr_rs_legs_free(legs: Option<Box<Legs>>) {
    drop(legs)
}

/// For any thread
#[no_mangle]
pub extern "C" fn xr_rs_legs_play(legs: &Legs, blend: *const Blend) {
    legs.play(Animation(blend))
}

/// The bones of the model have been worked out, and its legs go where they belong. If something is wrong, all of it stays as it is.
///
/// # Safety
/// `model` is the one that the legs are of, and has motions. `ray` takes `who`, the object that it belongs to.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_legs_stand(legs: &mut Legs, frame: &Frame, model: Bones, who: *mut c_void, ray: Ray, out: &mut Looked) {
    let world = World::new(model, who, ray);
    *out = legs.look(frame, &world);
    if out.wrong == 0 {
        world.shift(frame.shifts.then_some(out.shift), || legs.stand(frame, &world));
    } else if out.tell {
        out.name(model);
    }
}

/// Only for the rig `oracle/rules`. False if there is no such leg
#[no_mangle]
pub extern "C" fn xr_rs_legs_peek(legs: &Legs, leg: usize, out: &mut super::legs::Peek) -> bool {
    legs.peek(leg).map(|peek| *out = peek).is_some()
}

const _: () = {
    use super::ground::Found;
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Frame>() == 96 && offset_of!(Found, plane) == 88 && size_of::<Looked>() == 48);
};

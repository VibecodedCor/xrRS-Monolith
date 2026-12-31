//! The engine calls scripts: a function that a script has by its name, or the function with which an object of a script does something
//! in its own way. An error in a script ends the game, as it always has: `call_script` tells it.

use crate::scripts::bind::call::call_script;
use crate::scripts::bind::offer::{Answer, Argument};
use crate::scripts::bind::weak::Weak;
use crate::scripts::engine::{engine, is_there};
use crate::scripts::lua::{self, lua, State};
use super::script::xr_rs_entity_script_does;
use core::ffi::{c_int, CStr};

/// What a script has for an object that it made: `wrap_base` of luabind, of which only the first member counts. Null: no script made it.
pub type Own = *const *const Weak;

/// Two or more things for a script, or nothing at all
pub struct NoArguments;

impl Answer for NoArguments {
    unsafe fn give(self, _: *mut State) -> c_int {
        0
    }
}

/// Is there a function of that name (`script.function`)? Then it is called, and gives nothing.
///
/// # Safety
/// Scripts run. Nothing is borrowed that they could change. That goes for all functions here.
pub unsafe fn tell(name: &[u8], with: impl Answer) -> bool {
    if !is_there() {
        return false;
    }
    let engine = engine();
    if !engine.find(name, lua::FUNCTION) {
        return false;
    }
    let l = engine.vm();
    let given = with.give(l);
    call_script(l, given, 0);
    true
}

/// The function of the object's script is on the stack, if there is one.
unsafe fn find(own: Own, name: &CStr) -> Option<*mut State> {
    let weak = own.as_ref().filter(|weak| !weak.is_null())?;
    let l = (**weak).state;
    (**weak).get(l);
    (xr_rs_entity_script_does(l, name.as_ptr()) != 0).then_some(l)
}

/// The object's script does it and answers nothing. No: the engine does it itself.
pub unsafe fn does(own: Own, name: &CStr, with: impl Answer) -> bool {
    let Some(l) = find(own, name) else { return false };
    (**own).get(l);
    let given = with.give(l);
    call_script(l, given + 1, 0);
    true
}

/// The answer of the object's script. None: the engine answers itself.
pub unsafe fn ask<R: Argument>(own: Own, name: &CStr, with: impl Answer) -> Option<R> {
    let l = find(own, name)?;
    (**own).get(l);
    let given = with.give(l);
    call_script(l, given + 1, 1);
    let lua = lua();
    let at = (lua.gettop)(l);
    if R::fits(l, at) < 0 {
        crate::configs::stop(&[b"A script gives something else than the engine wants: ", name.to_bytes()].concat());
    }
    let answer = R::get(l, at);
    lua.pop(l, 1);
    Some(answer)
}

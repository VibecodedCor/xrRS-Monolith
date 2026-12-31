//! What an object does in the way of the script that made it.

use crate::scripts::bind::call::method;
use crate::scripts::bind::object::Object;
use crate::scripts::lua::{lua, CFunction, State, NIL};
use core::ffi::{c_char, c_int};
use core::ptr::fn_addr_eq;

/// Puts the function of that name of the script's class in the place of the object at the top of the stack. 0, and nothing in its
/// place, if the class has none: the engine does it itself, and does not have to go through Lua for that.
///
/// # Safety
/// At the top is nothing or an object of a class, and `name` is a C string.
pub(crate) unsafe fn xr_rs_entity_script_does(l: *mut State, name: *const c_char) -> c_int {
    let lua = lua();
    let object = (lua.touserdata)(l, -1).cast::<Object>();
    if object.is_null() {
        lua.pop(l, 1);
        return 0;
    }
    lua.kept(l, (*(*object).class).members);
    (lua.pushstring)(l, name);
    (lua.rawget)(l, -2);
    // Some classes do not have all functions for scripts that the engine asks for, such as a ladder's.
    let is_none = (lua.kind)(l, -1) == NIL;
    if is_none || (lua.tocfunction)(l, -1).is_some_and(|f| fn_addr_eq(f, method as CFunction)) {
        lua.pop(l, 3);
        return 0;
    }
    (lua.replace)(l, -3);
    lua.pop(l, 1);
    1
}

//! Classes that scripts make: `class "bind" (object_binder)`.

use super::class::Class;
use super::object::{Object, OWNER};
use crate::scripts::lua::{lua, Called, State, GLOBALS, TABLE};
use core::ffi::{c_int, c_void, CStr};
use core::ptr::null_mut;

/// `class "name"`: puts it under that name into the script's namespace, and gives a function that sets its base.
pub unsafe extern "C-unwind" fn define(l: *mut State) -> c_int {
    let lua = lua();
    let name = (lua.tolstring)(l, 1, null_mut());
    if name.is_null() {
        lua.push(l, b"invalid construct, expected class name");
        return (lua.error)(l);
    }
    let into = namespace(l);
    Class::of_script(l, CStr::from_ptr(name));
    (lua.pushstring)(l, name);
    (lua.pushvalue)(l, -2);
    (lua.settable)(l, into);
    (lua.pushcclosure)(l, derive, 1);
    1
}

/// Where the calling script has its names: the table in its local `this`, which is left on the stack, or `_G`
unsafe fn namespace(l: *mut State) -> c_int {
    let lua = lua();
    let mut caller = core::mem::zeroed::<Called>();
    if (lua.getstack)(l, 1, &mut caller) != 0 {
        for i in 1.. {
            let name = (lua.getlocal)(l, &caller, i);
            if name.is_null() {
                break;
            }
            if CStr::from_ptr(name) == c"this" {
                if (lua.kind)(l, -1) == TABLE {
                    return (lua.gettop)(l);
                }
                lua.pop(l, 1);
                break;
            }
            lua.pop(l, 1);
        }
    }
    GLOBALS
}

unsafe extern "C-unwind" fn derive(l: *mut State) -> c_int {
    let lua = lua();
    let class = (lua.touserdata)(l, lua.outer(1)).cast::<Class>();
    let base = (lua.touserdata)(l, 1).cast::<Class>();
    if base.is_null() {
        lua.push(l, b"expected class '");
        (lua.pushstring)(l, (*class).head.name);
        lua.push(l, b"' to derive from or a newline");
        (lua.concat)(l, 3);
        return (lua.error)(l);
    }
    (*class).derive(l, base);
    0
}

/// `bind(object)`: makes an object and calls `__init` of its class. That finds the constructor of the base as `super`.
pub unsafe extern "C-unwind" fn make(l: *mut State) -> c_int {
    let lua = lua();
    let class = (lua.touserdata)(l, 1).cast::<Class>();
    let given = (lua.gettop)(l);

    (lua.createtable)(l, 0, 0);
    let own = lua.keep(l);
    let object = Object::push_empty(l, 0);
    // `__ok` is true from the beginning
    object.write(Object { own, ..Object::new(object.add(1).cast::<c_void>(), class, OWNER, None) });
    lua.kept(l, (*class).head.metatable);
    (lua.setmetatable)(l, -2);

    if !(*class).bases.is_empty() {
        lua.push(l, b"super");
        (lua.pushvalue)(l, 1);
        (lua.pushvalue)(l, -3);
        (lua.pushcclosure)(l, construct_base, 2);
        (lua.settable)(l, GLOBALS);
    }

    // object, __init, object, what was given
    (lua.pushvalue)(l, -1);
    (lua.replace)(l, 1);
    (lua.insert)(l, 1);
    lua.kept(l, (*class).members);
    lua.push(l, b"__init");
    (lua.rawget)(l, -2);
    (lua.remove)(l, -2);
    (lua.insert)(l, 2);
    (lua.call)(l, given, 0);
    1
}

unsafe fn forget_super(l: *mut State) {
    let lua = lua();
    lua.push(l, b"super");
    (lua.pushnil)(l);
    (lua.settable)(l, GLOBALS);
}

/// `super(...)` in `__init`. Its outer values are the class whose `__init` runs and the object.
unsafe extern "C-unwind" fn construct_base(l: *mut State) -> c_int {
    let lua = lua();
    let given = (lua.gettop)(l);
    let class = (lua.touserdata)(l, lua.outer(1)).cast::<Class>();
    let object = (lua.touserdata)(l, lua.outer(2)).cast::<Object>();
    let base = (&(*class).bases)[0].class;

    if (*base).head.of_script != 0 {
        if (*base).bases.is_empty() {
            forget_super(l);
        } else {
            lua.push(l, b"super");
            (lua.pushlightuserdata)(l, base.cast());
            (lua.pushvalue)(l, lua.outer(2));
            (lua.pushcclosure)(l, construct_base, 2);
            (lua.settable)(l, GLOBALS);
        }
        (lua.pushvalue)(l, lua.outer(2));
        (lua.insert)(l, 1);
        lua.kept(l, (*base).members);
        lua.push(l, b"__init");
        (lua.rawget)(l, -2);
        (lua.remove)(l, -2);
        (lua.insert)(l, 1);
        (lua.call)(l, given + 1, 0);
        forget_super(l);
    } else {
        // Constructors take their arguments from the second place on
        (lua.pushnil)(l);
        (lua.insert)(l, 1);
        let made = (*base).constructor(l).run(l, lua.outer(2));
        (*object).at = made;
        (*object).destructor = (*base).head.destructor;
    }
    0
}

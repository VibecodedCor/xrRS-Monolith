//! Lua's own functions.
//!
//! An error in Lua jumps out of the function that raises it, past everything in between. So nothing here may be
//! called with something to drop on the stack if it can raise an error. Except for a lack of memory, that is only what
//! runs scripts, and that happens in [`Lua::pcall`] and [`Lua::resume`], which end the jump.

use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::null_mut;

/// `lua_State`
#[repr(C)]
pub struct State {
    _of_lua: [u8; 0],
}

pub type CFunction = unsafe extern "C-unwind" fn(l: *mut State) -> c_int;

/// There is no such place on the stack
pub const NONE: c_int = -1;
pub const NIL: c_int = 0;
pub const BOOLEAN: c_int = 1;
pub const NUMBER: c_int = 3;
pub const STRING: c_int = 4;
pub const TABLE: c_int = 5;
pub const FUNCTION: c_int = 6;
pub const USERDATA: c_int = 7;
pub const YIELD: c_int = 1;
pub const ERROR_RUNNING: c_int = 2;
pub const ERROR_SYNTAX: c_int = 3;
pub const ERROR_MEMORY: c_int = 4;
pub const ERROR_IN_HANDLER: c_int = 5;
pub const ERROR_FILE: c_int = 6;
pub const REGISTRY: c_int = -10000;
pub const GLOBALS: c_int = -10002;
/// The first value that a function took with it from outside
pub const FIRST_OUTER: c_int = GLOBALS - 1;
/// No place in the registry
pub const NO_REFERENCE: c_int = -2;

/// `lua_Debug`
#[repr(C)]
pub struct Called {
    event: c_int,
    pub name: *const c_char,
    name_what: *const c_char,
    pub what: *const c_char,
    source: *const c_char,
    pub line: c_int,
    upvalues: c_int,
    line_defined: c_int,
    last_line_defined: c_int,
    pub short_source: [c_char; 60],
    private: c_int,
}

macro_rules! functions {
    ($($field:ident = $name:ident($($type:ty),*) $(-> $result:ty)?;)*) => {
        /// Lua's functions
        pub struct Lua {
            $(pub $field: unsafe extern "C-unwind" fn($($type),*) $(-> $result)?,)*
        }
        #[cfg(windows)]
        extern "C-unwind" {
            $(fn $name($(_: $type),*) $(-> $result)?;)*
        }
        #[cfg(windows)]
        static LUA: Lua = Lua { $($field: $name,)* };
        /// There is no Lua in tests.
        #[cfg(not(windows))]
        static LUA: Lua = unsafe { Lua { $($field: core::mem::transmute::<unsafe extern "C-unwind" fn(), unsafe extern "C-unwind" fn($($type),*) $(-> $result)?>(none),)* } };
    };
}
#[cfg(not(windows))]
unsafe extern "C-unwind" fn none() {
    unimplemented!("Lua")
}
functions! {
    gettop = lua_gettop(*mut State) -> c_int;
    settop = lua_settop(*mut State, c_int);
    remove = lua_remove(*mut State, c_int);
    kind = lua_type(*mut State, c_int) -> c_int;
    isstring = lua_isstring(*mut State, c_int) -> c_int;
    tolstring = lua_tolstring(*mut State, c_int, *mut usize) -> *const c_char;
    touserdata = lua_touserdata(*mut State, c_int) -> *mut c_void;
    pushnil = lua_pushnil(*mut State);
    pushlstring = lua_pushlstring(*mut State, *const c_char, usize);
    pushlightuserdata = lua_pushlightuserdata(*mut State, *mut c_void);
    pushcclosure = lua_pushcclosure(*mut State, CFunction, c_int);
    createtable = lua_createtable(*mut State, c_int, c_int);
    rawget = lua_rawget(*mut State, c_int);
    rawset = lua_rawset(*mut State, c_int);
    setmetatable = lua_setmetatable(*mut State, c_int) -> c_int;
    loadbuffer = luaL_loadbuffer(*mut State, *const c_char, usize, *const c_char) -> c_int;
    pcall = lua_pcall(*mut State, c_int, c_int, c_int) -> c_int;
    newthread = lua_newthread(*mut State) -> *mut State;
    resume = lua_resume(*mut State, c_int) -> c_int;
    getstack = lua_getstack(*mut State, c_int, *mut Called) -> c_int;
    getinfo = lua_getinfo(*mut State, *const c_char, *mut Called) -> c_int;
    insert = lua_insert(*mut State, c_int);
    replace = lua_replace(*mut State, c_int);
    pushvalue = lua_pushvalue(*mut State, c_int);
    tonumber = lua_tonumber(*mut State, c_int) -> f64;
    toboolean = lua_toboolean(*mut State, c_int) -> c_int;
    tocfunction = lua_tocfunction(*mut State, c_int) -> Option<CFunction>;
    topointer = lua_topointer(*mut State, c_int) -> *const c_void;
    pushnumber = lua_pushnumber(*mut State, f64);
    pushstring = lua_pushstring(*mut State, *const c_char);
    pushboolean = lua_pushboolean(*mut State, c_int);
    gettable = lua_gettable(*mut State, c_int);
    settable = lua_settable(*mut State, c_int);
    rawgeti = lua_rawgeti(*mut State, c_int, c_int);
    rawseti = lua_rawseti(*mut State, c_int, c_int);
    newuserdata = lua_newuserdata(*mut State, usize) -> *mut c_void;
    getmetatable = lua_getmetatable(*mut State, c_int) -> c_int;
    call = lua_call(*mut State, c_int, c_int);
    error = lua_error(*mut State) -> c_int;
    next = lua_next(*mut State, c_int) -> c_int;
    concat = lua_concat(*mut State, c_int);
    getlocal = lua_getlocal(*mut State, *const Called, c_int) -> *const c_char;
    getupvalue = lua_getupvalue(*mut State, c_int, c_int) -> *const c_char;
    ref_ = luaL_ref(*mut State, c_int) -> c_int;
    unref = luaL_unref(*mut State, c_int, c_int);
    checkstack = lua_checkstack(*mut State, c_int) -> c_int;
}

pub fn lua() -> &'static Lua {
    &LUA
}

impl Lua {
    /// The place of a value that a function took with it from outside, counted from 1
    pub const fn outer(&self, which: c_int) -> c_int {
        GLOBALS - which
    }

    /// Takes what is at the top and keeps it in the registry.
    pub unsafe fn keep(&self, l: *mut State) -> c_int {
        (self.ref_)(l, REGISTRY)
    }

    pub unsafe fn forget(&self, l: *mut State, kept: c_int) {
        (self.unref)(l, REGISTRY, kept)
    }

    /// Puts something on the stack that is kept in the registry.
    pub unsafe fn kept(&self, l: *mut State, kept: c_int) {
        (self.rawgeti)(l, REGISTRY, kept)
    }

    pub unsafe fn pop(&self, l: *mut State, count: c_int) {
        (self.settop)(l, -count - 1);
    }

    pub unsafe fn push(&self, l: *mut State, text: &[u8]) {
        (self.pushlstring)(l, text.as_ptr().cast(), text.len());
    }

    /// The text at `at`, up to a zero in it, for as long as it stays there. A number becomes one.
    pub unsafe fn text<'a>(&self, l: *mut State, at: c_int) -> Option<&'a [u8]> {
        if (self.isstring)(l, at) == 0 {
            return None;
        }
        let text = (self.tolstring)(l, at, null_mut());
        (!text.is_null()).then(|| CStr::from_ptr(text).to_bytes())
    }

    /// Puts what the table at the top has under `name` on the stack, without asking its metatable.
    pub unsafe fn rawget_name(&self, l: *mut State, name: &[u8]) -> c_int {
        self.push(l, name);
        (self.rawget)(l, -2);
        (self.kind)(l, -1)
    }
}

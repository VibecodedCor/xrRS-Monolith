//! References from the engine's objects to what they are in a script, which do not keep it alive.

use super::registry;
use crate::scripts::lua::{lua, State};
use core::ffi::c_int;

const FREE: c_int = 1;
const COUNT: c_int = 2;

/// Behind `luabind::weak_ref`
#[repr(C)]
pub struct Weak {
    /// Who asked for it, and where its calls run
    pub state: *mut State,
    pub at: c_int,
    owners: u32,
    /// The [`registry::Registry::id`] of where it is
    registry: u32,
}

/// The table's values do not keep anything alive.
pub unsafe fn new_table(l: *mut State) {
    let lua = lua();
    (lua.createtable)(l, 0, 0);
    (lua.createtable)(l, 0, 1);
    lua.push(l, b"__mode");
    lua.push(l, b"v");
    (lua.rawset)(l, -3);
    (lua.setmetatable)(l, -2);
    (lua.pushnumber)(l, 0.0);
    (lua.rawseti)(l, -2, FREE);
    (lua.pushnumber)(l, f64::from(COUNT));
    (lua.rawseti)(l, -2, COUNT);
}

impl Weak {
    /// To what is at `index`
    pub unsafe fn new(l: *mut State, index: c_int) -> *mut Weak {
        let lua = lua();
        (lua.pushvalue)(l, index);
        lua.kept(l, registry::of(l).weak);
        (lua.rawgeti)(l, -1, FREE);
        let mut at = (lua.tonumber)(l, -1) as c_int;
        lua.pop(l, 1);
        if at == 0 {
            (lua.rawgeti)(l, -1, COUNT);
            at = (lua.tonumber)(l, -1) as c_int + 1;
            lua.pop(l, 1);
            (lua.pushnumber)(l, f64::from(at));
            (lua.rawseti)(l, -2, COUNT);
        } else {
            (lua.rawgeti)(l, -1, at);
            (lua.rawseti)(l, -2, FREE);
        }
        (lua.pushvalue)(l, -2);
        (lua.rawseti)(l, -2, at);
        lua.pop(l, 2);
        Box::into_raw(Box::new(Weak { state: l, at, owners: 1, registry: registry::of(l).id }))
    }

    pub fn share(&mut self) {
        self.owners += 1;
    }

    /// Is its Lua there still?
    pub fn is_open(&self) -> bool {
        registry::is_open(self.registry)
    }

    pub unsafe fn release(this: *mut Weak) {
        (*this).owners -= 1;
        if (*this).owners > 0 {
            return;
        }
        let weak = Box::from_raw(this);
        // After its Lua is closed there is nothing to give back
        if !registry::is_open(weak.registry) {
            return;
        }
        let lua = lua();
        let l = weak.state;
        lua.kept(l, registry::of(l).weak);
        (lua.rawgeti)(l, -1, FREE);
        (lua.rawseti)(l, -2, weak.at);
        (lua.pushnumber)(l, f64::from(weak.at));
        (lua.rawseti)(l, -2, FREE);
        lua.pop(l, 1);
    }

    /// Puts what it points to on the stack.
    pub unsafe fn get(&self, l: *mut State) {
        let lua = lua();
        lua.kept(l, registry::of(l).weak);
        (lua.rawgeti)(l, -1, self.at);
        (lua.remove)(l, -2);
    }
}

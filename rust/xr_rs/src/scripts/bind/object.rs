//! An object of the engine or of a script, as Lua holds it.

use super::class::{Class, Destructor};
use super::registry;
use crate::scripts::lua::{lua, CFunction, State, NIL, NO_REFERENCE};
use core::ffi::{c_int, c_void, CStr};
use core::ptr::{fn_addr_eq, null_mut};

/// Scripts may only read it.
pub const CONSTANT: c_int = 1;
/// Goes when Lua collects it
pub const OWNER: c_int = 2;

/// `luabind::detail::object_rep`
#[repr(C)]
pub struct Object {
    pub at: *mut c_void,
    pub class: *const Class,
    pub flags: c_int,
    /// What the script put into it, in the registry
    pub own: c_int,
    pub destructor: Option<Destructor>,
}

impl Object {
    pub fn new(at: *mut c_void, class: *const Class, flags: c_int, destructor: Option<Destructor>) -> Self {
        Self { at, class, flags, own: NO_REFERENCE, destructor }
    }

    /// Room for one at the top of the stack, which Lua does not know as an object yet
    pub unsafe fn push_empty(l: *mut State, more: usize) -> *mut Object {
        (lua().newuserdata)(l, size_of::<Object>() + more).cast()
    }

    pub unsafe fn push(l: *mut State, at: *mut c_void, class: &Class, flags: c_int, destructor: Option<Destructor>) {
        let lua = lua();
        Self::push_empty(l, 0).write(Self::new(at, class, flags, destructor));
        lua.kept(l, class.head.metatable);
        (lua.setmetatable)(l, -2);
    }

    /// Vectors and other small values stand right behind their object, so they cost neither memory of the engine nor
    /// work when Lua collects them. This gives the room for one.
    pub unsafe fn push_value(l: *mut State, class: &Class, size: usize) -> *mut c_void {
        let object = Self::push_empty(l, size);
        Self::become_value(object, l, class);
        (*object).at
    }

    /// Makes an object of what is at the top of the stack and has its value behind it.
    pub unsafe fn become_value(this: *mut Object, l: *mut State, class: &Class) {
        let lua = lua();
        this.write(Self::new(this.add(1).cast(), class, 0, None));
        lua.kept(l, class.values);
        (lua.setmetatable)(l, -2);
    }

    /// What it stood for is gone. Functions that are called with it say so.
    pub fn close(&mut self) {
        self.flags &= !OWNER;
        self.at = null_mut();
    }

    /// Not once it is [closed](Self::close), nor while the class of a script has not called `super()`: then it points right behind itself
    /// as values do, but nothing is there.
    pub unsafe fn stands_for_something(&self) -> bool {
        let is_behind = self.at.cast_const().cast() == (self as *const Object).add(1);
        !self.at.is_null() && !(is_behind && (*self.class).head.of_script != 0)
    }

    /// A script can have closed it, or can have forgotten to make what its class is derived from.
    #[inline]
    pub unsafe fn must_stand(&self, l: *mut State) {
        if !self.stands_for_something() {
            lua().push(l, b"the object is gone, or its class did not call super()");
            (lua().error)(l);
        }
    }

    /// The engine takes it over, and keeps what the script made of it. In C++ this looked only at the class right above: what was derived
    /// twice got collected while the engine still used it, and so did an object of the engine's class itself.
    pub unsafe fn give_to_engine(&mut self) {
        self.flags &= !OWNER;
        let mut class = &*self.class;
        loop {
            if let Some(adopt) = class.head.adopt {
                return adopt(self.at);
            }
            if class.head.of_script == 0 {
                return;
            }
            let Some(base) = class.bases.first() else { return };
            class = &*base.class;
        }
    }
}

unsafe fn object<'a>(l: *mut State) -> &'a mut Object {
    &mut *(lua().touserdata)(l, 1).cast::<Object>()
}

/// `object.name`: what the script put there, then functions, then fields
pub unsafe extern "C-unwind" fn index(l: *mut State) -> c_int {
    let lua = lua();
    let object = object(l);
    let class = &*object.class;
    // A number becomes a text here, also when something is set
    let mut length = 0;
    let key = (lua.tolstring)(l, 2, &mut length);
    if length == 4 && core::slice::from_raw_parts(key.cast::<u8>(), 4) == b"__ok" {
        (lua.pushboolean)(l, !object.at.is_null() as c_int);
        return 1;
    }
    if (lua.kind)(l, 2) == NIL {
        (lua.pushnil)(l);
        return 1;
    }
    if object.own != NO_REFERENCE {
        lua.kept(l, object.own);
        (lua.pushvalue)(l, 2);
        (lua.rawget)(l, -2);
        if (lua.kind)(l, -1) != NIL {
            return 1;
        }
        lua.pop(l, 2);
    }
    lua.kept(l, class.members);
    (lua.pushvalue)(l, 2);
    (lua.rawget)(l, -2);
    if (lua.kind)(l, -1) != NIL {
        return 1;
    }
    match class.getters.get(key) {
        // It counts what it leaves on the stack
        Some(field) => {
            object.must_stand(l);
            lua.pop(l, 2);
            field.run(l)
        }
        None => 1,
    }
}

/// `object.name = value`
pub unsafe extern "C-unwind" fn set_index(l: *mut State) -> c_int {
    let lua = lua();
    let class = &*object(l).class;
    let key = (lua.tolstring)(l, 2, null_mut());
    if let Some(field) = class.setters.get(key) {
        object(l).must_stand(l);
        field.run(l);
        return 0;
    }
    // A field of the engine that can only be read stays as it is. In an object of a script it gets hidden.
    if class.head.of_script == 0 && ((lua.kind)(l, 2) == NIL || class.getters.get(key).is_some()) {
        return 0;
    }
    if object(l).own == NO_REFERENCE {
        (lua.createtable)(l, 0, 0);
        object(l).own = lua.keep(l);
        // Now there is something to clean up
        lua.kept(l, class.head.metatable);
        (lua.setmetatable)(l, 1);
    }
    lua.kept(l, object(l).own);
    (lua.replace)(l, 1);
    (lua.settable)(l, 1);
    0
}

pub unsafe extern "C-unwind" fn operator(l: *mut State) -> c_int {
    let lua = lua();
    let registry = registry::of(l);
    let is_unary = (lua.toboolean)(l, lua.outer(2)) != 0;
    let mut class = None;
    for i in 1..=2 {
        let object = registry.object_at(l, i);
        if object.is_null() {
            continue;
        }
        class = class.or(Some(&*(*object).class));
        let mut given = (lua.gettop)(l);
        (lua.pushvalue)(l, lua.outer(1));
        (lua.gettable)(l, i);
        if (lua.kind)(l, -1) == NIL {
            lua.pop(l, 1);
            continue;
        }
        (lua.insert)(l, 1);
        if is_unary {
            // Lua gives the object twice
            given = 1;
            (lua.settop)(l, 2);
        }
        (lua.call)(l, given, 1);
        return 1;
    }
    let name = class.map_or(c"".as_ptr(), |class| class.head.name);
    let operator = lua.text(l, lua.outer(1)).unwrap_or(b"");
    if operator == b"__tostring" {
        (lua.pushstring)(l, name);
        return 1;
    }
    lua.push(l, b"! No such operator [");
    lua.push(l, operator);
    lua.push(l, b"] defined in class [");
    (lua.pushstring)(l, name);
    lua.push(l, b"]");
    (lua.concat)(l, 5);
    (lua.error)(l)
}

pub unsafe extern "C-unwind" fn collect(l: *mut State) -> c_int {
    let lua = lua();
    let class = &*object(l).class;
    if class.head.of_script != 0 {
        finalize(l, class);
    }
    let object = object(l);
    let (own, flags) = (object.own, object.flags);
    object.own = NO_REFERENCE;
    object.flags &= !OWNER;
    if flags & OWNER != 0 {
        if let Some(destructor) = object.destructor {
            destructor(object.at);
        }
    }
    if own != NO_REFERENCE {
        lua.forget(l, own);
    }
    0
}

/// Calls `__finalize` of its class and of those that it is derived from.
unsafe fn finalize(l: *mut State, class: &Class) {
    if class.head.of_script == 0 {
        return;
    }
    let lua = lua();
    lua.kept(l, class.members);
    lua.push(l, b"__finalize");
    (lua.rawget)(l, -2);
    if (lua.kind)(l, -1) != NIL {
        (lua.pushvalue)(l, 1);
        (lua.call)(l, 1, 0);
    }
    (lua.settop)(l, 1);
    for base in &class.bases {
        finalize(l, &*base.class);
    }
}

/// Puts the function on the stack that the engine means when it calls `name` of the object at the top, in its place:
/// the script's, or what the engine does itself if the script has none.
pub unsafe fn select(l: *mut State, name: &CStr) {
    let lua = lua();
    let class = &*(*(lua.touserdata)(l, -1).cast::<Object>()).class;
    lua.pop(l, 1);
    lua.kept(l, class.members);
    (lua.pushstring)(l, name.as_ptr());
    (lua.rawget)(l, -2);
    (lua.remove)(l, -2);
    if (lua.tocfunction)(l, -1).is_some_and(|f| fn_addr_eq(f, super::call::method as CFunction)) {
        lua.pop(l, 1);
        lua.kept(l, class.statics);
        (lua.pushstring)(l, name.as_ptr());
        (lua.rawget)(l, -2);
        (lua.remove)(l, -2);
    }
}

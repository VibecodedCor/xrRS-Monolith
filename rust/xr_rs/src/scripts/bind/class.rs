//! A class as scripts see it: what its objects can do, and what it is derived from.

use super::call::{choose, method, method_default, no_overload, Callable, Candidate, Function, OnStack, Overload};
use super::object::{self, Object};
use super::registry::{self, canonical, TypeInfo};
use super::weak::Weak;
use crate::scripts::lua::{lua, State, NIL};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use std::collections::HashMap;
use std::ffi::CString;

pub type Destructor = unsafe extern "C-unwind" fn(*mut c_void);

/// Reads or writes a field: also gets how far the owner of the field is from the beginning of the object.
pub type OnField = unsafe extern "C-unwind" fn(l: *mut State, offset: isize, data: *const c_void) -> c_int;

/// What C++ reads. `luabind::detail::class_rep`
#[repr(C)]
pub struct Head {
    pub name: *const c_char,
    /// The type of the engine that it is, or that a class of a script is derived from. Null for one that is not.
    pub type_info: TypeInfo,
    pub destructor: Option<Destructor>,
    /// Makes an object belong to the engine, if a class of a script may be derived from this.
    pub adopt: Option<Destructor>,
    pub metatable: c_int,
    pub of_script: u32,
}

/// `XrRsBindConstructor`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Constructor {
    pub arity: c_int,
    /// Whether the new object wants to know what it is in the script
    pub wants_self: u32,
    pub fits: Callable<OnStack>,
    pub make: unsafe extern "C-unwind" fn(l: *mut State, me: *const *mut Weak) -> *mut c_void,
    /// Makes a value that Lua has in its own memory, see [`Object::push_value`]. For all other classes there is none.
    pub make_at: Option<unsafe extern "C-unwind" fn(l: *mut State, room: *mut c_void)>,
    pub size: usize,
}

impl Candidate for Constructor {
    fn arity(&self) -> c_int {
        self.arity
    }
    unsafe fn fits(&self, l: *mut State) -> c_int {
        self.fits.run.map_or(-1, |run| run(l, self.fits.data()))
    }
}

#[derive(Clone, Copy)]
pub struct Field {
    call: Callable<OnField>,
    offset: isize,
}

impl Field {
    /// What the function is given each time
    pub fn data_mut(&mut self) -> &mut [usize; 4] {
        &mut self.call.data
    }

    pub fn new(call: Callable<OnField>) -> Self {
        Self { call, offset: 0 }
    }
    pub unsafe fn run(&self, l: *mut State) -> c_int {
        self.call.run.map_or(0, |run| run(l, self.offset, self.call.data()))
    }
}

#[derive(Clone, Copy)]
pub struct Base {
    pub offset: isize,
    pub class: *mut Class,
}

/// Everything after the head only changes while the class is made.
#[repr(C)]
pub struct Class {
    pub head: Head,
    pub bases: Vec<Base>,
    /// Functions and what scripts add, for objects
    pub members: c_int,
    /// The same without what scripts replaced, and what belongs to the class and not to an object
    pub statics: c_int,
    constructors: Vec<Constructor>,
    pub methods: Vec<Box<Function>>,
    // By the address of the name, see `Registry::name`
    pub getters: Names<Field>,
    pub setters: Names<Field>,
    constants: Names<c_int>,
    /// The metatable of its objects that have nothing to clean up
    pub values: c_int,
    _name: Option<CString>,
}

/// By the address that a name has in this state of Lua
pub struct Names<T>(HashMap<usize, T, core::hash::BuildHasherDefault<ByAddress>>);

#[derive(Default)]
pub struct ByAddress(u64);

impl core::hash::Hasher for ByAddress {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {}
    fn write_usize(&mut self, at: usize) {
        self.0 = (at as u64 >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

impl<T: Copy> Names<T> {
    fn new() -> Self {
        Self(HashMap::default())
    }
    pub fn get(&self, name: *const c_char) -> Option<&T> {
        self.0.get(&(name as usize))
    }
    /// `name` is from `Registry::name`
    pub fn set(&mut self, name: usize, value: T) {
        self.0.insert(name, value);
    }
    pub fn last(&self) -> *const c_char {
        // SAFETY: the registry of classes keeps the names, see `Registry::name`
        self.0.keys().map(|&name| name as *const c_char).max_by_key(|&name| unsafe { CStr::from_ptr(name) }).unwrap_or(null())
    }
}

/// `XrRsBindClass`, all of a class that C++ registers
#[repr(C)]
pub struct Description {
    pub name: *const c_char,
    pub type_info: TypeInfo,
    pub destructor: Option<Destructor>,
    pub adopt: Option<Destructor>,
    pub bases: *const BaseOf,
    pub base_count: usize,
    pub constructors: *const Constructor,
    pub constructor_count: usize,
    pub methods: *const Named<Overload>,
    pub method_count: usize,
    pub getters: *const Named<Callable<OnField>>,
    pub getter_count: usize,
    pub setters: *const Named<Callable<OnField>>,
    pub setter_count: usize,
    pub constants: *const Named<c_int>,
    pub constant_count: usize,
}

#[repr(C)]
pub struct Named<T> {
    pub name: *const c_char,
    pub value: T,
}

#[repr(C)]
pub struct BaseOf {
    pub type_info: TypeInfo,
    pub offset: isize,
}

unsafe fn list<'a, T>(first: *const T, count: usize) -> &'a [T] {
    if count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(first, count)
    }
}

impl Class {
    /// Leaves it on the stack. It stays until Lua closes, since objects of the engine may always come.
    unsafe fn new(l: *mut State, head: Head, name: Option<CString>) -> *mut Class {
        let lua = lua();
        let registry = registry::of(l);
        let class = (lua.newuserdata)(l, size_of::<Class>()).cast::<Class>();
        (lua.createtable)(l, 0, 0);
        let members = lua.keep(l);
        (lua.createtable)(l, 0, 0);
        let statics = lua.keep(l);
        let metatables = &registry.metatables[head.of_script as usize];
        class.write(Class {
            head: Head { metatable: metatables.object, ..head },
            bases: Vec::new(),
            members,
            statics,
            constructors: Vec::new(),
            methods: Vec::new(),
            getters: Names::new(),
            setters: Names::new(),
            constants: Names::new(),
            values: registry.values,
            _name: name,
        });
        lua.kept(l, metatables.class);
        (lua.setmetatable)(l, -2);
        (lua.pushvalue)(l, -1);
        lua.keep(l);
        class
    }

    /// A class of a script, without a base yet
    pub unsafe fn of_script(l: *mut State, name: &CStr) -> *mut Class {
        let name = name.to_owned();
        let head = Head { name: name.as_ptr(), type_info: null(), destructor: None, adopt: None, metatable: 0, of_script: 1 };
        Self::new(l, head, Some(name))
    }

    /// Takes over the fields and constants, also those it has itself.
    unsafe fn add_base(&mut self, base: Base) {
        let from = &*base.class;
        for (there, here) in [(&from.getters, &mut self.getters), (&from.setters, &mut self.setters)] {
            here.0.extend(there.0.iter().map(|(&name, field)| (name, Field { offset: field.offset + base.offset, ..*field })));
        }
        self.constants.0.extend(from.constants.0.iter());
        self.bases.push(base);
    }

    /// For a class of a script. What is made by hand for each class is not taken over.
    pub unsafe fn derive(&mut self, l: *mut State, from: *mut Class) {
        self.add_base(Base { offset: 0, class: from });
        self.head.type_info = (*from).head.type_info;
        for (to, from) in [(self.members, (*from).members), (self.statics, (*from).statics)] {
            copy_table(l, from, to, &[b"__init", b"__finalize"]);
        }
    }

    /// Lua compares two objects only if both have the same metatable, and one that belongs to the engine never has that of
    /// values.
    pub fn compares(&mut self, name: &CStr) {
        if [c"__lt", c"__le", c"__eq"].contains(&name) {
            self.values = self.head.metatable;
        }
    }

    unsafe fn add_method(&mut self, name: *const c_char, overload: &Overload) {
        self.compares(CStr::from_ptr(name));
        match self.methods.iter_mut().find(|f| CStr::from_ptr(f.name) == CStr::from_ptr(name)) {
            Some(there) => there.add(overload),
            None => self.methods.push(Box::new(Function { name, overloads: vec![*overload] })),
        }
    }

    /// The number of steps from this class to a base, and how far that is from the beginning of an object
    unsafe fn steps_to(&self, wanted: TypeInfo) -> Option<(c_int, isize)> {
        if self.head.type_info == wanted {
            return Some((0, 0));
        }
        self.bases.iter().find_map(|base| (*base.class).steps_to(wanted).map(|(steps, offset)| (steps + 2, offset + base.offset)))
    }

    pub unsafe fn cast(&self, wanted: TypeInfo) -> Option<(c_int, isize)> {
        if self.head.type_info == wanted {
            return Some((0, 0));
        }
        self.steps_to(canonical(wanted))
    }

    /// The constructor for the arguments on the stack, the first of which is the second there
    pub unsafe fn constructor(&self, l: *mut State) -> &Constructor {
        match choose(l, &self.constructors, (lua().gettop)(l) - 1) {
            Some(constructor) => constructor,
            None => {
                no_overload(l, self.head.name);
                unreachable!()
            }
        }
    }
}

impl Constructor {
    /// `me` is where the object is that gets what this makes.
    pub unsafe fn run(&self, l: *mut State, me: c_int) -> *mut c_void {
        if self.wants_self == 0 {
            return (self.make)(l, &null_mut());
        }
        let me = Weak::new(l, me);
        let object = (self.make)(l, &me);
        Weak::release(me);
        object
    }
}

/// Copies what the table `from` has into the table `to`, both kept in the registry.
unsafe fn copy_table(l: *mut State, from: c_int, to: c_int, except: &[&[u8]]) {
    let lua = lua();
    lua.kept(l, to);
    lua.kept(l, from);
    (lua.pushnil)(l);
    while (lua.next)(l, -2) != 0 {
        let is_text = (lua.kind)(l, -2) == crate::scripts::lua::STRING;
        if is_text && lua.text(l, -2).is_some_and(|name| except.contains(&name)) {
            lua.pop(l, 1);
            continue;
        }
        (lua.pushvalue)(l, -2);
        (lua.insert)(l, -2);
        (lua.rawset)(l, -5);
    }
    lua.pop(l, 2);
}

/// Leaves the class on the stack. Its bases have to be known already.
pub unsafe fn register(l: *mut State, d: &Description) -> *mut Class {
    let lua = lua();
    let registry = registry::of(l);
    let head = Head { name: d.name, type_info: canonical(d.type_info), destructor: d.destructor, adopt: d.adopt, metatable: 0, of_script: 0 };
    let at = Class::new(l, head, None);
    let class = &mut *at;
    registry::add_class(l, at);

    class.constructors = list(d.constructors, d.constructor_count).to_vec();
    for (from, to) in [(list(d.getters, d.getter_count), &mut class.getters), (list(d.setters, d.setter_count), &mut class.setters)] {
        for field in from {
            to.set(registry.name(l, field.name), Field::new(field.value));
        }
    }
    for constant in list(d.constants, d.constant_count) {
        class.constants.0.insert(registry.name(l, constant.name), constant.value);
    }
    for base in list(d.bases, d.base_count) {
        let from = registry::class_of(l, base.type_info);
        if from.is_null() {
            continue;
        }
        class.add_base(Base { offset: base.offset, class: from });
        for function in &(*from).methods {
            for overload in &function.overloads {
                class.add_method(function.name, overload);
            }
        }
        copy_table(l, (*from).members, class.members, &[]);
        copy_table(l, (*from).statics, class.statics, &[]);
    }
    for method in list(d.methods, d.method_count) {
        class.add_method(method.name, &method.value);
    }

    for (table, call) in [(class.members, method as crate::scripts::lua::CFunction), (class.statics, method_default)] {
        lua.kept(l, table);
        for function in &class.methods {
            (lua.pushstring)(l, function.name);
            (lua.pushlightuserdata)(l, (&raw const **function).cast_mut().cast());
            (lua.pushcclosure)(l, call, 1);
            (lua.rawset)(l, -3);
        }
        lua.pop(l, 1);
    }
    at
}

unsafe fn class<'a>(l: *mut State, index: c_int) -> &'a Class {
    &*(lua().touserdata)(l, index).cast::<Class>()
}

/// `vector()`: a new object, which belongs to Lua
pub unsafe extern "C-unwind" fn make(l: *mut State) -> c_int {
    let lua = lua();
    let class = class(l, 1);
    let constructor = class.constructor(l);
    if let Some(make_at) = constructor.make_at {
        let object = Object::push_empty(l, constructor.size);
        make_at(l, object.add(1).cast());
        Object::become_value(object, l, class);
        return 1;
    }
    let object = Object::push_empty(l, 0);
    // An argument that a script has left out is this one.
    object.write(Object::new(null_mut(), class, 0, None));
    let made = constructor.run(l, -1);
    object.write(Object::new(made, class, object::OWNER, class.head.destructor));
    lua.kept(l, class.head.metatable);
    (lua.setmetatable)(l, -2);
    1
}

/// `hit.wound`: a constant, or a function that is called without an object
pub unsafe extern "C-unwind" fn index(l: *mut State) -> c_int {
    let lua = lua();
    let class = class(l, 1);
    lua.kept(l, class.statics);
    (lua.pushvalue)(l, 2);
    (lua.rawget)(l, -2);
    if (lua.kind)(l, -1) == NIL {
        if let Some(&constant) = class.constants.get((lua.tolstring)(l, 2, null_mut())) {
            (lua.pushnumber)(l, f64::from(constant));
        }
    }
    1
}

/// `function wound:update()`
pub unsafe extern "C-unwind" fn set_index(l: *mut State) -> c_int {
    let lua = lua();
    let class = class(l, 1);
    for table in [class.members, class.statics] {
        lua.kept(l, table);
        (lua.pushvalue)(l, 2);
        (lua.pushvalue)(l, 3);
        (lua.rawset)(l, -3);
    }
    0
}

/// Classes stay until Lua closes. Objects may still come after them then, so they get to see one without anything.
pub unsafe extern "C-unwind" fn collect(l: *mut State) -> c_int {
    let class = &mut *(lua().touserdata)(l, 1).cast::<Class>();
    class.head.of_script = 0;
    class.head.name = c"".as_ptr();
    class.bases = Vec::new();
    class.constructors = Vec::new();
    class.methods = Vec::new();
    class.getters = Names::new();
    class.setters = Names::new();
    class.constants = Names::new();
    class._name = None;
    0
}

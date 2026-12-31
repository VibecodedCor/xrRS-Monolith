//! What one state of Lua knows about the engine's classes.

use super::class::Class;
use super::{call, class, object, own, weak};
use crate::scripts::lua::{lua, CFunction, Lua, State, REGISTRY};
use core::cell::Cell;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::Mutex;

/// `const std::type_info*`
pub type TypeInfo = *const c_void;

/// Names of types that Rust tells, by where they are
static OWN: Mutex<Option<HashMap<usize, &'static CStr>>> = Mutex::new(None);

/// What stands for the type `name`, which is kept in `at`: the name that C++ gives it, from the inside out and with an `@` behind each
/// part, `SColor@SPPInfo@` or `?$_vector3@M@`. The last one may be left out. C++ and Rust mean the same type if the names are the same.
pub fn named(at: &AtomicPtr<c_void>, name: &str) -> TypeInfo {
    let known = at.load(Ordering::Relaxed);
    if !known.is_null() {
        return known;
    }
    let name = if cfg!(windows) { decorated(name) } else { decorated_elsewhere(name) };
    let name: &'static CStr = Box::leak(CString::new(name).expect("a name").into_boxed_c_str());
    let info: TypeInfo = name.as_ptr().cast();
    OWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(info as usize, name);
    // Another thread may have been faster. Both names mean the same.
    at.store(info.cast_mut(), Ordering::Relaxed);
    info
}

fn decorated(name: &str) -> String {
    format!(".?AV{name}{}", if name.ends_with('@') { "@" } else { "@@" })
}

/// For tests, which are built with other compilers
fn decorated_elsewhere(name: &str) -> String {
    if let Some((template, of)) = name.strip_prefix("?$").and_then(|name| name.split_once('@')) {
        let of = match of {
            "M@" => 'f',
            "G@" => 't',
            _ => 'j',
        };
        return format!("{}{template}I{of}E", template.len());
    }
    let parts: String = name.split('@').rev().filter(|part| !part.is_empty()).map(|part| format!("{}{part}", part.len())).collect();
    if name.trim_end_matches('@').contains('@') { format!("N{parts}E") } else { parts }
}

/// Whether C++ says `class`, `struct` or `enum` does not matter.
fn without_kind(name: &[u8]) -> &[u8] {
    match name {
        [b'.', b'?', b'A', b'V' | b'U', name @ ..] | [b'.', b'?', b'A', b'W', b'4', name @ ..] => name,
        _ => name,
    }
}

unsafe fn name_of(info: TypeInfo) -> &'static CStr {
    let own = OWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|own| own.get(&(info as usize)).copied());
    own.unwrap_or_else(|| {
        // The name that `==` compares: `raw_name`, behind two pointers. Elsewhere there is a pointer to it behind the first.
        let info = info.cast::<*const c_char>();
        CStr::from_ptr(if cfg!(windows) { info.add(2).cast() } else { *info.add(1) })
    })
}

/// The first `type_info` with that name. A type may have several, one in each part of the program that uses it.
pub unsafe fn canonical(info: TypeInfo) -> TypeInfo {
    static NAMES: Mutex<Option<HashMap<&'static [u8], usize>>> = Mutex::new(None);
    thread_local!(static KNOWN: Cell<[(TypeInfo, TypeInfo); 256]> = const { Cell::new([(null(), null()); 256]) });
    KNOWN.with(|known| {
        // SAFETY: only this thread has it, and nothing below comes back here
        let slot = &mut (*known.as_ptr())[slot_of(info)];
        if slot.0 != info {
            let name = without_kind(name_of(info).to_bytes());
            let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
            *slot = (info, *names.get_or_insert_with(HashMap::new).entry(name).or_insert(info as usize) as TypeInfo);
        }
        slot.1
    })
}

fn slot_of(info: TypeInfo) -> usize {
    let at = info as usize;
    ((at >> 3) ^ (at >> 11)) & 255
}

pub unsafe fn same_type(a: TypeInfo, b: TypeInfo) -> bool {
    a == b || canonical(a) == canonical(b)
}

pub struct Registry {
    /// No other one has or had it.
    pub id: u32,
    classes: HashMap<usize, *mut Class>,
    /// For objects and classes of the engine, then for those of scripts
    pub metatables: [Metatables; 2],
    /// For objects of the engine that have nothing to clean up: without `__gc` they cost Lua no call
    pub values: c_int,
    values_at: *const c_void,
    pub function_metatable: c_int,
    pub weak: c_int,
    /// Keeps names from being collected, so that they can be compared by address.
    names: c_int,
}

pub struct Metatables {
    pub object: c_int,
    pub class: c_int,
    /// Where the one for objects is
    object_at: *const c_void,
}

const KEY: &[u8] = b"__luabind_classes";

pub const OPERATORS: [&[u8]; 12] =
    [b"__add", b"__sub", b"__mul", b"__div", b"__pow", b"__lt", b"__le", b"__eq", b"__call", b"__unm", b"__tostring", b"__concat"];

static LAST_ID: AtomicU32 = AtomicU32::new(0);
static OPEN: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// Changes whenever a registry comes or goes
static GENERATION: AtomicU32 = AtomicU32::new(1);

pub fn is_open(id: u32) -> bool {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
}

/// What a thread found last. All threads of a state share its registry table, but a later state may get the same
/// address, so the generation has to be the same too.
struct Found {
    state: *const c_void,
    generation: u32,
    registry: *mut Registry,
    classes: [(TypeInfo, *mut Class); 256],
}

thread_local!(static FOUND: Cell<Found> =
    const { Cell::new(Found { state: null(), generation: 0, registry: null_mut(), classes: [(null(), null_mut()); 256] }) });

unsafe fn found(l: *mut State) -> *mut Found {
    let lua = lua();
    let state = (lua.topointer)(l, REGISTRY);
    let generation = GENERATION.load(Ordering::Acquire);
    let found = FOUND.with(Cell::as_ptr);
    if (*found).state != state || (*found).generation != generation {
        lua.push(l, KEY);
        (lua.rawget)(l, REGISTRY);
        let registry = (lua.touserdata)(l, -1).cast();
        lua.pop(l, 1);
        found.write(Found { state, generation, registry, classes: [(null(), null_mut()); 256] });
    }
    found
}

pub unsafe fn of<'a>(l: *mut State) -> &'a Registry {
    &*(*found(l)).registry
}

/// The class a type of C++ has in scripts, null if it has none
pub unsafe fn class_of(l: *mut State, info: TypeInfo) -> *mut Class {
    let found = &mut *found(l);
    let slot = &mut found.classes[slot_of(info)];
    if slot.0 != info {
        let class = (*found.registry).classes.get(&(canonical(info) as usize)).copied().unwrap_or(null_mut());
        // A type without a class may get one later
        if class.is_null() {
            return class;
        }
        *slot = (info, class);
    }
    slot.1
}

pub unsafe fn add_class(l: *mut State, class: *mut Class) {
    let registry = (*found(l)).registry;
    (*registry).classes.insert((*class).head.type_info as usize, class);
}

impl Registry {
    /// The address that this name always has in this state
    pub unsafe fn name(&self, l: *mut State, name: *const core::ffi::c_char) -> usize {
        let lua = lua();
        lua.kept(l, self.names);
        (lua.pushstring)(l, name);
        let at = (lua.tolstring)(l, -1, null_mut()) as usize;
        (lua.pushboolean)(l, 1);
        (lua.rawset)(l, -3);
        lua.pop(l, 1);
        at
    }

    /// The object at `index`, null if there is something else
    pub unsafe fn object_at(&self, l: *mut State, index: c_int) -> *mut object::Object {
        let lua = lua();
        let object = (lua.touserdata)(l, index);
        if object.is_null() || (lua.getmetatable)(l, index) == 0 {
            return null_mut();
        }
        let metatable = (lua.topointer)(l, -1);
        lua.pop(l, 1);
        if self.values_at == metatable || self.metatables.iter().any(|m| m.object_at == metatable) {
            object.cast()
        } else {
            null_mut()
        }
    }
}

unsafe fn set_function(lua: &Lua, l: *mut State, name: &[u8], function: CFunction) {
    lua.push(l, name);
    (lua.pushcclosure)(l, function, 0);
    (lua.rawset)(l, -3);
}

unsafe fn mark(lua: &Lua, l: *mut State, name: &[u8]) {
    lua.push(l, name);
    (lua.pushboolean)(l, 1);
    (lua.rawset)(l, -3);
}

unsafe fn metatable_of_objects(l: *mut State, collect: Option<CFunction>) -> (c_int, *const c_void) {
    let lua = lua();
    (lua.createtable)(l, 0, 0);
    mark(lua, l, b"__luabind_class");
    set_function(lua, l, b"__index", object::index);
    set_function(lua, l, b"__newindex", object::set_index);
    if let Some(collect) = collect {
        set_function(lua, l, b"__gc", collect);
    }
    for name in OPERATORS {
        lua.push(l, name);
        lua.push(l, name);
        (lua.pushboolean)(l, (name == b"__unm") as c_int);
        (lua.pushcclosure)(l, object::operator, 2);
        (lua.rawset)(l, -3);
    }
    let at = (lua.topointer)(l, -1);
    (lua.keep(l), at)
}

unsafe fn metatables(l: *mut State, make: CFunction) -> Metatables {
    let lua = lua();
    let (object, object_at) = metatable_of_objects(l, Some(object::collect));
    (lua.createtable)(l, 0, 0);
    mark(lua, l, b"__luabind_classrep");
    set_function(lua, l, b"__gc", class::collect);
    set_function(lua, l, b"__call", make);
    set_function(lua, l, b"__index", class::index);
    set_function(lua, l, b"__newindex", class::set_index);
    Metatables { object, class: lua.keep(l), object_at }
}

unsafe extern "C-unwind" fn collect(l: *mut State) -> c_int {
    let registry = (lua().touserdata)(l, 1).cast::<Registry>();
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).retain(|&id| id != (*registry).id);
    GENERATION.fetch_add(1, Ordering::AcqRel);
    // Objects may still come here while Lua closes, and find no classes
    drop(core::mem::take(&mut (*registry).classes));
    0
}

/// Makes the state ready for classes and functions, `luabind::open`.
pub unsafe fn open(l: *mut State) {
    let lua = lua();
    lua.push(l, KEY);
    let registry = (lua.newuserdata)(l, size_of::<Registry>()).cast::<Registry>();
    let engines = metatables(l, class::make);
    let scripts = metatables(l, own::make);
    let (values, values_at) = metatable_of_objects(l, None);
    (lua.createtable)(l, 0, 0);
    set_function(lua, l, b"__gc", call::collect_function);
    let function_metatable = lua.keep(l);
    weak::new_table(l);
    let weak = lua.keep(l);
    (lua.createtable)(l, 0, 0);
    let names = lua.keep(l);
    let id = LAST_ID.fetch_add(1, Ordering::AcqRel) + 1;
    registry.write(Registry { id, classes: HashMap::new(), metatables: [engines, scripts], values, values_at, function_metatable, weak, names });
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).push(id);
    (lua.createtable)(l, 0, 1);
    set_function(lua, l, b"__gc", collect);
    (lua.setmetatable)(l, -2);
    (lua.rawset)(l, REGISTRY);
    GENERATION.fetch_add(1, Ordering::AcqRel);

    lua.push(l, b"class");
    (lua.pushcclosure)(l, own::define, 0);
    (lua.settable)(l, crate::scripts::lua::GLOBALS);
}

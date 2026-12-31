//! Functions with one or more overloads, and which of them a call means.

use crate::crash;
use crate::scripts::engine;
use crate::scripts::lua::{lua, CFunction, State};
use crate::scripts::start::ends_in_call;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::fn_addr_eq;

/// Something to call, with what it needs to know. `XrRsBindCallable`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Callable<F> {
    pub run: Option<F>,
    pub data: [usize; 4],
}

impl<F> Callable<F> {
    pub fn data(&self) -> *const c_void {
        self.data.as_ptr().cast()
    }
}

pub type OnStack = unsafe extern "C-unwind" fn(l: *mut State, data: *const c_void) -> c_int;

/// `XrRsBindOverload`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Overload {
    pub arity: c_int,
    pub is_const: u32,
    /// How far the arguments are from fitting, below zero if they do not
    pub fits: Callable<OnStack>,
    pub call: Callable<OnStack>,
    /// What a class of a script that has no function of that name calls instead
    pub call_default: Callable<OnStack>,
}

impl Overload {
    /// What a class gives a function of its bases that it does differently, the same as there. 0: it stands for itself.
    pub fn mark(&self) -> usize {
        self.fits.data[3]
    }

    /// It only replaces another with the same mark.
    fn same_signature(&self, other: &Self) -> bool {
        self.mark() != 0 && self.mark() == other.mark()
    }
}

/// Calls the function below the `given` values at the top of the stack. An error in it ends the game.
pub unsafe fn call_script(l: *mut State, given: c_int, answers: c_int) {
    let lua = lua();
    if !engine::is_there() {
        // The scripts of shaders are there before those of the game.
        if (lua.pcall)(l, given, answers, 0) != 0 {
            crash::fatal([b"LUA error: ", lua.text(l, -1).unwrap_or(b"")].concat());
        }
        return;
    }
    let base = (lua.gettop)(l) - given;
    (lua.pushcclosure)(l, ends_in_call, 0);
    (lua.insert)(l, base); // under the function
    let code = (lua.pcall)(l, given, answers, base);
    (lua.remove)(l, base);
    if code != 0 {
        engine::engine().end_with(l);
    }
}

/// All functions of one name
pub struct Function {
    pub name: *const c_char,
    pub overloads: Vec<Overload>,
}

impl Function {
    /// One with the same signature takes the place of the one before.
    pub unsafe fn add(&mut self, overload: &Overload) {
        match self.overloads.iter_mut().find(|o| o.same_signature(overload)) {
            Some(there) => *there = *overload,
            None => self.overloads.push(*overload),
        }
    }
}

pub trait Candidate {
    fn arity(&self) -> c_int;
    unsafe fn fits(&self, l: *mut State) -> c_int;
}

impl Candidate for Overload {
    fn arity(&self) -> c_int {
        self.arity
    }
    unsafe fn fits(&self, l: *mut State) -> c_int {
        self.fits.run.map_or(-1, |run| run(l, self.fits.data()))
    }
}

/// The one that fits best, the first of those that fit equally well. A single one is taken as it is.
pub unsafe fn choose<'a, T: Candidate>(l: *mut State, all: &'a [T], given: c_int) -> Option<&'a T> {
    if let [only] = all {
        return Some(only);
    }
    let mut best = (c_int::MAX, None);
    for one in all {
        if one.arity() == given {
            let steps = one.fits(l);
            if steps >= 0 && steps < best.0 {
                best = (steps, Some(one));
            }
        }
    }
    best.1
}

pub unsafe fn no_overload(l: *mut State, name: *const c_char) -> c_int {
    let lua = lua();
    lua.push(l, b"no matching overload for '");
    (lua.pushstring)(l, name);
    lua.push(l, b"'");
    (lua.concat)(l, 3);
    (lua.error)(l)
}

unsafe fn function<'a>(l: *mut State) -> &'a Function {
    &*(lua().touserdata)(l, lua().outer(1)).cast::<Function>()
}

/// A function of a module. Its first outer value is the [`Function`].
pub unsafe extern "C-unwind" fn free(l: *mut State) -> c_int {
    let all = function(l);
    match choose(l, &all.overloads, (lua().gettop)(l)) {
        Some(o) => o.call.run.map_or(0, |run| run(l, o.call.data())),
        None => no_overload(l, all.name),
    }
}

/// A function of a class
pub unsafe extern "C-unwind" fn method(l: *mut State) -> c_int {
    let all = function(l);
    match choose(l, &all.overloads, (lua().gettop)(l)) {
        Some(o) => o.call.run.map_or(0, |run| run(l, o.call.data())),
        None => no_overload(l, all.name),
    }
}

/// The same for what a class of a script calls when it has none of its own
pub unsafe extern "C-unwind" fn method_default(l: *mut State) -> c_int {
    let all = function(l);
    match choose(l, &all.overloads, (lua().gettop)(l)) {
        Some(o) => match o.call_default.run {
            Some(run) => run(l, o.call_default.data()),
            None => {
                lua().push(l, b"pure virtual function called");
                (lua().error)(l)
            }
        },
        None => no_overload(l, all.name),
    }
}

pub unsafe extern "C-unwind" fn collect_function(l: *mut State) -> c_int {
    core::ptr::drop_in_place((lua().touserdata)(l, 1).cast::<Function>());
    0
}

/// Adds a function to the table at the top of the stack.
pub unsafe fn define(l: *mut State, name: *const c_char, overload: &Overload) {
    let lua = lua();
    (lua.pushstring)(l, name);
    (lua.gettable)(l, -2);
    let known = (lua.tocfunction)(l, -1).is_some_and(|f| fn_addr_eq(f, free as CFunction)) && !(lua.getupvalue)(l, -1, 1).is_null();
    if known {
        let there = (lua.touserdata)(l, -1).cast::<Function>();
        lua.pop(l, 2);
        (*there).add(overload);
        return;
    }
    lua.pop(l, 1);

    (lua.pushstring)(l, name);
    let new = (lua.newuserdata)(l, size_of::<Function>()).cast::<Function>();
    new.write(Function { name, overloads: vec![*overload] });
    lua.kept(l, super::registry::of(l).function_metatable);
    (lua.setmetatable)(l, -2);
    (lua.pushcclosure)(l, free, 1);
    (lua.settable)(l, -3);
}

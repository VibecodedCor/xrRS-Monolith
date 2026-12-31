//! What the engine asks scripts: a function by its name, with values that go to it and one that comes back (`luabind::functor`). An error in
//! the function ends the game, as everywhere.
//!
//! [`tell`] and [`ask`] look the function up each time. Who calls one often keeps it as a [`Function`].

use super::bind::call::call_script;
use super::bind::offer::{Answer, Argument, Text};
use super::engine::engine;
use super::lua::{lua, State};
use core::ffi::{c_int, CStr};
use std::ffi::CString;

/// All that is looked up from here, among the kinds of `Engine::function`
const KIND: u64 = 1;

/// What goes to a function: a tuple of up to six values
pub trait Values {
    unsafe fn push(self, l: *mut State) -> c_int;
}
macro_rules! values {
    ($(($($name:ident)*))*) => {$(
        impl<$($name: Answer),*> Values for ($($name,)*) {
            #[allow(non_snake_case, unused_mut, unused_variables)]
            unsafe fn push(self, l: *mut State) -> c_int {
                let ($($name,)*) = self;
                let mut count = 0;
                $(count += $name.give(l);)*
                count
            }
        }
    )*};
}
values! { () (A) (A B) (A B C) (A B C D) (A B C D E) (A B C D E F) }

/// The function is on the stack. Leaves so many answers there.
unsafe fn run(l: *mut State, values: impl Values, answers: c_int) {
    let given = values.push(l);
    call_script(l, given, answers);
}
unsafe fn answer<R: Argument>(l: *mut State, values: impl Values) -> R {
    run(l, values, 1);
    let answer = R::get(l, -1);
    lua().pop(l, 1);
    answer
}
/// Puts it on the stack
unsafe fn find(name: &CStr) -> Option<*mut State> {
    let engine = engine();
    engine.function(name.to_bytes(), KIND).then(|| engine.vm.get())
}

/// Whether there is such a function. Its script is loaded for that.
///
/// # Safety
/// Of all here: scripts are started, and only the thread comes that runs them.
pub unsafe fn exists(name: &CStr) -> bool {
    find(name).map(|l| lua().pop(l, 1)).is_some()
}
/// Calls it if it is there, and returns whether it is.
pub unsafe fn tell(name: &CStr, values: impl Values) -> bool {
    find(name).map(|l| run(l, values, 0)).is_some()
}
/// None: there is no such function. The answer is taken as it is, nil too.
pub unsafe fn ask<R: Argument>(name: &CStr, values: impl Values) -> Option<R> {
    find(name).map(|l| answer(l, values))
}
/// `read` finds the answer on the top of the stack.
pub unsafe fn with_answer(name: &CStr, values: impl Values, read: impl FnOnce(*mut State)) {
    if let Some(l) = find(name) {
        run(l, values, 1);
        read(l);
        lua().pop(l, 1);
    }
}
/// A text as the answer. None also if it is no text
pub unsafe fn ask_text(name: &CStr, values: impl Values) -> Option<CString> {
    text(find(name)?, values)
}
/// The function is on the stack.
unsafe fn text(l: *mut State, values: impl Values) -> Option<CString> {
    run(l, values, 1);
    let Text(text) = Text::get(l, -1);
    let text = (!text.is_null()).then(|| CStr::from_ptr(text).to_owned());
    lua().pop(l, 1);
    text
}

/// A function that is kept: another one that a script puts in its place later is not seen.
pub struct Function(c_int);

impl Function {
    pub unsafe fn named(name: &CStr) -> Option<Function> {
        find(name).map(|l| Function(lua().keep(l)))
    }
    pub unsafe fn tell(&self, values: impl Values) {
        let l = engine().vm.get();
        lua().kept(l, self.0);
        run(l, values, 0);
    }
    pub unsafe fn ask<R: Argument>(&self, values: impl Values) -> R {
        let l = engine().vm.get();
        lua().kept(l, self.0);
        answer(l, values)
    }
    /// None: it answers no text.
    pub unsafe fn ask_text(&self, values: impl Values) -> Option<CString> {
        let l = engine().vm.get();
        lua().kept(l, self.0);
        text(l, values)
    }
}
impl Drop for Function {
    fn drop(&mut self) {
        // SAFETY: it is kept since `named`
        unsafe {
            let l = engine().vm.get();
            if !l.is_null() {
                lua().forget(l, self.0);
            }
        }
    }
}

//! What the log and the window of a fatal error say about scripts. Text for text as from `script_storage.cpp` and
//! `script_engine.cpp`, because people search for these lines.

use super::engine::Engine;
use super::lua::{self, Called, State};
use core::ffi::{c_int, CStr};
use core::mem::MaybeUninit;
use std::io::Write;

/// `ScriptStorage::ELuaMessageType`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Info,
    Error,
    Message,
}

impl Engine {
    /// A line for people who look for errors (`-dbg`). An error also gets the call stack.
    pub unsafe fn script_log(&self, kind: Kind, text: &[u8]) {
        if !self.is_debug() {
            return;
        }
        self.log(&[prefix(kind), text]);
        if kind == Kind::Error {
            self.print_stack();
        }
    }

    pub unsafe fn print_stack(&self) {
        if self.is_debug() && !self.vm.get().is_null() {
            self.each_call(self.vm.get(), |call| {
                self.log(&[prefix(Kind::Error), call]);
                true
            });
        }
    }

    /// The lines of the call stack, the innermost first, until `put` says that it is enough.
    pub unsafe fn each_call(&self, l: *mut State, mut put: impl FnMut(&[u8]) -> bool) {
        let mut line = Vec::new();
        let mut call = MaybeUninit::<Called>::zeroed();
        let mut depth = 0;
        while (self.lua.getstack)(l, depth, call.as_mut_ptr()) != 0 {
            (self.lua.getinfo)(l, c"nSlu".as_ptr(), call.as_mut_ptr());
            line.clear();
            describe(&mut line, depth, call.assume_init_ref());
            if !put(&line) {
                return;
            }
            depth += 1;
        }
    }

    /// The innermost line of the call stack that is in a script.
    pub unsafe fn script_line(&self, l: *mut State) -> Vec<u8> {
        let mut found = Vec::new();
        self.each_call(l, |call| {
            let is_script = call.windows(5).any(|part| part == b"[Lua]");
            if is_script {
                found = call.to_vec();
            }
            !is_script
        });
        found
    }

    /// Tells what is at the top of the stack: the error for `code`, or without one what a command gave back.
    pub unsafe fn print_output(&self, l: *mut State, from: &[u8], code: c_int) {
        let error = match code {
            lua::ERROR_RUNNING => Some((Kind::Error, "SCRIPT RUNTIME ERROR")),
            lua::ERROR_MEMORY => Some((Kind::Error, "SCRIPT ERROR (memory allocation)")),
            lua::ERROR_IN_HANDLER => Some((Kind::Error, "SCRIPT ERROR (while running the error handler function)")),
            lua::ERROR_FILE => Some((Kind::Error, "SCRIPT ERROR (while running file)")),
            lua::ERROR_SYNTAX => Some((Kind::Error, "SCRIPT SYNTAX ERROR")),
            lua::YIELD => Some((Kind::Info, "Thread is yielded")),
            _ => None,
        };
        if let Some((kind, text)) = error {
            self.script_log(kind, text.as_bytes());
        }
        let text = self.lua.text(l, -1);
        if let Some(text) = text.filter(|&text| text != b"cannot resume dead coroutine") {
            if code == 0 {
                self.script_log(Kind::Info, &[b"Output from ", from].concat());
            }
            self.script_log(if code != 0 { Kind::Error } else { Kind::Message }, text);
        }
        if code != 0 {
            self.log(&[b"! [SCRIPT ERROR]: ", text.unwrap_or(b"see call_stack for details!")]);
        }
    }

    /// Tells the log about an error that ends the game, and makes the text for the window.
    pub unsafe fn failed(&self, l: *mut State) -> Vec<u8> {
        self.print_stack();
        self.print_output(l, b"", lua::ERROR_RUNNING);
        let error = self.lua.text(l, -1).unwrap_or(b"");
        [b"\n", &self.script_line(l)[..], b"\n\nLUA error: ", error, b"\n\nCheck log for details"].concat()
    }
}

fn prefix(kind: Kind) -> &'static [u8] {
    match kind {
        Kind::Info => b"* [LUA] ",
        Kind::Error => b"! [LUA] ",
        Kind::Message => b"~ [LUA] ",
    }
}

unsafe fn describe(to: &mut Vec<u8>, depth: c_int, call: &Called) {
    let _ = write!(to, "{depth:2} : [");
    let what = CStr::from_ptr(call.what).to_bytes();
    let name = (!call.name.is_null()).then(|| CStr::from_ptr(call.name).to_bytes());
    if let Some(name) = name.filter(|_| what == b"C") {
        to.extend_from_slice(b"C  ] ");
        to.extend_from_slice(name);
        return;
    }
    to.extend_from_slice(what);
    to.extend_from_slice(b"] ");
    to.extend_from_slice(CStr::from_ptr(call.short_source.as_ptr()).to_bytes());
    let _ = write!(to, "({}) : ", call.line);
    to.extend_from_slice(name.unwrap_or(b""));
}

//! The console as scripts have it: `get_console()`. Was in `src/xrGame/console_registrator_script.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{free, known, offer_to_all, overload, Answer, Nothing, Pointer, Text, There, With};
use super::bind::whole::Whole;
use super::lua::{lua, Called, State};
use crate::text_and_console::console_ffi::{command, execute, status};
use crate::text_and_console::console_window::{execute_for, hide, show};
use crate::{engine_cpp as cpp, events};
use crate::text_and_console::settings::say;
use crate::text_and_console::values::Value;
use core::ffi::{c_char, c_int, CStr};

/// `CConsole`, of which Rust has only the place
pub struct Console([u8; 0]);
known!(Console = "CConsole@");

/// Scripts get something that is not null. There is one console, and nobody looks inside.
fn it() -> *mut Console {
    core::ptr::NonNull::dangling().as_ptr()
}

type C = *mut Console;
type Name = There<Text>;

unsafe fn bytes<'a>(name: Name) -> &'a [u8] {
    CStr::from_ptr(name.0 .0).to_bytes()
}

unsafe fn value(name: Name) -> Option<Value> {
    Value::shown(command(bytes(name))?)
}

/// `script.script:12` of the script that called, but not of `_g.script`, whose functions many scripts call it by
unsafe fn caller(l: *mut State) -> [c_char; 96] {
    let mut from = [0; 96];
    let mut called: Called = core::mem::zeroed();
    for level in 1..=8 {
        if (lua().getstack)(l, level, &mut called) == 0 || (lua().getinfo)(l, c"Sl".as_ptr(), &mut called) == 0 {
            break;
        }
        let script = CStr::from_ptr(called.short_source.as_ptr()).to_bytes();
        let is_common = script.strip_suffix(b"_g.script").is_some_and(|folder| matches!(folder.last(), None | Some(b'\\' | b'/')));
        let is_script = *called.what != b'C' as c_char && !is_common;
        if level == 1 || is_script {
            from = [0; 96];
            let line = called.line.to_string();
            for (to, c) in from.iter_mut().zip([script, b":", line.as_bytes()].concat()) {
                *to = c as c_char;
            }
        }
        if is_script {
            break;
        }
    }
    from
}

fn whole(name: Option<Value>) -> c_int {
    // SAFETY: a command's value is where the command says.
    unsafe { name.map_or(0, |v| v.int().map_or_else(|| v.switch().unwrap_or(false).into(), |[now, ..]| now)) }
}

unsafe fn told(name: Name) -> impl Answer {
    With(move |l| {
        // Nil if there is no such command
        let text = command(bytes(name)).map(status);
        text.as_deref().give(l);
        One
    })
}

/// What was put on the stack is the answer.
struct One;
impl Answer for One {
    unsafe fn give(self, _: *mut State) -> c_int {
        1
    }
}

unsafe fn set_number(l: *mut State, name: &[u8], to: f64) {
    lua().push(l, name);
    (lua().pushnumber)(l, to);
    (lua().rawset)(l, -3);
}

/// # Safety
/// `now` tells the truth.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_console(l: *mut State) {
    Whole::<Console>::new(c"CConsole")
        .functions(vec![
            (c"execute", vec![overload(|_: C, line: Name| {
                With(move |l| {
                    execute_for(CStr::from_ptr(caller(l).as_ptr()), bytes(line));
                    Nothing
                })
            })]),
            (c"execute_script", vec![overload(|_: C, name: Name| {
                execute([b"cfg_load ", bytes(name)].concat());
                Nothing
            })]),
            (c"execute_deferred", vec![overload(|_: C, line: Name| {
                events::defer(c"KERNEL:console", cpp::copy(CStr::from_ptr(line.0 .0)) as u64, 0);
                Nothing
            })]),
            (c"show", vec![overload(|_: C| {
                show();
                Nothing
            })]),
            (c"hide", vec![overload(|_: C| {
                hide();
                Nothing
            })]),
            (c"get_string", vec![overload(|_: C, name: Name| told(name))]),
            (c"get_token", vec![overload(|_: C, name: Name| told(name))]),
            (c"get_integer", vec![overload(|_: C, name: Name| f64::from(whole(value(name))))]),
            (c"get_bool", vec![overload(|_: C, name: Name| whole(value(name)) != 0)]),
            (c"get_float", vec![overload(|_: C, name: Name| {
                let number = value(name).and_then(|v| v.float());
                if number.is_none() {
                    let why: &[u8] = b"] Failed to get float value, try getting string and casting to float instead (get_console():get_string)";
                    say([b"! [", bytes(name), why].concat());
                }
                number.map_or(0.0, |[now, ..]| now)
            })]),
            (c"get_variable_bounds", vec![overload(|_: C, name: Name| {
                With(move |l| {
                    (lua().createtable)(l, 0, 0);
                    let limits = value(name).and_then(|v| v.float().map(|v| v.map(f64::from)).or(v.int().map(|v| v.map(f64::from))));
                    if let Some([_, min, max]) = limits {
                        set_number(l, b"min", min);
                        set_number(l, b"max", max);
                    }
                    One
                })
            })]),
            (c"get_token_list", vec![overload(|_: C, name: Name| {
                With(move |l| {
                    (lua().createtable)(l, 0, 0);
                    for (i, word) in (1..).zip(value(name).iter().flat_map(|v| v.choices())) {
                        lua().push(l, word);
                        (lua().rawseti)(l, -2, i);
                    }
                    One
                })
            })]),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"get_console", free(|| Pointer(it())))]);
}

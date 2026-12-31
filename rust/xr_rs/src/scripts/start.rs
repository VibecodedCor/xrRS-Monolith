//! From a new Lua to scripts that can be used: Lua's libraries, the classes of the engine, `_G.script`, the
//! classes that scripts make, and the scripts that `script.ltx` names. And the functions of scripts that the engine keeps, because it
//! asks for the same ones in every frame.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::call::call_script;
use super::bind::registry;
use super::class_makers::{xr_rs_object_factory_numbers, xr_rs_object_factory_push};
use super::engine::{engine, Engine};
use super::errors::Kind;
use super::lua::{self, State, FUNCTION, GLOBALS};
use super::xml;
use crate::configs::Config;
use crate::engine_cpp::the;
use crate::game_settings::{lua_busy_hands_debug, lua_debug, lua_use_functor_cache};
use crate::crash;
use crate::core_code::text::items;
use crate::file_system::game::files;
use core::ffi::{c_int, CStr};

/// What Lua brings and scripts are not to have
const NOT_FOR_SCRIPTS: [(&[u8], &[&[u8]]); 2] = [(b"os", &[b"execute", b"rename", b"remove", b"exit"]), (b"io", &[b"popen"])];

/// What Lua brings, and what is added to it
#[cfg(windows)]
mod libraries {
    use super::State;
    use crate::core_math::start::is_given;
    use crate::scripts::lua::CFunction;
    use core::ffi::c_int;

    extern "C-unwind" {
        fn luaL_newstate() -> *mut State;
        fn luaL_openlibs(l: *mut State);
        fn lua_atpanic(l: *mut State, f: CFunction) -> Option<CFunction>;
        fn lua_close(l: *mut State);
        /// This state gets hints for how it collects objects of the engine.
        fn luaJIT_gc_udhint(l: *mut State);
        fn luaJIT_setmode(l: *mut State, at: c_int, mode: c_int) -> c_int;
        fn luaopen_socket_core(l: *mut State) -> c_int;
        fn pdebug_init(l: *mut State);
    }
    from_cpp! {
        "?luaopen_lua_extensions@@YAHPEAUlua_State@@_N@Z" fn open_extensions(l: *mut State, has_debugger: bool) -> c_int;
    }
    /// `LUAJIT_MODE_ENGINE | LUAJIT_MODE_OFF`
    const NOT_COMPILED: c_int = 0;

    pub(super) const SOCKETS: CFunction = luaopen_socket_core;

    /// A new Lua. Null if there is no memory for it
    pub(super) unsafe fn open(has_debugger: bool) -> *mut State {
        let l = luaL_newstate();
        if !l.is_null() {
            luaJIT_gc_udhint(l);
            luaL_openlibs(l);
            if is_given("nojit") {
                luaJIT_setmode(l, 0, NOT_COMPILED);
            }
            open_extensions(l, has_debugger);
        }
        l
    }
    pub(crate) unsafe fn close(l: *mut State) {
        lua_close(l);
    }
    pub(super) unsafe fn on_panic(l: *mut State, tell: CFunction) {
        lua_atpanic(l, tell);
    }
    pub(super) unsafe fn offer_all(l: *mut State) {
        crate::scripts::everything::xr_rs_scripts_everything(l);
    }
    pub(super) unsafe fn open_panda(l: *mut State) {
        pdebug_init(l);
    }
}
#[cfg(not(windows))]
mod libraries {
    use super::State;
    use crate::scripts::lua::CFunction;
    use core::ffi::c_int;
    use core::ptr::null_mut;

    pub(super) const SOCKETS: CFunction = none;
    unsafe extern "C-unwind" fn none(_: *mut State) -> c_int {
        0
    }
    pub(super) unsafe fn open(_: bool) -> *mut State {
        null_mut()
    }
    pub(crate) unsafe fn close(_: *mut State) {}
    pub(super) unsafe fn on_panic(_: *mut State, _: CFunction) {}
    pub(super) unsafe fn offer_all(_: *mut State) {}
    pub(super) unsafe fn open_panda(_: *mut State) {}
}
pub(super) use libraries::close as close_lua;

/// What Lua calls when an error is outside of everything that could catch it
unsafe extern "C-unwind" fn panic(l: *mut State) -> c_int {
    engine().print_stack();
    engine().print_output(l, b"PANIC", lua::ERROR_RUNNING);
    0
}
/// What it calls when a function has an error that nobody catches
pub(super) unsafe extern "C-unwind" fn ends_in_call(l: *mut State) -> c_int {
    engine().end_in_call(l)
}

impl Engine {
    /// Everything again, with a new Lua
    pub unsafe fn start(&self) {
        self.functions.replace(None); // they go with their Lua
        if !self.vm.get().is_null() {
            libraries::close(self.vm.get());
        }
        let has_debugger = lua_debug.get() != 0;
        let l = libraries::open(has_debugger);
        self.begin(l);
        if l.is_null() {
            crash::fatal("! ERROR : Cannot initialize script virtual machine!");
        }
        self.take_away(l);
        if has_debugger {
            self.open_debugger(l);
        }
        registry::open(l);
        libraries::on_panic(l, panic);
        libraries::offer_all(l);
        self.load_by_name();
        xml::offer(l);
        {
            self.load_base();
        }
        {
            for name in common(b"class_registrators") {
                if self.function(&name, 0) {
                    xr_rs_object_factory_push(l);
                    call_script(l, 1, 0);
                } else {
                    self.script_log(Kind::Error, &[b"Cannot load class registrator ", &name[..], b"!"].concat());
                }
            }
            xr_rs_object_factory_numbers();
        }
        {
            for mut name in common(b"script") {
                self.load_missing(&name, true);
                name.extend_from_slice(b"_initialize"); // which is a global
                if !name.contains(&b'.') && self.function(&name, 0) {
                    call_script(l, 0, 0);
                }
            }
        }
        self.started_at.set((self.lua.gettop)(l));
        self.functions.replace(Some(Default::default()));
        if the().params().to_bytes().windows(5).any(|part| part == b"-ldbg") {
            self.attach_debugger(l);
        }
    }

    unsafe fn take_away(&self, l: *mut State) {
        for (library, functions) in NOT_FOR_SCRIPTS {
            self.lua.push(l, library);
            (self.lua.rawget)(l, GLOBALS);
            for function in functions {
                self.lua.push(l, function);
                (self.lua.pushnil)(l);
                (self.lua.rawset)(l, -3);
            }
            self.lua.pop(l, 1);
        }
    }

    unsafe fn open_debugger(&self, l: *mut State) {
        self.log(&[b"!lua_debug 1, opening socket and initializing LuaPanda"]);
        self.run_library(l, b"global");
        self.run_library(l, b"dynamic_callbacks");
        (self.lua.pushcclosure)(l, libraries::SOCKETS, 0);
        self.lua.push(l, b"socket.core");
        (self.lua.call)(l, 1, 0);
        if self.run_library(l, b"socket") {
            libraries::open_panda(l);
            self.run_library(l, b"LuaPanda");
        }
    }

    /// Runs a file with the ending `.lua`, without a namespace of its own. False if there is none, or something is wrong with it.
    unsafe fn run_library(&self, l: *mut State, name: &[u8]) -> bool {
        let path = files().path_in(c"$game_scripts$", &[name, b".lua"].concat());
        if !files().exists(None, &path) {
            return false;
        }
        let Some(text) = files().open(&path) else { return false };
        let top = (self.lua.gettop)(l);
        let name = super::engine::c_text(&[name]);
        let is_right =
            (self.lua.loadbuffer)(l, text.as_ptr().cast(), text.len(), name.as_ptr()) == 0 && (self.lua.pcall)(l, 0, 0, 0) == 0;
        if !is_right {
            (self.lua.settop)(l, top);
        }
        is_right
    }

    /// `-ldbg`
    unsafe fn attach_debugger(&self, l: *mut State) {
        self.run_console(l, b"debugger_attach()");
    }
    /// A line of the console
    pub unsafe fn run_line(&self, line: &[u8]) {
        self.run_console(self.vm.get(), &[line, b"\n"].concat());
    }
    unsafe fn run_console(&self, l: *mut State, line: &[u8]) {
        let mut code = (self.lua.loadbuffer)(l, line.as_ptr().cast(), line.len(), c"@console_command".as_ptr());
        if code == 0 {
            code = (self.lua.pcall)(l, 0, 0, 0);
        }
        self.print_output(l, b"console command", code);
    }

    /// Puts the function that scripts call `name` on the stack, if there is one. The engine keeps those it asked for, and does not see
    /// when a script puts another in its place. `kind` is what the engine takes the answer for: each kind is kept for itself.
    pub unsafe fn function(&self, name: &[u8], kind: u64) -> bool {
        let l = self.vm.get();
        let is_kept = || lua_use_functor_cache.get() != 0 && *the().is_complete != 0;
        let kept = || {
            let functions = self.functions.borrow();
            let of_name = functions.as_ref()?.get(name)?;
            of_name.iter().find(|of| of.0 == kind).map(|of| of.1)
        };
        if is_kept() {
            if let Some(kept) = kept() {
                self.lua.kept(l, kept);
                return true;
            }
        }
        if !self.find(name, FUNCTION) {
            return false;
        }
        if is_kept() && kept().is_none() && self.functions.borrow().is_some() {
            (self.lua.pushvalue)(l, -1);
            let kept = self.lua.keep(l);
            if let Some(functions) = self.functions.borrow_mut().as_mut() {
                functions.entry(name.to_vec()).or_default().push((kind, kept));
            }
        }
        true
    }

    /// Lets scripts know about an error that does not end the game (`lua_busy_hands_debug`).
    pub unsafe fn tell_busy_hands(&self) {
        if lua_busy_hands_debug.get() == 0 {
            return;
        }
        let l = self.vm.get();
        let line = self.script_line(l);
        // Not `script_log`, which says nothing without -dbg: the window sends players to this line.
        self.log(&[b"! [BusyHandsDebug] Runtime Error: ", &line]);
        self.print_stack();
        if self.function(b"_G.COnLuaBindFatalError", 0) {
            self.lua.push(l, &line);
            call_script(l, 1, 0);
        }
    }

    /// Ends the game with an error that is at the top of the stack.
    pub unsafe fn end_with(&self, l: *mut State) {
        crash::fatal(self.failed(l));
    }

    /// What Lua asks when a function has an error that nobody catches: tells it and ends the game.
    pub unsafe fn end_in_call(&self, l: *mut State) -> c_int {
        self.end_with(l);
        if (self.lua.isstring)(l, -1) != 0 {
            self.lua.pop(l, 1);
        }
        lua::ERROR_RUNNING
    }
}

/// A list in the section `common` of `script.ltx`
fn common(list: &[u8]) -> Vec<Vec<u8>> {
    let config = Config::of_file(&files().path_in(c"$game_config$", b"script.ltx"));
    let line = config.section(b"common").and_then(|section| section.line(list));
    line.map_or(Vec::new(), |line| {
        let text = line.second.c_text();
        // SAFETY: the texts of a config stay.
        if text.is_null() { Vec::new() } else { items(unsafe { CStr::from_ptr(text) }, b',') }
    })
}

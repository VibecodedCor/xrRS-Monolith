//! Finds scripts, loads them into their namespaces and looks functions up in them.
//!
//! While Lua runs, scripts load other scripts and call the engine again. So all that changes is in cells, and nothing
//! stays borrowed during a call.

use super::errors::Kind;
use super::file_text::{first_line, unlocalize, Found};
use super::lua::{self, Lua, State};
use super::start::close_lua;
use super::threads::{self, Process};
use crate::configs::Config;
use crate::core_math::start::is_given;
use crate::crash;
use crate::file_system::game::files;
use core::cell::{Cell, RefCell};
use core::ffi::{c_int, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::collections::HashMap;
use std::ffi::CString;
use std::rc::Rc;

/// Scripts by their names in small letters, with the names in them that lose their `local`
type Unlocalizers = HashMap<Vec<u8>, Vec<Vec<u8>>>;

/// By name: what the engine takes the answer for, and where Lua keeps the function
pub type Functions = HashMap<Vec<u8>, Vec<(u64, c_int)>>;

/// `CScriptEngine`. C++ reads the first.
#[repr(C)]
pub struct Engine {
    pub vm: Cell<*mut State>,
    pub lua: &'static Lua,
    pub processes: [RefCell<Option<Rc<Process>>>; 2],
    /// Load the next script even if it is there.
    reload: Cell<bool>,
    /// The last name without a file, because scripts ask for the same one again and again.
    missing: RefCell<Vec<u8>>,
    /// Read before the first script
    unlocalizers: RefCell<Option<Unlocalizers>>,
    /// How much was on Lua's stack when all common scripts were loaded
    pub started_at: Cell<c_int>,
    /// Those that the engine asked for since the start. `None` during it
    pub functions: RefCell<Option<Functions>>,
}

static ENGINE: AtomicPtr<Engine> = AtomicPtr::new(null_mut());

/// The one there is, while there is one
pub unsafe fn engine() -> &'static Engine {
    &*ENGINE.load(Ordering::Acquire)
}

/// Is there one now? There is none while the game starts, and when it ends.
pub fn is_there() -> bool {
    !ENGINE.load(Ordering::Acquire).is_null()
}

/// For the page of a crash: which scripts are running
pub(crate) unsafe fn say_scripts() {
    if is_there() {
        engine().print_stack();
    }
}

/// The one of the game, without a Lua yet
pub unsafe fn make() -> *mut Engine {
    threads::written::catch();
    let made = Box::into_raw(Box::new(Engine::new()));
    ENGINE.store(made, Ordering::Release);
    made
}
/// It goes with its Lua.
pub unsafe fn free() {
    let old = ENGINE.load(Ordering::Acquire);
    if old.is_null() {
        return;
    }
    let vm = (*old).vm.get();
    if !vm.is_null() {
        close_lua(vm);
    }
    ENGINE.store(null_mut(), Ordering::Release);
    drop(Box::from_raw(old));
}

impl Engine {
    pub fn new() -> Self {
        Self {
            vm: Cell::new(null_mut()),
            lua: lua::lua(),
            processes: Default::default(),
            reload: Cell::new(false),
            missing: Default::default(),
            unlocalizers: Default::default(),
            started_at: Cell::new(0),
            functions: RefCell::new(Some(Functions::new())),
        }
    }

    pub fn vm(&self) -> *mut State {
        self.vm.get()
    }

    pub fn is_debug(&self) -> bool {
        ["dbg", "dbgdev", "dbgact", "dbgbullet"].into_iter().any(is_given)
    }

    pub fn log(&self, text: &[&[u8]]) {
        crate::configs::log(c_text(text).to_bytes());
    }

    /// A new Lua, without any scripts
    pub fn begin(&self, vm: *mut State) {
        self.vm.set(vm);
        self.unlocalizers.replace(None);
    }

    /// From here on `_G` loads a script when somebody asks for something with its name.
    pub unsafe fn load_by_name(&self) {
        let (l, lua) = (self.vm.get(), &self.lua);
        let top = (lua.gettop)(l);
        lua.rawget_global(l, b"_G");
        (lua.createtable)(l, 0, 1);
        lua.push(l, b"__index");
        (lua.pushlightuserdata)(l, (self as *const Self).cast_mut().cast());
        (lua.pushcclosure)(l, auto_load, 1);
        (lua.rawset)(l, -3);
        (lua.setmetatable)(l, -2);
        (lua.settop)(l, top);
    }

    /// `_G.script`, the first of all
    pub unsafe fn load_base(&self) {
        let reload = self.reload.replace(true);
        self.load_missing(b"_G", false);
        self.reload.set(reload);
    }

    pub unsafe fn unload(&self) {
        (self.lua.settop)(self.vm.get(), self.started_at.get());
        self.missing.borrow_mut().clear();
    }

    pub unsafe fn load(&self, name: &[u8], reload: bool) {
        self.reload.set(reload);
        self.load_missing(name, true);
        self.reload.set(false);
    }

    /// Loads the script `name`, unless it is there. `must_exist` tells if there is no file for it.
    pub unsafe fn load_missing(&self, name: &[u8], must_exist: bool) {
        if !must_exist && *self.missing.borrow() == name {
            return;
        }
        if !self.reload.get() && (name.is_empty() || self.is_loaded(name)) {
            return;
        }
        let path = files().path_in(c"$game_scripts$", &[name, b".script"].concat());
        if !must_exist && !files().exists(None, &path) {
            let mut missing = self.missing.borrow_mut();
            missing.clear();
            missing.extend_from_slice(name);
            return;
        }
        if self.is_debug() {
            self.log(&[b"* loading script ", name, b".script"]);
        }
        self.reload.set(false);
        let space = if name.is_empty() { b"_G" } else { name };
        let top = (self.lua.gettop)(self.vm.get());
        if !self.run_file(&path, space) {
            self.log(&[b"! [ERROR] --- Failed to load script ", space]);
            (self.lua.settop)(self.vm.get(), top);
        }
    }

    unsafe fn run_file(&self, path: &[u8], space: &[u8]) -> bool {
        self.read_unlocalizers();
        let Some(text) = files().open(path) else {
            self.script_log(Kind::Error, &[b"Cannot open file \"", path, b"\""].concat());
            return false;
        };
        let changed = self.without_local(&text, space);
        let l = self.vm.get();
        let is_right = self.load_text(l, changed.as_deref().unwrap_or(&text), &c_text(&[b"@", path]), Some(space));
        drop((text, changed));
        if !is_right {
            return false;
        }
        let code = (self.lua.pcall)(l, 0, 0, 0);
        if code != 0 && self.is_debug() {
            self.print_output(l, path, code);
        }
        code == 0
    }

    /// Puts the function that `text` is on the stack of `l`. False, and what is wrong at its top, if it is none.
    pub unsafe fn load_text(&self, l: *mut State, text: &[u8], name: &CStr, space: Option<&[u8]>) -> bool {
        let read = |text: &[u8]| (self.lua.loadbuffer)(l, text.as_ptr().cast(), text.len(), name.as_ptr());
        let code = match space.filter(|&space| space != b"_G") {
            None => read(text),
            Some(space) => {
                let Some(mut all) = first_line(space, is_given("_g")) else {
                    self.script_log(Kind::Error, &[b"the namespace name ", space, b" is incorrect!"].concat());
                    return false;
                };
                all.extend_from_slice(text);
                read(&all)
            }
        };
        if code != 0 && self.is_debug() {
            self.print_output(l, name.to_bytes(), code);
        }
        code == 0
    }

    /// Variables that mods want to see from outside, in `unlocalizers\*.ltx`
    fn read_unlocalizers(&self) {
        if self.unlocalizers.borrow().is_some() {
            return;
        }
        let mut scripts = Unlocalizers::new();
        for file in files().list(&files().path_in(c"$game_config$", b"unlocalizers\\"), b"*.ltx") {
            if file.contains(&b'\\') || !file.ends_with(b".ltx") {
                continue; // in a folder there
            }
            let path = files().path_in(c"$game_config$", &[b"unlocalizers\\", &file[..]].concat());
            self.log(&[b"opening file ", &path]);
            for section in Config::of_file(&path).sections() {
                let script = section.name.text().to_ascii_lowercase();
                if !scripts.contains_key(&script) {
                    self.log(&[b"creating unlocalizer for script ", &script]);
                }
                let variables = scripts.entry(script.clone()).or_default();
                for variable in section.lines() {
                    let variable = variable.first.text();
                    variables.push(variable.to_vec());
                    self.log(&[b"adding variable ", variable, b" for unlocalizer for script ", &script]);
                }
            }
        }
        self.unlocalizers.replace(Some(scripts));
    }

    /// The text of the script `space` if variables in it lose their `local`
    fn without_local(&self, text: &[u8], space: &[u8]) -> Option<Vec<u8>> {
        let scripts = self.unlocalizers.borrow();
        let names = scripts.as_ref()?.get(&space.to_ascii_lowercase())?;
        self.log(&[b"found script ", space, b" in unlocalizers data"]);
        let mut changed = None;
        let text = text.split(|&c| c == 0).next().unwrap_or(text);
        unlocalize(text, names, &mut |found, text| match found {
            Found::Function => self.log(&[b"[unlocalRegex] found variable ", text, b" to unlocal"]),
            Found::Variable => self.log(&[b"found variable ", text, b" to unlocal"]),
            Found::Text => changed = Some(text.to_vec()),
        });
        changed
    }

    unsafe fn is_loaded(&self, space: &[u8]) -> bool {
        let is_there = self.push_space(space);
        if is_there {
            self.lua.pop(self.vm.get(), 1);
        }
        is_there
    }

    /// Puts the table of the namespace `space` on the stack if it is there. If something else is, that ends the game.
    unsafe fn push_space(&self, space: &[u8]) -> bool {
        let found = self.walk_to(space);
        if found != lua::TABLE && found != lua::NIL {
            crash::fatal(" Error : the namespace name is already being used by the non-table object!\n");
        }
        found == lua::TABLE
    }

    /// What is under the name `space`. Only a table is put on the stack.
    unsafe fn walk_to(&self, space: &[u8]) -> c_int {
        let (l, lua) = (self.vm.get(), &self.lua);
        let top = (lua.gettop)(l);
        lua.rawget_global(l, b"_G");
        let mut parts = space.split(|&c| c == b'.').peekable();
        while let Some(part) = parts.next() {
            let is_name = !part.is_empty() || parts.peek().is_some();
            let kind = if is_name { lua.rawget_name(l, part) } else { lua::NIL };
            if kind != lua::TABLE {
                (lua.settop)(l, top);
                return kind;
            }
            (lua.remove)(l, -2);
        }
        lua::TABLE
    }

    /// Puts what scripts call `name` (`script.function`) on the stack, if it is there and of `kind`. Loads the script.
    pub unsafe fn find(&self, name: &[u8], kind: c_int) -> bool {
        let (space, name) = match name.iter().rposition(|&c| c == b'.') {
            Some(dot) => (&name[..dot], &name[dot + 1..]),
            None if name.is_empty() => return false,
            None => (&b"_G"[..], name),
        };
        // Nearly always the script is there
        if self.reload.get() || self.walk_to(space) != lua::TABLE {
            if space != b"_G" {
                self.load_missing(space.split(|&c| c == b'.').next().unwrap_or(space), true);
            }
            if !self.push_space(space) {
                return false;
            }
        }
        let l = self.vm.get();
        if self.lua.rawget_name(l, name) != kind || kind == lua::NIL {
            self.lua.pop(l, 2);
            return false;
        }
        (self.lua.remove)(l, -2);
        true
    }
}

impl Lua {
    unsafe fn rawget_global(&self, l: *mut State, name: &[u8]) {
        self.push(l, name);
        (self.rawget)(l, lua::GLOBALS);
    }
}

/// `__index` of `_G`. The engine is its first value from outside.
unsafe extern "C-unwind" fn auto_load(l: *mut State) -> c_int {
    let lua = lua::lua();
    let is_table = (lua.gettop)(l) >= 2 && (lua.kind)(l, 1) == lua::TABLE;
    let Some(name) = is_table.then(|| lua.text(l, 2)).flatten() else {
        (lua.pushnil)(l);
        return 1;
    };
    let engine = &*(lua.touserdata)(l, lua::FIRST_OUTER).cast::<Engine>();
    engine.load_missing(name, false);
    (lua.rawget)(l, 1);
    1
}

pub fn c_text(parts: &[&[u8]]) -> CString {
    let mut text = parts.concat();
    text.truncate(text.iter().position(|&c| c == 0).unwrap_or(text.len()));
    // Safe: nothing behind the first zero is left
    unsafe { CString::from_vec_unchecked(text) }
}

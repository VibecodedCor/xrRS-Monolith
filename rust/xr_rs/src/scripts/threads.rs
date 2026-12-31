//! Scripts that run beside the game and stop with `coroutine.yield()` until it is their turn again, from
//! `script_process.cpp` and `script_thread.cpp`: those of a level, those of the game, and what is typed into the
//! console.

use super::engine::{c_text, engine, Engine};
use super::errors::Kind;
use super::lua::{self, State};
use core::cell::{Cell, RefCell};
use std::rc::Rc;

/// The scripts of the level or of the game
#[derive(Default)]
pub struct Process {
    threads: RefCell<Vec<*mut State>>,
    /// The last one starts first.
    to_start: RefCell<Vec<ToStart>>,
    turn: Cell<u32>,
}

pub struct ToStart {
    /// The name of a script with a function `main`, or lines of a script
    pub text: Vec<u8>,
    pub is_line: bool,
    pub reload: bool,
}

/// What lines from the console are made into
const LINES: &[u8] = b"console_command_run_string_main_thread_function";

/// The scripts of the level, and those of the game
pub(crate) const OF_LEVEL: usize = 0;
pub(crate) const OF_GAME: usize = 1;

/// Those that a line of a config names
pub(crate) fn named(line: &[u8]) -> Vec<Vec<u8>> {
    std::ffi::CString::new(line).map_or(Vec::new(), |line| crate::core_code::text::items(&line, b','))
}
/// Starts the scripts that were added and lets one go on. What scripts write to `stderr` meanwhile gets into the log.
pub(crate) unsafe fn go_on(which: usize) {
    let engine = engine();
    if !engine.start_scripts(which) {
        return;
    }
    written::begin();
    engine.run_script(which);
    if let Some(text) = written::text() {
        engine.script_log(Kind::Info, text);
        written::forget();
    }
}

/// `stderr`, which only fills a room in memory
#[cfg(windows)]
pub(super) mod written {
    use core::cell::UnsafeCell;
    use core::ffi::{c_char, c_int, c_void, CStr};

    extern "C" {
        fn __acrt_iob_func(which: u32) -> *mut c_void;
        fn setvbuf(file: *mut c_void, room: *mut c_char, mode: c_int, size: usize) -> c_int;
        fn fputc(c: c_int, file: *mut c_void) -> c_int;
        fn fflush(file: *mut c_void) -> c_int;
    }
    const FULLY: c_int = 0;
    const SIZE: usize = 4096;
    struct Room(UnsafeCell<[c_char; SIZE]>);
    // SAFETY: only the main thread reads it, and the runtime of C, which has it, locks the file.
    unsafe impl Sync for Room {}
    static ROOM: Room = Room(UnsafeCell::new([0; SIZE]));

    unsafe fn errors() -> *mut c_void {
        __acrt_iob_func(2)
    }
    /// From now on it is caught.
    pub(crate) unsafe fn catch() {
        setvbuf(errors(), ROOM.0.get().cast(), FULLY, SIZE);
    }
    pub(super) unsafe fn begin() {
        *ROOM.0.get().cast::<c_char>() = 0;
    }
    pub(super) unsafe fn text<'a>() -> Option<&'a [u8]> {
        let room = ROOM.0.get().cast::<c_char>();
        if *room == 0 {
            return None;
        }
        fputc(0, errors());
        *room.add(SIZE - 1) = 0; // when it is full
        Some(CStr::from_ptr(room).to_bytes())
    }
    pub(super) unsafe fn forget() {
        fflush(errors());
    }
}
#[cfg(not(windows))]
pub(super) mod written {
    pub(crate) unsafe fn catch() {}
    pub(super) unsafe fn begin() {}
    pub(super) unsafe fn text<'a>() -> Option<&'a [u8]> {
        None
    }
    pub(super) unsafe fn forget() {}
}

impl Engine {
    fn process(&self, which: usize) -> Option<Rc<Process>> {
        self.processes.get(which)?.borrow().clone()
    }

    /// With its first scripts, if it is not there yet
    pub fn add_process(&self, which: usize, scripts: Vec<Vec<u8>>) {
        let Some(process) = self.processes.get(which) else { return };
        if process.borrow().is_some() {
            return;
        }
        process.replace(Some(Default::default()));
        for text in scripts {
            self.add_script(which, ToStart { text, is_line: false, reload: false });
        }
    }

    pub fn remove_process(&self, which: usize) {
        if let Some(process) = self.processes.get(which) {
            process.replace(None);
        }
    }

    pub fn has_process(&self, which: usize) -> bool {
        self.process(which).is_some()
    }

    pub fn add_script(&self, which: usize, script: ToStart) {
        if let Some(process) = self.process(which) {
            process.to_start.borrow_mut().push(script);
        }
    }

    /// Starts the scripts that were added. Whether there are any now.
    pub unsafe fn start_scripts(&self, which: usize) -> bool {
        let Some(process) = self.process(which) else { return false };
        loop {
            let next = process.to_start.borrow_mut().pop();
            let Some(script) = next else { break };
            if let Some(thread) = self.start_script(&script) {
                process.threads.borrow_mut().push(thread);
            }
        }
        let count = process.threads.borrow().len();
        count != 0
    }

    /// Lets one script go on, each time another.
    pub unsafe fn run_script(&self, which: usize) {
        let Some(process) = self.process(which) else { return };
        let turn = process.turn.get().wrapping_add(1);
        process.turn.set(turn);
        let (at, thread) = {
            let threads = process.threads.borrow();
            if threads.is_empty() {
                return;
            }
            let at = turn as usize % threads.len();
            (at, threads[at])
        };
        if !self.go_on(thread) {
            process.threads.borrow_mut().remove(at);
            process.turn.set(process.turn.get().wrapping_sub(1)); // so that the next one is not left out
        }
    }

    /// The thread stays on Lua's stack, so that it is not collected, until the scripts are unloaded.
    unsafe fn start_script(&self, script: &ToStart) -> Option<*mut State> {
        let l = self.vm.get();
        let call = if script.is_line {
            let text = [b"function ", LINES, b"()\n", &script.text, b"\nend\n"].concat();
            let mut code = (self.lua.loadbuffer)(l, text.as_ptr().cast(), text.len(), c"@console_command".as_ptr());
            if code == 0 {
                code = (self.lua.pcall)(l, 0, 0, 0);
            }
            if code != 0 {
                self.print_output(l, b"console command", code);
                return None;
            }
            [LINES, b"()"].concat()
        } else {
            self.load(&script.text, script.reload);
            [&script.text[..], b".main()"].concat()
        };
        let thread = (self.lua.newthread)(l);
        self.load_text(thread, c_text(&[&call]).to_bytes(), c"@_thread_main", None).then_some(thread)
    }

    /// False if the script has ended.
    unsafe fn go_on(&self, thread: *mut State) -> bool {
        let code = (self.lua.resume)(thread, 0);
        if code != 0 && code != lua::YIELD {
            self.print_output(thread, b"", code);
        }
        code == lua::YIELD
    }
}

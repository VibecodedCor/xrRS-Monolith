//! What happens when the game cannot go on: the text for the log and the player, the calls that led there, a dump,
//! the message box, the end. `xrDebug` of C++.
//!
//! The program is broken when this runs, perhaps by Rust itself. So nothing here takes memory or a lock, nothing may
//! panic, and what is large is not on the stack, of which there may be little left. What can crash itself goes through
//! [`guard`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_core::crt::*;
use crate::engine_core::lock::GameLock;
use crate::engine_core::{clipboard, memory, say};
use crate::game_settings::crash_save;
use crate::windows_api::*;
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::fmt::Write;
use core::mem::{offset_of, transmute_copy, zeroed};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, Ordering::Acquire, Ordering::Release};
use std::ffi::CString;

type Act = unsafe extern "C-unwind" fn();
type Work = unsafe extern "C-unwind" fn(with: *mut c_void);

// ---- the game's part ----

/// `xrDebug`
#[repr(C)]
pub struct Debug {
    /// What the game wants to have done first: the console writes its variables into the log
    handler: Option<Act>,
}

variables_for_cpp! {
    "?Debug@@3VxrDebug@@A" DEBUG: Debug = Debug { handler: Some(crate::text_and_console::console_window::crash) };
    /// Saves the game, if there is one that can be saved. After the player's setting `crash_save`
    "?save_impl@crash_saving@@3P6AXXZEA" SAVE: Option<Act> = None;
}

unsafe fn log(text: *const c_char) {
    say::say(unsafe { bytes(text) });
}

#[cfg(all(test, windows))]
pub(crate) unsafe fn set_handler(act: Act) {
    unsafe { (*&raw mut DEBUG).handler = Some(act) };
}

unsafe fn handler() {
    if let Some(act) = unsafe { (&raw const DEBUG).read() }.handler {
        unsafe { act() }
    }
}

/// Where a file beside the logs is
unsafe fn beside_logs(name: *const c_char, to: &mut Text) {
    let name = unsafe { bytes(name) };
    #[cfg(windows)]
    let path = crate::file_system::system::of_the_game().and_then(|files| files.path_if_there(b"$logs$", name));
    #[cfg(not(windows))]
    let path: Option<Vec<u8>> = None;
    to.add(path.as_deref().unwrap_or(name));
}

// 0, or the code of the crash in the work. Only Windows can catch one, and it finds what to do in this table.
#[cfg(windows)]
core::arch::global_asm!(
    ".globl xr_rs_guarded",
    ".p2align 4",
    ".seh_proc xr_rs_guarded",
    "xr_rs_guarded:",
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_endprologue",
    ".Lxr_rs_guarded_begin:",
    "mov rax, rcx",
    "mov rcx, rdx",
    "call rax",
    "nop",
    ".Lxr_rs_guarded_end:",
    "xor eax, eax",
    ".Lxr_rs_guarded_crashed:", // the code is in eax
    "add rsp, 40",
    "ret",
    ".seh_handler __C_specific_handler, @except",
    ".seh_handlerdata",
    ".long 1",
    ".long .Lxr_rs_guarded_begin@IMGREL",
    ".long .Lxr_rs_guarded_end@IMGREL",
    ".long 1", // EXCEPTION_EXECUTE_HANDLER
    ".long .Lxr_rs_guarded_crashed@IMGREL",
    ".text",
    ".seh_endproc",
);
#[cfg(windows)]
extern "C-unwind" {
    fn xr_rs_guarded(work: Work, with: *mut c_void) -> u32;
}
#[cfg(not(windows))]
unsafe fn xr_rs_guarded(work: Work, with: *mut c_void) -> u32 {
    unsafe { work(with) };
    0
}

/// What failed and where. Every text can be null.
#[repr(C)]
pub struct Failure {
    expression: *const c_char,
    description: *const c_char,
    arguments: [*const c_char; 2],
    file: *const c_char,
    function: *const c_char,
    line: i32,
}

// ---- text ----

/// A text in a room of fixed size. What does not fit is left out.
struct Text<'a> {
    room: &'a mut [u8],
    len: usize,
}

impl<'a> Text<'a> {
    fn new(room: &'a mut [u8]) -> Self {
        let mut text = Text { room, len: 0 };
        text.add(b"");
        text
    }

    fn add(&mut self, bytes: &[u8]) -> &mut Self {
        for &b in bytes {
            if self.len + 1 >= self.room.len() {
                break;
            }
            if let Some(place) = self.room.get_mut(self.len) {
                *place = b;
                self.len += 1;
            }
        }
        if let Some(end) = self.room.get_mut(self.len) {
            *end = 0;
        }
        self
    }

    /// As `%s` does it
    unsafe fn c(&mut self, text: *const c_char) -> &mut Self {
        self.add(unsafe { bytes(text) })
    }

    fn f(&mut self, what: core::fmt::Arguments) -> &mut Self {
        let _ = self.write_fmt(what);
        self
    }

    fn as_ptr(&self) -> *const c_char {
        self.room.as_ptr().cast()
    }
}

impl Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.add(s.as_bytes());
        Ok(())
    }
}

unsafe fn bytes<'a>(text: *const c_char) -> &'a [u8] {
    if text.is_null() { b"(null)" } else { unsafe { CStr::from_ptr(text) }.to_bytes() }
}

fn until_zero(text: &[u8]) -> &[u8] {
    text.split(|&c| c == 0).next().unwrap_or_default()
}

fn after_last(text: &[u8], c: u8) -> &[u8] {
    text.rsplit(|&t| t == c).next().unwrap_or_default()
}

/// For the log, each line marked, or for the player
unsafe fn describe(to: &mut Text, what: &Failure, for_log: bool) {
    let (end, mark): (&[u8], &[u8]) = if for_log { (b"\n", b"[error]") } else { (b"\r\n", b"") };
    let [first, second] = what.arguments;
    unsafe {
        if for_log {
            to.add(end).add(b"FATAL ERROR").add(end).add(end);
        }
        let expression = if what.expression.is_null() { c"<no expression>".as_ptr() } else { what.expression };
        for (name, text) in [(b"Expression", expression), (b"Function  ", what.function), (b"File      ", what.file)] {
            to.add(mark).add(name).add(b"    : ").c(text).add(end);
        }
        to.add(mark).f(format_args!("Line          : {}", what.line)).add(end);

        let lines = !what.description.is_null() && first.is_null() && bytes(what.description).contains(&b'\n');
        if lines {
            to.add(end).c(what.description).add(end);
        } else {
            to.add(mark).add(b"Description   : ").c(what.description).add(end);
            if !first.is_null() && !second.is_null() {
                to.add(mark).add(b"Argument 0    : ").c(first).add(end);
                to.add(mark).add(b"Argument 1    : ").c(second).add(end);
            } else if !first.is_null() {
                to.add(mark).add(b"Arguments     : ").c(first).add(end);
            }
        }
        to.add(end);
    }
}

// ---- Windows ----

const STACK_OVERFLOW: u32 = 0xC000_00FD;

/// `CONTEXT`: the registers. Only two of them matter here.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Registers([u64; 154]);

impl Registers {
    const STACK: usize = 152 / 8;
    const PLACE: usize = 248 / 8;
}

/// `EXCEPTION_RECORD`
#[repr(C)]
pub struct Crash {
    code: u32,
    flags: u32,
    before: *const Crash,
    address: *const c_void,
    /// How many arguments, and these
    others: [usize; 16],
}
const _: () = assert!(size_of::<Crash>() == 152 && size_of::<Registers>() == 1232);

/// `EXCEPTION_POINTERS`
#[repr(C)]
pub struct CrashAt {
    crash: *const Crash,
    registers: *const Registers,
}

/// `IMAGEHLP_MODULE64`
#[repr(C)]
struct ModuleInfo {
    size: u32,
    base: u64,
    size_in_memory: u32,
    numbers: [u32; 3],
    /// `SymType`
    kind: i32,
    names: [[u8; 32]; 17],
    loaded_pdb: [u8; 256],
    signature: u32,
    wanted_pdb: [u8; 780],
    /// Which build the `.pdb` belongs to: an old number, the identity, how often it was written
    pdb: [u32; 6],
    /// `PdbUnmatched`
    other_build: i32,
    rest: [u32; 8],
}
const KIND_PDB: i32 = 3;
const KIND_DIA: i32 = 7;

impl ModuleInfo {
    fn has_names(&self) -> bool {
        self.kind == KIND_PDB || self.kind == KIND_DIA
    }
}

/// `SYMBOL_INFO` with room for the name
#[repr(C)]
struct Symbol {
    size: u32,
    kind: u32,
    reserved: [u64; 2],
    index: u32,
    length: u32,
    base: u64,
    flags: u32,
    value: u64,
    address: u64,
    others: [u32; 4],
    longest: u32,
    name: [u8; 516],
}

/// `IMAGEHLP_LINE64`
#[repr(C)]
struct SourceLine {
    size: u32,
    key: *mut c_void,
    line: u32,
    file: *const c_char,
    address: u64,
}

/// `MINIDUMP_EXCEPTION_INFORMATION`
#[repr(C, packed(4))]
struct DumpOf {
    thread: u32,
    at: *const CrashAt,
    of_other_process: i32,
}

const _: () = assert!(size_of::<ModuleInfo>() == 1680 && size_of::<SourceLine>() == 40 && size_of::<DumpOf>() == 16);
const _: () = assert!(offset_of!(Symbol, name) == 84 && offset_of!(ModuleInfo, other_build) == 1644);

/// A session of our own: the one of the process may have been begun by someone else, with another search path.
/// Any number that is not a handle of a process
const SESSION: Handle = 0x78725f7273 as Handle;

/// `dbghelp.dll`, which knows the names of functions from the `.pdb` beside the program
struct Names {
    load: unsafe extern "system-unwind" fn(Handle, Handle, *const u8, *const u8, u64, u32, *const c_void, u32) -> u64,
    unload: unsafe extern "system-unwind" fn(Handle, u64) -> i32,
    module: unsafe extern "system-unwind" fn(Handle, u64, *mut ModuleInfo) -> i32,
    name: unsafe extern "system-unwind" fn(Handle, u64, *mut u64, *mut Symbol) -> i32,
    line: unsafe extern "system-unwind" fn(Handle, u64, *mut u32, *mut SourceLine) -> i32,
}

/// Large things, for whoever holds [`BUSY`]
struct Room {
    registers: Registers,
    module: ModuleInfo,
    symbol: Symbol,
    path: [u8; 260],
    folder: [u8; 260],
    name: [u8; 600],
    line: [u8; 1500],
}
struct Shared(UnsafeCell<Room>);
unsafe impl Sync for Shared {}
static ROOM: Shared = Shared(UnsafeCell::new(unsafe { zeroed() }));
static BUSY: AtomicBool = AtomicBool::new(false);

unsafe fn function<F>(library: Handle, name: &CStr) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    let f = unsafe { GetProcAddress(library, name.as_ptr().cast()) };
    (!f.is_null()).then(|| unsafe { transmute_copy(&f) })
}

/// Module, and place in it
unsafe fn module_of(place: u64, path: &mut [u8; 260]) -> Handle {
    const OF_ADDRESS: u32 = 4;
    const NOT_COUNTED: u32 = 2;
    let mut module = null_mut();
    unsafe {
        GetModuleHandleExA(OF_ADDRESS | NOT_COUNTED, place as *const u8, &mut module);
        if module.is_null() || GetModuleFileNameA(module, path.as_mut_ptr(), 260) == 0 {
            path[..2].copy_from_slice(b"?\0");
        }
    }
    module
}

impl Names {
    unsafe fn begin(folder: &mut [u8; 260]) -> Option<Names> {
        const LINES: u32 = 0x10;
        const PLAIN: u32 = 0x2;
        const NO_BOXES: u32 = 0x200;
        const LATER: u32 = 0x4;
        const BEGUN_BEFORE: u32 = 87;
        unsafe {
            let library = LoadLibraryA(c"dbghelp.dll".as_ptr().cast());
            let all = || {
                if library.is_null() {
                    return None;
                }
                let begin: unsafe extern "system-unwind" fn(Handle, *const u8, i32) -> i32 = function(library, c"SymInitialize")?;
                let set_options: unsafe extern "system-unwind" fn(u32) -> u32 = function(library, c"SymSetOptions")?;
                let options: unsafe extern "system-unwind" fn() -> u32 = function(library, c"SymGetOptions")?;
                let names = Names {
                    load: function(library, c"SymLoadModuleEx")?,
                    unload: function(library, c"SymUnloadModule64")?,
                    module: function(library, c"SymGetModuleInfo64")?,
                    name: function(library, c"SymFromAddr")?,
                    line: function(library, c"SymGetLineFromAddr64")?,
                };
                Some((begin, set_options, options, names))
            };
            let Some((begin, set_options, options, names)) = all() else {
                log(c"* no names: dbghelp.dll does not have what is needed".as_ptr());
                return None;
            };
            let length = GetModuleFileNameA(null_mut(), folder.as_mut_ptr(), 260) as usize;
            let end = folder.get(..length).filter(|_| length < 260).and_then(|path| path.iter().rposition(|&c| c == b'\\'));
            let folder = match end.and_then(|end| folder.get_mut(end)) {
                Some(end) => {
                    *end = 0;
                    folder.as_ptr()
                }
                None => null(),
            };
            set_options((options() | LINES | PLAIN | NO_BOXES) & !LATER);
            if begin(SESSION, folder, 0) == 0 {
                let error = GetLastError();
                if error != BEGUN_BEFORE {
                    let mut room = [0; 100];
                    log(Text::new(&mut room).f(format_args!("* no names: dbghelp.dll does not begin (error {error})")).as_ptr());
                    return None;
                }
            }
            Some(names)
        }
    }

    unsafe fn ask_module(&self, place: u64, info: &mut ModuleInfo) -> bool {
        unsafe {
            *info = zeroed();
            info.size = size_of::<ModuleInfo>() as u32;
            (self.module)(SESSION, place, info) != 0
        }
    }

    /// `place`: inside the call
    unsafe fn add(&self, place: u64, module: Handle, path: &[u8; 260], info: &mut ModuleInfo, symbol: &mut Symbol, line: &mut [u8], to: &mut Text) {
        unsafe {
            if module.is_null() {
                return;
            }
            let program = module == GetModuleHandleA(null());
            if !self.ask_module(place, info) {
                SetLastError(0);
                (self.load)(SESSION, null_mut(), path.as_ptr(), null(), module as u64, 0, null(), 0);
                let error = GetLastError();
                if program && !self.load_beside(module as u64, path, info, line) {
                    self.explain(module as u64, path, error, info, line);
                }
                self.ask_module(place, info);
            }
            // What is left without the .pdb are the few names that the program exports, and the nearest of them misleads.
            if program && !info.has_names() {
                return;
            }
            *symbol = zeroed();
            symbol.size = 88;
            symbol.longest = 512;
            let mut into = 0;
            if (self.name)(SESSION, place, &mut into, symbol) == 0 {
                return;
            }
            let name = until_zero(&symbol.name);
            to.add(name.get(..400).unwrap_or(name));
            let mut source = SourceLine { size: 40, key: null_mut(), line: 0, file: null(), address: 0 };
            if (self.line)(SESSION, place, &mut 0, &mut source) != 0 && !source.file.is_null() {
                to.add(b", ").add(after_last(bytes(source.file), b'\\')).f(format_args!(":{}", source.line));
            } else {
                to.f(format_args!(" + {into:#x}"));
            }
        }
    }

    /// A program that was given another name looks for its `.pdb` where it was built. The one that lies beside it with its
    /// own new name is taken too, if it is of the same build.
    unsafe fn load_beside(&self, base: u64, path: &[u8; 260], info: &mut ModuleInfo, room: &mut [u8]) -> bool {
        unsafe {
            if !self.ask_module(base, info) || info.has_names() {
                return info.has_names();
            }
            let Some(wanted) = pdb_identity(base as *const u8) else {
                return false;
            };
            let size = info.size_in_memory;
            let path = until_zero(path);
            let mut pdb = Text::new(room);
            pdb.add(path.strip_suffix(b".exe").unwrap_or(path)).add(b".pdb");
            (self.unload)(SESSION, base);
            (self.load)(SESSION, null_mut(), pdb.as_ptr().cast(), null(), base, size, null(), 0);
            if self.ask_module(base, info) && info.has_names() && info.pdb[1..5] == wanted {
                return true;
            }
            (self.unload)(SESSION, base);
            (self.load)(SESSION, null_mut(), path.as_ptr(), null(), base, 0, null(), 0);
            false
        }
    }

    /// Why the program has no names
    unsafe fn explain(&self, base: u64, path: &[u8; 260], error: u32, info: &mut ModuleInfo, line: &mut [u8]) {
        unsafe {
            let there = self.ask_module(base, info);
            let mut text = Text::new(line);
            text.add(b"* no names for ").add(until_zero(path));
            if !there {
                text.f(format_args!(": not loaded (error {error})"));
            } else if !info.has_names() {
                text.f(format_args!(": kind of symbols {}, error {error}, wanted ", info.kind)).add(until_zero(&info.wanted_pdb));
                text.add(b", found ").add(until_zero(&info.loaded_pdb)).add(if info.other_build != 0 { b", which is of another build" } else { b"" });
            } else {
                return;
            }
            log(text.as_ptr());
        }
    }
}

/// Which `.pdb` was written together with a loaded program: its GUID, from the program's list of things for debuggers
unsafe fn pdb_identity(program: *const u8) -> Option<[u32; 4]> {
    const CODEVIEW: u32 = 2;
    const RSDS: u32 = u32::from_le_bytes(*b"RSDS");
    unsafe {
        let number = |place: usize| program.add(place).cast::<u32>().read_unaligned();
        // `IMAGE_DOS_HEADER::e_lfanew`, then `IMAGE_NT_HEADERS64::OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_DEBUG]`
        let list = number(0x3c) as usize + 24 + 112 + 6 * 8;
        let (first, length) = (number(list) as usize, number(list + 4) as usize);
        // `IMAGE_DEBUG_DIRECTORY`: the kind at 12, the place of its data at 20
        let entry = (first..first + length).step_by(28).find(|&entry| first != 0 && number(entry + 12) == CODEVIEW)?;
        let data = number(entry + 20) as usize;
        (data != 0 && number(data) == RSDS).then(|| [number(data + 4), number(data + 8), number(data + 12), number(data + 16)])
    }
}

/// 0, or the code of the crash in `work`. Nothing that `work` holds may need cleaning up.
pub(crate) unsafe fn guard<F: FnMut()>(mut work: F) -> u32 {
    const { assert!(!core::mem::needs_drop::<F>()) };
    unsafe extern "C-unwind" fn go<F: FnMut()>(work: *mut c_void) {
        unsafe { (*work.cast::<F>())() }
    }
    unsafe { xr_rs_guarded(go::<F>, (&raw mut work).cast()) }
}

/// The calls that led to a place, into the log. Each line has the module and the place in it, so that a log of a
/// player without the `.pdb` can be read too, with the `.pdb` of that build. If there are no names, the log says why.
unsafe fn calls(registers: *const Registers, with_names: bool) {
    if BUSY.swap(true, Acquire) {
        return; // another thread, or a crash in here
    }
    unsafe {
        let room = &mut *ROOM.0.get();
        room.registers = *registers;
        // The message to the player must come, whatever happens here.
        let error = guard(|| walk(room, with_names));
        if error != 0 {
            let mut line = [0; 100];
            log(Text::new(&mut line).f(format_args!("* the rest of the calls cannot be read (error 0x{error:08x})")).as_ptr());
        }
    }
    BUSY.store(false, Release);
}

unsafe fn walk(room: &mut Room, with_names: bool) {
    const DEEPEST: u32 = 64;
    let Room { registers, module: info, symbol, path, folder, name, line } = room;
    unsafe {
        let mut names = if with_names { Names::begin(folder) } else { None };
        for i in 0..DEEPEST {
            let place = registers.0[Registers::PLACE];
            if place == 0 && i != 0 {
                break;
            }
            let module = module_of(place, path);
            name[0] = 0;
            if let Some(n) = &names {
                // Behind the first one are the places to return to, which can be past the end of the function.
                let inside = place.wrapping_sub((i != 0) as u64);
                if guard(|| n.add(inside, module, path, info, symbol, line, &mut Text::new(name))) != 0 {
                    log(c"* no names from here on: dbghelp.dll fails".as_ptr());
                    name[0] = 0;
                    names = None;
                }
            }
            let mut text = Text::new(line);
            text.f(format_args!("{i:2}  ")).add(after_last(until_zero(path), b'\\'));
            text.f(format_args!(" + {:#x}", place.wrapping_sub(module as u64)));
            if name[0] != 0 {
                text.add(b"  ").add(until_zero(name));
            }
            log(text.as_ptr());

            let (mut base, mut frame, mut data) = (0, 0, null_mut());
            let function = RtlLookupFunctionEntry(place, &mut base, null_mut());
            if !function.is_null() {
                RtlVirtualUnwind(0, base, place, function, (registers as *mut Registers).cast(), &mut data, &mut frame, null_mut());
            } else if i == 0 {
                // a function without a frame, or a call to nowhere: the place to return to is on top
                let top = registers.0[Registers::STACK];
                registers.0[Registers::PLACE] = (top as *const u64).read_unaligned();
                registers.0[Registers::STACK] = top.wrapping_add(8);
            } else {
                break;
            }
        }
    }
}

/// Scripts, then the program
unsafe fn trace(registers: *const Registers, with_names: bool) {
    unsafe {
        log(c"stack trace:\n".as_ptr());
        guard(|| crate::scripts::engine::say_scripts());
        log(c"\n".as_ptr());
        calls(registers, with_names);
    }
}

/// `gather_info`: tells the log, and writes for the player
unsafe fn tell(what: &Failure, registers: *const Registers, to: &mut Text) {
    unsafe {
        describe(to, what, true);
        log(to.as_ptr());
        say::flush();
        to.len = 0;
        to.add(b"");
        describe(to, what, false);
        if IsDebuggerPresent() == 0 && !asked(b"-no_call_stack_assert") {
            trace(registers, true);
            to.add(b"stack trace:\r\n\r\n");
            say::flush();
            clipboard::copy(bytes(to.as_ptr()));
        }
    }
}

/// A dump of our own, so that no setting of the PC is needed: with `-xr_rs_dump`, and always with the crash
/// probe. It lies beside the logs as `xr_rs_crash_<date>_<time>_<process>.mdmp` and has the stacks of all threads.
unsafe fn dump(at: *const CrashAt, thread: u32) {
    const WRITE: u32 = 0x4000_0000;
    const ALWAYS_NEW: u32 = 2;
    const ORDINARY: u32 = 0x80;
    const WITH_THREADS: u32 = 0x1000;
    type WriteDump = unsafe extern "system-unwind" fn(Handle, u32, Handle, u32, *const DumpOf, *const c_void, *const c_void) -> i32;
    if !asked(b"-xr_rs_dump") && !asked(b"-xr_rs_crash_probe") {
        return;
    }
    unsafe {
        let library = LoadLibraryA(c"dbghelp.dll".as_ptr().cast());
        let write: Option<WriteDump> = if library.is_null() { None } else { function(library, c"MiniDumpWriteDump") };
        let Some(write) = write else {
            log(c"! xr_rs: no dump, dbghelp.dll does not have what is needed".as_ptr());
            return;
        };
        let mut now = [0u16; 8]; // year, month, day of the week, day, hour, minute, second
        GetLocalTime(&mut now);
        let [year, month, _, day, hour, minute, second, _] = now;
        let (mut name, mut path, mut line) = ([0; 100], [0; 520], [0; 600]);
        let name = Text::new(&mut name)
            .f(format_args!("xr_rs_crash_{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}_{}.mdmp", GetCurrentProcessId()))
            .as_ptr();
        beside_logs(name, &mut Text::new(&mut path));
        let path = until_zero(&path);
        let mut text = Text::new(&mut line);

        let file = CreateFileA(path.as_ptr(), WRITE, 0, null(), ALWAYS_NEW, ORDINARY, null_mut());
        if file as isize == -1 {
            let error = GetLastError();
            text.add(b"! xr_rs: no dump, cannot write ").add(path).f(format_args!(" (error {error})"));
            log(text.as_ptr());
            return;
        }
        let crash = DumpOf { thread, at, of_other_process: 0 };
        let (mut done, mut error) = (0, 0);
        let crashed = guard(|| {
            done = write(GetCurrentProcess(), GetCurrentProcessId(), file, WITH_THREADS, &crash, null(), null());
            error = GetLastError();
        });
        CloseHandle(file);
        if done != 0 && crashed == 0 {
            text.add(b"* xr_rs: dump written: ").add(path);
        } else {
            let error = if crashed != 0 { crashed } else { error };
            text.f(format_args!("! xr_rs: the dump is not complete (error 0x{error:08x}): ")).add(path);
        }
        log(text.as_ptr());
    }
}

/// Nobody can be saved any more.
pub(crate) unsafe fn forget_save() {
    (&raw mut SAVE).write(None);
}

fn asked(option: &[u8]) -> bool {
    unsafe { bytes(GetCommandLineA().cast()) }.windows(option.len()).any(|w| w == option)
}

/// The box is in front of the game, and the player waits for it.
unsafe fn show(owner: Handle, text: *const c_char) {
    const MINIMIZED_BY_FORCE: i32 = 11;
    const ERROR_IN_FRONT_OF_ALL: u32 = 0x10 | 0x1000;
    unsafe {
        ShowCursor(1);
        ShowWindow(GetActiveWindow(), MINIMIZED_BY_FORCE);
        MessageBoxA(owner, text.cast(), c"Fatal Error".as_ptr().cast(), ERROR_IN_FRONT_OF_ALL);
    }
}

/// What Windows says to the last error, with its number. Nothing if there was none
unsafe fn last_error(to: &mut Text) {
    const OF_SYSTEM: u32 = 0x1000;
    const AS_IT_IS: u32 = 0x200;
    const USER_LANGUAGE: u32 = 0x400;
    unsafe {
        let error = GetLastError();
        if error == 0 {
            return;
        }
        let mut says = [0; 256];
        FormatMessageA(OF_SYSTEM | AS_IT_IS, null(), error, USER_LANGUAGE, says.as_mut_ptr(), 256, null_mut());
        to.f(format_args!("[error][{:8}] : ", error as i32)).add(until_zero(&says));
    }
}

// ---- a check has failed ----

/// Ends the program: `backend`. `registers`: of the place that failed
unsafe fn failed_at(what: &Failure, registers: *const Registers) -> ! {
    static ONE: GameLock = GameLock::new();
    unsafe {
        if crash_save.get() != 0 {
            if let Some(save) = (&raw const SAVE).read() {
                save();
            }
        }
        core::mem::forget(ONE.hold());
        let mut room = [0; 4096];
        let mut text = Text::new(&mut room);
        tell(what, registers, &mut text);
        text.add(b"\r\nPress OK to abort execution\r\n");
        handler();
        say::flush();
        if IsDebuggerPresent() != 0 {
            DebugBreak();
        }
        show(null_mut(), text.as_ptr());
        TerminateProcess(GetCurrentProcess(), 1);
    }
    std::process::abort()
}

unsafe fn failed_here(what: &Failure) -> ! {
    unsafe {
        let mut here: Registers = zeroed();
        RtlCaptureContext((&raw mut here).cast());
        failed_at(what, &here)
    }
}

/// Something of the game is not as it has to be. Ends the program after it told the log and the player.
#[track_caller]
pub fn failed(expression: &str, description: impl AsRef<[u8]>, arguments: &[&[u8]]) -> ! {
    #[cfg(test)]
    if true {
        panic!("{expression} {} {:?}", String::from_utf8_lossy(description.as_ref()), arguments.iter().map(|one| String::from_utf8_lossy(one)).collect::<Vec<_>>());
    }
    let place = core::panic::Location::caller();
    let text = |text: &[u8]| CString::new(until_zero(text)).unwrap_or_default();
    let (expression, description, file) = (text(expression.as_bytes()), text(description.as_ref()), text(place.file().as_bytes()));
    let arguments: Vec<CString> = arguments.iter().map(|one| text(one)).collect();
    let argument = |i: usize| arguments.get(i).map_or(null(), |one| one.as_ptr());
    let what = Failure {
        expression: if expression.is_empty() { null() } else { expression.as_ptr() },
        description: description.as_ptr(),
        arguments: [argument(0), argument(1)],
        file: file.as_ptr(),
        function: null(),
        line: place.line() as i32,
    };
    unsafe { failed_here(&what) }
}

/// `Debug.fatal`
#[track_caller]
pub fn fatal(why: impl AsRef<[u8]>) -> ! {
    failed("", "fatal error", &[why.as_ref()])
}

/// `CHECK_OR_EXIT`: the game cannot begin, for a reason that the player can do something about.
pub fn leave(why: &[u8]) -> ! {
    say::flush();
    unsafe {
        MessageBoxA(null_mut(), [until_zero(why), b"\0"].concat().as_ptr(), c"Error".as_ptr().cast(), 0x10 | 0x1000);
        TerminateProcess(GetCurrentProcess(), 1);
    }
    std::process::abort()
}

// ---- the program itself has crashed ----

/// A thread that has used up its stack, for the one that tells about it
struct Overflow<'a> {
    at: &'a CrashAt,
    thread: u32,
}

/// `with`: an [`Overflow`], whose thread waits
unsafe extern "system-unwind" fn tell_of_overflow(with: *mut c_void) -> u32 {
    unsafe {
        let Overflow { at, thread } = &*with.cast::<Overflow>();
        unhandled(at, *thread, false);
    }
    0
}

/// `own`: this is the thread that has crashed
unsafe fn unhandled(at: &CrashAt, thread: u32, own: bool) {
    let mut room = [0; 256];
    let mut error = Text::new(&mut room);
    unsafe {
        say::print_at_once();
        last_error(&mut error);
        // Variables of the console and scripts, which may be in the middle of a change
        guard(|| handler());
        trace(at.registers, true);
        if IsDebuggerPresent() == 0 {
            clipboard::copy(bytes(c"stack trace:\r\n\r\n".as_ptr()));
        }
        let mut line = [0; 260];
        if error.len != 0 {
            log(Text::new(&mut line).add(b"\n").c(error.as_ptr()).as_ptr());
        }
        if let Some(crash) = at.crash.as_ref() {
            let what = if crash.code == STACK_OVERFLOW { "stack overflow " } else { "" };
            log(Text::new(&mut line).f(format_args!("{what}at address 0x{:016X}", crash.address as usize)).as_ptr());
        }
        say::flush();
        dump(at, thread);
        say::flush();
        if IsDebuggerPresent() != 0 {
            DebugBreak();
        }
        // A box that belongs to a window waits for the thread of that window, which waits here if it is another one.
        let owner = if own { GetTopWindow(null_mut()) } else { null_mut() };
        show(owner, c"Unhandled exception occured. See log for details".as_ptr());
    }
}

/// `UnhandledFilter`: the program has crashed. Windows ends it afterwards.
///
/// After an overflow there is hardly any stack left, so a thread of its own does the work.
///
/// # Safety
/// `at` is what Windows gives to a filter.
unsafe fn crashed(at: &CrashAt) {
    const STACK: usize = 1 << 20;
    const FOR_EVER: u32 = u32::MAX;
    unsafe {
        let thread = GetCurrentThreadId();
        if at.crash.as_ref().is_some_and(|crash| crash.code == STACK_OVERFLOW) {
            let mut overflow = Overflow { at, thread };
            let teller = CreateThread(null_mut(), STACK, tell_of_overflow, (&raw mut overflow).cast(), 0, null_mut());
            if !teller.is_null() {
                WaitForSingleObject(teller, FOR_EVER);
                return;
            }
        }
        unhandled(at, thread, true);
    }
}

unsafe extern "system-unwind" fn filter(at: *mut c_void) -> i32 {
    const GO_ON_SEARCHING: i32 = 0;
    unsafe { crashed(&*at.cast()) };
    GO_ON_SEARCHING
}

/// A mistake in Rust, right where it happened, with the stack as it is. The hook of [`begin`] ends the program behind it. If a panic
/// went on into C++, a `catch (...)` there could swallow it, and the game would go on with work half done.
fn panicked(text: &str) {
    const PANIC: u32 = 0xE052_5354;
    let line: Vec<u8> = text.bytes().map(|b| if matches!(b, b'\n' | b'\r' | 0) { b' ' } else { b }).take(1000).collect();
    say::say([b"! xr_rs: PANIC in Rust: ", &line[..]].concat());
    say::flush();
    unsafe {
        let mut here: Registers = zeroed();
        RtlCaptureContext((&raw mut here).cast());
        let crash = Crash { code: PANIC, flags: 0, before: null(), address: here.0[Registers::PLACE] as *const c_void, others: [0; 16] };
        crashed(&CrashAt { crash: &crash, registers: &here });
    }
}

// ---- what the C runtime does not like ----

unsafe extern "C-unwind" fn no_memory(size: usize) -> i32 {
    say::say(format!("* [x-ray]: OOM requesting {size} bytes"));
    if crate::game_commands::is_ready() {
        crate::game_commands::tell_memory(true);
    } else {
        say::say(format!("* [x-ray]: process heap[{} K]", memory::in_use(true) / 1024));
        crate::engine_core::texts::say_economy();
    }
    fatal(format!("Out of memory. Memory request: {} K", size / 1024))
}

unsafe extern "C-unwind" fn bad_argument(expression: *const u16, function: *const u16, file: *const u16, line: u32, _reserved: usize) {
    let text = |wide: *const u16, without: &CStr| {
        if wide.is_null() {
            return without.to_owned();
        }
        let length = (0..4095).take_while(|&i| unsafe { *wide.add(i) } != 0).count();
        let narrow: Vec<u8> = unsafe { core::slice::from_raw_parts(wide, length) }.iter().map(|&c| u8::try_from(c).unwrap_or(b'?')).collect();
        CString::new(narrow).unwrap_or_default()
    };
    let (expression, function, file) = (text(expression, c""), text(function, c"invalid_parameter_handler"), text(file, c""));
    let what = Failure {
        expression: expression.as_ptr(),
        description: c"invalid parameter".as_ptr(),
        arguments: [null(); 2],
        file: file.as_ptr(),
        function: function.as_ptr(),
        line: line as i32,
    };
    unsafe { failed_here(&what) }
}

unsafe extern "C-unwind" fn no_function() {
    failed("", "pure virtual function call", &[])
}

const INTERRUPT: i32 = 2;
const ILLEGAL: i32 = 4;
const OLD_ABORT: i32 = 6;
const FLOAT: i32 = 8;
const TERMINATE: i32 = 15;
const ABORT: i32 = 22;

unsafe extern "C-unwind" fn on_signal(which: i32) {
    let why = match which {
        ILLEGAL => "illegal instruction",
        FLOAT => "floating point error",
        TERMINATE => "termination with exit code 3",
        _ => "application is aborting",
    };
    failed("", why, &[])
}

/// Each thread of the engine calls this before it does anything.
pub fn begin_thread() {
    // What the filter has to work with after a stack overflow, until it has started a thread for the rest
    let mut left_after_overflow = 64 * 1024;
    unsafe {
        SetThreadStackGuarantee(&mut left_after_overflow);
        _set_abort_behavior(0, 1 | 2); // no message and no report
        for which in [ABORT, OLD_ABORT, FLOAT, ILLEGAL, TERMINATE] {
            signal(which, Some(on_signal));
        }
        signal(INTERRUPT, None);
        _set_invalid_parameter_handler(bad_argument);
        _set_new_mode(1);
        _set_new_handler(no_memory);
        _set_purecall_handler(no_function);
    }
}

/// `xrDebug::_initialize`
pub fn begin() {
    begin_thread();
    unsafe { SetUnhandledExceptionFilter(filter) };
}

/// Has every panic end the game where it happens. The unwinding that only leaves a piece of work after the game threw
/// (`stop.rs`) does not come through here. Tests do not call this, so for them a panic stays what it is.
pub fn end_with_panics() {
    std::panic::set_hook(Box::new(|info| {
        panicked(&info.to_string());
        std::process::abort();
    }));
}

variables_for_cpp! {
    /// `VERIFY` says nothing.
    "?ignore_verify@@3_NA" IGNORES_CHECKS: bool = true;
}

for_cpp! {
    "?backend@xrDebug@@QEAAXPEBD0000H0@Z" fn backend(
        _me: *const Debug,
        expression: *const c_char,
        description: *const c_char,
        first: *const c_char,
        second: *const c_char,
        file: *const c_char,
        line: i32,
        function: *const c_char,
    ) {
        failed_here(&Failure { expression, description, arguments: [first, second], file, function, line })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_that_does_not_fit() {
        let mut room = [7; 6];
        let mut text = Text::new(&mut room);
        text.add(b"ab").f(format_args!("{}", 123456)).add(b"c");
        assert_eq!(until_zero(text.room), b"ab123");
        Text::new(&mut []).add(b"a");
    }

    #[test]
    fn description_of_several_lines() {
        let mut room = [0; 400];
        let mut text = Text::new(&mut room);
        let (description, file) = (c"a\nb".as_ptr(), c"f.cpp".as_ptr());
        let what = Failure { expression: null(), description, arguments: [null(); 2], file, function: null(), line: 5 };
        unsafe { describe(&mut text, &what, false) };
        assert_eq!(until_zero(text.room), b"Expression    : <no expression>\r\nFunction      : (null)\r\nFile          : f.cpp\r\nLine          : 5\r\n\r\na\nb\r\n\r\n");
    }
}

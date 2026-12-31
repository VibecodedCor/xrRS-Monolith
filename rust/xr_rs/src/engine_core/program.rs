//! `xrCore`: what begins before all else and ends after it, and what the game was started with

use super::crt::{GetComputerNameA, GetUserNameA};
use super::say::{local_time, say, LOG};
use super::{clocks, configs, files, memory, texts, threads};
use crate::core_math::{processor, start};
use crate::file_system::system::{self, FileSystem};
use crate::file_system::{open::windows as disk, writer::FileWriter};
use crate::windows_api::{GetModuleFileNameA, GetModuleHandleA};
use crate::{core_code, crash};
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::Ordering::Relaxed;
use std::ffi::CString;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

/// `xrCore`
#[repr(C)]
pub struct Core {
    name: [u8; 64],
    /// The folder of the program, with a slash at its end
    folder: [u8; 520],
    pub(crate) user: [u8; 64],
    computer: [u8; 64],
    /// The command line, with `commandline.txt` behind it
    pub line: *mut c_char,
    /// `ECoreParams`
    options: u64,
    pub frame: u32,
    is_first_of_april: bool,
}
const _: () = assert!(size_of::<Core>() == 736);

variables_for_cpp! {
    "?Core@@3VxrCore@@A" CORE: Core =
        Core { name: [0; 64], folder: [0; 520], user: [0; 64], computer: [0; 64], line: null_mut(), options: 0, frame: 0, is_first_of_april: false };
    "?Fidentity@@3U?$_matrix@M@@A" IDENTITY: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    /// `CRandom`
    "?Random@@3VCRandom@@A" RANDOM: i32 = 1;
}

/// The name of who plays, as Windows has it
pub fn user() -> &'static [u8] {
    // SAFETY: it is written before the game starts.
    text_of(unsafe { &(*(&raw const CORE)).user })
}

/// The game's own generator of random numbers
pub fn random() -> &'static crate::math::random::Shared {
    // SAFETY: it is one number, which everybody draws from through here.
    unsafe { &*(&raw const RANDOM).cast() }
}

/// When this program was linked, as the compiler writes a date: `Dec 31 2026`. It is in the header of the program's file.
fn build_date() -> &'static CStr {
    static DATE: OnceLock<CString> = OnceLock::new();
    DATE.get_or_init(|| {
        // SAFETY: Windows has read the header from there.
        let seconds = unsafe {
            let file = GetModuleHandleA(null()).cast::<u8>();
            let header = file.add(0x3c).cast::<u32>().read() as usize;
            file.add(header + 8).cast::<u32>().read()
        };
        CString::new(crate::program::date_of(seconds / 86400)).unwrap_or_default()
    })
}

/// The name of the player in Windows
pub fn user_name() -> *const c_char {
    // SAFETY: it stays, and only the start of the program changes it.
    unsafe { (&raw const CORE.user).cast() }
}

impl Core {
    /// The names of the player and the computer are not shown, for Asian versions of Windows.
    pub(crate) fn hide_names(&mut self) {
        self.user[..7].copy_from_slice(b"Player\0");
        self.computer[..9].copy_from_slice(b"Computer\0");
    }
}

const NAME: &CStr = c"Modded Exes MT";

fn text_of(room: &[u8]) -> &[u8] {
    room.split(|&c| c == 0).next().unwrap_or_default()
}

fn folder_of_program() -> Vec<u8> {
    let mut path = [0; 520];
    // SAFETY: there is room.
    let length = unsafe { GetModuleFileNameA(null_mut(), path.as_mut_ptr(), 519) } as usize;
    let path = &path[..length];
    path[..path.iter().rposition(|&c| c == b'\\' || c == b'/').map_or(0, |at| at + 1)].to_vec()
}

fn put(text: &[u8], to: &mut [u8]) {
    let length = text.len().min(to.len() - 1);
    to[..length].copy_from_slice(&text[..length]);
}

// ---- the file of the log ----

/// Locked only while something is written, by the thread that prints. If the game crashes in there, the same thread comes again and
/// leaves the file alone.
static LOG_FILE: Mutex<Option<FileWriter>> = Mutex::new(None);

unsafe extern "C-unwind" fn write_log(bytes: *const u8, length: u32) {
    if let Ok(mut file) = LOG_FILE.try_lock() {
        if let Some(file) = &mut *file {
            // SAFETY: the log gives a line. Nobody could be told that the disk is full.
            let _ = file.write(unsafe { core::slice::from_raw_parts(bytes, length as usize) });
        }
    }
}

unsafe extern "C-unwind" fn flush_log() {
    if let Ok(mut file) = LOG_FILE.try_lock() {
        if let Some(file) = &mut *file {
            let _ = file.flush();
        }
    }
}

/// The log of the last time is kept beside the new one.
fn open_log(files: &FileSystem, program: &[u8], user: &[u8]) {
    let name = [program, b"_", user].concat();
    let (log, before) = ([&name[..], b".log"].concat(), [&name[..], b".bkp"].concat());
    let c = |text: &[u8]| std::ffi::CString::new(text).unwrap_or_default();
    files.rename(&c(&log), &c(&before), true);
    let path = files.path_if_there(b"$logs$", &log).unwrap_or(log).to_ascii_lowercase();
    match disk::create_writer(&c(&path), false) {
        Ok(file) => *LOG_FILE.lock().unwrap_or_else(PoisonError::into_inner) = Some(file),
        Err(_) => say([b"!Can't write file: '", &path[..], b"'."].concat()),
    }
    LOG.open(core_code::log::File { write: write_log, flush: flush_log });
}

fn close_log() {
    LOG.close(true);
    if let Some(file) = LOG_FILE.lock().unwrap_or_else(PoisonError::into_inner).take() {
        let _ = disk::close_writer(file);
    }
}

// ---- what each part of the game says at the end ----

type Report = unsafe extern "C-unwind" fn();
static REPORTS: Mutex<Vec<Report>> = Mutex::new(Vec::new());

/// `CLocatorAPI::_initialize`
fn begin_files(options: impl Fn(&str) -> bool, folder: &[u8], ltx: Option<&[u8]>, line: &[u8]) {
    const BUILD_COPY: u32 = 1 << 1;
    const READY: u32 = 1 << 2;
    const EBUILD_COPY: u32 = 1 << 3;
    const SCAN_PROGRAM: u32 = 1 << 7;
    let me = files::begin();
    let Some(list) = system::of_the_game() else { return };
    let began = Instant::now();
    say("Initializing File System...");
    let before = memory::in_use(true);
    let mut flags = SCAN_PROGRAM;
    if options("build") {
        flags |= BUILD_COPY;
    }
    if options("ebuild") {
        flags |= BUILD_COPY | EBUILD_COPY;
    }
    me.flags.store(flags, Relaxed);
    list.append_folder(b"$app_root$", Some(folder), None, false);
    if !list.start(ltx, folder) {
        crash::leave(&[b"Cannot find fsltx file: \"", ltx.unwrap_or(b"fsgame.ltx"), b"\"\nCheck your working directory"].concat());
    }
    if list.folder(b"$app_data_root$").is_none() {
        crash::failed("path_exist(\"$app_data_root$\")", "assertion failed", &[]);
    }
    say("File System Ready...");
    let (files, archives) = list.counts();
    let used = match (before, memory::in_use(true)) {
        (0, _) | (_, 0) => "memory used unavailable".into(),
        (before, now) => format!("{}Kb memory used", (now as i64 - before as i64) / 1024),
    };
    say(format!("FS: {files} files cached {archives} archives, {used}."));
    me.flags.fetch_or(READY, Relaxed);
    say(format!("Init FileSystem {:.6} sec", began.elapsed().as_secs_f32()));

    if options("overlaypath") {
        // The whole of what the game writes goes to another folder.
        const OPTION: &[u8] = b"-overlaypath ";
        let at = line.windows(OPTION.len()).position(|part| part == OPTION);
        let root = at.map(|at| &line[at + OPTION.len()..]).unwrap_or_default().split(|&c| c == b' ').next().unwrap_or_default();
        for name in [&b"$logs$"[..], b"$app_data_root$"] {
            if let Some(folder) = list.folder(name) {
                // SAFETY: a folder stays.
                unsafe {
                    list.set_folder_root(folder, root);
                    if name == b"$app_data_root$" {
                        list.rescan((*folder).path(), (*folder).recurses());
                    }
                }
            }
        }
    }
}

/// Whoever is signed in, or else the computer
pub(crate) fn name_of_player() -> &'static [u8] {
    // SAFETY: they are written once, before anything else is done.
    let core = unsafe { &*&raw const CORE };
    let user = text_of(&core.user);
    if user.is_empty() { text_of(&core.computer) } else { user }
}

pub(crate) fn begin(name: &[u8], ltx: Option<&[u8]>) {
    let started = start::read_command_line();
    let folder = folder_of_program();
    // SAFETY: the program has one thread yet, and this is the first thing it does.
    let user = unsafe {
        let core = &mut *&raw mut CORE;
        put(name, &mut core.name);
        put(&folder, &mut core.folder);
        core.options = started.options;
        core.line = memory::text(started.line.to_bytes());
        GetUserNameA(core.user.as_mut_ptr(), &mut 64);
        GetComputerNameA(core.computer.as_mut_ptr(), &mut 64);
        let [_, month, _, day, ..] = local_time();
        core.is_first_of_april = (month, day) == (4, 1);
        text_of(&core.user).to_vec()
    };
    let is_given = start::is_given;
    clocks::begin();
    texts::begin();
    configs::begin();
    threads::spawn(c"X-Ray Log Thread", 0, || LOG.run());
    crash::end_with_panics();
    clocks::describe_processor();
    threads::begin_thread();

    if started.has_file {
        say("Found commandline file!");
    }
    // Before the file system and the game start their workers. It also holds for the log's thread, which there already is.
    if is_given("cpu_affinity") {
        say("* CPU affinity: automatic selection enabled by -cpu_affinity");
        processor::choose_cores();
    }
    begin_files(is_given, &folder, ltx, started.line.to_bytes());
    if let (false, Some(list)) = (is_given("nolog"), system::of_the_game()) {
        open_log(list, name, &user);
    }

    let date = build_date().to_str().unwrap_or("");
    let id = crate::program::build_id(date);
    say(format!("'xrCore' build {id}, {date}\n"));
    let version = crate::scripts::configs::build_number(date.as_bytes());
    say(format!("{} version {}.{:02}.{:02}\n", NAME.to_str().unwrap_or(""), version / 10000, version / 100 % 100, version % 100));
    let [year, month, _, day, hour, minute, second, thousandth] = local_time();
    say(format!("Game started: {day:02}.{month:02}.{year:04} {hour:02}:{minute:02}:{second:02}.{thousandth:03}\n"));
}

for_cpp! {
    /// Is called while the log still takes texts.
    "?xr_rs_add_exit_report@@YAXP6AXXZ@Z" fn add_exit_report(report: Report) { REPORTS.lock().unwrap_or_else(PoisonError::into_inner).push(report) }
    "?get_modded_exes_name@@YAPEBDXZ" fn modded_exes_name() -> *const c_char { NAME.as_ptr() }
    "?get_modded_exes_date@@YAPEBDXZ" fn modded_exes_date() -> *const c_char { build_date().as_ptr() }
}
pub(crate) unsafe fn core_destroy(me: *mut Core) {
    say("* xr_rs: totals for this run");
    let reports = core::mem::take(&mut *REPORTS.lock().unwrap_or_else(PoisonError::into_inner));
    reports.iter().for_each(|report| report());
    close_log();
    files::end();
    memory::free(core::mem::replace(&mut (*me).line, null_mut()).cast());
    texts::end();
}


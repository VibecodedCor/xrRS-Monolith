//! The game's console, and its C interface, which `src/xrEngine/xr_rs_console.h` declares: the commands, the line that is
//! typed with what keys do to it, and the last lines of the log. Port of `XR_IOConsole.cpp`, `XR_IOConsole_callback.cpp`
//! and `XR_IOConsole_control.cpp`. Texts end with a zero byte.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
#![allow(clippy::missing_safety_doc)]

use super::console::{self, Lately, Move, Tell};
use super::console_view::Log;
use super::settings::{self, Command, say};
use super::values::{STATUS, Value};
use crate::typing::KEYBOARD;
use core::ffi::{c_char, CStr};
use core::ptr;
use crate::engine_core::say::LOG;
use crate::core_code::stream::Reader;
use crate::file_system::game;
use crate::game_settings::g_console_sensitive;
use crate::line_edit::{Line, Mode, Press};
use std::ops::DerefMut;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Mutex, PoisonError};

/// One of the console's commands
struct Entry {
    command: &'static Command,
    lately: Lately,
}

struct Rules(console::Console<Entry>);

/// How many characters can be typed, with the 0 at the end
const ROOM: u32 = 1024;
/// How many typed lines it keeps
const HISTORY: usize = 64;

/// None of its parts stays locked while a command runs: that may use the console.
pub struct Console {
    rules: Mutex<Rules>,
    /// What is typed
    line: Mutex<Line>,
    /// Lines come from every thread, so the log has a lock of its own.
    log: Mutex<Log>,
    has_history: AtomicBool,
}

/// The game has one.
static CONSOLE: AtomicPtr<Console> = AtomicPtr::new(ptr::null_mut());

pub(super) fn the_console() -> Option<&'static Console> {
    // SAFETY: C++ makes it before it uses commands, and frees it at the end of the game.
    unsafe { CONSOLE.load(Ordering::Acquire).as_ref() }
}

unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    CStr::from_ptr(s).to_bytes()
}

// ---- commands, history and suggestions ----

fn open<T>(part: &Mutex<T>) -> impl DerefMut<Target = T> + '_ {
    part.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Console {
    fn rules(&self) -> impl DerefMut<Target = Rules> + '_ {
        open(&self.rules)
    }
    fn line(&self) -> impl DerefMut<Target = Line> + '_ {
        open(&self.line)
    }
    fn log(&self) -> impl DerefMut<Target = Log> + '_ {
        open(&self.log)
    }
}

/// The console is there from now on, without commands. Lines of the log go to it too.
pub(super) fn begin() {
    let mut line = Line::new(KEYBOARD);
    line.begin(ROOM, Mode::Text);
    for (number, (key, with, _)) in KEYS.iter().enumerate() {
        line.give_call(*key, *with, number as u32);
    }
    let console = Box::into_raw(Box::new(Console {
        rules: Mutex::new(Rules(console::Console::new(HISTORY))),
        line: Mutex::new(line),
        log: Mutex::default(),
        has_history: AtomicBool::new(false),
    }));
    CONSOLE.store(console, Ordering::Release);
    LOG.listen(log_line);
}
/// It is gone, with its commands.
/// # Safety
/// Nobody uses it any more.
pub(super) unsafe fn end() {
    LOG.no_longer_listen(log_line);
    let console = CONSOLE.swap(ptr::null_mut(), Ordering::AcqRel);
    if !console.is_null() {
        drop(Box::from_raw(console));
    }
}

/// Each takes the place of one that had its name.
pub fn add(commands: impl IntoIterator<Item = &'static Command>) {
    let Some(console) = the_console() else { return };
    let list = &mut console.rules().0.commands;
    for command in commands {
        list.add(command.name.to_bytes(), Entry { command, lately: Lately::default() });
    }
}

/// The commands of the renderer
#[no_mangle]
pub extern "C" fn xr_rs_render_settings() {
    use crate::graphics::{commands, settings};
    add(settings::COMMANDS.iter().chain(commands::COMMANDS));
}

/// No command is there any more.
pub(super) fn clear() {
    if let Some(c) = the_console() {
        c.rules().0.commands.clear();
    }
}

fn find(c: &Console, name: &[u8]) -> Option<&'static Command> {
    c.rules().0.commands.find(name).map(|e| e.command)
}

/// The command that has this name
pub fn command(name: &[u8]) -> Option<&'static Command> {
    find(the_console()?, name)
}

/// All commands in the order of their names
pub fn all() -> Vec<&'static Command> {
    the_console().map_or(vec![], |c| c.rules().0.commands.all().map(|(_, e)| e.command).collect())
}

/// Its value as it is told, saved and asked for
pub fn status(command: &'static Command) -> Vec<u8> {
    let mut text = command.tell(Tell::Value);
    text.truncate(STATUS - 1);
    if let Some(told) = command.told {
        told();
    }
    text
}

/// The value that a command is. 0: there is no such command, 1: it has none, 2: it has one.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_console_find(name: *const c_char, value: &mut Value) -> u32 {
    let Some(command) = command(text(name)) else { return 0 };
    let Some(has) = Value::shown(command) else { return 1 };
    *value = has;
    2
}

/// Runs a line as if it was typed, but does not remember it.
pub fn execute(line: impl AsRef<[u8]>) {
    if let Some(console) = the_console() {
        run(console, line.as_ref(), false);
    }
}

/// False: there is nothing in the line.
fn run(c: &Console, typed: &[u8], by_player: bool) -> bool {
    let line = c.rules().0.line(typed, by_player);
    let Some((line, is_new)) = line else { return false };
    if is_new {
        say([b"@ ", &line[..]].concat());
        save_history(c);
    }
    let (name, args) = console::split_line(&line);
    let Some(command) = find(c, name) else {
        say([b"! Unknown command: ", name].concat());
        return true;
    };
    if args.is_empty() && !command.alone {
        say([b"- ", name, b" ", &status(command)].concat());
        return true;
    }
    let args = if command.as_typed { args.to_vec() } else { args.to_ascii_lowercase() };
    if by_player && !command.alone {
        if let Some(entry) = c.rules().0.commands.find_mut(name) {
            entry.lately.add(&args);
        }
    }
    command.run.unwrap_or(Command::set)(command, &args);
    true
}

/// The player's own line: it is remembered, and there is room for the next one.
fn run_typed(c: &Console, line: &[u8]) {
    if run(c, line, true) {
        c.log().to_newest();
        c.line().clear();
    }
}

/// Reads the lines of `console_history.txt`, as many as there is room for.
fn load_history(c: &Console) {
    let files = game::files();
    let Some(file) = files.open(&files.path_in(c"$app_data_root$", b"console_history.txt")) else { return };
    let Ok(mut file) = Reader::new(&file) else { return };
    let history = &mut c.rules().0.history;
    // An empty line only asks for room.
    let mut room = history.load(b"");
    while room && !file.eof() {
        // C++ had a line of 1024 characters, and so has the console.
        let line = file.any_string();
        room = history.load(&line[..line.len().min(1023)]);
    }
}

/// To the same file, next to the log and the settings
fn save_history(c: &Console) {
    let all = c.rules().0.history.text();
    let path = game::files().path_in(c"$app_data_root$", b"console_history.txt");
    if std::fs::write(String::from_utf8_lossy(&path).as_ref(), all).is_err() {
        say("! Cannot write console_history.txt");
    }
}
pub(super) fn save() {
    if let Some(c) = the_console() {
        save_history(c);
    }
}

/// The suggestions for the typed line. `is_open` false: the console is closed, and there are none.
fn suggest(c: &Console, is_open: bool) {
    let typed = is_open.then(|| c.line().text().to_owned());
    let (command, two_spaces, lately) = {
        let c = &mut c.rules().0;
        let Some((entry, two_spaces)) = c.tips.update(typed.as_ref().map(|t| t.to_bytes()), &c.commands) else { return };
        (entry.command, two_spaces, entry.lately.all().map(<[u8]>::to_vec).collect())
    };
    // it may ask the game, which may write to the log
    let all = command.suggest(two_spaces, lately);
    c.rules().0.tips.values(all.iter().map(|t| &t[..]));
}

/// The player sees it from now on. Before the first time it reads what was typed in earlier games.
pub(super) fn opens(c: &Console) {
    if !c.has_history.swap(true, Ordering::Relaxed) {
        load_history(c);
    }
    c.line().clear();
    c.log().to_newest();
    c.rules().0.history.choose_none();
    c.rules().0.tips.unmark();
    suggest(c, true);
}

pub(super) fn closes(c: &Console) {
    c.rules().0.tips.unmark();
    suggest(c, false);
}

// ---- keys ----

/// What a key does in the console
#[derive(Clone, Copy)]
enum Act {
    LogUp,
    LogDown,
    LogNewest,
    /// The next command that begins like what is typed, or the one before
    Complete { back: bool },
    /// Tab with Alt goes to another program.
    Nothing,
    /// A suggestion up or down, or a line of the history if none are shown
    Up,
    Down,
    History { older: bool },
    Tips(Move),
    Enter,
    /// The suggestions go first
    Escape,
    Close,
    Picture,
}

/// `key_state`
const SHIFT: u32 = 1 | 2;
const CTRL: u32 = 4 | 8;
const ALT: u32 = 16 | 32;
/// The numbers on the right move the cursor
const NUMBERS: u32 = 128;

/// `DIK_...`, with which of the keys above, and what it does. The last one that fits counts.
#[rustfmt::skip]
const KEYS: [(u32, u32, Act); 28] = [
    (0xc9, 0, Act::LogUp), // Page Up
    (0xd1, 0, Act::LogDown), // Page Down
    (0xc9, CTRL, Act::LogNewest),
    (0xd1, CTRL, Act::LogNewest),
    (0x0f, 0, Act::Complete { back: false }), // Tab
    (0x0f, SHIFT, Act::Complete { back: true }),
    (0x0f, ALT, Act::Nothing),
    (0xc8, 0, Act::Up),
    (0xd0, 0, Act::Down),
    (0xc8, CTRL, Act::History { older: true }),
    (0xd0, CTRL, Act::History { older: false }),
    (0xc7, ALT, Act::Tips(Move::First)), // Home
    (0xcf, ALT, Act::Tips(Move::Last)), // End
    (0xc9, ALT, Act::Tips(Move::PageUp)),
    (0xd1, ALT, Act::Tips(Move::PageDown)),
    (0x1c, 0, Act::Enter),
    (0x9c, 0, Act::Enter),
    (0x01, 0, Act::Escape),
    (0x29, 0, Act::Close), // the key that opens it
    (0x58, 0, Act::Picture), // F12
    (0x49, NUMBERS, Act::LogUp), // 9 and 3, which are Page Up and Page Down
    (0x51, NUMBERS, Act::LogDown),
    (0x49, NUMBERS | CTRL, Act::LogNewest),
    (0x51, NUMBERS | CTRL, Act::LogNewest),
    (0x47, NUMBERS | ALT, Act::Tips(Move::First)), // 7 and 1, which are Home and End
    (0x4f, NUMBERS | ALT, Act::Tips(Move::Last)),
    (0x49, NUMBERS | ALT, Act::Tips(Move::PageUp)),
    (0x51, NUMBERS | ALT, Act::Tips(Move::PageDown)),
];

/// The line becomes this. False: it stays, because there is nothing.
fn becomes(c: &Console, line: Option<Vec<u8>>, frame: u32) -> bool {
    let Some(line) = line else { return false };
    c.line().set(&line, frame);
    true
}

fn choose(c: &Console, older: bool, frame: u32) -> bool {
    let line = c.rules().0.choose(older);
    becomes(c, line, frame)
}

fn act(c: &Console, what: Act, frame: u32) {
    let typed = || c.line().text().to_bytes().to_vec();
    // Up and down go through the history after it was begun, or if there are no suggestions.
    let in_history = || {
        let has_text = !typed().is_empty();
        let rules = &c.rules().0;
        rules.history.chosen() != -1 || !has_text || rules.tips.list.is_empty()
    };
    match what {
        Act::LogUp => c.log().page_up(),
        Act::LogDown => c.log().go(-1),
        Act::LogNewest => c.log().to_newest(),
        Act::Complete { back } => {
            let typed = typed();
            let line = {
                let commands = &c.rules().0.commands;
                if back { commands.previous(&typed) } else { commands.next(&typed) }
            };
            becomes(c, line, frame);
        }
        Act::Nothing => {}
        Act::Up if in_history() => {
            choose(c, true, frame);
        }
        Act::Up => c.rules().0.tips.go(Move::Previous),
        Act::Down if in_history() => {
            if !choose(c, false, frame) {
                c.line().set(b"", frame);
            }
        }
        Act::Down => c.rules().0.tips.go(Move::Next),
        Act::History { older } => {
            choose(c, older, frame);
        }
        Act::Tips(to) => c.rules().0.tips.go(to),
        Act::Enter => {
            let line = c.rules().0.tips.take();
            if !becomes(c, line, frame) {
                run_typed(c, &typed());
            }
        }
        Act::Escape => {
            let has_marked = {
                let tips = &mut c.rules().0.tips;
                let marked = tips.marked().is_some();
                tips.hidden |= marked;
                marked
            };
            if !has_marked {
                settings::hide();
            }
        }
        Act::Close => settings::hide(),
        Act::Picture => {
            // SAFETY: the player types while there is a picture.
            unsafe { crate::engine_device::card::screenshot_now() };
        }
    }
}

pub(super) fn press(c: &Console, key: i32, frame: u32) {
    let press = c.line().press_key(key);
    match press {
        Press::NoKey => return,
        Press::Nothing => {}
        Press::Call(number) => act(c, KEYS[number as usize].2, frame),
    }
    c.line().key_done(key, frame);
}

/// A key is held down, and does the same again after a while.
pub(super) fn hold(c: &Console, key: i32, frame: u32) {
    let repeat_time = {
        let mut line = c.line();
        if !line.hold(key, frame, g_console_sensitive.get()) {
            return;
        }
        line.begin_again()
    };
    press(c, key, frame);
    c.line().end_again(repeat_time);
}

pub(super) fn release(c: &Console, frame: u32) {
    c.line().release(frame);
}

pub(super) fn wheel(c: &Console, up: bool) {
    c.log().go(if up { 3 } else { -3 });
}

/// While it is open. `now`: in milliseconds
pub(super) fn frame(c: &Console, now: u32, frame: u32) {
    c.line().go_on(now, frame, g_console_sensitive.get());
    if frame % 10 == 0 {
        suggest(c, true);
    }
}

// ---- the log ----

/// From any thread
unsafe extern "C-unwind" fn log_line(line: *const c_char) {
    if let Some(c) = the_console() {
        c.log().add(text(line));
    }
}

/// `clear_log`
pub fn clear_log() {
    if let Some(c) = the_console() {
        c.log().clear();
    }
}

/// What of it is to be drawn
pub(super) fn view<T>(c: &Console, look: impl FnOnce(&Line, &super::console::Tips, &mut Log) -> T) -> T {
    look(&c.line(), &c.rules().0.tips, &mut c.log())
}

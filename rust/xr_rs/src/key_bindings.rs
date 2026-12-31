//! Which key does what: the actions of the game, the keys, which key does which action or console command, and the
//! console commands that change it. Port of `src/xrGame/xr_level_controller.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use core::ffi::{CStr, c_char};
use core::sync::atomic::{AtomicPtr, Ordering};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::{LazyLock, OnceLock, RwLock};

use crate::configs;
use crate::core_code::text;
use crate::engine_commands::path;
use crate::input::owner::xr_rs_input_key_name;
use crate::text_and_console::{console_ffi, settings, string_table};

/// `_action`
#[repr(C)]
#[derive(Debug)]
pub struct Action {
    name: *const c_char,
    /// `EGameActions`, and the place in the list
    id: u32,
    /// Is it there only in a game for one player?
    is_single: bool,
}

/// `_keyboard`
#[repr(C)]
#[derive(Debug)]
pub struct Key {
    name: *const c_char,
    /// The number of the key for DirectInput, or a made-up one
    number: i32,
    /// What the keyboard of the player calls it, empty until a key is bound for the first time
    local: AtomicPtr<c_char>,
}

// The names stay as long as the game.
unsafe impl Sync for Action {}
unsafe impl Send for Action {}
unsafe impl Sync for Key {}
unsafe impl Send for Key {}

const fn always(name: &'static CStr) -> (&'static CStr, bool) {
    (name, false)
}

const fn single(name: &'static CStr) -> (&'static CStr, bool) {
    (name, true)
}

/// In the order of `EGameActions`
#[rustfmt::skip]
const ACTION_NAMES: [(&CStr, bool); COUNT] = [
    always(c"left"), always(c"right"), always(c"up"), always(c"down"), always(c"jump"), always(c"crouch"), always(c"accel"),
    always(c"sprint_toggle"), always(c"forward"), always(c"back"), always(c"lstrafe"), always(c"rstrafe"), always(c"llookout"),
    always(c"rlookout"), always(c"cam_1"), always(c"cam_2"), always(c"cam_3"), always(c"cam_zoom_in"), always(c"cam_zoom_out"),
    always(c"torch"), always(c"night_vision"), single(c"show_detector"), always(c"wpn_1"), always(c"wpn_2"), always(c"wpn_3"),
    always(c"wpn_4"), always(c"wpn_5"), always(c"wpn_6"), always(c"artefact"), always(c"wpn_next"), always(c"wpn_fire"),
    always(c"wpn_zoom"), always(c"wpn_zoom_inc"), always(c"wpn_zoom_dec"), always(c"wpn_reload"), always(c"wpn_func"),
    always(c"wpn_firemode_prev"), always(c"wpn_firemode_next"), always(c"pause"), always(c"drop"), always(c"use"),
    always(c"scores"), always(c"chat"), always(c"chat_team"), always(c"screenshot"), always(c"quit"), always(c"console"),
    always(c"inventory"), always(c"buy_menu"), always(c"skin_menu"), always(c"team_menu"), single(c"active_jobs"),
    always(c"vote_begin"), always(c"show_admin_menu"), always(c"vote"), always(c"vote_yes"), always(c"vote_no"),
    always(c"next_slot"), always(c"prev_slot"), always(c"speech_menu_0"), always(c"speech_menu_1"), always(c"quick_use_1"),
    always(c"quick_use_2"), always(c"quick_use_3"), always(c"quick_use_4"), single(c"quick_save"), single(c"quick_load"),
    single(c"custom1"), single(c"custom2"), single(c"custom3"), single(c"custom4"), single(c"custom5"), single(c"custom6"),
    single(c"custom7"), single(c"custom8"), single(c"custom9"), single(c"custom10"), single(c"custom11"), single(c"custom12"),
    single(c"custom13"), single(c"custom14"), single(c"custom15"), single(c"custom16"), single(c"custom17"), single(c"custom18"),
    single(c"custom19"), single(c"custom20"), single(c"custom21"), single(c"custom22"), single(c"custom23"), single(c"custom24"),
    single(c"custom25"), always(c"safemode"), always(c"freelook"), single(c"cam_autoaim"), always(c"editor"),
];

#[rustfmt::skip]
const KEY_NAMES: &[(&CStr, i32)] = &[
    (c"kESCAPE", 0x01), (c"k1", 0x02), (c"k2", 0x03), (c"k3", 0x04), (c"k4", 0x05), (c"k5", 0x06), (c"k6", 0x07), (c"k7", 0x08),
    (c"k8", 0x09), (c"k9", 0x0a), (c"k0", 0x0b), (c"kMINUS", 0x0c), (c"kEQUALS", 0x0d), (c"kBACK", 0x0e), (c"kTAB", 0x0f),
    (c"kQ", 0x10), (c"kW", 0x11), (c"kE", 0x12), (c"kR", 0x13), (c"kT", 0x14), (c"kY", 0x15), (c"kU", 0x16), (c"kI", 0x17),
    (c"kO", 0x18), (c"kP", 0x19), (c"kLBRACKET", 0x1a), (c"kRBRACKET", 0x1b), (c"kRETURN", 0x1c), (c"kLCONTROL", 0x1d),
    (c"kA", 0x1e), (c"kS", 0x1f), (c"kD", 0x20), (c"kF", 0x21), (c"kG", 0x22), (c"kH", 0x23), (c"kJ", 0x24), (c"kK", 0x25),
    (c"kL", 0x26), (c"kSEMICOLON", 0x27), (c"kAPOSTROPHE", 0x28), (c"kGRAVE", 0x29), (c"kLSHIFT", 0x2a), (c"kBACKSLASH", 0x2b),
    (c"kZ", 0x2c), (c"kX", 0x2d), (c"kC", 0x2e), (c"kV", 0x2f), (c"kB", 0x30), (c"kN", 0x31), (c"kM", 0x32), (c"kCOMMA", 0x33),
    (c"kPERIOD", 0x34), (c"kSLASH", 0x35), (c"kRSHIFT", 0x36), (c"kMULTIPLY", 0x37), (c"kLMENU", 0x38), (c"kSPACE", 0x39),
    (c"kCAPITAL", 0x3a), (c"kF1", 0x3b), (c"kF2", 0x3c), (c"kF3", 0x3d), (c"kF4", 0x3e), (c"kF5", 0x3f), (c"kF6", 0x40),
    (c"kF7", 0x41), (c"kF8", 0x42), (c"kF9", 0x43), (c"kF10", 0x44), (c"kNUMLOCK", 0x45), (c"kSCROLL", 0x46),
    (c"kNUMPAD7", 0x47), (c"kNUMPAD8", 0x48), (c"kNUMPAD9", 0x49), (c"kSUBTRACT", 0x4a), (c"kNUMPAD4", 0x4b),
    (c"kNUMPAD5", 0x4c), (c"kNUMPAD6", 0x4d), (c"kADD", 0x4e), (c"kNUMPAD1", 0x4f), (c"kNUMPAD2", 0x50), (c"kNUMPAD3", 0x51),
    (c"kNUMPAD0", 0x52), (c"kDECIMAL", 0x53), (c"kF11", 0x57), (c"kF12", 0x58), (c"kF13", 0x64), (c"kF14", 0x65),
    (c"kF15", 0x66), (c"kKANA", 0x70), (c"kCONVERT", 0x79), (c"kNOCONVERT", 0x7b), (c"kYEN", 0x7d), (c"kNUMPADEQUALS", 0x8d),
    (c"kCIRCUMFLEX", 0x90), (c"kAT", 0x91), (c"kCOLON", 0x92), (c"kUNDERLINE", 0x93), (c"kKANJI", 0x94), (c"kSTOP", 0x95),
    (c"kAX", 0x96), (c"kUNLABELED", 0x97), (c"kNUMPADENTER", 0x9c), (c"kRCONTROL", 0x9d), (c"kNUMPADCOMMA", 0xb3),
    (c"kDIVIDE", 0xb5), (c"kSYSRQ", 0xb7), (c"kRMENU", 0xb8), (c"kHOME", 0xc7), (c"kUP", 0xc8), (c"kPRIOR", 0xc9),
    (c"kLEFT", 0xcb), (c"kRIGHT", 0xcd), (c"kEND", 0xcf), (c"kDOWN", 0xd0), (c"kNEXT", 0xd1), (c"kINSERT", 0xd2),
    (c"kDELETE", 0xd3), (c"kLWIN", 0xdb), (c"kRWIN", 0xdc), (c"kAPPS", 0xdd), (c"kPAUSE", 0xc5),
];

/// `kLASTACTION`
const COUNT: usize = 96;
/// `kNOTBINDED`
const NO_ACTION: u32 = COUNT as u32 + 1;
/// `MOUSE_1`: buttons of the mouse as keys
pub(crate) const FIRST_BUTTON: i32 = 0xed + 100;
const BUTTONS: i32 = 8;
/// Keys that nobody can press, for scripts (`level.press_action`): `kCUSTOM0` and so on
const FIRST_CUSTOM: i32 = 1000;
const CUSTOMS: i32 = 100;

static ACTIONS: LazyLock<Vec<Action>> = LazyLock::new(|| {
    let action = |(id, &(name, is_single)): (usize, &(&'static CStr, bool))| Action { name: name.as_ptr(), id: id as u32, is_single };
    ACTION_NAMES.iter().enumerate().map(action).collect()
});

static KEYS: LazyLock<Vec<Key>> = LazyLock::new(|| {
    let key = |name: *const c_char, number| Key { name, number, local: AtomicPtr::new(c"".as_ptr().cast_mut()) };
    let made_up = |name: String, number| key(CString::new(name).unwrap_or_default().into_raw(), number);
    let mut keys: Vec<Key> = KEY_NAMES.iter().map(|&(name, number)| key(name.as_ptr(), number)).collect();
    keys.extend((0..BUTTONS).map(|i| made_up(format!("mouse{}", i + 1), FIRST_BUTTON + i)));
    keys.extend((0..CUSTOMS).map(|i| made_up(format!("kCUSTOM{i}"), FIRST_CUSTOM + i)));
    keys
});

impl Action {
    pub(crate) fn name(&self) -> &'static [u8] {
        unsafe { CStr::from_ptr(self.name) }.to_bytes()
    }

    pub(crate) fn named(name: &[u8]) -> Option<&'static Action> {
        let found = ACTIONS.iter().find(|a| a.name().eq_ignore_ascii_case(name));
        if found.is_none() {
            say(&[b"! cant find corresponding [id] for action_name ", name]);
        }
        found
    }
}

impl Key {
    pub(crate) fn name(&self) -> &'static [u8] {
        unsafe { CStr::from_ptr(self.name) }.to_bytes()
    }

    pub(crate) fn local_name(&self) -> &'static [u8] {
        unsafe { CStr::from_ptr(self.local.load(Ordering::Relaxed)) }.to_bytes()
    }

    /// Both stay as long as the game.
    pub(crate) fn place_of_name(&self, is_local: bool) -> *const c_char {
        if is_local { self.local.load(Ordering::Relaxed) } else { self.name }
    }

    pub(crate) fn number(&self) -> i32 {
        self.number
    }

    pub(crate) fn numbered(number: i32) -> Option<&'static Key> {
        KEYS.iter().find(|k| k.number == number)
    }

    fn named(name: &[u8]) -> Option<&'static Key> {
        let found = KEYS.iter().find(|k| k.name().eq_ignore_ascii_case(name));
        if found.is_none() {
            say(&[b"! cant find corresponding [_keyboard*] for keyname ", name]);
        }
        found
    }
}

/// The keys as scripts call them: `DIK_RETURN`, `MOUSE_1`. Without those that nobody can press.
pub(crate) static NAMES_FOR_SCRIPTS: LazyLock<Vec<(CString, i32)>> = LazyLock::new(|| {
    let keys = KEY_NAMES.iter().map(|&(name, number)| (format!("DIK_{}", &name.to_str().unwrap_or_default()[1..]), number));
    let keys = keys.chain((0..BUTTONS).map(|i| (format!("MOUSE_{}", i + 1), FIRST_BUTTON + i)));
    keys.map(|(name, number)| (CString::new(name).unwrap_or_default(), number)).collect()
});

/// The first key of an action, or its second one
pub(crate) fn key_of(action: &Action, is_second: bool) -> Option<&'static Key> {
    read(|b| b.key(action.id, i32::from(is_second)))
}

/// Whether an action has this key
pub(crate) fn has(action: u32, number: i32) -> bool {
    read(|b| b.has(action, number))
}
/// `get_binded_action`: the first action of this kind of game that a key does
pub(crate) fn action_of(number: i32) -> u32 {
    read(|b| b.action_of(number))
}
/// `action_name_to_id`: also the number of no action
pub(crate) fn action_named(name: &CStr) -> u32 {
    Action::named(name.to_bytes()).map_or(NO_ACTION, |a| a.id)
}
/// The key of an action: 0 the primary, 1 the secondary, -1 the first there is
pub(crate) fn bound(action: u32, which: i32) -> Option<&'static Key> {
    read(|b| b.key(action, which))
}

/// `remap_keys`: asks once what the player's keyboard calls its keys.
fn ask_local_names() {
    static ASKED: OnceLock<()> = OnceLock::new();
    ASKED.get_or_init(|| {
        for key in KEYS.iter() {
            let mut name = [0u8; 128];
            // SAFETY: it writes no more than there is room for.
            let has_name = unsafe { xr_rs_input_key_name(key.number, name.as_mut_ptr(), name.len() as i32) };
            let own = || CStr::from_bytes_until_nul(&name).unwrap_or_default().to_owned().into_raw();
            let name = if has_name { own() } else { key.name.cast_mut() };
            key.local.store(name, Ordering::Relaxed);
        }
    });
}

/// What is bound to what
struct Bindings {
    /// The primary and the secondary key of each action
    actions: [[Option<&'static Key>; 2]; COUNT],
    /// Console commands by the number of the key
    commands: BTreeMap<i32, CString>,
    /// Is it a game for one player?
    is_single: bool,
}

static BINDINGS: RwLock<Bindings> = RwLock::new(Bindings::new());

fn read<R>(ask: impl FnOnce(&Bindings) -> R) -> R {
    ask(&BINDINGS.read().unwrap_or_else(|e| e.into_inner()))
}

fn change<R>(act: impl FnOnce(&mut Bindings) -> R) -> R {
    act(&mut BINDINGS.write().unwrap_or_else(|e| e.into_inner()))
}

impl Bindings {
    const fn new() -> Self {
        Self { actions: [[None; 2]; COUNT], commands: BTreeMap::new(), is_single: true }
    }

    /// `is_binded`
    fn has(&self, action: u32, number: i32) -> bool {
        self.actions.get(action as usize).is_some_and(|keys| keys.iter().flatten().any(|k| k.number == number))
    }

    /// The key of an action. `which` -1 is the first there is.
    fn key(&self, action: u32, which: i32) -> Option<&'static Key> {
        let keys = self.actions.get(action as usize)?;
        match which {
            -1 => keys[0].or(keys[1]),
            _ => keys.get(which as usize).copied().flatten(),
        }
    }

    /// The first action of this kind of game that a key does
    fn action_of(&self, number: i32) -> u32 {
        let is_here = |a: &&Action| (self.is_single || !a.is_single) && self.has(a.id, number);
        ACTIONS.iter().find(is_here).map_or(NO_ACTION, |a| a.id)
    }

    /// Gives an action the key and takes it from all others.
    fn bind(&mut self, action: u32, which: usize, key: &'static Key) {
        for (_, keys) in self.actions.iter_mut().enumerate().filter(|(i, _)| *i != action as usize) {
            for k in keys {
                if k.is_some_and(|k| core::ptr::eq(k, key)) {
                    *k = None;
                }
            }
        }
        self.actions[action as usize][which] = Some(key);
    }

    /// `GetActionAllBinding`: the names of both keys for the menus, or nothing if there is no key
    fn describe(&self, action: u32) -> Option<Vec<u8>> {
        let [first, second] = [0, 1].map(|which| self.key(action, which).map(Key::local_name));
        if first.or(second).is_none() {
            return None;
        }
        let names = [first, second].map(Option::unwrap_or_default);
        Some(names.into_iter().filter(|name| !name.is_empty()).collect::<Vec<_>>().join(&b" , "[..]))
    }

    /// `CCC_Bind::Save`
    fn save(&self, which: usize, command: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = if which == 0 { b"default_controls\r\n".into() } else { vec![] };
        for (action, keys) in ACTIONS.iter().zip(&self.actions) {
            if let Some(key) = keys[which] {
                out.extend([command, b" ", action.name(), b" ", key.name(), b"\r\n"].concat());
            }
        }
        out
    }

    /// `ConsoleBindCmds::save`
    fn save_commands(&self) -> Vec<u8> {
        let mut out = vec![];
        for (&number, command) in &self.commands {
            // "(null)" is what printf makes of no name
            let key = Key::numbered(number).map_or(&b"(null)"[..], Key::name);
            out.extend([b"bind_console ", command.to_bytes(), b" ", key, b"\n"].concat());
        }
        out
    }
}

// ---- console commands ----

/// What a console command does.
#[derive(Clone, Copy, PartialEq)]
enum Command {
    Bind,
    BindSecond,
    Unbind,
    UnbindSecond,
    UnbindAll,
    ListActions,
    ListBindings,
    BindConsole,
    UnbindConsole,
}

/// `sscanf(text, "%s %s")`: the first two words, empty if there are none
fn two_words(text: &[u8]) -> [&[u8]; 2] {
    let mut words = text.split(|c| matches!(c, b' ' | 9..=13)).filter(|w| !w.is_empty());
    [words.next().unwrap_or(b""), words.next().unwrap_or(b"")]
}

/// The last word is the key, all in front of it the command, with the blank after it.
fn command_and_key(args: &CStr) -> (CString, Vec<u8>) {
    let (bytes, blank) = (args.to_bytes(), b' ');
    let args = args.as_ptr().cast();
    unsafe {
        let last = text::count(args, blank).saturating_sub(1);
        let mut command = vec![0; bytes.len() + 1];
        text::copy_items(args, 0, last as i32, command.as_mut_ptr(), blank);
        let key = text::from_item(args, last, blank).map_or(&b""[..], |key| core::slice::from_raw_parts(key, text::item_len(key, blank)));
        (CStr::from_bytes_until_nul(&command).unwrap_or_default().to_owned(), key.trim_ascii().to_owned())
    }
}

/// Carries out a console command. Does another key do an action now?
fn carry_out(command: Command, args: &CStr) -> bool {
    match command {
        Command::Bind | Command::BindSecond => {
            let [action, key] = two_words(args.to_bytes());
            if action.is_empty() || key.is_empty() {
                return false;
            }
            ask_local_names();
            let Some(action) = Action::named(action) else { return false };
            let Some(key) = Key::named(key) else { return false };
            change(|b| b.bind(action.id, usize::from(command == Command::BindSecond), key));
            return true;
        }
        Command::Unbind | Command::UnbindSecond => {
            let Some(action) = Action::named(args.to_bytes()) else { return false };
            change(|b| b.actions[action.id as usize][usize::from(command == Command::UnbindSecond)] = None);
            return true;
        }
        Command::UnbindAll => change(|b| {
            b.actions = [[None; 2]; COUNT];
            b.commands.clear();
        }),
        Command::ListActions => {
            say(&[b"- --- Action list start ---"]);
            for action in ACTIONS.iter() {
                say(&[b"- ", action.name()]);
            }
            say(&[b"- --- Action list end   ---"]);
        }
        Command::ListBindings => {
            say(&[b"- --- Bind list start ---"]);
            for (action, keys) in ACTIONS.iter().zip(read(|b| b.actions)) {
                let [first, second] = keys.map(|key| key.map_or(&b"NULL"[..], Key::local_name));
                say(&[b"[", action.name(), b"] primary is[", first, b"] secondary is[", second, b"]"]);
            }
            say(&[b"- --- Bind list end   ---"]);
        }
        Command::BindConsole => {
            let (command, key) = command_and_key(args);
            if let Some(key) = Key::named(&key) {
                change(|b| b.commands.insert(key.number, command));
            }
        }
        Command::UnbindConsole => {
            if let Some(key) = Key::named(args.to_bytes()) {
                change(|b| b.commands.remove(&key.number));
            }
        }
    }
    false
}

// ---- C interface --------------------------------------------------------------------------------

fn say(parts: &[&[u8]]) {
    configs::log(&parts.concat());
}

unsafe fn text_of<'a>(s: *const c_char) -> &'a CStr {
    if s.is_null() { c"" } else { unsafe { CStr::from_ptr(s) } }
}

/// Before anything else. The functions can be called as long as the game runs. The console gets its commands for keys.
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_keys_begin() {
    console_ffi::add(COMMANDS);
}

static COMMANDS: &[settings::Command] = &[
    settings::Command::does(c"bind", |_, args| run(Command::Bind, args)).not_alone().saved(|| read(|b| b.save(0, b"bind"))),
    settings::Command::does(c"bind_sec", |_, args| run(Command::BindSecond, args)).not_alone().saved(|| read(|b| b.save(1, b"bind_sec"))),
    settings::Command::does(c"unbind", |_, args| run(Command::Unbind, args)),
    settings::Command::does(c"unbind_sec", |_, args| run(Command::UnbindSecond, args)),
    settings::Command::does(c"unbindall", |_, args| run(Command::UnbindAll, args)),
    settings::Command::does(c"default_controls", |_, args| {
        run(Command::UnbindAll, args);
        let file = path(c"$game_config$", b"default_controls.ltx");
        settings::execute("bind editor kF11"); // the key of the editor, which the file does not have
        settings::execute([b"cfg_load ", &file[..]].concat());
    }),
    settings::Command::does(c"list_actions", |_, args| run(Command::ListActions, args)),
    settings::Command::does(c"bind_list", |_, args| run(Command::ListBindings, args)),
    settings::Command::does(c"bind_console", |_, args| run(Command::BindConsole, args)).not_alone().saved(|| read(Bindings::save_commands)),
    settings::Command::does(c"unbind_console", |_, args| run(Command::UnbindConsole, args)).not_alone(),
];

/// For test programs without a console: carries out the command, or gives what it writes to the file of settings.
///
/// # Safety
/// The texts must be texts, `to` must have room for `size` bytes.
#[cfg(not(windows))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_keys_run(name: *const c_char, args: *const c_char, to: *mut c_char, size: usize) {
    let name = unsafe { text_of(name) };
    let Some(command) = COMMANDS.iter().find(|c| c.name == name) else { return };
    if to.is_null() {
        command.run.unwrap_or(|_, _| ())(command, unsafe { text_of(args) }.to_bytes());
        return;
    }
    let lines = command.saved.map_or(vec![], |saved| saved());
    let n = lines.len().min(size - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(lines.as_ptr(), to.cast(), n);
        *to.add(n) = 0;
    }
}

fn run(command: Command, args: &[u8]) {
    let is_changed = carry_out(command, &CString::new(args).unwrap_or_default());
    if is_changed {
        string_table::new_keys(); // texts tell which key does what
    }
}

/// `keyname_to_dik`: 0 if there is none
pub fn number_of(name: &CStr) -> i32 {
    Key::named(name.to_bytes()).map_or(0, |key| key.number())
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_keys_action_of(number: i32) -> u32 {
    read(|b| b.action_of(number))
}

pub(crate) fn play_alone(is_single: bool) {
    change(|b| b.is_single = is_single);
}

/// The names of the keys that do an action, or nothing if none does
pub fn keys_of(action: &[u8]) -> Option<Vec<u8>> {
    read(|b| b.describe(Action::named(action)?.id))
}

/// The console command of a key, a copy, because the command may bind the key to another
pub(crate) fn console_command(number: i32) -> Option<CString> {
    read(|b| b.commands.get(&number).cloned())
}

/// The number of a key of the action ([`bound`]), 0 if there is none
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_keys_number(action: u32, which: i32) -> i32 {
    bound(action, which).map_or(0, |key| key.number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(name: &str) -> u32 {
        Action::named(name.as_bytes()).unwrap().id
    }

    fn key(name: &str) -> &'static Key {
        Key::named(name.as_bytes()).unwrap()
    }

    #[test]
    fn binding_takes_the_key_from_others() {
        let mut b = Bindings::new();
        let (left, torch, jobs) = (action("left"), action("TORCH"), action("active_jobs"));
        b.bind(jobs, 1, key("kA"));
        assert_eq!((b.key(jobs, -1).unwrap().number, b.key(jobs, 0).is_none(), b.action_of(30)), (30, true, jobs));
        b.is_single = false;
        assert_eq!(b.action_of(30), NO_ACTION);
        b.bind(left, 0, key("ka"));
        assert!(!b.has(jobs, 30) && b.has(left, 30));
        b.bind(torch, 0, key("mouse2"));
        assert_eq!(b.save(0, b"bind"), b"default_controls\r\nbind left kA\r\nbind torch mouse2\r\n");
        assert!(!b.has(NO_ACTION, 30) && b.key(NO_ACTION, -1).is_none() && b.describe(NO_ACTION).is_none());
    }

    #[test]
    fn words() {
        assert_eq!(two_words(b"  left\t kA more"), [&b"left"[..], b"kA"]);
        assert_eq!(two_words(b"left"), [&b"left"[..], b""]);
        assert_eq!(command_and_key(c"g_god 1 kA"), (c"g_god 1 ".into(), b"kA".into()));
        assert_eq!(command_and_key(c"kA"), (c"".into(), b"kA".into()));
    }

    #[test]
    fn console_keys() {
        let mut b = Bindings::new();
        b.commands.insert(9999, c"quit".into());
        b.commands.insert(30, c"g_god 1".into());
        assert_eq!(b.save_commands(), b"bind_console g_god 1 kA\nbind_console quit (null)\n");
    }
}

//! `CInifile`: a config for C++. The sections and lines are a [`Config`], which C++ asks for most of them itself (`xr_ini.h`).

use super::streams::GameReader;
use super::texts::container;
#[cfg(windows)]
use super::files;
use super::{memory, say};
use crate::configs::{self, Config, Engine, NotWritten, Sect, Sections};
use crate::file_system::game;
use crate::crash;
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};

pub(crate) const READ_ONLY: u8 = 1 << 1;
pub(crate) const SAVE_AT_END: u8 = 1 << 0;
pub(crate) const OVERWRITES: u8 = 1 << 2;

/// `CInifile`
#[repr(C)]
pub struct Ini {
    pub(crate) name: [u8; 520],
    pub(crate) config: *mut Config,
    /// The sections of the config, for those who walk through them
    pub(crate) all: Sections,
    pub(crate) flags: u8,
}
const _: () = assert!(size_of::<Ini>() == 552 && core::mem::offset_of!(Ini, config) == 520);

/// The sections and lines of a `CInifile`
///
/// # Safety
/// `ini` is one.
pub(crate) unsafe fn config_of(ini: *const Ini) -> *const Config {
    (*ini).config
}

variables_for_cpp! {
    "?pSettings@@3PEBVCInifile@@EB" SETTINGS: *const Ini = null();
    /// `game.ltx`
    "?pGameIni@@3PEAVCInifile@@EA" OF_GAME: *mut Ini = null_mut();
}

/// One that is a part of another file. `path`: the folder for what it includes
pub(crate) fn ini_of_text(text: &[u8], path: &[u8]) -> Ini {
    let mut ini = Ini::new(b"", READ_ONLY);
    let result = ini.config().load(game::files(), text, Some(path), b"");
    ini.was_read(result);
    ini
}
/// The settings of a game that is only tested
#[cfg(test)]
pub(crate) unsafe fn set_settings(text: &[u8]) {
    super::clocks::begin_for_tests();
    super::texts::begin();
    begin();
    SETTINGS = Box::into_raw(Box::new(ini_of_text(text, b"")));
}
/// `pSettings`: that of the game
pub(crate) fn settings() -> &'static Config {
    // SAFETY: the engine reads it before it starts, and it stays until nobody asks any more.
    unsafe { SETTINGS.as_ref() }.expect("the settings of the game are read first").get()
}

/// The same for C++. Null before it is read
pub(crate) fn settings_for_cpp() -> *const Ini {
    // SAFETY: as [`settings`]
    unsafe { SETTINGS }
}

/// `pGameIni`: `game.ltx`
pub(crate) fn of_game() -> &'static Config {
    // SAFETY: as [`settings`]
    unsafe { OF_GAME.as_ref() }.expect("the settings of the game are read first").get()
}

unsafe extern "C" fn log(text: *const c_char) {
    say::say(unsafe { bytes(text) });
}

unsafe extern "C-unwind" fn missing(section: *const c_char, line: *const c_char, has_section: bool) {
    let (section, line) = unsafe { (bytes(section), bytes(line)) };
    if has_section {
        crash::fatal([b"Can't find variable ", line, b" in [", section, b"]"].concat());
    }
    no_section(section)
}

unsafe extern "C" fn stop(why: *const c_char) {
    crash::fatal(unsafe { bytes(why) })
}

/// `system.ltx` and `game.ltx`
pub(crate) unsafe fn read_settings() {
    let read = |name: &[u8]| {
        let path = crate::file_system::game::files().path_in(c"$game_config$", name);
        let ini = memory::new(make(&path, true, true, true));
        if unsafe { (*ini).get() }.sections().is_empty() {
            crash::leave(&[b"Cannot find file ", &path[..], b".\nReinstalling application may fix this problem."].concat());
        }
        ini
    };
    unsafe {
        SETTINGS = read(b"system.ltx");
        OF_GAME = read(b"game.ltx");
    }
}
/// `system.ltx` as it is on the disk now
pub(crate) unsafe fn reload_settings() {
    unsafe { ini_destroy((&raw mut SETTINGS).replace(null()).cast_mut()) };
    configs::Config::forget_all();
    let path = game::files().path_in(c"$game_config$", b"system.ltx");
    unsafe { SETTINGS = memory::new(make(&path, true, true, true)) };
}
pub(crate) unsafe fn forget_settings() {
    unsafe {
        ini_destroy(core::mem::replace(&mut SETTINGS, null()).cast_mut());
        ini_destroy(core::mem::replace(&mut OF_GAME, null_mut()));
    }
}

fn no_section(section: &[u8]) -> ! {
    crash::fatal([b"Can't open section '", section, b"'. Please attach [*.ini_log] file to your bug report"].concat())
}

/// A null pointer reads as an empty text.
unsafe fn bytes<'a>(text: *const c_char) -> &'a [u8] {
    if text.is_null() { b"" } else { unsafe { CStr::from_ptr(text) }.to_bytes() }
}

/// Before the first config, and after the store of strings is there
pub(super) fn begin() {
    let lead_bytes: &[u8; 256] = Box::leak(Box::new(core::array::from_fn(|byte| (!cfg!(test) && unsafe { super::crt::_ismbblead(byte as u32) } != 0) as u8)));
    let Some(container) = container() else { return };
    let engine = Engine { lead_bytes: lead_bytes.as_ptr(), log, missing, stop, strings: container.strings, container: (&raw const *container).cast() };
    // SAFETY: all of it stays.
    unsafe { configs::xr_rs_configs_engine(&engine) };
}

impl Ini {
    fn new(name: &[u8], flags: u8) -> Ini {
        if container().is_none() {
            crash::failed("strings", "A config needs the store of strings, which is not there before Core._initialize and after Core._destroy", &[]);
        }
        let mut ini = Ini { name: [0; 520], config: Box::into_raw(Box::new(Config::empty())), all: Sections { first: null(), count: 0 }, flags };
        ini.set_name(name);
        ini
    }

    fn set_name(&mut self, name: &[u8]) {
        let length = name.len().min(519);
        self.name = [0; 520];
        self.name[..length].copy_from_slice(&name[..length]);
    }

    pub(crate) fn name(&self) -> &[u8] {
        self.name.split(|&c| c == 0).next().unwrap_or_default()
    }

    fn config(&mut self) -> &mut Config {
        // SAFETY: it has it until it goes.
        unsafe { &mut *self.config }
    }

    pub(crate) fn get(&self) -> &Config {
        // SAFETY: as above
        unsafe { &*self.config }
    }

    fn changed(&mut self) {
        let all = self.get().sections();
        self.all = Sections { first: all.as_ptr(), count: all.len() as u32 };
    }

    fn was_read<T>(&mut self, result: Result<T, Vec<u8>>) {
        if let Err(why) = result {
            crash::fatal(&why[..why.len().min(2047)]);
        }
        self.changed();
    }

    fn may_change(&self) {
        if self.flags & READ_ONLY != 0 {
            crash::failed("!m_flags.test(eReadOnly)", "assertion failed", &[self.name()]);
        }
    }

    /// `r_section`: the game stops if there is none.
    fn section(&self, name: &[u8]) -> &Sect {
        if name.is_empty() {
            crash::failed(
                "S && strlen(S)",
                "Empty section (null\\'') passed into CInifile::r_section(). See info above ^, check your configs and 'call stack'.",
                &[],
            );
        }
        self.get().section_any_case(name).unwrap_or_else(|| no_section(name))
    }

    /// Whether there is such a file now. What goes wrong is told to the log.
    fn save(&self) -> bool {
        if self.name().is_empty() {
            crash::failed("m_file_name&&m_file_name[0]", "assertion failed", &[]);
        }
        let text = self.get().text(|section, line| {
            say::say([b"! The line '", &line[..line.len().min(64)], b"' in [", section, b"] is too long for a config and is not saved"].concat());
        });
        Config::forget(self.name());
        #[cfg(windows)]
        return files::write_whole(self.name(), true, &text);
        #[cfg(not(windows))]
        !text.is_empty()
    }

    fn write(&mut self, section: &[u8], line: &[u8], value: &[u8]) {
        self.may_change();
        let overwrites = self.flags & OVERWRITES != 0;
        let result = self.config().set_line(section, line, value, overwrites);
        self.changed();
        match result {
            Ok(()) => {}
            Err(NotWritten::TooLong) => say::say(
                [b"! A line for section [", &section[..section.len().min(64)], b"] is too long for a config and is not written: ", &line[..line.len().min(64)]].concat(),
            ),
            Err(NotWritten::NoSection) => crash::failed("section", "Empty section (null\\'') passed into CInifile::w_string()", &[]),
            Err(NotWritten::Exists) => crash::failed("line", [b"name[", line, b"] already exist in section[", section, b"]"].concat(), &[]),
        }
    }
}

/// A file of its own with these lines: section, name, value. What was in it before is gone.
pub fn write_new<'a>(name: &[u8], lines: impl Iterator<Item = [&'a [u8]; 3]>) {
    let mut ini = make(name, false, false, true);
    lines.for_each(|[section, line, value]| ini.write(section, line, value));
    // SAFETY: nobody uses it any more.
    unsafe { ini_drop(&mut ini) }
}

type C = *const c_char;

pub(crate) fn make(name: &[u8], read_only: bool, reads: bool, save_at_end: bool) -> Ini {
    if name.windows(6).any(|part| part == b"system") {
        say::say([b"-----loading ", name].concat());
    }
    let mut ini = Ini::new(name, if read_only { READ_ONLY } else { 0 } | if save_at_end { SAVE_AT_END } else { 0 });
    if reads {
        let name = ini.name().to_vec();
        let result = ini.config().open(game::files(), &name);
        ini.was_read(result);
    }
    ini
}

for_cpp! {
    "??0CInifile@@QEAA@PEBDHHH@Z" fn ini_of_file(me: *mut Ini, name: C, read_only: i32, reads: i32, save_at_end: i32) -> *mut Ini {
        me.write(make(bytes(name), read_only != 0, reads != 0, save_at_end != 0));
        me
    }
    "??0CInifile@@QEAA@PEAVIReader@@PEBD@Z" fn ini_of_reader(me: *mut Ini, from: *mut GameReader, path: C) -> *mut Ini {
        let mut ini = Ini::new(b"", READ_ONLY);
        let data = (*from).rest();
        let result = ini.config().load(game::files(), data, (!path.is_null()).then(|| bytes(path)), b"");
        ini.was_read(result);
        me.write(ini);
        me
    }
    "??1CInifile@@QEAA@XZ" fn ini_drop(me: &mut Ini) {
        if me.flags & (READ_ONLY | SAVE_AT_END) == SAVE_AT_END {
            me.save();
        }
        drop(Box::from_raw(core::mem::replace(&mut me.config, null_mut())));
    }
    "?section_exist@CInifile@@QEBAHPEBD@Z" fn ini_has_section(me: &Ini, name: C) -> i32 { me.get().section(bytes(name)).is_some() as i32 }
}
/// The game stops if there is none
pub(crate) unsafe fn ini_section(me: &Ini, name: C) -> *const Sect {
    me.section(bytes(name))
}
pub(crate) unsafe fn ini_remove_section(me: &mut Ini, name: C) -> bool {
    me.may_change();
    let was_there = !bytes(name).is_empty() && me.config().remove_section(bytes(name));
    me.changed();
    was_there
}

pub(crate) unsafe fn ini_remove_line(me: &mut Ini, section: C, line: C) {
    me.may_change();
    me.config().remove_line(bytes(section), bytes(line));
    me.changed();
}

pub(crate) unsafe fn ini_write(me: &mut Ini, section: C, line: C, value: C) { me.write(bytes(section), bytes(line), bytes(value)) }

pub(crate) unsafe fn ini_save_as(me: &mut Ini, name: C) -> bool {
    let name = bytes(name);
    if !name.is_empty() {
        me.set_name(name);
    }
    me.save()
}

pub(crate) unsafe fn ini_destroy(ini: *mut Ini) {
    if let Some(ini) = ini.as_mut() {
        ini_drop(ini);
        memory::free((&raw mut *ini).cast());
    }
}



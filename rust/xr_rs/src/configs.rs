//! Configs in memory: `CInifile` in `src/xrCore/Xr_ini.cpp`, whose sections and lines are here.
//!
//! [`crate::ltx`] reads the files. What it makes is turned into tables of [`Sect`] and [`Item`],
//! which the whole engine reads directly: they are laid out as `CInifile::Sect` and
//! `CInifile::Item`, and their texts are the engine's shared strings ([`crate::core_code::strings`]).
//!
//! A table does not change once it is made, so configs share it: the store of configs that were read
//! (`dltx_use_cache`), and everybody who opens the same file again. The first change to a
//! config gives it a table of its own.
//!
//! The strings in a table stay as long as the store of strings does: until the program ends.

use crate::core_code::strings::{self, Strings};
use crate::file_system::game::{self, GameFiles};
use crate::game_settings::{dltx_use_cache, print_dltx_warnings};
use crate::ltx::{self, Ltx, LINE_BUFFER};
use crate::num;
use core::ffi::{c_char, c_void, CStr};
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

/// `str_value`: one shared string
#[repr(C)]
pub(crate) struct StrValue {
    pub(crate) spare: u32,
    pub(crate) text: *const c_char,
    pub(crate) hash: u64,
    pub(crate) len: u32,
}

/// The bits of a `shared_str`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedStr {
    pub(crate) value: *const StrValue,
    pub(crate) store: *const c_void,
}

impl SharedStr {
    /// The text with this entry of the store, or null
    pub(crate) fn of_entry(entry: *const c_void) -> SharedStr {
        SharedStr { value: entry.cast(), store: ptr::null() }
    }

    pub(crate) const NULL: SharedStr = SharedStr { value: ptr::null(), store: ptr::null() };

    /// Null for the null string
    /// By which it is known: equal texts have the same. 0 for none
    pub(crate) fn place(&self) -> usize {
        self.value as usize
    }
    pub fn c_text(&self) -> *const c_char {
        // SAFETY: entries of the store are complete and stay.
        if self.value.is_null() { ptr::null() } else { unsafe { (*self.value).text } }
    }

    /// The null string reads as an empty one.
    pub fn text(&self) -> &[u8] {
        if self.value.is_null() {
            return b"";
        }
        // SAFETY: entries of the store are complete and stay.
        unsafe { core::slice::from_raw_parts((*self.value).text.cast(), (*self.value).len as usize) }
    }

    fn hash(&self) -> u64 {
        // SAFETY: as above.
        if self.value.is_null() { strings::hash(b"") } else { unsafe { (*self.value).hash } }
    }
}

/// `CInifile::Item`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Item {
    pub first: SharedStr,
    pub second: SharedStr,
    pub filename: SharedStr,
    pub depth: i32,
    pub insertion_index: u32,
}

/// `CInifile::Sect`: `count` lines, sorted by name.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sect {
    pub name: SharedStr,
    pub items: *const Item,
    pub count: u32,
}

impl Sect {
    pub fn lines(&self) -> &[Item] {
        if self.count == 0 {
            return &[];
        }
        // SAFETY: a section points to `count` lines of its table.
        unsafe { core::slice::from_raw_parts(self.items, self.count as usize) }
    }

    pub fn line(&self, name: &[u8]) -> Option<&Item> {
        let lines = self.lines();
        lines.binary_search_by(|i| i.first.text().cmp(name)).ok().map(|at| &lines[at])
    }
}

/// `CInifile::Root`: sections sorted by name.
#[repr(C)]
pub struct Sections {
    pub first: *const Sect,
    pub count: u32,
}

impl Sections {
    pub fn all(&self) -> &[Sect] {
        if self.count == 0 {
            return &[];
        }
        // SAFETY: these are the sections of a live config
        unsafe { core::slice::from_raw_parts(self.first, self.count as usize) }
    }

    /// The value of a line: `None` if there is no such line, `Some(None)` if it has no value.
    pub fn value(&self, section: &[u8], key: &[u8]) -> Option<Option<&[u8]>> {
        let all = self.all();
        let at = all.binary_search_by(|s| s.name.text().cmp(section)).ok()?;
        let second = &all[at].line(key)?.second;
        Some((!second.value.is_null()).then(|| second.text()))
    }
}

/// The sections of a config, which does not change.
#[derive(Default)]
struct Table {
    sections: Vec<Sect>,
    /// The lines of all sections, one after the other.
    lines: Vec<Item>,
    /// Numbers of sections plus one, by hash of the name. 0 is a free place.
    places: Box<[u32]>,
}

// SAFETY: the pointers lead into `lines`, which is not changed, and to strings, which never change
// but for their counters.
unsafe impl Send for Table {}
unsafe impl Sync for Table {}

/// Where a thing with this hash is looked for first in `size` places, a power of two.
fn place(hash: u64, size: usize) -> usize {
    (hash ^ (hash >> 32)) as usize & (size - 1)
}

impl Table {
    fn new(from: &Ltx, texts: &Texts) -> Table {
        let all: Vec<SharedStr> = from.strings.iter().map(|s| texts.shared(s)).collect();
        let text = |s: ltx::Sym| s.index().map_or(SharedStr::NULL, |i| all[i]);
        let mut lines = Vec::with_capacity(from.sections.iter().map(|s| s.items.len()).sum());
        for i in from.sections.iter().flat_map(|s| &s.items) {
            lines.push(Item {
                first: text(i.first),
                second: text(i.second),
                filename: text(i.filename),
                depth: i.depth,
                insertion_index: i.insertion_index,
            });
        }
        let mut at = 0;
        let mut sections = Vec::with_capacity(from.sections.len());
        for s in &from.sections {
            sections.push(Sect { name: text(s.name), items: lines[at..].as_ptr(), count: s.items.len() as u32 });
            at += s.items.len();
        }
        let mut places = vec![0u32; (sections.len() * 2).next_power_of_two()].into_boxed_slice();
        for (i, s) in sections.iter().enumerate() {
            let mut at = place(s.name.hash(), places.len());
            while places[at] != 0 {
                at = (at + 1) & (places.len() - 1);
            }
            places[at] = i as u32 + 1;
        }
        Table { sections, lines, places }
    }

    fn section(&self, name: &[u8]) -> Option<&Sect> {
        if self.sections.is_empty() {
            return None;
        }
        let hash = strings::hash(name);
        let mut at = place(hash, self.places.len());
        // Half of the places are free, so this ends.
        while self.places[at] != 0 {
            let s = &self.sections[self.places[at] as usize - 1];
            if s.name.hash() == hash && s.name.text() == name {
                return Some(s);
            }
            at = (at + 1) & (self.places.len() - 1);
        }
        None
    }

    fn bytes(&self) -> usize {
        self.sections.len() * size_of::<Sect>() + self.lines.len() * size_of::<Item>() + self.places.len() * size_of::<u32>()
    }
}

/// The sections of a config that somebody writes into. Each line list has its own memory, so a change
/// moves no lines but those of its section.
struct Own {
    sections: Vec<Sect>,
    lines: Vec<Vec<Item>>,
}

impl Own {
    fn of(table: &Table) -> Own {
        let lines: Vec<Vec<Item>> = table.sections.iter().map(|s| s.lines().to_vec()).collect();
        let mut own = Own { sections: table.sections.clone(), lines };
        (0..own.sections.len()).for_each(|i| own.point(i));
        own
    }

    /// After a change to the lines of a section.
    fn point(&mut self, section: usize) {
        let lines = &self.lines[section];
        self.sections[section].items = lines.as_ptr();
        self.sections[section].count = lines.len() as u32;
    }

    fn find(&self, name: &[u8]) -> Result<usize, usize> {
        self.sections.binary_search_by(|s| s.name.text().cmp(name))
    }
}

enum Held {
    Shared(Arc<Table>),
    Own(Own),
}

/// The engine's store of shared strings, as `shared_str` needs it.
#[derive(Clone, Copy)]
struct Texts {
    strings: *const Strings,
    /// `str_container`.
    container: *const c_void,
}

impl Texts {
    fn shared(&self, text: &[u8]) -> SharedStr {
        // C++ would have ended it there.
        let text = &text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())];
        // SAFETY: the store stays, and so do its entries.
        SharedStr { value: unsafe { (*self.strings).dock(text) }.cast(), store: ptr::null() }
    }
}

/// What a `CInifile` has.
pub struct Config {
    texts: Texts,
    held: Held,
}

/// Why a line was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum NotWritten {
    /// The line is there already, and may not be overwritten.
    Exists = 1,
    /// Longer than what the engine's buffers hold.
    TooLong = 2,
    /// It has no section.
    NoSection = 3,
}

/// Longest name of a section when writing, `string256`.
const NAME: usize = 256;

/// `_decorate`: a space after each comma that is not in quotes.
fn decorate(src: &[u8], out: &mut Vec<u8>) {
    let mut inside = false;
    for &c in src {
        out.push(c);
        match c {
            b',' if !inside => out.push(b' '),
            b'"' => inside = !inside,
            _ => {}
        }
    }
}

impl Config {
    pub fn sections(&self) -> &[Sect] {
        match &self.held {
            Held::Shared(t) => &t.sections,
            Held::Own(o) => &o.sections,
        }
    }

    pub fn section(&self, name: &[u8]) -> Option<&Sect> {
        match &self.held {
            Held::Shared(t) => t.section(name),
            Held::Own(o) => o.find(name).ok().map(|i| &o.sections[i]),
        }
    }

    /// `r_section`: the name may have capital letters.
    pub(crate) fn section_any_case(&self, name: &[u8]) -> Option<&Sect> {
        let mut small = [0u8; NAME];
        match small.get_mut(..name.len()) {
            Some(small) => {
                small.copy_from_slice(name);
                small.make_ascii_lowercase();
                self.section(small)
            }
            None => self.section(&name.to_ascii_lowercase()),
        }
    }

    fn own(&mut self) -> &mut Own {
        if let Held::Shared(t) = &self.held {
            self.held = Held::Own(Own::of(t));
        }
        match &mut self.held {
            Held::Own(o) => o,
            Held::Shared(_) => unreachable!("made its own just now"),
        }
    }

    /// `w_string`.
    pub(crate) fn set_line(&mut self, section: &[u8], name: &[u8], value: &[u8], overwrite: bool) -> Result<(), NotWritten> {
        let section = ltx::parse_value(section).0.to_ascii_lowercase();
        let (name, value) = (ltx::parse_value(name).0, ltx::parse_value(value).0);
        if section.len() >= NAME || name.len() >= LINE_BUFFER || value.len() >= LINE_BUFFER {
            return Err(NotWritten::TooLong);
        }
        if section.is_empty() {
            return Err(NotWritten::NoSection);
        }
        let texts = self.texts;
        let shared = |text: &[u8]| if text.is_empty() { SharedStr::NULL } else { texts.shared(text) };
        let own = self.own();
        let s = own.find(&section).unwrap_or_else(|at| {
            own.sections.insert(at, Sect { name: texts.shared(&section), items: ptr::null(), count: 0 });
            own.lines.insert(at, Vec::new());
            own.point(at);
            at
        });
        let lines = &mut own.lines[s];
        match lines.binary_search_by(|i| i.first.text().cmp(&name)) {
            Ok(_) if !overwrite => return Err(NotWritten::Exists),
            Ok(at) => {
                lines[at].second = shared(&value);
                lines[at].filename = SharedStr::NULL;
            }
            Err(at) => {
                let line =
                    Item { first: shared(&name), second: shared(&value), filename: SharedStr::NULL, depth: 0, insertion_index: 0 };
                lines.insert(at, line);
            }
        }
        own.point(s);
        Ok(())
    }

    /// `remove_line`. The section's name has to be in small letters, as for `line_exist`.
    pub(crate) fn remove_line(&mut self, section: &[u8], name: &[u8]) {
        if self.section(section).and_then(|s| s.line(name)).is_none() {
            return;
        }
        let own = self.own();
        if let Ok(s) = own.find(section) {
            if let Ok(at) = own.lines[s].binary_search_by(|i| i.first.text().cmp(name)) {
                own.lines[s].remove(at);
                own.point(s);
            }
        }
    }

    /// `remove_section`. Whether it was there.
    pub(crate) fn remove_section(&mut self, name: &[u8]) -> bool {
        let name = ltx::parse_value(name).0.to_ascii_lowercase();
        if self.section(&name).is_none() {
            return false;
        }
        let own = self.own();
        if let Ok(at) = own.find(&name) {
            own.sections.remove(at);
            own.lines.remove(at);
        }
        true
    }

    /// `save_as`: the text of the file. `left_out` gets section and line of what no reader could read again.
    pub(crate) fn text(&self, mut left_out: impl FnMut(&[u8], &[u8])) -> Vec<u8> {
        let mut out = Vec::new();
        for s in self.sections() {
            out.push(b'[');
            out.extend_from_slice(s.name.text());
            out.extend_from_slice(b"]\r\n");
            for line in s.lines().iter().filter(|l| !l.first.value.is_null()) {
                let from = out.len();
                out.extend_from_slice(b"        ");
                out.extend_from_slice(line.first.text());
                out.resize(out.len().max(from + 8 + 32), b' ');
                out.extend_from_slice(b" = ");
                decorate(line.second.text(), &mut out);
                while out.last().is_some_and(|&c| c <= b' ') {
                    out.pop();
                }
                if out.len() - from > LINE_BUFFER - 2 {
                    out.truncate(from);
                    left_out(s.name.text(), line.first.text());
                    continue;
                }
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(b" \r\n");
        }
        out
    }
}

// ---- the configs that were read ----

type Store = HashMap<Vec<u8>, Arc<Table>>;

fn store() -> MutexGuard<'static, Option<Store>> {
    static STORE: Mutex<Option<Store>> = Mutex::new(None);
    STORE.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- C interface, declared in src/xrCore/xr_rs_configs.h ----

/// # Safety
/// `data` has `len` bytes, or `len` is 0.
unsafe fn raw<'a>(data: *const u8, len: u32) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(data, len as usize)
    }
}

/// The bytes of a C string. A null pointer reads as an empty one.
unsafe fn bytes<'a>(text: *const c_char) -> &'a [u8] {
    if text.is_null() { b"" } else { CStr::from_ptr(text).to_bytes() }
}

fn c_text(text: &[u8]) -> Vec<c_char> {
    text.iter().map(|&c| c as c_char).chain([0]).collect()
}

/// What the engine gives before it makes the first config: `XrRsConfigEngine`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Engine {
    /// 256 bytes, not 0 where `_ismbblead` is true
    pub(crate) lead_bytes: *const u8,
    pub(crate) log: unsafe extern "C" fn(text: *const c_char),
    /// Is told that a line is missing that has to be there, and stops the game.
    pub(crate) missing: unsafe extern "C-unwind" fn(section: *const c_char, name: *const c_char, has_section: bool),
    /// Stops the game with this text.
    pub(crate) stop: unsafe extern "C" fn(why: *const c_char),
    /// For the configs that only Rust has
    pub(crate) strings: *const Strings,
    pub(crate) container: *const c_void,
}
// SAFETY: the functions may be called by any thread, and nobody changes the bytes. The strings have a lock.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

static ENGINE: OnceLock<Engine> = OnceLock::new();

/// # Safety
/// All of it stays until the program ends.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_configs_engine(engine: *const Engine) {
    let _ = ENGINE.set(*engine);
}

/// How many were read
static READ: AtomicU32 = AtomicU32::new(0);

/// A line in the log
pub(crate) fn log(text: &[u8]) {
    if let Some(engine) = ENGINE.get() {
        // SAFETY: the text ends with a zero.
        unsafe { (engine.log)(c_text(text).as_ptr()) };
    }
}

/// The files of the game, for the reader
struct Files(&'static dyn GameFiles);

impl ltx::Host for Files {
    fn open(&mut self, path: &[u8]) -> Option<Vec<u8>> {
        self.0.open(path).map(|file| file.to_vec())
    }

    fn file_list(&mut self, dir: &[u8], mask: &[u8]) -> Vec<Vec<u8>> {
        self.0.list(dir, mask)
    }
}

impl Config {
    /// Takes the place of what was there. `path` is the folder its includes are relative to. The error is the text with
    /// which the game has to stop.
    pub(crate) fn load(&mut self, files: &'static dyn GameFiles, data: &[u8], path: Option<&[u8]>, name: &[u8]) -> Result<(), Vec<u8>> {
        let lead = lead_bytes();
        let opts = ltx::Options { file_name: name, path, print_warnings: print_dltx_warnings.get() != 0, lead_bytes: lead.as_ref() };
        let read = ltx::load_or_explain(&mut Files(files), data, &opts).map_err(|(_, text)| text)?;
        read.messages.iter().for_each(|m| log(m));
        self.held = Held::Shared(Arc::new(Table::new(&read, &self.texts)));
        READ.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Fills an empty config with a file of the game, or as it was when somebody read it before (`dltx_use_cache`).
    /// False if there is no such file.
    pub(crate) fn open(&mut self, files: &'static dyn GameFiles, name: &[u8]) -> Result<bool, Vec<u8>> {
        let is_kept = dltx_use_cache.get() != 0 && !name.is_empty();
        if is_kept {
            let table = store().as_ref().and_then(|s| s.get(&name.to_ascii_lowercase()).cloned());
            if let Some(table) = table {
                self.held = Held::Shared(table);
                if print_dltx_warnings.get() != 0 {
                    log(&[b"[DLTX] [", name, b"] Found data in cache"].concat());
                }
                return Ok(true);
            }
        }
        let Some(file) = files.open(name) else { return Ok(false) };
        self.load(files, &file, Some(&ltx::folder_of(name, lead_bytes().as_ref())), name)?;
        if let (true, Held::Shared(table)) = (is_kept, &self.held) {
            store().get_or_insert_with(HashMap::new).entry(name.to_ascii_lowercase()).or_insert_with(|| table.clone());
        }
        Ok(true)
    }

    /// A file of the game for Rust alone, with its whole path. It is empty if there is no such file; the game stops if there
    /// is a mistake in it.
    pub fn of_file(name: &[u8]) -> Config {
        let mut config = Config::empty();
        if let Err(why) = config.open(game::files(), name) {
            let engine = ENGINE.get().expect("the engine reads its settings first");
            // SAFETY: the text ends with a zero.
            unsafe { (engine.stop)(c_text(&why).as_ptr()) };
        }
        config
    }

    /// A text for Rust alone. `path` is the folder its includes are relative to.
    pub fn of_text(data: &[u8], path: &[u8]) -> Config {
        let mut config = Config::empty();
        if let Err(why) = config.load(game::files(), data, Some(path), b"") {
            stop(&why);
        }
        config
    }

    /// `r_bool`: the game stops if there is no such line.
    pub fn needs_to_be_on(&self, section: &CStr, name: &CStr) -> bool {
        // SAFETY: these are texts, and this is a config.
        unsafe { xr_rs_config_is_on(self, section.as_ptr(), name.as_ptr()) }
    }

    /// One without lines
    pub(crate) fn empty() -> Config {
        let engine = ENGINE.get().expect("the engine reads its settings first");
        Config { texts: Texts { strings: engine.strings, container: engine.container }, held: Held::Shared(Arc::default()) }
    }

    /// Forgets all files that were read before.
    pub fn forget_all() {
        let _gone = store().take();
    }
    /// Forgets that this file was read before.
    pub fn forget(name: &[u8]) {
        // It goes when the store is free for others again.
        let _gone = store().as_mut().and_then(|s| s.remove_entry(&name.to_ascii_lowercase()));
    }

    /// For what may also ask C++ for its lines. Not to be used after this config is gone.
    pub fn lines(&self) -> crate::weather_config::Config {
        /// # Safety
        /// `config` is a live [`Config`].
        unsafe extern "C" fn line(config: *mut c_void, section: *const c_char, name: *const c_char, needed: i32) -> *const c_char {
            xr_rs_config_value(config.cast(), section, name, needed)
        }
        crate::weather_config::Config::new(ptr::from_ref(self).cast_mut().cast(), line)
    }
}

/// A `shared_str` with this text
pub(crate) fn shared(text: &[u8]) -> SharedStr {
    let engine = ENGINE.get().expect("the engine reads its settings first");
    Texts { strings: engine.strings, container: engine.container }.shared(text)
}

/// Stops the game, and says why.
pub fn stop(why: &[u8]) {
    if let Some(engine) = ENGINE.get() {
        // SAFETY: the text ends with a zero.
        unsafe { (engine.stop)(c_text(why).as_ptr()) };
    }
}

fn lead_bytes() -> Option<ltx::LeadBytes> {
    // SAFETY: the promise of `xr_rs_configs_engine`
    ENGINE.get().map(|engine| unsafe { *engine.lead_bytes.cast::<[u8; 256]>() }.map(|b| b != 0))
}

/// The texts of a mistake, for C++: null if there is none. The game stops with it, so nobody frees it. It is as long as there is
/// room in the message.
fn as_c(why: Result<(), Vec<u8>>) -> *const c_char {
    why.map_or_else(|text| Box::leak(c_text(&text[..text.len().min(2047)]).into_boxed_slice()).as_ptr(), |()| ptr::null())
}

/// An empty config.
///
/// # Safety
/// `strings` and `container`, which has it, live longer than the config.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_new(strings: *const Strings, container: *const c_void) -> *mut Config {
    let held = Held::Shared(Arc::default());
    Box::into_raw(Box::new(Config { texts: Texts { strings, container }, held }))
}

/// # Safety
/// `config` comes from [`xr_rs_config_new`], and nobody uses it or its sections any more.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_free(config: *mut Config) {
    if !config.is_null() {
        drop(Box::from_raw(config));
    }
}

/// Reads a text into an empty config. `path` is the folder its includes are relative to, and may be null. Null, or the text
/// with which the game has to stop.
///
/// # Safety
/// `data` has `len` bytes; `path` is null or a C string.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_load(config: &mut Config, data: *const u8, len: u32, path: *const c_char) -> *const c_char {
    as_c(config.load(game::files(), raw(data, len), (!path.is_null()).then(|| bytes(path)), b""))
}

/// Fills an empty config with a file of the game, if there is one. Null, or the text with which the game has to stop.
///
/// # Safety
/// `file_name` is a C string.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_open(config: &mut Config, file_name: *const c_char) -> *const c_char {
    as_c(config.open(game::files(), bytes(file_name)).map(|_| ()))
}

/// `InvalidateCache`: takes a file out of the store, or all of them if the name is null or empty.
///
/// # Safety
/// `file_name` is null or a C string.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_configs_forget(file_name: *const c_char) {
    let name = bytes(file_name);
    // They go when the store is free for others again.
    let _gone = if name.is_empty() {
        store().take()
    } else {
        store().as_mut().and_then(|s| s.remove_entry(&name.to_ascii_lowercase())).map(|one| Store::from([one]))
    };
}

/// `GetCacheStats`: files in the store, their size with all texts, and their sections.
///
/// # Safety
/// All three can be written to.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_configs_stats(files: *mut u64, size: *mut u64, sections: *mut u64) {
    let store = store();
    let (mut total, mut sects) = (0, 0);
    let mut texts: HashSet<*const StrValue> = HashSet::new();
    for (name, table) in store.iter().flatten() {
        total += name.len() + table.bytes();
        sects += table.sections.len();
        let used = table.sections.iter().map(|s| s.name).chain(table.lines.iter().flat_map(|l| [l.first, l.second, l.filename]));
        total += used.filter(|s| texts.insert(s.value)).map(|s| s.text().len()).sum::<usize>();
    }
    files.write(store.as_ref().map_or(0, HashMap::len) as u64);
    size.write(total as u64);
    sections.write(sects as u64);
}

/// The sections as they are now. Valid until the config is changed or freed.
///
/// # Safety
/// `config` comes from [`xr_rs_config_new`], `out` can be written to.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_sections(config: *const Config, out: *mut Sections) {
    let all = (*config).sections();
    out.write(Sections { first: all.as_ptr(), count: all.len() as u32 });
}

/// The section with exactly this name, or null.
///
/// # Safety
/// `config` comes from [`xr_rs_config_new`], `name` is null or a C string.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_section(config: *const Config, name: *const c_char) -> *const Sect {
    (*config).section(bytes(name)).map_or(ptr::null(), |s| s)
}

/// The line with exactly this name, or null.
///
/// # Safety
/// `section` points to a section of a live config, `name` is null or a C string.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_line(section: *const Sect, name: *const c_char) -> *const Item {
    (*section).line(bytes(name)).map_or(ptr::null(), |i| i)
}

/// Section and line at once: `r_string`. The section's name may have capital letters. Null if one of them is missing.
///
/// # Safety
/// `config` comes from [`xr_rs_config_new`], both names are null or C strings.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_find(config: *const Config, section: *const c_char, name: *const c_char) -> *const Item {
    let found = (*config).section_any_case(bytes(section)).and_then(|s| s.line(bytes(name)));
    found.map_or(ptr::null(), |i| i)
}

/// The text of a line, for [`crate::weather_config::Config`]. A line that is `needed` is found as `r_string` does it,
/// and is empty after it was told that it is missing. Another one is null then, and its section has to have exactly this name.
///
/// # Safety
/// `config` comes from [`xr_rs_config_new`] or is null, both names are C strings.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_config_value(config: *const Config, section: *const c_char, name: *const c_char, needed: i32) -> *const c_char {
    let needed = needed != 0;
    let within = config.as_ref().and_then(|c| if needed { c.section_any_case(bytes(section)) } else { c.section(bytes(section)) });
    match within.and_then(|s| s.line(bytes(name))) {
        Some(line) if !line.second.value.is_null() => line.second.c_text(),
        None if !needed => ptr::null(),
        found => {
            if let (None, Some(engine)) = (found, ENGINE.get()) {
                (engine.missing)(section, name, within.is_some());
            }
            c"".as_ptr()
        }
    }
}

/// `r_string`: the text of a line that has to be there, or null if the line has no text.
unsafe fn needed<'a>(config: *const Config, section: *const c_char, name: *const c_char) -> Option<&'a SharedStr> {
    if bytes(section).is_empty() || bytes(name).is_empty() {
        let shown = |text: *const c_char| if text.is_null() { b"(null)" } else { bytes(text) };
        log(&[b"!![ERROR] CInifile::r_string: S = [", shown(section), b"], L = [", shown(name), b"]"].concat());
    }
    let within = (*config).section_any_case(bytes(section));
    let line = within.and_then(|s| s.line(bytes(name)));
    if let (None, Some(engine)) = (line, ENGINE.get()) {
        (engine.missing)(section, name, within.is_some());
    }
    line.map(|line| &line.second).filter(|text| !text.value.is_null())
}

/// # Safety
/// As for [`xr_rs_config_find`], and so for those that read numbers below.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_config_needed(config: *const Config, section: *const c_char, name: *const c_char) -> *const c_char {
    needed(config, section, name).map_or(ptr::null(), SharedStr::c_text)
}

pub unsafe fn xr_rs_config_int(config: *const Config, section: *const c_char, name: *const c_char) -> i32 {
    needed(config, section, name).map_or(0, |text| num::atoi(text.text()))
}

pub unsafe fn xr_rs_config_float(config: *const Config, section: *const c_char, name: *const c_char) -> f32 {
    needed(config, section, name).map_or(0.0, |text| num::atof(text.text()) as f32)
}

/// Numbers with commas between them. Those that are not there are 0.
pub unsafe fn xr_rs_config_floats(config: *const Config, section: *const c_char, name: *const c_char, to: *mut f32, count: u32) {
    let to = core::slice::from_raw_parts_mut(to, count as usize);
    to.fill(0.0);
    num::scan_floats(needed(config, section, name).map_or(b"", SharedStr::text), to);
}

/// `r_color`: red, green, blue and how much covers, which is 255 if it is not there
pub unsafe fn xr_rs_config_color(config: *const Config, section: *const c_char, name: *const c_char) -> u32 {
    let mut c = [0, 0, 0, 255];
    num::scan_ints(needed(config, section, name).map_or(b"", SharedStr::text), &mut c);
    let [r, g, b, a] = c.map(|x| x as u32 & 0xff);
    a << 24 | r << 16 | g << 8 | b
}

/// `r_bool`
pub unsafe fn xr_rs_config_is_on(config: *const Config, section: *const c_char, name: *const c_char) -> bool {
    let text = needed(config, section, name).map_or(b"" as &[u8], SharedStr::text);
    [b"on" as &[u8], b"yes", b"true", b"1"].iter().any(|on| text.eq_ignore_ascii_case(on))
}

/// Section and line at once, both with exactly these names: `line_exist`.
///
/// # Safety
/// As for [`xr_rs_config_find`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_has(config: *const Config, section: *const c_char, name: *const c_char) -> i32 {
    (*config).section(bytes(section)).is_some_and(|s| s.line(bytes(name)).is_some()) as i32
}

/// Writes a line. 0, or a [`NotWritten`].
///
/// # Safety
/// `config` comes from [`xr_rs_config_new`], and no other thread uses it now. The texts are null or C strings.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_config_set(
    config: *mut Config,
    section: *const c_char,
    name: *const c_char,
    value: *const c_char,
    overwrite: i32,
) -> i32 {
    (*config).set_line(bytes(section), bytes(name), bytes(value), overwrite != 0).map_or_else(|why| why as i32, |()| 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_system::game::GameFile;

    /// The game's files in memory
    struct InMemory(ltx::MemoryFs);

    impl GameFiles for InMemory {
        fn exists(&self, _: Option<&CStr>, name: &[u8]) -> bool {
            self.0.get(name).is_some()
        }
        fn path_in(&self, _: &CStr, name: &[u8]) -> Vec<u8> {
            name.to_vec()
        }
        fn open(&self, path: &[u8]) -> Option<GameFile> {
            self.0.get(path).map(|data| data.to_vec().into())
        }
        fn list(&self, folder: &[u8], mask: &[u8]) -> Vec<Vec<u8>> {
            ltx::Host::file_list(&mut self.0.clone(), folder, mask)
        }
    }

    unsafe extern "C" fn make(node: *mut c_void, text: *mut c_char, hash: u64, len: u32) {
        node.cast::<StrValue>().write(StrValue { spare: 0, text, hash, len });
    }

    #[test]
    fn through_the_c_interface() {
        let mut fs = ltx::MemoryFs::new();
        fs.add(b"c:\\g\\system.ltx", b"#include \"inc.ltx\"\r\n[b]:a\r\nk = 1\r\nflag\r\n");
        fs.add(b"c:\\g\\inc.ltx", b"[a]\r\nk = 0\r\nlist = x, y\r\n");
        fs.add(b"c:\\g\\mod_system_m.ltx", b"![b]\r\n>list = z\r\n!![a]\r\n");
        let files: &'static InMemory = Box::leak(Box::new(InMemory(fs)));
        let strings = Strings::new(size_of::<StrValue>(), make);
        unsafe {
            let new = || xr_rs_config_new(&strings, ptr::null());
            let lines = |config: *const Config, section: &CStr| -> Vec<(Vec<u8>, Option<Vec<u8>>, Vec<u8>)> {
                let s = xr_rs_config_section(config, section.as_ptr());
                let text = |t: &SharedStr| t.text().to_vec();
                (*s).lines().iter().map(|i| (text(&i.first), (!i.second.value.is_null()).then(|| text(&i.second)), text(&i.filename))).collect()
            };
            let c = new();
            let name = b"c:\\g\\system.ltx";
            assert_eq!((*c).open(files, name), Ok(true));
            // [a] was deleted by the mod file after [b] inherited from it
            let mut all = Sections { first: ptr::null(), count: 0 };
            xr_rs_config_sections(c, &mut all);
            assert_eq!(all.count, 1);
            let of = |name: &[u8], value: Option<&[u8]>, file: &[u8]| (name.to_vec(), value.map(<[u8]>::to_vec), file.to_vec());
            let first = vec![
                of(b"flag", None, b"inc.ltx"),
                of(b"k", Some(b"1"), b"inc.ltx"),
                of(b"list", Some(b"x,y,z"), b"mod_system_m.ltx"),
            ];
            assert_eq!(lines(c, c"b"), first);

            // Another config of the same file has its own lines once one is written
            let empty: &'static InMemory = Box::leak(Box::new(InMemory(ltx::MemoryFs::new())));
            let other = new();
            assert_eq!((*other).open(empty, b"c:\\G\\system.ltx"), Ok(true));
            assert_eq!(xr_rs_config_set(other, c"b".as_ptr(), c"k".as_ptr(), c"2".as_ptr(), 1), 0);
            assert_eq!((*xr_rs_config_find(other, c"B".as_ptr(), c"k".as_ptr())).second.text(), b"2");
            assert_eq!(lines(c, c"b"), first);
            Config::forget(name);
            assert_eq!((*other).open(empty, name), Ok(false));

            // A mistake comes back as a text
            let bad = b"[a]\n[a]\n";
            assert!(bytes(xr_rs_config_load(&mut *c, bad.as_ptr(), 8, ptr::null())).starts_with(b"[DLTX] Duplicate section 'a' wasn't"));
            assert!(xr_rs_config_load(&mut *c, bad.as_ptr(), 4, ptr::null()).is_null());
            xr_rs_config_free(c);
            xr_rs_config_free(other);
        }
    }
}

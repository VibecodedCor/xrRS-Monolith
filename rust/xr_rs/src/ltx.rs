//! Config (`.ltx`) loader with the DLTX mod rules.
//!
//! A port of `CInifile::Load` and its helpers in `xrCore/Xr_ini.cpp` (of the original engine). It turns a root config
//! file, everything it `#include`s and every `mod_<name>_*.ltx` next to it into the final list
//! of sections that the game reads its settings from.
//!
//! The port follows the C++ line by line on purpose, quirks included, because mods depend on
//! the exact result. Where the C++ stopped the game with an error, [`load`] returns an [`Error`]
//! and the game stops with its text.
//!
//! Strings are byte strings: config files are not UTF-8 (most are Windows-1251).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

pub use crate::file_system::index::LeadBytes;
use crate::ltx_mod_names::is_for_me;

/// Size of the engine's line buffer (`MezzStringBuffer`). A line or a quoted value that does
/// not fit stops the C++ loader.
pub const LINE_BUFFER: usize = 4096;
/// Size of the engine's `string_path`.
pub const PATH_BUFFER: usize = 520;
/// The value that marks a key as deleted (`!key` in a mod file).
pub const DLTX_DELETE: &[u8] = b"DLTX_DELETE";

/// Deepest chain of `#include`s. A file that includes itself gets here; in the C++ it used up the stack.
const MAX_INCLUDE_NESTING: u32 = 200;

/// An interned string, the counterpart of the engine's `shared_str`: two are equal exactly
/// when their text is equal, and [`Sym::NULL`] (no string) differs from the empty string.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Sym(u32);

impl Sym {
    pub const NULL: Sym = Sym(u32::MAX);

    pub fn is_null(self) -> bool {
        self == Sym::NULL
    }

    /// Index into [`Ltx::strings`], or `None` for [`Sym::NULL`].
    pub fn index(self) -> Option<usize> {
        if self.is_null() {
            None
        } else {
            Some(self.0 as usize)
        }
    }
}

#[derive(Default)]
struct Interner {
    map: HashMap<Arc<[u8]>, u32>,
    strs: Vec<Arc<[u8]>>,
}

impl Interner {
    fn intern(&mut self, s: &[u8]) -> Sym {
        if let Some(&i) = self.map.get(s) {
            return Sym(i);
        }
        let i = self.strs.len() as u32;
        let a: Arc<[u8]> = Arc::from(s);
        self.strs.push(a.clone());
        self.map.insert(a, i);
        Sym(i)
    }

    /// Text of a string; the null string reads as empty.
    fn get(&self, s: Sym) -> &[u8] {
        match self.strs.get(s.0 as usize) {
            Some(a) => a,
            None => b"",
        }
    }
}

/// One `key = value` line of a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// The key.
    pub first: Sym,
    /// The value; [`Sym::NULL`] when the line had none.
    pub second: Sym,
    /// Lower-case name of the file the line came from.
    pub filename: Sym,
    /// Load depth of that file: 0 for the root file, +1 per `#include`, -200, -400, … for mod
    /// files. Lower wins.
    pub depth: i32,
    /// Position of the line within its section while loading. Higher wins at equal depth.
    pub insertion_index: u32,
}

impl Item {
    const EMPTY: Item =
        Item { first: Sym::NULL, second: Sym::NULL, filename: Sym::NULL, depth: 0, insertion_index: 0 };
}

/// A finished section: its items are sorted by key and hold one entry per key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub name: Sym,
    pub items: Vec<Item>,
}

/// A loaded config: sections sorted by name.
#[derive(Clone, Debug)]
pub struct Ltx {
    /// Every string the sections refer to. Index with [`Sym::index`].
    pub strings: Vec<Arc<[u8]>>,
    pub sections: Vec<Section>,
    /// Lines the C++ loader writes to the game log while loading, in order.
    pub messages: Vec<Vec<u8>>,
}

impl Ltx {
    /// Text of a string, `None` for the null string.
    pub fn str(&self, s: Sym) -> Option<&[u8]> {
        s.index().and_then(|i| self.strings.get(i)).map(|a| &a[..])
    }

    /// Finds a section by its (lower-case) name.
    pub fn section(&self, name: &[u8]) -> Option<&Section> {
        self.sections
            .binary_search_by(|s| self.str(s.name).unwrap_or(b"").cmp(name))
            .ok()
            .map(|i| &self.sections[i])
    }

    /// Finds a key in a section.
    pub fn item(&self, section: &[u8], key: &[u8]) -> Option<&Item> {
        let s = self.section(section)?;
        s.items.binary_search_by(|i| self.str(i.first).unwrap_or(b"").cmp(key)).ok().map(|i| &s.items[i])
    }
}

/// What the loader needs from the game's file system.
pub trait Host {
    /// `FS.r_open(path)`: the whole file, or `None` when it does not exist.
    fn open(&mut self, path: &[u8]) -> Option<Vec<u8>>;
    /// `FS.file_list(set, dir, FS_ListFiles, mask)`: matching file names relative to `dir`, in
    /// the order the engine's set holds them (sorted by name).
    fn file_list(&mut self, dir: &[u8], mask: &[u8]) -> Vec<Vec<u8>>;
}

/// How the root file was opened.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// `CInifile::m_file_name`: full path of the root file, empty when it was loaded from memory.
    /// Mod files are only searched for when this is set.
    pub file_name: &'a [u8],
    /// Folder that `#include`s of the root file are relative to. `None` or empty forbids includes.
    pub path: Option<&'a [u8]>,
    /// The engine's `print_dltx_warnings` switch.
    pub print_warnings: bool,
    /// Not on systems with one-byte characters.
    pub lead_bytes: Option<&'a LeadBytes>,
}

/// Why a file was not loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A line does not fit the engine's line buffer. How it begins.
    LineTooLong(Vec<u8>),
    /// `#include` in a file that was loaded without a folder.
    IncludeWithoutPath,
    /// An included file does not exist.
    IncludeNotFound(Vec<u8>),
    /// A section header without `]`.
    BadSection(Vec<u8>),
    /// The same section defined twice without `!`.
    DuplicateSection { name: Vec<u8>, first_file: Vec<u8> },
    /// A quoted value that never closes, or grows past the line buffer.
    OddQuotes { section: Vec<u8>, name: Vec<u8> },
    /// Sections that inherit from each other in a circle: the way round.
    CyclicParents { name: Vec<u8>, way: Vec<Vec<u8>> },
    /// Includes nested deeper than the engine's stack allows.
    IncludeTooDeep,
    /// A path that does not fit the engine's path buffer.
    PathTooLong(Vec<u8>),
}

impl Error {
    /// The text for the player. Names are in the encoding of the config.
    pub fn text(&self) -> Vec<u8> {
        match self {
            Error::LineTooLong(start) => {
                [format!("A line is longer than {} letters: ", LINE_BUFFER - 2).as_bytes(), start].concat()
            }
            Error::IncludeWithoutPath => b"#include in a config that was loaded without a folder".to_vec(),
            Error::IncludeNotFound(name) => [b"Can't find include file: ", &name[..]].concat(),
            Error::BadSection(line) => [b"Bad ini section found: ", &line[..]].concat(),
            Error::DuplicateSection { name, first_file } => [
                b"[DLTX] Duplicate section '",
                &name[..],
                b"' wasn't marked as an override.\n\nOverride section by prefixing it with '!' (![",
                name,
                b"]) or give it a unique name.\n\nThe section is already in \"",
                first_file,
                b"\".",
            ]
            .concat(),
            Error::OddQuotes { section, name } => [
                b"Incorrect inifile format: section[",
                &section[..],
                b"], variable[",
                name,
                b"]. Odd number of quotes (\") found, but should be even.",
            ]
            .concat(),
            Error::CyclicParents { name, way } => {
                [b"[DLTX] Section '", &name[..], b"' has cyclical dependencies. Cycle loop ", &way.join(&b" -> "[..])].concat()
            }
            Error::IncludeTooDeep => b"Too many files that include each other. Does one include itself?".to_vec(),
            Error::PathTooLong(path) => [b"The path of an included file is too long: ", &path[..]].concat(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&String::from_utf8_lossy(&self.text()))
    }
}

impl std::error::Error for Error {}

// ---------------------------------------------------------------------------------------------
// Small string helpers, each named after the C++ it stands for.

/// `isspace` in the C locale.
fn is_space(c: u8) -> bool {
    c == b' ' || (9..=13).contains(&c)
}

/// `_Trim`: drops bytes up to and including the space character from both ends.
pub(crate) fn trim(s: &[u8]) -> &[u8] {
    let start = s.iter().position(|&c| c > b' ').unwrap_or(s.len());
    let end = s.iter().rposition(|&c| c > b' ').map_or(start, |i| i + 1);
    &s[start..end]
}

/// `trim` from mezz_stringbuffer: drops space, tab, line feed, carriage return, form feed and
/// vertical tab from both ends.
fn trim_std(s: &[u8]) -> &[u8] {
    let ws = |c: &u8| matches!(*c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c | 0x0b);
    let start = s.iter().position(|c| !ws(c)).unwrap_or(s.len());
    let end = s.iter().rposition(|c| !ws(c)).map_or(start, |i| i + 1);
    &s[start..end]
}

fn find(s: &[u8], c: u8) -> Option<usize> {
    s.iter().position(|&b| b == c)
}

fn find_sub(s: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || s.len() < needle.len() {
        return None;
    }
    s.windows(needle.len()).position(|w| w == needle)
}

fn lower(s: &[u8]) -> Vec<u8> {
    s.to_ascii_lowercase()
}

/// `_parse`: removes white space outside quotes. Returns the text and whether it ends inside
/// an open quote.
pub(crate) fn parse_value(src: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(src.len());
    let mut inside = false;
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        if is_space(c) {
            if inside {
                out.push(c);
                i += 1;
                continue;
            }
            while i < src.len() && is_space(src[i]) {
                i += 1;
            }
            continue;
        } else if c == b'"' {
            inside = !inside;
        }
        out.push(c);
        i += 1;
    }
    (out, inside)
}

/// `_GetItemCount`.
pub(crate) fn get_item_count(src: &[u8], sep: u8) -> usize {
    let mut cnt = 0;
    if !src.is_empty() {
        let mut res = 0usize;
        let mut last = 0usize;
        while let Some(p) = find(&src[res..], sep) {
            res += p + 1;
            last = res;
            cnt += 1;
            if src.get(res) == Some(&sep) {
                break;
            }
        }
        if last < src.len() {
            cnt += 1;
        }
    }
    cnt
}

/// `_GetItem` with the default (empty) fallback and trimming. `None` when the item does not fit
/// a buffer of `dst_size` bytes, which the C++ would silently cut short.
pub(crate) fn get_item(src: &[u8], index: usize, sep: u8, dst_size: usize) -> Option<&[u8]> {
    // _SetPos
    let mut res = 0usize;
    let mut found = true;
    for _ in 0..index {
        match find(&src[res..], sep) {
            Some(p) => res += p + 1,
            None => {
                found = false;
                break;
            }
        }
    }
    if !found {
        return Some(b"");
    }
    // _CopyVal
    let rest = &src[res..];
    let n = find(rest, sep).unwrap_or(rest.len());
    if n > dst_size.saturating_sub(1) {
        return None;
    }
    Some(trim(&rest[..n]))
}

/// `getFilename` followed by `trimCopy` and `toLowerCaseCopy`: the last non-empty piece of a
/// path split at backslashes.
fn item_filename(current: &[u8]) -> Vec<u8> {
    let last = current.split(|&c| c == b'\\' || c == b'\n').rfind(|p| !p.is_empty()).unwrap_or(b"");
    lower(trim_std(last))
}

/// The pieces `_splitpath` cuts a path into.
struct SplitPath<'a> {
    drive: &'a [u8],
    dir: &'a [u8],
    fname: &'a [u8],
    ext: &'a [u8],
}

fn splitpath<'a>(path: &'a [u8], lead: Option<&LeadBytes>) -> SplitPath<'a> {
    let (drive, rest) = if path.len() >= 2 && path[1] == b':' { path.split_at(2) } else { (&path[..0], path) };
    let mut last_slash = None;
    let mut dot = None;
    let mut second_byte = false;
    for (i, &c) in rest.iter().enumerate() {
        if std::mem::take(&mut second_byte) {
            continue;
        }
        if lead.is_some_and(|l| l[c as usize]) {
            second_byte = true;
        } else if c == b'/' || c == b'\\' {
            last_slash = Some(i + 1);
        } else if c == b'.' {
            dot = Some(i);
        }
    }
    let (dir, name) = match last_slash {
        Some(i) => rest.split_at(i),
        None => (&rest[..0], rest),
    };
    let dir_len = dir.len();
    let (fname, ext) = match dot {
        Some(d) if d >= dir_len => name.split_at(d - dir_len),
        _ => (name, &name[..0]),
    };
    SplitPath { drive, dir, fname, ext }
}

/// Line reader with the rules of `IReader::r_string`.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn eof(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn is_term(c: u8) -> bool {
        c == 13 || c == 10
    }

    /// `advance_term_string`: always takes one byte, then runs up to the next line end and
    /// swallows every line-end byte after it.
    fn advance_term_string(&mut self) -> usize {
        let mut sz = 0;
        while !self.eof() {
            self.pos += 1;
            sz += 1;
            if !self.eof() && Self::is_term(self.data[self.pos]) {
                while !self.eof() && Self::is_term(self.data[self.pos]) {
                    self.pos += 1;
                }
                break;
            }
        }
        sz
    }

    /// `r_string(dest, tgt_sz)`: the next line, cut at a NUL byte if it holds one.
    fn r_string(&mut self, tgt_sz: usize) -> Result<&'a [u8], Error> {
        let start = self.pos;
        let sz = self.advance_term_string();
        if sz >= tgt_sz - 1 {
            return Err(Error::LineTooLong(self.data[start..start + 100].to_vec()));
        }
        let raw = &self.data[start..start + sz];
        let n = find(raw, 0).unwrap_or(raw.len());
        Ok(&raw[..n])
    }

    /// `is_empty_line_now`: the line just read was followed by an empty line (CR LF CR LF).
    fn is_empty_line_now(&self) -> bool {
        self.pos >= 4 && self.pos <= self.data.len() && &self.data[self.pos - 4..self.pos] == b"\r\n\r\n"
    }
}

/// `MergeParentSet`: applies a list of parents (`name` adds, `!name` removes) to another.
fn merge_parent_set(strs: &Interner, base: &mut Vec<Sym>, over: &[Sym], include_removers: bool) {
    for &cur in over {
        let text = strs.get(cur);
        let is_removal = text.first() == Some(&b'!');
        let stale: Vec<u8> = if is_removal { text[1..].to_vec() } else { [b"!", text].concat() };
        base.retain(|&x| strs.get(x) != &stale[..]);
        if include_removers || !is_removal {
            base.push(cur);
        }
    }
}

/// `SortAndFilterSection`: one item per key; the lowest depth wins, then the latest line.
fn sort_and_filter(strs: &Interner, data: &mut Vec<Item>) {
    if data.len() < 2 {
        return;
    }
    data.sort_by(|a, b| {
        strs.get(a.first)
            .cmp(strs.get(b.first))
            .then(a.depth.cmp(&b.depth))
            .then(b.insertion_index.cmp(&a.insertion_index))
    });
    data.dedup_by(|later, kept| later.first == kept.first);
}

/// `MergeSections`: merges two key-sorted lists, the second one winning.
fn merge_sections(
    strs: &Interner,
    base: &[Item],
    over: &[Item],
    deleted: &mut HashSet<Sym>,
    merging_base_and_mod: bool,
    dltx_delete: Sym,
) -> Vec<Item> {
    let mut result = Vec::with_capacity(base.len() + over.len());
    let (mut b, mut o) = (0, 0);
    while b < base.len() || o < over.len() {
        if b == base.len() {
            if over[o].second == dltx_delete {
                if merging_base_and_mod {
                    deleted.insert(over[o].first);
                }
            } else {
                result.push(over[o]);
            }
            o += 1;
            continue;
        }
        if o == over.len() {
            result.push(base[b]);
            b += 1;
            continue;
        }
        match strs.get(base[b].first).cmp(strs.get(over[o].first)) {
            std::cmp::Ordering::Less => {
                result.push(base[b]);
                b += 1;
            }
            std::cmp::Ordering::Greater => {
                if over[o].second == dltx_delete {
                    if merging_base_and_mod {
                        deleted.insert(over[o].first);
                    }
                } else {
                    result.push(over[o]);
                }
                o += 1;
            }
            std::cmp::Ordering::Equal => {
                if over[o].second == dltx_delete {
                    if merging_base_and_mod {
                        deleted.insert(over[o].first);
                    } else {
                        result.push(base[b]);
                    }
                } else {
                    result.push(over[o]);
                }
                o += 1;
                b += 1;
            }
        }
    }
    result
}

/// `split_list`: comma-separated entries, trimmed, empty ones dropped.
fn split_list(s: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    if s.is_empty() {
        return v;
    }
    for part in s.split(|&c| c == b',') {
        let start = part.iter().position(|&c| !is_space(c)).unwrap_or(part.len());
        let end = part.iter().rposition(|&c| !is_space(c)).map_or(start, |i| i + 1);
        if start < end {
            v.push(&part[start..end]);
        }
    }
    v
}

/// The `>key = a, b` and `<key = a` list changes of one section, applied to its merged items.
fn apply_list_changes(strs: &mut Interner, current: Vec<Item>, mods: &mut [Item], deleted: &HashSet<Sym>) -> Vec<Item> {
    // keys start with '>' or '<', so they are never empty
    fn key<'a>(strs: &'a Interner, it: &Item) -> &'a [u8] {
        strs.get(it.first).get(1..).unwrap_or(b"")
    }
    mods.sort_by(|a, b| key(strs, a).cmp(key(strs, b)).then(a.insertion_index.cmp(&b.insertion_index)));

    let mut result = Vec::with_capacity(current.len() + mods.len());
    let (mut di, mut mi) = (0, 0);
    while di < current.len() || mi < mods.len() {
        if mi < mods.len() && mods[mi].second.is_null() {
            mi += 1;
            continue;
        }
        let active: Sym = if mi < mods.len() && di < current.len() {
            let mod_key = key(strs, &mods[mi]).to_vec();
            if strs.get(current[di].first) <= &mod_key[..] {
                current[di].first
            } else {
                strs.intern(&mod_key)
            }
        } else if mi < mods.len() {
            let mod_key = key(strs, &mods[mi]).to_vec();
            strs.intern(&mod_key)
        } else {
            current[di].first
        };
        let existing = di < current.len() && current[di].first == active;

        if mi < mods.len() && key(strs, &mods[mi]) == strs.get(active) {
            let mut working = Item::EMPTY;
            let mut exists_in_output = false;
            if existing {
                working = current[di];
                exists_in_output = true;
                di += 1;
            } else if !deleted.contains(&active) {
                working.first = active;
                working.second = strs.intern(b"");
                exists_in_output = true;
            }
            while mi < mods.len() && key(strs, &mods[mi]) == strs.get(active) {
                if exists_in_output && !mods[mi].second.is_null() {
                    let op = strs.get(mods[mi].first).first().copied();
                    let joined = {
                        let mut items = split_list(strs.get(working.second));
                        let changes = split_list(strs.get(mods[mi].second));
                        if op == Some(b'>') {
                            items.extend_from_slice(&changes);
                        } else if op == Some(b'<') {
                            items.retain(|e| !changes.contains(e));
                        }
                        items.join(&b","[..])
                    };
                    working.second = strs.intern(&joined);
                    working.filename = mods[mi].filename;
                }
                mi += 1;
            }
            if exists_in_output && !strs.get(working.second).is_empty() {
                result.push(working);
            }
        } else if existing {
            result.push(current[di]);
            di += 1;
        } else {
            // cannot happen: the active key always belongs to an item or to a change
            break;
        }
    }
    result
}

#[derive(Default)]
struct Sect {
    name: Sym,
    /// Of a base section: the file being read at its end.
    file: Sym,
    data: Vec<Item>,
}

impl Default for Sym {
    fn default() -> Self {
        Sym::NULL
    }
}

#[derive(Default)]
struct Evaluations {
    resolved: HashMap<Sym, Rc<Vec<Item>>>,
}

/// A section whose parents are being put together.
struct Unfinished {
    name: Sym,
    parents: Vec<Sym>,
    /// How many of them are in `inherited`.
    done: usize,
    inherited: Vec<Item>,
    deleted: HashSet<Sym>,
}

struct Loader<'h> {
    host: &'h mut dyn Host,
    strs: Interner,
    file_name: Vec<u8>,
    print_warnings: bool,
    lead: Option<&'h LeadBytes>,
    /// The engine keeps one shared buffer for "the file being read". It is set when a file is
    /// opened and never set back, so lines after an `#include` carry the included file's name.
    current_file_name: Vec<u8>,
    base: HashMap<Sym, Sect>,
    over: HashMap<Sym, Sect>,
    base_parents: HashMap<Sym, Vec<Sym>>,
    over_parents: HashMap<Sym, Vec<Sym>>,
    modify: HashMap<Sym, Vec<Item>>,
    to_delete: Vec<Sym>,
    over_files: HashMap<Sym, Vec<Sym>>,
    messages: Vec<Vec<u8>>,
    dltx_delete: Sym,
}

impl<'h> Loader<'h> {
    fn msg(&mut self, parts: &[&[u8]]) {
        self.messages.push(parts.concat());
    }

    /// `insert_item`.
    fn insert_item(strs: &Interner, modify: &mut HashMap<Sym, Vec<Item>>, tgt: &mut Sect, mut item: Item) {
        if matches!(strs.get(item.first).first(), Some(b'>') | Some(b'<')) {
            let list = modify.entry(tgt.name).or_default();
            item.insertion_index = list.len() as u32 + 1;
            list.push(item);
            return;
        }
        item.insertion_index = tgt.data.len() as u32;
        tgt.data.push(item);
    }

    /// `StashCurrentSection`.
    fn stash(&mut self, cur_base: &mut Option<Sect>, cur_over: &mut Option<Sect>) -> Result<(), Error> {
        if let Some(mut b) = cur_base.take() {
            if let Some(first) = self.base.get(&b.name) {
                let text = |s: Sym| self.strs.get(s).to_vec();
                return Err(Error::DuplicateSection { name: text(b.name), first_file: text(first.file) });
            }
            b.file = self.strs.intern(&self.current_file_name);
            self.base.insert(b.name, b);
        }
        if let Some(o) = cur_over.take() {
            let file = self.strs.intern(&self.current_file_name);
            let files = self.over_files.entry(o.name).or_default();
            if !files.contains(&file) {
                files.push(file);
            }
            match self.over.get_mut(&o.name) {
                Some(existing) => {
                    for mut item in o.data {
                        item.insertion_index = existing.data.len() as u32;
                        existing.data.push(item);
                    }
                }
                None => {
                    self.over.insert(o.name, o);
                }
            }
        }
        Ok(())
    }

    /// `loadFile`.
    fn load_file(&mut self, full: &[u8], inc_path: &[u8], name: &[u8], depth: i32, nesting: u32) -> Result<(), Error> {
        let data = match self.host.open(full) {
            Some(d) => d,
            None => return Err(Error::IncludeNotFound(name.to_vec())),
        };
        if name.len() >= PATH_BUFFER {
            return Err(Error::PathTooLong(name.to_vec()));
        }
        self.current_file_name = name.to_vec();
        self.ltx_load(&data, Some(inc_path), false, depth, nesting + 1)
    }

    /// The mod files of the root file, loaded once the root file itself has been read.
    fn load_mod_files(&mut self, nesting: u32) -> Result<(), Error> {
        let file_name = self.file_name.clone();
        let sp = splitpath(&file_name, self.lead);
        let file_path = [sp.drive, sp.dir].concat();
        let ambiguous = self.host.file_list(&file_path, &[sp.fname, b"_*.ltx"].concat());
        let mods = self.host.file_list(&file_path, &[b"mod_", sp.fname, b"_*.ltx"].concat());
        let mut d: i32 = -200;
        for m in &mods {
            if !is_for_me(&ambiguous, m) {
                continue;
            }
            self.load_file(&[&file_path[..], m].concat(), &file_path, m, d, nesting)?;
            d = d.saturating_sub(200);
        }
        Ok(())
    }

    /// An `#include "name"` line.
    fn include(&mut self, line: &[u8], path: Option<&[u8]>, depth: i32, nesting: u32) -> Result<(), Error> {
        let path = match path {
            Some(p) if !p.is_empty() => p,
            _ => return Err(Error::IncludeWithoutPath),
        };
        let inc_name = get_item(line, 1, b'"', PATH_BUFFER).ok_or_else(|| Error::PathTooLong(line.to_vec()))?;
        let full = [path, inc_name].concat();
        if full.len() >= PATH_BUFFER {
            return Err(Error::PathTooLong(full));
        }
        let sp = splitpath(&full, self.lead);
        // `_splitpath` without sizes assumes a folder buffer of _MAX_DIR (256) bytes and gives
        // back nothing at all when the folder does not fit
        let inc_path = if sp.dir.len() < 256 { [sp.drive, sp.dir].concat() } else { Vec::new() };
        if find_sub(inc_name, b"*.ltx").is_some() {
            let names = self.host.file_list(&inc_path, inc_name);
            for name in &names {
                let full = [&inc_path[..], name].concat();
                if full.len() >= PATH_BUFFER {
                    return Err(Error::PathTooLong(full));
                }
                self.load_file(&full, &inc_path, name, depth + 1, nesting)?;
            }
            Ok(())
        } else {
            self.load_file(&full, &inc_path, inc_name, depth + 1, nesting)
        }
    }

    /// `LTXLoad`: reads one file into the base and override tables.
    fn ltx_load(&mut self, data: &[u8], path: Option<&[u8]>, is_root: bool, depth: i32, nesting: u32) -> Result<(), Error> {
        if nesting > MAX_INCLUDE_NESTING {
            return Err(Error::IncludeTooDeep);
        }
        let mut f = Reader { data, pos: 0 };
        let mut cur_base: Option<Sect> = None;
        let mut cur_over: Option<Sect> = None;
        let mut has_loaded_mod_files = false;
        let mut marked_for_create: Vec<Sym> = Vec::new();

        while !f.eof() || (is_root && !has_loaded_mod_files) {
            if f.eof() {
                self.stash(&mut cur_base, &mut cur_over)?;
                has_loaded_mod_files = true;
                if !self.file_name.is_empty() {
                    self.load_mod_files(nesting)?;
                }
                continue;
            }
            let current_line = trim(f.r_string(LINE_BUFFER)?);

            // comment: ';' or "//", unless it sits between the first pair of quotes
            let mut line = current_line;
            let mut comm = find(line, b';');
            if let Some(c1) = find(line, b'/') {
                if line.get(c1 + 1) == Some(&b'/') && comm.is_none_or(|c| c1 < c) {
                    comm = Some(c1);
                }
            }
            if let Some(c) = comm {
                let mut in_quot = false;
                if let Some(q1) = find(line, b'"') {
                    if q1 < c {
                        if let Some(q2) = find(&line[q1 + 1..], b'"') {
                            if q1 + 1 + q2 > c {
                                in_quot = true;
                            }
                        }
                    }
                }
                if !in_quot {
                    line = &line[..c];
                }
            }
            let line = trim(line);

            let is_override = line.starts_with(b"![");
            let is_safe_override = line.starts_with(b"@[");
            let is_mod_section = is_override || is_safe_override;

            if line.first() == Some(&b'#') && find_sub(line, b"#include").is_some() {
                self.include(line, path, depth, nesting)?;
            } else if line.starts_with(b"!![") {
                // delete a section
                self.stash(&mut cur_base, &mut cur_over)?;
                let end = find(line, b']').unwrap_or(line.len());
                let sec_name = lower(line.get(3..end).unwrap_or(b""));
                let file_name = self.file_name.clone();
                self.msg(&[b"[DLTX] [", &file_name, b"] Encountered ", line, b", mark section to delete"]);
                let sym = self.strs.intern(&sec_name);
                if !self.to_delete.contains(&sym) {
                    self.to_delete.push(sym);
                }
            } else if line.first() == Some(&b'[') || is_mod_section {
                // a new section
                self.stash(&mut cur_base, &mut cur_over)?;
                let start = if is_mod_section { 2 } else { 1 };
                let end = match find(line, b']') {
                    Some(e) => e,
                    None => return Err(Error::BadSection(line.to_vec())),
                };
                let sec_name = lower(line.get(start..end).unwrap_or(b""));
                let name = self.strs.intern(&sec_name);

                if is_safe_override && !is_override && !self.base.contains_key(&name) && !marked_for_create.contains(&name) {
                    marked_for_create.push(name);
                }
                if is_mod_section {
                    cur_over = Some(Sect { name, ..Sect::default() });
                } else {
                    cur_base = Some(Sect { name, ..Sect::default() });
                }

                // parents after "]:"
                if let Some(p) = find_sub(line, b"]:") {
                    let inherited = &line[p + 2..];
                    let mut parents = Vec::new();
                    for i in 0..get_item_count(inherited, b',') {
                        let item = get_item(inherited, i, b',', LINE_BUFFER).unwrap_or(b"");
                        parents.push(self.strs.intern(item));
                    }
                    let map = if is_mod_section { &mut self.over_parents } else { &mut self.base_parents };
                    merge_parent_set(&self.strs, map.entry(name).or_default(), &parents, true);
                }
            } else if !line.is_empty() && line[0] != b';' {
                // name = value
                let is_delete = line[0] == b'!';
                let rest = &line[is_delete as usize..];
                let name: &[u8];
                let mut value: Vec<u8> = Vec::new();
                if let Some(eq) = find(rest, b'=') {
                    name = trim(&rest[..eq]);
                    // When '=' is the very first character, the C++ trims the empty name in place
                    // and that wipes the first byte of the value, leaving it empty.
                    let mut value_raw: Vec<u8> = if eq == 0 { Vec::new() } else { rest[eq + 1..].to_vec() };
                    let (parsed, mut inside) = parse_value(&value_raw);
                    value = parsed;
                    // an open quote: the value runs on over the next lines
                    let odd_quotes = |strs: &Interner| {
                        let section = cur_base.as_ref().or(cur_over.as_ref()).map_or(&b"unknown"[..], |s| strs.get(s.name));
                        Err(Error::OddQuotes { section: section.to_vec(), name: name.to_vec() })
                    };
                    while inside {
                        if value_raw.len() + 2 >= LINE_BUFFER {
                            return odd_quotes(&self.strs);
                        }
                        value_raw.extend_from_slice(b"\r\n");
                        let add = f.r_string(LINE_BUFFER)?;
                        if value_raw.len() + add.len() >= LINE_BUFFER {
                            return odd_quotes(&self.strs);
                        }
                        value_raw.extend_from_slice(add);
                        let (parsed, still_inside) = parse_value(&value_raw);
                        value = parsed;
                        inside = still_inside;
                        if inside && f.is_empty_line_now() {
                            if value_raw.len() + 2 >= LINE_BUFFER {
                                return odd_quotes(&self.strs);
                            }
                            value_raw.extend_from_slice(b"\r\n");
                        }
                    }
                } else {
                    name = trim(rest);
                }

                if name.is_empty() {
                    if self.print_warnings {
                        let current_file = self.current_file_name.clone();
                        self.msg(&[
                            b"~[DLTX] WARNING: Malformed line ",
                            current_line,
                            b" in file ",
                            &current_file,
                            b", can't get key name, skipping, section data might be altered unexpectedly",
                        ]);
                    }
                    continue;
                }
                let second = if is_delete {
                    self.dltx_delete
                } else if !value.is_empty() {
                    self.strs.intern(&value)
                } else {
                    Sym::NULL
                };
                let filename = item_filename(&self.current_file_name);
                let item = Item {
                    first: self.strs.intern(name),
                    second,
                    filename: self.strs.intern(&filename),
                    depth,
                    insertion_index: 0,
                };
                if let Some(b) = cur_base.as_mut() {
                    Self::insert_item(&self.strs, &mut self.modify, b, item);
                }
                if let Some(o) = cur_over.as_mut() {
                    Self::insert_item(&self.strs, &mut self.modify, o, item);
                }
            }
        }

        self.stash(&mut cur_base, &mut cur_over)?;

        // empty sections for "@[name]" overrides of sections nobody defined
        for name in marked_for_create {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.base.entry(name) {
                let file = self.strs.intern(&self.current_file_name);
                slot.insert(Sect { name, file, data: Vec::new() });
                let files = self.over_files.entry(name).or_default();
                if !files.contains(&file) {
                    files.push(file);
                }
            }
        }
        Ok(())
    }

    /// `EvaluateSection`: the final items of one section — its parents, then its own lines,
    /// then the mods' overrides and list changes.
    fn evaluate(&mut self, name: Sym, ev: &mut Evaluations) -> Result<(), Error> {
        if ev.resolved.contains_key(&name) {
            return Ok(());
        }
        // The C++ calls itself for each parent. This list keeps the stack small, however many there are.
        let mut open = vec![self.begin(name)];
        while let Some(last) = open.last_mut() {
            let name = last.name;
            let Some(&parent) = last.parents.get(last.done) else {
                let Some(finished) = open.pop() else { break };
                let items = self.finish(finished);
                ev.resolved.insert(name, Rc::new(items));
                continue;
            };
            if let Some(items) = ev.resolved.get(&parent) {
                last.inherited =
                    merge_sections(&self.strs, &last.inherited, items, &mut last.deleted, false, self.dltx_delete);
                last.done += 1;
                continue;
            }
            if !self.base.contains_key(&parent) {
                if self.print_warnings {
                    let what: &[u8] = if self.over.contains_key(&parent) {
                        b"' that is defined as Override. Creating parent for backwards compatibility."
                    } else {
                        b"'. Creating fallback empty parent section."
                    };
                    let how: &[u8] =
                        if self.over.contains_key(&parent) { b"' has parent '" } else { b"' inherits from non-existent section '" };
                    let (n, p) = (self.strs.get(name).to_vec(), self.strs.get(parent).to_vec());
                    let (file_name, current) = (self.file_name.clone(), self.current_file_name.clone());
                    self.msg(&[
                        b"~[DLTX] WARNING: Section '",
                        &n,
                        how,
                        &p,
                        what,
                        b" Check this file and its DLTX mods: ",
                        &file_name,
                        b", mod file ",
                        &current,
                    ]);
                }
                self.base.insert(parent, Sect { name: parent, ..Sect::default() });
            }
            if open.iter().any(|o| o.name == parent) {
                let way = open.iter().map(|o| self.strs.get(o.name).to_vec()).collect();
                return Err(Error::CyclicParents { name: self.strs.get(parent).to_vec(), way });
            }
            let next = self.begin(parent);
            open.push(next);
        }
        Ok(())
    }

    fn begin(&mut self, name: Sym) -> Unfinished {
        if let Some(over_parents) = self.over_parents.get(&name) {
            merge_parent_set(&self.strs, self.base_parents.entry(name).or_default(), over_parents, false);
        }
        let parents = self.base_parents.get(&name).cloned().unwrap_or_default();
        Unfinished { name, parents, done: 0, inherited: Vec::new(), deleted: HashSet::new() }
    }

    /// The section's own lines and those of the mods, over what it has inherited.
    fn finish(&mut self, section: Unfinished) -> Vec<Item> {
        let Unfinished { name, inherited, mut deleted, .. } = section;
        let mut base_and_mods: Vec<Item> = self.base.entry(name).or_default().data.clone();
        if let Some(o) = self.over.remove(&name) {
            base_and_mods = merge_sections(&self.strs, &base_and_mods, &o.data, &mut deleted, true, self.dltx_delete);
        }
        let mut current =
            merge_sections(&self.strs, &inherited, &base_and_mods, &mut deleted, false, self.dltx_delete);

        if let Some(mods) = self.modify.get_mut(&name) {
            if !mods.is_empty() {
                current = apply_list_changes(&mut self.strs, current, mods, &deleted);
            }
        }

        current.shrink_to_fit();
        current
    }
}

/// Loads a config: `data` is the root file's contents, `host` gives access to the files it
/// includes and to its mod files.
pub fn load(host: &mut dyn Host, data: &[u8], opts: &Options<'_>) -> Result<Ltx, Error> {
    load_or_explain(host, data, opts).map_err(|(error, _)| error)
}

/// [`load`], and the text for the player that also names the files if it fails.
pub fn load_or_explain(host: &mut dyn Host, data: &[u8], opts: &Options<'_>) -> Result<Ltx, (Error, Vec<u8>)> {
    let mut strs = Interner::default();
    let dltx_delete = strs.intern(DLTX_DELETE);
    let mut l = Loader {
        host,
        strs,
        file_name: opts.file_name.to_vec(),
        print_warnings: opts.print_warnings,
        lead: opts.lead_bytes,
        current_file_name: Vec::new(),
        base: HashMap::new(),
        over: HashMap::new(),
        base_parents: HashMap::new(),
        over_parents: HashMap::new(),
        modify: HashMap::new(),
        to_delete: Vec::new(),
        over_files: HashMap::new(),
        messages: Vec::new(),
        dltx_delete,
    };
    match finish_load(&mut l, data, opts) {
        Ok(ltx) => Ok(ltx),
        Err(error) => {
            let root: &[u8] = if opts.file_name.is_empty() { b"(a config in memory)" } else { opts.file_name };
            let text = [
                &error.text()[..],
                b"\n\nCheck this file and its DLTX mods:\n\"",
                root,
                b"\",\nfile that was read last \"",
                &l.current_file_name,
                b"\"",
            ];
            Err((error.clone(), text.concat()))
        }
    }
}

fn finish_load(l: &mut Loader<'_>, data: &[u8], opts: &Options<'_>) -> Result<Ltx, Error> {
    if opts.file_name.len() >= PATH_BUFFER {
        return Err(Error::PathTooLong(opts.file_name.to_vec()));
    }
    if !opts.file_name.is_empty() {
        let sp = splitpath(opts.file_name, opts.lead_bytes);
        l.current_file_name = [sp.fname, sp.ext].concat();
    }

    l.ltx_load(data, opts.path, true, 0, 0)?;

    for sect in l.base.values_mut() {
        sort_and_filter(&l.strs, &mut sect.data);
    }
    for sect in l.over.values_mut() {
        sort_and_filter(&l.strs, &mut sect.data);
    }

    // The C++ walks a hash table here, in no particular order; the result does not depend on it.
    let mut names: Vec<Sym> = l.base.keys().copied().collect();
    names.sort_unstable();
    let mut ev = Evaluations::default();
    for name in names {
        l.evaluate(name, &mut ev)?;
    }

    for s in std::mem::take(&mut l.to_delete) {
        let (file_name, text) = (l.file_name.clone(), l.strs.get(s).to_vec());
        l.msg(&[b"[DLTX] [", &file_name, b"] Found section ", &text, b" to delete"]);
        if ev.resolved.remove(&s).is_some() {
            l.msg(&[b"[DLTX] [", &file_name, b"] Deleting section ", &text]);
            if l.over.remove(&s).is_some() {
                l.msg(&[b"[DLTX] [", &file_name, b"] Deleting overrides for section ", &text]);
            }
        }
    }

    let mut sections: Vec<Section> = ev
        .resolved
        .into_iter()
        .map(|(name, items)| Section { name, items: Rc::try_unwrap(items).unwrap_or_else(|rc| (*rc).clone()) })
        .collect();
    sections.sort_by(|a, b| l.strs.get(a.name).cmp(l.strs.get(b.name)));

    if l.print_warnings && !l.over.is_empty() {
        let mut left: Vec<Sym> = l.over.keys().copied().collect();
        left.sort_unstable();
        for k in left {
            for f in l.over_files.get(&k).cloned().unwrap_or_default() {
                let (file_name, key, file) = (l.file_name.clone(), l.strs.get(k).to_vec(), l.strs.get(f).to_vec());
                l.msg(&[
                    b"~[DLTX] WARNING: Attemped to override section '",
                    &key,
                    b"', which doesn't exist. Ensure that a base section with the same name is loaded first. Check this file and its DLTX mods: ",
                    &file_name,
                    b", mod file ",
                    &file,
                ]);
            }
        }
    }

    // keep only the strings the result refers to
    let mut remap: HashMap<Sym, Sym> = HashMap::new();
    let mut strings: Vec<Arc<[u8]>> = Vec::new();
    let all = &l.strs.strs;
    let mut keep = |s: Sym| -> Sym {
        if s.is_null() {
            return s;
        }
        *remap.entry(s).or_insert_with(|| {
            strings.push(all[s.0 as usize].clone());
            Sym(strings.len() as u32 - 1)
        })
    };
    for sect in &mut sections {
        sect.name = keep(sect.name);
        for item in &mut sect.items {
            item.first = keep(item.first);
            item.second = keep(item.second);
            item.filename = keep(item.filename);
        }
    }

    Ok(Ltx { strings, sections, messages: std::mem::take(&mut l.messages) })
}

// ---------------------------------------------------------------------------------------------

/// The folder part of a path, as the engine cuts it with `_splitpath`: drive plus directory,
/// with the trailing slash.
pub fn folder_of(path: &[u8], lead: Option<&LeadBytes>) -> Vec<u8> {
    let sp = splitpath(path, lead);
    [sp.drive, sp.dir].concat()
}

/// `PatternMatch` from LocatorAPI_defs.cpp: `*` matches any run, `?` any one character.
pub fn pattern_match(s: &[u8], mask: &[u8]) -> bool {
    let at = |v: &[u8], i: usize| v.get(i).copied().unwrap_or(0);
    let (mut si, mut mi) = (0usize, 0usize);
    let (mut cp, mut mp) = (0usize, 0usize);
    while at(s, si) != 0 && at(mask, mi) != b'*' {
        if at(mask, mi) != at(s, si) && at(mask, mi) != b'?' {
            return false;
        }
        mi += 1;
        si += 1;
    }
    loop {
        if at(s, si) == 0 {
            while at(mask, mi) == b'*' {
                mi += 1;
            }
            return at(mask, mi) == 0;
        }
        if at(mask, mi) == b'*' {
            mi += 1;
            if at(mask, mi) == 0 {
                return true;
            }
            mp = mi;
            cp = si + 1;
            continue;
        }
        if at(mask, mi) == at(s, si) || at(mask, mi) == b'?' {
            mi += 1;
            si += 1;
            continue;
        }
        mi = mp;
        si = cp;
        cp += 1;
    }
}

/// `_GetItem(src, index, dst, separator, 0)` as `_SequenceToList` calls it: no default, no
/// trimming (the caller trims).
fn get_item_raw(src: &[u8], index: usize, sep: u8) -> &[u8] {
    let mut res = 0usize;
    for _ in 0..index {
        match find(&src[res..], sep) {
            Some(p) => res += p + 1,
            None => return b"",
        }
    }
    let rest = &src[res..];
    &rest[..find(rest, sep).unwrap_or(rest.len())]
}

/// The file listing rules of `CLocatorAPI::file_list` with `FS_ListFiles`, over a sorted list
/// of lower-case full paths: the folder is looked up exactly as given (not lower-cased), its
/// sub-folders are listed too, and masks are separated by commas.
fn list_files<'a>(names: impl Iterator<Item = &'a [u8]>, dir: &[u8], mask: &[u8]) -> Vec<Vec<u8>> {
    if dir.last() != Some(&b'\\') {
        return Vec::new();
    }
    let mut masks: Vec<&[u8]> = Vec::new();
    for i in 0..get_item_count(mask, b',') {
        let m = trim(get_item_raw(mask, i, b','));
        if !m.is_empty() {
            masks.push(m);
        }
    }
    let mut out = Vec::new();
    for name in names {
        if name.len() <= dir.len() || !name.starts_with(dir) {
            continue;
        }
        let entry = &name[dir.len()..];
        if !masks.is_empty() && !masks.iter().any(|m| pattern_match(entry, m)) {
            continue;
        }
        out.push(entry.to_vec());
    }
    out.sort();
    out
}

/// A [`Host`] over files held in memory, with the lookup rules of the engine's file system.
#[derive(Default, Clone)]
pub struct MemoryFs {
    files: std::collections::BTreeMap<Vec<u8>, Vec<u8>>,
}

impl MemoryFs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file under its full path (backslashes; stored lower-case).
    pub fn add(&mut self, path: &[u8], data: &[u8]) {
        self.files.insert(lower(path), data.to_vec());
    }

    pub fn get(&self, path: &[u8]) -> Option<&[u8]> {
        self.files.get(&lower(path)).map(|v| &v[..])
    }
}

impl Host for MemoryFs {
    fn open(&mut self, path: &[u8]) -> Option<Vec<u8>> {
        self.get(path).map(|d| d.to_vec())
    }

    fn file_list(&mut self, dir: &[u8], mask: &[u8]) -> Vec<Vec<u8>> {
        list_files(self.files.keys().map(|k| &k[..]), dir, mask)
    }
}

/// A [`Host`] over a folder on disk, for tools. Every file below `root` appears under
/// `prefix` + its path below `root`, lower-case and with backslashes, the way the engine sees
/// an unpacked `gamedata`. Files are read when they are opened.
pub struct DirFs {
    files: std::collections::BTreeMap<Vec<u8>, std::path::PathBuf>,
}

impl DirFs {
    pub fn new(root: &std::path::Path, prefix: &[u8]) -> std::io::Result<Self> {
        fn walk(fs: &mut DirFs, dir: &std::path::Path, rel: &[u8]) -> std::io::Result<()> {
            for e in std::fs::read_dir(dir)? {
                let e = e?;
                let name = e.file_name();
                let name = name.as_encoded_bytes();
                if e.file_type()?.is_dir() {
                    walk(fs, &e.path(), &[rel, name, b"\\"].concat())?;
                } else {
                    fs.files.insert(lower(&[rel, name].concat()), e.path());
                }
            }
            Ok(())
        }
        let mut fs = DirFs { files: Default::default() };
        walk(&mut fs, root, prefix)?;
        Ok(fs)
    }

    /// Hides a file from the game's view.
    pub fn remove(&mut self, path: &[u8]) {
        self.files.remove(&lower(path));
    }

    pub fn contains(&self, path: &[u8]) -> bool {
        self.files.contains_key(&lower(path))
    }
}

impl Host for DirFs {
    fn open(&mut self, path: &[u8]) -> Option<Vec<u8>> {
        std::fs::read(self.files.get(&lower(path))?).ok()
    }

    fn file_list(&mut self, dir: &[u8], mask: &[u8]) -> Vec<Vec<u8>> {
        list_files(self.files.keys().map(|k| &k[..]), dir, mask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs(files: &[(&str, &str)]) -> MemoryFs {
        let mut m = MemoryFs::new();
        for (p, d) in files {
            m.add(p.as_bytes(), d.as_bytes());
        }
        m
    }

    fn load_file(m: &mut MemoryFs, path: &str) -> Result<Ltx, Error> {
        let data = m.get(path.as_bytes()).expect("root file").to_vec();
        let sp = splitpath(path.as_bytes(), None);
        let dir = [sp.drive, sp.dir].concat();
        load(m, &data, &Options { file_name: path.as_bytes(), path: Some(&dir), print_warnings: true, lead_bytes: None })
    }

    fn value<'a>(l: &'a Ltx, s: &str, k: &str) -> Option<&'a str> {
        let it = l.item(s.as_bytes(), k.as_bytes())?;
        Some(std::str::from_utf8(l.str(it.second).unwrap_or(b"<null>")).unwrap())
    }

    #[test]
    fn plain_sections_and_values() {
        let mut m = fs(&[("c:\\g\\a.ltx", "; comment\r\n[One]\r\nb = 2 ; tail\r\na = \"x ; y\" // tail\r\nflag\r\n[two]:one\r\nb = 3\r\n")]);
        let l = load_file(&mut m, "c:\\g\\a.ltx").unwrap();
        assert_eq!(l.sections.len(), 2);
        // a ';' between quotes also keeps the rest of the line, "//" comment included
        assert_eq!(value(&l, "one", "a"), Some("\"x ; y\"//tail"));
        assert_eq!(value(&l, "one", "b"), Some("2"));
        assert_eq!(value(&l, "one", "flag"), Some("<null>"));
        assert_eq!(value(&l, "two", "a"), Some("\"x ; y\"//tail"));
        assert_eq!(value(&l, "two", "b"), Some("3"));
        // section names are lower-cased, keys keep their case and are sorted
        let keys: Vec<_> = l.section(b"two").unwrap().items.iter().map(|i| l.str(i.first).unwrap()).collect();
        assert_eq!(keys, [&b"a"[..], b"b", b"flag"]);
    }

    #[test]
    fn mod_files_override_delete_and_edit_lists() {
        let mut m = fs(&[
            ("c:\\g\\system.ltx", "[base]\nx = 1\ny = 2\nlist = a, b, c\n[gone]\nq = 1\n"),
            ("c:\\g\\mod_system_a.ltx", "![base]\nx = 10\n!y\n>list = d\n<list = a\n@[fresh]\nq = 1\n!![gone]\n"),
            ("c:\\g\\mod_system_b.ltx", "![base]\nx = 20\n"),
            // belongs to system_mp.ltx, not to system.ltx
            ("c:\\g\\system_mp.ltx", "[mp]\n"),
            ("c:\\g\\mod_system_mp_z.ltx", "![base]\nx = 99\n"),
        ]);
        let l = load_file(&mut m, "c:\\g\\system.ltx").unwrap();
        // the later mod file has the lower depth and wins
        assert_eq!(value(&l, "base", "x"), Some("20"));
        assert_eq!(value(&l, "base", "y"), None);
        assert_eq!(value(&l, "base", "list"), Some("b,c,d"));
        assert_eq!(value(&l, "fresh", "q"), Some("1"));
        assert!(l.section(b"gone").is_none());
        let x = l.item(b"base", b"x").unwrap();
        assert_eq!((x.depth, l.str(x.filename).unwrap()), (-400, &b"mod_system_b.ltx"[..]));
    }

    #[test]
    fn includes_and_the_file_name_quirk() {
        let mut m = fs(&[
            ("c:\\g\\root.ltx", "#include \"sub\\inc.ltx\"\n[r]\nk = v\n#include \"many_*.ltx\"\n"),
            ("c:\\g\\sub\\inc.ltx", "[i]\nk = v\n"),
            ("c:\\g\\many_b.ltx", "[mb]\n"),
            ("c:\\g\\many_a.ltx", "[ma]\n"),
        ]);
        let l = load_file(&mut m, "c:\\g\\root.ltx").unwrap();
        let names: Vec<_> = l.sections.iter().map(|s| l.str(s.name).unwrap()).collect();
        assert_eq!(names, [&b"i"[..], b"ma", b"mb", b"r"]);
        // lines after an #include are credited to the included file, as in the engine
        let k = l.item(b"r", b"k").unwrap();
        assert_eq!(l.str(k.filename).unwrap(), b"sub\\inc.ltx".rsplit(|&c| c == b'\\').next().unwrap());
        assert_eq!(l.item(b"i", b"k").unwrap().depth, 1);
    }

    #[test]
    fn multi_line_quoted_value() {
        let mut m = fs(&[("c:\\g\\a.ltx", "[s]\r\nt = \"one\r\ntwo\r\n\r\nthree\"\r\nu = 1\r\n")]);
        let l = load_file(&mut m, "c:\\g\\a.ltx").unwrap();
        assert_eq!(value(&l, "s", "t"), Some("\"one\r\ntwo\r\n\r\nthree\""));
        assert_eq!(value(&l, "s", "u"), Some("1"));
    }

    #[test]
    fn inputs_that_stop_the_engine() {
        type Check = fn(&Error) -> bool;
        let cases: [(&str, Check); 5] = [
            ("[a]\n[a]\n", |e| matches!(e, Error::DuplicateSection { .. })),
            ("[a\n", |e| matches!(e, Error::BadSection(_))),
            ("[a]:b\n[b]:a\n", |e| matches!(e, Error::CyclicParents { .. })),
            ("#include \"nope.ltx\"\n", |e| matches!(e, Error::IncludeNotFound(_))),
            ("[a]\nk = \"never closed\n", |e| matches!(e, Error::OddQuotes { .. })),
        ];
        for (text, check) in cases {
            let mut m = fs(&[("c:\\g\\a.ltx", text)]);
            let e = load_file(&mut m, "c:\\g\\a.ltx").unwrap_err();
            assert!(check(&e), "{text:?} gave {e:?}");
        }
        let long = format!("[a]\nk = {}\n", "x".repeat(5000));
        let mut m = fs(&[("c:\\g\\a.ltx", &long)]);
        assert!(matches!(load_file(&mut m, "c:\\g\\a.ltx").unwrap_err(), Error::LineTooLong(_)));
    }

    #[test]
    fn texts_for_the_player() {
        let text = |files: &[(&str, &str)]| {
            let mut m = fs(files);
            let data = m.get(b"c:\\g\\a.ltx").unwrap().to_vec();
            let opts = Options { file_name: b"c:\\g\\a.ltx", path: Some(b"c:\\g\\"), ..Options::default() };
            let (_, text) = load_or_explain(&mut m, &data, &opts).unwrap_err();
            String::from_utf8(text).unwrap()
        };
        let twice = text(&[("c:\\g\\a.ltx", "[s]\n"), ("c:\\g\\mod_a_x.ltx", "[s]\n")]);
        for part in ["Duplicate section 's'", "(![s])", "already in \"a.ltx\"", "DLTX mods:\n\"c:\\g\\a.ltx\"", "last \"mod_a_x.ltx\""] {
            assert!(twice.contains(part), "{twice}");
        }
        let round = text(&[("c:\\g\\a.ltx", "[b]:c\n[c]:a\n[a]:b\n")]);
        assert!(round.contains("Section 'b' has cyclical dependencies. Cycle loop b -> c -> a\n"), "{round}");
        let quotes = text(&[("c:\\g\\a.ltx", "[s]\nk = \"x\n")]);
        assert!(quotes.contains("section[s], variable[k]"), "{quotes}");
        let itself = text(&[("c:\\g\\a.ltx", "#include \"a.ltx\"\n")]);
        assert!(itself.contains("include each other"), "{itself}");
    }

    /// The C++ went as deep as its stack allowed.
    #[test]
    fn a_long_line_of_parents() {
        let text: String = (0..20_000).map(|i| format!("[s{i}]:s{}\nk{} = 1\n", i + 1, i % 7)).collect();
        let l = load(&mut MemoryFs::new(), text.as_bytes(), &Options::default()).unwrap();
        assert_eq!(l.section(b"s0").unwrap().items.len(), 7);
    }

    #[test]
    fn two_byte_characters_in_paths() {
        let lead: LeadBytes = std::array::from_fn(|b| (0x81..0xa0).contains(&b));
        let path = b"c:\\\x83\\\x83.x\\a\x81.ltx";
        let sp = splitpath(path, Some(&lead));
        assert_eq!((sp.dir, sp.fname, sp.ext), (&b"\\\x83\\\x83.x\\"[..], &b"a\x81.ltx"[..], &b""[..]));
        assert_eq!(splitpath(path, None).fname, b"a\x81");
    }

    #[test]
    fn a_folder_that_is_too_long_for_splitpath() {
        let deep = format!("c:\\g\\{}\\i.ltx", "d".repeat(300));
        let root = format!("#include \"{}\\i.ltx\"\n", "d".repeat(300));
        let mut m = fs(&[("c:\\g\\a.ltx", &root), (&deep, "[i]\n")]);
        assert_eq!(load_file(&mut m, "c:\\g\\a.ltx").unwrap().sections.len(), 1);
    }

    #[test]
    fn helpers_match_the_cpp() {
        assert_eq!(get_item_count(b"a,b", b','), 2);
        assert_eq!(get_item_count(b"a,", b','), 1);
        assert_eq!(get_item_count(b"a,,b", b','), 2);
        assert_eq!(get_item_count(b"", b','), 0);
        assert_eq!(get_item(b"a, b ,c", 1, b',', 4096), Some(&b"b"[..]));
        assert_eq!(get_item(b"a", 3, b',', 4096), Some(&b""[..]));
        assert_eq!(parse_value(b" a  b \" c  d \" e"), (b"ab\" c  d \"e".to_vec(), false));
        assert!(parse_value(b"\"open").1);
        let sp = splitpath(b"c:\\dir.x\\sub/name.tar.gz", None);
        assert_eq!((sp.drive, sp.dir, sp.fname, sp.ext), (&b"c:"[..], &b"\\dir.x\\sub/"[..], &b"name.tar"[..], &b".gz"[..]));
        let sp = splitpath(b"dir.x\\name", None);
        assert_eq!((sp.drive, sp.dir, sp.fname, sp.ext), (&b""[..], &b"dir.x\\"[..], &b"name"[..], &b""[..]));
        assert!(pattern_match(b"mod_system_x.ltx", b"mod_system_*.ltx"));
        assert!(!pattern_match(b"sub\\mod_system_x.ltx", b"mod_system_*.ltx"));
        assert!(pattern_match(b"abc", b"a?c"));
        assert_eq!(item_filename(b"configs\\Sub\\File.LTX "), b"file.ltx");
    }
}

//! The table of translated texts (`CStringTable`): from the name of a text, such as
//! `st_main_menu`, to the text in the player's language.
//!
//! Texts are shared strings of the engine, which are never thrown away, so who has got one may keep it. They are read
//! from `text\<language>\*.xml` when somebody first asks for one.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).
#![allow(clippy::missing_safety_doc)]

use super::xml_files::XmlFile;
use super::xml_tree::Node;
use crate::configs::{log, shared, stop, SharedStr};
use crate::engine_core::say::local_time;
use crate::file_system::game::files;
use crate::game_settings::{string_table_error_msg, use_english_text_for_missing_translations};
use crate::interface::{main_menu, overlay};
use crate::{discord_of_player, engine_cpp, engine_device, key_bindings, things};
use core::ffi::{c_char, CStr};
use core::ptr::null;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Mutex, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Stands before the name of an action, such as `$$ACTION_jump$$`.
const ACTION: &[u8] = b"$$ACTION_";
const ACTION_END: &[u8] = b"$$";
/// The longest name of an action that the engine can take.
const LONGEST: usize = 255;

fn find(text: &[u8], part: &[u8]) -> Option<usize> {
    text.windows(part.len()).position(|w| w == part)
}

/// Puts the keys into the text for the actions it names. `keys` adds those of one action. None if
/// the text names no action. An action without an end stays as it is.
pub fn with_keys(text: &[u8], mut keys: impl FnMut(&[u8], &mut Vec<u8>)) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = find(rest, ACTION) {
        let from = &rest[at + ACTION.len()..];
        let Some(len) = find(from, ACTION_END).filter(|&n| n <= LONGEST) else { break };
        out.extend_from_slice(&rest[..at]);
        keys(&from[..len], &mut out);
        rest = &from[len + ACTION_END.len()..];
    }
    if rest.len() == text.len() {
        return None;
    }
    out.extend_from_slice(rest);
    Some(out)
}

/// The joke of the first of April.
pub fn april(text: &[u8]) -> Vec<u8> {
    let mut out = text.to_vec();
    for i in 0..out.len().saturating_sub(5) {
        if matches!(out[i], b'A' | b'a') && &out[i + 1..i + 6] == b"nomal" {
            out[i + 1..i + 6].copy_from_slice(b"momaw");
        }
    }
    out
}

type Name = *const c_char;

#[derive(Default)]
struct Table {
    /// As `translate` looks for them
    numbers: HashMap<Box<CStr>, usize>,
    /// Names and texts, in the order in which they came
    texts: Vec<(SharedStr, SharedStr)>,
    /// Texts that name actions, as they were in the file, by the number of the text.
    with_actions: Vec<(usize, Vec<u8>)>,
}
// SAFETY: shared strings do not change, and any thread may read them.
unsafe impl Send for Table {}
unsafe impl Sync for Table {}

impl Table {
    /// Keeps a text that names actions, for when the player changes keys.
    ///
    /// A later text of the same name takes its place only if it names actions too, as in the C++.
    fn keep(&mut self, number: usize, text: &[u8]) {
        match self.with_actions.iter_mut().find(|(n, _)| *n == number) {
            Some((_, old)) => *old = text.into(),
            None => self.with_actions.push((number, text.into())),
        }
    }
}

struct Texts {
    /// It is the first of April.
    is_april: bool,
    /// None: they have not been read yet.
    table: RwLock<Option<Table>>,
    language: Mutex<CString>,
}

/// The language that the settings name
fn wanted_language() -> CString {
    let line = things::line(b"string_table", b"language");
    CString::new(line.map_or(b"eng" as &[u8], |line| line.second.text())).unwrap_or_default()
}

static TEXTS: OnceLock<Texts> = OnceLock::new();

impl Texts {
    fn read(&self) -> RwLockReadGuard<'_, Option<Table>> {
        self.table.read().unwrap_or_else(PoisonError::into_inner)
    }
    fn write(&self) -> RwLockWriteGuard<'_, Option<Table>> {
        self.table.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// The text as the player sees it, and if it names actions. Nothing is locked: the word for no key is a text too.
    fn shown(&self, text: &[u8]) -> (SharedStr, bool) {
        let keyed = with_keys(text, |action, out| {
            let keys = key_bindings::keys_of(action).unwrap_or_else(|| translated(c"st_key_notbinded").to_bytes().to_vec());
            out.extend(&keys[..keys.len().min(LONGEST)]);
        });
        let has_keys = keyed.is_some();
        let mut out = keyed.unwrap_or_else(|| text.into());
        if self.is_april {
            out = april(&out);
        }
        (shared(&out), has_keys)
    }

    fn add(&self, name: &CStr, text: &CStr) {
        let (shown, has_keys) = self.shown(text.to_bytes());
        let name_shared = shared(name.to_bytes());
        let mut table = self.write();
        let table = table.get_or_insert_default();
        let number = *table.numbers.entry(name.into()).or_insert_with(|| {
            table.texts.push((name_shared, SharedStr::NULL));
            table.texts.len() - 1
        });
        table.texts[number].1 = shown;
        if has_keys {
            table.keep(number, text.to_bytes());
        }
    }

    unsafe fn read_folder(&self, language: &CStr) {
        let mask = [b"text\\", language.to_bytes(), b"\\*.xml"].concat();
        let folder = CString::new([b"text\\", language.to_bytes()].concat()).expect("made of texts");
        for path in files().list(b"$game_config$", &mask) {
            let name = path.rsplit(|&c| c == b'\\').next().unwrap_or_default();
            let Ok(name) = CString::new(name) else { continue };
            if let Some(root) = XmlFile::open(&folder, &name).top().as_ref() {
                self.read_file(language, root);
            }
        }
    }

    /// `CStringTable::Load`. `language` is the name of the folder.
    unsafe fn read_file(&self, language: &CStr, root: &Node) {
        for entry in root.children(c"string") {
            let name = entry.attribute(c"id");
            let Some(text) = entry.text(c"text") else {
                stop(&[b"string table entry does not have a text: " as &[u8], name.map_or(b"" as &[u8], CStr::to_bytes)].concat());
                continue;
            };
            let Some(name) = name else { continue }; // nobody can ask for it
            if string_table_error_msg.get() != 0 {
                log(&[b"[string table] '", name.to_bytes(), b"' no translation in '", language.to_bytes(), b"'"].concat());
            }
            self.add(name, text);
        }
    }

    /// `Init`: reads them unless they are there
    unsafe fn load(&self) {
        {
            let mut table = self.write();
            if table.is_some() {
                return;
            }
            // Whoever asks from now on gets what has been read so far.
            *table = Some(Table::default());
        }
        let language = wanted_language();
        *self.language.lock().unwrap_or_else(PoisonError::into_inner) = language.clone();
        // English ones first: the others take their places.
        if use_english_text_for_missing_translations.get() != 0 && *language != *c"eng" {
            self.read_folder(c"eng");
        }
        self.read_folder(&language);
        self.new_keys();
        (*engine_cpp::the().discord_texts.cast_mut()).translate(|name| translated(name).to_bytes());
        (*engine_cpp::the().discord).renew();
    }

    /// `ReparseKeyBindings`
    fn new_keys(&self) {
        let Some(all) = self.read().as_ref().map(|table| table.with_actions.clone()) else { return };
        for (number, text) in all {
            let shown = self.shown(&text).0;
            if let Some(place) = self.write().as_mut().and_then(|table| table.texts.get_mut(number)) {
                place.1 = shown;
            }
        }
    }
}

/// The text with this name in the player's language. A name without a text stays what it is.
pub fn translated(name: &CStr) -> &CStr {
    known(name).unwrap_or(name)
}
fn known(name: &CStr) -> Option<&'static CStr> {
    let texts = TEXTS.get()?;
    if texts.read().is_none() {
        // SAFETY: the game has its files and settings before anybody shows a text.
        unsafe { texts.load() };
    }
    let table = texts.read();
    let table = table.as_ref()?;
    let text = table.texts[*table.numbers.get(name)?].1.c_text();
    // SAFETY: shared strings stay.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) })
}

/// The player has other keys: all texts that name actions are put together again.
pub fn new_keys() {
    if let Some(texts) = TEXTS.get() {
        texts.new_keys();
    }
}

/// The names and the texts, as far as they have been read
pub fn all() -> Vec<(SharedStr, SharedStr)> {
    TEXTS.get().and_then(|texts| texts.read().as_ref().map(|table| table.texts.clone())).unwrap_or_default()
}

// ---- for C++ and scripts ----

#[no_mangle]
pub extern "C" fn xr_rs_texts_start() {
    let [_, month, _, day, ..] = local_time();
    _ = TEXTS.set(Texts { is_april: (day, month) == (1, 4), table: RwLock::default(), language: Mutex::default() });
}
/// `rescan`: reads them if nobody has asked yet
pub(crate) unsafe fn load() {
    if let Some(texts) = TEXTS.get() {
        texts.load();
    }
}
#[no_mangle]
pub extern "C" fn xr_rs_texts_end() {
    if let Some(texts) = TEXTS.get() {
        *texts.write() = None;
    }
}
/// `ReloadLanguage`: the settings may name another one now.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texts_language() {
    let Some(texts) = TEXTS.get() else { return };
    texts.load();
    let is_same = *texts.language.lock().unwrap_or_else(PoisonError::into_inner) == wanted_language();
    if is_same {
        return;
    }
    *texts.write() = None;
    texts.load();
    // All windows are made again, and people get their names, in the other language.
    if main_menu::is_active() {
        main_menu::xr_rs_main_menu_activate(false);
        main_menu::xr_rs_main_menu_activate(true);
    }
    // A level that has just been asked for has no windows yet.
    if engine_device::has_level() && crate::interface::game_windows::now().is_some() {
        crate::entities::for_game::translate_names();
        discord_of_player::renew();
        overlay::xr_rs_overlay_make_anew();
    }
}
/// `translate`. Null for null
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_translated(name: Name) -> Name {
    if name.is_null() { null() } else { translated(CStr::from_ptr(name)).as_ptr() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyed(text: &str) -> Option<String> {
        with_keys(text.as_bytes(), |a, out| out.extend([b"<", a, b">"].concat())).map(|t| String::from_utf8(t).unwrap())
    }

    #[test]
    fn actions() {
        assert_eq!(keyed("1 $$ACTION_left$$ 2 $$ACTION_right$$"), Some("1 <left> 2 <right>".into()));
        assert_eq!(keyed("$$ACTION_$$$$ACTION_a$$$$"), Some("<><a>$$".into()));
        assert_eq!(keyed("$$action_left$$ 100 $$"), None);
        assert_eq!(keyed("$$ACTION_a$$ $$ACTION_b"), Some("<a> $$ACTION_b".into()));
        assert_eq!(keyed("$$ACTION_b"), None);
    }

    #[test]
    fn first_of_april() {
        assert_eq!(april(b"Anomaly, anomalanomal, ANOMAL, anoma"), b"Amomawy, amomawamomaw, ANOMAL, anoma");
    }

    #[test]
    fn a_later_text_without_actions_stays_out() {
        let mut t = Table::default();
        t.keep(1, b"a");
        t.keep(0, b"b");
        t.keep(1, b"c");
        assert_eq!(t.with_actions, [(1, b"c".to_vec()), (0, b"b".to_vec())]);
    }
}

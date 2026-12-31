//! Configs as scripts have them (`ini_file`), a class of Rust whose objects are the engine's `CInifile`. Before: `script_ini_file.cpp`.
//!
//! The sections and lines are those of [`crate::configs`]. A script looks up thousands of them, and `CInifile` would make a section's
//! name small each time. So what is there with exactly the name that is asked for is found here. The rest is left to `CInifile`,
//! which looks for the section in small letters and stops the game with its own text.

use super::bind::object::Object;
use super::bind::offer::{free, known, offer_to_all, overload, Any, Answer, LuaFunction, New, Nothing, Pointer, Read, Text, With};
use super::bind::whole::{Given, Whole};
use super::class_makers;
use super::lua::{lua, State};
use super::readers::Reader;
use super::tokens::{self, TokenList};
use crate::configs::{xr_rs_config_needed, Item, Sect, SharedStr};
pub(crate) use crate::engine_core::configs::Ini as Config;
use crate::engine_core::configs::{self, OVERWRITES as OVERRIDE_NAMES, READ_ONLY, SAVE_AT_END};
use crate::engine_core::{memory, program::{modded_exes_date, modded_exes_name}, say};
use crate::file_system::game::files;
use crate::math::{Color, Vec2, Vec3, Vec4};
use crate::text_and_console::{numbers::fixed, string_table};
use core::cmp::Ordering::{Equal, Greater, Less};
use core::ffi::{c_int, c_void, CStr};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::ffi::CString;

known!(Config = "CScriptIniFile@");
type Ini = *mut Config;

/// The engine frees it as one of its own.
fn in_engine(ini: Config) -> Ini {
    memory::new(ini)
}

/// `is_path`: otherwise it is a name in the folder of the configs.
unsafe fn open(name: Text, is_path: bool, read_only: bool, load: bool, save_at_end: bool) -> Ini {
    let path = if is_path { bytes(name).to_vec() } else { files().path_in(c"$game_config$", bytes(name)) };
    in_engine(configs::make(&path, read_only, load, save_at_end))
}

/// `folder` is where what it includes is.
unsafe fn read_from(from: *mut Reader, folder: Text) -> Ini {
    let ini = memory::alloc(size_of::<Config>()).cast();
    configs::ini_of_reader(ini, from.cast(), folder.0)
}

unsafe extern "C-unwind" fn destroy(ini: *mut c_void) {
    configs::ini_destroy(ini.cast());
}

fn log(parts: &[&[u8]]) {
    say::say(parts.concat());
}

unsafe fn set_flag(config: Ini, flag: u8, on: bool) -> Nothing {
    let flags = &mut (*config).flags;
    *flags = if on { *flags | flag } else { *flags & !flag };
    Nothing
}

/// Where a name was found last. It is only a guess: the name has to be there still, or it is looked for as always. So nobody has to
/// tell when a config changes. The key is made of where the list and the script's text lie; equal texts of Lua lie in the same place.
type Guesses = [AtomicU32; 1 << 14];
static SECTIONS: Guesses = [const { AtomicU32::new(0) }; 1 << 14];
static LINES: Guesses = [const { AtomicU32::new(0) }; 1 << 14];

/// Looks for a name in a list that is in the order of its names, none of which is there twice.
fn find<'a, T>(list: &'a [T], name: fn(&T) -> &SharedStr, wanted: &[u8], guesses: &Guesses) -> Option<&'a T> {
    let key = (list.as_ptr() as u64 ^ (wanted.as_ptr() as u64).rotate_left(23)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50;
    let guess = &guesses[key as usize];
    if let Some(there) = list.get(guess.load(Relaxed) as usize) {
        if name(there).text() == wanted {
            return Some(there);
        }
    }
    let (mut from, mut end) = (0, list.len());
    while from < end {
        let middle = from + (end - from) / 2;
        match name(&list[middle]).text().cmp(wanted) {
            Less => from = middle + 1,
            Greater => end = middle,
            Equal => {
                guess.store(middle as u32, Relaxed);
                return Some(&list[middle]);
            }
        }
    }
    None
}

unsafe fn section<'a>(config: Ini, wanted: Text) -> Option<&'a Sect> {
    if wanted.0.is_null() {
        return None;
    }
    find((*config).all.all(), |s| &s.name, CStr::from_ptr(wanted.0).to_bytes(), &SECTIONS)
}

unsafe fn line<'a>(config: Ini, section_name: Text, wanted: Text) -> Option<&'a Item> {
    if wanted.0.is_null() {
        return None;
    }
    find(section(config, section_name)?.lines(), |i| &i.first, CStr::from_ptr(wanted.0).to_bytes(), &LINES)
}

/// What the line says. The game stops if there is no such line.
unsafe fn read(config: Ini, section_name: Text, wanted: Text) -> Text {
    match line(config, section_name, wanted) {
        // `CInifile` has something to say about an empty name. Only `w_string` can make such a line
        Some(line) if *wanted.0 != 0 => Text(line.second.c_text()),
        _ => Text(xr_rs_config_needed((*config).config, section_name.0, wanted.0)),
    }
}

/// The same, for what makes something of it
unsafe fn read_bytes<'a>(config: Ini, section: Text, line: Text) -> &'a [u8] {
    let text = read(config, section, line).0;
    if text.is_null() {
        b""
    } else {
        CStr::from_ptr(text).to_bytes()
    }
}

/// The game stops if there is no such section.
unsafe fn lines<'a>(config: Ini, section_name: Text) -> &'a [Item] {
    match section(config, section_name) {
        Some(section) => section.lines(),
        _ => (*configs::ini_section(&*config, section_name.0)).lines(),
    }
}

unsafe fn count_lines(config: Ini, section_name: Text) -> u32 {
    lines(config, section_name).iter().filter(|i| !i.first.c_text().is_null()).count() as u32
}

unsafe fn numbers<const N: usize>(config: Ini, section: Text, line: Text) -> [f32; N] {
    let mut numbers = [0.0; N];
    crate::num::scan_floats(read_bytes(config, section, line), &mut numbers);
    numbers
}

unsafe fn vector4(config: Ini, section_name: Text, name: Text) -> New<Vec4> {
    if line(config, section_name, name).is_none() {
        log(&[b"!CScriptIniFile::r_vector4: no line [", bytes(name), b"] in section [", bytes(section_name), b"]"]);
        return New(Vec4::new(0.0, 0.0, 0.0, 0.0));
    }
    let [x, y, z, w] = numbers(config, section_name, name);
    New(Vec4::new(x, y, z, w))
}

unsafe fn bytes<'a>(text: Text) -> &'a [u8] {
    if text.0.is_null() { b"" } else { CStr::from_ptr(text.0).to_bytes() }
}

/// The name and the value of a line by its place among the lines of a section
unsafe fn line_at<'a>(config: Ini, section_name: Text, at: i32) -> (bool, &'a [u8], &'a [u8]) {
    let lines = lines(config, section_name);
    match usize::try_from(at).ok().and_then(|at| lines.get(at)) {
        Some(line) => (true, line.first.text(), line.second.text()),
        None => (false, b"", b""),
    }
}

/// Shows a script the names of all sections until it says that it is enough. It may remove sections meanwhile.
unsafe fn each_section(l: *mut State, config: Ini, function: LuaFunction) -> Nothing {
    let lua = lua();
    // The names are Lua's then, as the script may end this function with an error
    let all = (*config).all.all();
    (lua.createtable)(l, all.len() as c_int, 0);
    let names = (lua.gettop)(l);
    for (i, section) in all.iter().enumerate() {
        lua.push(l, section.name.text());
        (lua.rawseti)(l, names, i as c_int + 1);
    }
    let count = all.len() as c_int;
    for i in 1..=count {
        (lua.rawgeti)(l, names, i);
        let name = Text((lua.tolstring)(l, -1, core::ptr::null_mut()));
        let enough = section(config, name).is_some() && function.ask::<bool>((name,));
        (lua.settop)(l, names);
        if enough {
            break;
        }
    }
    Nothing
}

// ---- what a script writes ----

unsafe fn write(config: Ini, section: Text, line: Text, value: String) -> Nothing {
    // A number has no zero in it
    let value = CString::new(value).unwrap_or_default();
    configs::ini_write(&mut *config, section.0, line.0, value.as_ptr());
    Nothing
}

fn list(parts: &[f32]) -> String {
    parts.iter().map(|&part| fixed(part, 6)).collect::<Vec<_>>().join(",")
}

unsafe fn remove_section(config: Ini, name: Text) -> bool {
    if bytes(name).is_empty() {
        log(&[b"!CScriptIniFile::remove_section: empty section name"]);
        return false;
    }
    if (*config).flags & READ_ONLY != 0 {
        log(&[b"!CScriptIniFile::remove_section: [", bytes(name), b"] is read only"]);
        return false;
    }
    configs::ini_remove_section(&mut *config, name.0)
}

// ---- where a line comes from, as mods change the configs of others ----

fn log_line(line: &Item) {
    // A line that the game wrote itself comes from no file
    let value = if line.second.c_text().is_null() { b"(null)" } else { line.second.text() };
    log(&[line.first.text(), b" = ", value, b" -> ", line.filename.text()]);
}

fn log_section(section: &Sect) {
    log(&[b"[", section.name.text(), b"]"]);
    section.lines().iter().for_each(log_line);
}

unsafe fn print(config: Ini, section_name: Text, name: Text) -> Nothing {
    log(&[(*config).name()]);
    if section_name.0.is_null() {
        (*config).all.all().iter().for_each(log_section);
        return Nothing;
    }
    let Some(there) = section(config, section_name) else {
        log(&[b"![DLTX_print] no section exists by name ", bytes(section_name)]);
        return Nothing;
    };
    if name.0.is_null() {
        log_section(there);
        return Nothing;
    }
    match line(config, section_name, name) {
        None => log(&[b"![DLTX_print] no line ", bytes(name), b" exists in section ", bytes(section_name)]),
        Some(line) => {
            log(&[b"[", there.name.text(), b"]"]);
            log_line(line);
        }
    }
    Nothing
}

unsafe fn file_of_line(config: Ini, section_name: Text, name: Text) -> Text {
    const HERE: &[u8] = b"![DLTX_getFilenameOfLine] no ";
    if section_name.0.is_null() {
        log(&[HERE, b"section provided"]);
    } else if name.0.is_null() {
        log(&[HERE, b"line provided for section ", bytes(section_name)]);
    } else if section(config, section_name).is_none() {
        log(&[HERE, b"section exists by name ", bytes(section_name)]);
    } else if let Some(line) = line(config, section_name, name) {
        return Text(line.filename.c_text());
    } else {
        log(&[HERE, b"line ", bytes(name), b" exists in section ", bytes(section_name)]);
    }
    Text(core::ptr::null())
}

/// Something is at the top of the stack
struct Top;
impl Answer for Top {
    unsafe fn give(self, _: *mut State) -> c_int {
        1
    }
}

unsafe fn table_of_section(l: *mut State, config: Ini, section_name: Text) -> Top {
    let lua = lua();
    (lua.createtable)(l, 0, 0);
    let Some(section) = section(config, section_name) else {
        if section_name.0.is_null() {
            log(&[b"![DLTX_scriptGetSection] no section provided"]);
        } else {
            log(&[b"![DLTX_scriptGetSection] no section exists by name ", bytes(section_name)]);
        }
        return Top;
    };
    for line in section.lines() {
        (lua.pushstring)(l, line.first.c_text());
        (lua.createtable)(l, 0, 3);
        for (name, text) in [(&b"name"[..], &line.first), (b"value", &line.second), (b"filename", &line.filename)] {
            lua.push(l, name);
            (lua.pushstring)(l, text.c_text());
            (lua.rawset)(l, -3);
        }
        (lua.rawset)(l, -3);
    }
    Top
}

unsafe fn table_of_texts(l: *mut State) -> Top {
    let texts = string_table::all();
    (lua().createtable)(l, 0, texts.len() as c_int);
    for (name, text) in texts {
        (lua().pushstring)(l, name.c_text());
        (lua().pushstring)(l, text.c_text());
        (lua().rawset)(l, -3);
    }
    Top
}

/// The day on which the game was built: 20260203 for `Feb  3 2026`
pub(crate) fn build_number(date: &[u8]) -> i32 {
    const MONTHS: &[u8] = b"JanFebMarAprMayJunJulAugSepOctNovDec";
    let mut words = date.split(|c| *c == b' ').filter(|word| !word.is_empty());
    let month = words.next().and_then(|month| MONTHS.chunks(3).position(|m| m == month)).unwrap_or(0) as i32 + 1;
    let [day, year] = [words.next(), words.next()].map(|word| crate::num::atoi(word.unwrap_or(b"")));
    year * 10000 + month * 100 + day
}

/// Without the quotes around it
fn unquoted(text: &[u8]) -> &[u8] {
    let text = text.strip_suffix(b"\"").unwrap_or(text);
    text.strip_prefix(b"\"").unwrap_or(text)
}

/// Only the first seven letters count.
fn is_true(text: &[u8]) -> bool {
    let text = &text[..text.len().min(7)];
    [&b"on"[..], b"yes", b"true", b"1"].iter().any(|yes| text.eq_ignore_ascii_case(yes))
}

/// One function after the other, each with one way to call it
macro_rules! each {
    ($($name:literal => $does:expr;)*) => { vec![$(($name, vec![overload($does)])),*] };
}
/// `w_u32` and others like it: `|config, section, line, value, comment|`. The comment never got into the file.
macro_rules! writers {
    ($($name:literal => |$value:ident: $t:ty| $text:expr;)*) => {
        each! { $($name => |ini: Ini, s: Text, line: Text, $value: $t, _comment: Any| write(ini, s, line, $text);)* }
    };
}

/// # Safety
/// `l` is the state of the scripts. The vectors and `fcolor` are registered.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_configs(l: *mut State) {
    tokens::register(l);
    Whole::<Config>::new(c"ini_file")
        .made_there_by(|name: Text| open(name, false, true, true, true))
        .made_there_by(|from: Pointer<Reader>, folder: Text| read_from(from.0, folder))
        .made_there_by(|name: Text, read_only: i32, load: i32, save_at_end: i32, path: Text| {
            let (name, is_path) = if path.0.is_null() { (name, false) } else { (path, true) };
            open(name, is_path, read_only != 0, load != 0, save_at_end != 0)
        })
        .destroyed_by(destroy)
        .functions(each! {
            c"section_exist" => |ini: Ini, s: Text| section(ini, s).is_some();
            c"line_exist" => |ini: Ini, s: Text, name: Text| line(ini, s, name).is_some();
            c"line_count" => |ini: Ini, s: Text| f64::from(count_lines(ini, s));
            c"section_count" => |ini: Ini| f64::from((*ini).all.count);
            c"section_for_each" => |ini: Ini, function: LuaFunction| With(move |l| each_section(l, ini, function));
            c"r_string" => |ini: Ini, s: Text, line: Text| read(ini, s, line);
            c"r_string_wq" => |ini: Ini, s: Text, line: Text| {
                let text = read(ini, s, line);
                (!text.0.is_null()).then(|| unquoted(bytes(text)))
            };
            c"r_bool" => |ini: Ini, s: Text, line: Text| is_true(read_bytes(ini, s, line));
            c"r_u32" => |ini: Ini, s: Text, line: Text| f64::from(crate::num::atoi(read_bytes(ini, s, line)) as u32);
            c"r_s32" => |ini: Ini, s: Text, line: Text| f64::from(crate::num::atoi(read_bytes(ini, s, line)));
            c"r_float" => |ini: Ini, s: Text, line: Text| crate::num::atof(read_bytes(ini, s, line)) as f32;
            c"r_vector" => |ini: Ini, s: Text, line: Text| {
                let [x, y, z] = numbers(ini, s, line);
                New(Vec3::new(x, y, z))
            };
            c"r_vector4" => |ini: Ini, s: Text, line: Text| vector4(ini, s, line);
            c"r_clsid" => |ini: Ini, s: Text, line: Text| {
                f64::from(class_makers::number_of(class_makers::id_of(bytes(read(ini, s, line)))))
            };
            c"r_token" => |ini: Ini, s: Text, line: Text, list: Read<TokenList>| {
                let word = read(ini, s, line);
                f64::from(if word.0.is_null() { 0 } else { (*list.0).read(bytes(word)) })
            };
            // The two texts say nothing. It is how luabind did functions that give back more than one thing.
            c"r_line" => |ini: Ini, s: Text, at: i32, _name: Any, _value: Any| line_at(ini, s, at);
            c"w_string" => |ini: Ini, s: Text, line: Text, value: Text, _comment: Any| {
                configs::ini_write(&mut *ini, s.0, line.0, value.0);
                Nothing
            };
            c"remove_line" => |ini: Ini, s: Text, line: Text| {
                configs::ini_remove_line(&mut *ini, s.0, line.0);
                Nothing
            };
            c"remove_section" => |ini: Ini, s: Text| remove_section(ini, s);
            c"save_as" => |ini: Ini, name: Text| configs::ini_save_as(&mut *ini, name.0);
            c"save_at_end" => |ini: Ini, on: bool| set_flag(ini, SAVE_AT_END, on);
            c"set_readonly" => |ini: Ini, on: bool| set_flag(ini, READ_ONLY, on);
            c"set_override_names" => |ini: Ini, on: bool| set_flag(ini, OVERRIDE_NAMES, on);
            c"close" => |ini: Ini| With(move |l| {
                (*(lua().touserdata)(l, 1).cast::<Object>()).close();
                configs::ini_destroy(ini);
                Nothing
            });
            c"get_filename" => |ini: Ini| Text((*ini).name.as_ptr().cast());
            c"dltx_print" => |ini: Ini, s: Text, line: Text| print(ini, s, line);
            c"dltx_get_filename_of_line" => |ini: Ini, s: Text, line: Text| file_of_line(ini, s, line);
            c"dltx_is_override" => |ini: Ini, s: Text, line: Text| bytes(file_of_line(ini, s, line)).starts_with(b"mod_");
            c"dltx_get_section" => |ini: Ini, s: Text| With(move |l| table_of_section(l, ini, s));
        })
        .functions(writers! {
            c"w_bool" => |value: bool| if value { "on" } else { "off" }.into();
            c"w_u8" => |value: u8| value.to_string();
            c"w_u16" => |value: u16| value.to_string();
            // The large ones are written as if they were below zero, and read again as they were.
            c"w_u32" => |value: u32| (value as i32).to_string();
            c"w_u64" => |value: u64| value.to_string();
            c"w_s8" => |value: i8| value.to_string();
            c"w_s16" => |value: i16| value.to_string();
            c"w_s32" => |value: i32| value.to_string();
            c"w_s64" => |value: i64| value.to_string();
            c"w_float" => |value: f32| fixed(value, 6);
            c"w_color" => |value: u32| {
                let [b, g, r, a] = value.to_le_bytes();
                format!("{r},{g},{b},{a}")
            };
            c"w_fcolor" => |value: Color| list(&[value.r, value.g, value.b, value.a]);
            c"w_fvector2" => |value: Vec2| list(&[value.x, value.y]);
            c"w_fvector3" => |value: Vec3| list(&[value.x, value.y, value.z]);
            c"w_fvector4" => |value: Vec4| list(&[value.x, value.y, value.z, value.w]);
        })
        .register(l, None);
    offer_to_all(
        l,
        &[
            (c"system_ini", free(|| Pointer(configs::SETTINGS.cast_mut()))),
            (c"reload_system_ini", free(|| {
                configs::reload_settings();
                Pointer(configs::SETTINGS.cast_mut())
            })),
            (c"game_ini", free(|| Pointer(configs::OF_GAME))),
            (c"create_ini_file", free(|text: Text| {
                if text.0.is_null() {
                    return Err("create_ini_file: there is no text");
                }
                Ok(Given(in_engine(configs::ini_of_text(bytes(text), &files().path_in(c"$game_config$", b"")))))
            })),
            (c"get_modded_exes_version", free(|| f64::from(build_number(CStr::from_ptr(modded_exes_date()).to_bytes())))),
            (c"get_modded_exes_name", free(|| Text(modded_exes_name()))),
            (c"get_string_table", free(|| With(|l| table_of_texts(l)))),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_go_once() {
        for (text, wanted) in [("\"a b\"", "a b"), ("a", "a"), ("", ""), ("\"", ""), ("\"\"a\"\"", "\"a\""), ("a\"", "a"), ("\"a", "a")] {
            assert_eq!(unquoted(text.as_bytes()), wanted.as_bytes(), "{text}");
        }
    }

    #[test]
    fn days_of_builds() {
        for (date, number) in [("Feb  3 2026", 20260203), ("Dec 29 2026", 20261229), ("Jan 10 2027", 20270110)] {
            assert_eq!(build_number(date.as_bytes()), number, "{date}");
        }
    }

    #[test]
    fn words_for_true() {
        for yes in ["on", "YES", "True", "1"] {
            assert!(is_true(yes.as_bytes()), "{yes}");
        }
        for no in ["", "off", "11", "true ", "yess", "on,"] {
            assert!(!is_true(no.as_bytes()), "{no}");
        }
    }
}

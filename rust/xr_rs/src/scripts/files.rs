//! The game's files as scripts see them: `getFS()`, its folders, and lists of files, from which the menu makes the list of saved games.
//! Files and folders themselves are in [`crate::file_system`].

use super::bind::offer::{fields, free, known, offer_to_all, overload, Answer, Any, Constant, Nothing, Pointer, Text, There};
use super::bind::whole::{Given, Whole};
use super::lua::State;
use super::readers::Reader;
use crate::interface::controls::{file_date, sort_files, File as Sorted};
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null;
use std::ffi::CString;
use std::rc::Rc;
#[cfg(windows)]
use crate::{
    crash,
    engine_core::{crt::_localtime64_s, files::write_whole, say, streams::{reader_close, GameReader}},
    file_system::{index::split_masks, paths, system::{self, FileSystem}},
};

/// What [`crate::file_system`] has, whose class was `CLocatorAPI`. Scripts only hold it.
pub struct Files([u8; 0]);

/// `FS_Path`
#[repr(C)]
pub struct Folder {
    path: Text,
    root: Text,
    add: Text,
    extension: Text,
    caption: Text,
}

/// `CLocatorAPI::file`
#[repr(C)]
pub struct File {
    name: Text,
    archive: u32,
    check: u32,
    at: u32,
    size: u32,
    packed: u32,
    written: u32,
}

/// `FS_item`: one of a [`List`]
#[derive(Clone)]
pub struct Item {
    name: Rc<CStr>,
    size: u32,
    written: u32,
}

/// `FS_file_list_ex`
pub struct List(Vec<Item>);

/// `FS_file_list`: only names. None if there is no such folder, or a script has freed it.
pub struct Names(Option<Vec<CString>>);

known!(Files = "CLocatorAPI@", Folder = "FS_Path@", File = "file@CLocatorAPI@", Item, List, Names);

type F = *mut Files;
type T = *const c_char;

/// What Windows has to be there for. In a test there are no files.
macro_rules! on_disk {
    ($($(#[$note:meta])* fn $f:ident($($a:ident: $t:ty),*) $(-> $r:ty)? $body:block)*) => {$(
        $(#[$note])*
        #[cfg_attr(not(windows), allow(unused_variables))]
        unsafe fn $f($($a: $t),*) $(-> $r)? {
            #[cfg(windows)]
            $body
            #[cfg(not(windows))]
            unimplemented!()
        }
    )*};
}

#[cfg(windows)]
fn all() -> &'static FileSystem {
    system::of_the_game().expect("scripts run while there are files")
}

/// The game ends if there is none.
#[cfg(windows)]
unsafe fn known(name: T) -> *mut system::Folder {
    all().folder(bytes(name)).unwrap_or_else(|| crash::failed("P", bytes(name), &[]))
}

unsafe fn bytes<'a>(text: T) -> &'a [u8] {
    if text.is_null() { b"" } else { CStr::from_ptr(text).to_bytes() }
}

on_disk! {
    fn folder(name: T) -> *mut Folder { known(name).cast() }
    /// The whole path of a file. Where `at` is null the name is one.
    fn whole(at: T, name: T) -> Vec<u8> {
        if bytes(at).is_empty() { bytes(name).to_vec() } else { paths::update((*known(at)).path(), bytes(name)) }
    }
    fn is_folder(name: T) -> bool { all().folder(bytes(name)).is_some() }
    fn add_folder(name: T, root: T, add: T, with_all_below: bool) -> *mut Folder {
        let maybe = |text: T| (!text.is_null()).then(|| bytes(text));
        all().append_folder(bytes(name), maybe(root), maybe(add), with_all_below).cast()
    }
    fn look_again_later(at: T) { (*known(at)).has_changed() }
    fn look_again() { all().rescan_folders() }
    fn delete_file(at: T, name: T) { all().delete_file(&whole(at, name)) }
    fn delete_folder(at: T, name: T, with_files: bool) {
        let path = whole(at, name);
        // Every name starts with an empty one: this would delete all files on the list, up to the drive.
        if path.is_empty() {
            say::say("! dir_delete: no folder given, nothing is deleted");
        } else {
            all().delete_folder(&path, with_files);
        }
    }
    fn rename(from: T, to: T, overwrite: bool) { all().rename(CStr::from_ptr(from), CStr::from_ptr(to), overwrite) }
    fn copy(from: T, to: T) {
        if all().info(bytes(from)).is_some() {
            if let Some(file) = all().open_in(None, bytes(from)) {
                write_whole(bytes(to), false, &file);
            }
        }
    }
    fn length(name: T) -> i32 { all().info(bytes(name)).map_or(-1, |info| info.size_real as i32) }
    /// When it was written
    fn age(name: T) -> u32 { all().info(bytes(name)).map_or(u32::MAX, |info| info.modif) }
    fn find(path: Vec<u8>) -> *const File { all().find(&path).cast() }
    fn open(at: T, name: T) -> *mut Reader {
        let at = (!bytes(at).is_empty()).then(|| (*known(at)).path());
        all().open_in(at, bytes(name)).map_or(core::ptr::null_mut(), |file| GameReader::of_file(file, 0).cast())
    }
    fn close(reader: *mut Reader) { reader_close(reader.cast()) }
    fn names_in(path: Vec<u8>, flags: u32) -> Names {
        let mut names = Vec::new();
        let is_there = all().list(&path, flags, &split_masks(b""), |one| names.push(CString::new(one.name).unwrap_or_default()));
        Names(is_there.then_some(names))
    }
    /// Looks into the folder again, and lists its files in the order of their names.
    fn list_files(at: T, flags: u32, mask: T) -> Vec<Item> {
        folder(at);
        let mut files = Vec::new();
        all().list_now(bytes(at), flags, &split_masks(bytes(mask)), |one| {
            files.push(Item { name: CString::new(one.name).unwrap_or_default().as_c_str().into(), size: one.size, written: one.modif });
        });
        files.sort_by(|a: &Item, b: &Item| a.name.cmp(&b.name));
        files.dedup_by(|a, b| a.name == b.name);
        files
    }
    /// `tm`: second, minute, hour, day, month from 0, year from 1900, day of the week from Sunday
    fn local_time(seconds: u32) -> [i32; 9] {
        let mut parts = [0; 9];
        _localtime64_s(&mut parts, &i64::from(seconds));
        parts
    }
}

/// Text that C++ has written, for Lua, which copies it
struct Written<const N: usize>([c_char; N]);

impl<const N: usize> Answer for Written<N> {
    unsafe fn give(self, l: *mut State) -> c_int {
        Text(self.0.as_ptr()).give(l)
    }
}

/// `asctime`
fn time_in_words([second, minute, hour, day, month, year, weekday, ..]: [i32; 9]) -> String {
    let word = |words: &'static str, at: i32| &words[at as usize * 3..][..3];
    format!(
        "{} {}{day:3} {hour:02}:{minute:02}:{second:02} {}\n",
        word("SunMonTueWedThuFriSat", weekday),
        word("JanFebMarAprMayJunJulAugSepOctNovDec", month),
        year + 1900
    )
}

unsafe fn say_time(seconds: u32) -> String {
    time_in_words(local_time(seconds))
}

/// The path of a file in a folder that has a name
unsafe fn paths_of(at: T, name: T) -> Vec<u8> {
    #[cfg(windows)]
    return paths::update((*known(at)).path(), bytes(name));
    #[cfg(not(windows))]
    unimplemented!("{at:?} {name:?}")
}

/// What `getFS` gives. Nobody looks into it.
fn the_files() -> F {
    #[cfg(windows)]
    return core::ptr::from_ref(all()).cast_mut().cast();
    #[cfg(not(windows))]
    null::<Files>().cast_mut()
}

const ROOT_ONLY: u32 = 1 << 3;

unsafe fn is(text: T, wanted: &CStr) -> bool {
    !text.is_null() && CStr::from_ptr(text) == wanted
}

impl List {
    fn sort(&mut self, by: u32) {
        let files: Vec<Sorted> = self.0.iter().map(|i| Sorted { name: i.name.to_bytes(), size: i.size, written: i.written }).collect();
        let mut order = vec![0; files.len()];
        sort_files(&files, by, &mut order);
        self.0 = order.iter().map(|&i| self.0[i as usize].clone()).collect();
    }
}

fn boxed<V>(value: V) -> Given<V> {
    Given(Box::into_raw(Box::new(value)))
}

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_files(l: *mut State) {
    Whole::<Item>::new(c"FS_item")
        .functions(vec![
            (c"NameFull", vec![overload(|i: *mut Item| Text((*i).name.as_ptr()))]),
            (c"NameShort", vec![overload(|i: *mut Item| Text((*i).name.as_ptr()))]),
            (c"Size", vec![overload(|i: *mut Item| f64::from((*i).size))]),
            (c"Modif", vec![overload(|i: *mut Item| say_time((*i).written))]),
            (c"ModifDigitOnly", vec![overload(|i: *mut Item| {
                let [_, minute, hour, day, month, year, ..] = local_time((*i).written);
                Written(file_date(day, month, year, hour, minute).bytes.map(|b| b as c_char))
            })]),
        ])
        .register(l, None);

    Whole::<List>::new(c"FS_file_list_ex")
        .functions(vec![
            (c"Size", vec![overload(|all: *mut List| (*all).0.len() as f64)]),
            (c"GetAt", vec![overload(|all: *mut List, i: u32| (&(*all).0).get(i as usize).map(|item| boxed(item.clone())).ok_or("there are fewer files on the list"))]),
            (c"Sort", vec![overload(|all: *mut List, by: u32| {
                (*all).sort(by);
                Nothing
            })]),
        ])
        .register(l, None);

    Whole::<Names>::new(c"FS_file_list")
        .functions(vec![
            (c"Size", vec![overload(|all: *mut Names| f64::from((*all).0.as_ref().map_or(0, Vec::len) as u32))]),
            (c"GetAt", vec![overload(|all: *mut Names, i: u32| {
                (*all).0.as_ref().and_then(|names| names.get(i as usize)).map(|name| Text(name.as_ptr()))
            })]),
            (c"Free", vec![overload(|all: *mut Names| {
                *all = Names(None);
                Nothing
            })]),
        ])
        .register(l, None);

    Whole::<Folder>::new(c"FS_Path")
        .fields(fields!(Folder; ; c"m_Path" => path, c"m_Root" => root, c"m_Add" => add, c"m_DefExt" => extension, c"m_FilterCaption" => caption))
        .register(l, None);

    Whole::<File>::new(c"fs_file")
        .fields(fields!(File; ; c"name" => name, c"vfs" => archive, c"ptr" => at, c"size_real" => size, c"size_compressed" => packed, c"modif" => written))
        .register(l, None);

    Whole::<Files>::new(c"FS")
        .constants(&[
            (c"FS_sort_by_name_up", 0),
            (c"FS_sort_by_name_down", 1),
            (c"FS_sort_by_size_up", 2),
            (c"FS_sort_by_size_down", 3),
            (c"FS_sort_by_modif_up", 4),
            (c"FS_sort_by_modif_down", 5),
            (c"FS_ListFiles", 1 << 0),
            (c"FS_ListFolders", 1 << 1),
            (c"FS_ClampExt", 1 << 2),
            (c"FS_RootOnly", ROOT_ONLY as c_int),
        ])
        .functions(vec![
            (c"path_exist", vec![overload(|_: F, name: Text| is_folder(name.0))]),
            (c"update_path", vec![overload(|_: F, at: Text, name: Text| {
                paths_of(at.0, name.0)
            })]),
            (c"get_path", vec![overload(|_: F, name: Text| Pointer(folder(name.0)))]),
            (c"append_path", vec![overload(|_: F, name: Text, root: Text, add: Text, with_all_below: c_int| {
                Pointer(add_folder(name.0, root.0, add.0, with_all_below != 0))
            })]),
            (c"rescan_path", vec![overload(|_: F, at: Text| {
                look_again_later(at.0);
                Nothing
            })]),
            (c"rescan_pathes", vec![overload(|_: F| {
                look_again();
                Nothing
            })]),
            (c"file_delete", vec![
                overload(|_: F, at: Text, name: Text| {
                    delete_file(at.0, name.0);
                    Nothing
                }),
                overload(|_: F, name: Text| {
                    delete_file(null(), name.0);
                    Nothing
                }),
            ]),
            (c"dir_delete", vec![
                overload(|_: F, name: Text, with_files: c_int| {
                    delete_folder(null(), name.0, with_files != 0);
                    Nothing
                }),
                overload(|_: F, at: Text, name: Text, with_files: c_int| {
                    delete_folder(at.0, name.0, with_files != 0);
                    Nothing
                }),
            ]),
            (c"file_rename", vec![overload(|_: F, from: There<Text>, to: There<Text>, overwrite: bool| {
                rename(from.0 .0, to.0 .0, overwrite);
                Nothing
            })]),
            (c"file_length", vec![overload(|_: F, name: Text| f64::from(length(name.0)))]),
            (c"file_copy", vec![overload(|_: F, from: Text, to: Text| {
                copy(from.0, to.0);
                Nothing
            })]),
            (c"exist", vec![
                overload(|_: F, name: Text| found(find(bytes(name.0).to_vec()))),
                overload(|_: F, at: Text, name: Text| found(find(paths_of(at.0, name.0)))),
            ]),
            (c"get_file_age", vec![overload(|_: F, name: Text| f64::from(age(name.0)))]),
            (c"get_file_age_str", vec![overload(|_: F, name: Text| say_time(age(name.0)))]),
            (c"r_open", vec![
                overload(|_: F, at: Text, name: Text| Pointer(open(at.0, name.0))),
                overload(|_: F, name: Text| Pointer(open(null(), name.0))),
            ]),
            // The class of `IReader*&` was one that nobody had offered, so this ended the game.
            (c"r_close", vec![overload(|_: F, reader: There<Pointer<Reader>>| {
                if !reader.0 .0.is_null() {
                    close(reader.0 .0);
                }
                Nothing
            })]),
            // Scripts never had a class for what these give, so the first ended the game.
            (c"w_open", vec![overload(|_: F, _folder: Text, _name: Text| NO_WRITERS), overload(|_: F, _name: Text| NO_WRITERS)]),
            (c"w_close", vec![overload(|_: F, _writer: Any| NO_WRITERS)]),
            (c"file_list_open", vec![
                overload(|_: F, at: Text, flags: u32| boxed(names_in(bytes(at.0).to_vec(), flags))),
                overload(|_: F, at: Text, name: Text, flags: u32| boxed(names_in(whole(at.0, name.0), flags))),
            ]),
            (c"file_list_open_ex", vec![overload(|_: F, at: Text, flags: u32, mask: Text| {
                // Saved games in subfolders were never on these lists, and stay off them.
                let more = if is(at.0, c"$game_saves$") { ROOT_ONLY } else { 0 };
                boxed(List(list_files(at.0, flags | more, mask.0)))
            })]),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"getFS", free(|| Pointer(the_files())))]);
}

const NO_WRITERS: Result<Nothing, &str> = Err("scripts cannot write files this way");

fn found(file: *const File) -> Option<Constant<File>> {
    (!file.is_null()).then_some(Constant(file))
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_are_said_as_in_c() {
        assert_eq!(super::time_in_words([5, 4, 3, 2, 0, 126, 5, 0, 0]), "Fri Jan  2 03:04:05 2026\n");
        assert_eq!(super::time_in_words([59, 59, 23, 31, 11, 126, 4, 0, 0]), "Thu Dec 31 23:59:59 2026\n");
    }
}

//! `CLocatorAPI`, which C++ calls `FS`: the files of the game, loose or in archives. The list of them is
//! [`crate::file_system::system`].

use super::memory;
use super::streams::{close_writer, writer_to, GameReader, GameWriter};
use crate::crash;
use crate::file_system::index::{split_masks, File};
use crate::file_system::paths::MAX_PATH;
use crate::file_system::system::{self, FileSystem, Folder};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::AtomicU32;
use std::ffi::CString;
use std::os::windows::fs::MetadataExt;

/// `CLocatorAPI`
#[repr(C)]
pub struct Files {
    files: *mut FileSystem,
    /// C++ has names for these and changes some
    pub(super) flags: AtomicU32,
    /// How many files were opened since somebody asked
    opened: AtomicU32,
}

variables_for_cpp! {
    "?xr_FS@@3PEAVCLocatorAPI@@EA" FS: *const Files = null();
}

/// Makes the list, which is empty.
pub(super) fn begin() -> &'static Files {
    // SAFETY: a byte is a byte.
    let lead = core::array::from_fn(|byte| unsafe { super::crt::_ismbblead(byte as u32) } != 0);
    let me = Box::leak(Box::new(Files { files: null_mut(), flags: AtomicU32::new(0), opened: AtomicU32::new(0) }));
    // SAFETY: the program has one thread that asks for files. What the pointers lead to stays.
    unsafe {
        me.files = Box::into_raw(Box::new(FileSystem::new(lead, &me.flags, &me.opened)));
        system::set_game(me.files);
        FS = me;
    }
    me
}

/// Whether files were opened since the last question
pub(crate) fn were_opened() -> bool {
    // SAFETY: it stays as long as the program asks for files.
    unsafe { (&raw const FS).read().as_ref() }.is_some_and(|me| me.opened.swap(0, core::sync::atomic::Ordering::Relaxed) > 0)
}

/// Nobody opens files any more.
pub(super) fn end() {
    // SAFETY: at the end of the program
    unsafe {
        if let Some(me) = (&raw const FS).read().as_ref() {
            me.list().clear();
            me.list().dump_open(true);
        }
        system::set_game(null_mut());
        FS = null();
    }
}

type C = *const c_char;

unsafe fn bytes<'a>(text: C) -> &'a [u8] {
    if text.is_null() { b"" } else { unsafe { CStr::from_ptr(text) }.to_bytes() }
}

/// Writes into a `string_path`.
unsafe fn give(path: &[u8], to: *mut c_char) -> C {
    let length = path.len().min(MAX_PATH);
    unsafe {
        core::ptr::copy_nonoverlapping(path.as_ptr(), to.cast(), length);
        *to.add(length) = 0;
    }
    to
}

/// Writes a file from beginning to end. What goes wrong is told to the log. False if the file could not be opened.
pub(crate) fn write_whole(name: &[u8], exclusive: bool, data: &[u8]) -> bool {
    let name = name.to_ascii_lowercase();
    // SAFETY: the writer is only here.
    unsafe {
        let writer = writer_to(&name, exclusive);
        super::streams::writer_w(&mut *writer, data.as_ptr(), data.len() as u32);
        end_file(writer)
    }
}

/// Closes a file that was written, and puts it on the list.
pub(super) unsafe fn end_file(writer: *mut GameWriter) -> bool {
    let Some((name, _)) = (unsafe { close_writer(writer) }) else { return false };
    list(CString::from(name));
    true
}

/// Puts a file that was written on the list, as it is on the disk now.
pub(crate) fn list(path: CString) {
    let Some(files) = system::of_the_game() else { return };
    if path.is_empty() {
        return;
    }
    // From 1601 in steps of 100 ns, to seconds since 1970
    let of_1970 = |time: u64| (time / 10_000_000).wrapping_sub(11_644_473_600) as u32;
    if let Ok(about) = std::fs::metadata(std::path::Path::new(&*wide(path.to_bytes()))) {
        files.register(path.to_bytes(), about.file_size() as u32, of_1970(about.last_write_time()));
    }
}

/// The same as [`wide`], for `std::fs`
pub(crate) fn disk_path(path: &[u8]) -> std::path::PathBuf {
    wide(path).into()
}

/// `GetDiskFreeSpaceEx`: how much this user may still write there. None if Windows does not say
pub(crate) fn free_space(folder: &[u8]) -> Option<u64> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExA(folder: *const c_char, free: *mut u64, total: *mut u64, all_free: *mut u64) -> i32;
    }
    let (folder, mut free) = (CString::new(folder).ok()?, 0);
    // SAFETY: a C string and a place for the answer, and null for those that nobody wants
    let is_known = unsafe { GetDiskFreeSpaceExA(folder.as_ptr(), &mut free, core::ptr::null_mut(), core::ptr::null_mut()) } != 0;
    is_known.then_some(free)
}

/// A path as Windows spells it with the letters of this PC
fn wide(path: &[u8]) -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    let mut to = vec![0u16; path.len()];
    // SAFETY: there is room: no letter becomes longer.
    let length = unsafe { crate::windows_api::MultiByteToWideChar(0, 0, path.as_ptr(), path.len() as i32, to.as_mut_ptr(), to.len() as i32) };
    to.truncate(length.max(0) as usize);
    std::ffi::OsString::from_wide(&to)
}

impl Files {
    fn list(&self) -> &FileSystem {
        // SAFETY: it stays until the program ends.
        unsafe { &*self.files }
    }

    unsafe fn folder(&self, name: C) -> *mut Folder {
        let name = unsafe { bytes(name) };
        self.list().folder(name).unwrap_or_else(|| crash::failed("P", name, &[]))
    }

    /// The whole path of a file: in a folder with a name, or as it is given
    unsafe fn whole(&self, folder: C, name: C) -> Vec<u8> {
        unsafe {
            if bytes(folder).is_empty() {
                return bytes(name).to_vec();
            }
            crate::file_system::paths::update((*self.folder(folder)).path(), bytes(name))
        }
    }

    unsafe fn find_in(&self, to: *mut c_char, folder: C, name: &[u8]) -> *const File {
        let path = crate::file_system::paths::update(unsafe { (*self.folder(folder)).path() }, name);
        unsafe { give(&path, to) };
        self.list().find(&path)
    }
}

/// `xr_vector` of C++: it frees both the list and what is in it.
#[repr(C)]
pub struct Names {
    first: *mut *mut c_char,
    end: *mut *mut c_char,
    room: *mut *mut c_char,
}

impl Names {
    pub(super) fn len(&self) -> usize {
        // SAFETY: both are ends of the same list.
        unsafe { self.end.offset_from(self.first) as usize }
    }
}

/// Is told one file or folder of a list
type OnListed = unsafe extern "C-unwind" fn(to: *mut c_void, name: *const u8, length: u32, size: u32, time: u32, attributes: u32);

for_cpp! {
    /// Null if there is no such file
    "?r_open@CLocatorAPI@@QEAAPEAVIReader@@PEBD0@Z" fn fs_open(me: &Files, folder: C, name: C) -> *mut GameReader {
        let folder = (!bytes(folder).is_empty()).then(|| (*me.folder(folder)).path());
        me.list().open_in(folder, bytes(name)).map_or(null_mut(), |file| GameReader::of_file(file, 0))
    }
    "?r_close@CLocatorAPI@@QEAAXAEAPEAVIReader@@@Z" fn fs_close(_me: &Files, reader: *mut *mut GameReader) {
        let reader = reader.replace(null_mut());
        if !reader.is_null() {
            super::streams::reader_close(reader);
        }
    }

    /// Null if it is not on the list. Valid until it is taken off
    "?exist@CLocatorAPI@@QEAAPEBUfile@1@PEBD@Z" fn fs_find(me: &Files, path: C) -> *const File { me.list().find(bytes(path)) }
    "?exist@CLocatorAPI@@QEAAPEBUfile@1@AEAY0CAI@DPEBD1@Z" fn fs_find_path(me: &Files, to: *mut c_char, folder: C, name: C) -> *const File {
        me.find_in(to, folder, bytes(name))
    }

    "?get_path@CLocatorAPI@@QEAAPEAVFS_Path@@PEBD@Z" fn fs_folder(me: &Files, name: C) -> *mut Folder { me.folder(name) }

}
/// `to` may be the name.
pub(crate) unsafe fn fs_path(me: &Files, to: *mut c_char, folder: C, name: C) -> C {
    give(&crate::file_system::paths::update((*me.folder(folder)).path(), bytes(name)), to)
}

pub(crate) unsafe fn fs_forget_names(_me: &Files, names: *mut *mut Names) {
    let names = names.replace(null_mut());
    if let Some(all) = names.as_ref() {
        for i in 0..all.len() {
            memory::free((*all.first.add(i)).cast());
        }
        memory::free(all.first.cast());
        memory::free(names.cast());
    }
}

pub(crate) unsafe fn fs_names_in(me: &Files, folder: C, name: C, flags: u32) -> *mut Names {
    let path = CString::new(me.whole(folder, name)).unwrap_or_default();
    fs_names(me, path.as_ptr(), flags)
}

/// Null if there is no such folder, which may be the name of one or a path
pub(crate) unsafe fn fs_names(me: &Files, folder: C, flags: u32) -> *mut Names {
    let mut names = Vec::new();
    if !me.list().list(bytes(folder), flags, &split_masks(b""), |one| names.push(memory::text(one.name))) {
        return null_mut();
    }
    let first = memory::alloc_raw(size_of_val(&names[..]).max(1)).cast::<*mut c_char>();
    core::ptr::copy_nonoverlapping(names.as_ptr(), first, names.len());
    let end = first.add(names.len());
    memory::new(Names { first, end, room: end })
}

pub(crate) unsafe fn fs_length(me: &Files, path: C) -> i32 { me.list().info(bytes(path)).map_or(-1, |info| info.size_real as i32) }



pub unsafe fn folder_path(me: &Folder, to: *mut c_char, name: C) -> C {
    give(&crate::file_system::paths::update(me.path(), bytes(name)), to)
}

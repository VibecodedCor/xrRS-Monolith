//! `CLocatorAPI`: the list of files with its lock, the archives, the folders of `fsgame.ltx`, reading folders again, and
//! opening files. [`crate::engine_core::files`] is what C++ calls.
//!
//! Kept exactly as in the C++:
//! * one thread reads folders at a time. That lock is taken before the one of the list, never after it;
//! * a pointer to a file on the list stays valid until the file is taken off, one to a folder until the end;
//! * a file of `fsgame.ltx` that names a folder twice keeps the first, but the second is scanned too.
//!
//! Different from the C++:
//! * the texts of a folder stay in memory when the folder gets another place (`$level$` does at each change of level), so a thread
//!   that still reads the old one is safe;
//! * an archive whose header has no `level_name` or `level_ver` is of no level. The C++ stopped the game.

use core::ffi::{c_char, CStr};
use core::ptr;
use core::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, AtomicU64, Ordering, Ordering::Relaxed};
use std::collections::{BTreeMap, HashSet};
use std::ffi::CString;
use std::fs::File as DiskFile;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use super::game::{GameFile, GameFiles};
use super::index::{split_masks, Entry, File, Index, Info, LeadBytes, Listed, OnDisk, LIST_FILES, LOOSE};
use super::open::windows::{self as disk, Mapped, Mapping};
use super::paths::{self, RECURSE};
use super::scan::{needs_scan, windows::WindowsDisk, Scan, Scanned, Sink};
use crate::configs::Config;
use crate::core_math::start::is_given;
use crate::engine_core::say;
use crate::{archive, crash, lzo1x};

/// `CLocatorAPI::m_Flags`
const NEED_RESCAN: u32 = 1 << 0;
const BUILD_COPY: u32 = 1 << 1;
const READY: u32 = 1 << 2;
const NEED_CHECK: u32 = 1 << 8;
const DUMP_ACTIVITY: u32 = 1 << 9;
const PRINT_LTX: u32 = 1 << 10;

/// `FS_Path::flNeedRescan`
const FOLDER_NEEDS_RESCAN: u32 = 1 << 2;

/// Longest name `Register` takes (`string256`).
const MAX_NAME: usize = 255;
/// Loose files from this size on are mapped instead of read.
const MAPPED_FROM: u32 = 16 * 1024;

/// `FS_Path` in C++, which reads the texts and changes the flags itself. The texts belong to [`FileSystem::texts`].
#[repr(C)]
pub struct Folder {
    path: *const c_char,
    root: *const c_char,
    add: *const c_char,
    def_ext: *const c_char,
    caption: *const c_char,
    flags: AtomicU32,
}

impl Folder {
    /// # Safety
    /// The texts are ones of a file system that is still there.
    pub(crate) unsafe fn path(&self) -> &'static [u8] {
        text(self.path)
    }

    /// It is read again at the next [`FileSystem::rescan_folders`].
    pub(crate) fn has_changed(&self) {
        self.flags.fetch_or(FOLDER_NEEDS_RESCAN, Relaxed);
    }

    /// Whether the folders in it belong to it
    pub(crate) fn recurses(&self) -> bool {
        self.flags.load(Relaxed) & RECURSE != 0
    }
}

/// What the header of an archive says: a config with one section
struct Header {
    entry_point: Option<Vec<u8>>,
    level_name: Option<Vec<u8>>,
    level_version: Option<Vec<u8>>,
    /// Whether the archive is mounted when it is found
    auto_load: bool,
}

impl Header {
    fn read(data: &[u8]) -> Header {
        let config = Config::of_text(data, b"archive_header");
        let line = |name: &[u8]| config.section(b"header").and_then(|s| s.line(name)).filter(|line| !line.second.c_text().is_null()).map(|line| line.second.text().to_vec());
        let auto_load = config.needs_to_be_on(c"header", c"auto_load") || is_given("auto_load_arch");
        Header { entry_point: line(b"entry_point"), level_name: line(b"level_name"), level_version: line(b"level_ver"), auto_load }
    }
}

struct Archive {
    path: Vec<u8>,
    mounted: Option<Arc<Mapping>>,
    header: Option<Arc<Header>>,
}

/// Behind `m_files_lock`
struct State {
    index: Index,
    archives: Vec<Archive>,
}

#[derive(Default)]
struct Folders {
    /// Boxed: C++ and scripts keep pointers to them.
    by_name: BTreeMap<Vec<u8>, Box<Folder>>,
    /// Whose names were taken
    others: Vec<Box<Folder>>,
}

/// A file somebody has opened, or had. Only noted with `-file_activity`.
struct Opened {
    /// The address of the reader, 0 if it is closed
    reader: usize,
    name: Vec<u8>,
    used: u32,
}

/// `XrRsFs` in C++.
pub struct FileSystem {
    /// `m_Flags`, which C++ changes too
    flags: *const AtomicU32,
    /// How many files were opened. C++ sets it back.
    opened_so_far: *const AtomicU32,
    lead: LeadBytes,
    state: RwLock<State>,
    /// Only used while the game starts
    scanned: Mutex<Scanned>,
    folders: RwLock<Folders>,
    texts: Mutex<HashSet<Box<[u8]>>>,
    one_scan: Mutex<()>,
    /// The thread that has `one_scan`, 0 if nobody
    scans: AtomicU64,
    /// `m_iLockRescan`: folders are not read again while this is not 0
    hold: AtomicI32,
    opened: Mutex<Vec<Opened>>,
    /// How many archives were mounted, and their files
    mounted: AtomicU32,
    listed: AtomicU32,
}

// SAFETY: what the pointers lead to is there until the file system goes, and all of them may be used by any thread.
unsafe impl Send for FileSystem {}
unsafe impl Sync for FileSystem {}

/// What a rescan found
struct FoundAgain {
    name: Vec<u8>,
    size: u32,
    modif: u32,
    archives: u32,
}

/// A file that is to be opened: its full name, its numbers, and its archive.
pub struct Wanted {
    pub name: Vec<u8>,
    pub info: Info,
    pub mapping: Option<Arc<Mapping>>,
}

/// # Safety
/// `from` is null or a C string that stays.
unsafe fn text<'a>(from: *const c_char) -> &'a [u8] {
    if from.is_null() {
        &[]
    } else {
        CStr::from_ptr(from).to_bytes()
    }
}

fn c_string(text: &[u8]) -> CString {
    CString::new(text.split(|&b| b == 0).next().unwrap_or_default()).unwrap_or_default()
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Nobody else reads folders until this is dropped.
struct OneScan<'a>(Option<(&'a FileSystem, MutexGuard<'a, ()>)>);

impl Drop for OneScan<'_> {
    fn drop(&mut self) {
        if let Some((fs, _)) = &self.0 {
            fs.scans.store(0, Relaxed);
        }
    }
}

/// Folders are not read again until this is dropped.
struct Hold<'a>(&'a AtomicI32);

impl<'a> Hold<'a> {
    fn new(count: &'a AtomicI32) -> Self {
        count.fetch_add(1, Relaxed);
        Hold(count)
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

impl FileSystem {
    /// # Safety
    /// `flags` and `opened_so_far` are valid as long as this is.
    pub unsafe fn new(lead: LeadBytes, flags: *const AtomicU32, opened_so_far: *const AtomicU32) -> Self {
        FileSystem {
            flags,
            opened_so_far,
            lead,
            state: RwLock::new(State { index: Index::new(lead), archives: Vec::new() }),
            scanned: Mutex::default(),
            folders: RwLock::default(),
            texts: Mutex::default(),
            one_scan: Mutex::new(()),
            scans: AtomicU64::new(0),
            hold: AtomicI32::new(0),
            opened: Mutex::default(),
            mounted: AtomicU32::new(0),
            listed: AtomicU32::new(0),
        }
    }

    fn flag(&self, flag: u32) -> bool {
        // SAFETY: the promise of `new`
        unsafe { (*self.flags).load(Relaxed) & flag != 0 }
    }

    #[track_caller]
    fn stop(&self, why: &[&[u8]]) -> ! {
        crash::failed("", why.concat(), &[])
    }

    fn log(&self, line: &[u8]) {
        say::say(line);
    }

    fn read(&self) -> RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }

    // ---- the list ----

    /// The number of files and folders, and of archives
    pub fn counts(&self) -> (u32, u32) {
        let state = self.read();
        (state.index.len() as u32, state.archives.len() as u32)
    }

    /// How many archives were mounted since the start, and how many files they have
    pub fn mounted(&self) -> (u32, u32) {
        (self.mounted.load(Relaxed), self.listed.load(Relaxed))
    }

    /// `Register`, for a file on disk.
    pub fn register(&self, name: &[u8], size: u32, time: u32) {
        self.refresh();
        self.check_name(name);
        self.write().index.register(name, loose(size, time), !self.flag(READY));
    }

    fn check_name(&self, name: &[u8]) {
        if name.len() > MAX_NAME {
            self.stop(&[b"The name of a file is too long: ", name]);
        }
    }

    /// `exist`: the file, or null. The pointer is valid until the file is taken off the list.
    pub fn find(&self, name: &[u8]) -> *const File {
        self.refresh();
        self.read().index.find(name).map_or(ptr::null(), |e| &e.file)
    }

    pub fn info(&self, name: &[u8]) -> Option<Info> {
        self.refresh();
        self.read().index.find(name).map(|e| e.file.info())
    }

    /// `folder` is a name such as `$game_data$`, or a path.
    pub fn list(&self, folder: &[u8], flags: u32, masks: &[&[u8]], emit: impl FnMut(Listed)) -> bool {
        self.refresh();
        let known = self.folder(folder);
        // SAFETY: a folder stays until the end
        let path = known.map(|f| unsafe { paths::update((*f).path(), b"") });
        self.read().index.list(path.as_deref().unwrap_or(folder), flags, masks, emit)
    }

    /// The first `most` files under a folder that are not in an archive, by name. Returns how many files it has in all.
    pub fn loose_files(&self, folder: &[u8], most: usize, mut on_loose: impl FnMut(&CStr)) -> u32 {
        self.refresh();
        let state = self.read();
        let (mut count, mut given) = (0, 0);
        for e in state.index.below(folder).filter(|e| e.name().len() > folder.len() && !e.is_folder()) {
            count += 1;
            if e.file.vfs.get() == LOOSE && given < most {
                given += 1;
                // SAFETY: the end of a C string is one
                on_loose(unsafe { CStr::from_ptr(e.c_name().as_ptr().add(folder.len())) });
            }
        }
        count
    }

    pub fn delete_folder(&self, folder: &[u8], with_files: bool) -> bool {
        self.refresh();
        let on_disk = |e: &Entry| if e.is_folder() { disk::remove_folder(e.c_name()) } else { disk::remove_file(e.c_name()) };
        self.write().index.delete_folder(folder, with_files, on_disk)
    }

    /// This tries it even with a folder, which fails and leaves it on disk.
    pub fn delete_file(&self, name: &[u8]) {
        self.refresh();
        self.write().index.delete_file(name, |e| disk::remove_file(e.c_name()));
    }

    pub fn rename(&self, from: &CStr, to: &CStr, overwrite: bool) {
        self.refresh();
        let on_disk = |e: &Entry| disk::remove_file(e.c_name());
        if self.write().index.rename(from.to_bytes(), to.to_bytes(), overwrite, on_disk) {
            disk::make_folders(to.to_bytes());
            disk::rename(from, to);
        }
    }

    // ---- folders ----

    /// A copy that stays until [`FileSystem::clear`]
    fn keep(&self, text: &[u8]) -> *const c_char {
        let text = [text, b"\0"].concat().into_boxed_slice();
        let mut texts = lock(&self.texts);
        if let Some(there) = texts.get(&text) {
            return there.as_ptr().cast();
        }
        let at = text.as_ptr().cast();
        texts.insert(text);
        at
    }

    fn keep_lower(&self, text: Option<&[u8]>) -> *const c_char {
        text.map_or(ptr::null(), |t| self.keep(&t.to_ascii_lowercase()))
    }

    /// The constructor of `FS_Path`
    fn new_folder(&self, root: Option<&[u8]>, add: Option<&[u8]>, def_ext: Option<&[u8]>, caption: Option<&[u8]>, flags: u32) -> Box<Folder> {
        Box::new(Folder {
            path: self.keep(&paths::folder(root.unwrap_or_default(), add.unwrap_or_default())),
            root: self.keep_lower(root),
            add: self.keep_lower(add),
            def_ext: self.keep_lower(def_ext),
            caption: self.keep_lower(caption),
            flags: AtomicU32::new(flags),
        })
    }

    /// Null if there is none with this name
    pub fn folder(&self, name: &[u8]) -> Option<*mut Folder> {
        let folders = self.folders.read().unwrap_or_else(PoisonError::into_inner);
        folders.by_name.get(name).map(|f| ptr::from_ref(&**f).cast_mut())
    }

    /// If the name is taken, that folder stays, and the new one only belongs to the caller.
    fn put_folder(&self, name: &[u8], folder: Box<Folder>) -> *mut Folder {
        let at = ptr::from_ref(&*folder).cast_mut();
        let mut folders = self.folders.write().unwrap_or_else(PoisonError::into_inner);
        if folders.by_name.contains_key(name) {
            folders.others.push(folder);
        } else {
            folders.by_name.insert(name.to_vec(), folder);
        }
        at
    }

    fn folder_path(&self, name: &[u8]) -> Option<Vec<u8>> {
        // SAFETY: a folder stays until the end
        self.folder(name).map(|f| unsafe { (*f).path().to_vec() })
    }

    /// `append_path`
    pub fn append_folder(&self, name: &[u8], root: Option<&[u8]>, add: Option<&[u8]>, recurse: bool) -> *mut Folder {
        let folder = self.new_folder(root, add, None, None, 0);
        let _one_scan = self.one_scan();
        // SAFETY: the texts stay
        self.scan(unsafe { folder.path() }, recurse, None);
        self.put_folder(name, folder)
    }

    /// `FS_Path::_set`
    ///
    /// # Safety
    /// `folder` is one of this file system.
    pub unsafe fn set_folder(&self, folder: *mut Folder, add: &[u8]) {
        (*folder).add = self.keep_lower(Some(add));
        (*folder).path = self.keep(&paths::folder(text((*folder).root), add));
    }

    /// `FS_Path::_set_root`
    ///
    /// # Safety
    /// `folder` is one of this file system.
    pub unsafe fn set_folder_root(&self, folder: *mut Folder, root: &[u8]) {
        let root = paths::folder(root, b"");
        (*folder).root = self.keep(&root);
        (*folder).path = self.keep(&paths::folder(&root, text((*folder).add)));
    }

    // ---- the start ----

    /// Finds `fsgame.ltx`, or the file that `name` gives, reads it and scans its folders. False if there is no such file.
    pub fn start(&self, name: Option<&[u8]>, program_folder: &[u8]) -> bool {
        let Some(file) = find_ltx(name.unwrap_or(b"fsgame.ltx"), program_folder) else { return false };
        let file = file.to_ascii_lowercase();
        let game_folder = disk::full_path(&c_string(&file)).map_or_else(Vec::new, |full| parent(&full));
        self.log(&[b"using fs-ltx ", &file[..]].concat());
        let Ok(content) = disk::read(&c_string(&file)) else { self.stop(&[b"Cannot read ", &file]) };
        let known = |id: &[u8]| self.folder_path(id);
        let lines = match paths::read_fsgame(&content, &game_folder, self.flag(BUILD_COPY), known) {
            Ok(lines) => lines,
            Err(e) => self.stop(&[&e.message()]),
        };
        for l in lines {
            let folder = self.new_folder(Some(&l.root), l.add.as_deref(), l.def_ext.as_deref(), l.caption.as_deref(), l.flags);
            // SAFETY: the texts stay
            let path = unsafe { folder.path() };
            if l.scan && self.needs_scan(path) {
                self.scan(path, l.flags & RECURSE != 0, None);
            }
            self.put_folder(&l.id, folder);
        }
        if self.flag(DUMP_ACTIVITY) {
            lock(&self.opened).push(Opened { reader: 0, name: file, used: 1 });
        }
        true
    }

    fn needs_scan(&self, folder: &[u8]) -> bool {
        let state = self.read();
        needs_scan(&lock(&self.scanned), &state.index, folder, state.archives.len() as u32)
    }

    /// Everything is as before the start.
    pub fn clear(&self) {
        let archives = {
            let mut state = self.write();
            state.index = Index::new(self.lead);
            core::mem::take(&mut state.archives)
        };
        lock(&self.scanned).clear();
        *self.folders.write().unwrap_or_else(PoisonError::into_inner) = Folders::default();
        lock(&self.texts).clear();
        drop(archives);
    }

    // ---- reading folders ----

    fn one_scan(&self) -> OneScan<'_> {
        let me = this_thread();
        if self.scans.load(Relaxed) == me {
            return OneScan(None);
        }
        let guard = lock(&self.one_scan);
        self.scans.store(me, Relaxed);
        OneScan(Some((self, guard)))
    }

    /// `Recurse`: reads a folder from disk, onto the list or into `finds`. False if there is none.
    fn scan(&self, folder: &[u8], recurse: bool, finds: Option<&mut Vec<FoundAgain>>) -> bool {
        let starting = !self.flag(READY);
        let mut scanned = starting.then(|| lock(&self.scanned));
        let mut sink = Finds { fs: self, starting, waiting: Vec::new(), finds };
        let mut scan = Scan {
            disk: &WindowsDisk,
            sink: &mut sink,
            recurse,
            check: self.flag(NEED_CHECK),
            archives: self.counts().1,
            scanned: scanned.as_deref_mut(),
        };
        let is_there = scan.folder(folder);
        sink.flush();
        is_there
    }

    /// `rescan_path`. The disk is read first, then the list changes at once, so nobody sees a list with half of the files.
    pub fn rescan(&self, folder: &[u8], recurse: bool) {
        let _one_scan = self.one_scan();
        if !self.write().index.rescan_begin(folder) {
            return;
        }
        let mut found = Vec::new();
        {
            let _hold = Hold::new(&self.hold); // no other rescan within this one
            self.scan(folder, recurse, Some(&mut found));
        }
        let found: Vec<OnDisk> =
            found.iter().map(|f| OnDisk { name: &f.name, size: f.size, modif: f.modif, archives: f.archives }).collect();
        self.write().index.rescan_end(folder, recurse, &found);
    }

    /// `rescan_pathes`: the folders whose flag says so
    pub fn rescan_folders(&self) {
        let _one_scan = self.one_scan();
        // SAFETY: the promise of `new`
        unsafe { (*self.flags).fetch_and(!NEED_RESCAN, Relaxed) };
        let folders: Vec<*const Folder> = {
            let folders = self.folders.read().unwrap_or_else(PoisonError::into_inner);
            folders.by_name.values().map(|f| ptr::from_ref(&**f)).collect()
        };
        for folder in folders {
            // SAFETY: a folder stays until the end
            let folder = unsafe { &*folder };
            let flags = folder.flags.load(Relaxed);
            if flags & FOLDER_NEEDS_RESCAN != 0 {
                // SAFETY: the texts stay
                self.rescan(unsafe { folder.path() }, flags & RECURSE != 0);
                folder.flags.fetch_and(!FOLDER_NEEDS_RESCAN, Relaxed);
            }
        }
    }

    /// `check_pathes`: before anybody looks at the list
    fn refresh(&self) {
        if self.flag(NEED_RESCAN) && self.hold.load(Relaxed) == 0 {
            {
                let _hold = Hold::new(&self.hold);
                self.rescan_folders();
            }
            if self.hold.load(Relaxed) == 0 && self.flag(NEED_RESCAN) {
                self.rescan_folders();
            }
        }
    }

    // ---- archives ----

    /// `ProcessArchive`: puts an archive on the list if it is new. Returns how many there are.
    fn add_archive(&self, path: &[u8]) -> u32 {
        {
            let state = self.read();
            if state.archives.iter().any(|a| a.path == path) {
                return state.archives.len() as u32;
            }
        }
        let (mut file, mapping) = self.open_archive(path);
        let header = self.archive_chunk(path, &mut file, archive::HEADER_CHUNK_ID).map(|data| Arc::new(Header::read(&data)));
        let mounts = header.as_ref().is_none_or(|header| header.auto_load);
        let count = {
            let mut state = self.write();
            state.archives.push(Archive { path: path.to_vec(), mounted: mounts.then_some(mapping), header: header.clone() });
            state.archives.len() as u32
        };
        if mounts {
            self.add_files_of(path, &mut file, header.as_deref(), count - 1);
        }
        count
    }

    fn open_archive(&self, path: &[u8]) -> (DiskFile, Arc<Mapping>) {
        disk::open_archive(&c_string(path)).unwrap_or_else(|| self.stop(&[b"Cannot open the archive \"", path, b"\""]))
    }

    fn archive_chunk(&self, path: &[u8], file: &mut DiskFile, id: u32) -> Option<Vec<u8>> {
        archive::read_chunk(file, id).unwrap_or_else(|_| {
            self.stop(&[b"The archive \"", path, b"\" is damaged: it is shorter than it should be. Please install it again."])
        })
    }

    fn damaged(&self, path: &[u8]) -> ! {
        self.stop(&[b"The archive \"", path, b"\" is damaged: its table of files cannot be read. Please install it again."])
    }

    /// `LoadArchive`: puts the files of archive `number` on the list.
    fn add_files_of(&self, path: &[u8], file: &mut DiskFile, header: Option<&Header>, number: u32) {
        let entry_point = header.and_then(|header| header.entry_point.as_deref());
        let Some(entry_point) = entry_point else { self.stop(&[b"The archive \"", path, b"\" has no entry_point in its header"]) };
        let Some(folder) = paths::entry_point(entry_point, |id| self.folder_path(id)) else {
            self.stop(&[b"The archive \"", path, b"\" has a wrong entry_point: ", entry_point])
        };
        let table = self.archive_chunk(path, file, archive::TABLE_CHUNK_ID).unwrap_or_else(|| self.damaged(path));
        let Ok(entries) = archive::entries(&table).collect::<Result<Vec<_>, _>>() else { self.damaged(path) };
        if entries.iter().any(|e| folder.len() + e.name.len() > MAX_NAME) {
            self.damaged(path);
        }
        self.refresh();
        let starting = !self.flag(READY);
        let mut state = self.write();
        for e in &entries {
            let info =
                Info { vfs: number, crc: e.crc, ptr: e.offset, size_real: e.size_real, size_compressed: e.size_compressed, modif: 0 };
            // a name in the table may end early, at a zero
            let name = e.name.split(|&b| b == 0).next().unwrap_or(&[]);
            state.index.register(&[&folder, name].concat(), info, starting);
        }
        self.mounted.fetch_add(1, Relaxed);
        self.listed.fetch_add(entries.len() as u32, Relaxed);
    }

    /// The number, path and header of each archive that is on the list, in order
    fn archives(&self, wanted: impl Fn(&Archive) -> bool) -> Vec<(u32, Vec<u8>, Option<Arc<Header>>)> {
        let state = self.read();
        (0..).zip(&state.archives).filter(|(_, a)| wanted(a)).map(|(i, a)| (i, a.path.clone(), a.header.clone())).collect()
    }

    /// Mounts what is not mounted yet and has the right header. Was there anything?
    fn mount(&self, is_right: impl Fn(&Header) -> bool) -> bool {
        let _one_scan = self.one_scan();
        let mut any = false;
        for (number, path, header) in self.archives(|a| a.mounted.is_none()) {
            if header.as_deref().is_some_and(&is_right) {
                let (mut file, mapping) = self.open_archive(&path);
                self.write().archives[number as usize].mounted = Some(mapping);
                self.add_files_of(&path, &mut file, header.as_deref(), number);
                any = true;
            }
        }
        any
    }

    pub fn mount_level(&self, level: &[u8], version: &[u8]) -> bool {
        let is = |has: &Option<Vec<u8>>, wanted: &[u8]| has.as_ref().is_some_and(|has| has.eq_ignore_ascii_case(wanted));
        self.mount(|header| is(&header.level_name, level) && is(&header.level_version, version))
    }

    // ---- opening files ----

    /// The same as `look_up` for a file that is opened now: counts it, or writes to the log that it is not there if that is wanted.
    pub fn to_open(&self, folder: Option<&[u8]>, name: &[u8]) -> Option<Wanted> {
        let file = self.look_up(folder, name);
        if file.is_some() {
            // SAFETY: the promise of `new`
            unsafe { (*self.opened_so_far).fetch_add(1, Relaxed) };
        } else if self.flag(PRINT_LTX) {
            self.log(&[b"Warning : Unable to find ", name].concat());
        }
        file
    }

    fn unpack(&self, packed: &[u8], size: u32) -> Vec<u8> {
        let mut all = vec![0; size as usize];
        let (made, result) = lzo1x::decompress_some(packed, &mut all);
        if !matches!(result, Ok(()) | Err(lzo1x::Error::InputNotConsumed)) {
            all[made..].fill(0);
            self.log(format!("! packed data is damaged: only {made} of {size} bytes could be unpacked, the rest is zeroes").as_bytes());
        }
        all
    }

    /// The whole file, as `r_open` gives it to C++
    fn read_whole(&self, Wanted { name, info, mapping }: &Wanted) -> GameFile {
        let size = info.size_real;
        // SAFETY: each view has as many bytes as it was asked for, and stays until its owner is dropped.
        unsafe {
            if let Some(archive) = mapping {
                let (base, data) = disk::view(archive, info.ptr, info.size_compressed);
                if base.is_null() {
                    self.stop(&[b"can't read from file : ", name]);
                }
                let view = View(base);
                if size == info.size_compressed {
                    GameFile::over(data, size as usize, view)
                } else {
                    self.unpack(core::slice::from_raw_parts(data, info.size_compressed as usize), size).into()
                }
            } else if size < MAPPED_FROM {
                match disk::read(&c_string(name)) {
                    Ok(all) => all.into(),
                    Err(disk::LoadError::Open) => self.stop(&[b"can't open file : ", name]),
                    Err(disk::LoadError::Read) => self.stop(&[b"can't read from file : ", name]),
                }
            } else {
                let (mapped, error) = Mapped::open(&c_string(name));
                if error.is_some() {
                    self.stop(&[b"can't open file : ", name, format!(" (error {} of Windows)", mapped.error).as_bytes()]);
                }
                GameFile::over(mapped.data, mapped.size as usize, OnDiskView(mapped))
            }
        }
    }

    /// `check_for_file`. `folder` is the path of one.
    pub fn look_up(&self, folder: Option<&[u8]>, name: &[u8]) -> Option<Wanted> {
        self.refresh();
        let name = paths::update(folder.unwrap_or_default(), name);
        let state = self.read();
        let info = state.index.find(&name)?.file.info();
        let archive = state.archives.get(info.vfs as usize);
        let mapping = archive.and_then(|a| a.mounted.clone());
        drop(state);
        Some(Wanted { name, info, mapping })
    }

    /// `_register_open_file`, if that is wanted
    pub fn note_open(&self, reader: usize, name: &[u8]) {
        if !self.flag(DUMP_ACTIVITY) {
            return;
        }
        let mut opened = lock(&self.opened);
        if opened.iter().any(|o| o.name == name && o.reader != 0) {
            self.log(&[b"file opened at least twice ", name].concat());
        }
        match opened.iter_mut().find(|o| o.name == name && o.reader == 0) {
            Some(o) => {
                o.reader = reader;
                o.used += 1;
            }
            None => opened.push(Opened { reader, name: name.to_vec(), used: 1 }),
        }
    }

    pub fn note_closed(&self, reader: usize) {
        if self.flag(DUMP_ACTIVITY) {
            if let Some(o) = lock(&self.opened).iter_mut().find(|o| o.reader == reader) {
                o.reader = 0;
            }
        }
    }

    /// `_dump_open_files`: those that are open now, or those that were
    pub fn dump_open(&self, open: bool) {
        let opened = lock(&self.opened);
        let mut lines: Vec<Vec<u8>> =
            opened.iter().filter(|o| (o.reader != 0) == open).map(|o| [format!("[{}] fname:", o.used).as_bytes(), &o.name].concat()).collect();
        if !open {
            lines.insert(0, b"----un-used".to_vec());
        } else if !lines.is_empty() {
            lines.insert(0, b"----opened files".to_vec());
            lines.push(format!("----total count= {}", opened.len()).into_bytes());
        }
        lines.iter().for_each(|line| self.log(line));
    }
}

/// Part of an archive in memory
struct View(*mut u8);
// SAFETY: any thread may unmap it.
unsafe impl Send for View {}
unsafe impl Sync for View {}
impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: it comes from `view`, and nobody else has it.
        unsafe { disk::unmap(self.0) }
    }
}

/// A file on disk in memory
struct OnDiskView(Mapped);
// SAFETY: any thread may close it.
unsafe impl Send for OnDiskView {}
unsafe impl Sync for OnDiskView {}
impl Drop for OnDiskView {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        unsafe { self.0.close() }
    }
}

/// With `-file_activity`: says when a file is closed.
struct Noted {
    fs: *const FileSystem,
    file: GameFile,
}
// SAFETY: the file system stays until the game ends, and any thread may ask it.
unsafe impl Send for Noted {}
unsafe impl Sync for Noted {}
impl Drop for Noted {
    fn drop(&mut self) {
        // SAFETY: as above
        unsafe { (*self.fs).note_closed(self.file.as_ptr().addr()) }
    }
}

impl FileSystem {
    /// `r_open`. `folder`: the path of one
    pub fn open_in(&self, folder: Option<&[u8]>, path: &[u8]) -> Option<GameFile> {
        let wanted = self.to_open(folder, path)?;
        let file = self.read_whole(&wanted);
        if !self.flag(DUMP_ACTIVITY) {
            return Some(file);
        }
        self.note_open(file.as_ptr().addr(), &wanted.name);
        // SAFETY: the owner has the file with the data.
        Some(unsafe { GameFile::over(file.as_ptr(), file.len(), Noted { fs: self, file }) })
    }

    /// [`FileSystem::list`] of what is on the disk now. `folder`: the name of one
    pub fn list_now(&self, folder: &[u8], flags: u32, masks: &[&[u8]], emit: impl FnMut(Listed)) {
        // SAFETY: the promise of `new`
        let own = unsafe { &*self.flags };
        own.fetch_or(NEED_CHECK, Relaxed);
        if let Some(folder) = self.folder(folder) {
            // SAFETY: a folder stays until the end
            unsafe { (*folder).has_changed() };
        }
        self.rescan_folders();
        self.list(folder, flags, masks, emit);
        own.fetch_and(!NEED_CHECK, Relaxed);
    }

    /// The whole path of a file in a folder that `fsgame.ltx` may not have
    pub fn path_if_there(&self, folder: &[u8], name: &[u8]) -> Option<Vec<u8>> {
        self.folder_path(folder).map(|path| paths::update(&path, name))
    }
}

impl GameFiles for FileSystem {
    fn look_again(&self, folder: &CStr) {
        if let Some(folder) = self.folder(folder.to_bytes()) {
            // SAFETY: a folder stays until the end
            unsafe { (*folder).flags.fetch_or(FOLDER_NEEDS_RESCAN, Relaxed) };
        }
        self.rescan_folders();
    }
    fn list_anew(&self, folder: &CStr, flags: u32, mask: &[u8]) -> Vec<Vec<u8>> {
        let mut names = Vec::new();
        self.list_now(folder.to_bytes(), LIST_FILES | flags, &split_masks(mask), |l| names.push(l.name.to_vec()));
        names
    }
    fn flags(&self) -> *const AtomicU32 {
        self.flags
    }

    fn exists(&self, folder: Option<&CStr>, name: &[u8]) -> bool {
        let path = folder.map(|f| self.path_in(f, name));
        self.info(path.as_deref().unwrap_or(name)).is_some()
    }

    fn path_in(&self, folder: &CStr, name: &[u8]) -> Vec<u8> {
        match self.folder_path(folder.to_bytes()) {
            Some(path) => paths::update(&path, name),
            None => self.stop(&[b"There is no folder with the name ", folder.to_bytes()]),
        }
    }

    fn open(&self, path: &[u8]) -> Option<GameFile> {
        self.open_in(None, path)
    }

    fn list(&self, folder: &[u8], mask: &[u8]) -> Vec<Vec<u8>> {
        let mut names = Vec::new();
        FileSystem::list(self, folder, LIST_FILES, &split_masks(mask), |l| names.push(l.name.to_vec()));
        names
    }
}

static GAME: AtomicPtr<FileSystem> = AtomicPtr::new(ptr::null_mut());

/// # Safety
/// `fs` stays until this is called with null, and then nobody reads files any more.
pub unsafe fn set_game(fs: *mut FileSystem) {
    GAME.store(fs, Ordering::Release);
}

/// `None` before the game has one, and at its end
pub fn of_the_game() -> Option<&'static FileSystem> {
    // SAFETY: the promise of `set_game`
    unsafe { GAME.load(Ordering::Acquire).as_ref() }
}

fn loose(size: u32, time: u32) -> Info {
    Info { vfs: LOOSE, crc: 0, ptr: 0, size_real: size, size_compressed: size, modif: time }
}

/// Not 0
fn this_thread() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    thread_local!(static MINE: u64 = NEXT.fetch_add(1, Relaxed));
    MINE.with(|n| *n)
}

/// `searchForFsltx`: in the working folder, the one above it, the program's folder and the one above that
fn find_ltx(name: &[u8], program_folder: &[u8]) -> Option<Vec<u8>> {
    let below = |folder: &[u8], name: &[u8]| {
        let slash: &[u8] = if folder.is_empty() || matches!(folder.last(), Some(b'\\' | b'/')) { b"" } else { b"\\" };
        [folder, slash, name].concat()
    };
    let is_there = |path: &[u8]| disk::exists(&c_string(path));
    if is_there(name) {
        return Some(name.to_vec());
    }
    let above = below(program_folder, b"../");
    let forward = |path: Vec<u8>| path.iter().map(|&b| if b == b'\\' { b'/' } else { b }).collect::<Vec<u8>>();
    let found = [b"../", program_folder, &above].into_iter().map(|folder| below(folder, name)).find(|path| is_there(path));
    found.map(forward)
}

/// The folder of a file, with forward slashes
fn parent(path: &[u8]) -> Vec<u8> {
    let path: Vec<u8> = path.iter().map(|&b| if b == b'\\' { b'/' } else { b }).collect();
    let end = path.iter().rposition(|&b| b == b'/').unwrap_or(0);
    // the slash stays behind a drive
    let end = if end == 2 && path[1] == b':' { 3 } else { end };
    path[..end].to_vec()
}

/// Puts what a scan finds on the list, many files at a time, or keeps it for the end of a rescan.
struct Finds<'a, 'b> {
    fs: &'a FileSystem,
    starting: bool,
    waiting: Vec<(Vec<u8>, u32, u32)>,
    finds: Option<&'b mut Vec<FoundAgain>>,
}

impl Finds<'_, '_> {
    const AT_ONCE: usize = 256;

    fn flush(&mut self) {
        if self.waiting.is_empty() {
            return;
        }
        self.fs.refresh();
        let mut state = self.fs.write();
        for (name, size, time) in self.waiting.drain(..) {
            state.index.register(&name, loose(size, time), self.starting);
        }
    }
}

impl Sink for Finds<'_, '_> {
    fn add(&mut self, name: &[u8], size: u32, time: u32) {
        self.fs.check_name(name);
        if let Some(finds) = &mut self.finds {
            let archives = self.fs.counts().1;
            finds.push(FoundAgain { name: name.to_vec(), size, modif: time, archives });
            return;
        }
        self.waiting.push((name.to_vec(), size, time));
        if self.waiting.len() >= Self::AT_ONCE {
            self.flush();
        }
    }

    fn archive(&mut self, name: &[u8]) -> u32 {
        self.flush();
        self.fs.add_archive(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_of_files() {
        assert_eq!(parent(br"D:\Anomaly\fsgame.ltx"), b"D:/Anomaly");
        assert_eq!(parent(br"D:\fsgame.ltx"), b"D:/");
        assert_eq!(parent(b"../fsgame.ltx"), b"..");
        assert_eq!(parent(b"fsgame.ltx"), b"");
    }
}

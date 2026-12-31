//! Reading the folders on disk (`Recurse` and `ProcessOne` in `CLocatorAPI`).
//!
//! Kept exactly as in the C++:
//! * a folder with a file called `.xrignore` is skipped, but its name is on the list already;
//! * a folder comes on the list twice, first with its time and after its contents with zeros;
//! * whether a file is an archive is decided by the last dot of the whole path, so a file
//!   without a dot in a folder `x.db` counts as one;
//! * the contents are taken in the order of their names as they are written on disk.

use std::collections::BTreeMap;

use super::index::Index;
use super::paths::{join, update};

/// `dwFileAttributes` of Windows.
const HIDDEN: u32 = 0x02;
const FOLDER: u32 = 0x10;

/// Something in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: Vec<u8>,
    pub attributes: u32,
    pub size: u32,
    /// Seconds since 1970, as the C runtime makes them from the file's time.
    pub time: u32,
}

pub trait Disk {
    /// Everything that matches `pattern`, in any order. `None` if there is no such folder.
    fn list(&self, pattern: &[u8]) -> Option<Vec<Found>>;
    /// `ignore_path`: false for names with letters the code page does not have.
    fn exists(&self, path: &[u8]) -> bool;
}

/// Where the results go, in the order the C++ would register them.
pub trait Sink {
    fn add(&mut self, name: &[u8], size: u32, time: u32);
    /// Mounts an archive if it is new. Returns how many there are now.
    fn archive(&mut self, name: &[u8]) -> u32;
}

/// `m_init_scanned`: the folders scanned with everything below them while the game starts, and how
/// many archives there were before each scan.
pub type Scanned = BTreeMap<Vec<u8>, u32>;

/// Whether `_initialize` has to scan `folder`: not if that was done before, unless an archive that
/// came later has files there, which the loose ones have to replace again.
pub fn needs_scan(scanned: &Scanned, index: &Index, folder: &[u8], archives: u32) -> bool {
    match scanned.get(folder) {
        Some(&first) => first < archives && index.archives_touch(folder, first),
        None => true,
    }
}

pub struct Scan<'a, D, S> {
    pub disk: &'a D,
    pub sink: &'a mut S,
    /// Go into folders (`!bNoRecurse`).
    pub recurse: bool,
    /// `flNeedCheck`: leave out what [`Disk::exists`] does not find.
    pub check: bool,
    /// How many archives there are.
    pub archives: u32,
    /// While the game starts: where to note the folders that are done.
    pub scanned: Option<&'a mut Scanned>,
}

impl<D: Disk, S: Sink> Scan<'_, D, S> {
    /// `Recurse`. False if there is no such folder.
    pub fn folder(&mut self, path: &[u8]) -> bool {
        let archives = self.archives;
        let Some(mut found) = self.disk.list(&join(&[path, b"*.*"])) else { return false };
        if found.iter().any(|f| f.name.eq_ignore_ascii_case(b".xrignore")) {
            return true;
        }
        found.retain(|f| {
            f.name != b"Thumbs.db" && f.name != b".svn" && !(self.check && !self.disk.exists(&[path, &f.name].concat()))
        });
        found.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        for f in &found {
            self.one(path, f);
        }
        if !path.is_empty() {
            self.sink.add(path, 0, 0);
        }
        if self.recurse {
            if let Some(scanned) = &mut self.scanned {
                scanned.insert(path.to_vec(), archives);
            }
        }
        true
    }

    /// `ProcessOne`.
    fn one(&mut self, folder: &[u8], f: &Found) {
        if f.attributes & HIDDEN != 0 {
            return;
        }
        let path = update(folder, &f.name);
        if f.attributes & FOLDER != 0 {
            if self.recurse && f.name != b"." && f.name != b".." {
                let path = join(&[&path, b"\\"]);
                self.sink.add(&path, f.size, f.time);
                self.folder(&path);
            }
            return;
        }
        let ext = path.iter().rposition(|&b| b == b'.').map_or(&[][..], |dot| &path[dot..]);
        if ext.starts_with(b".db") || ext.starts_with(b".xdb") {
            self.archives = self.sink.archive(&path);
        } else {
            self.sink.add(&path, f.size, f.time);
        }
    }
}

/// The real disk, through the same calls as the C++.
#[cfg(windows)]
pub mod windows {
    use super::{Disk, Found};
    use core::ffi::{c_char, c_int, c_void};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    /// `WIN32_FIND_DATAA`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FindData {
        attributes: u32,
        created: FileTime,
        accessed: FileTime,
        written: FileTime,
        size_high: u32,
        size_low: u32,
        reserved: [u32; 2],
        name: [u8; 260],
        short_name: [u8; 14],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn FindFirstFileExA(
            name: *const c_char,
            level: c_int,
            data: *mut FindData,
            search: c_int,
            filter: *const c_void,
            flags: u32,
        ) -> *mut c_void;
        fn FindNextFileA(handle: *mut c_void, data: *mut FindData) -> i32;
        fn FindClose(handle: *mut c_void) -> i32;
        fn CreateFileA(
            name: *const c_char,
            access: u32,
            share: u32,
            security: *const c_void,
            creation: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn FileTimeToSystemTime(time: *const FileTime, out: *mut SystemTime) -> i32;
        fn SystemTimeToTzSpecificLocalTime(zone: *const c_void, utc: *const SystemTime, out: *mut SystemTime) -> i32;
    }
    const INVALID: *mut c_void = usize::MAX as *mut c_void;
    const FIND_BASIC: c_int = 1;
    const FIND_LARGE_FETCH: u32 = 2;
    const OPEN_EXISTING: u32 = 3;
    const READONLY_NO_BUFFERING: u32 = 0x1 | 0x2000_0000;
    /// Without it no folder can be opened, and each one would count as missing.
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const NORMAL: u32 = 0x80;

    /// `filetime_to_time_t`, cut to 32 bits as in `Register`.
    fn seconds(time: &FileTime) -> u32 {
        if time.low == 0 && time.high == 0 {
            return u32::MAX;
        }
        let (mut utc, mut local) = (SystemTime::default(), SystemTime::default());
        // SAFETY: all pointers are to live values of the right type.
        unsafe {
            if FileTimeToSystemTime(time, &mut utc) == 0
                || SystemTimeToTzSpecificLocalTime(core::ptr::null(), &utc, &mut local) == 0
            {
                return u32::MAX;
            }
            let [year, month, day, hour, minute, second] =
                [local.year, local.month, local.day, local.hour, local.minute, local.second].map(i32::from);
            const FIND_OUT_IF_SUMMER_TIME: i32 = -1;
            let mut tm = [second, minute, hour, day, month - 1, year - 1900, 0, 0, FIND_OUT_IF_SUMMER_TIME];
            crate::engine_core::crt::_mktime64(&mut tm) as u32
        }
    }

    fn c_string(text: &[u8]) -> Vec<u8> {
        [text, b"\0"].concat()
    }

    pub struct WindowsDisk;

    impl Disk for WindowsDisk {
        fn list(&self, pattern: &[u8]) -> Option<Vec<Found>> {
            let pattern = c_string(pattern);
            // SAFETY: zero is a valid value for every field; the pattern ends in a zero; the handle
            // is used until it is closed.
            unsafe {
                let mut data: FindData = core::mem::zeroed();
                let handle = FindFirstFileExA(
                    pattern.as_ptr().cast(),
                    FIND_BASIC,
                    &mut data,
                    0,
                    core::ptr::null(),
                    FIND_LARGE_FETCH,
                );
                if handle == INVALID {
                    return None;
                }
                let mut found = Vec::new();
                loop {
                    let end = data.name.iter().position(|&b| b == 0).unwrap_or(data.name.len());
                    found.push(Found {
                        name: data.name[..end].to_vec(),
                        attributes: if data.attributes == NORMAL { 0 } else { data.attributes },
                        size: data.size_low,
                        time: seconds(&data.written),
                    });
                    if FindNextFileA(handle, &mut data) == 0 {
                        break;
                    }
                }
                FindClose(handle);
                Some(found)
            }
        }

        fn exists(&self, path: &[u8]) -> bool {
            let path = c_string(path);
            // SAFETY: the path ends in a zero, and the handle is closed once.
            unsafe {
                let null = core::ptr::null_mut();
                let flags = READONLY_NO_BUFFERING | BACKUP_SEMANTICS;
                let handle = CreateFileA(path.as_ptr().cast(), 0, 0, null, OPEN_EXISTING, flags, null);
                handle != INVALID && {
                    CloseHandle(handle);
                    true
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tree(Vec<(&'static str, &'static str, u32)>);

    impl Disk for Tree {
        fn list(&self, pattern: &[u8]) -> Option<Vec<Found>> {
            let folder = String::from_utf8(pattern.strip_suffix(b"*.*").unwrap().to_vec()).unwrap();
            let found: Vec<Found> = self
                .0
                .iter()
                .filter(|(f, ..)| f.eq_ignore_ascii_case(&folder))
                .map(|&(_, name, attributes)| Found { name: name.into(), attributes, size: 5, time: 9 })
                .collect();
            (!found.is_empty()).then_some(found)
        }
        fn exists(&self, path: &[u8]) -> bool {
            !path.contains(&b'?')
        }
    }

    #[derive(Default)]
    struct Log(Vec<String>, u32);

    impl Sink for Log {
        fn add(&mut self, name: &[u8], size: u32, time: u32) {
            self.0.push(format!("{} {size} {time}", String::from_utf8_lossy(name)));
        }
        fn archive(&mut self, name: &[u8]) -> u32 {
            self.0.push(format!("archive {}", String::from_utf8_lossy(name)));
            self.1 += 1;
            self.1
        }
    }

    fn scan(recurse: bool, check: bool) -> (Vec<String>, Scanned) {
        let tree = Tree(vec![
            ("G\\", "..", FOLDER),
            ("G\\", "b", 0),
            ("G\\", "Sub", FOLDER),
            ("G\\", "A.DB0", 0),
            ("G\\", "a?", 0),
            ("G\\", "hidden", HIDDEN),
            ("G\\", "skip", FOLDER),
            ("G\\", "Thumbs.db", 0),
            ("g\\sub\\", "x.ltx", 0),
            ("g\\skip\\", ".XRignore", 0),
            ("g\\skip\\", "y", 0),
        ]);
        let (mut log, mut scanned) = (Log::default(), Scanned::new());
        let mut s =
            Scan { disk: &tree, sink: &mut log, recurse, check, archives: 0, scanned: Some(&mut scanned) };
        assert!(s.folder(b"G\\") && !s.folder(b"none\\"));
        (log.0, scanned)
    }

    #[test]
    fn order_and_exceptions() {
        let (log, scanned) = scan(true, true);
        assert_eq!(
            log,
            ["archive g\\a.db0", "g\\sub\\ 5 9", "g\\sub\\x.ltx 5 9", "g\\sub\\ 0 0", "g\\b 5 9", "g\\skip\\ 5 9", "G\\ 0 0"]
        );
        assert_eq!(scanned, Scanned::from([(b"G\\".to_vec(), 0), (b"g\\sub\\".to_vec(), 1)]));
        let (log, scanned) = scan(false, false);
        assert_eq!(log, ["archive g\\a.db0", "g\\a? 5 9", "g\\b 5 9", "G\\ 0 0"]);
        assert!(scanned.is_empty());
    }
}

//! The list of files and folders, sorted by name.
//!
//! Names are lower-case full paths with backslashes. Folders end in a backslash. A name is
//! compared byte by byte, so everything below a folder follows it directly in the list.
//!
//! Kept exactly as in the C++:
//! * a folder that is added along with a file gets the file's checksum, and only the innermost
//!   one the file's archive number;
//! * while the game starts, adding a file stops at the first parent folder that is known;
//! * the parents of `c:\x` are `c:\` and then `c:`, and `dir\x` is below `dir\` and the empty name;
//! * listing a folder does not lower-case its name, so `C:\X\` finds nothing;
//! * [`Index::list`] with [`CLAMP_EXT`] cuts at the last dot, even if that is in a folder name.
//!
//! Different from the C++: a file renamed to its own name stays in the list (the C++ reads
//! freed memory there), and a file with an empty name counts as a file (the C++ looks at the
//! byte before the name).
//!
//! The index has no lock of its own, [`super::system`] has it.

use core::borrow::Borrow;
use core::cell::Cell;
use core::cmp::Ordering;
use core::ffi::{c_char, CStr};
use core::ops::Bound;
use std::collections::BTreeSet;

use crate::ltx::pattern_match;

/// `vfs` of a file that is not in an archive.
pub const LOOSE: u32 = u32::MAX;

/// `FS_List`: what to list, and how.
pub const LIST_FILES: u32 = 1 << 0;
pub const LIST_FOLDERS: u32 = 1 << 1;
pub const CLAMP_EXT: u32 = 1 << 2;
pub const ROOT_ONLY: u32 = 1 << 3;

/// `FS_File::attrib`.
pub const ATTRIB_FOLDER: u32 = 1 << 0;
pub const ATTRIB_ARCHIVE: u32 = 1 << 1;

/// `CLocatorAPI::file`. C++ and the scripts read it through a pointer that stays valid until the
/// file is taken off the list, so an update changes it in place.
#[repr(C)]
#[derive(Debug)]
pub struct File {
    /// Zero-terminated; belongs to the [`Entry`] around this.
    name: *const c_char,
    /// Archive number, or [`LOOSE`].
    pub vfs: Cell<u32>,
    pub crc: Cell<u32>,
    /// Where the data starts in the archive.
    pub ptr: Cell<u32>,
    pub size_real: Cell<u32>,
    /// The same as `size_real` if the data is not compressed.
    pub size_compressed: Cell<u32>,
    pub modif: Cell<u32>,
}

/// The numbers of a [`File`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub vfs: u32,
    pub crc: u32,
    pub ptr: u32,
    pub size_real: u32,
    pub size_compressed: u32,
    pub modif: u32,
}

impl File {
    pub fn info(&self) -> Info {
        Info {
            vfs: self.vfs.get(),
            crc: self.crc.get(),
            ptr: self.ptr.get(),
            size_real: self.size_real.get(),
            size_compressed: self.size_compressed.get(),
            modif: self.modif.get(),
        }
    }

    fn set(&self, info: Info) {
        self.vfs.set(info.vfs);
        self.crc.set(info.crc);
        self.ptr.set(info.ptr);
        self.size_real.set(info.size_real);
        self.size_compressed.set(info.size_compressed);
        self.modif.set(info.modif);
    }
}

/// A file and the memory of its name. Always boxed: `file` must not move.
#[derive(Debug)]
pub struct Entry {
    pub file: File,
    /// Ends in a zero, and has no other.
    name: Box<[u8]>,
}

impl Entry {
    fn new(name: &[u8], info: Info) -> Sorted {
        // a name from C++ ends at its first zero
        let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
        let mut text = Vec::with_capacity(name.len() + 1);
        text.extend_from_slice(name);
        text.push(0);
        let name = text.into_boxed_slice();
        let file = File {
            name: name.as_ptr().cast(),
            vfs: Cell::new(0),
            crc: Cell::new(0),
            ptr: Cell::new(0),
            size_real: Cell::new(0),
            size_compressed: Cell::new(0),
            modif: Cell::new(0),
        };
        file.set(info);
        Sorted(Box::new(Entry { file, name }))
    }

    pub fn name(&self) -> &[u8] {
        &self.name[..self.name.len() - 1]
    }

    pub fn c_name(&self) -> &CStr {
        // SAFETY: `new` puts exactly one zero, at the end.
        unsafe { CStr::from_bytes_with_nul_unchecked(&self.name) }
    }

    pub fn is_folder(&self) -> bool {
        self.name().last() == Some(&b'\\')
    }
}

/// An [`Entry`] as the set sees it: only the name counts.
#[derive(Debug)]
struct Sorted(Box<Entry>);

impl Borrow<[u8]> for Sorted {
    fn borrow(&self) -> &[u8] {
        self.0.name()
    }
}
impl Ord for Sorted {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.name().cmp(other.0.name())
    }
}
impl PartialOrd for Sorted {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Sorted {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Sorted {}

/// One line of a listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed<'a> {
    /// Relative to the listed folder, without the extension if that was asked for.
    pub name: &'a [u8],
    pub size: u32,
    pub modif: u32,
    /// `ATTRIB_*`.
    pub attrib: u32,
}

/// First bytes of two-byte characters in the Windows code page (`_ismbblead`), none on most
/// systems. `_splitpath` skips the byte after one, which can look like a backslash.
pub type LeadBytes = [bool; 256];

#[derive(Debug)]
pub struct Index {
    files: BTreeSet<Sorted>,
    lead: LeadBytes,
    /// During a rescan: the loose files that others change.
    touched: Option<BTreeSet<Vec<u8>>>,
}

/// A file or folder that a rescan found.
#[derive(Debug, Clone, Copy)]
pub struct OnDisk<'a> {
    pub name: &'a [u8],
    pub size: u32,
    pub modif: u32,
    /// How many archives there were then.
    pub archives: u32,
}

impl Index {
    pub fn new(lead: LeadBytes) -> Self {
        Index { files: BTreeSet::new(), lead, touched: None }
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn clear(&mut self) {
        self.files.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.files.iter().map(|e| &*e.0)
    }

    pub fn find(&self, name: &[u8]) -> Option<&Entry> {
        self.files.get(name).map(|e| &*e.0)
    }

    /// `path` up to and with its last slash, as `_splitpath` sees it: drive and folder.
    fn parent<'a>(&self, path: &'a [u8]) -> &'a [u8] {
        let mut end = if path.get(1) == Some(&b':') { 2 } else { 0 };
        let mut at = end;
        while at < path.len() {
            if self.lead[path[at] as usize] {
                at += 1;
            } else if path[at] == b'\\' || path[at] == b'/' {
                end = at + 1;
            }
            at += 1;
        }
        &path[..end]
    }

    /// `Register`: adds a file or folder, or updates it, and adds the folders above a new one.
    /// `starting` is true until the file system is ready.
    pub fn register(&mut self, name: &[u8], info: Info, starting: bool) {
        let name = name.to_ascii_lowercase();
        let info = Info { modif: info.modif & !3, ..info };
        if info.vfs == LOOSE {
            self.touch(&name);
        }
        if let Some(known) = self.find(&name) {
            known.file.set(info);
            return;
        }
        self.files.insert(Entry::new(&name, info));

        let mut vfs = info.vfs;
        let mut rest = &name[..];
        while rest.len() >= 2 {
            let folder = self.parent(rest);
            if self.find(folder).is_none() {
                let info = Info { vfs, ptr: 0, size_real: 0, size_compressed: 0, modif: u32::MAX, ..info };
                self.files.insert(Entry::new(folder, info));
            } else if starting && folder != name {
                break;
            }
            rest = folder.split_last().map_or(&[], |(_, r)| r);
            vfs = LOOSE;
        }
    }

    /// Everything from `prefix` on, as long as the names start with it.
    pub fn below<'a>(&'a self, prefix: &'a [u8]) -> impl Iterator<Item = &'a Entry> {
        self.files
            .range::<[u8], _>((Bound::Included(prefix), Bound::Unbounded))
            .map(|e| &*e.0)
            .take_while(move |e| e.name().starts_with(prefix))
    }

    /// `file_list` and `file_list_open`: calls `emit` for what is below `folder`, in order.
    /// False if there is no such folder. Without masks every file is listed.
    pub fn list(&self, folder: &[u8], flags: u32, masks: &[&[u8]], mut emit: impl FnMut(Listed)) -> bool {
        if self.find(folder).is_none() {
            return false;
        }
        for e in self.below(folder).skip(1) {
            let name = &e.name()[folder.len()..];
            let slash = name.iter().position(|&b| b == b'\\');
            let info = e.file.info();
            let (name, attrib) = if e.is_folder() {
                // the first slash is the one at the end, unless the folder is in another one
                if flags & LIST_FOLDERS == 0 || (flags & ROOT_ONLY != 0 && slash != Some(name.len() - 1)) {
                    continue;
                }
                // the C++ compares with 0 here, not with LOOSE
                (name, ATTRIB_FOLDER | if info.vfs != 0 { ATTRIB_ARCHIVE } else { 0 })
            } else {
                if flags & LIST_FILES == 0 || (flags & ROOT_ONLY != 0 && slash.is_some()) {
                    continue;
                }
                if !masks.is_empty() && !masks.iter().any(|m| pattern_match(name, m)) {
                    continue;
                }
                let cut = if flags & CLAMP_EXT != 0 { name.iter().rposition(|&b| b == b'.') } else { None };
                (&name[..cut.unwrap_or(name.len())], if info.vfs != LOOSE { ATTRIB_ARCHIVE } else { 0 })
            };
            emit(Listed { name, size: info.size_real, modif: info.modif, attrib });
        }
        true
    }

    /// `dir_delete`: takes everything whose name starts with `folder` off the list, if `folder`
    /// is on it. `on_disk` is called to delete each: files first, then folders from the inside
    /// out. False if there are files and `with_files` is false; nothing changes then.
    pub fn delete_folder(&mut self, folder: &[u8], with_files: bool, mut on_disk: impl FnMut(&Entry)) -> bool {
        // Every name starts with an empty one: that would be the whole list
        if folder.is_empty() || self.find(folder).is_none() {
            return true;
        }
        let (folders, files): (Vec<&Entry>, Vec<&Entry>) = self.below(folder).partition(|e| e.is_folder());
        if !with_files && !files.is_empty() {
            return false;
        }
        let gone: Vec<Vec<u8>> = files
            .into_iter()
            .chain(folders.into_iter().rev())
            .map(|e| {
                on_disk(e);
                e.name().to_vec()
            })
            .collect();
        for name in gone {
            self.touch(&name);
            self.files.remove(&name[..]);
        }
        true
    }

    /// `file_delete`.
    pub fn delete_file(&mut self, name: &[u8], on_disk: impl FnOnce(&Entry)) -> bool {
        let Some(e) = self.files.take(name) else { return false };
        self.touch(name);
        on_disk(&e.0);
        true
    }

    /// `file_rename`: true if the file is now called `to` on the list and has to be renamed on
    /// disk. `on_disk` deletes the file that was called `to` before.
    pub fn rename(&mut self, from: &[u8], to: &[u8], overwrite: bool, on_disk: impl FnOnce() -> bool) -> bool {
        if from.eq_ignore_ascii_case(to) {
            return false;
        }
        let Some(info) = self.find(from).map(|e| e.file.info()) else { return false };
        let is_taken = self.find(to).is_some();
        if is_taken && !overwrite || !on_disk() {
            return false;
        }
        if is_taken {
            self.delete_file(to, |_| {});
        }
        self.touch(from);
        self.touch(&to.to_ascii_lowercase());
        self.files.remove(from);
        // if the lower-case name is taken as well, that file stays
        self.files.insert(Entry::new(&to.to_ascii_lowercase(), info));
        true
    }

    /// The first part of `rescan_path`. False if nothing on the list comes at or after `folder`; the C++
    /// does not scan it then. From here to `rescan_end` the list notes what others change.
    pub fn rescan_begin(&mut self, folder: &[u8]) -> bool {
        let scans = self.files.range::<[u8], _>((Bound::Included(folder), Bound::Unbounded)).next().is_some();
        if scans {
            self.touched = Some(BTreeSet::new());
        }
        scans
    }

    /// The last part of `rescan_path`: puts `found` in place of the loose files whose names start with
    /// `folder`. Without `recurse` those in its folders stay. A folder stays if something in it does, such as
    /// files from an archive. What others have changed since `rescan_begin` stays as it is.
    pub fn rescan_end(&mut self, folder: &[u8], recurse: bool, found: &[OnDisk]) {
        let touched = self.touched.take().unwrap_or_default();
        let found: Vec<(Vec<u8>, &OnDisk)> = found
            .iter()
            .map(|f| (f.name.to_ascii_lowercase(), f))
            .filter(|(name, _)| !touched.contains(name))
            .collect();
        let on_disk: BTreeSet<&[u8]> = found.iter().map(|(name, _)| &name[..]).collect();

        let below: Vec<&Entry> = self.below(folder).collect();
        let mut kept: &[u8] = &[]; // the next one that stays
        let mut gone = Vec::new();
        for e in below.into_iter().rev() {
            let name = e.name();
            if e.file.vfs.get() != LOOSE
                || (!recurse && name[folder.len()..].contains(&b'\\'))
                || on_disk.contains(name)
                || touched.contains(name)
                || (e.is_folder() && kept.starts_with(name))
            {
                kept = name;
            } else {
                gone.push(name.to_vec());
            }
        }
        for name in gone {
            self.files.remove(&name[..]);
        }

        for (name, f) in &found {
            // An archive that was mounted after the file was found goes before it
            if self.find(name).is_some_and(|e| e.file.vfs.get() != LOOSE && e.file.vfs.get() >= f.archives) {
                continue;
            }
            let info = Info { vfs: LOOSE, crc: 0, ptr: 0, size_real: f.size, size_compressed: f.size, modif: f.modif };
            self.register(name, info, false);
        }
    }

    /// Notes a change for `rescan_end`.
    fn touch(&mut self, name: &[u8]) {
        if let Some(touched) = &mut self.touched {
            touched.insert(name.to_vec());
        }
    }

    /// `archives_touch`: whether an archive from number `first` on has something below `folder`.
    pub fn archives_touch(&self, folder: &[u8], first: u32) -> bool {
        let folder = folder.to_ascii_lowercase();
        let found = self.below(&folder).any(|e| e.file.vfs.get() != LOOSE && e.file.vfs.get() >= first);
        found
    }
}

/// `_GetItemCount`. It stops at two separators in a row, so what comes after them is not counted.
pub(super) fn split_count(text: &[u8], separator: u8) -> usize {
    let mut count = 0;
    let mut at = 0;
    while let Some(p) = text[at..].iter().position(|&b| b == separator) {
        at += p + 1;
        count += 1;
        if text.get(at) == Some(&separator) {
            break;
        }
    }
    count + usize::from(at < text.len())
}

/// `_SequenceToList`: the parts of a mask such as `*.ltx,*.xml`.
pub fn split_masks(text: &[u8]) -> Vec<&[u8]> {
    let count = split_count(text, b',');
    text.split(|&b| b == b',').take(count).map(trim).filter(|m| !m.is_empty()).collect()
}

/// `_Trim`: drops everything up to the space character from both ends.
pub(super) fn trim(s: &[u8]) -> &[u8] {
    let start = s.iter().position(|&c| c > b' ').unwrap_or(s.len());
    let end = s.iter().rposition(|&c| c > b' ').map_or(start, |i| i + 1);
    &s[start..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(vfs: u32) -> Info {
        Info { vfs, crc: 7, ptr: 5, size_real: 100, size_compressed: 50, modif: 0x1003 }
    }

    fn names(x: &Index) -> Vec<String> {
        x.iter().map(|e| String::from_utf8_lossy(e.name()).into_owned()).collect()
    }

    fn listed(x: &Index, folder: &str, flags: u32, mask: &str) -> Vec<String> {
        let mut v = Vec::new();
        x.list(folder.as_bytes(), flags, &split_masks(mask.as_bytes()), |l| {
            v.push(String::from_utf8_lossy(l.name).into_owned())
        });
        v
    }

    fn sample() -> Index {
        let mut x = Index::new([false; 256]);
        for (name, vfs) in [("G\\b.x\\c.LTX", 2), ("g\\a.xml", LOOSE), ("g\\b.x\\d", LOOSE), ("g\\e.ltx", 0), ("h", 1)] {
            x.register(name.as_bytes(), info(vfs), true);
        }
        x
    }

    #[test]
    fn parents_are_added() {
        let mut x = Index::new([false; 256]);
        x.register(b"C:\\Game\\sub\\F.txt", info(3), true);
        assert_eq!(names(&x), ["c:", "c:\\", "c:\\game\\", "c:\\game\\sub\\", "c:\\game\\sub\\f.txt"]);
        let folder = |n: &str| x.find(n.as_bytes()).unwrap().file.info();
        let empty = Info { vfs: 3, crc: 7, ptr: 0, size_real: 0, size_compressed: 0, modif: u32::MAX };
        assert_eq!(folder("c:\\game\\sub\\"), empty);
        assert_eq!(folder("c:\\game\\"), Info { vfs: LOOSE, ..empty });
        assert_eq!(folder("c:\\game\\sub\\f.txt"), Info { modif: 0x1000, ..info(3) });
    }

    #[test]
    fn a_missing_grandparent_comes_back_only_after_the_start() {
        for (starting, count) in [(true, 3), (false, 4)] {
            let mut x = Index::new([false; 256]);
            x.register(b"ab\\cd\\e", info(LOOSE), true);
            x.delete_file(b"ab\\", |_| ());
            x.register(b"ab\\cd\\f", info(LOOSE), starting);
            assert_eq!(x.find(b"ab\\").is_some(), !starting);
            assert_eq!(x.len(), count + 1, "{:?}", names(&x));
        }
    }

    #[test]
    fn a_trail_byte_is_no_slash() {
        let mut lead = [false; 256];
        lead[0x83] = true;
        for (lead, want) in [(lead, 3), ([false; 256], 4)] {
            let mut x = Index::new(lead);
            x.register(b"dir\\\x83\\x", info(LOOSE), true);
            // the empty name is above "dir\"
            assert_eq!(x.len(), want);
        }
    }

    #[test]
    fn an_update_keeps_the_address() {
        let mut x = sample();
        let before: *const File = &x.find(b"g\\e.ltx").unwrap().file;
        x.register(b"g\\E.ltx", info(9), false);
        let after = &x.find(b"g\\e.ltx").unwrap().file;
        assert!(std::ptr::eq(before, after));
        assert_eq!(after.vfs.get(), 9);
    }

    #[test]
    fn lists() {
        let x = sample();
        assert_eq!(listed(&x, "g\\", LIST_FILES, ""), ["a.xml", "b.x\\c.ltx", "b.x\\d", "e.ltx"]);
        assert_eq!(listed(&x, "g\\", LIST_FILES | ROOT_ONLY, ""), ["a.xml", "e.ltx"]);
        assert_eq!(listed(&x, "g\\", LIST_FILES | CLAMP_EXT, ""), ["a", "b.x\\c", "b", "e"]);
        assert_eq!(listed(&x, "g\\", LIST_FILES, " *.ltx , "), ["b.x\\c.ltx", "e.ltx"]);
        assert_eq!(listed(&x, "g\\", LIST_FOLDERS | ROOT_ONLY, "*.ltx"), ["b.x\\"]);
        // Masks are for the name below the folder, never for the whole one: graphics/textures_ahead.rs
        assert_eq!(listed(&x, "g\\", LIST_FILES, "b.x\\*.ltx"), ["b.x\\c.ltx"]);
        assert!(listed(&x, "g\\", LIST_FILES, "g\\b.x\\*.ltx").is_empty());
        assert!(!x.list(b"G\\", LIST_FILES, &[], |_| ()));
        assert_eq!(split_masks(b"a,,b"), [b"a"]);
        assert_eq!(split_masks(b"a, ,b"), [b"a", b"b"]);
    }

    #[test]
    fn deleting_a_folder() {
        let mut x = sample();
        assert!(!x.delete_folder(b"g\\", false, |_| panic!()));
        let mut order = Vec::new();
        assert!(x.delete_folder(b"g\\b.x\\", true, |e| order.push(e.name().to_vec())));
        assert_eq!(order, [&b"g\\b.x\\c.ltx"[..], b"g\\b.x\\d", b"g\\b.x\\"]);
        assert_eq!(names(&x), ["g\\", "g\\a.xml", "g\\e.ltx", "h"]);
        assert!(x.delete_folder(b"nothing\\", false, |_| panic!()));
        assert!(x.delete_folder(b"", true, |_| panic!()));
    }

    #[test]
    fn renaming() {
        let mut x = sample();
        assert!(!x.rename(b"g\\a.xml", b"h", false, || panic!()));
        // the disk does not want to: both stay
        assert!(!x.rename(b"g\\a.xml", b"h", true, || false) && x.find(b"g\\a.xml").is_some());
        assert!(x.rename(b"g\\a.xml", b"h", true, || true));
        assert_eq!((x.find(b"g\\a.xml").is_none(), x.find(b"h").unwrap().file.vfs.get()), (true, LOOSE));
        // onto itself, in any case: nothing happens
        assert!(!x.rename(b"h", b"H", true, || panic!()) && x.find(b"h").is_some());
        assert!(!x.rename(b"none", b"h", true, || panic!()));
    }

    #[test]
    fn a_folder_is_read_again() {
        fn on_disk(name: &str, archives: u32) -> OnDisk<'_> {
            OnDisk { name: name.as_bytes(), size: 9, modif: 8, archives }
        }
        let mut x = sample();
        assert!(!x.rescan_begin(b"x"));
        assert!(x.rescan_begin(b"g\\"));
        // nothing is gone before the end
        assert_eq!(names(&x), names(&sample()));
        x.rescan_end(b"g\\", false, &[]);
        assert_eq!(names(&x), ["g\\", "g\\b.x\\", "g\\b.x\\c.ltx", "g\\b.x\\d", "g\\e.ltx", "h"]);

        // The folder of the archive's file stays without being on disk. What others add or delete meanwhile counts.
        x.register(b"g\\old", info(LOOSE), false);
        assert!(x.rescan_begin(b"g\\"));
        x.register(b"g\\new", info(LOOSE), false);
        assert!(x.delete_file(b"g\\old", |_| ()));
        x.rescan_end(b"g\\", true, &[on_disk("g\\old", 3), on_disk("g\\E.ltx", 0), on_disk("g\\b.x\\c.ltx", 3)]);
        assert_eq!(names(&x), ["g\\", "g\\b.x\\", "g\\b.x\\c.ltx", "g\\e.ltx", "g\\new", "h"]);
        let vfs = |n: &str| x.find(n.as_bytes()).unwrap().file.vfs.get();
        assert_eq!((vfs("g\\e.ltx"), vfs("g\\b.x\\c.ltx")), (0, LOOSE));
        assert!(x.touched.is_none());

        let x = sample();
        assert!(x.archives_touch(b"G\\B", 2) && !x.archives_touch(b"g\\b", 3));
    }
}

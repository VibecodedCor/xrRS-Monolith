//! Opens files on disk for `src/xrCore/FS.cpp` and `CFileWriter` in `FS_internal.h`: whole files,
//! files and pieces of archives mapped into memory, and files to write.
//!
//! What other programs may do with a file while it is open is the same as in the C++: anything
//! for a file that is loaded at once, reading and writing for a mapped one that is only read,
//! only reading for the others.

/// The part of an archive that has to be mapped to reach `size` bytes at `offset`, as
/// (start, size, bytes before the data). Views start at multiples of `granularity`.
pub fn view_for(offset: u32, size: u32, archive_size: u32, granularity: u32) -> (u32, u32, u32) {
    let start = offset / granularity * granularity;
    let end = offset.wrapping_add(size).div_ceil(granularity).wrapping_mul(granularity).min(archive_size);
    (start, end.wrapping_sub(start), offset - start)
}

/// The C runtime's `errno` for an error of Windows, for the engine's messages.
pub fn errno(windows_error: i32) -> i32 {
    match windows_error {
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => 2,                            // ENOENT
        4 => 24,                                                               // EMFILE
        8 | 7 | 9 | 1816 => 12,                                                // ENOMEM
        5 | 16 | 65 | 82 | 83 | 108 | 132 | 158 | 167 | 19..=36 => 13,         // EACCES
        80 | 183 => 17,                                                        // EEXIST
        112 => 28,                                                             // ENOSPC
        _ => 22,                                                               // EINVAL
    }
}

/// The folders in a path, outermost first: everything before a backslash that is not the first
/// character. `VerifyPath` makes them all.
pub fn folders(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    path.iter().enumerate().skip(1).filter(|(_, &b)| b == b'\\').map(|(i, _)| &path[..i])
}

#[cfg(windows)]
pub mod windows {
    use super::super::writer::{FileWriter, Writer};
    use super::{errno, folders, view_for};
    use core::ffi::{c_char, c_void, CStr};
    use core::ptr;
    use std::ffi::CString;
    use std::fs::File;
    use std::io::Read;
    use std::os::windows::io::{FromRawHandle, IntoRawHandle};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileA(
            name: *const c_char,
            access: u32,
            share: u32,
            security: *const c_void,
            creation: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
        fn CreateDirectoryA(name: *const c_char, security: *const c_void) -> i32;
        fn CreateFileMappingA(file: *mut c_void, security: *const c_void, protect: u32, high: u32, low: u32, name: *const c_char) -> *mut c_void;
        fn MapViewOfFile(mapping: *mut c_void, access: u32, offset_high: u32, offset_low: u32, size: usize) -> *mut c_void;
        fn UnmapViewOfFile(view: *const c_void) -> i32;
        fn GetFileSize(file: *mut c_void, high: *mut u32) -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetLastError() -> u32;
        fn Sleep(milliseconds: u32);
        fn GetSystemInfo(info: *mut c_void);
        fn GetFileAttributesA(name: *const c_char) -> u32;
        fn GetFullPathNameA(name: *const c_char, size: u32, out: *mut c_char, file_part: *mut *mut c_char) -> u32;
        fn DeleteFileA(name: *const c_char) -> i32;
        fn RemoveDirectoryA(name: *const c_char) -> i32;
        fn MoveFileExA(from: *const c_char, to: *const c_char, flags: u32) -> i32;
    }

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const SHARE_READ: u32 = 1;
    const SHARE_WRITE: u32 = 2;
    const CREATE_ALWAYS: u32 = 2;
    const OPEN_EXISTING: u32 = 3;
    const NORMAL: u32 = 0x80;
    const PAGE_READONLY: u32 = 2;
    const FILE_MAP_READ: u32 = 4;

    /// The handle, or the error of Windows.
    fn create(name: &CStr, access: u32, share: u32, creation: u32) -> Result<*mut c_void, u32> {
        // SAFETY: the name is a C string, the rest are numbers
        let handle = unsafe { CreateFileA(name.as_ptr(), access, share, ptr::null(), creation, NORMAL, ptr::null_mut()) };
        if handle as isize == -1 {
            // SAFETY: no arguments
            Err(unsafe { GetLastError() })
        } else {
            Ok(handle)
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    pub enum LoadError {
        Open,
        Read,
    }

    /// `FileDownload`: the whole file, in memory from `alloc`. A second try if it cannot be
    /// opened at first. The memory is lost if reading fails; the game stops then.
    ///
    /// # Safety
    /// `alloc` must return room for as many bytes as it is asked for.
    pub unsafe fn load(name: &CStr, alloc: impl FnOnce(u32) -> *mut u8) -> Result<(*mut u8, u32), LoadError> {
        let open = || create(name, GENERIC_READ, SHARE_READ | SHARE_WRITE, OPEN_EXISTING);
        let handle = open().or_else(|_| {
            Sleep(1);
            open()
        });
        let mut file = File::from_raw_handle(handle.map_err(|_| LoadError::Open)?);
        let size = file.metadata().map_err(|_| LoadError::Read)?.len();
        let size = i32::try_from(size).map_err(|_| LoadError::Read)? as u32;
        let data = alloc(size);
        if size != 0 {
            // zeroed, because Read wants initialised memory
            ptr::write_bytes(data, 0, size as usize);
            file.read_exact(core::slice::from_raw_parts_mut(data, size as usize)).map_err(|_| LoadError::Read)?;
        }
        Ok((data, size))
    }

    /// The whole file, in memory of Rust.
    pub fn read(name: &CStr) -> Result<Vec<u8>, LoadError> {
        let mut data = Vec::new();
        // SAFETY: `load` asks once and fills what it gets.
        unsafe {
            load(name, |size| {
                data = vec![0; size as usize];
                data.as_mut_ptr()
            })?;
        }
        Ok(data)
    }

    /// Part of a file is or will be in memory. The last one who has it closes it.
    pub struct Mapping {
        handle: *mut c_void,
        size: u32,
    }

    // SAFETY: a handle may be used and closed by any thread
    unsafe impl Send for Mapping {}
    unsafe impl Sync for Mapping {}

    impl Mapping {
        pub fn handle(&self) -> *mut c_void {
            self.handle
        }
    }

    impl Drop for Mapping {
        fn drop(&mut self) {
            // SAFETY: the handle is ours
            unsafe { CloseHandle(self.handle) };
        }
    }

    /// `archive::open`: the file to read its tables, and the mapping for what is in it. `None` if it cannot be opened or is empty.
    pub fn open_archive(name: &CStr) -> Option<(File, Arc<Mapping>)> {
        let handle = create(name, GENERIC_READ, SHARE_READ | SHARE_WRITE, OPEN_EXISTING).ok()?;
        // SAFETY: the handle is new and nobody else has it
        unsafe {
            let file = File::from_raw_handle(handle);
            let mapping = CreateFileMappingA(handle, ptr::null(), PAGE_READONLY, 0, 0, ptr::null());
            let size = GetFileSize(handle, ptr::null_mut());
            (!mapping.is_null()).then(|| (file, Arc::new(Mapping { handle: mapping, size })))
        }
    }

    /// `dwAllocationGranularity`: a view of a file starts at a multiple of it.
    pub fn granularity() -> u32 {
        static KNOWN: AtomicU32 = AtomicU32::new(0);
        let known = KNOWN.load(Ordering::Relaxed);
        if known != 0 {
            return known;
        }
        let mut info = [0u32; 12]; // SYSTEM_INFO, 48 bytes
        // SAFETY: there is room for it
        unsafe { GetSystemInfo(info.as_mut_ptr().cast()) };
        KNOWN.store(info[10], Ordering::Relaxed);
        info[10]
    }

    pub fn exists(path: &CStr) -> bool {
        // SAFETY: the path is a C string
        unsafe { GetFileAttributesA(path.as_ptr()) != u32::MAX }
    }

    /// The path from the drive on
    pub fn full_path(path: &CStr) -> Option<Vec<u8>> {
        let mut out = vec![0u8; 1024];
        // SAFETY: the path is a C string, and `out` has as much room as it says
        let len = unsafe { GetFullPathNameA(path.as_ptr(), out.len() as u32, out.as_mut_ptr().cast(), ptr::null_mut()) } as usize;
        (len != 0 && len < out.len()).then(|| {
            out.truncate(len);
            out
        })
    }

    /// `unlink`: a file that is read-only stays.
    pub fn remove_file(name: &CStr) {
        // SAFETY: the name is a C string
        unsafe { DeleteFileA(name.as_ptr()) };
    }

    /// `_rmdir`: a folder stays if there is something in it.
    pub fn remove_folder(name: &CStr) {
        // SAFETY: the name is a C string
        unsafe { RemoveDirectoryA(name.as_ptr()) };
    }

    /// Whether it worked. If not, both files are as they were.
    pub fn rename(from: &CStr, to: &CStr, overwrite: bool) -> bool {
        const REPLACE_EXISTING: u32 = 1;
        const COPY_ALLOWED: u32 = 2;
        let flags = COPY_ALLOWED | if overwrite { REPLACE_EXISTING } else { 0 };
        // SAFETY: the names are C strings
        unsafe { MoveFileExA(from.as_ptr(), to.as_ptr(), flags) != 0 }
    }

    /// `XrRsMapped` in C++.
    #[repr(C)]
    pub struct Mapped {
        pub file: *mut c_void,
        pub mapping: *mut c_void,
        pub data: *mut u8,
        pub size: u32,
        /// The error of Windows where it did not work.
        pub error: u32,
    }

    /// What did not work, in the order of the C++'s checks.
    #[repr(i32)]
    #[derive(Clone, Copy)]
    pub enum MapError {
        Open = 1,
        Empty = 2,
        Map = 3,
    }

    impl Mapped {
        /// On an error the game stops, so what is open by then stays open, as in the C++.
        pub fn open(name: &CStr) -> (Self, Option<MapError>) {
            let mut m = Mapped { file: ptr::null_mut(), mapping: ptr::null_mut(), data: ptr::null_mut(), size: 0, error: 0 };
            m.file = match create(name, GENERIC_READ, SHARE_READ | SHARE_WRITE, OPEN_EXISTING) {
                Ok(file) => file,
                Err(error) => {
                    m.error = error;
                    return (m, Some(MapError::Open));
                }
            };
            // SAFETY: the handles come from the calls before
            unsafe {
                m.size = GetFileSize(m.file, ptr::null_mut());
                if m.size == 0 {
                    m.error = GetLastError();
                    return (m, Some(MapError::Empty));
                }
                m.mapping = CreateFileMappingA(m.file, ptr::null(), PAGE_READONLY, 0, 0, ptr::null());
                if !m.mapping.is_null() {
                    m.data = MapViewOfFile(m.mapping, FILE_MAP_READ, 0, 0, 0).cast();
                }
                if m.data.is_null() {
                    m.error = GetLastError();
                    return (m, Some(MapError::Map));
                }
            }
            (m, None)
        }

        /// # Safety
        /// Nothing may use the data any more. Parts that are null are left out.
        pub unsafe fn close(&mut self) {
            if !self.data.is_null() {
                UnmapViewOfFile(self.data.cast());
            }
            for handle in [self.mapping, self.file] {
                if !handle.is_null() {
                    CloseHandle(handle);
                }
            }
            *self = Mapped { file: ptr::null_mut(), mapping: ptr::null_mut(), data: ptr::null_mut(), size: 0, error: 0 };
        }
    }

    /// Maps `size` bytes at `offset` of an archive: (what to unmap, the data). Null if it fails.
    pub fn view(mapping: &Mapping, offset: u32, size: u32) -> (*mut u8, *mut u8) {
        let (start, mapped, before) = view_for(offset, size, mapping.size, granularity());
        // SAFETY: Windows checks all of it
        let base: *mut u8 = unsafe { MapViewOfFile(mapping.handle, FILE_MAP_READ, 0, start, mapped as usize) }.cast();
        (base, if base.is_null() { base } else { base.wrapping_add(before as usize) })
    }

    /// # Safety
    /// `base` must come from [`view`] or a window, or be null; nothing may use it any more.
    pub unsafe fn unmap(base: *mut u8) {
        UnmapViewOfFile(base.cast());
    }

    /// `VerifyPath`: makes the folders that a path names. Those that are there stay as they are.
    pub fn make_folders(path: &[u8]) {
        for folder in folders(path) {
            if let Ok(name) = CString::new(folder) {
                // SAFETY: the name is a C string
                unsafe { CreateDirectoryA(name.as_ptr(), ptr::null()) };
            }
        }
    }

    /// `CFileWriter`: makes the file, or empties the one that is there, and makes the folders
    /// before that. `exclusive`: other programs can only read it meanwhile. The error is an `errno`.
    pub fn create_writer(name: &CStr, exclusive: bool) -> Result<FileWriter, i32> {
        make_folders(name.to_bytes());
        let share = if exclusive { SHARE_READ } else { SHARE_READ | SHARE_WRITE };
        let handle = create(name, GENERIC_WRITE, share, CREATE_ALWAYS).map_err(|e| errno(e as i32))?;
        // SAFETY: the handle is new and nobody else has it
        Ok(Writer::new(unsafe { File::from_raw_handle(handle) }))
    }

    /// Writes the rest, closes the file and looks how long it is: its length, or the `errno`
    /// of the first thing that did not work.
    pub fn close_writer(w: FileWriter) -> Result<u64, i32> {
        const EIO: i32 = 5;
        let code = |e: std::io::Error| e.raw_os_error().map_or(EIO, errno);
        let (file, end) = w.finish().map_err(code)?;
        let size = file.metadata().map_err(code)?.len();
        // SAFETY: the handle leaves the file and is closed once
        let closed = unsafe { CloseHandle(file.into_raw_handle()) } != 0;
        if closed && size == end {
            Ok(end)
        } else {
            Err(EIO)
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_start_at_the_granularity() {
        assert_eq!(view_for(0, 10, 1000, 64), (0, 64, 0));
        assert_eq!(view_for(70, 10, 1000, 64), (64, 64, 6));
        assert_eq!(view_for(120, 10, 1000, 64), (64, 128, 56));
        assert_eq!(view_for(64, 64, 1000, 64), (64, 64, 0));
        // never past the end of the archive
        assert_eq!(view_for(990, 10, 1000, 64), (960, 40, 30));
    }

    #[test]
    fn folders_of_a_path() {
        let all = |p: &str| folders(p.as_bytes()).map(|f| String::from_utf8(f.to_vec()).unwrap()).collect::<Vec<_>>();
        assert_eq!(all("c:\\a\\b\\file.x"), ["c:", "c:\\a", "c:\\a\\b"]);
        assert_eq!(all("\\a\\file"), ["\\a"]);
        assert_eq!(all("c:/a/file"), [""; 0]);
        assert_eq!(all("a\\\\b"), ["a", "a\\"]);
        assert_eq!(all(""), [""; 0]);
    }
}

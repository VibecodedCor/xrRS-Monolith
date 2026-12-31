//! The files of the running game, for the parts of Rust that read some: loose or from an archive, unpacked, without a
//! way through C++. C++ opens its files with `FS` (`src/xrCore/LocatorAPI.h`), which asks the same list.

use core::ffi::CStr;
use core::ops::Deref;
use core::sync::atomic::AtomicU32;
use std::any::Any;

/// A file in memory, until this is dropped.
pub struct GameFile {
    data: *const u8,
    len: usize,
    _owner: Box<dyn Any + Send + Sync>,
}

// SAFETY: the data does not change, and the owner may be dropped by any thread.
unsafe impl Send for GameFile {}
unsafe impl Sync for GameFile {}

impl GameFile {
    /// # Safety
    /// `data` has `len` bytes that stay as they are until `owner` is dropped. It may be null if `len` is 0.
    pub unsafe fn over(data: *const u8, len: usize, owner: impl Any + Send + Sync) -> Self {
        GameFile { data: if len == 0 { core::ptr::NonNull::dangling().as_ptr() } else { data }, len, _owner: Box::new(owner) }
    }

    /// The same bytes for longer than the borrow.
    ///
    /// # Safety
    /// Not to be used after `self` is dropped.
    pub unsafe fn data(&self) -> &'static [u8] {
        core::slice::from_raw_parts(self.data, self.len)
    }
}

impl From<Vec<u8>> for GameFile {
    fn from(all: Vec<u8>) -> Self {
        // SAFETY: a vector that nobody changes keeps its data in one place.
        unsafe { GameFile::over(all.as_ptr(), all.len(), all) }
    }
}

impl Deref for GameFile {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: the borrow ends before `self` does.
        unsafe { self.data() }
    }
}

/// Any thread may ask. Folders are names of `fsgame.ltx`, such as `$game_sounds$`; one that is not there stops the game.
pub trait GameFiles: Sync {
    /// Without a folder the name is a whole path.
    fn exists(&self, folder: Option<&CStr>, name: &[u8]) -> bool;
    /// The whole path
    fn path_in(&self, folder: &CStr, name: &[u8]) -> Vec<u8>;
    /// `None` if there is no such file. `path` is a whole one.
    fn open(&self, path: &[u8]) -> Option<GameFile>;
    /// All files below a folder that fit the mask, sorted by name. `folder` may be a path too.
    fn list(&self, folder: &[u8], mask: &[u8]) -> Vec<Vec<u8>>;

    /// The folder is read from the disk again.
    fn look_again(&self, _folder: &CStr) {}
    /// The names of files in a folder as they are on the disk now. `flags`: more than that they are files
    fn list_anew(&self, folder: &CStr, _flags: u32, mask: &[u8]) -> Vec<Vec<u8>> {
        self.list(folder.to_bytes(), mask)
    }
    /// `m_Flags` of C++
    fn flags(&self) -> *const AtomicU32 {
        core::ptr::null()
    }

    /// The whole path in the first of these folders that has the file
    fn find(&self, folders: &[&CStr], name: &[u8]) -> Option<Vec<u8>> {
        folders.iter().map(|folder| self.path_in(folder, name)).find(|path| self.exists(None, path))
    }
}

/// Before the game has a file system
struct NoFiles;

impl GameFiles for NoFiles {
    fn exists(&self, _: Option<&CStr>, _: &[u8]) -> bool {
        false
    }
    fn path_in(&self, _: &CStr, name: &[u8]) -> Vec<u8> {
        name.to_vec()
    }
    fn open(&self, _: &[u8]) -> Option<GameFile> {
        None
    }
    fn list(&self, _: &[u8], _: &[u8]) -> Vec<Vec<u8>> {
        Vec::new()
    }
}

/// The files of the running game
#[cfg(windows)]
pub fn files() -> &'static dyn GameFiles {
    super::system::of_the_game().map_or(&NoFiles, |fs| fs)
}

#[cfg(not(windows))]
pub use rigs::files;

/// The test rigs in `oracle` run where there is no Windows, and give their files to both sides through this.
#[cfg(not(windows))]
mod rigs {
    use super::*;
    use core::ffi::{c_char, c_int, c_void};
    use core::sync::atomic::{AtomicPtr, Ordering};

    /// `XrRsRigFiles` in `oracle/common/game_files.h`
    #[repr(C)]
    pub struct RigFiles {
        /// `folder` is null for a whole path.
        exists: unsafe extern "C" fn(folder: *const c_char, name: *const c_char) -> c_int,
        /// `to` has room for a `string_path`.
        path_in: unsafe extern "C" fn(folder: *const c_char, name: *const c_char, to: *mut c_char),
        /// Null if there is no such file
        open: unsafe extern "C" fn(path: *const c_char, data: *mut *const u8, len: *mut u32) -> *mut c_void,
        close: unsafe extern "C" fn(file: *mut c_void),
        list: unsafe extern "C" fn(folder: *const c_char, mask: *const c_char, each: unsafe extern "C" fn(*mut c_void, *const c_char), to: *mut c_void),
    }

    static GIVEN: AtomicPtr<RigFiles> = AtomicPtr::new(core::ptr::null_mut());

    /// # Safety
    /// `files` stays, and its functions do what is said above.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_rig_files(files: *const RigFiles) {
        GIVEN.store(files.cast_mut(), Ordering::Release);
    }

    pub fn files() -> &'static dyn GameFiles {
        // SAFETY: the promise of `xr_rs_rig_files`
        unsafe { GIVEN.load(Ordering::Acquire).as_ref() }.map_or(&NoFiles, |files| files)
    }

    struct Open(&'static RigFiles, *mut c_void);
    // SAFETY: rigs only give files that any thread may close.
    unsafe impl Send for Open {}
    unsafe impl Sync for Open {}
    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: `open` gave it, and it is closed once.
            unsafe { (self.0.close)(self.1) }
        }
    }

    fn c_text(text: &[u8]) -> Vec<u8> {
        [text, b"\0"].concat()
    }

    // SAFETY, for all of these: the promise of `xr_rs_rig_files`; the texts end with a zero.
    impl GameFiles for RigFiles {
        fn exists(&self, folder: Option<&CStr>, name: &[u8]) -> bool {
            unsafe { (self.exists)(folder.map_or(core::ptr::null(), CStr::as_ptr), c_text(name).as_ptr().cast()) != 0 }
        }
        fn path_in(&self, folder: &CStr, name: &[u8]) -> Vec<u8> {
            let mut to = [0 as c_char; 520];
            unsafe {
                (self.path_in)(folder.as_ptr(), c_text(name).as_ptr().cast(), to.as_mut_ptr());
                CStr::from_ptr(to.as_ptr()).to_bytes().to_vec()
            }
        }
        fn open(&self, path: &[u8]) -> Option<GameFile> {
            let (mut data, mut len) = (core::ptr::null(), 0);
            unsafe {
                let file = (self.open)(c_text(path).as_ptr().cast(), &mut data, &mut len);
                let me: &'static RigFiles = &*core::ptr::from_ref(self);
                (!file.is_null()).then(|| GameFile::over(data, len as usize, Open(me, file)))
            }
        }
        fn list(&self, folder: &[u8], mask: &[u8]) -> Vec<Vec<u8>> {
            unsafe extern "C" fn each(to: *mut c_void, name: *const c_char) {
                (*to.cast::<Vec<Vec<u8>>>()).push(CStr::from_ptr(name).to_bytes().to_vec());
            }
            let mut names: Vec<Vec<u8>> = Vec::new();
            unsafe { (self.list)(c_text(folder).as_ptr().cast(), c_text(mask).as_ptr().cast(), each, (&raw mut names).cast()) };
            names
        }
    }
}

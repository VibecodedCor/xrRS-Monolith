//! `IReader` and `CMemoryWriter`, by which C++ reads and writes nearly every binary file of the game, and `IWriter` for a file on
//! disk. The sums are in [`crate::core_code::stream`]; Rust reads with that itself.
//!
//! Damaged data does not stop a reader: behind the end of the file are zeros.

use super::{memory, say};
use crate::core_code::stream::{Found, Reader};
use crate::file_system::game::GameFile;
use crate::file_system::read_ffi::with_reader;
#[cfg(windows)]
use crate::file_system::{open::windows as disk, writer::FileWriter};
use crate::{crash, lzhuf};
#[cfg(windows)]
use core::ffi::CStr;
use core::ptr::{self, null_mut};
use core::slice;
use std::ffi::CString;

/// `IReader`. C++ and the scripts (`scripts/readers.rs`) read most of it themselves.
#[repr(C)]
pub struct GameReader {
    /// The file, if it goes with this. Null for a part of another reader's
    owner: *mut GameFile,
    /// Where the chunk begins that was asked for last
    last_pos: u32,
    data: *const u8,
    pos: i32,
    size: i32,
    /// Where the next chunk of the reader begins that this is a part of
    next: i32,
    /// From `data` to the end of the file, if that is more than `size`
    room: i32,
}
const _: () = assert!(size_of::<GameReader>() == 40 && core::mem::offset_of!(GameReader, data) == 16 && core::mem::offset_of!(GameReader, room) == 36);

/// Reads from an `IReader`, as far as its file goes.
///
/// # Safety
/// It is one.
pub(crate) unsafe fn read<R>(from: *mut core::ffi::c_void, work: impl FnOnce(&mut Reader) -> R) -> R {
    let from = unsafe { &mut *from.cast::<GameReader>() };
    unsafe { from.with(from.size.max(from.room), work) }
}

/// What is left in an `IReader`, for something that says how much of it was for it. The next one reads behind that.
///
/// # Safety
/// It is one.
pub(crate) unsafe fn read_rest(from: *mut core::ffi::c_void, work: impl FnOnce(&[u8]) -> u32) {
    let from = unsafe { &mut *from.cast::<GameReader>() };
    let begin = from.pos;
    let rest = unsafe { from.rest() };
    from.pos = begin + work(rest) as i32;
}

impl GameReader {
    /// For who reads these as long as they are there
    pub(crate) fn of_bytes(bytes: &[u8]) -> GameReader {
        GameReader { owner: null_mut(), last_pos: 0, data: bytes.as_ptr(), pos: 0, size: bytes.len() as i32, next: 0, room: 0 }
    }
    /// For C++, which frees it
    pub(crate) fn of_file(file: GameFile, next: i32) -> *mut GameReader {
        let (data, size) = (file.as_ptr(), file.len() as i32);
        memory::new(GameReader { owner: Box::into_raw(Box::new(file)), last_pos: 0, data, pos: 0, size, next, room: 0 })
    }

    /// # Safety
    /// For all of these: the data is still there.
    unsafe fn with<'a, R>(&mut self, size: i32, work: impl FnOnce(&mut Reader<'a>) -> R) -> R {
        unsafe { with_reader(self.data, size, &mut self.pos, &mut self.last_pos, work) }
    }

    /// How much of the file is behind this place: a chunk may be read beyond its size. Tools for mods change names and leave the
    /// size as it was.
    fn behind(&self) -> i32 {
        let end = self.size.max(self.room);
        if (0..=end).contains(&self.pos) { end - self.pos } else { 0 }
    }

    unsafe fn here(&self) -> *const u8 {
        self.data.wrapping_offset(self.pos as isize)
    }

    unsafe fn read(&mut self, to: *mut u8, count: i32) {
        let there = count.min(self.behind()).max(0) as usize;
        let count_there = count.max(0) as usize;
        unsafe {
            ptr::copy_nonoverlapping(self.here(), to, there);
            ptr::write_bytes(to.add(there), 0, count_there - there);
        }
        self.pos = self.pos.wrapping_add(count);
    }

    /// All that is left. The reader is at its end then.
    pub(super) unsafe fn rest(&mut self) -> &'static [u8] {
        let left = usize::try_from(self.size.saturating_sub(self.pos)).unwrap_or(0);
        let rest = if left == 0 { &[] } else { unsafe { slice::from_raw_parts(self.here(), left) } };
        self.pos += left as i32;
        rest
    }

    /// All of it, from its beginning, where it is read next
    pub(crate) fn whole<'a>(&mut self) -> &'a [u8] {
        self.pos = 0;
        // SAFETY: a reader has so much. What it reads stays as long as the reader.
        if self.data.is_null() { &[] } else { unsafe { slice::from_raw_parts(self.data, self.size.max(0) as usize) } }
    }

    unsafe fn find(&mut self, id: u32) -> Option<Found> {
        let (found, fixes) = unsafe {
            self.with(self.size, |r| {
                let found = r.find_chunk(id);
                (found, r.thm_fixes().iter().map(|f| (f.id, f.wrong, f.correct)).collect::<Vec<_>>())
            })
        };
        for (id, wrong, correct) in fixes {
            say::say(format!("THM chunk {id} fixed, wrong size = {wrong}, correct size = {correct}"));
        }
        found
    }

    /// The part of so many bytes from here on, for C++
    unsafe fn part(&self, size: u32, is_packed: bool) -> *mut GameReader {
        let next = self.pos.wrapping_add(size as i32);
        unsafe {
            if is_packed {
                let packed = slice::from_raw_parts(self.here(), size as usize);
                return GameReader::of_file(unpacked(packed).into(), next);
            }
            let size = (size.min(self.behind() as u32)) as i32;
            memory::new(GameReader { owner: null_mut(), last_pos: 0, data: self.here(), pos: 0, size, next, room: self.behind() })
        }
    }
}

/// A chunk that was packed with LZHUF. Without a right header it is empty, and what is damaged is zeros.
fn unpacked(packed: &[u8]) -> Vec<u8> {
    let mut all = vec![0; lzhuf::max_output(packed).unwrap_or(0)];
    let size = if all.is_empty() { 0 } else { lzhuf::decompress_into(packed, &mut all).unwrap_or(0) };
    all.truncate(size);
    all
}

for_cpp! {
    "??1IReader@@QEAA@XZ" fn reader_drop(me: &mut GameReader) {
        if !me.owner.is_null() {
            drop(Box::from_raw(core::mem::replace(&mut me.owner, null_mut())));
        }
    }
    "?close@IReader@@QEAAXXZ" fn reader_close(me: *mut GameReader) {
        reader_drop(&mut *me);
        memory::free(me.cast());
    }
    "?r@IReader@@QEAAXPEAXH@Z" fn reader_r(me: &mut GameReader, to: *mut u8, count: i32) { me.read(to, count) }
    /// Null if there is none, or if it is empty
    "?open_chunk@IReader@@QEAAPEAV1@I@Z" fn reader_open_chunk(me: &mut GameReader, id: u32) -> *mut GameReader {
        me.find(id).filter(|found| found.size != 0).map_or(null_mut(), |found| me.part(found.size, found.compressed))
    }
}


// ---- writing ----

/// What a writer for a file on disk has, and who writes chunks
#[derive(Default)]
struct More {
    #[cfg(windows)]
    file: Option<FileWriter>,
    /// Of the file. Empty for memory
    name: CString,
    /// Where the size goes of each chunk that is not closed yet
    chunks: Vec<u32>,
}

/// `IWriter`, and `CMemoryWriter`, which has nothing more
#[repr(C)]
pub struct GameWriter {
    /// From the game's memory
    data: *mut u8,
    position: u32,
    room: u32,
    size: u32,
    more: *mut More,
}
const _: () = assert!(size_of::<GameWriter>() == 32);

/// The storage that memory needs to take `count` bytes at `position`. `None` if that is more than it can have
fn storage(position: u32, count: u32, now: u32) -> Option<u32> {
    let end = position.checked_add(count)?;
    if end <= now {
        return Some(now);
    }
    let mut size = if now == 0 { 128 } else { now };
    while size <= end {
        size = size.checked_mul(2)?;
    }
    Some(size)
}

impl GameWriter {
    fn more(&mut self) -> &mut More {
        if self.more.is_null() {
            self.more = Box::into_raw(Box::default());
        }
        // SAFETY: only this has it.
        unsafe { &mut *self.more }
    }

    /// Of a file on disk
    #[cfg(windows)]
    fn file(&mut self) -> Option<(&mut FileWriter, &CStr)> {
        // SAFETY: only this has it.
        let more = unsafe { self.more.as_mut() }?;
        Some((more.file.as_mut()?, &more.name))
    }

    fn write(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        #[cfg(windows)]
        if let Some((file, name)) = self.file() {
            if file.write(bytes).is_err() {
                say::say([format!("! Can't write {} bytes to file: '", bytes.len()).as_bytes(), name.to_bytes(), b"'"].concat());
                crash::failed("written", "Can't write mem block to file. Disk maybe full.", &[name.to_bytes()]);
            }
            return;
        }
        let Some(room) = u32::try_from(bytes.len()).ok().and_then(|count| storage(self.position, count, self.room)) else {
            crash::failed("fits", "CMemoryWriter: too much data", &[])
        };
        // SAFETY: there is room now. Somebody may copy a part of what is here.
        unsafe {
            if room != self.room {
                self.data = memory::realloc(self.data, room as usize);
                self.room = room;
            }
            ptr::copy(bytes.as_ptr(), self.data.add(self.position as usize), bytes.len());
        }
        self.position += bytes.len() as u32;
        self.size = self.size.max(self.position);
    }

    fn tell(&mut self) -> u32 {
        #[cfg(windows)]
        if let Some((file, _)) = self.file() {
            return file.tell();
        }
        self.position
    }

    fn seek(&mut self, to: u32) {
        #[cfg(windows)]
        if let Some((file, name)) = self.file() {
            if file.seek(to).is_err() {
                say::say([format!("! Can't write or move to {to} in file: '").as_bytes(), name.to_bytes(), b"'"].concat());
            }
            return;
        }
        self.position = to;
    }

    /// Closes the file, if there is one, and frees all. The name and the length of a file that is as it should be
    fn end(&mut self) -> Option<(CString, u64)> {
        // SAFETY: nobody else has these.
        unsafe {
            memory::free(core::mem::replace(&mut self.data, null_mut()));
            if self.more.is_null() {
                return None;
            }
            let more = Box::from_raw(core::mem::replace(&mut self.more, null_mut()));
            if !more.chunks.is_empty() {
                crash::failed("chunk_pos.empty()", "Opened chunk not closed.", &[more.name.to_bytes()]);
            }
            #[cfg(windows)]
            if let Some(file) = more.file {
                return match disk::close_writer(file) {
                    Ok(size) => Some((more.name, size)),
                    Err(error) => {
                        say::say([b"! Can't write all of file: '", more.name.to_bytes(), b"'. It is damaged. Error: '", &said(error), b"'."].concat());
                        None
                    }
                };
            }
        }
        None
    }
}

/// The text of an `errno`
#[cfg(windows)]
fn said(error: i32) -> Vec<u8> {
    // SAFETY: the runtime has a text for every number.
    unsafe { CStr::from_ptr(super::crt::strerror(error).cast()) }.to_bytes().to_vec()
}

/// Makes a file, or empties it. Never null: what is written to a file that cannot be made is lost.
#[cfg(windows)]
pub(super) fn writer_to(name: &[u8], exclusive: bool) -> *mut GameWriter {
    let name = CString::new(name).unwrap_or_default();
    let mut writer = GameWriter { data: null_mut(), position: 0, room: 0, size: 0, more: null_mut() };
    match disk::create_writer(&name, exclusive) {
        Ok(file) => writer.more().file = Some(file),
        Err(error) => {
            let why: &[u8] = if exclusive { b"!Can't create file: '" } else { b"!Can't write file: '" };
            say::say([why, name.to_bytes(), b"'. Error: '", &said(error), b"'."].concat());
        }
    }
    writer.more().name = name;
    memory::new(writer)
}

/// Closes and frees a writer. The file, if there is one that is as it should be
///
/// # Safety
/// It is from [`writer_to`], and nobody uses it any more.
#[cfg(windows)]
pub(super) unsafe fn close_writer(writer: *mut GameWriter) -> Option<(CString, u64)> {
    unsafe {
        let file = (*writer).end();
        memory::free(writer.cast());
        file
    }
}

pub(crate) unsafe fn writer_w(me: &mut GameWriter, bytes: *const u8, count: u32) {
    if count != 0 {
        me.write(slice::from_raw_parts(bytes, count as usize));
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_doubles_as_in_the_engine() {
        assert_eq!(storage(0, 0, 0), Some(0));
        assert_eq!(storage(0, 1, 0), Some(128));
        assert_eq!(storage(0, 128, 0), Some(256));
        assert_eq!(storage(100, 28, 128), Some(128));
        assert_eq!(storage(100, 29, 128), Some(256));
        assert_eq!(storage(0, 1 << 30, 128), Some(1 << 31));
        assert_eq!(storage(0, 1 << 31, 128), None);
        assert_eq!(storage(u32::MAX, 1, 128), None);
    }
}

pub unsafe fn writer_close_chunk(me: &mut GameWriter) {
    let Some(at) = me.more().chunks.pop() else { return };
    let end = me.tell();
    me.seek(at);
    me.write(&end.wrapping_sub(at).wrapping_sub(4).to_le_bytes());
    me.seek(end);
}

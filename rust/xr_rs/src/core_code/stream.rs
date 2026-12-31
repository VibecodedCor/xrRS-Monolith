//! Chunk streams in memory, ported from `IReader` and `CMemoryWriter` in
//! `src/xrCore/FS.cpp`, `FS.h` and `find_chunk` in `FS_impl.h` (the
//! `FIND_CHUNK_HEU` version, the one the engine is built with).
//!
//! A chunk is `u32 id`, `u32 size`, then `size` bytes. The top bit of the id
//! says the data is LZHUF-compressed. Chunks nest. Numbers are little-endian.
//!
//! Kept exactly as in the C++:
//! * `find_chunk` first tries the chunk after the last one it found, so with
//!   duplicate ids the answer depends on the calls made before;
//! * it repairs wrong sizes while it skips `.thm` chunks (ids 0x810..0x81f);
//! * a chunk of size 0 counts as missing in `open_chunk` and `r_chunk`, but
//!   the position has still moved to it;
//! * `r_string` always takes one character before it looks for a line end;
//! * `r_string_z_buf` measures the string at the start of the data, not the
//!   one at the position, to see whether it fits.
//!
//! * the size of a chunk says when a reader is at its end, but does not stop it from reading. Some tools
//!   for mods change the text in a chunk and leave its size as it was, and the game reads on into
//!   what follows in the file. So a reader knows the memory behind its chunk too.
//!
//! Different from the C++: where that would read or write outside the file, loop forever or stop the
//! game, these functions return an [`Error`] and leave the reader or writer as it was before the call.
//! Three things go on all the same, as if zeros followed the file: the search for a chunk, a chunk that is longer than the file, and
//! a text without an end. A chunk that leads backwards ends the search. The `any_` functions never fail:
//! what is behind the end is zero.
//!
//! Not here yet: packing (`w_compressed`), the quantised floats and
//! directions, and `CStreamReader`, which maps files piece by piece.

use std::borrow::Cow;

use crate::lzhuf;

/// Top bit of a chunk id (`CFS_CompressMark`).
pub const COMPRESS_MARK: u32 = 1 << 31;

/// Largest compressed chunk [`Reader`] will unpack, so that a damaged header
/// cannot ask for gigabytes. The C++ has no limit.
pub const MAX_UNPACKED: usize = 256 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The C++ would touch memory outside the stream here.
    OutOfBounds,
    /// A position does not fit the engine's `int`. A chunk size of 2^31 or
    /// more ends here too: it would move the C++ reader backwards.
    BadPosition,
    /// The data is 2 GiB or larger.
    TooLarge,
    /// The string does not fit the caller's buffer (the C++ stops the game).
    DestTooSmall,
    /// `r_chunk_safe` found a chunk of another size (the C++ stops the game).
    SizeMismatch,
    /// A compressed chunk cannot be unpacked.
    BadPacked(lzhuf::Error),
    /// A compressed chunk with unpacked size 0. The C++ hands out a stale pointer.
    EmptyPacked,
    /// `close_chunk` without `open_chunk`.
    NoOpenChunk,
    /// `w_chunk` with the compress mark: the packer is not ported yet.
    PackingUnsupported,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::OutOfBounds => write!(f, "access outside the stream"),
            Error::BadPosition => write!(f, "stream position out of range"),
            Error::TooLarge => write!(f, "stream of 2 GiB or more"),
            Error::DestTooSmall => write!(f, "string does not fit the destination"),
            Error::SizeMismatch => write!(f, "chunk has another size than expected"),
            Error::BadPacked(e) => write!(f, "damaged compressed chunk: {e}"),
            Error::EmptyPacked => write!(f, "compressed chunk of unpacked size 0"),
            Error::NoOpenChunk => write!(f, "no chunk is open"),
            Error::PackingUnsupported => write!(f, "writing compressed chunks is not supported"),
        }
    }
}

impl std::error::Error for Error {}

/// What `find_chunk` found; the reader stands at the chunk's data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// As stored in the file: it may go past the end of the stream.
    pub size: u32,
    pub compressed: bool,
}

/// A wrong chunk size that `find_chunk` repaired. The C++ logs
/// `THM chunk %d fixed, wrong size = %d, correct size = %d`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThmFix {
    /// The id that was looked for, not that of the repaired chunk.
    pub id: u32,
    pub wrong: u32,
    pub correct: u32,
}

/// An opened chunk, unpacked if it was compressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk<'a> {
    /// Its data, and what is behind it in the file
    memory: Cow<'a, [u8]>,
    /// Never more than there is
    size: usize,
    /// Position after this chunk in the parent (`iterpos`).
    pub end: i32,
}

impl<'a> Chunk<'a> {
    pub fn data(&self) -> &[u8] {
        &self.memory[..self.size]
    }

    /// Its data, and what is behind it in the file
    pub fn memory(&self) -> &[u8] {
        &self.memory
    }

    pub fn into_data(self) -> Cow<'a, [u8]> {
        match self.memory {
            Cow::Borrowed(memory) => Cow::Borrowed(&memory[..self.size]),
            Cow::Owned(mut memory) => {
                memory.truncate(self.size);
                Cow::Owned(memory)
            }
        }
    }

    /// The same for one that stays when the chunk goes. `None` if it was compressed.
    pub fn into_reader(self) -> Option<Reader<'a>> {
        let Cow::Borrowed(data) = self.memory else { return None };
        Some(Reader { data, size: self.size, pos: 0, last_pos: 0, thm_fixes: Vec::new() })
    }

    /// The same for a compressed one too, whose data then stays for good. For files that are read once and have no such chunk usually.
    pub fn into_reader_for_good(self) -> Reader<'a> {
        let data = match self.memory {
            Cow::Borrowed(data) => data,
            Cow::Owned(data) => data.leak(),
        };
        Reader { data, size: self.size, pos: 0, last_pos: 0, thm_fixes: Vec::new() }
    }

    /// May read on behind the chunk, see above.
    pub fn reader(&self) -> Reader<'_> {
        Reader { data: &self.memory, size: self.size, pos: 0, last_pos: 0, thm_fixes: Vec::new() }
    }
}

fn is_term(b: u8) -> bool {
    b == 13 || b == 10
}

fn is_thm(id: u32) -> bool {
    id & 0x7fff_fff0 == 0x810
}

/// `IReader` over a block of memory.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    /// Where the stream ends. There may be more behind it, see above.
    size: usize,
    pos: i32,
    /// Where the next `find_chunk` looks first, 0 for nowhere (`m_last_pos`).
    last_pos: u32,
    thm_fixes: Vec<ThmFix>,
}

macro_rules! read_numbers {
    ($($name:ident $ty:ty),*) => {$(
        pub fn $name(&mut self) -> Result<$ty, Error> {
            const N: usize = core::mem::size_of::<$ty>();
            let mut b = [0u8; N];
            b.copy_from_slice(self.r(N as i32)?);
            Ok(<$ty>::from_le_bytes(b))
        }
    )*};
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self, Error> {
        if data.len() > i32::MAX as usize {
            return Err(Error::TooLarge);
        }
        Ok(Reader { data, size: data.len(), pos: 0, last_pos: 0, thm_fixes: Vec::new() })
    }

    /// A stream of `size` bytes with something behind it
    pub fn within(memory: &'a [u8], size: usize) -> Result<Self, Error> {
        Ok(Reader { size: size.min(memory.len()), ..Reader::new(memory)? })
    }

    /// A reader in the middle of its work, with the fields of an earlier one.
    pub fn at(data: &'a [u8], pos: i32, last_pos: u32) -> Result<Self, Error> {
        Ok(Reader { pos, last_pos, ..Reader::new(data)? })
    }

    pub fn length(&self) -> i32 {
        self.size as i32
    }

    /// The stream with what is behind it in the file
    pub fn memory(&self) -> &'a [u8] {
        self.data
    }

    pub fn tell(&self) -> i32 {
        self.pos
    }

    /// Bytes left; negative when the position is past the end.
    pub fn elapsed(&self) -> i32 {
        self.length().saturating_sub(self.pos)
    }

    pub fn eof(&self) -> bool {
        self.elapsed() <= 0
    }

    /// Like the C++, takes any position; only reading there fails.
    pub fn seek(&mut self, pos: i32) {
        self.pos = pos;
    }

    pub fn advance(&mut self, count: i32) -> Result<(), Error> {
        self.pos = self.pos.checked_add(count).ok_or(Error::BadPosition)?;
        Ok(())
    }

    pub fn rewind(&mut self) {
        self.seek(0);
    }

    /// The chunk sizes repaired so far, oldest first.
    pub fn thm_fixes(&self) -> &[ThmFix] {
        &self.thm_fixes
    }

    /// `m_last_pos`, the state that carries over between `find_chunk` calls.
    pub fn last_pos(&self) -> u32 {
        self.last_pos
    }

    /// Runs `f`; if it fails, puts everything back so the C++ can take over.
    fn attempt<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R, Error>) -> Result<R, Error> {
        let (pos, last_pos, fixes) = (self.pos, self.last_pos, self.thm_fixes.len());
        let result = f(self);
        if result.is_err() {
            self.pos = pos;
            self.last_pos = last_pos;
            self.thm_fixes.truncate(fixes);
        }
        result
    }

    /// The position as an index, if it is inside the file or at its end.
    fn index(&self) -> Result<usize, Error> {
        usize::try_from(self.pos).ok().filter(|&p| p <= self.data.len()).ok_or(Error::OutOfBounds)
    }

    /// The next `count` bytes, without moving.
    fn peek(&self, count: u32) -> Result<&'a [u8], Error> {
        self.data[self.index()?..].get(..count as usize).ok_or(Error::OutOfBounds)
    }

    /// Reads `count` bytes. Reading 0 bytes works at any position.
    pub fn r(&mut self, count: i32) -> Result<&'a [u8], Error> {
        if count == 0 {
            return Ok(&[]);
        }
        let bytes = self.peek(u32::try_from(count).map_err(|_| Error::OutOfBounds)?)?;
        self.pos += count;
        Ok(bytes)
    }

    read_numbers!(r_u8 u8, r_u16 u16, r_u32 u32, r_u64 u64, r_s8 i8, r_s16 i16, r_s32 i32, r_s64 i64, r_float f32);

    /// `r_fvector2`, `r_fvector3`, `r_fvector4`, `r_fcolor`: `N` floats in a row.
    pub fn r_floats<const N: usize>(&mut self) -> Result<[f32; N], Error> {
        self.attempt(|s| {
            let mut v = [0f32; N];
            for x in &mut v {
                *x = s.r_float()?;
            }
            Ok(v)
        })
    }

    /// Goes to the data of the chunk `id`. `None` if there is no such chunk;
    /// the position is then wherever the search ended.
    pub fn find_chunk(&mut self, id: u32) -> Option<Found> {
        let mut found = None;
        if self.last_pos != 0 {
            self.seek(self.last_pos as i32);
            let (kind, size) = (self.any_u32(), self.any_u32());
            found = (kind & !COMPRESS_MARK == id).then_some((kind, size));
        }
        if found.is_none() {
            self.rewind();
            while !self.eof() {
                let (kind, mut size) = (self.any_u32(), self.any_u32());
                if kind & !COMPRESS_MARK == id {
                    found = Some((kind, size));
                    break;
                }
                if is_thm(id) && self.size >= 8 {
                    size = self.thm_chunk_size(id, size).unwrap_or(size);
                }
                self.pos = i32::try_from(size).map_or(i32::MAX, |size| self.pos.saturating_add(size));
            }
        }
        let Some((kind, size)) = found else {
            self.last_pos = 0;
            return None;
        };
        let end = (self.pos as u32).wrapping_add(size);
        self.last_pos = if end < self.size as u32 { end } else { 0 };
        Some(Found { size, compressed: kind & COMPRESS_MARK != 0 })
    }

    /// The size to skip for the `.thm` chunk whose data starts here: `stored`,
    /// or the distance to the next thing that looks like a `.thm` chunk if
    /// `stored` does not lead to one. The stream is at least 8 bytes long.
    fn thm_chunk_size(&mut self, id: u32, stored: u32) -> Result<u32, Error> {
        let pos = self.pos as u32;
        let size = self.size as u32;
        let id_at = |at: u32| -> Result<u32, Error> {
            let at = at as usize;
            let b = self.data.get(at..at + 4).ok_or(Error::OutOfBounds)?;
            Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };

        let next = pos.wrapping_add(stored);
        if next == size {
            return Ok(stored); // the last chunk of the file
        }
        if next <= size - 8 && is_thm(id_at(next)?) {
            return Ok(stored);
        }

        let mut length = 0;
        while pos + length < size {
            if pos + length <= size - 8 && is_thm(id_at(pos + length)?) {
                break;
            }
            length += 1;
        }
        self.thm_fixes.push(ThmFix { id, wrong: stored, correct: length });
        Ok(length)
    }

    /// Opens the chunk of `size` bytes that starts here. One that is longer than the file has what is there.
    fn chunk_here(&self, size: u32, compressed: bool) -> Result<Chunk<'a>, Error> {
        let memory = self.index().map_or(&[][..], |at| &self.data[at..]);
        let stored = memory.len().min(size as usize);
        let end = i32::try_from(size).map_or(i32::MAX, |size| self.pos.saturating_add(size));
        if !compressed {
            return Ok(Chunk { memory: Cow::Borrowed(memory), size: stored, end });
        }
        let packed = &memory[..stored];
        if lzhuf::unpacked_size(packed).map_err(Error::BadPacked)? == 0 {
            return Err(Error::EmptyPacked);
        }
        let data = lzhuf::decompress(packed, MAX_UNPACKED).map_err(Error::BadPacked)?;
        Ok(Chunk { size: data.len(), memory: Cow::Owned(data), end })
    }

    /// Finds and opens the chunk `id`. `None` if it is missing or empty.
    pub fn open_chunk(&mut self, id: u32) -> Result<Option<Chunk<'a>>, Error> {
        self.attempt(|s| match s.find_chunk(id) {
            Some(f) if f.size != 0 => s.chunk_here(f.size, f.compressed).map(Some),
            _ => Ok(None),
        })
    }

    /// `open_chunk_iterator`: the first chunk for `None`, otherwise the one at
    /// the previous chunk's [`Chunk::end`]. The id comes with its compress mark.
    pub fn open_chunk_iterator(&mut self, previous_end: Option<i32>) -> Result<Option<(u32, Chunk<'a>)>, Error> {
        self.attempt(|s| {
            s.seek(previous_end.unwrap_or(0));
            if s.elapsed() < 8 {
                return Ok(None);
            }
            let id = s.r_u32()?;
            let size = s.r_u32()?;
            Ok(Some((id, s.chunk_here(size, id & COMPRESS_MARK != 0)?)))
        })
    }

    /// The bytes of the chunk `id` as stored. `None` if it is missing or empty.
    pub fn r_chunk(&mut self, id: u32) -> Result<Option<&'a [u8]>, Error> {
        self.attempt(|s| match s.find_chunk(id) {
            Some(f) if f.size != 0 => s.r(f.size as i32).map(Some),
            _ => Ok(None),
        })
    }

    /// [`Reader::r_chunk`] for a chunk that has to be `dest_size` bytes long.
    pub fn r_chunk_safe(&mut self, id: u32, dest_size: u32) -> Result<Option<&'a [u8]>, Error> {
        self.attempt(|s| match s.find_chunk(id) {
            Some(f) if f.size != 0 => {
                if f.size != dest_size {
                    return Err(Error::SizeMismatch);
                }
                s.r(f.size as i32).map(Some)
            }
            _ => Ok(None),
        })
    }

    /// `r_string(xr_string&)`: a line of text. Skips the line ends after it.
    /// The first character is part of the line whatever it is, so an empty
    /// line comes back as its own line end character.
    pub fn r_string(&mut self) -> Result<&'a [u8], Error> {
        if self.eof() {
            return Ok(&[]);
        }
        let from = self.index()?;
        let mut to = from + 1;
        while to < self.size && !is_term(self.data[to]) {
            to += 1;
        }
        let mut next = to;
        while next < self.size && is_term(self.data[next]) {
            next += 1;
        }
        self.pos = next as i32;
        Ok(&self.data[from..to])
    }

    /// `r_string(char*, u32)`: the line as the C string that ends up in a
    /// buffer of `dest_size` bytes, without its zero.
    pub fn r_string_buf(&mut self, dest_size: u32) -> Result<&'a [u8], Error> {
        self.attempt(|s| {
            let line = s.r_string()?;
            if line.len() as u64 + 1 >= u64::from(dest_size) {
                return Err(Error::DestTooSmall);
            }
            Ok(line.split(|&b| b == 0).next().unwrap_or(&[]))
        })
    }

    /// `r_stringZ` into an `xr_string` or `shared_str`: up to the next zero,
    /// which is skipped. It ends with the file if there is none, and the position is behind the end.
    pub fn r_string_z(&mut self) -> Result<&'a [u8], Error> {
        let rest = &self.data[self.index()?..];
        let len = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        self.advance(len as i32 + 1)?;
        Ok(&rest[..len])
    }

    /// Up to the next zero or the end of the stream, then one further even
    /// if that is past the end.
    fn until_zero(&mut self) -> Result<&'a [u8], Error> {
        let from = usize::try_from(self.pos).map_err(|_| Error::OutOfBounds)?;
        let rest = self.data.get(from..self.size).unwrap_or(&[]);
        let len = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        self.advance(len as i32)?;
        self.advance(1)?;
        Ok(&rest[..len])
    }

    /// `r_stringZ(char*, u32)`. The C++ checks the size of the string at the
    /// start of the stream against `dest_size`; this keeps that check and
    /// also refuses a string that really does not fit.
    pub fn r_string_z_buf(&mut self, dest_size: u32) -> Result<&'a [u8], Error> {
        self.attempt(|s| {
            let first = s.data.iter().position(|&b| b == 0).unwrap_or(s.data.len());
            if first as u32 >= dest_size {
                return Err(Error::DestTooSmall);
            }
            let text = s.until_zero()?;
            if text.len() as u32 >= dest_size {
                return Err(Error::OutOfBounds);
            }
            Ok(text)
        })
    }

    pub fn skip_string_z(&mut self) -> Result<(), Error> {
        self.attempt(|s| s.until_zero().map(|_| ()))
    }

    // ---- for damaged data too ----

    /// Zeros behind the end
    fn any<const N: usize>(&mut self) -> [u8; N] {
        let mut b = [0u8; N];
        let rest = usize::try_from(self.pos).ok().and_then(|p| self.data.get(p..)).unwrap_or(&[]);
        let there = rest.len().min(N);
        b[..there].copy_from_slice(&rest[..there]);
        self.pos = self.pos.saturating_add(N as i32);
        b
    }

    /// [`Reader::r_u32`]. What is behind the end is zero.
    pub fn any_u32(&mut self) -> u32 {
        u32::from_le_bytes(self.any())
    }

    /// [`Reader::r_float`]. What is behind the end is zero.
    pub fn any_float(&mut self) -> f32 {
        f32::from_le_bytes(self.any())
    }

    /// Goes behind the end, as after a text that has no zero.
    fn pass_end(&mut self) {
        self.pos = (self.data.len() as i32).saturating_add(1);
    }

    /// [`Reader::r_string`]
    pub fn any_string(&mut self) -> &'a [u8] {
        self.r_string().unwrap_or_else(|_| {
            self.pass_end();
            &[]
        })
    }

    /// [`Reader::r_string_buf`]. `None` if the line does not fit.
    pub fn any_string_buf(&mut self, dest_size: u32) -> Option<&'a [u8]> {
        match self.r_string_buf(dest_size) {
            Ok(line) => Some(line),
            Err(Error::DestTooSmall) => None,
            Err(_) => {
                self.pass_end();
                Some(&[])
            }
        }
    }

    /// [`Reader::r_string_z`]
    pub fn any_string_z(&mut self) -> &'a [u8] {
        self.r_string_z().unwrap_or_else(|_| {
            self.pass_end();
            &[]
        })
    }

    /// `r_stringZ(char*, u32)` whatever the length: it ends with the chunk if there is no zero in it.
    pub fn any_string_z_in_chunk(&mut self) -> &'a [u8] {
        self.until_zero().unwrap_or_else(|_| {
            self.pass_end();
            &[]
        })
    }

    /// [`Reader::r_string_z_buf`]. `None` if the text does not fit.
    pub fn any_string_z_buf(&mut self, dest_size: u32) -> Option<&'a [u8]> {
        let first = self.data.iter().position(|&b| b == 0).unwrap_or(self.data.len());
        let (before, text) = (self.pos, self.until_zero());
        let text = text.unwrap_or_else(|_| {
            self.pass_end();
            &[]
        });
        if first.max(text.len()) as u64 >= u64::from(dest_size) {
            self.pos = before;
            return None;
        }
        Some(text)
    }

    /// [`Reader::skip_string_z`]
    pub fn any_skip_string_z(&mut self) {
        if self.skip_string_z().is_err() {
            self.pass_end();
        }
    }
}

/// `CMemoryWriter`, with the chunk functions of `IWriter`.
#[derive(Debug, Clone, Default)]
pub struct Writer {
    data: Vec<u8>,
    position: u32,
    /// Where the sizes of the open chunks go, outermost first.
    chunk_pos: Vec<u32>,
}

macro_rules! write_numbers {
    ($($name:ident $ty:ty),*) => {$(
        pub fn $name(&mut self, value: $ty) -> Result<(), Error> {
            self.w(&value.to_le_bytes())
        }
    )*};
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Everything written so far (`pointer()` and `size()`).
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn into_data(self) -> Vec<u8> {
        self.data
    }

    pub fn tell(&self) -> u32 {
        self.position
    }

    pub fn seek(&mut self, pos: u32) {
        self.position = pos;
    }

    /// Where writing `count` bytes would end, if it can be done.
    fn room(&self, count: usize) -> Result<u32, Error> {
        let at = self.position as usize;
        if at > self.data.len() {
            return Err(Error::OutOfBounds);
        }
        let end = at.checked_add(count).filter(|&e| e <= i32::MAX as usize).ok_or(Error::TooLarge)?;
        Ok(end as u32)
    }

    /// Writes over what is at the position and grows the data as needed. The
    /// C++ leaves a gap of leftover memory when the position is past the end;
    /// this is an error here.
    pub fn w(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let end = self.room(bytes.len())?;
        let at = self.position as usize;
        let over = bytes.len().min(self.data.len() - at);
        self.data[at..at + over].copy_from_slice(&bytes[..over]);
        self.data.extend_from_slice(&bytes[over..]);
        self.position = end;
        Ok(())
    }

    write_numbers!(w_u8 u8, w_u16 u16, w_u32 u32, w_u64 u64, w_s8 i8, w_s16 i16, w_s32 i32, w_s64 i64, w_float f32);

    /// The text and a line end.
    pub fn w_string(&mut self, text: &[u8]) -> Result<(), Error> {
        self.room(text.len().saturating_add(2))?;
        self.w(text)?;
        self.w(&[13, 10])
    }

    /// The text and a zero.
    pub fn w_string_z(&mut self, text: &[u8]) -> Result<(), Error> {
        self.room(text.len().saturating_add(1))?;
        self.w(text)?;
        self.w_u8(0)
    }

    pub fn open_chunk(&mut self, id: u32) -> Result<(), Error> {
        self.room(8)?;
        self.w_u32(id)?;
        self.chunk_pos.push(self.position);
        self.w_u32(0)
    }

    pub fn close_chunk(&mut self) -> Result<(), Error> {
        let top = *self.chunk_pos.last().ok_or(Error::NoOpenChunk)?;
        let pos = self.position;
        self.seek(top);
        let written = self.w_u32(pos.wrapping_sub(top).wrapping_sub(4));
        self.seek(pos);
        written?;
        self.chunk_pos.pop();
        Ok(())
    }

    /// Bytes in the innermost open chunk, 0 if none is open.
    pub fn chunk_size(&self) -> u32 {
        self.chunk_pos.last().map_or(0, |top| self.position.wrapping_sub(*top).wrapping_sub(4))
    }

    /// A whole chunk at once. With the compress mark the C++ packs the data;
    /// that is not ported yet and gives an error.
    pub fn w_chunk(&mut self, id: u32, data: &[u8]) -> Result<(), Error> {
        if id & COMPRESS_MARK != 0 {
            return Err(Error::PackingUnsupported);
        }
        self.room(data.len().saturating_add(8))?;
        self.open_chunk(id)?;
        self.w(data)?;
        self.close_chunk()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunks(list: &[(u32, &[u8])]) -> Vec<u8> {
        let mut w = Writer::new();
        for (id, data) in list {
            w.w_u32(*id).unwrap();
            w.w_u32(data.len() as u32).unwrap();
            w.w(data).unwrap();
        }
        w.into_data()
    }

    #[test]
    fn duplicate_ids_depend_on_the_last_search() {
        let data = chunks(&[(1, b"a"), (2, b"b"), (1, b"c"), (3, b"d")]);
        let mut r = Reader::new(&data).unwrap();
        assert_eq!(r.r_chunk(1), Ok(Some(&b"a"[..])));
        assert_eq!(r.r_chunk(2), Ok(Some(&b"b"[..])));
        assert_eq!(r.r_chunk(1), Ok(Some(&b"c"[..]))); // right after chunk 2
        assert_eq!(r.r_chunk(1), Ok(Some(&b"a"[..])));
        assert_eq!(r.r_chunk(9), Ok(None));
        assert_eq!((r.tell(), r.last_pos()), (data.len() as i32, 0));
    }

    #[test]
    fn wrong_thm_size_is_repaired() {
        let mut data = chunks(&[(0x810, b"ab"), (0x812, b"cdef"), (0x813, b"g")]);
        data[4..8].copy_from_slice(&3u32.to_le_bytes());
        let mut r = Reader::new(&data).unwrap();
        assert_eq!(r.r_chunk(0x813), Ok(Some(&b"g"[..])));
        assert_eq!(r.thm_fixes(), [ThmFix { id: 0x813, wrong: 3, correct: 2 }]);
    }

    #[test]
    fn failures_leave_the_reader_alone() {
        // the header of the second chunk is cut off
        let mut data = chunks(&[(1, b"abc")]);
        data.extend_from_slice(&[7, 0, 0]);
        let mut r = Reader::new(&data).unwrap();
        r.seek(2);
        assert_eq!(r.find_chunk(7), Some(Found { size: 0, compressed: false })); // zeros behind the file
        r.seek(2);
        assert_eq!(r.r(-1), Err(Error::OutOfBounds));

        // a size that sent the C++ reader round in circles
        let data = [1u32.to_le_bytes(), (-8i32).to_le_bytes()].concat();
        assert_eq!(Reader::new(&data).unwrap().find_chunk(2), None);

        for pos in [i32::MIN, -1, 9, i32::MAX] {
            let mut r = Reader::new(&data).unwrap();
            r.seek(pos);
            assert_eq!(r.r_u8(), Err(Error::OutOfBounds));
            assert_eq!(r.r(0), Ok(&[][..]));
            assert_eq!(r.r_string_z(), Err(Error::OutOfBounds));
            let _ = (r.r_string(), r.r_string_buf(0), r.r_string_z_buf(9), r.skip_string_z());
            let _ = r.open_chunk_iterator(Some(pos));
        }
    }

    /// What Anguish has in `level.ps_static`: a mod made a name longer and left the size of the chunk as it was.
    #[test]
    fn reads_on_behind_a_chunk() {
        let mut data = chunks(&[(1, b"effects\\longer\0\x01\x02\x03\x04"), (2, b"next")]);
        data[4..8].copy_from_slice(&13u32.to_le_bytes());
        let mut file = Reader::new(&data).unwrap();
        let chunk = file.open_chunk(1).unwrap().unwrap();
        assert_eq!((chunk.data().len(), chunk.memory().len()), (13, data.len() - 8));
        let mut r = chunk.reader();
        assert_eq!((r.r_string_z(), r.elapsed(), r.eof()), (Ok(&b"effects\\longer"[..]), -2, true));
        assert_eq!(r.r_u32(), Ok(0x0403_0201));
        // But not behind the file, and a search for a chunk ends where this one does.
        r.seek(0);
        assert_eq!((r.r(data.len() as i32), r.find_chunk(2)), (Err(Error::OutOfBounds), None));
        // One that is longer than the file has what there is.
        data[4..8].copy_from_slice(&99u32.to_le_bytes());
        assert_eq!(Reader::new(&data).unwrap().open_chunk(1).unwrap().unwrap().data().len(), data.len() - 8);
    }

    #[test]
    fn packed_chunks_with_bad_headers_are_refused() {
        for (body, want) in [
            (&[1u8, 0, 0][..], Error::BadPacked(lzhuf::Error::TruncatedHeader)),
            (&[0, 0, 0, 0, 5], Error::EmptyPacked),
        ] {
            let data = chunks(&[(4 | COMPRESS_MARK, body)]);
            let mut r = Reader::new(&data).unwrap();
            assert_eq!(r.open_chunk(4), Err(want));
            assert_eq!(r.open_chunk_iterator(None), Err(want));
            assert_eq!(r.tell(), 0);
        }
    }

    #[test]
    fn written_chunks_read_back() {
        let mut w = Writer::new();
        w.open_chunk(5).unwrap();
        w.w_chunk(6, b"inner").unwrap();
        w.w_string_z(b"name").unwrap();
        assert_eq!(w.chunk_size(), 18);
        w.close_chunk().unwrap();
        assert_eq!(w.close_chunk(), Err(Error::NoOpenChunk));
        assert_eq!(w.w_chunk(COMPRESS_MARK, b"x"), Err(Error::PackingUnsupported));

        let data = w.into_data();
        let mut r = Reader::new(&data).unwrap();
        let chunk = r.open_chunk(5).unwrap().unwrap();
        let mut inner = chunk.reader();
        assert_eq!(inner.r_chunk(6), Ok(Some(&b"inner"[..])));
        assert_eq!(inner.r_string_z(), Ok(&b"name"[..]));
        assert_eq!(r.open_chunk_iterator(Some(chunk.end)), Ok(None));

        let mut w = Writer::new();
        w.seek(1);
        assert_eq!(w.w(b"x"), Err(Error::OutOfBounds));
    }

    /// Whatever the data and the position are, there is an answer, and it is the strict one where that has one.
    #[test]
    fn damaged_data_ends_the_search() {
        let mut state = 7u32;
        let mut next = |n: u32| {
            state = state.wrapping_mul(0x9e37_79b1).wrapping_add(0x7f4a_7c15) ^ (state >> 13);
            (state >> 8) % n
        };
        for _ in 0..20_000 {
            let mut data = Vec::new();
            for _ in 0..next(5) {
                let (id, size) = ([0u32, 1, 2, 0x810, 0x811][next(5) as usize], next(12));
                let stored = [size, size, size + 1, 9, 1 << 31, i32::MAX as u32, u32::MAX - 7][next(7) as usize];
                data.extend_from_slice(&id.to_le_bytes());
                data.extend_from_slice(&stored.to_le_bytes());
                data.extend((0..size).map(|_| [0, 10, b'a', b'b'][next(4) as usize]));
            }
            data.truncate(data.len() - (next(6) as usize).min(data.len()));
            let pos = [0, 3, data.len() as i32, data.len() as i32 + 5, -1, i32::MAX][next(6) as usize];
            let start = Reader::at(&data, pos, next(3) * next(30)).unwrap();
            for id in [0, 1, 0x810] {
                let mut any = start.clone();
                any.find_chunk(id);
                assert!(any.last_pos < data.len() as u32 + 1);
            }
            let same = |strict: &Reader, any: &Reader, a: Result<&[u8], Error>, b: Option<&[u8]>| match a {
                Ok(a) => assert_eq!((Some(a), strict.pos), (b, any.pos)),
                Err(_) => assert!(if b.is_some() { any.eof() } else { any.pos == start.pos }),
            };
            let (mut s, mut a) = (start.clone(), start.clone());
            let (x, y) = (s.r_string(), a.any_string());
            same(&s, &a, x, Some(y));
            let (mut s, mut a) = (start.clone(), start.clone());
            let (x, y) = (s.r_string_z(), a.any_string_z());
            same(&s, &a, x, Some(y));
            let (mut s, mut a) = (start.clone(), start.clone());
            let (x, y) = (s.r_string_buf(6), a.any_string_buf(6));
            same(&s, &a, x, y);
            let (mut s, mut a) = (start.clone(), start.clone());
            let (x, y) = (s.r_string_z_buf(6), a.any_string_z_buf(6));
            same(&s, &a, x, y);
        }
    }
}

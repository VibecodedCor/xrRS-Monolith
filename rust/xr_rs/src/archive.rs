//! Reading `.db` game archives, ported from `open_chunk`,
//! `CLocatorAPI::LoadArchive` and `CLocatorAPI::file_from_archive` in
//! `src/xrCore/LocatorAPI.cpp`.
//!
//! An archive is a list of chunks. Each chunk is `u32 id`, `u32 size`, then
//! `size` bytes; the top bit of the id says the chunk is LZHUF-compressed.
//!
//! * chunk 666: optional header, a small ini text (`[header]`, `entry_point`, ...);
//! * chunk 0: the data of all files, back to back;
//! * chunk 1: the file table.
//!
//! A file table record is a `u16` length followed by that many bytes:
//! `u32 size_real`, `u32 size_compressed`, `u32 crc`, the name (not
//! zero-terminated, whatever is left), `u32 offset`. The offset counts from
//! the start of the archive file. A file whose two sizes differ is stored as
//! LZO1X. All numbers are little-endian.
//!
//! `crc` is the standard CRC-32 (IEEE) of the unpacked data. That is not in
//! the engine source, which never checks it; it was measured on all 67
//! archives of Anomaly 1.5.3, where it holds for every non-empty file.
//! Empty entries (folders and zero-length files) carry no meaningful crc.
//! One archive (`files.db0`) lists each of its files twice, so the number of
//! entries can be larger than the number of distinct files.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::{lzhuf, lzo1x};

/// Top bit of a chunk id: the chunk is LZHUF-compressed.
pub const COMPRESS_MARK: u32 = 1 << 31;
/// Chunk with the archive's ini header.
pub const HEADER_CHUNK_ID: u32 = 666;
/// Chunk with the file table.
pub const TABLE_CHUNK_ID: u32 = 1;

/// Largest file table or header this reader will unpack. Anomaly's biggest
/// table is well under a megabyte.
const MAX_CHUNK: usize = 256 << 20;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The archive has no file table chunk.
    NoFileTable,
    /// A record in the file table is cut short or shorter than its fixed fields.
    BadTable { offset: usize },
    /// A chunk claims more bytes than the reader allows.
    ChunkTooLarge { id: u32, size: u32 },
    Lzhuf(lzhuf::Error),
    Lzo(lzo1x::Error),
    /// A file unpacked to a different size than the table says.
    SizeMismatch { expected: u32, actual: usize },
    /// A file's contents do not match the checksum in the table.
    CrcMismatch { expected: u32, actual: u32 },
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::NoFileTable => f.write_str("archive has no file table"),
            Error::BadTable { offset } => write!(f, "damaged file table record at byte {offset}"),
            Error::ChunkTooLarge { id, size } => write!(f, "chunk {id} is {size} bytes, more than this reader accepts"),
            Error::Lzhuf(e) => write!(f, "{e}"),
            Error::Lzo(e) => write!(f, "{e}"),
            Error::SizeMismatch { expected, actual } => {
                write!(f, "file unpacked to {actual} bytes, the table says {expected}")
            }
            Error::CrcMismatch { expected, actual } => {
                write!(f, "file has checksum {actual:08x}, the table says {expected:08x}")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// One record of the file table, borrowing its name from the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawEntry<'a> {
    /// Path inside the archive, in the game's 8-bit encoding, `\` separated.
    pub name: &'a [u8],
    pub size_real: u32,
    pub size_compressed: u32,
    pub crc: u32,
    /// Where the data starts, counted from the start of the archive file.
    pub offset: u32,
}

/// Reads the record at `*cursor` and moves the cursor past it.
/// `Ok(None)` at the end of the table.
pub fn next_entry<'a>(table: &'a [u8], cursor: &mut usize) -> Result<Option<RawEntry<'a>>, Error> {
    let at = *cursor;
    if at >= table.len() {
        return Ok(None);
    }
    let bad = Error::BadTable { offset: at };
    let Some(len) = table.get(at..at + 2) else { return Err(bad) };
    let len = u16::from_le_bytes([len[0], len[1]]) as usize;
    let Some(record) = table.get(at + 2..at + 2 + len) else { return Err(bad) };
    if len < 16 {
        return Err(bad);
    }
    let u32_at = |i: usize| u32::from_le_bytes([record[i], record[i + 1], record[i + 2], record[i + 3]]);
    *cursor = at + 2 + len;
    Ok(Some(RawEntry {
        size_real: u32_at(0),
        size_compressed: u32_at(4),
        crc: u32_at(8),
        name: &record[12..len - 4],
        offset: u32_at(len - 4),
    }))
}

/// Iterates over a file table.
pub fn entries(table: &[u8]) -> impl Iterator<Item = Result<RawEntry<'_>, Error>> {
    let mut cursor = 0;
    let mut failed = false;
    core::iter::from_fn(move || {
        if failed {
            return None;
        }
        match next_entry(table, &mut cursor) {
            Ok(e) => e.map(Ok),
            Err(e) => {
                failed = true;
                Some(Err(e))
            }
        }
    })
}

/// One file in an opened archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: Vec<u8>,
    pub size_real: u32,
    pub size_compressed: u32,
    pub crc: u32,
    pub offset: u32,
}

impl Entry {
    /// The name as text. Bytes outside ASCII are shown as Latin-1, which
    /// keeps every name distinct and reversible.
    pub fn name_lossy(&self) -> String {
        self.name.iter().map(|&b| b as char).collect()
    }

    pub fn is_compressed(&self) -> bool {
        self.size_real != self.size_compressed
    }

    /// Whether `data`, the unpacked file, matches the checksum in the table.
    /// Empty entries always pass: their crc field is not meaningful.
    pub fn crc_matches(&self, data: &[u8]) -> bool {
        data.is_empty() || crate::crc::crc32_ieee(data, 0) == self.crc
    }
}

/// Finds chunk `id` like the engine's `open_chunk`: the first chunk whose id
/// matches with the compression bit ignored. Returns its bytes, unpacked.
pub fn read_chunk<R: Read + Seek>(src: &mut R, id: u32) -> Result<Option<Vec<u8>>, Error> {
    src.seek(SeekFrom::Start(0))?;
    loop {
        let mut head = [0u8; 8];
        match src.read_exact(&mut head) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(e) => return Err(e.into()),
        }
        let kind = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        if kind & !COMPRESS_MARK != id {
            src.seek(SeekFrom::Current(size as i64))?;
            continue;
        }
        if size as usize > MAX_CHUNK {
            return Err(Error::ChunkTooLarge { id, size });
        }
        let mut data = vec![0u8; size as usize];
        src.read_exact(&mut data)?;
        if kind & COMPRESS_MARK == 0 {
            return Ok(Some(data));
        }
        return lzhuf::decompress(&data, MAX_CHUNK).map(Some).map_err(Error::Lzhuf);
    }
}

/// An archive opened for reading.
pub struct Archive<R> {
    src: R,
    /// The ini text of the header chunk, if the archive has one.
    pub header: Option<Vec<u8>>,
    pub entries: Vec<Entry>,
}

impl Archive<File> {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Archive::new(File::open(path)?)
    }
}

impl<R: Read + Seek> Archive<R> {
    pub fn new(mut src: R) -> Result<Self, Error> {
        let header = read_chunk(&mut src, HEADER_CHUNK_ID)?;
        let table = read_chunk(&mut src, TABLE_CHUNK_ID)?.ok_or(Error::NoFileTable)?;
        let mut list = Vec::new();
        for e in entries(&table) {
            let e = e?;
            list.push(Entry {
                name: e.name.to_vec(),
                size_real: e.size_real,
                size_compressed: e.size_compressed,
                crc: e.crc,
                offset: e.offset,
            });
        }
        Ok(Archive { src, header, entries: list })
    }

    /// The `entry_point` line of the header: where the archive's files are
    /// mounted, for example `$fs_root$\gamedata\`.
    pub fn entry_point(&self) -> Option<String> {
        let text = self.header.as_deref()?;
        let text: String = text.iter().map(|&b| b as char).collect();
        text.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "entry_point").then(|| value.trim().trim_matches('"').to_string())
        })
    }

    /// Reads one file, unpacking it if it is stored compressed.
    pub fn read(&mut self, entry: &Entry) -> Result<Vec<u8>, Error> {
        let mut stored = vec![0u8; entry.size_compressed as usize];
        self.src.seek(SeekFrom::Start(entry.offset as u64))?;
        self.src.read_exact(&mut stored)?;
        if !entry.is_compressed() {
            return Ok(stored);
        }
        let mut out = vec![0u8; entry.size_real as usize];
        let n = lzo1x::decompress(&stored, &mut out).map_err(Error::Lzo)?;
        if n != out.len() {
            return Err(Error::SizeMismatch { expected: entry.size_real, actual: n });
        }
        Ok(out)
    }

    /// Like [`Archive::read`], and also checks the data against the table's
    /// checksum. The engine itself does not make this check.
    pub fn read_checked(&mut self, entry: &Entry) -> Result<Vec<u8>, Error> {
        let data = self.read(entry)?;
        if !entry.crc_matches(&data) {
            return Err(Error::CrcMismatch { expected: entry.crc, actual: crate::crc::crc32_ieee(&data, 0) });
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn record(name: &[u8], real: u32, compr: u32, crc: u32, offset: u32) -> Vec<u8> {
        let mut r = Vec::new();
        r.extend_from_slice(&((16 + name.len()) as u16).to_le_bytes());
        r.extend_from_slice(&real.to_le_bytes());
        r.extend_from_slice(&compr.to_le_bytes());
        r.extend_from_slice(&crc.to_le_bytes());
        r.extend_from_slice(name);
        r.extend_from_slice(&offset.to_le_bytes());
        r
    }

    fn chunk(id: u32, data: &[u8]) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend_from_slice(&id.to_le_bytes());
        c.extend_from_slice(&(data.len() as u32).to_le_bytes());
        c.extend_from_slice(data);
        c
    }

    #[test]
    fn table_records_round_trip() {
        let mut table = record(b"configs\\system.ltx", 10, 10, 0xAABBCCDD, 163);
        table.extend(record(b"", 0, 0, 0, 0)); // a folder-like record with an empty name
        table.extend(record(b"a", 5, 3, 1, 173));
        let got: Vec<_> = entries(&table).collect::<Result<_, _>>().unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].name, b"configs\\system.ltx");
        assert_eq!((got[0].size_real, got[0].crc, got[0].offset), (10, 0xAABBCCDD, 163));
        assert_eq!(got[1].name, b"");
        assert_eq!((got[2].size_real, got[2].size_compressed, got[2].offset), (5, 3, 173));
    }

    #[test]
    fn damaged_tables_are_errors_not_panics() {
        let table = record(b"abc", 1, 1, 1, 1);
        for cut in 1..table.len() {
            let r: Result<Vec<_>, _> = entries(&table[..cut]).collect();
            assert!(matches!(r, Err(Error::BadTable { offset: 0 })), "cut at {cut}");
        }
        // Record shorter than its fixed fields.
        let short = [15u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(matches!(entries(&short).next(), Some(Err(Error::BadTable { offset: 0 }))));
    }

    #[test]
    fn archive_with_stored_and_packed_files() {
        // "hello" stored as is, and "aaaaaaaaaa" as a hand-made LZO1X stream:
        // one literal, a 9-byte match one byte back, end marker.
        let packed = [18u8, b'a', 0x20 | 7, 0, 0, 0x11, 0, 0];
        let header = b"[header]\r\nentry_point = $fs_root$\\gamedata\\\r\n";
        let mut file = chunk(HEADER_CHUNK_ID, header);
        let data_start = file.len() as u32 + 8;
        let mut data = b"hello".to_vec();
        data.extend_from_slice(&packed);
        file.extend(chunk(0, &data));
        let crc = |d: &[u8]| crate::crc::crc32_ieee(d, 0);
        let mut table = record(b"greeting.txt", 5, 5, crc(b"hello"), data_start);
        table.extend(record(b"dir\\a.txt", 10, packed.len() as u32, crc(b"aaaaaaaaaa"), data_start + 5));
        table.extend(record(b"wrong.txt", 5, 5, 0xDEADBEEF, data_start));
        table.extend(record(b"empty\\", 0, 0, 0, data_start));
        file.extend(chunk(TABLE_CHUNK_ID, &table));

        let mut a = Archive::new(Cursor::new(file)).unwrap();
        assert_eq!(a.entry_point().as_deref(), Some("$fs_root$\\gamedata\\"));
        assert_eq!(a.entries.len(), 4);
        let e0 = a.entries[0].clone();
        let e1 = a.entries[1].clone();
        assert_eq!(a.read(&e0).unwrap(), b"hello");
        assert!(e1.is_compressed());
        assert_eq!(a.read(&e1).unwrap(), b"aaaaaaaaaa");
        // The checksum covers the unpacked data, stored or packed.
        assert_eq!(a.read_checked(&e0).unwrap(), b"hello");
        assert_eq!(a.read_checked(&e1).unwrap(), b"aaaaaaaaaa");
        let wrong = a.entries[2].clone();
        assert_eq!(a.read(&wrong).unwrap(), b"hello");
        assert!(matches!(a.read_checked(&wrong), Err(Error::CrcMismatch { expected: 0xDEADBEEF, .. })));
        let empty = a.entries[3].clone();
        assert_eq!(a.read_checked(&empty).unwrap(), b"");
        assert_eq!(e1.name_lossy(), "dir\\a.txt");
    }

    #[test]
    fn missing_table_is_reported() {
        let file = chunk(0, b"data");
        assert!(matches!(Archive::new(Cursor::new(file)), Err(Error::NoFileTable)));
    }
}

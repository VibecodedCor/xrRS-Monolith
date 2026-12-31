//! Writes a file for `CFileWriter` in `src/xrCore/FS_internal.h`. The tests write to memory.

use std::fs::File;
use std::io::{Error, ErrorKind, Result, Seek, SeekFrom, Write};

const BUFFER: usize = 64 * 1024;

/// Collects small writes. After the first error nothing more is written, and [`Writer::finish`]
/// gives that error again: a file is never cut short without anybody noticing.
pub struct Writer<T> {
    target: T,
    /// Not written yet.
    waiting: Vec<u8>,
    /// Where `waiting` belongs in the file.
    at: u64,
    /// How long the file has to be in the end.
    end: u64,
    failed: Option<(ErrorKind, Option<i32>)>,
}

impl<T: Write + Seek> Writer<T> {
    /// `target` must be empty.
    pub fn new(target: T) -> Self {
        Writer { target, waiting: Vec::with_capacity(BUFFER), at: 0, end: 0, failed: None }
    }

    fn attempt(&mut self, f: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        if let Some((kind, code)) = self.failed {
            return Err(code.map_or(kind.into(), Error::from_raw_os_error));
        }
        let result = f(self);
        if let Err(e) = &result {
            self.failed = Some((e.kind(), e.raw_os_error()));
        }
        result
    }

    fn write_waiting(&mut self) -> Result<()> {
        // A shadow past its end would grow by writing nothing. A file does not
        if self.waiting.is_empty() {
            return Ok(());
        }
        self.target.write_all(&self.waiting)?;
        self.at += self.waiting.len() as u64;
        self.waiting.clear();
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        self.attempt(Self::write_waiting)
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.attempt(|w| {
            if bytes.is_empty() {
                return Ok(());
            }
            if w.waiting.len() + bytes.len() > BUFFER {
                w.write_waiting()?;
            }
            if bytes.len() < BUFFER {
                w.waiting.extend_from_slice(bytes);
            } else {
                w.target.write_all(bytes)?;
                w.at += bytes.len() as u64;
            }
            w.end = w.end.max(w.at + w.waiting.len() as u64);
            Ok(())
        })
    }

    /// Past the end is fine: the gap is filled with zeros when something is written there.
    pub fn seek(&mut self, to: u32) -> Result<()> {
        self.attempt(|w| {
            w.write_waiting()?;
            w.at = w.target.seek(SeekFrom::Start(to.into()))?;
            Ok(())
        })
    }

    pub fn tell(&self) -> u32 {
        (self.at + self.waiting.len() as u64) as u32
    }

    /// Writes the rest. Gives the target back, and how long the file has to be.
    pub fn finish(mut self) -> Result<(T, u64)> {
        self.flush()?;
        Ok((self.target, self.end))
    }
}

/// The game's writer.
pub type FileWriter = Writer<File>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A disk with room for `room` bytes.
    struct SmallDisk {
        data: Cursor<Vec<u8>>,
        room: u64,
    }

    impl Write for SmallDisk {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            let n = bytes.len().min((self.room - self.data.position()) as usize);
            if n == 0 && !bytes.is_empty() {
                return Err(ErrorKind::StorageFull.into());
            }
            self.data.write(&bytes[..n])
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    impl Seek for SmallDisk {
        fn seek(&mut self, to: SeekFrom) -> Result<u64> {
            self.data.seek(to)
        }
    }

    #[test]
    fn writes_what_a_plain_file_would_hold() {
        let mut w = Writer::new(Cursor::new(Vec::new()));
        let mut plain = Vec::new();
        for i in 0..200usize {
            let piece = vec![i as u8; i * i % 9000 + usize::from(i % 50 == 0) * 70000];
            w.write(&piece).unwrap();
            plain.extend_from_slice(&piece);
            assert_eq!(w.tell() as usize, plain.len());
            if i % 7 == 0 {
                let back = plain.len() / 2;
                w.seek(back as u32).unwrap();
                w.write(b"size").unwrap();
                assert_eq!(w.tell() as usize, back + 4);
                plain.resize(plain.len().max(back + 4), 0);
                plain[back..back + 4].copy_from_slice(b"size");
                w.seek(plain.len() as u32).unwrap();
            }
        }
        // a gap, and a seek past the end with nothing written there
        w.seek(plain.len() as u32 + 10).unwrap();
        w.write(b"x").unwrap();
        plain.extend_from_slice(&[0; 10]);
        plain.push(b'x');
        w.seek(plain.len() as u32 + 99).unwrap();
        let (target, end) = w.finish().unwrap();
        assert!(target.into_inner() == plain && end as usize == plain.len());
    }

    #[test]
    fn a_full_disk_is_noticed_in_the_end_at_the_latest() {
        for (room, piece) in [(1000, 300), (100_000, 300), (100_000, 70_000), (69_999, 70_000)] {
            let mut w = Writer::new(SmallDisk { data: Cursor::new(Vec::new()), room });
            let mut written = 0;
            while written <= room {
                let _ = w.write(&vec![1; piece]);
                written += piece as u64;
            }
            // seeking back to where there is room does not hide it
            let _ = w.seek(0);
            let _ = w.write(b"head");
            assert_eq!(w.finish().err().map(|e| e.kind()), Some(ErrorKind::StorageFull));
        }
        let mut w = Writer::new(SmallDisk { data: Cursor::new(Vec::new()), room: 1000 });
        w.write(&[1; 1000]).unwrap();
        assert!(w.finish().is_ok());
    }
}

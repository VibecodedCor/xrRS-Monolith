//! The checksum of a shader with all the files it includes (`getShaderSourceCrc32`), by which the game knows whether
//! a compiled shader still belongs to its source.
//!
//! The C++ reads and searches each of these files again whenever it is included, for hundreds of shaders that nearly
//! all include the same ones. Here a file is kept while one checksum is made, and between [`keep`] and [`forget`]
//! also for the next shaders. After that a changed file is noticed as before.

use super::shader_files::next_include;
use crate::crc::checksum;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct Source {
    text: Vec<u8>,
    includes: Vec<Vec<u8>>,
}

impl Source {
    fn new(text: Vec<u8>) -> Source {
        let includes = includes(&text);
        Source { text, includes }
    }
}

fn includes(text: &[u8]) -> Vec<Vec<u8>> {
    let mut at = 0;
    core::iter::from_fn(|| next_include(text, &mut at)).collect()
}

/// `None` for a file that is not there
type Sources = HashMap<(Vec<u8>, Vec<u8>), Option<Arc<Source>>>;

/// What the game does for this
pub trait Files {
    /// The file with this name in the folder of the shaders, or without `folder` if it is not there
    fn read(&mut self, folder: &[u8], name: &[u8]) -> Option<Vec<u8>>;
    /// Told each time that a file is included but not there
    fn is_missing(&mut self, name: &[u8]);
}

/// A file whose includes are being added, and the one that includes it. Headers with guards may include each other.
struct Open<'a> {
    name: &'a [u8],
    by: Option<&'a Open<'a>>,
}

fn add(sources: &mut Sources, files: &mut dyn Files, folder: &[u8], text: &[u8], includes: &[Vec<u8>], sum: u32, by: Option<&Open>) -> u32 {
    let mut sum = checksum(text, sum);
    for name in includes {
        if core::iter::successors(by, |open| open.by).any(|open| open.name == name) {
            continue;
        }
        let source = sources
            .entry((folder.to_vec(), name.clone()))
            .or_insert_with(|| files.read(folder, name).map(|text| Arc::new(Source::new(text))))
            .clone();
        match source {
            Some(s) => sum = add(sources, files, folder, &s.text, &s.includes, sum, Some(&Open { name, by })),
            None => files.is_missing(name),
        }
    }
    sum
}

#[derive(Default)]
pub struct Checksums {
    sources: Sources,
    keeps: u32,
}

impl Checksums {
    pub fn of(&mut self, files: &mut dyn Files, folder: &[u8], text: &[u8]) -> u32 {
        let sum = add(&mut self.sources, files, folder, text, &includes(text), 0, None);
        if self.keeps == 0 {
            self.sources = HashMap::new();
        }
        sum
    }

    pub fn keep(&mut self) {
        self.keeps += 1;
    }

    /// Ends one [`keep`](Self::keep).
    pub fn forget(&mut self) {
        self.keeps = self.keeps.saturating_sub(1);
        if self.keeps == 0 {
            self.sources = HashMap::new();
        }
    }
}

static CHECKSUMS: Mutex<Option<Checksums>> = Mutex::new(None);

pub fn with<R>(f: impl FnOnce(&mut Checksums) -> R) -> R {
    f(CHECKSUMS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Checksums::default))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Disk {
        reads: Vec<String>,
        missing: usize,
        common: &'static str,
    }

    impl Files for Disk {
        fn read(&mut self, _: &[u8], name: &[u8]) -> Option<Vec<u8>> {
            let name = String::from_utf8(name.to_vec()).unwrap();
            let text = match name.as_str() {
                "common.h" => Some(self.common),
                "b.h" => Some("#include \"common.h\"\nb"),
                "loop.h" => Some("#include \"loop.h\""),
                _ => None,
            };
            self.reads.push(name);
            text.map(Into::into)
        }
        fn is_missing(&mut self, _: &[u8]) {
            self.missing += 1;
        }
    }

    const SHADER: &[u8] = b"#include \"common.h\"\n#include \"b.h\"\n#include \"no.h\"\n#include \"no.h\"\nmain";

    #[test]
    fn each_file_is_read_once() {
        let mut disk = Disk { common: "c", ..Default::default() };
        let mut sums = Checksums::default();
        let expected = [SHADER, b"c", b"#include \"common.h\"\nb", b"c"].iter().fold(0, |sum, text| checksum(text, sum));
        assert_eq!(sums.of(&mut disk, b"r3\\", SHADER), expected);
        assert_eq!(disk.reads, ["common.h", "b.h", "no.h"]);
        assert_eq!(disk.missing, 2);
    }

    #[test]
    fn changes_are_noticed_unless_files_are_kept() {
        let mut disk = Disk { common: "c", ..Default::default() };
        let mut sums = Checksums::default();
        let old = sums.of(&mut disk, b"", SHADER);
        disk.common = "d";
        let new = sums.of(&mut disk, b"", SHADER);
        assert_ne!(old, new);
        sums.keep();
        sums.of(&mut disk, b"", SHADER);
        let reads = disk.reads.len();
        assert_eq!(sums.of(&mut disk, b"", SHADER), new);
        assert_eq!(disk.reads.len(), reads);
        sums.of(&mut disk, b"other\\", SHADER);
        assert_eq!(disk.reads.len(), reads + 3); // another folder has other files
        sums.forget();
        disk.common = "c";
        assert_eq!(sums.of(&mut disk, b"", SHADER), old);
    }

    #[test]
    fn files_that_include_each_other() {
        const START: &[u8] = b"#include \"loop.h\"";
        let mut disk = Disk { common: "#include \"b.h\"\nc", ..Default::default() };
        let of = |parts: &[&[u8]]| parts.iter().fold(0, |sum, text| checksum(text, sum));
        assert_eq!(Checksums::default().of(&mut disk, b"", START), of(&[START, START]));
        let b = b"#include \"b.h\"";
        assert_eq!(Checksums::default().of(&mut disk, b"", b), of(&[b, b"#include \"common.h\"\nb", b"#include \"b.h\"\nc"]));
    }
}

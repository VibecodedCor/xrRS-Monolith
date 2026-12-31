//! Codebooks: Huffman codes with a vector of numbers for each (`codebook.c`, `sharedbook.c`).

use super::bits::{bits_of, Bits};
use super::{Fault, Odd};

/// `static_codebook`: a book as it is written in the file.
#[derive(Debug, Default)]
pub struct Plan {
    pub dim: usize,
    pub entries: usize,
    /// Bits of the code of each entry, 0 for those without one.
    lengths: Vec<u8>,
    pub values: Option<Values>,
}

#[derive(Debug)]
pub struct Values {
    /// Each entry has numbers of its own. Otherwise it is made from a few numbers for all.
    own: bool,
    min: f32,
    delta: f32,
    /// Each number of a vector counts from the one before.
    running: bool,
    list: Vec<i32>,
}

/// `_float32_unpack`
fn unpack_float(v: i32) -> f32 {
    let mantissa = (v & 0x1f_ffff) as f64;
    let exponent = (v & 0x7fe0_0000) >> 21;
    // 2 to this power is a normal number, so nothing is rounded before the end.
    let scale = f64::from_bits(((exponent - 20 - 768 + 1023) as u64) << 52);
    (if v < 0 { -mantissa } else { mantissa } * scale) as f32
}

/// `_book_maptype1_quantvals`: the largest number whose `dim`th power is not above `entries`.
/// `None` where the C counts past 32 bits.
fn values_per_place(entries: usize, dim: usize) -> Option<usize> {
    let power = |v: i32| (0..dim).try_fold(1i32, |acc, _| acc.checked_mul(v));
    let mut vals = (entries as f64).powf(1.0 / dim as f64) as i32;
    while vals > 0 && power(vals).is_none_or(|p| p as usize > entries) {
        vals -= 1;
    }
    while power(vals + 1)? as usize <= entries {
        vals += 1;
    }
    Some(vals as usize)
}

impl Plan {
    /// `vorbis_staticbook_unpack`
    pub fn read(bits: &mut Bits) -> Result<Plan, Fault> {
        if bits.read(24) != 0x56_4342 {
            return Err(Fault::Bad);
        }
        let dim = bits.number(16).ok_or(Fault::Bad)?;
        let entries = bits.number(24).ok_or(Fault::Bad)?;
        if bits_of(dim as u32) + bits_of(entries as u32) > 24 {
            return Err(Fault::Bad);
        }
        let mut lengths = vec![0u8; entries];
        if bits.flag().ok_or(Fault::Bad)? {
            // In the order of their lengths
            let mut length = bits.number(5).ok_or(Fault::Bad)? + 1;
            let mut at = 0;
            while at < entries {
                let count = bits.number(bits_of((entries - at) as u32)).ok_or(Fault::Bad)?.min(entries - at);
                if count != 0 && length > 32 {
                    return Err(Fault::Unknown(Odd::Headers));
                }
                lengths[at..at + count].fill(length as u8);
                at += count;
                length += 1;
            }
        } else {
            // At the end of the data the C takes this for "yes", and then fails on what follows.
            let gaps = bits.read(1) != 0;
            for length in &mut lengths {
                if !gaps || bits.read(1) != 0 {
                    *length = bits.number(5).ok_or(Fault::Bad)? as u8 + 1;
                }
            }
        }
        let values = match bits.read(4) {
            0 => None,
            kind @ (1 | 2) => {
                let min = unpack_float(bits.read(32));
                let delta = unpack_float(bits.read(32));
                let size = bits.number(4).ok_or(Fault::Bad)? as u32 + 1;
                let running = bits.flag().ok_or(Fault::Bad)?;
                let count = match kind {
                    _ if dim == 0 => 0,
                    1 => values_per_place(entries, dim).ok_or(Fault::Unknown(Odd::Headers))?,
                    _ => entries * dim,
                };
                let list = (0..count).map(|_| bits.number(size).map(|v| v as i32)).collect::<Option<_>>();
                Some(Values { own: kind == 2, min, delta, running, list: list.ok_or(Fault::Bad)? })
            }
            _ => return Err(Fault::Bad),
        };
        if dim == 0 {
            // The C would decode such a book for ever.
            return Err(Fault::Unknown(Odd::Headers));
        }
        Ok(Plan { dim, entries, lengths, values })
    }

    /// `_make_words`, for the entries that have a code. The codes start at the top bit. `None` if
    /// the lengths make no complete tree.
    fn codes(&self, used: usize) -> Option<Vec<u32>> {
        let mut marker = [0u32; 33];
        let mut codes = Vec::with_capacity(used);
        for length in self.lengths.iter().map(|&l| l as usize).filter(|&l| l != 0) {
            let mut entry = marker[length];
            if length < 32 && entry >> length != 0 {
                return None;
            }
            codes.push(entry << (32 - length));
            for j in (1..=length).rev() {
                if marker[j] & 1 != 0 {
                    if j == 1 {
                        marker[1] += 1;
                    } else {
                        marker[j] = marker[j - 1] << 1;
                    }
                    break;
                }
                marker[j] = marker[j].wrapping_add(1);
            }
            for j in length + 1..33 {
                if marker[j] >> 1 != entry {
                    break;
                }
                entry = marker[j];
                marker[j] = marker[j - 1] << 1;
            }
        }
        let complete = (1..33).all(|i| marker[i] & (u32::MAX >> (32 - i)) == 0);
        (complete || used == 1).then_some(codes)
    }

    /// The vector of one entry (`_book_unquantize`).
    fn vector(&self, values: &Values, entry: usize, out: &mut Vec<f32>) {
        let mut last = 0f32;
        let mut step = 1;
        for k in 0..self.dim {
            let raw = if values.own {
                values.list[entry * self.dim + k]
            } else {
                values.list[entry / step % values.list.len()]
            };
            let value = ((raw as f32).abs() as f64 * values.delta as f64 + values.min as f64 + last as f64) as f32;
            if values.running {
                last = value;
            }
            out.push(value);
            if !values.own {
                step *= values.list.len();
            }
        }
    }
}

/// `codebook`, set up for decoding: the entries that have a code, sorted by it.
#[derive(Debug)]
pub struct Book {
    pub dim: usize,
    codes: Vec<u32>,
    lengths: Vec<u8>,
    entries: Vec<u32>,
    vectors: Vec<f32>,
    /// By the first bits of the code: 1 + where it is in the list, or else [`HINT`] and how far
    /// from both ends of the list to search.
    first: Vec<u32>,
    first_bits: u32,
    longest: u32,
}

const HINT: u32 = 1 << 31;

impl Book {
    /// `vorbis_book_init_decode`. `None` if the code lengths make no sense.
    pub fn new(plan: &Plan) -> Option<Book> {
        let used: Vec<u32> = (0..plan.entries as u32).filter(|&i| plan.lengths[i as usize] != 0).collect();
        let n = used.len();
        let mut book = Book {
            dim: plan.dim,
            codes: Vec::new(),
            lengths: Vec::new(),
            entries: Vec::new(),
            vectors: Vec::new(),
            first: Vec::new(),
            first_bits: 0,
            longest: 0,
        };
        if n == 0 {
            return Some(book);
        }
        let mut sorted: Vec<(u32, u32)> = plan.codes(n)?.into_iter().zip(used).collect();
        sorted.sort_unstable();
        book.codes = sorted.iter().map(|s| s.0).collect();
        book.entries = sorted.iter().map(|s| s.1).collect();
        book.lengths = book.entries.iter().map(|&e| plan.lengths[e as usize]).collect();
        book.longest = book.lengths.iter().copied().max().unwrap_or(0) as u32;
        if let Some(values) = &plan.values {
            book.vectors.reserve_exact(n * plan.dim);
            for &entry in &book.entries {
                plan.vector(values, entry as usize, &mut book.vectors);
            }
        }

        let bits = (bits_of(n as u32) as i32 - 4).clamp(5, 8) as u32;
        book.first_bits = bits;
        book.first = vec![0; 1 << bits];
        for (i, (&code, &length)) in book.codes.iter().zip(&book.lengths).enumerate() {
            if length as u32 <= bits {
                let start = code.reverse_bits() as usize;
                for at in (start..1 << bits).step_by(1 << length) {
                    book.first[at] = i as u32 + 1;
                }
            }
        }
        let mask = u32::MAX << (32 - bits);
        let (mut lo, mut hi) = (0, 0);
        for i in 0..1u32 << bits {
            let word = i << (32 - bits);
            let slot = &mut book.first[word.reverse_bits() as usize];
            if *slot == 0 {
                while lo + 1 < n && book.codes[lo + 1] <= word {
                    lo += 1;
                }
                while hi < n && word >= book.codes[hi] & mask {
                    hi += 1;
                }
                *slot = HINT | (lo.min(0x7fff) as u32) << 15 | (n - hi).min(0x7fff) as u32;
            }
        }
        Some(book)
    }

    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    /// `decode_packed_entry_number`: where the next code is in the list. `None` at the end of the
    /// packet or for a code that is not there.
    #[inline]
    fn next(&self, bits: &mut Bits) -> Option<usize> {
        let start = bits.look(self.first_bits);
        let range = if start >= 0 {
            let slot = self.first[start as usize];
            if slot & HINT == 0 {
                let at = slot as usize - 1;
                bits.skip(self.lengths[at] as u32);
                return Some(at);
            }
            ((slot >> 15 & 0x7fff) as usize, self.codes.len() - (slot & 0x7fff) as usize)
        } else {
            (0, self.codes.len())
        };
        self.search(bits, range)
    }

    fn search(&self, bits: &mut Bits, (mut lo, mut hi): (usize, usize)) -> Option<usize> {
        let mut read = self.longest;
        let mut word = bits.look(read);
        while word < 0 && read > 1 {
            read -= 1;
            word = bits.look(read);
        }
        if word < 0 {
            return None;
        }
        let word = (word as u32).reverse_bits();
        while hi as isize - lo as isize > 1 {
            let half = (hi - lo) >> 1;
            if self.codes[lo + half] > word {
                hi -= half;
            } else {
                lo += half;
            }
        }
        if self.lengths[lo] as u32 <= read {
            bits.skip(self.lengths[lo] as u32);
            return Some(lo);
        }
        bits.skip(read);
        None
    }

    /// `vorbis_book_decode`: the number of the next entry.
    #[inline]
    pub fn entry(&self, bits: &mut Bits) -> Option<usize> {
        if self.is_empty() {
            return None;
        }
        self.next(bits).map(|at| self.entries[at] as usize)
    }

    /// The next vector. The book must not be empty.
    #[inline]
    pub fn vector(&self, bits: &mut Bits) -> Option<&[f32]> {
        self.next(bits).map(|at| &self.vectors[at * self.dim..][..self.dim])
    }
}

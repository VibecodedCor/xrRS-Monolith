//! The fine detail of the spectrum, added up from the vectors of several books (`res0.c`).

use super::bits::Bits;
use super::book::{Book, Plan};
use super::{Fault, Odd};

#[derive(Clone, Copy, Debug)]
enum Kind {
    /// One vector for places far apart.
    Spread,
    /// One vector after the other.
    Straight,
    /// One vector after the other for all channels, which take turns.
    Shared,
}

/// `vorbis_info_residue0` and `vorbis_look_residue0`
#[derive(Debug)]
pub struct Residue {
    kind: Kind,
    begin: usize,
    end: usize,
    /// Length of a part.
    size: usize,
    /// The book that says how the next parts are coded.
    guide: usize,
    /// How many parts one entry of it is for.
    guided: usize,
    /// The ways for each of its entries.
    guides: Vec<u8>,
    /// The books for each way and stage.
    books: Vec<[Option<u8>; 8]>,
    stages: usize,
}

impl Residue {
    /// `res0_unpack` and `res0_look`
    pub fn read(kind: usize, bits: &mut Bits, plans: &[Plan]) -> Result<Residue, Fault> {
        let mut number = |n| bits.number(n).ok_or(Fault::Bad);
        let kind = match kind {
            0 => Kind::Spread,
            1 => Kind::Straight,
            _ => Kind::Shared,
        };
        let (begin, end, size) = (number(24)?, number(24)?, number(24)? + 1);
        let ways = number(6)? + 1;
        let guide = number(8)?;
        let mut stages = Vec::new();
        for _ in 0..ways {
            let low = number(3)?;
            let more = number(1)? != 0;
            stages.push(low | if more { number(5)? << 3 } else { 0 });
        }
        let count: u32 = stages.iter().map(|s| s.count_ones()).sum();
        let list = (0..count).map(|_| number(8)).collect::<Result<Vec<_>, _>>()?;
        if count > 256 {
            return Err(Fault::Unknown(Odd::Headers));
        }
        let guide_plan = plans.get(guide).ok_or(Fault::Bad)?;
        if list.iter().any(|&b| plans.get(b).is_none_or(|p| p.values.is_none())) {
            return Err(Fault::Bad);
        }
        let mut combinations = 1;
        for _ in 0..guide_plan.dim {
            combinations *= ways;
            if combinations > guide_plan.entries {
                return Err(Fault::Bad);
            }
        }
        let mut guides = Vec::with_capacity(combinations * guide_plan.dim);
        for mut entry in 0..combinations {
            let mut unit = combinations;
            for _ in 0..guide_plan.dim {
                unit /= ways;
                guides.push((entry / unit) as u8);
                entry %= unit;
            }
        }
        let mut list = list.into_iter();
        let books = stages.iter().map(|s| std::array::from_fn(|k| if s >> k & 1 != 0 { list.next().map(|b| b as u8) } else { None })).collect();
        let stages = stages.iter().map(|&s| (usize::BITS - s.leading_zeros()) as usize).max().unwrap_or(0);
        Ok(Residue { kind, begin, end, size, guide, guided: guide_plan.dim, guides, books, stages })
    }

    /// `res0_inverse`, `res1_inverse`, `res2_inverse`: adds the detail to the channels in `list`,
    /// which says for each whether it is used.
    pub fn add(&self, bits: &mut Bits, books: &[Book], half: usize, list: &[(usize, bool)], pcm: &mut [Vec<f32>], guides: &mut Vec<usize>) {
        let used = list.iter().filter(|c| c.1).count();
        if used == 0 {
            return;
        }
        // The end of the packet can come at any time. What is there until then counts.
        if let Kind::Shared = self.kind {
            let mut all = [0; 256];
            for (to, from) in all.iter_mut().zip(list) {
                *to = from.0;
            }
            let all = &all[..list.len()];
            let _ = self.parts(bits, books, half * list.len(), 1, guides, |bits, book, _, at| add_shared(book, bits, all, pcm, at, self.size));
        } else {
            let mut some = [0; 256];
            for (to, from) in some.iter_mut().zip(list.iter().filter(|c| c.1)) {
                *to = from.0;
            }
            let _ = self.parts(bits, books, half, used, guides, |bits, book, channel, at| {
                let out = &mut pcm[some[channel]][at..at + self.size];
                if let Kind::Spread = self.kind {
                    add_spread(book, bits, out)
                } else {
                    add_straight(book, bits, out)
                }
            });
        }
    }

    /// Goes through all parts, stage by stage, and has `add` read the vectors for each.
    fn parts(
        &self,
        bits: &mut Bits,
        books: &[Book],
        most: usize,
        channels: usize,
        guides: &mut Vec<usize>,
        mut add: impl FnMut(&mut Bits, &Book, usize, usize) -> Option<()>,
    ) -> Option<()> {
        let count = self.end.min(most).saturating_sub(self.begin) / self.size;
        guides.clear();
        for stage in 0..self.stages {
            for (group, first) in (0..count).step_by(self.guided).enumerate() {
                if stage == 0 {
                    for _ in 0..channels {
                        let entry = books[self.guide].entry(bits)?;
                        // Entries without a meaning: the C reads other memory.
                        if entry * self.guided >= self.guides.len() {
                            return None;
                        }
                        guides.push(entry * self.guided);
                    }
                }
                for k in 0..self.guided.min(count - first) {
                    for channel in 0..channels {
                        let way = self.guides[guides[group * channels + channel] + k] as usize;
                        if let Some(book) = self.books[way][stage] {
                            add(bits, &books[book as usize], channel, self.begin + (first + k) * self.size)?;
                        }
                    }
                }
            }
        }
        Some(())
    }
}

/// `vorbis_book_decodev_add`
fn add_straight(book: &Book, bits: &mut Bits, out: &mut [f32]) -> Option<()> {
    if book.is_empty() {
        return Some(());
    }
    for part in out.chunks_mut(book.dim) {
        let vector = book.vector(bits)?;
        for (a, b) in part.iter_mut().zip(vector) {
            *a += b;
        }
    }
    Some(())
}

/// `vorbis_book_decodevs_add`: adds nothing if the packet ends before all vectors are read.
fn add_spread(book: &Book, bits: &mut Bits, out: &mut [f32]) -> Option<()> {
    if book.is_empty() {
        return Some(());
    }
    let step = out.len() / book.dim;
    let vectors = (0..step).map(|_| book.vector(bits)).collect::<Option<Vec<_>>>()?;
    for i in 0..book.dim {
        for (a, vector) in out[i * step..].iter_mut().zip(&vectors) {
            *a += vector[i];
        }
    }
    Some(())
}

/// `vorbis_book_decodevv_add`
fn add_shared(book: &Book, bits: &mut Bits, channels: &[usize], pcm: &mut [Vec<f32>], at: usize, size: usize) -> Option<()> {
    if book.is_empty() {
        return Some(());
    }
    let count = channels.len();
    let (mut i, end) = (at / count, (at + size) / count);
    if let &[a, b] = channels {
        // The usual case, two channels
        if let Ok([a, b]) = pcm.get_disjoint_mut([a, b]) {
            if book.dim.is_multiple_of(2) {
                let mut out = a[i..end].iter_mut().zip(&mut b[i..end]);
                while out.len() != 0 {
                    let vector = book.vector(bits)?.as_chunks::<2>().0;
                    for (v, (a, b)) in vector.iter().zip(&mut out) {
                        *a += v[0];
                        *b += v[1];
                    }
                }
                return Some(());
            }
        }
    }
    let mut channel = 0;
    while i < end {
        for v in book.vector(bits)? {
            if i == end {
                break;
            }
            pcm[channels[channel]][i] += v;
            channel += 1;
            if channel == count {
                channel = 0;
                i += 1;
            }
        }
    }
    Some(())
}

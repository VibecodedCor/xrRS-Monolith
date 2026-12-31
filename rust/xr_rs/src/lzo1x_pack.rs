//! Packs data so that it can be unpacked as LZO1X: saved games and messages of the network.
//!
//! This is our own packer. What the stream looks like is known from a description of it (`Documentation/staging/lzo.rst` of
//! Linux); how repetitions are found has nothing to do with LZO. So the packed bytes are others than those of X-Ray's packer,
//! and each version of the game unpacks what the other has packed.
//!
//! A stream is a row of copies from what was unpacked before, each with 0 to 3 bytes that follow as they are. More of those
//! are an instruction of their own.

use crate::lzo1x::decompress_after;

/// The farthest that a copy can begin before its place
const FAR: usize = 0xBFFF;
/// How far the two shorter kinds of copy reach
const NEAR: usize = 0x800;
const MIDDLE: usize = 0x4000;
/// Shorter repetitions are not looked for.
const SHORTEST: usize = 4;
/// How many earlier places with the same start are tried
const TRIES: usize = 2;
/// A copy this long is good enough.
const LONG: usize = 64;

/// The most that so many bytes can become: `rtc_csize`. Callers have had room for this since ever.
pub fn room(size: usize) -> usize {
    size + size / 64 + 16 + 3
}

struct Stream {
    to: Vec<u8>,
    /// The byte whose lowest two bits say how many bytes follow the last copy
    follows: Option<usize>,
}

impl Stream {
    /// What is over the largest number an instruction can hold
    fn more(&mut self, mut n: usize) {
        while n > 255 {
            self.to.push(0);
            n -= 255;
        }
        self.to.push(n as u8);
    }

    /// Bytes as they are. The first ones of a stream must not be none, unless it is empty.
    fn plain(&mut self, bytes: &[u8]) {
        let n = bytes.len();
        match (n, self.follows) {
            (0, _) => return,
            (1..=238, None) => self.to.push(17 + n as u8),
            (1..=3, Some(at)) => self.to[at] |= n as u8,
            (4..=18, _) => self.to.push(n as u8 - 3),
            _ => {
                self.to.push(0);
                self.more(n - 18);
            }
        }
        self.to.extend_from_slice(bytes);
    }

    /// `length` bytes, at least [`SHORTEST`], from `back` before here
    fn copy(&mut self, back: usize, length: usize) {
        if length <= 8 && back <= NEAR {
            let back = back - 1;
            self.follows = Some(self.to.len());
            self.to.extend([((length - 1) << 5 | (back & 7) << 2) as u8, (back >> 3) as u8]);
            return;
        }
        // Longer ones: what kind it is, the most that fits into its length, and how far it is
        let (kind, fits, back) = if back <= MIDDLE {
            (32, 33, back - 1)
        } else {
            (16 | (back - MIDDLE) >> 14 << 3, 9, (back - MIDDLE) & 0x3FFF)
        };
        if length <= fits {
            self.to.push((kind | (length - 2)) as u8);
        } else {
            self.to.push(kind as u8);
            self.more(length - fits);
        }
        self.follows = Some(self.to.len());
        self.to.extend([(back << 2) as u8, (back >> 6) as u8]);
    }
}

fn four(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// How many bytes from `a` and `b` on are the same. `a` is before `b`.
fn same(data: &[u8], a: usize, b: usize) -> usize {
    let (x, y) = (&data[a..a + data.len() - b], &data[b..]);
    let mut n = 0;
    for (x, y) in x.chunks_exact(8).zip(y.chunks_exact(8)) {
        let differ = u64::from_le_bytes(x.try_into().unwrap()) ^ u64::from_le_bytes(y.try_into().unwrap());
        if differ != 0 {
            return n + differ.trailing_zeros() as usize / 8;
        }
        n += 8;
    }
    n + x[n..].iter().zip(&y[n..]).take_while(|(x, y)| x == y).count()
}

/// Where the same four bytes were before
struct Places {
    /// By their hash: the last place + 1, or 0
    last: Vec<u32>,
    shift: u32,
    /// By a place: the one before with this hash + 1, or 0. Only for as many places as a copy reaches
    before: Vec<u32>,
}
impl Places {
    fn new(size: usize) -> Self {
        let bits = usize::BITS - size.leading_zeros();
        let bits = bits.clamp(8, 16);
        Self { last: vec![0; 1 << bits], shift: 32 - bits, before: vec![0; 1 << bits] }
    }
    fn add(&mut self, data: &[u8], at: usize) {
        let hash = (four(data, at).wrapping_mul(0x9E37_79B1) >> self.shift) as usize;
        let ring = self.before.len() - 1;
        self.before[at & ring] = self.last[hash];
        self.last[hash] = at as u32 + 1;
    }
    /// The longest copy for this place: from where, and how long. It is added, too.
    fn find(&mut self, data: &[u8], at: usize) -> (usize, usize) {
        self.add(data, at);
        let ring = self.before.len() - 1;
        let (mut best, mut length) = (0, 0);
        let mut next = self.before[at & ring] as usize;
        for _ in 0..TRIES {
            // One that has left the ring gives a place that is not before the last one.
            let Some(from) = next.checked_sub(1).filter(|from| at - from <= FAR.min(ring)) else { break };
            if length == 0 || data.get(at + length).is_some_and(|b| *b == data[from + length]) {
                let n = same(data, from, at);
                if n > length {
                    (best, length) = (from, n);
                    if n >= LONG {
                        break;
                    }
                }
            }
            let before = self.before[from & ring] as usize;
            if before >= next {
                break;
            }
            next = before;
        }
        (best, length)
    }
}

/// Packs `data` from `start` on. What is before that is known to whoever unpacks it.
pub fn pack_after(data: &[u8], start: usize) -> Vec<u8> {
    let start = start.min(data.len());
    let size = data.len() - start;
    let mut stream = Stream { to: Vec::with_capacity(room(size)), follows: None };
    let mut places = Places::new(data.len());
    let end = data.len().saturating_sub(SHORTEST - 1); // from here on there are not four bytes
    (start.saturating_sub(FAR)..start.min(end)).for_each(|at| places.add(data, at));
    if start < end {
        places.add(data, start);
    }

    let (mut done, mut at) = (start, start + 1); // a stream begins with something as it is
    while at < end {
        let (from, length) = places.find(data, at);
        if length < SHORTEST {
            // The longer nothing is found, the fewer places are looked at.
            at += 1 + ((at - done) / 64).min(15);
            continue;
        }
        // Maybe the bytes before are the same, too.
        let (mut from, mut begin) = (from, at);
        while begin > done && begin > start + 1 && from > 0 && data[from - 1] == data[begin - 1] {
            (from, begin) = (from - 1, begin - 1);
        }
        let stop = at + length;
        stream.plain(&data[done..begin]);
        stream.copy(begin - from, stop - begin);
        // In a long one, not every place is worth remembering.
        let step = if length > 16 { 1 + length / 16 } else { 1 };
        (at + 1..stop.min(end)).step_by(step).for_each(|at| places.add(data, at));
        (done, at) = (stop, stop);
    }
    stream.plain(&data[done..]);
    stream.to.extend([17, 0, 0]);
    stream.to
}

pub fn pack(data: &[u8]) -> Vec<u8> {
    pack_after(data, 0)
}

/// Packs `data` for somebody who has `known`.
pub fn pack_known(known: &[u8], data: &[u8]) -> Vec<u8> {
    if known.is_empty() {
        return pack(data);
    }
    let known = &known[known.len().saturating_sub(FAR)..];
    pack_after(&[known, data].concat(), known.len())
}
/// At most `most` bytes. Of damaged data, what comes before the damage
pub fn unpack_known(known: &[u8], packed: &[u8], most: usize) -> Vec<u8> {
    let known = &known[known.len().saturating_sub(FAR)..];
    let mut all = known.to_vec();
    all.resize(known.len() + most, 0);
    let (size, _) = decompress_after(packed, &mut all, known.len());
    all.truncate(known.len() + size);
    all.drain(..known.len());
    all
}

/// `rtc_compress` in `src/xrCore/rt_compressor.cpp`. Returns the size, or 0 if there is less room than [`room`] says and it
/// is not enough.
///
/// # Safety
/// `from` has `size` bytes and `to` has `room` others.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_lzo1x_pack(from: *const u8, size: u32, to: *mut u8, room: u32) -> u32 {
    let data = if size == 0 { &[] } else { core::slice::from_raw_parts(from, size as usize) };
    let packed = pack(data);
    if packed.len() > room as usize {
        return 0;
    }
    to.copy_from_nonoverlapping(packed.as_ptr(), packed.len());
    packed.len() as u32
}

/// For the comparison with the old code (`oracle/lzo`): packs or unpacks what follows `known`, which both sides have.
/// Returns the size, or `u32::MAX` if there is not enough room.
///
/// # Safety
/// All of them have as many bytes as it says, and `to` is not one of the others.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_lzo1x_known(pack: bool, known: *const u8, known_size: u32, from: *const u8, size: u32, to: *mut u8, room: u32) -> u32 {
    let (known, from) = (core::slice::from_raw_parts(known, known_size as usize), core::slice::from_raw_parts(from, size as usize));
    let made = if pack { pack_known(known, from) } else { unpack_known(known, from, room as usize) };
    if made.len() > room as usize {
        return u32::MAX;
    }
    to.copy_from_nonoverlapping(made.as_ptr(), made.len());
    made.len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lzo1x::decompress;

    fn check(data: &[u8], start: usize) -> usize {
        let packed = pack_after(data, start);
        assert!(packed.len() <= room(data.len() - start), "{} from {}", packed.len(), data.len() - start);
        let mut plain = data[..start].to_vec();
        plain.resize(data.len(), 0);
        assert_eq!(decompress_after(&packed, &mut plain, start), (data.len() - start, Ok(())));
        assert!(plain == data);
        packed.len()
    }

    #[test]
    fn sizes_at_the_limits() {
        for n in (0..700).chain([4095, 4096, 65535, 65536, 200_000]) {
            check(&vec![7; n], 0);
            let noise: Vec<u8> = (0..n as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
            check(&noise, 0);
        }
        assert_eq!(pack(&[]), [17, 0, 0]);
        assert_eq!(decompress(&[17, 0, 0], &mut []), Ok(0));
    }

    /// Copies of each length around the limits, from each distance around them
    #[test]
    fn copies_at_the_limits() {
        for back in [1, 2, 3, 7, 8, 9, 2047, 2048, 2049, 16383, 16384, 16385, 32767, 32768, 32769, 49150, 49151, 49152] {
            for length in [4, 5, 8, 9, 10, 33, 34, 35, 263, 264, 265, 288, 289, 520] {
                for plain in [0, 1, 3, 4, 18, 19] {
                    let mut data: Vec<u8> = (0..back as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 21) as u8).collect();
                    (0..length).for_each(|_| data.push(data[data.len() - back]));
                    data.extend((0..plain).map(|i| 200 + i as u8));
                    check(&data, 0);
                }
            }
        }
    }

    #[test]
    fn known_before() {
        let words = b"level_changer stalker_id anomaly artefact ".repeat(40);
        let alone = check(&words[1000..], 0);
        assert!(check(&words, 1000) < alone);
        check(&words, words.len());
        check(&words, words.len() - 1);
    }
}

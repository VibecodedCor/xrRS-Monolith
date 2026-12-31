//! LZHUF decompression, ported from `Decode()` in `src/xrCore/LzHuf.cpp`.
//!
//! This is Haruyasu Yoshizaki's 1988 LZHUF (LZSS with adaptive Huffman
//! coding), which the engine uses for compressed chunks, including the file
//! table of every `.db` archive. Stream layout: a little-endian `u32` with
//! the unpacked size, then the bit stream.
//!
//! Differences from the C++ that callers can rely on:
//! * no global state, so it can run on several threads at once;
//! * malformed input cannot read or write out of bounds.
//!
//! Kept exactly as in the C++:
//! * when the input runs out, missing bits read as zero;
//! * the last match may run past the size in the header, so the output can
//!   be up to 59 bytes longer than that size.

const N: usize = 4096; // ring buffer size
const F: usize = 60; // longest match
const THRESHOLD: usize = 2;
const N_CHAR: usize = 256 - THRESHOLD + F; // 314 character codes
const T: usize = N_CHAR * 2 - 1; // 627 tree nodes
const R: usize = T - 1; // root
const MAX_FREQ: u32 = 0x4000;

/// Upper 6 bits of a match position, by first byte of its code.
static D_CODE: [u8; 256] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02,
    0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03,
    0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05,
    0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07,
    0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x09, 0x09, 0x09, 0x09, 0x09, 0x09, 0x09, 0x09,
    0x0A, 0x0A, 0x0A, 0x0A, 0x0A, 0x0A, 0x0A, 0x0A, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B,
    0x0C, 0x0C, 0x0C, 0x0C, 0x0D, 0x0D, 0x0D, 0x0D, 0x0E, 0x0E, 0x0E, 0x0E, 0x0F, 0x0F, 0x0F, 0x0F,
    0x10, 0x10, 0x10, 0x10, 0x11, 0x11, 0x11, 0x11, 0x12, 0x12, 0x12, 0x12, 0x13, 0x13, 0x13, 0x13,
    0x14, 0x14, 0x14, 0x14, 0x15, 0x15, 0x15, 0x15, 0x16, 0x16, 0x16, 0x16, 0x17, 0x17, 0x17, 0x17,
    0x18, 0x18, 0x19, 0x19, 0x1A, 0x1A, 0x1B, 0x1B, 0x1C, 0x1C, 0x1D, 0x1D, 0x1E, 0x1E, 0x1F, 0x1F,
    0x20, 0x20, 0x21, 0x21, 0x22, 0x22, 0x23, 0x23, 0x24, 0x24, 0x25, 0x25, 0x26, 0x26, 0x27, 0x27,
    0x28, 0x28, 0x29, 0x29, 0x2A, 0x2A, 0x2B, 0x2B, 0x2C, 0x2C, 0x2D, 0x2D, 0x2E, 0x2E, 0x2F, 0x2F,
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F,
];

/// Length in bits of the position code, by its first byte.
static D_LEN: [u8; 256] = [
    0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03,
    0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03,
    0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04,
    0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04,
    0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04,
    0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05,
    0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05,
    0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05,
    0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05,
    0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06,
    0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06,
    0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06,
    0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07,
    0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07,
    0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07,
    0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08,
];

/// What can go wrong while unpacking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Fewer than the 4 bytes of the size header.
    TruncatedHeader,
    /// The header asks for more output than the caller allows.
    TooLarge { size: u32, limit: usize },
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::TruncatedHeader => write!(f, "LZHUF stream is shorter than its 4-byte size header"),
            Error::TooLarge { size, limit } => {
                write!(f, "LZHUF stream unpacks to {size} bytes, over the limit of {limit}")
            }
        }
    }
}

impl std::error::Error for Error {}

struct Bits<'a> {
    input: &'a [u8],
    pos: usize,
    buf: u32,
    len: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.len <= 8 {
            // Past the end the C++ feeds zero bits.
            let byte = self.input.get(self.pos).copied().unwrap_or(0) as u32;
            if self.pos < self.input.len() {
                self.pos += 1;
            }
            self.buf |= byte << (8 - self.len);
            self.len += 8;
        }
    }

    fn bit(&mut self) -> usize {
        self.fill();
        let i = self.buf;
        self.buf <<= 1;
        self.len -= 1;
        ((i & 0x8000) >> 15) as usize
    }

    fn byte(&mut self) -> usize {
        self.fill();
        let i = self.buf;
        self.buf <<= 8;
        self.len -= 8;
        ((i & 0xff00) >> 8) as usize
    }
}

struct Huffman {
    freq: [u32; T + 1],
    /// Parents; entries `T..T + N_CHAR` map a character to its leaf.
    prnt: [usize; T + N_CHAR],
    son: [usize; T],
}

impl Huffman {
    fn new() -> Self {
        let mut h = Huffman { freq: [0; T + 1], prnt: [0; T + N_CHAR], son: [0; T] };
        for i in 0..N_CHAR {
            h.freq[i] = 1;
            h.son[i] = i + T;
            h.prnt[i + T] = i;
        }
        let mut i = 0;
        let mut j = N_CHAR;
        while j <= R {
            h.freq[j] = h.freq[i] + h.freq[i + 1];
            h.son[j] = i;
            h.prnt[i] = j;
            h.prnt[i + 1] = j;
            i += 2;
            j += 1;
        }
        h.freq[T] = 0xffff;
        h.prnt[R] = 0;
        h
    }

    /// Halves all frequencies and rebuilds the tree.
    fn reconst(&mut self) {
        // Collect leaves in the first half of the table.
        let mut j = 0;
        for i in 0..T {
            if self.son[i] >= T {
                self.freq[j] = self.freq[i].div_ceil(2);
                self.son[j] = self.son[i];
                j += 1;
            }
        }
        // Connect sons, keeping the table sorted by frequency.
        let mut i = 0;
        for j in N_CHAR..T {
            let f = self.freq[i] + self.freq[i + 1];
            self.freq[j] = f;
            let mut k = j - 1;
            while f < self.freq[k] {
                k -= 1;
            }
            k += 1;
            self.freq.copy_within(k..j, k + 1);
            self.freq[k] = f;
            self.son.copy_within(k..j, k + 1);
            self.son[k] = i;
            i += 2;
        }
        // Connect parents.
        for i in 0..T {
            let k = self.son[i];
            if k >= T {
                self.prnt[k] = i;
            } else {
                self.prnt[k] = i;
                self.prnt[k + 1] = i;
            }
        }
    }

    /// Counts one more use of character `c` and keeps the tree ordered.
    fn update(&mut self, c: usize) {
        if self.freq[R] == MAX_FREQ {
            self.reconst();
        }
        let mut c = self.prnt[c + T];
        loop {
            self.freq[c] += 1;
            let k = self.freq[c];
            // If the order is disturbed, exchange nodes.
            let mut l = c + 1;
            if k > self.freq[l] {
                loop {
                    l += 1;
                    if k <= self.freq[l] {
                        break;
                    }
                }
                l -= 1;
                self.freq[c] = self.freq[l];
                self.freq[l] = k;

                let i = self.son[c];
                self.prnt[i] = l;
                if i < T {
                    self.prnt[i + 1] = l;
                }

                let j = self.son[l];
                self.son[l] = i;

                self.prnt[j] = c;
                if j < T {
                    self.prnt[j + 1] = c;
                }
                self.son[c] = j;

                c = l;
            }
            c = self.prnt[c];
            if c == 0 {
                break; // reached the root
            }
        }
    }

    fn decode_char(&mut self, bits: &mut Bits) -> usize {
        let mut c = self.son[R];
        // Walk from the root to a leaf: bit 0 takes son[], bit 1 son[] + 1.
        while c < T {
            c += bits.bit();
            c = self.son[c];
        }
        c -= T;
        self.update(c);
        c
    }
}

fn decode_position(bits: &mut Bits) -> usize {
    // Upper 6 bits from the table, lower 6 bits verbatim.
    let mut i = bits.byte();
    let c = (D_CODE[i] as usize) << 6;
    let mut j = D_LEN[i] as usize - 2;
    while j > 0 {
        i = (i << 1) + bits.bit();
        j -= 1;
    }
    c | (i & 0x3f)
}

/// Size the stream says it unpacks to, from its 4-byte header.
pub fn unpacked_size(input: &[u8]) -> Result<u32, Error> {
    match input {
        [a, b, c, d, ..] => Ok(u32::from_le_bytes([*a, *b, *c, *d])),
        _ => Err(Error::TruncatedHeader),
    }
}

/// Most bytes a stream with this header can unpack to: its stated size plus
/// the overshoot of a final match.
pub fn max_output(input: &[u8]) -> Result<usize, Error> {
    let size = unpacked_size(input)? as usize;
    Ok(if size == 0 { 0 } else { size + F - 1 })
}

/// Unpacks an LZHUF stream into `out`, which must hold [`max_output`] bytes,
/// and returns the number of bytes written.
pub fn decompress_into(input: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let size = unpacked_size(input)?;
    let textsize = size as usize;
    if max_output(input)? > out.len() {
        return Err(Error::TooLarge { size, limit: out.len() });
    }
    if textsize == 0 {
        return Ok(0);
    }

    let mut bits = Bits { input, pos: 4, buf: 0, len: 0 };
    let mut tree = Huffman::new();
    let mut text_buf = [0x20u8; N];
    let mut r = N - F;
    let mut count = 0;

    while count < textsize {
        let c = tree.decode_char(&mut bits);
        if c < 256 {
            out[count] = c as u8;
            count += 1;
            text_buf[r] = c as u8;
            r = (r + 1) & (N - 1);
        } else {
            let i = r.wrapping_sub(decode_position(&mut bits)).wrapping_sub(1) & (N - 1);
            let len = c - 255 + THRESHOLD;
            for k in 0..len {
                let b = text_buf[(i + k) & (N - 1)];
                out[count] = b;
                count += 1;
                text_buf[r] = b;
                r = (r + 1) & (N - 1);
            }
        }
    }
    Ok(count)
}

/// Unpacks an LZHUF stream. `limit` caps the size taken from the header, so
/// a damaged file cannot ask for gigabytes.
pub fn decompress(input: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let size = unpacked_size(input)?;
    if size as usize > limit {
        return Err(Error::TooLarge { size, limit });
    }
    let mut out = vec![0u8; max_output(input)?];
    let n = decompress_into(input, &mut out)?;
    out.truncate(n);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_errors() {
        assert_eq!(decompress(&[1, 2, 3], 100), Err(Error::TruncatedHeader));
        assert_eq!(decompress(&[0, 0, 0, 1], 100), Err(Error::TooLarge { size: 1 << 24, limit: 100 }));
        assert_eq!(decompress(&[0, 0, 0, 0, 9, 9], 100), Ok(vec![]));
    }

    #[test]
    fn garbage_input_never_panics() {
        let mut s = 0x1234_5678_9abc_def0u64;
        for round in 0..300 {
            let len = 4 + round % 97;
            let mut data: Vec<u8> = (0..len)
                .map(|_| {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    (s >> 16) as u8
                })
                .collect();
            data[..4].copy_from_slice(&(20_000u32 + round as u32).to_le_bytes());
            let out = decompress(&data, 1 << 20).unwrap();
            assert!(out.len() >= 20_000 + round && out.len() < 20_000 + round + F);
        }
    }
}

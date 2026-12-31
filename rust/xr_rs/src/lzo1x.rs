//! Unpacks LZO1X: compressed files inside `.db` archives, saved games, messages of the network.
//!
//! This is our own unpacker, like the packer in `lzo1x_pack.rs`. What the stream looks like is known from a description of it
//! (`Documentation/staging/lzo.rst` of Linux, version 0 of the stream), not from the source of LZO.
//!
//! A stream is a row of instructions. Each copies a piece of what was unpacked before and then 0 to 3 bytes that follow as they
//! are, or it copies a longer run of such bytes. Every read and write is checked, so damaged data ends in an error.

/// What can go wrong while unpacking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The stream ended before its end marker.
    InputOverrun,
    /// The data does not fit the output buffer.
    OutputOverrun,
    /// A match points before the start of the output.
    LookbehindOverrun,
    /// The end marker was found with input left over.
    InputNotConsumed,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Error::InputOverrun => "LZO1X stream ends before its end marker",
            Error::OutputOverrun => "LZO1X data is larger than the output buffer",
            Error::LookbehindOverrun => "LZO1X match points before the start of the output",
            Error::InputNotConsumed => "LZO1X stream has data after its end marker",
        })
    }
}

impl std::error::Error for Error {}

/// How many plain bytes the last instruction ended with: 0 to 3, or this after a long run of them.
/// The meaning of the instructions below 16 depends on it.
const LONG_RUN: usize = 4;

/// The packed bytes that are still to be read.
struct Packed<'a> {
    rest: &'a [u8],
}

impl<'a> Packed<'a> {
    #[inline(always)]
    fn byte(&mut self) -> Result<usize, Error> {
        let (&first, rest) = self.rest.split_first().ok_or(Error::InputOverrun)?;
        self.rest = rest;
        Ok(first as usize)
    }

    #[inline(always)]
    fn pair(&mut self) -> Result<usize, Error> {
        Ok(self.byte()? | self.byte()? << 8)
    }

    /// A length whose low `bits` are in the instruction. If they are all 0 it goes on in the bytes behind: 255 for each zero, and
    /// the first other byte ends it.
    #[inline(always)]
    fn length(&mut self, instruction: usize, bits: u32) -> Result<usize, Error> {
        let most = (1 << bits) - 1;
        let short = instruction & most;
        if short != 0 {
            return Ok(short);
        }
        let zeroes = self.rest.iter().take_while(|&&b| b == 0).count();
        self.rest = &self.rest[zeroes..];
        Ok(most + zeroes * 255 + self.byte()?)
    }
}

/// The unpacked bytes: `to[..at]` are there.
struct Unpacked<'a> {
    to: &'a mut [u8],
    at: usize,
}

const BLOCK: usize = 16;
const HALF: usize = 8;

impl Unpacked<'_> {
    /// The next `N` bytes to fill, if there is room for all of them
    #[inline(always)]
    fn place<const N: usize>(&mut self) -> Option<&mut [u8; N]> {
        self.to[self.at..].first_chunk_mut()
    }

    /// Takes over `count` bytes as they are. Of a run that is cut short or has no room, what there is.
    #[inline(always)]
    fn plain(&mut self, from: &mut Packed, count: usize) -> Result<(), Error> {
        // Most runs are short: a block of fixed size is faster, and what is too much of it gets written over.
        if count <= BLOCK {
            if let (Some(block), Some(place)) = (from.rest.first_chunk::<BLOCK>(), self.place::<BLOCK>()) {
                *place = *block;
                self.at += count;
                from.rest = &from.rest[count..];
                return Ok(());
            }
        }
        let room = self.to.len() - self.at;
        let fits = count.min(from.rest.len()).min(room);
        let (now, later) = from.rest.split_at(fits);
        self.to[self.at..self.at + fits].copy_from_slice(now);
        self.at += fits;
        from.rest = later;
        if fits == count {
            Ok(())
        } else if fits == room {
            Err(Error::OutputOverrun)
        } else {
            Err(Error::InputOverrun)
        }
    }

    /// Repeats `count` bytes that begin `distance` before the end. They may run into the new ones.
    #[inline(always)]
    fn again(&mut self, distance: usize, count: usize) -> Result<(), Error> {
        let start = self.at.checked_sub(distance).ok_or(Error::LookbehindOverrun)?;
        if count <= BLOCK && distance >= BLOCK {
            let block: [u8; BLOCK] = *self.to[start..].first_chunk().ok_or(Error::OutputOverrun)?;
            if let Some(place) = self.place::<BLOCK>() {
                *place = block;
                self.at += count;
                return Ok(());
            }
        } else if count <= HALF && distance >= HALF {
            let block: [u8; HALF] = *self.to[start..].first_chunk().ok_or(Error::OutputOverrun)?;
            if let Some(place) = self.place::<HALF>() {
                *place = block;
                self.at += count;
                return Ok(());
            }
        }
        let fits = count.min(self.to.len() - self.at);
        let end = self.at + fits;
        if distance >= fits {
            self.to.copy_within(start..start + fits, self.at);
        } else if distance == 1 {
            let same = self.to[start];
            self.to[self.at..end].fill(same);
        } else {
            // Whole repetitions, so each round has twice as much to take from
            while self.at < end {
                let step = (self.at - start).min(end - self.at);
                self.to.copy_within(start..start + step, self.at);
                self.at += step;
            }
        }
        self.at = end;
        if fits == count { Ok(()) } else { Err(Error::OutputOverrun) }
    }
}

/// Unpacks `input` into `out` and returns the number of bytes written.
pub fn decompress(input: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let (made, result) = decompress_some(input, out);
    result.map(|()| made)
}

/// As [`decompress`], but also says how many bytes there are before an error.
/// What `out` holds behind them is not defined.
pub fn decompress_some(input: &[u8], out: &mut [u8]) -> (usize, Result<(), Error>) {
    decompress_after(input, out, 0)
}

/// [`decompress_some`] into `out` from `start` on. What is before that was known to whoever packed it.
pub fn decompress_after(input: &[u8], out: &mut [u8], start: usize) -> (usize, Result<(), Error>) {
    let mut to = Unpacked { to: out, at: start };
    let result = unpack(&mut Packed { rest: input }, &mut to);
    (to.at - start, result)
}

fn unpack(from: &mut Packed, to: &mut Unpacked) -> Result<(), Error> {
    let mut plain = 0;
    // Only the first byte can stand for a run of plain bytes by itself.
    if let Some(&first @ 18..) = from.rest.first() {
        from.byte()?;
        let count = first as usize - 17;
        to.plain(from, count)?;
        plain = count.min(LONG_RUN);
    }
    loop {
        let instruction = from.byte()?;
        // The two bits that say how many plain bytes come after the copy
        let tail;
        let (distance, count) = match instruction {
            0..=15 if plain == 0 => {
                let count = 3 + from.length(instruction, 4)?;
                to.plain(from, count)?;
                plain = LONG_RUN;
                continue;
            }
            0..=15 => {
                tail = instruction;
                let near = (from.byte()? << 2) + (instruction >> 2) + 1;
                if plain == LONG_RUN { (near + 2048, 3) } else { (near, 2) }
            }
            16..=31 => {
                let count = 2 + from.length(instruction, 3)?;
                tail = from.pair()?;
                let beyond = ((instruction & 8) << 11) + (tail >> 2);
                if beyond == 0 {
                    // The end marker
                    return if from.rest.is_empty() { Ok(()) } else { Err(Error::InputNotConsumed) };
                }
                (16384 + beyond, count)
            }
            32..=63 => {
                let count = 2 + from.length(instruction, 5)?;
                tail = from.pair()?;
                ((tail >> 2) + 1, count)
            }
            _ => {
                tail = instruction;
                let count = if instruction < 128 { 3 + (instruction >> 5 & 1) } else { 5 + (instruction >> 5 & 3) };
                ((from.byte()? << 3) + (instruction >> 2 & 7) + 1, count)
            }
        };
        to.again(distance, count)?;
        plain = tail & 3;
        to.plain(from, plain)?;
    }
}

/// `rtc_decompress` in `src/xrCore/rt_compressor.cpp`: unpacks LZO1X data and
/// returns how many bytes it has made; the rest of `dst` is filled with
/// zeroes. `*damaged` becomes 1 if the data is damaged.
///
/// # Safety
/// `src` must point to `src_len` readable bytes and `dst` to `dst_len`
/// writable bytes that do not overlap them; `damaged` must be writable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_lzo1x_decompress(
    src: *const u8,
    src_len: u32,
    dst: *mut u8,
    dst_len: u32,
    damaged: *mut u32,
) -> u32 {
    let input = if src.is_null() || src_len == 0 { &[] } else { core::slice::from_raw_parts(src, src_len as usize) };
    let out: &mut [u8] =
        if dst.is_null() || dst_len == 0 { &mut [] } else { core::slice::from_raw_parts_mut(dst, dst_len as usize) };
    let (n, result) = decompress_some(input, out);
    out[n..].fill(0);
    // What lies behind the end marker never mattered
    *damaged = u32::from(!matches!(result, Ok(()) | Err(Error::InputNotConsumed)));
    n as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_stream_is_just_the_end_marker() {
        let mut out = [0u8; 4];
        assert_eq!(decompress(&[0x11, 0, 0], &mut out), Ok(0));
        assert_eq!(decompress(&[0x11, 0, 0, 0], &mut out), Err(Error::InputNotConsumed));
        assert_eq!(decompress(&[], &mut out), Err(Error::InputOverrun));
    }

    #[test]
    fn literal_only_stream() {
        // 17 + 5 literals, then the end marker.
        let mut out = [0u8; 8];
        let n = decompress(&[22, b'h', b'e', b'l', b'l', b'o', 0x11, 0, 0], &mut out).unwrap();
        assert_eq!(&out[..n], b"hello");
        let mut small = [0u8; 4];
        assert_eq!(
            decompress(&[22, b'h', b'e', b'l', b'l', b'o', 0x11, 0, 0], &mut small),
            Err(Error::OutputOverrun)
        );
    }

    #[test]
    fn match_before_start_is_rejected() {
        let mut out = [0u8; 64];
        // 4 literals, then an M2 match reaching further back than 4 bytes.
        assert_eq!(decompress(&[21, 1, 2, 3, 4, 0x40 | 0x1c, 0x10, 0x11, 0, 0], &mut out), Err(Error::LookbehindOverrun));
    }

    #[test]
    fn garbage_input_never_panics() {
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        let mut out = vec![0u8; 4096];
        for round in 0..20_000 {
            let len = 1 + round % 61;
            let data: Vec<u8> = (0..len)
                .map(|_| {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    (s >> 16) as u8
                })
                .collect();
            let _ = decompress(&data, &mut out);
        }
    }
}

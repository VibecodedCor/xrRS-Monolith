//! Reading a packet bit by bit, lowest bit first (`bitwise.c`).

/// `oggpack_buffer`, for reading. The position moves on past the end, where every read fails.
#[derive(Clone, Copy, Debug)]
pub struct Bits<'a> {
    data: &'a [u8],
    byte: usize,
    bit: u32,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Bits { data, byte: 0, bit: 0 }
    }

    /// Up to 32 bits, or -1 if the packet has fewer left. All 32 bits set look the same as that,
    /// as they do in the C, where a `long` has 32 bits on Windows.
    #[inline]
    pub fn look(&self, bits: u32) -> i32 {
        let mask = (1u64 << bits) - 1;
        if let Some(word) = self.data.get(self.byte..).and_then(|rest| rest.first_chunk::<8>()) {
            return ((u64::from_le_bytes(*word) >> self.bit) & mask) as i32;
        }
        self.look_near_end(bits, mask)
    }

    #[cold]
    fn look_near_end(&self, bits: u32, mask: u64) -> i32 {
        if self.byte * 8 + (self.bit + bits) as usize > self.data.len() * 8 {
            return -1;
        }
        let mut word = 0;
        for (i, &b) in self.data[self.byte..].iter().enumerate() {
            word |= (b as u64) << (8 * i);
        }
        ((word >> self.bit) & mask) as i32
    }

    #[inline]
    pub fn skip(&mut self, bits: u32) {
        let bits = bits + self.bit;
        self.byte += (bits / 8) as usize;
        self.bit = bits & 7;
    }

    #[inline]
    pub fn read(&mut self, bits: u32) -> i32 {
        let value = self.look(bits);
        self.skip(bits);
        value
    }

    /// One bit as a yes or no; `None` at the end.
    pub fn flag(&mut self) -> Option<bool> {
        match self.read(1) {
            -1 => None,
            bit => Some(bit != 0),
        }
    }

    /// A number of fewer than 32 bits; `None` at the end.
    pub fn number(&mut self, bits: u32) -> Option<usize> {
        usize::try_from(self.read(bits)).ok()
    }

    /// Size of the packet in bytes.
    pub fn size(&self) -> usize {
        self.data.len()
    }

    /// Bytes begun so far (`oggpack_bytes`).
    pub fn bytes(&self) -> usize {
        self.byte + self.bit.div_ceil(8) as usize
    }
}

/// Bits needed for the number itself (`_ilog`).
pub fn bits_of(v: u32) -> u32 {
    32 - v.leading_zeros()
}

/// Bits needed to count up to `v` things (`ilog2`).
pub fn bits_for(v: u32) -> u32 {
    bits_of(v.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files show this so rarely that oracle/vorbis has no mistake for it.
    #[test]
    fn a_failed_read_moves_on() {
        let mut bits = Bits::new(&[0xFF]);
        assert_eq!((bits.read(12), bits.bytes()), (-1, 2));
        assert_eq!(bits.read(1), -1);
    }
}

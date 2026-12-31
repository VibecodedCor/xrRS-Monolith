//! Numbers of some bits each, the highest bit first. Behind the end there are only zeros.

pub struct Bits<'a> {
    rest: &'a [u8],
    /// The next bits, from the top down
    window: u64,
    count: u32,
    pub is_over: bool,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { rest: data, window: 0, count: 0, is_over: false }
    }

    fn fill(&mut self) {
        while let (true, [byte, rest @ ..]) = (self.count <= 56, self.rest) {
            self.window |= u64::from(*byte) << (56 - self.count);
            self.count += 8;
            self.rest = rest;
        }
    }

    /// The next 32 bits, without taking them
    pub fn peek(&mut self) -> u32 {
        if self.count < 32 {
            self.fill();
        }
        (self.window >> 32) as u32
    }

    /// No more than [`Self::peek`] has shown
    pub fn skip(&mut self, count: u32) {
        self.window <<= count;
        self.is_over |= count > self.count;
        self.count = self.count.saturating_sub(count);
    }

    /// Up to 32 bits
    pub fn take(&mut self, count: u32) -> u32 {
        let bits = (u64::from(self.peek()) >> (32 - count)) as u32;
        self.skip(count);
        bits
    }

    pub fn flag(&mut self) -> bool {
        self.take(1) != 0
    }
}

//! What comes before the pictures of a Theora film: its size, how it is squeezed, and the codes for its numbers.
//! Written from the description of the format (<https://www.theora.org/doc/Theora.pdf>, chapter 6).

use super::bits::Bits;
use super::Fault;

/// Where the numbers of a block belong, in the order in which they come
pub const PLACES: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37,
    44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// What is seen. The engine takes it from the upper left corner of the whole.
    pub width: u32,
    pub height: u32,
    /// In blocks of 8 by 8 pixels
    pub columns: usize,
    pub rows: usize,
    /// Pictures a second: so many in so many seconds
    pub rate: (u32, u32),
    /// Whether the color has half as many columns, and rows, as the brightness
    pub halves: (bool, bool),
}

/// The first header
pub fn info(packet: &[u8]) -> Result<Info, Fault> {
    let bits = &mut header(packet, 0)?;
    let version = (bits.take(8), bits.take(8), bits.take(8));
    if version.0 > 3 || version.0 == 3 && version.1 > 2 {
        return Err(c"it is of a newer kind of Theora");
    }
    let (columns, rows) = (bits.take(16) * 2, bits.take(16) * 2);
    let (width, height, left, bottom) = (bits.take(24), bits.take(24), bits.take(8), bits.take(8));
    let rate = (bits.take(32), bits.take(32));
    if columns == 0 || rows == 0 || width + left > columns * 8 || height + bottom > rows * 8 || rate.0 == 0 || rate.1 == 0 {
        return Err(c"its size or speed makes no sense");
    }
    // Shape of the pixels, kind of colors, data a second, quality, numbers of the pictures: nobody asks for them.
    for size in [24, 24, 8, 24, 6, 5] {
        bits.take(size);
    }
    let format = bits.take(2);
    if format == 1 || bits.take(3) != 0 || bits.is_over {
        return Err(c"its header is damaged");
    }
    Ok(Info { width, height, columns: columns as usize, rows: rows as usize, rate, halves: (format & 1 == 0, format & 2 == 0) })
}

fn header(packet: &[u8], number: u8) -> Result<Bits<'_>, Fault> {
    match packet {
        [kind, b't', b'h', b'e', b'o', b'r', b'a', rest @ ..] if *kind == 0x80 | number => Ok(Bits::new(rest)),
        _ => Err(c"a header is missing"),
    }
}

/// The second header has only remarks, but they have to be whole.
pub fn remarks(packet: &[u8]) -> Result<(), Fault> {
    header(packet, 1)?;
    let mut rest = &packet[7..];
    let mut take = |all: usize| -> Option<u32> {
        let (size, after) = rest.split_first_chunk::<4>()?;
        rest = after;
        let size = u32::from_le_bytes(*size);
        if all == 0 {
            rest = rest.get(size as usize..)?;
        }
        Some(size)
    };
    let whole = take(0).and_then(|_| take(1)).and_then(|count| (0..count).try_for_each(|_| take(0).map(drop)));
    whole.ok_or(c"its remarks are damaged")
}

/// The codes of the 32 tokens
pub struct Codes {
    /// For the next eight bits: a leaf and how many bits it takes, or where to go on
    first: [(u16, u8); 256],
    nodes: Vec<[u16; 2]>,
}

const LEAF: u16 = 0x8000;

impl Codes {
    fn read(bits: &mut Bits) -> Result<Self, Fault> {
        fn node(bits: &mut Bits, nodes: &mut Vec<[u16; 2]>) -> Result<u16, Fault> {
            let is_leaf = bits.flag();
            let token = if is_leaf { bits.take(5) as u16 } else { 0 };
            if bits.is_over || nodes.len() > 254 {
                return Err(c"its codes are damaged");
            }
            if is_leaf {
                return Ok(LEAF | token);
            }
            let at = nodes.len();
            nodes.push([0; 2]);
            nodes[at][0] = node(bits, nodes)?;
            nodes[at][1] = node(bits, nodes)?;
            Ok(at as u16)
        }
        let mut nodes = Vec::new();
        let root = node(bits, &mut nodes)?;
        let first = core::array::from_fn(|code| {
            let (mut at, mut size) = (root, 0);
            while at & LEAF == 0 && size < 8 {
                at = nodes[at as usize][code >> (7 - size) & 1];
                size += 1;
            }
            (at, size)
        });
        Ok(Self { first, nodes })
    }

    pub fn token(&self, bits: &mut Bits) -> u8 {
        let next = bits.peek();
        let (mut at, size) = self.first[(next >> 24) as usize];
        let mut size = u32::from(size);
        while at & LEAF == 0 {
            // A code can be longer than what was looked at.
            let bit = if size < 32 { next >> (31 - size) & 1 } else { break };
            at = self.nodes[at as usize][bit as usize];
            size += 1;
        }
        bits.skip(size);
        while at & LEAF == 0 {
            at = self.nodes[at as usize][usize::from(bits.flag())];
        }
        (at & !LEAF) as u8
    }
}

/// By what the 64 numbers of a block are multiplied, in the order in which they come
pub type Steps = [u16; 64];

/// The third header
pub struct Setup {
    /// How far the edges of blocks are smoothed, for each quality
    pub smoothing: [u8; 64],
    /// For each quality: brightness and two colors, of blocks that need no other picture and of those that do
    pub steps: Vec<[[Steps; 2]; 3]>,
    pub codes: Vec<Codes>,
}

impl Setup {
    pub fn read(packet: &[u8]) -> Result<Self, Fault> {
        let bits = &mut header(packet, 2)?;
        let size = bits.take(3);
        let smoothing = core::array::from_fn(|_| bits.take(size) as u8);
        let mut scales = || {
            let size = bits.take(4) + 1;
            core::array::from_fn::<u32, 64, _>(|_| bits.take(size))
        };
        let (other_scale, first_scale) = (scales(), scales());

        let count = bits.take(9) + 1;
        let bases: Vec<[u8; 64]> = (0..count).map(|_| core::array::from_fn(|_| bits.take(8) as u8)).collect();
        let size = needed(count - 1);
        // For each kind of block: which base there is at which quality
        let mut ranges: [Vec<(usize, usize)>; 6] = Default::default();
        for kind in 0..6 {
            if kind > 0 && !bits.flag() {
                let from = if kind >= 3 && bits.flag() { kind - 3 } else { kind - 1 };
                ranges[kind] = ranges[from].clone();
                continue;
            }
            let mut quality = 0;
            loop {
                let base = bits.take(size) as usize;
                if base >= bases.len() || quality > 63 {
                    return Err(c"its steps are damaged");
                }
                ranges[kind].push((quality, base));
                if quality == 63 {
                    break;
                }
                quality += bits.take(needed(62 - quality as u32)) as usize + 1;
            }
        }

        let mut steps = vec![[[[0; 64]; 2]; 3]; 64];
        for (kind, ranges) in ranges.iter().enumerate() {
            let (needs_other, part) = (kind / 3, kind % 3);
            for (quality, steps) in steps.iter_mut().enumerate() {
                let i = ranges.partition_point(|r| r.0 <= quality).min(ranges.len() - 1);
                let ((from, low), (to, high)) = (ranges[i - 1], ranges[i]);
                let (before, after, size) = ((quality - from) as u32, (to - quality) as u32, (to - from) as u32);
                for (n, step) in steps[part][needs_other].iter_mut().enumerate() {
                    let place = PLACES[n] as usize;
                    let base = (2 * (after * u32::from(bases[low][place]) + before * u32::from(bases[high][place])) + size) / (2 * size);
                    let (scale, least) = if n == 0 { (first_scale[quality], 16) } else { (other_scale[quality], 8) };
                    *step = (scale * base / 100 * 4).clamp(least << needs_other, 4096) as u16;
                }
            }
        }
        let codes = (0..80).map(|_| Codes::read(bits)).collect::<Result<_, _>>()?;
        Ok(Self { smoothing, steps, codes })
    }
}

/// How many bits a number up to `most` has
fn needed(most: u32) -> u32 {
    32 - most.leading_zeros()
}

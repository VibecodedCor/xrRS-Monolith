//! Unpacks the pictures of Theora films. Written from the description of the format
//! (<https://www.theora.org/doc/Theora.pdf>, chapter 7). Rows go from the bottom up, as there.

use super::bits::Bits;
use super::setup::{Info, PLACES, Setup};
use super::transform;

/// Brightness, or one of the two colors, of a whole picture
#[derive(Clone, Debug)]
struct Plane {
    /// In blocks of 8 by 8 pixels
    columns: usize,
    rows: usize,
    first_block: usize,
    first_pixel: usize,
    /// Whether it is smaller than the brightness
    halves: (bool, bool),
}

impl Plane {
    fn width(&self) -> usize {
        self.columns * 8
    }

    fn pixels(&self) -> core::ops::Range<usize> {
        self.first_pixel..self.first_pixel + self.columns * self.rows * 64
    }
}

/// From where a block is taken before its own numbers are added
const NOT_CODED: u8 = 0;
const FROM_LAST: u8 = 1;
const FROM_KEY: u8 = 2;
const FROM_NOTHING: u8 = 3;

#[derive(Clone, Copy, Default)]
struct Block {
    from: u8,
    /// Which of the up to three qualities of the picture it has
    quality: u8,
    /// Where its last number was expected: with little to unpack there are shortcuts, and one of them rounds differently
    last: u8,
    first: i16,
    shift: [i8; 2],
}

/// 16 by 16 pixels: four blocks of brightness, and those of the colors with the ones of brightness below them
struct Square {
    blocks: [u32; 4],
    colors: Vec<(u32, u8)>,
}

/// How a square is made, in the order of the description
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Same,
    New,
    Shifted,
    ShiftedAsLast,
    ShiftedAsBefore,
    Key,
    KeyShifted,
    FourShifts,
}

const WAYS: [[Way; 8]; 7] = {
    use Way::*;
    const A: Way = ShiftedAsLast;
    const B: Way = ShiftedAsBefore;
    [
        [A, B, Shifted, Same, New, Key, KeyShifted, FourShifts],
        [A, B, Same, Shifted, New, Key, KeyShifted, FourShifts],
        [A, Shifted, B, Same, New, Key, KeyShifted, FourShifts],
        [A, Shifted, Same, B, New, Key, KeyShifted, FourShifts],
        [Same, A, B, Shifted, New, Key, KeyShifted, FourShifts],
        [Same, Key, A, B, Shifted, New, KeyShifted, FourShifts],
        [Same, New, Shifted, A, B, Key, KeyShifted, FourShifts],
    ]
};

/// Column and row of the blocks in a group of 4 by 4, in the order in which they come
const PATH: [(usize, usize); 16] =
    [(0, 0), (1, 0), (1, 1), (0, 1), (0, 2), (0, 3), (1, 3), (1, 2), (2, 2), (2, 3), (3, 3), (3, 2), (3, 1), (2, 1), (2, 0), (3, 0)];

pub struct Decoder {
    setup: Setup,
    planes: [Plane; 3],
    /// Blocks in the order in which they come, and where each group and each plane ends there
    order: Vec<u32>,
    group_ends: Vec<u32>,
    plane_ends: [usize; 3],
    squares: Vec<Square>,
    blocks: Vec<Block>,
    numbers: Vec<[i16; 64]>,
    /// Those of this picture, and where each plane ends there
    coded: Vec<u32>,
    coded_ends: [usize; 3],
    frames: [Vec<u8>; 3],
    now: usize,
    last: usize,
    key: usize,
}

impl Decoder {
    pub fn new(info: &Info, setup: Setup) -> Self {
        let (columns, rows) = (info.columns, info.rows);
        let color = (columns >> u32::from(info.halves.0), rows >> u32::from(info.halves.1));
        let mut at = 0;
        let planes = [(columns, rows, (false, false)), (color.0, color.1, info.halves), (color.0, color.1, info.halves)].map(|(columns, rows, halves)| {
            let first = at;
            at += columns * rows;
            Plane { columns, rows, first_block: first, first_pixel: first * 64, halves }
        });
        let count = at;

        let (mut order, mut group_ends, mut plane_ends) = (Vec::with_capacity(count), Vec::new(), [0; 3]);
        for (plane, end) in planes.iter().zip(&mut plane_ends) {
            for y in (0..plane.rows).step_by(4) {
                for x in (0..plane.columns).step_by(4) {
                    let inside = PATH.iter().map(|&(dx, dy)| (x + dx, y + dy)).filter(|&(x, y)| x < plane.columns && y < plane.rows);
                    order.extend(inside.map(|(x, y)| (plane.first_block + y * plane.columns + x) as u32));
                    group_ends.push(order.len() as u32);
                }
            }
            *end = order.len();
        }

        let mut squares = Vec::with_capacity(columns * rows / 4);
        for y in (0..rows / 2).step_by(2) {
            for x in (0..columns / 2).step_by(2) {
                for (x, y) in PATH[..4].iter().map(|&(dx, dy)| (x + dy, y + dx)) {
                    if x >= columns / 2 || y >= rows / 2 {
                        continue;
                    }
                    let four = [(0, 0), (1, 0), (0, 1), (1, 1)];
                    let blocks = four.map(|(dx, dy)| ((y * 2 + dy) * columns + x * 2 + dx) as u32);
                    let mut colors = Vec::with_capacity(2);
                    for plane in &planes[1..] {
                        let (across, up) = (if plane.halves.0 { 1 } else { 2 }, if plane.halves.1 { 1 } else { 2 });
                        for (number, (dx, dy)) in four.into_iter().enumerate().filter(|(_, (dx, dy))| *dx < across && *dy < up) {
                            colors.push(((plane.first_block + (y * up + dy) * plane.columns + x * across + dx) as u32, number as u8));
                        }
                    }
                    squares.push(Square { blocks, colors });
                }
            }
        }
        // Without a first picture the others go on from gray.
        let gray = || vec![0x80; count * 64];
        Self {
            setup,
            planes,
            order,
            group_ends,
            plane_ends,
            squares,
            blocks: vec![Block::default(); count],
            numbers: vec![[0; 64]; count],
            coded: Vec::with_capacity(count),
            coded_ends: [0; 3],
            frames: [gray(), gray(), gray()],
            now: 0,
            last: 0,
            key: 0,
        }
    }

    /// The pixels of a plane from the bottom up, and how many there are in a row
    pub fn picture(&self, plane: usize) -> (&[u8], usize) {
        let plane = &self.planes[plane];
        (&self.frames[self.now][plane.pixels()], plane.width())
    }

    /// Leaves the last picture if the packet has none.
    pub fn unpack(&mut self, packet: &[u8]) {
        let bits = &mut Bits::new(packet);
        if packet.is_empty() || bits.flag() {
            return;
        }
        let is_key = !bits.flag();
        let mut qualities = [bits.take(6) as usize; 3];
        let mut count = 1;
        while count < 3 && bits.flag() {
            qualities[count] = bits.take(6) as usize;
            count += 1;
        }
        if is_key && bits.take(3) != 0 {
            return;
        }

        if is_key {
            self.blocks.fill(Block { from: FROM_NOTHING, ..Block::default() });
            self.coded.clone_from(&self.order);
            self.coded_ends = self.plane_ends;
        } else {
            self.read_which(bits);
            self.read_ways(bits);
        }
        if count > 1 {
            self.read_qualities(bits, count);
        }
        self.read_numbers(bits, &qualities);
        self.add_neighbors();

        self.now = (0..3).find(|&i| i != self.last && i != self.key).unwrap_or(0);
        let mut to = core::mem::take(&mut self.frames[self.now]);
        if self.coded.len() < self.blocks.len() {
            to.copy_from_slice(&self.frames[self.last]);
        }
        for part in 0..3 {
            self.paint(part, qualities[0], &mut to);
            self.smooth(part, self.setup.smoothing[qualities[0]].into(), &mut to);
        }
        self.frames[self.now] = to;
        self.last = self.now;
        if is_key {
            self.key = self.now;
        }
    }

    /// Which blocks are in this picture. The others stay as they are.
    fn read_which(&mut self, bits: &mut Bits) {
        const NONE: u8 = 0;
        const ALL: u8 = 1;
        const SOME: u8 = 2;
        let mut groups = vec![NONE; self.group_ends.len()];
        let mut runs = Runs::new(bits.flag());
        for group in &mut groups {
            *group = if runs.next(bits) { SOME } else { NONE };
        }
        if groups.contains(&NONE) {
            let mut runs = Runs::new(bits.flag());
            for group in groups.iter_mut().filter(|g| **g == NONE) {
                *group = if runs.next(bits) { ALL } else { NONE };
            }
        }
        let mut is_coded = groups.contains(&SOME) && !bits.flag();
        let mut run = 0;
        self.coded.clear();
        let mut at = 0;
        for (&group, &end) in groups.iter().zip(&self.group_ends) {
            for &block in &self.order[at..end as usize] {
                let is_there = match group {
                    SOME => {
                        if run == 0 {
                            run = short_run(bits);
                            is_coded = !is_coded;
                        }
                        run -= 1;
                        is_coded
                    }
                    _ => group == ALL,
                };
                self.blocks[block as usize] = Block { from: if is_there { FROM_LAST } else { NOT_CODED }, ..Block::default() };
                if is_there {
                    self.coded.push(block);
                }
            }
            at = end as usize;
            for (end, &all) in self.coded_ends.iter_mut().zip(&self.plane_ends) {
                if all == at {
                    *end = self.coded.len();
                }
            }
        }
    }

    /// From where the blocks of this picture come, and how far they are shifted
    fn read_ways(&mut self, bits: &mut Bits) {
        let kind = bits.take(3) as usize;
        let mut ways = WAYS[kind.max(1) - 1];
        if kind == 0 {
            // They come in the order of the last list, with the place of each.
            ways = [Way::Same; 8];
            for way in WAYS[6] {
                ways[bits.take(3) as usize] = way;
            }
        }
        let blocks = &mut self.blocks;
        let ways: Vec<Way> = self
            .squares
            .iter()
            .map(|square| {
                if square.blocks.iter().all(|&b| blocks[b as usize].from == NOT_CODED) {
                    Way::Same
                } else if kind == 7 {
                    ways[bits.take(3) as usize]
                } else {
                    let ones = bits.peek().leading_ones().min(7);
                    bits.skip((ones + 1).min(7));
                    ways[ones as usize]
                }
            })
            .collect();

        let is_plain = bits.flag();
        let number = |bits: &mut Bits| {
            let (size, is_negative) = if is_plain {
                (bits.take(5), bits.flag())
            } else {
                match bits.take(3) {
                    0 => return 0,
                    1 => return 1,
                    2 => return -1,
                    n @ (3 | 4) => (n - 1, bits.flag()),
                    n => ((1 << (n - 3)) + bits.take(n - 3), bits.flag()),
                }
            };
            if is_negative { -(size as i8) } else { size as i8 }
        };
        let shift = |bits: &mut Bits| [number(bits), number(bits)];
        let (mut last, mut before) = ([0i8; 2], [0i8; 2]);
        for (square, way) in self.squares.iter().zip(ways) {
            let from = match way {
                Way::New => FROM_NOTHING,
                Way::Key | Way::KeyShifted => FROM_KEY,
                _ => FROM_LAST,
            };
            let mut put = |block: u32, shift| {
                let block = &mut blocks[block as usize];
                if block.from != NOT_CODED {
                    (block.from, block.shift) = (from, shift);
                    true
                } else {
                    false
                }
            };
            if way == Way::FourShifts {
                let mut four = [[0i8; 2]; 4];
                let mut newest = None;
                for (to, &block) in four.iter_mut().zip(&square.blocks) {
                    if put(block, [0; 2]) {
                        *to = shift(bits);
                        put(block, *to);
                        newest = Some(*to);
                    }
                }
                if let Some(newest) = newest {
                    (before, last) = (last, newest);
                }
                let halves = self.planes[1].halves;
                for &(block, number) in &square.colors {
                    let n = number as usize;
                    let sum = |of: &[usize]| {
                        core::array::from_fn(|i| {
                            let sum: i32 = of.iter().map(|&n| i32::from(four[n][i])).sum();
                            let half = of.len() as i32 / 2;
                            ((sum.abs() + half) / of.len() as i32 * sum.signum()) as i8
                        })
                    };
                    let shift = match halves {
                        (true, true) => sum(&[0, 1, 2, 3]),
                        (true, false) => sum(&[n, n + 1]),
                        _ => four[n],
                    };
                    put(block, shift);
                }
                continue;
            }
            // Where nothing is coded nothing was read either: such a square is `Same`.
            let shift = match way {
                Way::Shifted => {
                    before = last;
                    last = shift(bits);
                    last
                }
                Way::ShiftedAsLast => last,
                Way::ShiftedAsBefore => {
                    (last, before) = (before, last);
                    last
                }
                Way::KeyShifted => shift(bits),
                _ => [0; 2],
            };
            for block in square.blocks.into_iter().chain(square.colors.iter().map(|c| c.0)) {
                put(block, shift);
            }
        }
    }

    fn read_qualities(&mut self, bits: &mut Bits, count: usize) {
        if self.coded.is_empty() {
            return;
        }
        for pass in 0..count as u8 - 1 {
            let mut runs = None;
            for &block in &self.coded {
                let block = &mut self.blocks[block as usize];
                if block.quality == pass {
                    let runs = runs.get_or_insert_with(|| Runs::new(bits.flag()));
                    block.quality += u8::from(runs.next(bits));
                }
            }
        }
    }

    fn read_numbers(&mut self, bits: &mut Bits, qualities: &[usize; 3]) {
        for &block in &self.coded {
            self.numbers[block as usize].fill(0);
        }
        // The blocks that go on. One that has skipped some numbers waits until its turn comes again.
        let mut open: [Vec<(u32, u8)>; 3] = Default::default();
        let mut from = 0;
        for (open, &end) in open.iter_mut().zip(&self.coded_ends) {
            *open = self.coded[from..end].iter().map(|&b| (b, 0)).collect();
            from = end;
        }
        let mut chosen = [0; 2];
        let mut ending = 0usize; // so many blocks more have nothing left
        for n in 0..64u8 {
            if n < 2 {
                chosen = [bits.take(4) as usize, bits.take(4) as usize];
            }
            let group = 16 * match n {
                0 => 0,
                1..=5 => 1,
                6..=14 => 2,
                15..=27 => 3,
                _ => 4,
            };
            for (part, open) in open.iter_mut().enumerate() {
                let codes = &self.setup.codes[group + chosen[usize::from(part > 0)]];
                open.retain_mut(|(block, next)| {
                    if *next != n {
                        return true;
                    }
                    let about = &mut self.blocks[*block as usize];
                    about.last = n;
                    if ending > 0 {
                        ending -= 1;
                        return false;
                    }
                    let token = codes.token(bits);
                    if token < 7 {
                        ending = match token {
                            0..=2 => token as usize,
                            3..=5 => (1 << (token - 1)) - 1 + bits.take(u32::from(token) - 1) as usize,
                            // None means all that are left.
                            _ => (bits.take(12) as usize).wrapping_sub(1),
                        };
                        return false;
                    }
                    let (skipped, number) = number(token, bits);
                    let at = n as usize + skipped;
                    if at < 64 && number != 0 {
                        let steps = &self.setup.steps[qualities[about.quality as usize]][part][usize::from(about.from != FROM_NOTHING)];
                        if at == 0 {
                            about.first = number as i16;
                        } else {
                            self.numbers[*block as usize][PLACES[at] as usize] = (number * i32::from(steps[at])) as i16;
                        }
                    }
                    *next = (at + 1) as u8;
                    at < 63
                });
            }
        }
    }

    /// The first number of a block is only the difference to what its neighbors make likely.
    fn add_neighbors(&mut self) {
        for plane in &self.planes {
            let mut newest = [0i32; 4];
            for y in 0..plane.rows {
                for x in 0..plane.columns {
                    let at = plane.first_block + y * plane.columns + x;
                    let from = self.blocks[at].from;
                    if from == NOT_CODED {
                        continue;
                    }
                    let near = |is_there: bool, back: usize| {
                        let block = if is_there { self.blocks[at - back] } else { return None };
                        (block.from == from).then_some(i32::from(block.first))
                    };
                    let left = near(x > 0, 1);
                    let below_left = near(x > 0 && y > 0, plane.columns + 1);
                    let below = near(y > 0, plane.columns);
                    let below_right = near(x + 1 < plane.columns && y > 0, plane.columns.wrapping_sub(1));
                    let likely = match (left, below_left, below, below_right) {
                        (None, None, None, None) => newest[from as usize],
                        (Some(l), _, None, None) => l,
                        (None, Some(bl), None, None) => bl,
                        (None, _, Some(b), None) | (None, None, Some(b), Some(_)) => b,
                        (Some(l), None, Some(b), None) => (l + b) / 2,
                        (None, None, None, Some(br)) => br,
                        (Some(l), _, None, Some(br)) | (Some(l), None, Some(_), Some(br)) => (75 * l + 53 * br) / 128,
                        (None, Some(bl), None, Some(br)) => (bl + br) / 2,
                        (None, Some(bl), Some(b), Some(br)) => (3 * (bl + br) + 10 * b) / 16,
                        (Some(l), Some(bl), Some(b), _) => {
                            let likely = (29 * (l + b) - 26 * bl) / 32;
                            [b, l, bl].into_iter().find(|n| (likely - n).abs() > 128).unwrap_or(likely)
                        }
                    };
                    let first = &mut self.blocks[at].first;
                    *first = (i32::from(*first) + likely) as i16;
                    newest[from as usize] = i32::from(*first);
                }
            }
        }
    }

    fn paint(&self, part: usize, quality: usize, to: &mut [u8]) {
        let plane = &self.planes[part];
        let (width, height) = (plane.width(), plane.rows * 8);
        let to = &mut to[plane.pixels()];
        let last = &self.frames[self.last][plane.pixels()];
        // On a key picture this may be the one that is painted, but then nobody asks for it.
        let key = self.frames[self.key].get(plane.pixels()).unwrap_or(&[]);
        let begin = if part == 0 { 0 } else { self.coded_ends[part - 1] };
        for &number in &self.coded[begin..self.coded_ends[part]] {
            let block = &self.blocks[number as usize];
            let steps = &self.setup.steps[quality][part][usize::from(block.from != FROM_NOTHING)];
            let first = i32::from(block.first) * i32::from(steps[0]);
            let numbers = &self.numbers[number as usize];
            let change = if block.last < 2 {
                [((first + 15) >> 5) as i16; 64]
            } else {
                let mut numbers = *numbers;
                numbers[0] = first as i16;
                transform::back(&numbers, if block.last < 3 { 2 } else if block.last < 10 { 4 } else { 8 })
            };

            let at = number as usize - plane.first_block;
            let (x, y) = (at % plane.columns * 8, at / plane.columns * 8);
            let mut before = [[128u8; 8]; 8];
            if block.from != FROM_NOTHING {
                let frame = if block.from == FROM_KEY { key } else { last };
                let (dx, dy) = (steps_of(block.shift[0], plane.halves.0), steps_of(block.shift[1], plane.halves.1));
                before = fetch(frame, width, height, x as i32 + dx.0, y as i32 + dy.0);
                if dx.0 != dx.1 || dy.0 != dy.1 {
                    let other = fetch(frame, width, height, x as i32 + dx.1, y as i32 + dy.1);
                    for (a, b) in before.as_flattened_mut().iter_mut().zip(other.as_flattened()) {
                        *a = ((u16::from(*a) + u16::from(*b)) >> 1) as u8;
                    }
                }
            }
            for (row, (before, change)) in before.iter().zip(change.as_chunks::<8>().0).enumerate() {
                let start = (y + row) * width + x;
                for (to, (&before, &change)) in to[start..start + 8].iter_mut().zip(before.iter().zip(change)) {
                    *to = (i32::from(before) + i32::from(change)).clamp(0, 255) as u8;
                }
            }
        }
    }

    /// Smooths the edges of the blocks of this picture.
    fn smooth(&self, part: usize, limit: i32, to: &mut [u8]) {
        if limit == 0 {
            return;
        }
        let plane = &self.planes[part];
        let width = plane.width();
        let to = &mut to[plane.pixels()];
        let blocks = &self.blocks[plane.first_block..];
        for y in 0..plane.rows {
            for x in 0..plane.columns {
                let at = y * plane.columns + x;
                if blocks[at].from == NOT_CODED {
                    continue;
                }
                let pixel = y * 8 * width + x * 8;
                if x > 0 {
                    smooth_edge(to, pixel, 1, width, limit);
                }
                if y > 0 {
                    smooth_edge(to, pixel, width, 1, limit);
                }
                // Of those on the other sides, that are not coded, nobody else thinks.
                if x + 1 < plane.columns && blocks[at + 1].from == NOT_CODED {
                    smooth_edge(to, pixel + 8, 1, width, limit);
                }
                if y + 1 < plane.rows && blocks[at + plane.columns].from == NOT_CODED {
                    smooth_edge(to, pixel + 8 * width, width, 1, limit);
                }
            }
        }
    }
}

/// Runs of yes and no, taking turns
struct Runs {
    is_set: bool,
    left: u32,
    was_longest: bool,
    is_first: bool,
}

impl Runs {
    fn new(is_set: bool) -> Self {
        Self { is_set, left: 0, was_longest: false, is_first: true }
    }

    fn next(&mut self, bits: &mut Bits) -> bool {
        if self.left == 0 {
            if !self.is_first {
                // After the longest one it is said again.
                self.is_set = if self.was_longest { bits.flag() } else { !self.is_set };
            }
            self.is_first = false;
            self.left = long_run(bits);
            self.was_longest = self.left == 4129;
        }
        self.left -= 1;
        self.is_set
    }
}

fn long_run(bits: &mut Bits) -> u32 {
    let ones = bits.peek().leading_ones().min(6);
    bits.skip((ones + 1).min(6));
    let (least, size) = [(1, 0), (2, 1), (4, 1), (6, 2), (10, 3), (18, 4), (34, 12)][ones as usize];
    least + bits.take(size)
}

fn short_run(bits: &mut Bits) -> u32 {
    let ones = bits.peek().leading_ones().min(5);
    bits.skip((ones + 1).min(5));
    let (least, size) = [(1, 1), (3, 1), (5, 1), (7, 2), (11, 2), (15, 4)][ones as usize];
    least + bits.take(size)
}

/// How many numbers are 0 before the next one, and that one. If it is 0 too, there is only the run.
fn number(token: u8, bits: &mut Bits) -> (usize, i32) {
    let sign = |size: i32, bits: &mut Bits| if bits.flag() { -size } else { size };
    match token {
        7 => (bits.take(3) as usize, 0),
        8 => (bits.take(6) as usize, 0),
        9 => (0, 1),
        10 => (0, -1),
        11 => (0, 2),
        12 => (0, -2),
        13..=16 => (0, sign(i32::from(token) - 10, bits)),
        17..=22 => {
            let (least, more) = [(7, 1), (9, 2), (13, 3), (21, 4), (37, 5), (69, 9)][token as usize - 17];
            let one = sign(1, bits);
            (0, one * (least + bits.take(more) as i32))
        }
        23..=27 => (token as usize - 22, sign(1, bits)),
        28 => {
            let one = sign(1, bits);
            (6 + bits.take(2) as usize, one)
        }
        29 => {
            let one = sign(1, bits);
            (10 + bits.take(3) as usize, one)
        }
        30 => {
            let one = sign(1, bits);
            (1, one * (2 + bits.take(1) as i32))
        }
        _ => {
            let one = sign(1, bits);
            let size = 2 + bits.take(1) as i32;
            (2 + bits.take(1) as usize, one * size)
        }
    }
}

/// A shift in halves or quarters of a pixel lies between these two whole ones.
fn steps_of(shift: i8, is_half: bool) -> (i32, i32) {
    let shift = i32::from(shift);
    let parts = if is_half { 4 } else { 2 };
    (shift / parts, (shift.abs() + parts - 1) / parts * shift.signum())
}

/// 8 by 8 pixels. Outside of the picture its edge goes on.
#[inline]
fn fetch(frame: &[u8], width: usize, height: usize, x: i32, y: i32) -> [[u8; 8]; 8] {
    let is_inside = x >= 0 && y >= 0 && x as usize + 8 <= width && y as usize + 8 <= height;
    core::array::from_fn(|dy| {
        if is_inside {
            let start = (y as usize + dy) * width + x as usize;
            *frame[start..].first_chunk().unwrap_or(&[0; 8])
        } else {
            let row = (y + dy as i32).clamp(0, height as i32 - 1) as usize * width;
            core::array::from_fn(|dx| frame[row + (x + dx as i32).clamp(0, width as i32 - 1) as usize])
        }
    })
}

/// `across` leads over the edge, `along` to the next of its eight pixels.
#[inline(always)]
fn smooth_edge(to: &mut [u8], first: usize, across: usize, along: usize, limit: i32) {
    for i in 0..8 {
        let at = first + i * along;
        let [a, b, c, d] = [at - 2 * across, at - across, at, at + across].map(|at| i32::from(to[at]));
        let step = (a - 3 * b + 3 * c - d + 4) >> 3;
        // Small steps are smoothed away, large ones are part of the picture.
        let change = (if step.abs() < limit { step.abs() } else { (2 * limit - step.abs()).max(0) }) * step.signum();
        to[at - across] = (b + change).clamp(0, 255) as u8;
        to[at] = (c - change).clamp(0, 255) as u8;
    }
}

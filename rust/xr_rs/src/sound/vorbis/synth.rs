//! From packets to samples (`synthesis.c`, the inverse of `mapping0.c`, the decoding of `block.c`).

use super::bits::{bits_for, Bits};
use super::book::Book;
use super::floor::Fit;
use super::mdct::Mdct;
use super::ogg::Packet;
use super::setup::{Info, Setup};
use core::arch::x86_64::*;
use std::sync::OnceLock;

/// The slopes of the windows for blocks of 64 to 8192 samples, one after the other (`window.c`),
/// and then [`DECIBELS`].
static TABLES: [f32; 8128 + 288] = {
    let bytes = include_bytes!("tables.bin").as_chunks::<4>().0;
    let mut numbers = [0.0; 8128 + 288];
    let mut i = 0;
    while i < numbers.len() {
        numbers[i] = f32::from_le_bytes(bytes[i]);
        i += 1;
    }
    numbers
};

/// `FLOOR1_fromdB_LOOKUP`: from -140 to 0 decibels.
pub static DECIBELS: [f32; 256] = {
    let mut table = [0.0; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = TABLES[TABLES.len() - 256 + i];
        i += 1;
    }
    table
};

/// The rising half of the window for a block of `n` samples.
fn window(n: usize) -> &'static [f32] {
    static WINDOWS: [f32; TABLES.len()] = TABLES;
    &WINDOWS[n / 2 - 32..][..n / 2]
}

/// The transform for a block of `n` samples. The same for all sounds, so it is made once.
fn transform(n: usize) -> &'static Mdct {
    static ALL: [OnceLock<Mdct>; 8] = [const { OnceLock::new() }; 8];
    ALL[n.ilog2() as usize - 6].get_or_init(|| Mdct::new(n))
}

/// What a packet of sound begins with.
#[derive(Clone, Copy, Debug)]
struct Head {
    mode: usize,
    long: bool,
}

impl Setup {
    /// `None` if this is no packet of sound. There can be fewer modes than numbers for them, which
    /// the C does not notice; that counts as damaged here.
    fn head(&self, bits: &mut Bits, mode_bits: u32) -> Option<Head> {
        if bits.read(1) != 0 {
            return None;
        }
        let mode = bits.number(mode_bits)?;
        Some(Head { mode, long: self.modes.get(mode)?.long })
    }

    /// `vorbis_packet_blocksize`
    pub fn block_size(&self, info: &Info, packet: &[u8]) -> Option<i32> {
        let head = self.head(&mut Bits::new(packet), self.modes.len().ilog2())?;
        Some(info.blocks[head.long as usize] as i32)
    }
}

/// `vorbis_dsp_state` and `vorbis_block`
#[derive(Debug)]
pub struct Synth {
    blocks: [usize; 2],
    transforms: [&'static Mdct; 2],
    books: Vec<Book>,
    /// One block for each channel.
    block: Vec<Vec<f32>>,
    /// Two halves of a long block for each channel, used in turn.
    pcm: Vec<Vec<f32>>,
    second_half: bool,
    long: bool,
    /// What is ready for the caller. `from` is -1 before the first block, but see [`Synth::join`].
    from: i32,
    to: i32,
    granule: i64,
    sequence: i64,
    samples: i64,
    /// Kept only to save allocations.
    guides: Vec<usize>,
    fits: Vec<Option<Fit>>,
}

impl Synth {
    /// `vorbis_synthesis_init`. `None` if a codebook makes no sense.
    pub fn new(info: &Info, setup: &Setup) -> Option<Synth> {
        let books = setup.plans.iter().map(Book::new).collect::<Option<Vec<_>>>()?;
        let empty = vec![vec![0.0; info.blocks[1]]; info.channels];
        let mut synth = Synth {
            blocks: info.blocks,
            transforms: info.blocks.map(transform),
            books,
            block: empty.clone(),
            pcm: empty,
            second_half: true,
            long: false,
            from: -1,
            to: 0,
            granule: -1,
            sequence: -1,
            samples: -1,
            guides: Vec::new(),
            fits: Vec::new(),
        };
        synth.restart();
        Some(synth)
    }

    /// `vorbis_synthesis_restart`
    pub fn restart(&mut self) {
        self.second_half = true;
        self.from = -1;
        self.to = self.blocks[1] as i32 / 2;
        self.granule = -1;
        self.sequence = -1;
        self.samples = -1;
    }

    /// `vorbis_synthesis` and `vorbis_synthesis_blockin`, or with `skip` the same without samples
    /// (`vorbis_synthesis_trackonly`). False if this is no packet of sound.
    pub fn add(&mut self, setup: &Setup, packet: &Packet, data: &[u8], skip: bool) -> bool {
        let mut bits = Bits::new(data);
        let Some(head) = setup.head(&mut bits, bits_for(setup.modes.len() as u32)) else { return false };
        if head.long {
            // Whether the blocks before and after are long. The one before is known.
            bits.skip(1);
            if bits.read(1) == -1 {
                return false;
            }
        }
        if !skip {
            self.decode(setup, head, &mut bits);
        }
        self.join(head.long, packet, skip);
        true
    }

    /// `mapping0_inverse`
    fn decode(&mut self, setup: &Setup, head: Head, bits: &mut Bits) {
        let mapping = &setup.mappings[setup.modes[head.mode].mapping];
        let half = self.blocks[head.long as usize] / 2;

        self.fits.clear();
        for (&group, block) in mapping.group_of.iter().zip(&mut self.block) {
            self.fits.push(setup.floors[mapping.groups[group].0].heights(bits, &self.books));
            block[..half].fill(0.0);
        }
        // A channel stored as a difference is there if the other one is
        let mut heard = [false; 256];
        for (heard, fit) in heard.iter_mut().zip(&self.fits) {
            *heard = fit.is_some();
        }
        for &(whole, angle) in &mapping.pairs {
            let either = heard[whole] || heard[angle];
            heard[whole] = either;
            heard[angle] = either;
        }

        let mut list = [(0, false); 256];
        for (group, &(_, residue)) in mapping.groups.iter().enumerate() {
            let mut count = 0;
            for (channel, _) in mapping.group_of.iter().enumerate().filter(|g| *g.1 == group) {
                list[count] = (channel, heard[channel]);
                count += 1;
            }
            setup.residues[residue].add(bits, &self.books, half, &list[..count], &mut self.block, &mut self.guides);
        }

        for &(whole, angle) in mapping.pairs.iter().rev() {
            if let Ok([whole, angle]) = self.block.get_disjoint_mut([whole, angle]) {
                for (m, a) in whole[..half].iter_mut().zip(&mut angle[..half]) {
                    let (mag, ang) = (*m, *a);
                    // The C has a branch for each of the four signs.
                    let other = if (mag > 0.0) == (ang > 0.0) { mag - ang } else { mag + ang };
                    (*m, *a) = if ang > 0.0 { (mag, other) } else { (other, mag) };
                }
            }
        }

        let transform = self.transforms[head.long as usize];
        for ((&group, block), fit) in mapping.group_of.iter().zip(&mut self.block).zip(&self.fits) {
            setup.floors[mapping.groups[group].0].apply(fit.as_ref(), &mut block[..half]);
            transform.backward(block);
        }
    }

    /// `vorbis_synthesis_blockin`: lays the block over the end of the one before.
    ///
    /// Kept from the C: if blocks are skipped at the start of a sound that is cut there, `from` goes up
    /// before there is a first block. What is then "ready" is whatever is in the buffer, and the
    /// next block is refused.
    fn join(&mut self, long: bool, packet: &Packet, skip: bool) {
        if self.to > self.from && self.from != -1 {
            return;
        }
        let before = std::mem::replace(&mut self.long, long);
        if self.sequence == -1 || self.sequence + 1 != packet.number {
            self.granule = -1;
            self.samples = -1;
        }
        self.sequence = packet.number;
        let quarter = |long: bool| self.blocks[long as usize] as i64 / 4;
        let new = quarter(before) + quarter(long);

        if !skip {
            let half = self.blocks[long as usize] / 2;
            let (n0, n1) = (self.blocks[0] / 2, self.blocks[1] / 2);
            let edge = (n1 - n0) / 2;
            for (pcm, block) in self.pcm.iter_mut().zip(&self.block) {
                let (first, second) = pcm.split_at_mut(n1);
                let (this, last) = if self.second_half { (second, first) } else { (first, second) };
                match (before, long) {
                    (true, true) => overlap(last, block, window(2 * n1)),
                    (true, false) => overlap(&mut last[edge..], block, window(2 * n0)),
                    (false, true) => {
                        overlap(last, &block[edge..], window(2 * n0));
                        last[n0..edge + n0].copy_from_slice(&block[edge + n0..][..edge]);
                    }
                    (false, false) => overlap(last, block, window(2 * n0)),
                }
                this[..half].copy_from_slice(&block[half..][..half]);
            }
            let (this, last) = if self.second_half { (n1 as i32, 0) } else { (0, n1 as i32) };
            self.second_half = !self.second_half;
            (self.from, self.to) = if self.from == -1 { (this, this) } else { (last, last + new as i32) };
        }

        // Where the sound is, to leave out what the last packet has too much
        self.samples = if self.samples == -1 { 0 } else { self.samples + new };
        if self.granule == -1 {
            if packet.granule != -1 {
                self.granule = packet.granule;
                if self.samples > self.granule {
                    let extra = (self.samples - self.granule) as i32;
                    if packet.ends {
                        self.to = self.to.wrapping_sub(extra);
                    } else {
                        self.from = self.from.wrapping_add(extra).min(self.to);
                    }
                }
            }
        } else {
            self.granule += new;
            if packet.granule != -1 && self.granule != packet.granule {
                if self.granule > packet.granule && packet.ends {
                    self.to = self.to.wrapping_sub((self.granule - packet.granule) as i32);
                }
                self.granule = packet.granule;
            }
        }
    }

    /// `vorbis_synthesis_pcmout`: how many samples are ready.
    pub fn ready(&self) -> i32 {
        if self.from > -1 && self.from < self.to {
            self.to - self.from
        } else {
            0
        }
    }

    /// `vorbis_synthesis_read`
    pub fn skip(&mut self, samples: i32) {
        self.from += samples;
    }

    /// Writes the next samples of all channels in turn, as 16-bit numbers.
    pub fn write(&self, samples: usize, out: &mut [u8]) {
        let from = self.from as usize;
        let count = self.pcm.len();
        let out = out.as_chunks_mut::<2>().0;
        if let [left, right] = &self.pcm[..] {
            let (left, right) = (left[from..][..samples].as_chunks::<8>(), right[from..][..samples].as_chunks::<8>());
            let (out, rest) = out.as_chunks_mut::<16>();
            for (out, (l, r)) in out.iter_mut().zip(left.0.iter().zip(right.0)) {
                let (l, r) = (round_8(l), round_8(r));
                // SAFETY: 32 bytes, two halves of 16.
                unsafe {
                    let to = out.as_mut_ptr().cast::<__m128i>();
                    _mm_storeu_si128(to, _mm_unpacklo_epi16(l, r));
                    _mm_storeu_si128(to.add(1), _mm_unpackhi_epi16(l, r));
                }
            }
            for (out, (&l, &r)) in rest.as_chunks_mut::<2>().0.iter_mut().zip(left.1.iter().zip(right.1)) {
                *out = [round(l).to_le_bytes(), round(r).to_le_bytes()];
            }
            return;
        }
        if let [only] = &self.pcm[..] {
            let (from, last) = only[from..][..samples].as_chunks::<8>();
            let (out, rest) = out.as_chunks_mut::<8>();
            for (out, v) in out.iter_mut().zip(from) {
                // SAFETY: 16 bytes.
                unsafe { _mm_storeu_si128(out.as_mut_ptr().cast(), round_8(v)) }
            }
            for (out, &v) in rest.iter_mut().zip(last) {
                *out = round(v).to_le_bytes();
            }
            return;
        }
        for (channel, pcm) in self.pcm.iter().enumerate() {
            for (out, &v) in out[channel..].iter_mut().step_by(count).zip(&pcm[from..][..samples]) {
                *out = round(v).to_le_bytes();
            }
        }
    }
}

/// Fades the old samples out and the new ones in.
fn overlap(pcm: &mut [f32], block: &[f32], window: &[f32]) {
    let n = window.len();
    for (((a, &b), &up), &down) in pcm[..n].iter_mut().zip(&block[..n]).zip(window).zip(window.iter().rev()) {
        *a = *a * down + b * up;
    }
}

/// To the nearest number, or the even one of two (`vorbis_ftoi`). What does not fit in 32 bits comes
/// out as the smallest number, even if it is large: that is what the processor does in the C.
fn round(v: f32) -> i16 {
    // SAFETY: every x64 processor has SSE.
    let v = unsafe { _mm_cvtss_si32(_mm_set_ss(v * 32768.0)) };
    v.clamp(-32768, 32767) as i16
}

/// [`round`] for eight
#[inline(always)]
fn round_8(v: &[f32; 8]) -> __m128i {
    // SAFETY: every x64 processor has SSE2, and there are eight numbers.
    unsafe {
        let four = |v: *const f32| _mm_cvtps_epi32(_mm_mul_ps(_mm_loadu_ps(v), _mm_set1_ps(32768.0)));
        _mm_packs_epi32(four(v.as_ptr()), four(v.as_ptr().add(4)))
    }
}

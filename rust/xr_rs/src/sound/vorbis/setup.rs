//! The three packets at the start of a stream (`info.c`, and the reading of `mapping0.c`).

use super::bits::{bits_for, Bits};
use super::book::Plan;
use super::floor::Floor;
use super::residue::Residue;
use super::{Fault, Odd};

/// `vorbis_info`
#[derive(Clone, Copy, Debug)]
pub struct Info {
    pub channels: usize,
    pub rate: i32,
    /// Size of the short and the long blocks. They can be the same.
    pub blocks: [usize; 2],
}

/// `vorbis_comment`, as far as the engine looks at it.
#[derive(Clone, Debug, Default)]
pub struct Comments {
    pub count: usize,
    pub first: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub struct Mode {
    pub long: bool,
    pub mapping: usize,
}

/// `vorbis_info_mapping0`: how the channels are put together.
#[derive(Debug)]
pub struct Mapping {
    /// Pairs of channels of which one is stored as the difference.
    pub pairs: Vec<(usize, usize)>,
    /// The group of each channel.
    pub group_of: Vec<usize>,
    /// The floor and the residue of each group.
    pub groups: Vec<(usize, usize)>,
}

/// `codec_setup_info`
#[derive(Debug)]
pub struct Setup {
    pub plans: Vec<Plan>,
    pub floors: Vec<Floor>,
    pub residues: Vec<Residue>,
    pub mappings: Vec<Mapping>,
    pub modes: Vec<Mode>,
}

/// The kind of a header packet, if it is one.
pub fn header<'a>(packet: &'a [u8]) -> Option<(u8, Bits<'a>)> {
    match packet {
        [kind, b'v', b'o', b'r', b'b', b'i', b's', ..] => {
            let mut bits = Bits::new(packet);
            bits.skip(56);
            Some((*kind, bits))
        }
        _ => None,
    }
}

impl Info {
    /// `_vorbis_unpack_info`
    pub fn read(bits: &mut Bits) -> Option<Info> {
        let version = bits.read(32);
        let channels = bits.number(8)?;
        let rate = bits.read(32);
        bits.skip(96); // bit rates
        let blocks = [1 << bits.number(4)?, 1 << bits.number(4)?];
        let good = version == 0 && rate >= 1 && channels >= 1 && blocks[0] >= 64 && blocks[1] >= blocks[0] && blocks[1] <= 8192;
        (good && bits.flag()?).then_some(Info { channels, rate, blocks })
    }
}

impl Comments {
    /// `_vorbis_unpack_comment`
    pub fn read(bits: &mut Bits) -> Option<Comments> {
        let vendor = usize::try_from(bits.read(32)).ok()?;
        if vendor as i64 > bits.size() as i64 - 8 {
            return None;
        }
        for _ in 0..vendor {
            bits.skip(8);
        }
        let count = usize::try_from(bits.read(32)).ok()?;
        if count as i64 > (bits.size() as i64 - bits.bytes() as i64) >> 2 {
            return None;
        }
        let mut comments = Comments { count, first: Vec::new() };
        for i in 0..count {
            let size = usize::try_from(bits.read(32)).ok()?;
            if size as i64 > bits.size() as i64 - bits.bytes() as i64 {
                return None;
            }
            for _ in 0..size {
                let c = bits.read(8);
                if i == 0 {
                    comments.first.push(c as u8);
                }
            }
        }
        bits.flag()?.then_some(comments)
    }
}

impl Mapping {
    /// `mapping0_unpack`
    fn read(bits: &mut Bits, channels: usize, floors: usize, residues: usize) -> Option<Mapping> {
        let count = if bits.flag()? { bits.number(4)? + 1 } else { 1 };
        let mut pairs = Vec::new();
        if bits.flag()? {
            for _ in 0..bits.number(8)? + 1 {
                let size = bits_for(channels as u32);
                let (whole, angle) = (bits.number(size)?, bits.number(size)?);
                if whole == angle || whole >= channels || angle >= channels {
                    return None;
                }
                pairs.push((whole, angle));
            }
        }
        if bits.read(2) != 0 {
            return None;
        }
        let mut group_of = vec![0; channels];
        if count > 1 {
            for group in &mut group_of {
                *group = bits.number(4)?;
                if *group >= count {
                    return None;
                }
            }
        }
        let mut groups = Vec::new();
        for _ in 0..count {
            bits.skip(8);
            let floor = bits.number(8)?;
            if floor >= floors {
                return None;
            }
            let residue = bits.number(8)?;
            if residue >= residues {
                return None;
            }
            groups.push((floor, residue));
        }
        Some(Mapping { pairs, group_of, groups })
    }
}

impl Setup {
    /// `_vorbis_unpack_books`
    pub fn read(bits: &mut Bits, info: &Info) -> Result<Setup, Fault> {
        fn number(bits: &mut Bits, size: u32) -> Result<usize, Fault> {
            bits.number(size).ok_or(Fault::Bad)
        }
        let plans = (0..number(bits, 8)? + 1).map(|_| Plan::read(bits)).collect::<Result<Vec<_>, _>>()?;
        for _ in 0..number(bits, 6)? + 1 {
            if bits.read(16) != 0 {
                return Err(Fault::Bad);
            }
        }
        let mut floors = Vec::new();
        for _ in 0..number(bits, 6)? + 1 {
            match bits.read(16) {
                0 => return Err(Fault::Unknown(Odd::Floor0)),
                1 => floors.push(Floor::read(bits, plans.len())?),
                _ => return Err(Fault::Bad),
            }
        }
        let mut residues = Vec::new();
        for _ in 0..number(bits, 6)? + 1 {
            let kind = number(bits, 16)?;
            if kind > 2 {
                return Err(Fault::Bad);
            }
            residues.push(Residue::read(kind, bits, &plans)?);
        }
        let mut mappings = Vec::new();
        for _ in 0..number(bits, 6)? + 1 {
            if bits.read(16) != 0 {
                return Err(Fault::Bad);
            }
            mappings.push(Mapping::read(bits, info.channels, floors.len(), residues.len()).ok_or(Fault::Bad)?);
        }
        let mut modes = Vec::new();
        for _ in 0..number(bits, 6)? + 1 {
            let long = bits.read(1) != 0;
            let kinds = (bits.read(16), bits.read(16));
            let mapping = number(bits, 8)?;
            if kinds.0 >= 1 || kinds.1 >= 1 || mapping >= mappings.len() {
                return Err(Fault::Bad);
            }
            modes.push(Mode { long, mapping });
        }
        if bits.flag() != Some(true) {
            return Err(Fault::Bad);
        }
        Ok(Setup { plans, floors, residues, mappings, modes })
    }
}

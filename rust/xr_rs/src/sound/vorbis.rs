//! Decoding of Ogg Vorbis sound files, translated from libogg and libvorbis (I 20090709) of the
//! Xiph.Org Foundation in `sdk/include/ogg` and `sdk/include/vorbis`. Their notice is in
//! `THIRD-PARTY/XIPH-NOTICE.txt`.
//!
//! * [`bits`]: reading a packet bit by bit (`bitwise.c`)
//! * [`ogg`]: pages and packets (`framing.c`)
//! * [`setup`]: the headers (`info.c`)
//! * [`book`], [`floor`], [`residue`], [`mdct`]: the parts of the decoder
//! * [`synth`]: from packets to samples (`synthesis.c`, `mapping0.c`, `block.c`)
//! * [`file`]: opening, reading and seeking (`vorbisfile.c`)
//! * [`chain`]: the same for several sounds in one file
//!
//! Every sample has the same bits as from the C, after any row of reads and seeks, and so do
//! damaged files, as long as the C stays inside its own memory. What it does not read and the C
//! does is in [`Odd`].
//!
//! Not translated because the engine does not use it: encoding, reading from a stream that cannot
//! seek, half the sample rate, samples as `float` or 8 bits, seeking by time.

pub mod bits;
pub mod book;
pub mod chain;
pub mod file;
pub mod floor;
pub mod mdct;
pub mod ogg;
pub mod residue;
pub mod setup;
pub mod synth;

/// Why a file cannot be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The C does not open it either.
    Bad,
    /// The C reads it, or never comes back from it.
    Unknown(Odd),
}

/// What is not translated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Odd {
    /// 2 GB and more: positions are 32-bit numbers in the engine.
    TooLong,
    /// Several sounds one after the other, for which there is [`chain`], or two sets of headers.
    SeveralSounds,
    /// From before Vorbis 1.0 (floor 0).
    Floor0,
    /// Headers that no encoder writes.
    Headers,
    /// The end of the sound is nowhere in the file.
    NoEnd,
}

// The numbers of `vorbis/codec.h`
/// `OV_FALSE`
pub const NONE: i32 = -1;
/// `OV_EOF`
pub const END: i32 = -2;
/// `OV_HOLE`
pub const HOLE: i32 = -3;
/// `OV_EFAULT`
pub const FAULT: i32 = -129;
/// `OV_EINVAL`
pub const INVALID: i32 = -131;
/// `OV_EBADPACKET`
pub const BAD_PACKET: i32 = -136;
/// `OV_EBADLINK`
pub const BAD_LINK: i32 = -137;

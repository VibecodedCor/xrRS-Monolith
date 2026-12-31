//! Pages and packets of an Ogg file (`framing.c`).
//!
//! The C copies the file to a buffer in pieces of 64 KB. Here the whole file is in memory and the
//! buffer is only a pair of positions in it. The pieces are kept, because how far a search runs past
//! damaged data depends on them.

use std::ops::Range;

/// How much the file is read ahead at a time.
pub const CHUNK: i64 = 65536;

const CRC: [[u32; 256]; 8] = {
    let mut t = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut r = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04c1_1db7 } else { r << 1 };
            k += 1;
        }
        t[0][i] = r;
        i += 1;
    }
    let mut i = 0;
    while i < 256 {
        let mut k = 1;
        while k < 8 {
            t[k][i] = (t[k - 1][i] << 8) ^ t[0][(t[k - 1][i] >> 24) as usize];
            k += 1;
        }
        i += 1;
    }
    t
};

/// Goes on with a checksum. Eight bytes at a time give the same as one by one.
fn crc(mut sum: u32, data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<8>();
    for w in words {
        let a = sum ^ u32::from_be_bytes([w[0], w[1], w[2], w[3]]);
        sum = CRC[7][(a >> 24) as usize]
            ^ CRC[6][(a >> 16 & 255) as usize]
            ^ CRC[5][(a >> 8 & 255) as usize]
            ^ CRC[4][(a & 255) as usize]
            ^ CRC[3][w[4] as usize]
            ^ CRC[2][w[5] as usize]
            ^ CRC[1][w[6] as usize]
            ^ CRC[0][w[7] as usize];
    }
    for &b in rest {
        sum = (sum << 8) ^ CRC[0][((sum >> 24) as u8 ^ b) as usize];
    }
    sum
}

#[derive(Clone, Copy, Debug)]
pub struct Page<'a> {
    header: &'a [u8],
    body: &'a [u8],
}

impl Page<'_> {
    fn word(&self, at: usize) -> i32 {
        i32::from_le_bytes([self.header[at], self.header[at + 1], self.header[at + 2], self.header[at + 3]])
    }

    /// Whether the page starts in the middle of a packet.
    pub fn continued(&self) -> bool {
        self.header[5] & 1 != 0
    }

    /// First page of a stream.
    pub fn begins(&self) -> bool {
        self.header[5] & 2 != 0
    }

    /// Last page of a stream.
    pub fn ends(&self) -> bool {
        self.header[5] & 4 != 0
    }

    /// Number of samples at the end of the last packet that ends here, -1 if none does.
    pub fn granule(&self) -> i64 {
        (self.word(6) as u32 as u64 | (self.word(10) as u32 as u64) << 32) as i64
    }

    pub fn serial(&self) -> i32 {
        self.word(14)
    }

    fn number(&self) -> i32 {
        self.word(18)
    }
}

/// `ogg_sync_state` over a file in memory.
#[derive(Debug)]
pub struct Sync<'a> {
    file: &'a [u8],
    /// What is read and not used yet.
    at: usize,
    end: usize,
    header: usize,
    body: usize,
}

pub enum Found<'a> {
    Page(Page<'a>, usize),
    Skipped(usize),
    NeedsMore,
}

impl<'a> Sync<'a> {
    pub fn new(file: &'a [u8]) -> Self {
        Sync { file, at: 0, end: 0, header: 0, body: 0 }
    }

    pub fn seek(&mut self, offset: i64) {
        let at = usize::try_from(offset).unwrap_or(0).min(self.file.len());
        *self = Sync { file: self.file, at, end: at, header: 0, body: 0 };
    }

    /// Reads on in the file. False at its end.
    pub fn read(&mut self) -> bool {
        let n = (self.file.len() - self.end).min(CHUNK as usize);
        self.end += n;
        n != 0
    }

    /// `ogg_sync_pageseek`
    pub fn page(&mut self) -> Found<'a> {
        let data = &self.file[self.at..self.end];
        if self.header == 0 {
            if data.len() < 27 {
                return Found::NeedsMore;
            }
            if !data.starts_with(b"OggS") {
                return self.lost(data);
            }
            let header = 27 + data[26] as usize;
            if data.len() < header {
                return Found::NeedsMore;
            }
            self.body = data[27..header].iter().map(|&n| n as usize).sum();
            self.header = header;
        }
        let size = self.header + self.body;
        if size > data.len() {
            return Found::NeedsMore;
        }
        let (header, body) = data[..size].split_at(self.header);
        let sum = crc(crc(crc(crc(0, &header[..22]), &[0; 4]), &header[26..]), body);
        if header[22..26] != sum.to_le_bytes() {
            return self.lost(data);
        }
        self.at += size;
        self.header = 0;
        self.body = 0;
        Found::Page(Page { header, body }, size)
    }

    /// No page here: goes on to where one could begin.
    fn lost(&mut self, data: &[u8]) -> Found<'a> {
        self.header = 0;
        self.body = 0;
        let n = data[1..].iter().position(|&c| c == b'O').map_or(data.len(), |n| n + 1);
        self.at += n;
        Found::Skipped(n)
    }
}

/// `ogg_packet`. The data stays in the stream until the next page comes in.
#[derive(Clone, Debug)]
pub struct Packet {
    data: Range<usize>,
    pub begins: bool,
    pub ends: bool,
    pub granule: i64,
    pub number: i64,
}

#[derive(Clone, Debug)]
pub enum Next {
    None,
    /// Pages are missing before the next packet.
    Hole,
    Packet(Packet),
}

const HOLE: u32 = 0x400;
const ENDS: u32 = 0x200;
const BEGINS: u32 = 0x100;

/// `ogg_stream_state`: puts the packets of one stream together.
#[derive(Debug, Default)]
pub struct Stream {
    pub serial: i32,
    body: Vec<u8>,
    body_used: usize,
    /// The pieces of the packets: size and marks, and the granule if the packet has one.
    pieces: Vec<(u32, i64)>,
    /// How many pieces belong to complete packets, and how many are used.
    complete: usize,
    used: usize,
    page: i32,
    packet: i64,
}

impl Stream {
    /// `ogg_stream_reset_serialno`
    pub fn reset(&mut self, serial: i32) {
        self.body.clear();
        self.pieces.clear();
        *self = Stream { serial, page: -1, body: std::mem::take(&mut self.body), pieces: std::mem::take(&mut self.pieces), ..Default::default() };
    }

    /// `ogg_stream_pagein`. Pages of other streams are left out.
    pub fn add(&mut self, page: &Page) {
        self.body.drain(..self.body_used);
        self.pieces.drain(..self.used);
        self.complete -= self.used;
        self.body_used = 0;
        self.used = 0;

        if page.serial() != self.serial || page.header[4] > 0 {
            return;
        }
        let number = page.number();
        if number != self.page {
            // The packet that the lost page would have gone on with
            let lost: u32 = self.pieces[self.complete..].iter().map(|p| p.0 & 255).sum();
            self.body.truncate(self.body.len() - lost as usize);
            self.pieces.truncate(self.complete);
            if self.page != -1 {
                self.pieces.push((HOLE, 0));
                self.complete += 1;
            }
        }

        let mut begins = page.begins();
        let mut sizes = &page.header[27..];
        let mut body = page.body;
        if page.continued() && self.pieces.last().is_none_or(|p| p.0 == HOLE) {
            // The rest of a packet whose beginning is missing
            begins = false;
            while let [size, rest @ ..] = sizes {
                body = &body[*size as usize..];
                sizes = rest;
                if *size < 255 {
                    break;
                }
            }
        }
        self.body.extend_from_slice(body);
        let mut last = None;
        for &size in sizes {
            if size < 255 {
                last = Some(self.pieces.len());
                self.complete = self.pieces.len() + 1;
            }
            self.pieces.push((size as u32 | if begins { BEGINS } else { 0 }, -1));
            begins = false;
        }
        if let Some(last) = last {
            self.pieces[last].1 = page.granule();
        }
        if page.ends() {
            if let Some(last) = self.pieces.last_mut() {
                last.0 |= ENDS;
            }
        }
        self.page = number.wrapping_add(1);
    }

    /// `ogg_stream_packetpeek`. A hole is gone after it, a packet stays.
    pub fn peek(&mut self) -> Next {
        self.take(false)
    }

    /// `ogg_stream_packetout`
    pub fn pull(&mut self) -> Next {
        self.take(true)
    }

    fn take(&mut self, advance: bool) -> Next {
        let mut at = self.used;
        if self.complete <= at {
            return Next::None;
        }
        let (mut piece, _) = self.pieces[at];
        if piece & HOLE != 0 {
            self.used += 1;
            self.packet += 1;
            return Next::Hole;
        }
        let begins = piece & BEGINS != 0;
        let mut marks = piece;
        let mut size = (piece & 255) as usize;
        while piece & 255 == 255 {
            at += 1;
            piece = self.pieces[at].0;
            marks |= piece;
            size += (piece & 255) as usize;
        }
        let packet = Packet {
            data: self.body_used..self.body_used + size,
            begins,
            ends: marks & ENDS != 0,
            granule: self.pieces[at].1,
            number: self.packet,
        };
        if advance {
            self.body_used += size;
            self.used = at + 1;
            self.packet += 1;
        }
        Next::Packet(packet)
    }

    pub fn data(&self, packet: &Packet) -> &[u8] {
        &self.body[packet.data.clone()]
    }
}

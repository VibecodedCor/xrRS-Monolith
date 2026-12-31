//! The Theora film in an Ogg file, from which other things such as sounds are left out. Port of the rules of
//! `src/xrEngine/xrTheora_Stream.cpp`.

use super::Fault;
use super::setup::{self, Info, Setup};
use super::theora::Decoder;
use crate::math::scalar::i_floor;
use crate::sound::vorbis::ogg;

pub struct Stream<'a> {
    pages: ogg::Sync<'a>,
    packets: ogg::Stream,
    pub info: Info,
    pub decoder: Decoder,
    /// Pictures in a millisecond
    speed: f32,
    /// Milliseconds
    pub length: u32,
    /// So many pictures from one that needs no other to the next. 0: only the first is one.
    key_rate: i64,
    /// The one that was read last
    picture: i64,
}

fn next_page<'a>(pages: &mut ogg::Sync<'a>) -> Option<ogg::Page<'a>> {
    loop {
        match pages.page() {
            ogg::Found::Page(page, _) => return Some(page),
            ogg::Found::Skipped(_) => {}
            ogg::Found::NeedsMore => {
                if !pages.read() {
                    return None;
                }
            }
        }
    }
}

fn next_packet(pages: &mut ogg::Sync, packets: &mut ogg::Stream) -> Option<ogg::Packet> {
    loop {
        match packets.pull() {
            ogg::Next::Packet(packet) => return Some(packet),
            ogg::Next::Hole => {}
            ogg::Next::None => packets.add(&next_page(pages)?),
        }
    }
}

fn is_key(packet: &[u8]) -> bool {
    packet.first().is_some_and(|b| b & 0xc0 == 0)
}

impl<'a> Stream<'a> {
    pub fn open(file: &'a [u8]) -> Result<Self, Fault> {
        let mut pages = ogg::Sync::new(file);
        let mut packets = ogg::Stream::default();
        // Each stream has a page of its own at the beginning.
        let mut info = None;
        while let Some(page) = next_page(&mut pages) {
            if !page.begins() {
                packets.add(&page);
                break;
            }
            if info.is_some() {
                continue;
            }
            packets.reset(page.serial());
            packets.add(&page);
            if let ogg::Next::Packet(packet) = packets.pull() {
                info = setup::info(packets.data(&packet)).ok();
            }
        }
        let info = info.ok_or(c"there is no Theora film in it")?;
        let mut header = || next_packet(&mut pages, &mut packets).map(|p| packets.data(&p).to_vec()).ok_or(c"it ends too early");
        setup::remarks(&header()?)?;
        let setup = Setup::read(&header()?)?;

        let speed = info.rate.0 as f32 / info.rate.1 as f32 / 1000.0;
        let (mut count, mut key_rate) = (0i64, 0);
        while let Some(packet) = next_packet(&mut pages, &mut packets) {
            if key_rate == 0 && is_key(packets.data(&packet)) {
                key_rate = count;
            }
            count += 1;
        }
        let length = i_floor(count as f32 / speed) as u32;
        let decoder = Decoder::new(&info, setup);
        let mut stream = Self { pages, packets, info, decoder, speed, length, key_rate, picture: -1 };
        stream.rewind();
        Ok(stream)
    }

    pub fn rewind(&mut self) {
        self.pages.seek(0);
        self.packets.reset(self.packets.serial);
        self.picture = -1;
    }

    /// Goes on to the picture of a moment. False if that is still the same one.
    pub fn show(&mut self, time: u32) -> bool {
        let wanted = i64::from(i_floor(time as f32 * self.speed));
        if self.picture >= wanted {
            return false;
        }
        let key = if self.key_rate == 0 { 0 } else { wanted - wanted % self.key_rate };
        while self.picture < wanted {
            let Some(packet) = next_packet(&mut self.pages, &mut self.packets) else { return false };
            let packet = self.packets.data(&packet);
            if packet.first().is_some_and(|b| b & 0x80 != 0) {
                continue; // a header
            }
            self.picture += 1;
            // Those before the last one that needs no other are not needed.
            if self.picture >= key {
                self.decoder.unpack(packet);
            }
        }
        true
    }
}

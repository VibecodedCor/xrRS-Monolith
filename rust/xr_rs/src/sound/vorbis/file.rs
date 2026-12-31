//! Opening, reading and seeking in a sound file (`vorbisfile.c`).

use super::ogg::{Found, Next, Page, Stream, Sync, CHUNK};
use super::setup::{header, Comments, Info, Setup};
use super::synth::Synth;
use super::{Fault, Odd, BAD_LINK, BAD_PACKET, END, FAULT, HOLE, INVALID, NONE};

/// The pages of a file one after the other.
#[derive(Debug)]
pub(super) struct Pages<'a> {
    sync: Sync<'a>,
    /// Where the search for the next page goes on.
    offset: i64,
}

impl<'a> Pages<'a> {
    /// Where the second sound of a file begins, and each after it: at the first page of a stream behind pages that are no such.
    pub(super) fn starts(data: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
        let mut pages = Pages { sync: Sync::new(data), offset: 0 };
        let mut at_start = true;
        core::iter::from_fn(move || loop {
            let (start, page) = pages.next(-1).ok()?;
            if core::mem::replace(&mut at_start, page.begins()) != at_start && at_start {
                return Some(start as usize);
            }
        })
    }

    /// `_seek_helper`
    fn seek(&mut self, offset: i64) {
        self.offset = offset;
        self.sync.seek(offset);
    }

    /// `_get_next_page`: the next page and where it begins, if that is in the next `within` bytes.
    /// With 0 only in what is read already, with less than 0 in the whole file.
    fn next(&mut self, within: i64) -> Result<(i64, Page<'a>), i32> {
        let limit = if within > 0 { within + self.offset } else { i64::MAX };
        loop {
            if self.offset >= limit {
                return Err(NONE);
            }
            match self.sync.page() {
                Found::Skipped(n) => self.offset += n as i64,
                Found::NeedsMore if within == 0 => return Err(NONE),
                Found::NeedsMore => {
                    if !self.sync.read() {
                        return Err(END);
                    }
                }
                Found::Page(page, size) => {
                    let start = self.offset;
                    self.offset += size as i64;
                    return Ok((start, page));
                }
            }
        }
    }

    /// `_get_prev_page`: the last page that begins before the present place.
    fn previous(&mut self) -> Result<(i64, Page<'a>), i32> {
        let end = self.offset;
        let mut begin = end;
        let mut last = None;
        while last.is_none() {
            if begin <= 0 {
                return Err(FAULT); // the C goes on for ever
            }
            begin = (begin - CHUNK).max(0);
            self.seek(begin);
            while self.offset < end {
                match self.next(end - self.offset) {
                    Ok(found) => last = Some((found, true)),
                    Err(_) => {
                        // The C forgets the page here and reads it again.
                        last = last.map(|(found, _)| (found, false));
                        break;
                    }
                }
            }
        }
        match last {
            Some((found, true)) => Ok(found),
            Some(((offset, _), false)) => {
                self.seek(offset);
                self.next(CHUNK).map(|(_, page)| (offset, page)).map_err(|_| FAULT)
            }
            None => Err(FAULT),
        }
    }

    /// `_get_prev_page_serial`: the last page of stream `wanted` before the present place, or else
    /// the last page of all. Gives its place, stream and granule.
    fn last_of(&mut self, wanted: i32, known: &[i32]) -> Result<(i64, i32, i64), Fault> {
        let end = self.offset;
        let mut begin = end;
        let mut last = None;
        let mut best = None;
        while last.is_none() {
            if begin <= 0 {
                return Err(Fault::Unknown(Odd::NoEnd)); // the C goes on for ever
            }
            begin = (begin - CHUNK).max(0);
            self.seek(begin);
            while self.offset < end {
                let Ok((offset, page)) = self.next(end - self.offset) else { break };
                last = Some((offset, page.serial(), page.granule()));
                if page.serial() == wanted {
                    best = last;
                }
                if !known.contains(&page.serial()) {
                    best = None;
                }
            }
        }
        best.or(last).ok_or(Fault::Unknown(Odd::NoEnd))
    }
}

/// What stands before the sound (`_fetch_headers`).
struct Headers {
    info: Info,
    comments: Comments,
    setup: Setup,
    /// All streams that begin together with this one.
    serials: Vec<i32>,
}

impl Headers {
    fn read(pages: &mut Pages, stream: &mut Stream) -> Result<Headers, Fault> {
        let mut serials = Vec::new();
        let mut info = None;
        let (_, mut page) = pages.next(CHUNK).map_err(|_| Fault::Bad)?;
        while page.begins() {
            if serials.contains(&page.serial()) {
                return Err(Fault::Bad);
            }
            serials.push(page.serial());
            if info.is_none() {
                stream.reset(page.serial());
                stream.add(&page);
                if let Next::Packet(packet) = stream.pull() {
                    if let (true, Some((1, mut bits))) = (packet.begins, header(stream.data(&packet))) {
                        info = Some(Info::read(&mut bits).ok_or(Fault::Bad)?);
                    }
                }
            }
            (_, page) = pages.next(CHUNK).map_err(|_| Fault::Bad)?;
            if info.is_some() && page.serial() == stream.serial {
                stream.add(&page);
                break;
            }
        }
        let info = info.ok_or(Fault::Bad)?;

        let mut comments = None;
        let mut another = false;
        loop {
            match stream.pull() {
                Next::Hole => return Err(Fault::Bad),
                Next::Packet(packet) => match (header(stream.data(&packet)), comments.take()) {
                    (Some((3, mut bits)), None) => comments = Some(Comments::read(&mut bits).ok_or(Fault::Bad)?),
                    // The C takes comments twice, and is then left without codebooks.
                    (Some((3, _)), Some(_)) => return Err(Fault::Unknown(Odd::SeveralSounds)),
                    (Some((5, mut bits)), Some(comments)) => {
                        let setup = Setup::read(&mut bits, &info)?;
                        return Ok(Headers { info, comments, setup, serials });
                    }
                    _ => return Err(Fault::Bad),
                },
                Next::None => loop {
                    let (_, page) = pages.next(CHUNK).map_err(|_| Fault::Bad)?;
                    if page.serial() == stream.serial {
                        stream.add(&page);
                        break;
                    }
                    if page.begins() {
                        if another {
                            return Err(Fault::Bad);
                        }
                        another = true;
                    }
                },
            }
        }
    }

    /// `_initial_pcmoffset`: the number of the first sample, from the first page of sound.
    fn first_sample(&self, pages: &mut Pages, stream: &mut Stream) -> i64 {
        let mut count = 0;
        let mut last = -1;
        while let Ok((_, page)) = pages.next(-1) {
            if page.begins() {
                break;
            }
            if page.serial() != stream.serial {
                continue;
            }
            stream.add(&page);
            loop {
                match stream.pull() {
                    Next::None => break,
                    Next::Hole => {}
                    Next::Packet(packet) => {
                        // For other packets the C counts with the number of the error.
                        let size = self.setup.block_size(&self.info, stream.data(&packet)).unwrap_or(-135);
                        if last != -1 {
                            count += ((last + size) >> 2) as i64;
                        }
                        last = size;
                    }
                }
            }
            if page.granule() != -1 {
                count = page.granule() - count;
                break;
            }
        }
        count.max(0)
    }
}

#[derive(Debug)]
enum State {
    /// Has to find a page of the stream first (`OPENED`).
    Lost,
    /// Knows the stream, but there is nothing to decode with yet (`STREAMSET`).
    Found,
    /// `INITSET`
    Decoding(Box<Synth>),
}

/// `OggVorbis_File` for a file in memory with one stream of sound.
#[derive(Debug)]
pub struct File<'a> {
    pages: Pages<'a>,
    size: i64,
    stream: Stream,
    serial: i32,
    /// Where the first page after the headers begins, and where the sound ends.
    start: i64,
    end: i64,
    /// Number of the first sample, and how many there are.
    first: i64,
    total: i64,
    info: Info,
    comments: Comments,
    setup: Setup,
    state: State,
    /// Is there another sound in front of it in its file?
    pub(super) follows: bool,
    /// The next sample that will be read; -1 after a failed seek.
    position: i64,
}

impl<'a> File<'a> {
    /// `ov_open_callbacks`
    pub fn open(data: &'a [u8]) -> Result<File<'a>, Fault> {
        // Positions are 32-bit numbers in the engine.
        if data.len() > i32::MAX as usize {
            return Err(Fault::Unknown(Odd::TooLong));
        }
        let mut pages = Pages { sync: Sync::new(data), offset: 0 };
        let mut stream = Stream::default();
        let headers = Headers::read(&mut pages, &mut stream)?;
        let serial = stream.serial;
        let start = pages.offset;
        let first = headers.first_sample(&mut pages, &mut stream);

        let size = data.len() as i64;
        pages.offset = size;
        let (_, mut last, mut granule) = pages.last_of(serial, &headers.serials)?;
        if !headers.serials.contains(&last) {
            // Another sound follows in the same file.
            return Err(Fault::Unknown(Odd::SeveralSounds));
        }
        let end = pages.offset;
        while last != serial {
            (pages.offset, last, granule) = pages.last_of(serial, &headers.serials)?;
        }

        let Headers { info, comments, setup, .. } = headers;
        let total = granule.wrapping_sub(first);
        let mut file =
            File { pages, size, stream, serial, start, end, first, total, info, comments, setup, state: State::Lost, follows: false, position: 0 };
        file.seek_byte(start);
        Ok(file)
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    pub fn comments(&self) -> &Comments {
        &self.comments
    }

    /// `ov_pcm_total`
    pub fn total(&self) -> i64 {
        self.total
    }

    /// `ov_pcm_tell`
    pub fn position(&self) -> i64 {
        self.position
    }

    /// To the very beginning, as when the sound in front of it has just ended. Sound that shares a page with the headers is played too,
    /// which a seek to 0 leaves out. `position`: until the first packet that says where it is
    pub(super) fn rewind(&mut self, position: i64) {
        self.restart();
        self.state = State::Lost;
        self.pages.seek(0);
        self.position = position;
    }

    /// `_make_decode_ready`
    fn prepare(&mut self) -> Result<(), i32> {
        match self.state {
            State::Lost => return Err(FAULT),
            State::Found => {
                let synth = Synth::new(&self.info, &self.setup).ok_or(BAD_LINK)?;
                self.state = State::Decoding(Box::new(synth));
            }
            State::Decoding(_) => {}
        }
        Ok(())
    }

    fn restart(&mut self) {
        if let State::Decoding(synth) = &mut self.state {
            synth.restart();
        }
    }

    fn ready(&self) -> i32 {
        match &self.state {
            State::Decoding(synth) => synth.ready(),
            _ => 0,
        }
    }

    /// The sample at a granule of the file, as seeking counts them.
    fn sample_at(&self, granule: i64) -> i64 {
        (granule - self.first).max(0)
    }

    /// `_fetch_and_process_packet`: decodes the next packet.
    fn decode(&mut self) -> Result<(), i32> {
        loop {
            if let State::Found = self.state {
                self.prepare()?;
            }
            if let State::Decoding(synth) = &mut self.state {
                loop {
                    let packet = match self.stream.pull() {
                        Next::None => break,
                        Next::Hole => return Err(HOLE),
                        Next::Packet(packet) => packet,
                    };
                    let waiting = synth.ready() != 0;
                    let good = synth.add(&self.setup, &packet, self.stream.data(&packet), false);
                    if !good {
                        continue;
                    }
                    if waiting {
                        return Err(FAULT);
                    }
                    if packet.granule != -1 && !packet.ends {
                        // Here, other than in a seek, the first sample does not count for the first sound of a file.
                        let first = if self.follows { self.first } else { 0 };
                        self.position = (packet.granule - first).max(0) - synth.ready() as i64;
                    }
                    return Ok(());
                }
            }
            let page = loop {
                let (_, page) = self.pages.next(-1).map_err(|_| END)?;
                if matches!(self.state, State::Decoding(_)) && page.serial() != self.serial {
                    if !page.begins() {
                        continue;
                    }
                    self.state = State::Lost;
                }
                break page;
            };
            if let State::Lost = self.state {
                if page.serial() != self.serial {
                    continue;
                }
                self.stream.reset(self.serial);
                self.state = State::Found;
            }
            self.stream.add(&page);
        }
    }

    /// `ov_raw_seek`: goes to a byte of the file, and finds out which sample is there.
    fn seek_byte(&mut self, to: i64) -> i32 {
        if to < 0 || to > self.size {
            return INVALID;
        }
        self.stream.reset(self.serial);
        self.restart();
        self.pages.seek(to);

        // Looks at the packets up to the first one with a granule, while the stream keeps them for
        // decoding. `None` once another sound has begun.
        let mut look = Some(Stream::default());
        if let Some(look) = &mut look {
            look.reset(self.serial);
        }
        let (mut last, mut count) = (0, 0i32);
        let (mut at_first, mut at_last) = (false, false);
        self.position = loop {
            if !matches!(self.state, State::Lost) {
                if let Some((look, Next::Packet(packet))) = look.as_mut().map(|l| {
                    let next = l.pull();
                    (l, next)
                }) {
                    let size = self.setup.block_size(&self.info, look.data(&packet));
                    if size.is_none() || (at_last && !at_first) {
                        self.stream.pull();
                    } else if last != 0 {
                        count += (last + size.unwrap_or(0)) >> 2;
                    }
                    if packet.granule != -1 {
                        break (self.sample_at(packet.granule) - count as i64).max(0);
                    }
                    last = size.unwrap_or(0);
                    continue;
                }
            }
            if last != 0 {
                break -1;
            }
            let Ok((start, page)) = self.pages.next(-1) else { break self.total };
            if !matches!(self.state, State::Lost) && page.serial() != self.serial && page.begins() {
                self.state = State::Lost;
                look = None;
            }
            if let State::Lost = self.state {
                if page.serial() != self.serial {
                    continue;
                }
                self.stream.reset(self.serial);
                if let Some(look) = &mut look {
                    look.reset(self.serial);
                }
                self.state = State::Found;
                at_first = start <= self.start;
            }
            self.stream.add(&page);
            if let Some(look) = &mut look {
                look.add(&page);
            }
            at_last = page.ends();
        };
        0
    }

    /// `ov_pcm_seek_page`: goes to the last page before a sample.
    fn seek_page(&mut self, to: i64) -> i32 {
        if to < 0 || to > self.total {
            return INVALID;
        }
        let result = match self.find_page(to) {
            Ok(None) => return 0,
            Ok(Some(byte)) => return self.seek_byte(byte),
            Err(result) => result,
        };
        self.position = -1;
        self.state = State::Lost;
        result
    }

    /// Gives a byte to go to if the page is not the right place after all.
    fn find_page(&mut self, to: i64) -> Result<Option<i64>, i32> {
        let (mut begin, mut end) = (0, self.end);
        let mut begin_time = self.first;
        let mut end_time = self.total + self.first;
        let target = to + self.first;
        let mut best = begin;
        while begin < end {
            let mut middle = if end - begin < CHUNK {
                begin
            } else {
                let guess = (target - begin_time) as f64 * (end - begin) as f64 / (end_time - begin_time) as f64;
                begin.saturating_add(guess as i64).saturating_sub(CHUNK).max(begin + 1)
            };
            self.pages.seek(middle);
            while begin < end {
                match self.pages.next(end - self.pages.offset) {
                    Err(result) => {
                        if middle <= begin + 1 {
                            end = begin;
                        } else {
                            if middle == 0 {
                                return Err(result);
                            }
                            middle = (middle - CHUNK).max(begin + 1);
                            self.pages.seek(middle);
                        }
                    }
                    Ok((start, page)) => {
                        let time = page.granule();
                        if page.serial() != self.serial || time == -1 {
                            continue;
                        }
                        if time < target {
                            best = start;
                            begin = self.pages.offset;
                            begin_time = time;
                            if target - begin_time > 44100 {
                                break;
                            }
                            middle = begin;
                        } else if middle <= begin + 1 {
                            end = begin;
                        } else if end == self.pages.offset {
                            // Close to it: this page is the last one that can be looked at.
                            end = start;
                            middle = (middle - CHUNK).max(begin + 1);
                            self.pages.seek(middle);
                        } else {
                            end = middle;
                            end_time = time;
                            break;
                        }
                    }
                }
            }
        }

        self.pages.seek(best);
        self.position = -1;
        let (_, page) = self.pages.next(-1)?;
        self.restart();
        self.stream.reset(self.serial);
        self.stream.add(&page);
        // Leaves only the last packet, which has the granule
        loop {
            match self.stream.peek() {
                Next::Hole => return Err(BAD_PACKET),
                Next::None => {
                    // The packet that ends here began on an earlier page.
                    self.pages.seek(best);
                    loop {
                        let (start, page) = self.pages.previous()?;
                        if page.serial() == self.serial && (page.granule() > -1 || !page.continued()) {
                            return Ok(Some(start));
                        }
                        self.pages.offset = start;
                    }
                }
                Next::Packet(packet) if packet.granule != -1 => {
                    self.position = self.sample_at(packet.granule);
                    break;
                }
                Next::Packet(_) => {
                    self.stream.pull();
                }
            }
        }
        if self.position > to {
            return Err(FAULT);
        }
        Ok(None)
    }

    /// `ov_pcm_seek`: goes to a sample. 0, or the number of an error.
    pub fn seek(&mut self, to: i64) -> i32 {
        let result = self.seek_page(to);
        if result < 0 {
            return result;
        }
        if let Err(result) = self.prepare() {
            return result;
        }
        // Leaves out the packets that are not needed for the sample
        let mut last = 0;
        loop {
            match self.stream.peek() {
                Next::Hole => break,
                Next::Packet(packet) => {
                    let Some(size) = self.setup.block_size(&self.info, self.stream.data(&packet)) else {
                        self.stream.pull();
                        continue;
                    };
                    if last != 0 {
                        self.position += ((last + size) >> 2) as i64;
                    }
                    if self.position + ((size + self.info.blocks[1] as i32) >> 2) as i64 >= to {
                        break;
                    }
                    self.stream.pull();
                    if let State::Decoding(synth) = &mut self.state {
                        synth.add(&self.setup, &packet, self.stream.data(&packet), true);
                    }
                    if packet.granule > -1 {
                        self.position = self.sample_at(packet.granule);
                    }
                    last = size;
                }
                Next::None => {
                    let Ok((_, page)) = self.pages.next(-1) else { break };
                    if page.begins() {
                        self.state = State::Lost;
                    }
                    if let State::Lost = self.state {
                        if page.serial() != self.serial {
                            continue;
                        }
                        self.state = State::Found;
                        self.stream.reset(self.serial);
                        if let Err(result) = self.prepare() {
                            return result;
                        }
                        last = 0;
                    }
                    self.stream.add(&page);
                }
            }
        }

        while self.position < to {
            let left = to - self.position;
            let samples = (self.ready() as i64).min(left);
            if let State::Decoding(synth) = &mut self.state {
                synth.skip(samples as i32);
            }
            self.position += samples;
            if samples < left && self.decode().is_err() {
                self.position = self.total;
            }
        }
        0
    }

    /// `ov_read` for 16-bit samples: how many bytes were written, 0 at the end, or the number of an
    /// error. Never more than one packet at a time.
    pub fn read(&mut self, out: &mut [u8]) -> i32 {
        while self.ready() == 0 {
            match self.decode() {
                Ok(()) => {}
                Err(END) => return 0,
                Err(result) => return result,
            }
        }
        let frame = 2 * self.info.channels;
        let samples = (self.ready() as usize).min(out.len() / frame);
        let State::Decoding(synth) = &mut self.state else { return FAULT };
        if samples == 0 {
            return INVALID;
        }
        let bytes = samples * frame;
        synth.write(samples, &mut out[..bytes]);
        synth.skip(samples as i32);
        self.position += samples as i64;
        bytes as i32
    }
}

//! A file with several sounds one after the other, which play as one (the chained streams of `vorbisfile.c`). Players and
//! tools for mods make them by putting files together. Nearly all files have one sound.

use super::file::{File, Pages};
use super::setup::{Comments, Info};
use super::{Fault, Odd, INVALID};

/// `OggVorbis_File` for a file in memory
#[derive(Debug)]
pub struct Sound<'a> {
    first: File<'a>,
    /// Each with the number of its first sample
    others: Vec<(i64, File<'a>)>,
    total: i64,
    /// Which one is played: 0 is the first
    now: usize,
}

impl<'a> Sound<'a> {
    /// `ov_open_callbacks`
    pub fn open(data: &'a [u8]) -> Result<Sound<'a>, Fault> {
        match File::open(data) {
            Err(Fault::Unknown(Odd::SeveralSounds)) => Sound::chain(data),
            one => one.map(|first| Sound { total: first.total(), first, others: Vec::new(), now: 0 }),
        }
    }

    /// Unlike the C, which refuses the whole file, this plays the sounds in front of one that is damaged. One with other channels or
    /// another rate also ends it: the engine takes those of the first for all.
    fn chain(data: &'a [u8]) -> Result<Sound<'a>, Fault> {
        let mut starts = Pages::starts(data);
        let mut begin = 0;
        let mut next = move || {
            let from = begin;
            begin = starts.next().unwrap_or(data.len());
            (from < begin).then(|| File::open(&data[from..begin]))
        };
        let first = next().ok_or(Fault::Bad)??;
        let mut sound = Sound { total: first.total(), first, others: Vec::new(), now: 0 };
        while let Some(Ok(mut file)) = next() {
            if file.info().channels != sound.info().channels || file.info().rate != sound.info().rate {
                break;
            }
            file.follows = true;
            let from = sound.total;
            sound.total += file.total();
            sound.others.push((from, file));
        }
        Ok(sound)
    }

    /// Those of the first
    pub fn info(&self) -> &Info {
        self.first.info()
    }

    /// Those of the first
    pub fn comments(&self) -> &Comments {
        self.first.comments()
    }

    /// `ov_pcm_total`
    pub fn total(&self) -> i64 {
        self.total
    }

    /// Where the one that is played begins, and itself
    fn current(&mut self) -> (i64, &mut File<'a>) {
        match self.now.checked_sub(1).and_then(|i| self.others.get_mut(i)) {
            Some((from, file)) => (*from, file),
            None => (0, &mut self.first),
        }
    }

    /// `ov_pcm_tell`
    pub fn position(&self) -> i64 {
        match self.now.checked_sub(1).and_then(|i| self.others.get(i)) {
            Some((from, file)) => from + file.position(),
            None => self.first.position(),
        }
    }

    /// `ov_pcm_seek`
    pub fn seek(&mut self, to: i64) -> i32 {
        if !self.others.is_empty() {
            if to < 0 || to > self.total {
                return INVALID;
            }
            self.now = self.others.iter().take_while(|(from, _)| *from <= to).count();
        }
        let (from, file) = self.current();
        file.seek(to - from)
    }

    /// `ov_read` for 16-bit samples, see [`File::read`]
    pub fn read(&mut self, out: &mut [u8]) -> i32 {
        loop {
            let got = self.current().1.read(out);
            if got != 0 || self.now >= self.others.len() {
                return got;
            }
            let position = self.position();
            self.now += 1;
            let (from, file) = self.current();
            file.rewind(position - from);
        }
    }
}

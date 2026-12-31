//! Sound files: finding, opening and decoding them, and the memory for decoded sound. From
//! `SoundRender_Source.cpp`, `SoundRender_Source_loader.cpp`, `SoundRender_Core_SourceManager.cpp`,
//! `SoundRender_Cache.cpp` and the reading half of `SoundRender_Target.cpp`.
//!
//! Every sound is loaded once, under its name, and stays until [`Files::clear`]. Loading only reads what the
//! file says about itself. The sound is decoded in pieces when it plays, by a [`Reader`], one for each
//! voice, into the cache that all share.
//!
//! Odd behaviour of the C++ that is kept on purpose:
//!
//! * a sound in the level's own folder is found, but not opened from there. The path stays the bare name, which
//!   is then looked up as it is, so the usual end is `$no_sound.ogg`;
//! * a file that cannot be used stays under its name as a sound without length, which is silent;
//! * a file that is no Ogg Vorbis at all, or has no distances, stops the game when it is needed. Loading all
//!   sounds in advance only leaves it out.
//!
//! Different from the C++, where that read past the end of something:
//!
//! * a comment that is cut off counts as far as it goes;
//! * sounds that are not at 44100 Hz are played, unless the game is started with `-xr_rs_snd_44100_only`;
//! * what [`Fault::Unknown`] is about is silent, with a line in the log. libvorbis played some of these.

use super::super::cache::{block_count, Cache};
use super::super::emitter::split_lines;
use super::super::source::{line_span, Comment, Format, Params, BLOCK_MS};
use super::super::vorbis::{chain::Sound, Fault, Odd};
use super::host::{Host, PATH_BYTES};
use crate::file_system::game::{GameFile, GameFiles};
use core::ffi::{c_char, CStr};
use core::ops::RangeInclusive;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Size of a `string256`, the longest name of a sound with its final zero.
const NAME_BYTES: usize = 256;
/// The sample rate of nearly all sounds, and the only one that the C++ played.
pub const RATE: i32 = 44100;
/// The others that are played, if that is wanted. OpenAL brings them to that of the device, as it does with 44100.
const OTHER_RATES: RangeInclusive<i32> = 8000..=192_000;
/// Bytes in a line of the cache, `cache_bytes_per_line`.
pub const LINE_BYTES: u32 = BLOCK_MS / 8 * 276400 / 1000;

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The name under which a sound is known: lower case, without what follows the last dot, even if
/// that dot is in the name of a folder.
fn sound_id(name: &[u8]) -> Vec<u8> {
    let end = name.iter().rposition(|&c| c == b'.').unwrap_or(name.len());
    name[..end].to_ascii_lowercase()
}

// ---- a sound -----------------------------------------------------------------------------

/// What a sound file says about itself. C++ reads this as `CSound_source`, and never changes it.
#[repr(C)]
pub struct Facts {
    /// Of the [`Source`], with a final zero.
    name: *const c_char,
    pub channels: u32,
    pub rate: u32,
    pub format: Format,
    pub params: Params,
}

#[repr(C)]
pub struct Source {
    pub facts: Facts,
    name: CString,
    path: CString,
    /// For the cache: which line holds each block. Only touched with the cache locked.
    blocks: Box<[Block]>,
}

/// The number of a line. The cache writes it through a pointer.
type Block = core::cell::UnsafeCell<u16>;

// SAFETY: `name` in the facts points into the same object, which never moves out of its box, and `blocks` is
// only used by whoever has locked the cache.
unsafe impl Send for Source {}
unsafe impl Sync for Source {}

impl Source {
    fn new(name: Vec<u8>, path: Vec<u8>, facts: Option<Facts>) -> Box<Source> {
        // They come from C strings, so there is no zero inside.
        let name = CString::new(name).unwrap_or_default();
        let path = CString::new(path).unwrap_or_default();
        let mut facts = facts.unwrap_or(Facts {
            name: core::ptr::null(),
            channels: 0,
            rate: 0,
            format: Format { block_align: 0, bytes_per_second: 0, bytes_total: 0, seconds: 0.0 },
            params: Params::default(),
        });
        facts.name = name.as_ptr(); // stays there when `name` moves
        let blocks = (0..block_count(facts.format.bytes_total, LINE_BYTES)).map(|_| Block::new(super::super::cache::FREE));
        Box::new(Source { facts, name, path, blocks: blocks.collect() })
    }

    pub fn name(&self) -> &CStr {
        &self.name
    }
}

fn odd_text(odd: Odd) -> &'static str {
    match odd {
        Odd::TooLong => "it is too long",
        Odd::SeveralSounds => "it has two sets of headers",
        Odd::Floor0 => "it is from before Vorbis 1.0",
        Odd::Headers => "its headers make no sense",
        Odd::NoEnd => "it has no end",
    }
}

// ---- decoding ----------------------------------------------------------------------------

/// An open sound file, for one voice.
pub struct Reader {
    // In this order: the decoder reads from the file.
    decoder: Option<Sound<'static>>,
    _file: GameFile,
}

/// `CSoundRender_Source::decompress`: decodes what line `line` of a sound holds. Whatever the decoder does not
/// deliver stays as it was in `out`.
fn decode_line(line: u32, channels: u16, bytes_total: u32, decoder: &mut Sound, out: &mut [u8]) {
    let (first_sample, bytes) = line_span(line, out.len() as u32, channels, bytes_total);
    // Positions have 32 bits in the engine.
    if decoder.position() as u32 != first_sample {
        decoder.seek(first_sample as i64);
    }
    let mut done = 0;
    while done < bytes as usize {
        match decoder.read(&mut out[done..bytes as usize]) {
            got if got > 0 => done += got as usize,
            _ => break,
        }
    }
}

// ---- all of them -------------------------------------------------------------------------

struct Memory {
    cache: Cache,
    data: Vec<u8>,
}

// SAFETY: what the cache points to is the tables of the sounds, and only whoever has locked it uses them.
unsafe impl Send for Memory {}

/// All sound files.
pub struct Files {
    host: Host,
    disk: &'static dyn GameFiles,
    /// Are sounds played that are not at [`RATE`]?
    other_rates: bool,
    /// By name. The boxes are only dropped by [`Files::clear`].
    table: Mutex<HashMap<Vec<u8>, Box<Source>>>,
    memory: Mutex<Option<Memory>>,
    /// Of caches that are gone
    hits: AtomicU32,
    misses: AtomicU32,
}

impl Files {
    pub fn new(host: Host, disk: &'static dyn GameFiles, other_rates: bool) -> Files {
        Files { host, disk, other_rates, table: Mutex::default(), memory: Mutex::default(), hits: AtomicU32::new(0), misses: AtomicU32::new(0) }
    }

    /// Makes a new, empty cache, or none for 0 kilobytes. Returns how many lines it has, 0 if they are too many.
    pub fn set_cache(&self, kilobytes: u32) -> u32 {
        let mut memory = lock(&self.memory);
        if let Some(mut old) = memory.take() {
            // SAFETY: the sounds are still there, see `clear`.
            unsafe { old.cache.purge() };
            self.hits.fetch_add(old.cache.hits.load(Relaxed), Relaxed);
            self.misses.fetch_add(old.cache.misses.load(Relaxed), Relaxed);
        }
        if kilobytes == 0 {
            return 0;
        }
        let Some(cache) = Cache::new(kilobytes, LINE_BYTES) else { return 0 };
        let lines = cache.lines();
        // Zeros that the system hands out when they are first touched
        *memory = Some(Memory { cache, data: vec![0; lines as usize * LINE_BYTES as usize] });
        lines
    }

    /// How often a block was in the cache and how often not, since the last time.
    pub fn take_statistics(&self) -> (u32, u32) {
        let (mut hits, mut misses) = (self.hits.swap(0, Relaxed), self.misses.swap(0, Relaxed));
        if let Some(memory) = &*lock(&self.memory) {
            hits += memory.cache.hits.swap(0, Relaxed);
            misses += memory.cache.misses.swap(0, Relaxed);
        }
        (hits, misses)
    }

    /// `None` if there is no such file, or an empty one.
    fn open_sound(&self, path: &[u8]) -> Option<GameFile> {
        self.disk.open(path).filter(|file| !file.is_empty())
    }

    /// The file to open for a sound (`CSoundRender_Source::load`).
    fn find_file(&self, name: &[u8], id: &[u8]) -> Vec<u8> {
        let mut path = [id, b".ogg"].concat();
        if !self.disk.exists(Some(c"$level$"), &path) {
            path = self.disk.path_in(c"$game_sounds$", &path);
        }
        if !self.disk.exists(None, &path) {
            self.host.log(&[b"! Can't find sound '", name, b"'"]);
            path = self.disk.path_in(c"$game_sounds$", b"$no_sound.ogg");
        }
        path
    }

    /// `LoadWave`. `None` if the file is of no use. Then `needed` stops the game for most faults.
    fn read_facts(&self, path: &[u8], needed: bool) -> Option<Facts> {
        // If the game does not stop, it goes on without the sound.
        let refuse = |why: &CStr, note: &str| -> Option<Facts> {
            if needed {
                self.host.stop(why, path);
            } else {
                self.host.log(&[b"! ", note.as_bytes(), path]);
            }
            None
        };
        let Some(open) = self.open_sound(path) else { return refuse(c"Can't open wave file:", "Can't open wave file: ") };
        // SAFETY: the decoder is gone before `open` is.
        let decoder = match Sound::open(unsafe { open.data() }) {
            Ok(decoder) => decoder,
            Err(Fault::Bad) => return refuse(c"Invalid source info:", "Invalid source info: "),
            Err(Fault::Unknown(odd)) => {
                self.host.log(&[b"! Sound file stays silent, because ", odd_text(odd).as_bytes(), b": ", path]);
                return None;
            }
        };
        let info = decoder.info();
        if info.rate != RATE && !(self.other_rates && OTHER_RATES.contains(&info.rate)) {
            self.host.log(&[b"! Warning: Invalid source rate: ", path]);
            return None;
        }

        let channels = info.channels as u16;
        let mut params = Params::default();
        let comments = decoder.comments();
        if comments.count == 0 {
            self.host.debug_log(&[b"! Missing ogg-comment, file:  ", path]);
        } else if params.read_comment(&comments.first) != Comment::Read {
            self.host.debug_log(&[b"! Invalid ogg-comment version, file:  ", path]);
        }
        // Written so that numbers that are none are refused
        if !(params.max_ai_distance >= 0.1 && params.max_distance >= 0.1) {
            return refuse(c"Invalid max distance.", "Invalid max distance: ");
        }
        let rate = info.rate as u32;
        let format = Format::new(channels, rate, decoder.total());
        Some(Facts { name: core::ptr::null(), channels: channels as u32, rate, format, params })
    }

    fn load(&self, name: &[u8], needed: bool) -> (Box<Source>, bool) {
        let id = sound_id(name);
        let path = self.find_file(name, &id);
        let facts = self.read_facts(&path, needed);
        let good = facts.is_some();
        (Source::new(id, path, facts), good)
    }

    /// The name of a sound, or a shorter one after stopping the game.
    fn checked_id(&self, name: &[u8]) -> Vec<u8> {
        if name.len() < NAME_BYTES {
            return sound_id(name);
        }
        self.host.stop(c"The name of a sound is too long:", name);
        sound_id(&name[..NAME_BYTES - 1])
    }

    /// The sound of that name, loaded if need be (`i_create_source`). It stays where it is until [`Files::clear`].
    pub fn get(&self, name: &[u8]) -> NonNull<Source> {
        let id = self.checked_id(name);
        let find = |table: &HashMap<Vec<u8>, Box<Source>>| table.get(&id).map(|s| NonNull::from(&**s));
        if let Some(known) = find(&lock(&self.table)) {
            return known;
        }
        // Not locked meanwhile. If somebody else is faster, that one counts.
        let (source, _) = self.load(&id, true);
        NonNull::from(&**lock(&self.table).entry(id).or_insert(source))
    }

    /// Loads every sound of the game on several threads (`i_create_all_sources`). Returns how many are new.
    pub fn load_all(&self, threads: usize) -> usize {
        let names = self.disk.list(b"$game_sounds$", b"*.ogg");
        let before = lock(&self.table).len();
        let next = AtomicUsize::new(0);
        let work = || {
            while let Some(name) = names.get(next.fetch_add(1, Relaxed)) {
                let id = self.checked_id(name);
                if lock(&self.table).contains_key(&id) {
                    continue;
                }
                if let (source, true) = self.load(&id, false) {
                    lock(&self.table).entry(id).or_insert(source);
                }
            }
        };
        if threads <= 1 {
            work();
        } else {
            std::thread::scope(|scope| (0..threads).for_each(|_| drop(scope.spawn(work))));
        }
        lock(&self.table).len() - before
    }

    /// Forgets everything.
    ///
    /// # Safety
    /// Nobody uses a sound from [`Files::get`] any more.
    pub unsafe fn clear(&self) {
        self.set_cache(0);
        lock(&self.table).clear();
    }

    /// Opens a sound for a voice. Stops the game if the file is not there any more.
    pub fn open(&self, source: &Source) -> Option<Reader> {
        let path = source.path.as_bytes();
        let Some(file) = self.open_sound(path) else {
            self.host.stop(c"Can't open wave file:", path);
            return None;
        };
        // SAFETY: a `Reader` drops the decoder before the file.
        let decoder = Sound::open(unsafe { file.data() }).ok();
        Some(Reader { decoder, _file: file })
    }

    /// Copies decoded sound from byte `offset` on to `out` (`CSoundRender_Emitter::fill_data`). Opens the file if
    /// `reader` does not have it and something has to be decoded.
    pub fn read(&self, source: &Source, reader: &mut Option<Reader>, out: &mut [u8], offset: u32) {
        let mut memory = lock(&self.memory);
        let (Some(Memory { cache, data }), false) = (&mut *memory, source.blocks.is_empty()) else {
            out.fill(0);
            return;
        };
        let count = source.blocks.len() as u32;
        // SAFETY: the table has that many entries and stays until `clear`, which empties the cache first.
        let table = unsafe { NonNull::new_unchecked(Block::raw_get(source.blocks.as_ptr())) };
        split_lines(offset, out.len() as u32, LINE_BYTES, |block, from, bytes, to| {
            // SAFETY: as above
            let (new, line) = unsafe {
                let new = cache.request(table, count, block);
                (new, *table.add((block % count) as usize).as_ptr())
            };
            let line = &mut data[line as usize * LINE_BYTES as usize..][..LINE_BYTES as usize];
            if new {
                if reader.is_none() {
                    *reader = self.open(source);
                }
                if let Some(decoder) = reader.as_mut().and_then(|r| r.decoder.as_mut()) {
                    decode_line(block, source.facts.channels as u16, source.facts.format.bytes_total, decoder, line);
                }
            }
            out[to as usize..][..bytes as usize].copy_from_slice(&line[from as usize..][..bytes as usize]);
        });
    }
}

const _: () = assert!(NAME_BYTES + 4 < PATH_BYTES);

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::c_int;
    use std::cell::RefCell;

    /// 9,768 samples of noise, made by `oracle/sound/engine/sounds.cpp`: a line of the cache and a half.
    const SOUND: &[u8] = include_bytes!("test.ogg");

    static OPEN: AtomicUsize = AtomicUsize::new(0);
    /// The tests count open files, so only one runs at a time.
    static ONE: Mutex<()> = Mutex::new(());

    thread_local!(static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) });

    fn say(text: *const c_char) {
        SAID.with_borrow_mut(|s| s.push(unsafe { CStr::from_ptr(text) }.to_str().unwrap().into()));
    }

    /// The sound with something changed in each page
    fn changed(change: impl Fn(&mut [u8])) -> Vec<u8> {
        let mut sound = SOUND.to_vec();
        let mut at = 0;
        while at < sound.len() {
            let segments = sound[at + 26] as usize;
            let size = 27 + segments + sound[at + 27..at + 27 + segments].iter().map(|&s| s as usize).sum::<usize>();
            let page = &mut sound[at..at + size];
            change(page);
            page[22..26].fill(0);
            let sum = page.iter().fold(0u32, |sum, &byte| {
                (0..8).fold(sum ^ (byte as u32) << 24, |s, _| s << 1 ^ if s >> 31 != 0 { 0x04c1_1db7 } else { 0 })
            });
            page[22..26].copy_from_slice(&sum.to_le_bytes());
            at += size;
        }
        sound
    }

    /// The sound twice, as two with numbers of their own
    fn two_sounds() -> Vec<u8> {
        [SOUND, &changed(|page| page[14] ^= 1)].concat()
    }

    /// The same samples, but fewer or more in a second
    fn at_rate(rate: u32) -> Vec<u8> {
        changed(|page| {
            if page[28..].starts_with(b"\x01vorbis") {
                page[40..44].copy_from_slice(&rate.to_le_bytes());
            }
        })
    }

    /// The game's folder has `s0` to `s199`. Every tenth is two sounds in one file, and `text` is none.
    struct Folder;

    /// Counts as open until it is dropped
    struct Opened(#[allow(dead_code)] Vec<u8>);
    impl Drop for Opened {
        fn drop(&mut self) {
            OPEN.fetch_sub(1, Relaxed);
        }
    }

    impl GameFiles for Folder {
        fn exists(&self, folder: Option<&CStr>, name: &[u8]) -> bool {
            folder.is_none() && name.starts_with(b"G/") && !name.ends_with(b"missing.ogg")
        }
        fn path_in(&self, _: &CStr, name: &[u8]) -> Vec<u8> {
            [b"G/", name].concat()
        }
        fn open(&self, path: &[u8]) -> Option<GameFile> {
            let file = match path {
                b"G/text.ogg" => b"no sound at all".to_vec(),
                b"G/slow.ogg" => at_rate(22050),
                b"G/fast.ogg" => at_rate(48000),
                b"G/odd.ogg" => at_rate(7),
                b"G/nothing.ogg" => return None,
                _ if path.ends_with(b"0.ogg") => two_sounds(),
                _ => SOUND.to_vec(),
            };
            OPEN.fetch_add(1, Relaxed);
            Some(unsafe { GameFile::over(file.as_ptr(), file.len(), Opened(file)) })
        }
        fn list(&self, _: &[u8], _: &[u8]) -> Vec<Vec<u8>> {
            // Two files that are one sound
            (0..400).map(|i| format!("{}{}.ogg", if i < 200 { "s" } else { "S" }, i % 200).into_bytes()).collect()
        }
    }

    unsafe extern "C" fn log(text: *const c_char, _: c_int) {
        say(text)
    }
    unsafe extern "C" fn stop(why: *const c_char, _: *const c_char) {
        say(why)
    }

    fn files() -> Files {
        Files::new(Host { log, stop, ..Host::TEST }, &Folder, true)
    }

    /// The whole sound, decoded in one go
    fn whole() -> Vec<u8> {
        let mut decoder = Sound::open(SOUND).unwrap();
        let mut out = vec![0; decoder.total() as usize * 2];
        let mut at = 0;
        while at < out.len() {
            at += usize::try_from(decoder.read(&mut out[at..])).unwrap();
        }
        out
    }

    #[test]
    fn several_threads_load_each_sound_once() {
        let _one = lock(&ONE);
        let files = files();
        assert_eq!(files.load_all(8), 200);
        assert_eq!(files.load_all(8), 0);
        let first = files.get(b"S7.wav");
        assert_eq!(first, files.get(b"s7"));
        assert_eq!(unsafe { first.as_ref() }.facts.format.bytes_total, 9768 * 2);
        assert_eq!(OPEN.load(Relaxed), 0);
    }

    #[test]
    fn odd_files() {
        let _one = lock(&ONE);
        let files = files();
        files.set_cache(100);
        let said = |name: &[u8]| {
            let source = files.get(name);
            let text = SAID.with_borrow_mut(core::mem::take);
            let mut out = [1u8; 64];
            files.read(unsafe { source.as_ref() }, &mut None, &mut out, 5);
            (unsafe { source.as_ref() }.facts.format.bytes_total, out == [0; 64], text)
        };
        // Two sounds in one file play one after the other
        assert_eq!(said(b"s10"), (2 * 2 * 9768, false, vec![]));
        // These two have always stopped it
        assert_eq!(said(b"text"), (0, true, vec!["Invalid source info:".into()]));
        assert_eq!(said(b"nothing"), (0, true, vec!["Can't open wave file:".into()]));
        assert_eq!(said(&[b'a'; 300]).2[0], "The name of a sound is too long:");
        // Plays another one instead
        let (bytes, silent, text) = said(b"missing");
        assert!(bytes != 0 && !silent && text[0] == "! Can't find sound 'missing'");
        assert_eq!(OPEN.load(Relaxed), 0);
    }

    #[test]
    fn other_sample_rates() {
        let _one = lock(&ONE);
        let mut files = files();
        files.set_cache(100);
        let whole = whole();
        for (name, rate) in [("slow", 22050), ("fast", 48000), ("s1", 44100)] {
            let source = files.get(name.as_bytes());
            let source = unsafe { source.as_ref() };
            let format = source.facts.format;
            assert_eq!((source.facts.rate, format.bytes_total), (rate, 9768 * 2));
            assert_eq!(format.seconds, (9768 * 2) as f32 / (rate * 2) as f32);
            let mut out = vec![1; whole.len()];
            files.read(source, &mut None, &mut out, 0);
            assert!(out == whole);
        }
        SAID.with_borrow_mut(Vec::clear);
        assert_eq!(unsafe { files.get(b"odd").as_ref() }.facts.format.bytes_total, 0);
        files.other_rates = false;
        unsafe { files.clear() };
        assert_eq!(unsafe { files.get(b"slow").as_ref() }.facts.format.bytes_total, 0);
        assert_eq!(unsafe { files.get(b"s1").as_ref() }.facts.format.bytes_total, 9768 * 2);
        let said = SAID.with_borrow_mut(core::mem::take);
        assert_eq!(said, ["! Warning: Invalid source rate: G/odd.ogg", "! Warning: Invalid source rate: G/slow.ogg"]);
    }

    #[test]
    fn reading_in_any_order() {
        let _one = lock(&ONE);
        let files = files();
        let whole = whole();
        assert!(whole.len() as u32 > LINE_BYTES);
        let lines = files.set_cache(20); // three lines for 40 sounds with two each
        assert_eq!(lines, 3);
        let sources: Vec<_> = (1..200).filter(|i| i % 10 != 0).take(40).map(|i| files.get(format!("s{i}").as_bytes())).collect();
        let mut readers: Vec<Option<Reader>> = (0..40).map(|_| None).collect();
        let mut dice = 1u32;
        let mut next = |n: usize| {
            dice = dice.wrapping_mul(1664525).wrapping_add(1013904223);
            (dice >> 8) as usize % n
        };
        for turn in 0..2000 {
            let i = next(40);
            let from = next(whole.len());
            let count = next(whole.len() - from + 1);
            let mut out = vec![1; count];
            files.read(unsafe { sources[i].as_ref() }, &mut readers[i], &mut out, from as u32);
            assert!(out == whole[from..from + count], "turn {turn}");
            match next(50) {
                0 => assert!(files.set_cache(20 + next(100) as u32) >= 3),
                1 => readers[i] = None,
                _ => {}
            }
        }
        let (hits, misses) = files.take_statistics();
        assert!(hits > 100 && misses > 1000, "{hits} {misses}");
        drop(readers);
        assert_eq!(OPEN.load(Relaxed), 0);
        unsafe { files.clear() };
    }
}

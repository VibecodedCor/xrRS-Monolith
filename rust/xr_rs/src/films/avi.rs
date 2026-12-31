//! AVI films, which Windows unpacks with a codec of the player's computer: reading the file, which picture is due,
//! which ones have to be unpacked for it, and the alpha from a second film.
//! Declared for C++ in `src/xrEngine/tntQAVI.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::Fault;
use crate::file_system::game;
use crate::windows_api::{self as api, BitmapHeader, Handle};
use core::ffi::{CStr, c_char, c_void};
use core::ptr::null_mut;
use std::ffi::CString;

/// `AVIINDEXENTRY`
struct Entry {
    flags: u32,
    offset: u32,
    length: u32,
}

impl Entry {
    fn is_key(&self) -> bool {
        self.flags & 0x10 != 0
    }
}

/// What Windows says of a film
#[derive(Clone, Copy)]
struct Info {
    width: u32,
    height: u32,
    count: u32,
    /// Pictures in a second
    rate: f32,
}

fn info(path: &CStr) -> Option<Info> {
    unsafe {
        api::AVIFileInit();
        let mut file = null_mut();
        if api::AVIFileOpenA(&mut file, path.as_ptr().cast(), 0, core::ptr::null()) != 0 {
            return None;
        }
        let mut i = api::AviInfo::default();
        let answer = api::AVIFileInfoA(file, &mut i, size_of::<api::AviInfo>() as i32);
        api::AVIFileRelease(file);
        (answer == 0).then_some(Info { width: i.width, height: i.height, count: i.length, rate: i.rate as f32 / i.scale as f32 })
    }
}

/// The parts of a file: a name, a size and the content, one after the other. Lists have a second name and parts within.
struct Parts<'a> {
    file: &'a [u8],
    at: usize,
}

impl<'a> Parts<'a> {
    /// The next one with this name, on from here. For a list, its content begins with the second name and what
    /// follows is the first part within.
    fn find(&mut self, list: Option<&[u8; 4]>, name: &[u8; 4]) -> Option<&'a [u8]> {
        loop {
            let head = self.file.get(self.at..self.at + 8)?;
            let size = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
            let begin = self.at + 8;
            let is_it = match list {
                None => head[..4] == *name,
                Some(list) => head[..4] == *list && self.file.get(begin..begin + 4)? == name,
            };
            if is_it {
                self.at = if list.is_some() { begin + 4 } else { begin + size.next_multiple_of(2) };
                // RIFF and the outer lists can say anything: only what they hold is read.
                return Some(&self.file[begin..self.file.len().min(begin + size)]).filter(|c| list.is_some() || c.len() == size);
            }
            self.at = begin + size.next_multiple_of(2);
        }
    }
}

/// `ICLocate` and what follows from it
struct Codec {
    /// `BITMAPINFOHEADER` of a packed picture and what else the codec wants to know
    packed: Vec<u32>,
    picture: BitmapHeader,
    handle: Handle,
}

impl Codec {
    fn new(format: &[u8], info: Info) -> Option<Self> {
        let mut packed = vec![0; format.len().max(size_of::<BitmapHeader>()).div_ceil(4)];
        for (to, from) in packed.iter_mut().zip(format.chunks(4)) {
            let mut four = [0; 4];
            four[..from.len()].copy_from_slice(from);
            *to = u32::from_le_bytes(four);
        }
        let mut picture = BitmapHeader {
            size: size_of::<BitmapHeader>() as u32,
            width: info.width as i32,
            height: info.height as i32,
            planes: 1,
            bits: 32,
            image_size: info.width * info.height * 4,
            ..Default::default()
        };
        const FAST_DECOMPRESS: u16 = 3;
        let handle = unsafe { api::ICLocate(u32::from_le_bytes(*b"vidc"), 0, packed.as_mut_ptr().cast(), &mut picture, FAST_DECOMPRESS) };
        if handle.is_null() {
            return None;
        }
        let mut codec = Self { packed, picture, handle };
        (codec.begin() == 0).then_some(codec)
    }

    fn begin(&mut self) -> isize {
        const DECOMPRESS_BEGIN: u32 = 0x400c;
        unsafe { api::ICSendMessage(self.handle, DECOMPRESS_BEGIN, self.packed.as_mut_ptr() as usize, &raw mut self.picture as usize) }
    }

    /// Whether the codec did it
    fn unpack(&mut self, flags: u32, data: &[u8], to: &mut [u32]) -> bool {
        self.packed[5] = data.len() as u32; // biSizeImage
        let empty = if data.is_empty() { api::ICDECOMPRESS_NULLFRAME } else { 0 };
        let data = data.as_ptr().cast_mut().cast::<c_void>();
        unsafe { api::ICDecompress(self.handle, flags | empty, self.packed.as_mut_ptr().cast(), data, &mut self.picture, to.as_mut_ptr().cast()) == 0 }
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        const DECOMPRESS_END: u32 = 0x400e;
        unsafe {
            api::ICSendMessage(self.handle, DECOMPRESS_END, 0, 0);
            api::ICClose(self.handle);
        }
    }
}

/// `CAviPlayerCustom`: a film, and maybe a second one whose brightness is the alpha of the first
pub struct Avi {
    alpha: Option<Box<Avi>>,
    info: Info,
    codec: Codec,
    /// The pictures as they are in the file, after the word "movi"
    data: Vec<u8>,
    index: Vec<Entry>,
    picture: Vec<u32>,
    current: Option<u32>,
    /// When the film began. 0: it has not.
    start: u32,
}

impl Avi {
    fn open(file: &[u8], path: &CStr, alpha: Option<Box<Avi>>) -> Result<Self, Fault> {
        let mut parts = Parts { file, at: 0 };
        parts.find(Some(b"RIFF"), b"AVI ").ok_or(c"it is no AVI")?;
        parts.find(Some(b"LIST"), b"hdrl").ok_or(c"it has no header")?;
        parts.find(Some(b"LIST"), b"strl").ok_or(c"it has no stream")?;
        parts.find(None, b"strh").ok_or(c"its stream has no header")?;
        let format = parts.find(None, b"strf").ok_or(c"its stream has no format")?;
        let info = info(path).ok_or(c"Windows cannot open it")?;
        if info.width == 0 || info.height == 0 || info.count == 0 {
            return Err(c"it has no pictures");
        }
        if alpha.as_ref().is_some_and(|a| (a.info.width, a.info.height) != (info.width, info.height)) {
            return Err(c"its alpha has another size");
        }
        let pixels = (info.width as usize).checked_mul(info.height as usize).filter(|n| *n < 1 << 28).ok_or(c"it is too large")?;
        let codec = Codec::new(format, info).ok_or(c"there is no codec for it")?;
        let data = parts.find(Some(b"LIST"), b"movi").ok_or(c"its pictures are missing")?;
        // If the file ends in it there is no index either.
        let size = u32::from_le_bytes(file[parts.at - 8..][..4].try_into().unwrap()) as usize;
        parts.at += size.saturating_sub(4).next_multiple_of(2);
        let index = parts.find(None, b"idx1").ok_or(c"it has no index")?;
        let number = |entry: &[u8], at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap());
        let index = index.chunks_exact(16).map(|e| Entry { flags: number(e, 4), offset: number(e, 8), length: number(e, 12) });
        Ok(Self { alpha, info, codec, data: data.to_vec(), index: index.collect(), picture: vec![0; pixels], current: None, start: 0 })
    }

    /// `CalcFrame`: the picture for a moment, in milliseconds
    fn due(&mut self, clock: u32) -> u32 {
        if self.start == 0 {
            self.start = clock.wrapping_sub(1);
        }
        let passed = clock.wrapping_sub(self.start);
        (passed as f32 * self.info.rate / 1000.0).floor() as i64 as u32 % self.info.count
    }

    /// Unpacks one of the pictures. A number that the index does not have, or that is nowhere in the file, changes nothing.
    fn unpack(&mut self, number: u32, flags: u32) -> bool {
        let Some(entry) = self.index.get(number as usize) else { return false };
        let begin = entry.offset as usize + 8;
        let Some(data) = self.data.get(begin..begin + entry.length as usize) else { return false };
        self.codec.unpack(flags, data, &mut self.picture)
    }

    /// `PreRoll`: what a picture builds on, from the last one that needs no other or from the one that is there already
    fn unpack_before(&mut self, wanted: u32) {
        const QUICKLY: u32 = api::ICDECOMPRESS_PREROLL | api::ICDECOMPRESS_HURRYUP;
        if wanted == 0 {
            return;
        }
        let before = (1..wanted.min(self.index.len() as u32)).rev();
        let first = before.map(|i| (i, self.index[i as usize].is_key())).find(|&(i, is_key)| is_key || self.current == Some(i));
        let start = match first {
            Some((i, false)) => i + 1,
            Some((i, true)) => {
                self.unpack(i, QUICKLY);
                i + 1
            }
            None => {
                self.unpack(0, QUICKLY);
                1
            }
        };
        for i in start..wanted {
            self.unpack(i, QUICKLY | api::ICDECOMPRESS_NOTKEYFRAME);
        }
    }

    /// `GetFrame`: goes on to the picture of a moment
    fn show(&mut self, clock: u32) {
        let due = self.due(clock);
        if self.current == Some(due) {
            return;
        }
        let is_key = self.index.get(due as usize).is_none_or(Entry::is_key);
        if !is_key && due.checked_sub(1) != self.current {
            self.unpack_before(due);
        }
        self.current = Some(due);
        if self.unpack(due, if is_key { 0 } else { api::ICDECOMPRESS_NOTKEYFRAME }) {
            if let Some(alpha) = &mut self.alpha {
                alpha.show(clock);
                add_alpha(&mut self.picture, &alpha.picture);
            }
        }
    }
}

/// The brightness of a second film becomes the alpha.
fn add_alpha(to: &mut [u32], from: &[u32]) {
    for (to, &from) in to.iter_mut().zip(from) {
        let [b, g, r, _] = from.to_le_bytes().map(u32::from);
        *to = *to & 0x00ff_ffff | ((r + g + b) / 3) << 24;
    }
}

// ---- for C++ ----

fn open(path: &CStr, alpha: Option<Box<Avi>>) -> Result<Box<Avi>, Fault> {
    let file = game::files().open(path.to_bytes()).ok_or(c"there is no such file")?;
    Avi::open(&file, path, alpha).map(Box::new)
}

/// A film, and if there is a file with `_alpha` behind its name that for its alpha. Null if one of them cannot be played; `log` gets a line
/// about it then.
///
/// # Safety
/// `path` is a text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_avi_open(path: *const c_char, log: unsafe extern "C" fn(*const c_char)) -> *mut Avi {
    let path = unsafe { CStr::from_ptr(path) };
    let try_open = |path: &CStr, alpha| {
        open(path, alpha).map_err(|why| {
            let line = [b"! Can't play film '", path.to_bytes(), b"' (", why.to_bytes(), b")\0"].concat();
            unsafe { log(line.as_ptr().cast()) }
        })
    };
    let second = CString::new([path.to_bytes(), b"_alpha"].concat()).unwrap_or_default();
    let alpha = if game::files().exists(None, second.as_bytes()) { try_open(&second, None).map(Some) } else { Ok(None) };
    alpha.and_then(|alpha| try_open(path, alpha)).map_or(null_mut(), Box::into_raw)
}

/// # Safety
/// `film` is from [`xr_rs_avi_open`] and not used any more, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_avi_free(film: *mut Avi) {
    if !film.is_null() {
        drop(unsafe { Box::from_raw(film) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_avi_size(film: &Avi, width: &mut u32, height: &mut u32) {
    (*width, *height) = (film.info.width, film.info.height);
}

/// Whether another picture is due
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_avi_is_due(film: &mut Avi, clock: u32) -> bool {
    Some(film.due(clock)) != film.current
}

/// The picture for this moment, as many pixels as the film has. It stays until the next call.
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_avi_picture(film: &mut Avi, clock: u32) -> *const u32 {
    film.show(clock);
    film.picture.as_ptr()
}

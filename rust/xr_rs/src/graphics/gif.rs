//! Animated textures: reads a GIF file and puts its pictures together. Written from the description of the format
//! (<https://www.w3.org/Graphics/GIF/spec-gif89a.txt>). How the parts are laid over each other is that of
//! the C++ that was here. `graphics/textures.rs` shows them; only rigs ask from C++.

use crate::file_system::game;
use core::ffi::{c_char, CStr};

/// Milliseconds, for a picture that says none
const USUAL_DELAY: u32 = 10;

/// What a part does with the picture when it has been shown (`DISPOSE_BACKGROUND`)
const EMPTIES_ITS_PLACE: u8 = 2;

pub struct Picture {
    /// Red, green, blue and alpha, a byte each
    pub pixels: Vec<u32>,
    pub delay: u32,
}

pub struct Gif {
    pub width: u32,
    pub height: u32,
    pub pictures: Vec<Picture>,
}

type Fault = &'static CStr;

/// The rest of the file
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Fault> {
        let (head, rest) = self.0.split_at_checked(count).ok_or(c"the file ends too early")?;
        self.0 = rest;
        Ok(head)
    }

    fn numbers<const N: usize>(&mut self) -> Result<[u32; N], Fault> {
        let bytes = self.take(N * 2)?;
        Ok(core::array::from_fn(|i| u32::from(bytes[i * 2]) | u32::from(bytes[i * 2 + 1]) << 8))
    }

    fn byte(&mut self) -> Result<u8, Fault> {
        Ok(self.take(1)?[0])
    }

    /// Data comes in pieces of up to 255 bytes. An empty one is the end.
    fn piece(&mut self) -> Result<Option<&'a [u8]>, Fault> {
        let size = self.byte()? as usize;
        Ok(if size == 0 { None } else { Some(self.take(size)?) })
    }

    /// The colors, if `flags` say that there are any
    fn palette(&mut self, flags: u8) -> Result<Option<&'a [[u8; 3]]>, Fault> {
        if flags & 0x80 == 0 {
            return Ok(None);
        }
        Ok(Some(self.take(3 << ((flags & 7) + 1))?.as_chunks().0))
    }
}

/// Numbers of up to 12 bits, from the pieces that hold them
struct Codes<'a, 'b> {
    file: &'b mut Bytes<'a>,
    piece: &'a [u8],
    bits: u32,
    count: u32,
}

impl Codes<'_, '_> {
    fn next(&mut self, size: u32) -> Result<usize, Fault> {
        while self.count < size {
            if self.piece.is_empty() {
                self.piece = self.file.piece()?.ok_or(c"a picture ends too early")?;
            }
            self.bits |= u32::from(self.piece[0]) << self.count;
            self.count += 8;
            self.piece = &self.piece[1..];
        }
        let code = self.bits & ((1 << size) - 1);
        self.bits >>= size;
        self.count -= size;
        Ok(code as usize)
    }
}

/// Unpacks `count` pixels. What follows them belongs to nobody.
fn unpack(file: &mut Bytes, count: usize) -> Result<Vec<u8>, Fault> {
    const ROOM: usize = 1 << 12;
    let least = u32::from(file.byte()?);
    if least > 8 {
        return Err(c"the packed numbers have an odd size");
    }
    let (clear, end) = (1usize << least, (1usize << least) + 1);
    let mut codes = Codes { file, piece: &[], bits: 0, count: 0 };
    let mut out: Vec<u8> = Vec::with_capacity(count);
    // Each code from end + 1 on is a run that has been written already, and the pixel behind it.
    let mut runs: Vec<(usize, usize)> = Vec::with_capacity(ROOM); // from, length
    let mut size = least + 1;
    let mut before: Option<(usize, usize)> = None;
    while out.len() < count {
        let code = codes.next(size)?;
        if code == clear {
            runs.clear();
            size = least + 1;
            before = None;
            continue;
        }
        if code == end {
            return Err(c"a picture ends too early");
        }
        let from = out.len();
        if code < clear {
            out.push(code as u8);
        } else {
            let known = runs.get(code - end - 1).copied();
            // The run that begins with this very code
            let begun = before.filter(|_| code - end - 1 == runs.len() && end + 1 + runs.len() < ROOM).map(|(at, length)| (at, length + 1));
            let (at, length) = known.or(begun).ok_or(c"the packed pixels are damaged")?;
            for i in at..at + length {
                out.push(out[i]);
            }
        }
        if let Some((at, length)) = before.filter(|_| end + 1 + runs.len() < ROOM) {
            runs.push((at, length + 1));
        }
        before = Some((from, out.len() - from));
        if end + 1 + runs.len() + 1 > 1 << size && size < 12 {
            size += 1;
        }
    }
    while file.piece()?.is_some() {}
    out.truncate(count);
    Ok(out)
}

/// The row of a picture that comes as number `n`. Interlaced ones have every eighth row first.
fn row(n: usize, height: usize, is_interlaced: bool) -> usize {
    if !is_interlaced {
        return n;
    }
    let mut n = n;
    for (first, step) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
        let rows = height.saturating_sub(first).div_ceil(step);
        if n < rows {
            return first + n * step;
        }
        n -= rows;
    }
    height
}

/// What is said of the next part
struct About {
    delay: u32,
    /// The pixels with this number leave what is there.
    clear: Option<u8>,
}

/// A part of the whole picture
#[derive(Clone, Copy, Default)]
struct Place {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
}

pub fn read(file: &[u8]) -> Result<Gif, Fault> {
    let mut file = Bytes(file);
    if file.take(6)?[..3] != *b"GIF" {
        return Err(c"it is no GIF");
    }
    let [width, height] = file.numbers()?;
    let flags = file.take(3)?[0];
    let shared = file.palette(flags)?;
    if u64::from(width) * u64::from(height) * 4 > u64::from(u32::MAX) {
        return Err(c"it is too large");
    }
    let mut picture = vec![0u32; width as usize * height as usize];
    let mut pictures: Vec<Picture> = Vec::new();

    let mut about = None;
    // What the part before the last one, and the last one, do when they have been shown
    let (mut before, mut then) = (0, 0);
    let mut place = Place::default();
    loop {
        match file.byte()? {
            b'!' => {
                let kind = file.byte()?;
                while let Some(piece) = file.piece()? {
                    if let (0xf9, &[flags, low, high, clear]) = (kind, piece) {
                        let delay = (u32::from(low) | u32::from(high) << 8) * 10;
                        about = Some(About { delay: if delay == 0 { USUAL_DELAY } else { delay }, clear: (flags & 1 != 0).then_some(clear) });
                        before = core::mem::replace(&mut then, flags >> 2 & 7);
                    }
                }
            }
            b',' => {
                let about = about.take().unwrap_or_else(|| {
                    then = 0;
                    About { delay: USUAL_DELAY, clear: None }
                });
                let [left, top, across, down] = file.numbers::<4>()?.map(|n| n as usize);
                let flags = file.byte()?;
                let own = file.palette(flags)?;
                if !pictures.is_empty() && before == EMPTIES_ITS_PLACE {
                    for y in place.top..place.top + place.height {
                        picture[y * width as usize + place.left..][..place.width].fill(0);
                    }
                }
                if left + across > width as usize || top + down > height as usize {
                    return Err(c"a part of it is outside of the picture");
                }
                let palette = own.or(shared).ok_or(c"a part of it has no colors")?;
                place = Place { left, top, width: across, height: down };
                let pixels = unpack(&mut file, across * down)?;
                for (n, from) in pixels.chunks_exact(across.max(1)).enumerate() {
                    let y = top + row(n, down, flags & 0x40 != 0);
                    for (to, &number) in picture[y * width as usize + left..].iter_mut().zip(from) {
                        if let (true, Some(&[r, g, b])) = (Some(number) != about.clear, palette.get(number as usize)) {
                            *to = u32::from_le_bytes([r, g, b, 0xff]);
                        }
                    }
                }
                pictures.push(Picture { pixels: picture.clone(), delay: about.delay });
            }
            b';' => return Ok(Gif { width, height, pictures }),
            _ => return Err(c"there is something that no GIF has"),
        }
    }
}

// ---- for C++ ----

/// Null if the file cannot be read. `fault` then says why.
///
/// # Safety
/// `path` is a text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_gif_read(path: *const c_char, fault: &mut *const c_char) -> *mut Gif {
    let file = game::files().open(unsafe { CStr::from_ptr(path) }.to_bytes());
    match file.ok_or(c"there is no such file").and_then(|file| read(&file)) {
        Ok(gif) => Box::into_raw(Box::new(gif)),
        Err(why) => {
            *fault = why.as_ptr();
            core::ptr::null_mut()
        }
    }
}

/// # Safety
/// `gif` is from [`xr_rs_gif_read`] and not used any more, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_gif_free(gif: *mut Gif) {
    if !gif.is_null() {
        drop(unsafe { Box::from_raw(gif) });
    }
}

/// How many pictures there are
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_gif_size(gif: &Gif, width: &mut u32, height: &mut u32) -> u32 {
    (*width, *height) = (gif.width, gif.height);
    gif.pictures.len() as u32
}

/// The pixels of a picture, for as long as the GIF is there
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_gif_picture(gif: &Gif, number: u32, delay: &mut u32) -> *const u32 {
    let picture = &gif.pictures[number as usize];
    *delay = picture.delay;
    picture.pixels.as_ptr()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows() {
        for height in 1..40 {
            let mut rows: Vec<usize> = (0..height).map(|n| row(n, height, true)).collect();
            rows.sort_unstable();
            assert!(rows.into_iter().eq(0..height));
        }
        assert_eq!([0, 1, 2, 3, 4, 5].map(|n| row(n, 10, true)), [0, 8, 4, 2, 6, 1]);
    }

    #[test]
    fn a_small_one() {
        // Two pixels: number 1, then number 0, of a palette of red and green
        let file = b"GIF89a\x02\0\x01\0\x80\0\0\xff\0\0\0\xff\0,\0\0\0\0\x02\0\x01\0\0\x02\x02\x0c\x0a\0;";
        let gif = read(file).unwrap();
        assert_eq!((gif.pictures[0].pixels.as_slice(), gif.pictures[0].delay), (&[0xff00_ff00, 0xff00_00ff][..], 10));
        for end in 0..file.len() {
            assert!(read(&file[..end]).is_err());
        }
    }
}

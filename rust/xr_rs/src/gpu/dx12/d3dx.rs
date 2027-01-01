//! Files of pictures that are more than a plain one: cubes, deep ones, and formats that Direct3D 12 does not have. With Direct3D 11
//! Microsoft's D3DX reads them. It only works with a device of Direct3D 11, so here they are read by ourselves.
//! Writing files is in [`picture_files`](super::picture_files).
//!
//! Not yet: smaller sizes of the nearest pixel.

use super::card_memory::pixel_bytes;
use super::card_pictures::make as make_picture;
use super::objects::{Answer, Device1, Object};
use super::picture::{Form, Pixels};
use super::texture_load::{Info, ThroughD3dx, Wish};
use core::ffi::{c_void, CStr};

pub use super::picture_files::remake;
pub(crate) use super::picture_files::save;

/// `E_FAIL`
const DAMAGED: Answer = 0x8000_4005_u32 as i32;

/// # Safety
/// The objects are living ones.
pub unsafe fn make_levels(context: Object, picture: Object) {
    super::line::line(context).make_mips(picture);
}

/// How pixels are in the file
#[derive(Clone, Copy, PartialEq, Debug)]
enum Stored {
    /// As the graphics card wants them: in blocks of 4 by 4, so many bytes each, or one by one
    Blocks(usize),
    Plain(usize),
    /// So many bytes, and where red, green, blue and alpha are in them. They become R8G8B8A8.
    Masks(usize, [u32; 4]),
}
#[derive(Debug)]
struct File {
    size: [u32; 3],
    levels: u32,
    slices: u32,
    is_cube: bool,
    is_deep: bool,
    format: u32,
    stored: Stored,
    /// Where the pixels begin
    at: usize,
}
fn of_format(format: u32) -> Option<Stored> {
    Some(match format {
        70..=72 | 79..=81 => Stored::Blocks(8),
        73..=78 | 82..=84 | 94..=99 => Stored::Blocks(16),
        _ => match pixel_bytes(format) {
            0 => return None,
            bytes => Stored::Plain(bytes as usize),
        },
    })
}
impl File {
    fn read(file: &[u8]) -> Option<Self> {
        let word = |i: usize| Some(u32::from_le_bytes(file.get(4 * i..4 * i + 4)?.try_into().unwrap()));
        if word(0)? != u32::from_le_bytes(*b"DDS ") || word(1)? != 124 {
            return None;
        }
        let (mut is_cube, is_deep) = (word(28)? & 0x200 != 0, word(28)? & 0x20_0000 != 0);
        let mut to_at = 128;
        let (mut slices, mut deep) = (1, is_deep);
        let (kind, code) = (word(20)?, word(21)?);
        let (format, stored) = if kind & 4 != 0 {
            let format = match &code.to_le_bytes() {
                b"DXT1" => 71,
                b"DXT2" | b"DXT3" => 74,
                b"DXT4" | b"DXT5" => 77,
                b"ATI1" | b"BC4U" => 80,
                b"BC4S" => 81,
                b"ATI2" | b"BC5U" => 83,
                b"BC5S" => 84,
                b"DX10" => {
                    to_at = 148;
                    is_cube = word(34)? & 4 != 0;
                    deep = word(33)? == 4;
                    slices = word(35)?.max(1);
                    word(32)?
                }
                _ => match code {
                    36 => 11,
                    110 => 13,
                    111 => 54,
                    112 => 34,
                    113 => 10,
                    114 => 41,
                    115 => 16,
                    116 => 2,
                    _ => return None,
                },
            };
            (format, of_format(format)?)
        } else {
            let (bits, mut masks) = (word(22)?, [word(23)?, word(24)?, word(25)?, word(26)?]);
            if kind & 1 == 0 {
                masks[3] = if kind & 2 != 0 { word(26)? } else { 0 }; // only alpha, or none
            }
            if kind & 0x2_0000 != 0 {
                (masks[1], masks[2]) = (masks[0], masks[0]); // gray
            }
            if kind & 0x8_0000 != 0 {
                (match bits { 16 => 51, 32 => 31, _ => return None }, Stored::Plain(bits as usize / 8))
            } else if bits == 8 && masks[3] == 0 {
                (61, Stored::Plain(1))
            } else {
                (28, Stored::Masks((bits as usize / 8).clamp(1, 4), masks))
            }
        };
        let size = [word(4)?, word(3)?, if deep { word(6)?.max(1) } else { 1 }];
        if size.contains(&0) || size[0] > 16384 || size[1] > 16384 || size[2] > 2048 {
            return None;
        }
        let levels = word(7)?.clamp(1, 32 - size.iter().max().unwrap().leading_zeros());
        Some(Self { size, levels, slices: slices * if is_cube { 6 } else { 1 }, is_cube, is_deep: deep, format, stored, at: to_at })
    }
    /// The bytes of a row and how many rows, of a size of it
    fn rows(&self, level: u32) -> [usize; 3] {
        let [w, h, d] = self.size.map(|side| (side >> level).max(1) as usize);
        match self.stored {
            Stored::Blocks(bytes) => [w.div_ceil(4) * bytes, h.div_ceil(4), d],
            Stored::Plain(bytes) | Stored::Masks(bytes, _) => [w * bytes, h, d],
        }
    }
}
/// One colour of a pixel, as a number from 0 to 255
fn part(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let most = mask >> mask.trailing_zeros();
    ((u64::from((pixel & mask) >> mask.trailing_zeros()) * 255 + u64::from(most) / 2) / u64::from(most)) as u8
}
fn with_all_colours(from: &[u8], bytes: usize, masks: [u32; 4]) -> Vec<u8> {
    let mut to = Vec::with_capacity(from.len() / bytes * 4);
    for pixel in from.chunks_exact(bytes) {
        let pixel = pixel.iter().rev().fold(0, |all, &b| all << 8 | u32::from(b));
        let [r, g, b, a] = masks;
        to.extend([part(pixel, r), part(pixel, g), part(pixel, b), if a == 0 { 255 } else { part(pixel, a) }]);
    }
    to
}

/// What is in a file
/// # Safety
/// The file has so many bytes.
pub unsafe fn look(_me: &mut ThroughD3dx, file: *const c_void, size: u32) -> Result<Info, Answer> {
    let file = File::read(core::slice::from_raw_parts(file.cast(), size as usize)).ok_or(DAMAGED)?;
    Ok(Info { width: file.size[0], height: file.size[1], levels: file.levels, is_cube: file.is_cube })
}
/// The picture of a file, after [`look`]. If it fails: the answer, and why the graphics card is gone if it is
/// # Safety
/// The file has so many bytes, and the device is there.
pub unsafe fn make(me: &ThroughD3dx, _device: Device1, file: *const c_void, size: u32, wish: &Wish) -> Result<Object, [Answer; 2]> {
    let bytes = core::slice::from_raw_parts(file.cast::<u8>(), size as usize);
    let Some(picture) = read(bytes, wish.first) else {
        super::pipelines::refused(&format!("the file {}", if me.path.is_null() { c"" } else { CStr::from_ptr(me.path) }.to_string_lossy()));
        return Err([DAMAGED, 0]);
    };
    let pixels: Vec<Pixels> = picture.parts.iter().map(|(data, row, rows)| Pixels { data: data.as_ptr(), row: *row, slice: row * rows }).collect();
    let mut to = core::ptr::null_mut();
    let answer = make_picture(picture.form, &pixels, &mut to);
    if answer < 0 { Err([answer, 0]) } else { Ok(to) }
}
struct Whole<'a> {
    form: Form,
    /// For each slice its sizes: the pixels, the bytes of a row, and the rows
    parts: Vec<(std::borrow::Cow<'a, [u8]>, usize, usize)>,
}
/// Without so many of the largest sizes. A cube always has all.
fn read(bytes: &[u8], first: u32) -> Option<Whole<'_>> {
    let file = File::read(bytes)?;
    let first = if file.is_cube { 0 } else { first.min(file.levels - 1) };
    let (mut at, mut parts) = (file.at, Vec::new());
    for _ in 0..file.slices {
        for level in 0..file.levels {
            let [row, rows, depth] = file.rows(level);
            let data = bytes.get(at..at + row * rows * depth)?;
            at += data.len();
            if level >= first {
                parts.push(match file.stored {
                    Stored::Masks(each, masks) => (with_all_colours(data, each, masks).into(), row / each * 4, rows),
                    _ => (data.into(), row, rows),
                });
            }
        }
    }
    let mut size = file.size;
    for side in &mut size[..if file.is_deep { 3 } else { 2 }] {
        *side = (*side >> first).max(1);
    }
    if matches!(file.stored, Stored::Blocks(_)) {
        // The largest size has to have whole blocks.
        (size[0], size[1]) = (size[0].next_multiple_of(4), size[1].next_multiple_of(4));
    }
    let form = Form { size, is_deep: file.is_deep, slices: file.slices, is_cube: file.is_cube, mips: file.levels - first, format: file.format, ..Form::FLAT };
    Some(Whole { form, parts })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: [u32; 3], levels: u32, caps: u32, [kind, code, bits, r, g, b, a]: [u32; 7], data: usize) -> Vec<u8> {
        let mut words = [0u32; 32];
        words[0] = u32::from_le_bytes(*b"DDS ");
        (words[1], words[3], words[4], words[6], words[7], words[19]) = (124, size[1], size[0], size[2], levels, 32);
        (words[20], words[21], words[22], words[23], words[24], words[25], words[26], words[28]) = (kind, code, bits, r, g, b, a, caps);
        let mut to: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        to.extend((0..data).map(|i| i as u8));
        to
    }

    #[test]
    fn cubes_deep_ones_and_old_formats() {
        let cube = file([8, 8, 0], 2, 0xFE00, [4, u32::from_le_bytes(*b"DXT1"), 0, 0, 0, 0, 0], 6 * (32 + 8));
        let whole = read(&cube, 1).unwrap();
        assert_eq!((whole.form.slices, whole.form.mips, whole.form.format, whole.parts.len(), whole.parts[2].0[0]), (6, 2, 71, 12, 40));
        let deep = file([4, 4, 4], 1, 0x20_0000, [0x41, 0, 32, 0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000], 256);
        let whole = read(&deep, 0).unwrap();
        assert_eq!((whole.form.size, whole.form.is_deep, whole.form.format, &whole.parts[0].0[..4]), ([4, 4, 4], true, 28, &[2, 1, 0, 3][..]));
        let old = file([2, 1, 0], 1, 0, [0x40, 0, 16, 0xF800, 0x7E0, 0x1F, 0], 0);
        let old = [old, vec![0, 0xF8, 0x1F, 0]].concat();
        assert_eq!(&read(&old, 0).unwrap().parts[0].0[..], [255, 0, 0, 255, 0, 0, 255, 255]);
        assert!(read(&cube[..200], 0).is_none() && read(b"no picture", 0).is_none());
    }
}

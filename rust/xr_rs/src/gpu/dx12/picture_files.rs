//! Files of pictures: PNG, JPG and BMP, which Windows writes, and DDS, which is made here. Microsoft's D3DX did it with Direct3D 11.

use super::card_orders::Orders;
use super::objects::{Answer, Device1, Id, Object};
use super::read_back;
use super::thing;
use crate::gpu::objects::{id, PictureFactory, PictureFile, PictureFrame, Stream};
use crate::graphics::screenshot::Kind;
use crate::graphics::shader_compile::Blob;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::sync::{Mutex, PoisonError};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCreateBlob;

/// `E_INVALIDARG`
const WRONG: Answer = 0x8007_0057_u32 as i32;
const RGBA8: u32 = 28;
const BGRA8: u32 = 87;
const BC1: u32 = 71;
const BC3: u32 = 77;

/// Pixels with red first
#[derive(Clone)]
struct Pixels {
    size: [usize; 2],
    all: Vec<[u8; 4]>,
}
/// # Safety
/// For all of these: the objects are living ones, or null.
unsafe fn pixels(context: Object, picture: Object) -> Result<Pixels, Answer> {
    let look = read_back::look(picture);
    if !matches!(look.format, RGBA8 | BGRA8) {
        return Err(WRONG);
    }
    let copy = read_back::for_picture(Device1::NONE, picture)?;
    Orders::new(context).copy_first(copy.0, picture);
    let there = read_back::wait(context, copy.0)?;
    let size = look.size.map(|side| side as usize);
    let mut all = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        all.extend_from_slice(core::slice::from_raw_parts(there.data.add(y * there.row as usize).cast::<[u8; 4]>(), size[0]));
    }
    if look.format == BGRA8 {
        all.iter_mut().for_each(|p| p.swap(0, 2));
    }
    Ok(Pixels { size, all })
}

// ---- another size ----

/// For each new pixel of a row: the first old one, and how much of it and of those after it
fn weights(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = from as f32 / to as f32;
    let reach = scale.max(1.0);
    let of_one = |i: usize| {
        let middle = (i as f32 + 0.5) * scale - 0.5;
        let first = (middle - reach).ceil().max(0.0) as usize;
        let last = ((middle + reach).floor() as usize).min(from - 1);
        let parts: Vec<f32> = (first..=last).map(|x| (1.0 - (x as f32 - middle).abs() / reach).max(0.0)).collect();
        let sum: f32 = parts.iter().sum();
        (first, parts.iter().map(|p| p / sum).collect())
    };
    (0..to).map(of_one).collect()
}
fn resized(from: &Pixels, size: [usize; 2]) -> Pixels {
    if from.size == size {
        return from.clone();
    }
    let sum = |parts: &[f32], at: &dyn Fn(usize) -> [f32; 4]| {
        let mut to = [0.0; 4];
        for (i, part) in parts.iter().enumerate() {
            to.iter_mut().zip(at(i)).for_each(|(to, p)| *to += p * part);
        }
        to
    };
    let (across, down) = (weights(from.size[0], size[0]), weights(from.size[1], size[1]));
    let narrow: Vec<[f32; 4]> = from.all.chunks_exact(from.size[0]).flat_map(|row| across.iter().map(move |(first, parts)| sum(parts, &|i| row[first + i].map(f32::from)))).collect();
    let all = down.iter().flat_map(|(first, parts)| (0..size[0]).map(|x| sum(parts, &|i| narrow[(first + i) * size[0] + x]).map(|p| (p + 0.5) as u8)).collect::<Vec<_>>()).collect();
    Pixels { size, all }
}

// ---- blocks of 4 by 4 pixels ----

fn packed(color: [f32; 3]) -> u16 {
    let part = |i: usize, most: f32| (color[i].clamp(0.0, 255.0) / 255.0 * most + 0.5) as u16;
    part(0, 31.0) << 11 | part(1, 63.0) << 5 | part(2, 31.0)
}
fn unpacked(color: u16) -> [f32; 3] {
    [f32::from(color >> 11) * 255.0 / 31.0, f32::from(color >> 5 & 63) * 255.0 / 63.0, f32::from(color & 31) * 255.0 / 31.0]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
/// Two colours, and for each pixel which of them or of the two between them
fn colors(block: &[[u8; 4]; 16]) -> [u8; 8] {
    let points = block.map(|p| [p[0], p[1], p[2]].map(f32::from));
    let middle = points.iter().fold([0.0; 3], |sum, p| core::array::from_fn(|i| sum[i] + p[i] / 16.0));
    let away = points.map(|p| [p[0] - middle[0], p[1] - middle[1], p[2] - middle[2]]);
    // The direction in which they differ most
    let mut along = away.into_iter().max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b))).unwrap();
    for _ in 0..4 {
        let next = away.iter().fold([0.0; 3], |sum: [f32; 3], p| core::array::from_fn(|i| sum[i] + p[i] * dot(*p, along)));
        let length = dot(next, next).sqrt();
        if length < 1e-3 {
            break;
        }
        along = next.map(|n| n / length);
    }
    let length = dot(along, along).max(1e-6);
    let places = away.map(|p| dot(p, along) / length);
    let (least, most) = places.iter().fold((0f32, 0f32), |(a, b), p| (a.min(*p), b.max(*p)));
    let at = |place: f32| packed(core::array::from_fn(|i| middle[i] + along[i] * place));
    let (mut first, mut second) = (at(most), at(least));
    if first < second {
        (first, second) = (second, first);
    }
    let mut which = 0u32;
    // If both are the same, every pixel is the first: then the order would mean three colours and nothing.
    if first != second {
        let (a, b) = (unpacked(first), unpacked(second));
        let all: [[f32; 3]; 4] = [a, b, core::array::from_fn(|i| (2.0 * a[i] + b[i]) / 3.0), core::array::from_fn(|i| (a[i] + 2.0 * b[i]) / 3.0)];
        for (i, p) in points.iter().enumerate() {
            let far = |c: [f32; 3]| (0..3).map(|i| (p[i] - c[i]) * (p[i] - c[i])).sum::<f32>();
            let best = (0..4).min_by(|a, b| far(all[*a]).total_cmp(&far(all[*b]))).unwrap();
            which |= (best as u32) << (2 * i);
        }
    }
    let mut to = [0; 8];
    to[..2].copy_from_slice(&first.to_le_bytes());
    to[2..4].copy_from_slice(&second.to_le_bytes());
    to[4..].copy_from_slice(&which.to_le_bytes());
    to
}
fn alphas(block: &[[u8; 4]; 16]) -> [u8; 8] {
    let (most, least) = (block.iter().map(|p| p[3]).max().unwrap(), block.iter().map(|p| p[3]).min().unwrap());
    let mut which = 0u64;
    if most != least {
        for (i, p) in block.iter().enumerate() {
            // Steps from the most to the least. The least has number 1, those between begin at 2.
            let step = (f32::from(most - p[3]) * 7.0 / f32::from(most - least) + 0.5) as u64;
            which |= (match step { 0 => 0, 7 => 1, between => between + 1 }) << (3 * i);
        }
    }
    let mut to = (which << 16).to_le_bytes();
    (to[0], to[1]) = (most, least);
    to
}
fn stored(p: &Pixels, format: u32, to: &mut Vec<u8>) {
    if format == RGBA8 {
        return to.extend(p.all.iter().flatten());
    }
    let [width, height] = p.size;
    for (top, left) in (0..height).step_by(4).flat_map(|y| (0..width).step_by(4).map(move |x| (y, x))) {
        let block = core::array::from_fn(|i| p.all[(top + i / 4).min(height - 1) * width + (left + i % 4).min(width - 1)]);
        if format == BC3 {
            to.extend(alphas(&block));
        }
        to.extend(colors(&block));
    }
}
/// A DDS file of this picture in another size and format, with so many sizes
fn dds(from: &Pixels, size: [u32; 2], levels: u32, format: u32) -> Vec<u8> {
    let mut words = [0u32; 32];
    (words[0], words[1], words[3], words[4], words[7], words[19]) = (u32::from_le_bytes(*b"DDS "), 124, size[1], size[0], levels, 32);
    words[2] = 0x1007 | if levels > 1 { 0x2_0000 } else { 0 };
    words[27] = 0x1000 | if levels > 1 { 0x40_0008 } else { 0 };
    match format {
        RGBA8 => {
            (words[2], words[5]) = (words[2] | 8, size[0] * 4);
            words[20..27].copy_from_slice(&[0x41, 0, 32, 0xFF, 0xFF00, 0xFF_0000, 0xFF00_0000]);
        }
        _ => {
            let (name, each) = if format == BC1 { (b"DXT1", 8) } else { (b"DXT5", 16) };
            (words[2], words[5]) = (words[2] | 0x8_0000, size[0].div_ceil(4) * size[1].div_ceil(4) * each);
            (words[20], words[21]) = (4, u32::from_le_bytes(*name));
        }
    }
    let mut to: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let mut now = resized(from, size.map(|side| side as usize));
    for level in 0..levels {
        if level > 0 {
            now = resized(&now, now.size.map(|side| (side / 2).max(1)));
        }
        stored(&now, format, &mut to);
    }
    to
}

// ---- for screenshot.rs ----

/// The file of the picture that [`remake`] was asked for last. Such a picture is only there to be saved.
static MADE: Mutex<Option<(usize, Vec<u8>)>> = Mutex::new(None);

/// Makes one picture into another, of any size and format, so that [`save`] can write it. Nothing else may look at it: its pixels are
/// only in the file.
/// # Safety
/// See [`pixels`]
pub unsafe extern "system" fn remake(context: Object, from: Object, _how: *const c_void, to: Object) -> Answer {
    let Some(form) = thing::picture(to).map(|p| &p.form) else { return WRONG };
    let size = [form.size[0], form.size[1]];
    if !matches!(form.format, RGBA8 | BC1 | BC3) || size.contains(&0) {
        return WRONG;
    }
    let most = 32 - size[0].max(size[1]).leading_zeros();
    let levels = if form.mips == 0 { most } else { form.mips.min(most) };
    match pixels(context, from) {
        Ok(pixels) => {
            *MADE.lock().unwrap_or_else(PoisonError::into_inner) = Some((to as usize, dds(&pixels, size, levels, form.format)));
            0
        }
        Err(answer) => answer,
    }
}
/// Makes a file of a picture
/// # Safety
/// See [`pixels`]
pub(crate) unsafe extern "system" fn save(context: Object, from: Object, kind: Kind, to: *mut Blob, _flags: u32) -> Answer {
    let file = match kind {
        Kind::Dds => MADE.lock().unwrap_or_else(PoisonError::into_inner).take().filter(|made| made.0 == from as usize).map(|made| made.1).ok_or(WRONG),
        _ => pixels(context, from).and_then(|pixels| by_windows(&pixels, kind)),
    };
    let file = match file {
        Ok(file) => file,
        Err(answer) => return answer,
    };
    match D3DCreateBlob(file.len()) {
        Ok(blob) => {
            core::ptr::copy_nonoverlapping(file.as_ptr(), blob.GetBufferPointer().cast(), file.len());
            to.cast::<Object>().write(blob.into_raw());
            0
        }
        Err(e) => e.code().0,
    }
}

windows::core::link!("ole32.dll" "system" fn CoCreateInstance(class: *const Id, outer: Object, context: u32, id: *const Id, to: *mut Object) -> Answer);
windows::core::link!("ole32.dll" "system" fn CreateStreamOnHGlobal(memory: *mut c_void, is_freed: i32, to: *mut Object) -> Answer);

fn done(answer: Answer) -> Result<(), Answer> {
    if answer < 0 { Err(answer) } else { Ok(()) }
}
fn made(call: impl FnOnce(*mut Object) -> Answer) -> Result<super::card::Owned, Answer> {
    let mut object = null_mut();
    done(call(&mut object))?;
    Ok(super::card::Owned(object))
}
/// A file with 8 bits for each colour. What is seen through the picture stays out of it.
unsafe fn by_windows(from: &Pixels, kind: Kind) -> Result<Vec<u8>, Answer> {
    /// `GUID_ContainerFormatJpeg`, `GUID_ContainerFormatBmp`, `GUID_WICPixelFormat24bppBGR`
    const JPG: Id = [0x19E4_A5AA, 0x4FC5_5662, 0x5817_C0A0, 0x5710_8E02];
    const BMP: Id = [0x0AF1_D87E, 0x4188_FCFE, 0x90A7_EBBD, 0xE3CB_7164];
    const BGR8: Id = [0x6FDD_C324, 0x4BFE_4E03, 0x773D_85B1, 0x0CC9_8D76];
    const IN_PROCESS: u32 = 1; // CLSCTX_INPROC_SERVER
    const NO_CACHE: u32 = 2; // WICBitmapEncoderNoCache
    let kind = match kind {
        Kind::Jpg => JPG,
        Kind::Png => id::PNG,
        _ => BMP,
    };
    let memory = made(|to| CreateStreamOnHGlobal(null_mut(), 1, to))?;
    let stream = Stream(memory.0);
    let factory = made(|to| CoCreateInstance(&id::PICTURE_FACTORY_CLASS, null_mut(), IN_PROCESS, &id::PICTURE_FACTORY, to))?;
    let file = made(|to| PictureFactory(factory.0).CreateEncoder(&kind, null(), to))?;
    done(PictureFile(file.0).Initialize(stream, NO_CACHE))?;
    let frame = made(|to| PictureFile(file.0).CreateNewFrame(to, null_mut()))?;
    let picture = PictureFrame(frame.0);
    done(picture.Initialize(null_mut()))?;
    done(picture.SetSize(from.size[0] as u32, from.size[1] as u32))?;
    let mut format = BGR8;
    done(picture.SetPixelFormat(&mut format))?;
    if format != BGR8 {
        return Err(WRONG); // it would take the bytes for something else
    }
    let row = (from.size[0] * 3).next_multiple_of(4);
    let mut bytes = vec![0; row * from.size[1]];
    for (to, from) in bytes.chunks_exact_mut(row).zip(from.all.chunks_exact(from.size[0])) {
        to.chunks_exact_mut(3).zip(from).for_each(|(to, p)| to.copy_from_slice(&[p[2], p[1], p[0]]));
    }
    done(picture.WritePixels(from.size[1] as u32, row as u32, bytes.len() as u32, bytes.as_ptr()))?;
    done(picture.Commit())?;
    done(PictureFile(file.0).Commit())?;
    let mut size = 0;
    done(stream.Seek(0, 2, &mut size))?;
    done(stream.Seek(0, 0, null_mut()))?;
    let mut to = vec![0; size as usize];
    done(stream.Read(to.as_mut_ptr().cast(), size as u32, null_mut()))?;
    Ok(to)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The colours of a block, as the graphics card reads them
    fn read(block: &[u8]) -> [[f32; 3]; 16] {
        let word = |i: usize| u16::from_le_bytes([block[i], block[i + 1]]);
        let (a, b) = (unpacked(word(0)), unpacked(word(2)));
        let which = u32::from_le_bytes(block[4..8].try_into().unwrap());
        assert!(word(0) > word(2) || which == 0);
        core::array::from_fn(|i| match which >> (2 * i) & 3 {
            0 => a,
            1 => b,
            2 => core::array::from_fn(|i| (2.0 * a[i] + b[i]) / 3.0),
            _ => core::array::from_fn(|i| (a[i] + 2.0 * b[i]) / 3.0),
        })
    }
    #[test]
    fn blocks_are_near_their_pixels() {
        let plain = [[200, 100, 50, 255]; 16];
        let slope: [[u8; 4]; 16] = core::array::from_fn(|i| [i as u8 * 17, 255 - i as u8 * 17, 80, i as u8 * 17]);
        let edge: [[u8; 4]; 16] = core::array::from_fn(|i| if i % 4 < 2 { [0, 0, 0, 0] } else { [255; 4] });
        for (block, most) in [(plain, 5.0), (slope, 46.0), (edge, 1.0)] {
            for (p, now) in block.iter().zip(read(&colors(&block))) {
                assert!((0..3).all(|i| (f32::from(p[i]) - now[i]).abs() <= most), "{p:?} {now:?}");
            }
        }
        // 255, 0, and that the last pixel is the first number and the first one the second
        let a = alphas(&slope);
        assert_eq!((a[0], a[1], a[2] & 7, a[7] >> 5), (255, 0, 1, 0));
    }
    #[test]
    fn sizes() {
        let from = Pixels { size: [6, 4], all: (0..24).map(|i| if i % 6 < 3 { [0, 0, 0, 255] } else { [200, 100, 0, 255] }).collect() };
        let half = resized(&from, [2, 1]);
        assert!(half.all[0][0] < 40 && half.all[1][0] > 160 && half.all[0][3] == 255, "{:?}", half.all);
        assert_eq!(resized(&half, [1, 1]).all[0][0].abs_diff(100) < 2, true);
        assert_eq!(dds(&from, [8, 4], 1, BC1).len(), 128 + 16);
        assert_eq!(dds(&from, [6, 4], 3, RGBA8).len(), 128 + 4 * (24 + 6 + 1));
    }
}

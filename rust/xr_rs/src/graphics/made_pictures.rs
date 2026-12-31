//! Pictures and shapes the engine calculates itself: how materials reflect light, noise, the loading screen, pixels read back
//! for mods, files of pictures before Direct3D reads them; and where the value of a shader is by its name. Ported from
//! `r4_rendertarget.cpp`, `dxApplicationRender.cpp`, `dxRenderDeviceRender_bus.cpp`, `dx10Texture.cpp` and `r_constants.cpp`.


pub use super::painter::OnScreen as Vertex;
use crate::math::color::{argb_f, rgba};
use crate::math::crt::{cosf, expf, powf, sinf};
use crate::math::random::Shared;
use crate::math::scalar::{clamp_i, i_floor, max, min};
use crate::math::{Rect, Vec2, Vec4, PI};

const MATERIAL_WIDTH: usize = 128;
const MATERIAL_HEIGHT: usize = 256;
/// Of the pictures of noise, wide and high
pub(super) const NOISE_SIDE: u32 = 64;
const NOISE: usize = (NOISE_SIDE * NOISE_SIDE) as usize;
/// Wide, high and deep
pub(super) const MATERIALS: [u32; 3] = [MATERIAL_WIDTH as u32, MATERIAL_HEIGHT as u32, 4];

/// Room for the pictures below
pub(super) fn no_materials() -> Box<[[u16; MATERIAL_WIDTH * MATERIAL_HEIGHT]; 4]> {
    vec![[0; MATERIAL_WIDTH * MATERIAL_HEIGHT]; 4].try_into().unwrap()
}
pub(super) fn no_noise() -> Box<[[u32; NOISE]; 4]> {
    vec![[0; NOISE]; 4].try_into().unwrap()
}
pub(super) fn no_directions() -> Box<[Vec4; NOISE]> {
    vec![Vec4::default(); NOISE].try_into().unwrap()
}
const EPS_S: f32 = 0.000_000_1;

/// How much light a material sends back, for all angles to the light (in a row) and to the highlight (rows)
fn material(slice: usize, to: &mut [u16]) {
    // The parts that only need the angle to the light
    let columns: [(f32, f32, f32); MATERIAL_WIDTH] = core::array::from_fn(|x| {
        let ld = x as f32 / (MATERIAL_WIDTH - 1) as f32;
        let fd = match slice {
            0 => powf(ld, 0.75),
            1 => powf(ld, 0.9),
            _ => ld,
        };
        (ld, powf(ld, 1.0 / 32.0), fd)
    });
    for (y, row) in to.chunks_exact_mut(MATERIAL_WIDTH).enumerate() {
        let height = y as f32 / (MATERIAL_HEIGHT - 1) as f32 + EPS_S;
        for (&(ld, by, fd), to) in columns.iter().zip(row) {
            let ls = height * by;
            let fs = match slice {
                0 => powf(ls, 16.0) * 0.5,
                1 => powf(ls, 24.0),
                2 => powf(ls * 1.01, 128.0),
                _ => {
                    let s0 = (1.0 - (0.05 * sinf(33.0 * ld) + ld - ls).abs()).abs();
                    let s1 = (1.0 - (0.05 * cosf(33.0 * ld * ls) + ld - ls).abs()).abs();
                    let s2 = (1.0 - (ld - ls).abs()).abs();
                    powf(max(max(s0, s1), s2), 24.0) * powf(ld, 1.0 / 7.0)
                }
            };
            let byte = |v: f32| clamp_i(i_floor(v * 255.5), 0, 255) as u16;
            *to = byte(fs) << 8 | byte(fd);
        }
    }
    if let Some(last) = to.last_mut() {
        *last = 0xFFFF;
    }
}

/// Eight places in a picture of 256 x 256 that are not close to each other, as four colours
fn noise(mut draw: impl FnMut() -> i32) -> [u32; 4] {
    let mut samples = [(0i32, 0i32); 8];
    let mut count = 0;
    while count < samples.len() {
        let x = draw();
        let new = (x, draw());
        if samples[..count].iter().all(|s| (new.0 - s.0).abs() + (new.1 - s.1).abs() >= 32) {
            samples[count] = new;
            count += 1;
        }
    }
    core::array::from_fn(|i| {
        let (a, b) = (samples[2 * i], samples[2 * i + 1]);
        rgba(a.0 as u32, a.1 as u32, b.1 as u32, b.0 as u32)
    })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Face {
    pub place: Rect,
    pub picture: Rect,
}
pub const BAR_PARTS: usize = 40;
#[repr(C)]
pub struct LoadingScreen {
    pub background: Face,
    pub sides: [Face; 2],
    pub logo: Face,
    pub title: Vec2,
    pub text_width: f32,
    /// 1: the sides are drawn
    pub wide: f32,
}

/// Sizes of the screen: how the loading screen, made for 1024 x 768, is squeezed and moved on wide ones
struct Fit {
    scale: Vec2,
    wide: bool,
    narrower: f32,
    side: f32,
}
impl Fit {
    fn new(w: f32, h: f32) -> Fit {
        let wide = w / h > 1.34;
        let wider = wide && w / h > 1.77;
        Fit {
            scale: Vec2::new(w / 1024.0, h / 768.0),
            wide,
            narrower: if wider { 0.75 } else { 0.8333 },
            side: if !wide {
                0.0
            } else if wider {
                171.0
            } else {
                102.6
            },
        }
    }
    /// How far to the right all is moved
    fn moved(&self) -> f32 {
        if self.wide {
            self.side * self.narrower
        } else {
            0.0
        }
    }
    fn squeezed(&self, x: f32) -> f32 {
        if self.wide {
            x * self.narrower
        } else {
            x
        }
    }
    fn place(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let k = self.scale;
        Rect::new(x * k.x, y * k.y, (x + w) * k.x, (y + h) * k.y)
    }
}

/// Half a pixel
const OFFSET: f32 = -0.5;

pub fn loading_screen(w: f32, h: f32) -> LoadingScreen {
    let fit = Fit::new(w, h);
    let width = fit.squeezed(1024.0);
    let side = fit.side * fit.narrower;
    let part = |x1: f32, x2: f32| Rect::new(x1 / 1024.0, 0.0 / 1024.0, x2 / 1024.0, 768.0 / 1024.0);
    LoadingScreen {
        background: Face { place: fit.place(OFFSET + fit.moved(), OFFSET + 0.0, width, 768.0), picture: part(0.0, 1024.0) },
        sides: if fit.wide {
            [
                Face { place: fit.place(OFFSET, OFFSET, side, 768.0), picture: part(0.0, 128.0) },
                Face { place: fit.place(1024.0 - side + OFFSET, OFFSET, side, 768.0), picture: part(128.0, 256.0) },
            ]
        } else {
            [Face { place: Rect::new(0.0, 0.0, 0.0, 0.0), picture: Rect::new(0.0, 0.0, 0.0, 0.0) }; 2]
        },
        logo: Face { place: fit.place(fit.squeezed(0.0) + fit.moved() + OFFSET, 173.0 + 0.0 + OFFSET, width, 399.0), picture: Rect::new(0.0, 0.0, 1.0, 0.77926) },
        title: Vec2::new(w / 2.0, 622.0 * fit.scale.y),
        text_width: 600.0 * fit.scale.x * if fit.wide { 0.8 } else { 1.0 },
        wide: fit.wide as u32 as f32,
    }
}

/// The bar that shows how far loading is: brighter up to there, with a soft edge
pub fn loading_bar(w: f32, h: f32, stage: i32, stages: i32, mut write: impl FnMut(Vertex)) {
    let fit = Fit::new(w, h);
    let place = fit.place(fit.squeezed(260.0) + fit.moved(), 599.0 + 0.0, fit.squeezed(506.0), 4.0);
    let picture = Rect::new(0.0 / 1024.0, 772.0 / 1024.0, 506.0 / 1024.0, 776.0 / 1024.0);
    let step = (place.x2 - place.x1) / BAR_PARTS as f32;
    let picture_step = (picture.x2 - picture.x1) / BAR_PARTS as f32;
    let reached = stage.wrapping_add(1) as f32 / stages as f32 * BAR_PARTS as f32;
    for i in 0..=BAR_PARTS {
        let i = i as f32;
        let color = argb_f(1.0 / (expf((i - reached) * 0.5) + 1.0), 1.0, 1.0, 1.0);
        let x = place.x1 + step * i + OFFSET;
        let u = picture.x1 + picture_step * i;
        for (y, v) in [(place.y2, picture.y2), (place.y1, picture.y1)] {
            write(Vertex { p: Vec4::new(x, y + OFFSET, 0.0 + EPS_S, 1.0), color, uv: Vec2::new(u, v) });
        }
    }
}

/// A float without a sign, with 5 bits of exponent and `m` of mantissa
#[inline(always)]
fn small_float(v: u32, m: u32) -> f32 {
    let (e, f) = (v >> m, v & ((1 << m) - 1));
    match e {
        0 => f as f32 / (1u32 << (14 + m)) as f32,
        31 => f32::from_bits(255 << 23 | f << (23 - m)),
        _ => f32::from_bits((e + 112) << 23 | f << (23 - m)),
    }
}

/// A block of a picture in the memory of the graphics card's driver
struct Block {
    from: *const u8,
    pitch: usize,
    width: usize,
    height: usize,
}
impl Block {
    /// All pixels, each made of `P`, whose bytes may lie anywhere
    #[inline(always)]
    unsafe fn read<P>(&self, mut to: *mut Vec4, pixel: impl Fn(P) -> Vec4) {
        for y in 0..self.height {
            let row = self.from.add(y * self.pitch).cast::<P>();
            for x in 0..self.width {
                to.add(x).write(pixel(row.add(x).read_unaligned()));
            }
            to = to.add(self.width);
        }
    }
    /// From a `DXGI_FORMAT`. Not from those with half floats, which Direct3D's helpers read
    unsafe fn decode(&self, format: u32, to: *mut Vec4) -> bool {
        match format {
            // R8G8B8A8_UNORM
            28 => self.read(to, |[r, g, b, a]: [u8; 4]| Vec4::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0)),
            // R10G10B10A2_UNORM
            24 => self.read(to, |v: u32| {
                let part = |from: u32| (v >> from & 1023) as f32 / 1023.0;
                Vec4::new(part(0), part(10), part(20), (v >> 30) as f32 / 3.0)
            }),
            // UNKNOWN: rows of a buffer, R32G32B32A32_FLOAT
            0 | 2 => self.read(to, |v: Vec4| v),
            // R32_FLOAT
            41 => self.read(to, |v: f32| Vec4::new(v, 0.0, 0.0, 1.0)),
            // R11G11B10_FLOAT
            26 => self.read(to, |v: u32| Vec4::new(small_float(v & 2047, 6), small_float(v >> 11 & 2047, 6), small_float(v >> 22, 5), 1.0)),
            _ => return false,
        }
        true
    }
}

/// One value for all of a block. `how`: 1 the average, 2 the smallest, 3 the largest
pub fn reduce(all: &[Vec4], how: u32) -> Vec4 {
    #[inline(always)]
    fn each(all: &[Vec4], f: impl Fn(f32, f32) -> f32) -> Vec4 {
        all[1..].iter().fold(all[0], |a, b| Vec4::new(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z), f(a.w, b.w)))
    }
    match how {
        1 => {
            let (sum, n) = (each(all, |a, b| a + b), all.len() as f32);
            Vec4::new(sum.x / n, sum.y / n, sum.z / n, sum.w / n)
        }
        2 => each(all, min),
        3 => each(all, max),
        _ => all[0],
    }
}

/// Where the ending of a file for pictures starts in a name
pub fn picture_ending(name: &[u8]) -> Option<usize> {
    let at = name.iter().rposition(|&c| c == b'.')?;
    [&b"tga"[..], b"dds", b"bmp", b"ogm", b"gif"].iter().any(|e| name[at + 1..].eq_ignore_ascii_case(e)).then_some(at)
}

/// About how much memory a picture takes when the largest `lod` sizes of it are left out
pub(crate) fn picture_size(lod: i32, mips: u32, size: u32) -> u32 {
    if mips == 1 {
        return size;
    }
    let mut left = size as f32;
    for _ in 0..lod {
        left -= left / 1.333;
    }
    i_floor(left) as u32
}

/// "DDS " and `DDS_HEADER`, in numbers of 32 bits
const DDS_HEADER: usize = 32;
/// Whether a file has blue first, which Direct3D would turn around pixel by pixel, slowly
fn blue_first(file: &[u8]) -> bool {
    let word = |i: usize| u32::from_le_bytes([file[4 * i], file[4 * i + 1], file[4 * i + 2], file[4 * i + 3]]);
    // Flags RGB and ALPHAPIXELS, bits of a pixel, then where red, green, blue and alpha are
    const FORMAT: [(usize, u32); 6] = [(20, 0x41), (22, 32), (23, 0x00FF_0000), (24, 0xFF00), (25, 0xFF), (26, 0xFF00_0000)];
    file.len() >= 4 * DDS_HEADER && &file[..4] == b"DDS " && FORMAT.iter().all(|&(i, v)| word(i) == v)
}
/// The file of a picture with red first, if it has blue first
pub(crate) fn with_red_first(file: &[u8]) -> Option<Vec<u32>> {
    if !blue_first(file) {
        return None;
    }
    let words = file.len().div_ceil(4);
    let mut to = Vec::<u32>::with_capacity(words);
    // SAFETY: there is room for the file, whose header is there, and the last word is set before the bytes that may fill only a part of it
    unsafe {
        to.as_mut_ptr().add(words - 1).write(0);
        red_first(file, to.as_mut_ptr().cast());
        to.set_len(words);
    }
    Some(to)
}
/// `to` is new memory, only written, so that large pictures pass through it once.
unsafe fn red_first(file: &[u8], to: *mut u8) {
    let words = file.len() / 4;
    let (from, words_to) = (file.as_ptr().cast::<u32>(), to.cast::<u32>());
    for i in 0..DDS_HEADER {
        let i_from = match i {
            23 => 25,
            25 => 23,
            _ => i,
        };
        words_to.add(i).write_unaligned(from.add(i_from).read_unaligned());
    }
    for i in DDS_HEADER..words {
        let v = from.add(i).read_unaligned();
        words_to.add(i).write_unaligned(v & 0xFF00_FF00 | v >> 16 & 0xFF | (v & 0xFF) << 16);
    }
    let rest = &file[4 * words..];
    to.add(4 * words).copy_from_nonoverlapping(rest.as_ptr(), rest.len());
}

// ---- C interface, only for rigs ----

/// Four pictures of 128 x 256
#[no_mangle]
pub extern "C" fn xr_rs_made_materials(to: &mut [[u16; MATERIAL_WIDTH * MATERIAL_HEIGHT]; 4]) {
    for (slice, to) in to.iter_mut().enumerate() {
        material(slice, to);
    }
}
/// Four pictures of 64 x 64. `random`: `::Random`, or one of its own in check mode
#[no_mangle]
pub extern "C" fn xr_rs_made_noise(random: &Shared, to: &mut [[u32; NOISE]; 4]) {
    for i in 0..NOISE {
        let four = noise(|| random.rand_i_range(0, 256));
        for (to, v) in to.iter_mut().zip(four) {
            to[i] = v;
        }
    }
}
/// Directions and distances to look for things that keep light away
#[no_mangle]
pub extern "C" fn xr_rs_made_directions(random: &Shared, quality: u32, to: &mut [Vec4; NOISE]) {
    let directions = match quality {
        1 => 4.0,
        2 => 6.0,
        3 | 4 => 8.0,
        _ => 1.0,
    };
    for to in to {
        let angle = 2.0 * PI * (0.0 + random.rand_f_max(1.0)) / directions;
        let distance = 0.0 + random.rand_f_max(1.0);
        *to = Vec4::new(cosf(angle), sinf(angle), distance, 0.0);
    }
}
/// Whether the format is read here
/// # Safety
/// `from` must have `height` rows of `width` pixels, `pitch` bytes apart, and `to` room for all.
pub unsafe fn read_back(format: u32, from: *const u8, pitch: u32, width: u32, height: u32, to: *mut Vec4) -> bool {
    Block { from, pitch: pitch as usize, width: width as usize, height: height as usize }.decode(format, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_floats_without_a_number() {
        for m in [5, 6] {
            assert_eq!(small_float(31 << m, m), f32::INFINITY);
            assert!(small_float(31 << m | 1, m).is_nan());
            assert_eq!(small_float(15 << m, m), 1.0);
        }
    }
}

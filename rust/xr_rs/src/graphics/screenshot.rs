//! Pictures of the screen for files: screenshots, the small picture of a saved game, the map of a level, and those that
//! scripts take. Ported from `r__screenshot.cpp` and `tga.cpp`.
//!
//! The first half makes new colours and the insides of PNG and TGA files. The second half gets the picture from the card and
//! has it written.

use super::picture_size::resize;
use super::shader_compile::{Blob, Owned as Saved};
use crate::gpu::dx11::card::Owned;
use crate::gpu::dx11::context::{Functions, Object};
use crate::gpu::dx11::objects::*;
use crate::gpu::dx11::screen::Screen;
use crate::math::crt::powf;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use core::slice;
use std::ffi::CString;

/// `_max`
fn max(a: f32, b: f32) -> f32 {
    if a < b {
        b
    } else {
        a
    }
}

/// `HDR10ToSDR`: a picture with 10 bits for each colour, in the numbers for HDR screens, `pitch` bytes per row
struct Hdr {
    pixels: *const u8,
    pitch: u32,
    /// Width and height, of the picture and of what to make of it
    from: [u32; 2],
    to: [u32; 2],
    /// Pixels looked at for each new one, across and down
    taps: u32,
    /// Brightness of what counts as white, and the brightest the screen can do
    white: f32,
    brightest: f32,
}
impl Hdr {
    /// The place in the old picture for step `i` of `steps` in the new one
    fn place(i: u32, from: u32, steps: u32) -> u32 {
        (i.wrapping_mul(2).wrapping_add(1)).wrapping_mul(from) / steps.wrapping_mul(2)
    }
    /// # Safety
    /// `pixels` must be valid.
    unsafe fn convert(&self, out: &mut [u32]) {
        const KNEE: f32 = 0.8;
        let peak = (max(self.brightest / self.white, 1.0) - KNEE) / (1.0 - KNEE);
        let mut linear = [0f32; 1024];
        let mut gamma = [0u8; 1024];
        for i in 0..1024 {
            let part = i as f32 / 1023.0;
            let p = powf(part, 32.0 / 2523.0);
            let n = max(p - 3424.0 / 4096.0, 0.0) / (2413.0 / 128.0 - 2392.0 / 128.0 * p);
            linear[i] = powf(n, 16384.0 / 2610.0) * 10000.0 / self.white;
            gamma[i] = (powf(part, 2.0 / 2.2) * 255.0 + 0.5) as u8;
        }
        let [w, h] = self.to;
        let taps = self.taps;
        let all = taps * taps;
        // Where to look is the same for every row
        let across: Vec<u32> = (0..w * taps).map(|x| Self::place(x, self.from[0], w * taps)).collect();
        for (y, row) in out.chunks_exact_mut(w as usize).enumerate().take(h as usize) {
            for (pixel, across) in row.iter_mut().zip(across.chunks_exact(taps as usize)) {
                let mut sum = [all / 2; 3];
                for down in 0..taps {
                    let sy = Self::place(y as u32 * taps + down, self.from[1], h * taps);
                    // SAFETY: inside the picture.
                    let line = unsafe { self.pixels.add(sy as usize * self.pitch as usize).cast::<u32>() };
                    for &sx in across {
                        let p = unsafe { *line.add(sx as usize) };
                        sum[0] += p & 1023;
                        sum[1] += p >> 10 & 1023;
                        sum[2] += p >> 20 & 1023;
                    }
                }
                let [r, g, b] = sum.map(|s| linear[(s / all) as usize & 1023]);
                // Rec. 2020 to Rec. 709
                let colors = [
                    1.660_491 * r - 0.587_641_1 * g - 0.072_849_86 * b,
                    -0.124_550_47 * r + 1.132_899_9 * g - 0.008_349_42 * b,
                    -0.018_150_76 * r - 0.100_578_9 * g + 1.118_729_7 * b,
                ];
                *pixel = 0xFF00_0000;
                for (i, c) in colors.into_iter().enumerate() {
                    let mut v = max(c, 0.0);
                    // Bright things come closer together, the brightest is 1
                    let t = (v - KNEE) / (1.0 - KNEE);
                    if t > 0.0 {
                        let to = KNEE + (1.0 - KNEE) * t * (1.0 + t / (peak * peak)) / (1.0 + t);
                        v = if to < 1.0 { to } else { 1.0 };
                    }
                    *pixel |= u32::from(gamma[(v.sqrt() * 1023.0 + 0.5) as usize & 1023]) << (8 * i);
                }
            }
        }
    }
}

/// `HDR10SavePNG`: 3 numbers of 16 bits for each pixel with 3 of 10 bits
fn wide_colors(from: &[u32], to: &mut [u16]) {
    for (p, to) in from.iter().zip(to.chunks_exact_mut(3)) {
        for (i, to) in to.iter_mut().enumerate() {
            let v = p >> (10 * i) & 1023;
            *to = (v << 6 | v >> 4) as u16;
        }
    }
}
/// Copies a PNG file with only the parts it needs, and says that its colours are for HDR screens. `to` has room
/// for 16 bytes more than `png`. Returns the size.
fn png_for_hdr(png: &[u8], to: &mut [u8]) -> usize {
    // Size, name, BT.2020, PQ, RGB, all numbers used, checksum
    const COLORS: [u8; 16] = [0, 0, 0, 4, b'c', b'I', b'C', b'P', 9, 16, 0, 1, 0x4D, 0x23, 0x23, 0xFE];
    let mut end = 0;
    let mut put = |part: &[u8]| {
        to[end..end + part.len()].copy_from_slice(part);
        end += part.len();
    };
    let Some(start) = png.get(..8) else { return 0 };
    put(start);
    let mut at = 8;
    while let Some(&[a, b, c, d, kind]) = png.get(at..at + 5) {
        let size = u32::from_be_bytes([a, b, c, d]) as usize + 12;
        let Some(part) = png.get(at..at + size) else { break };
        // A small letter: can be left out
        if kind & 0x20 == 0 {
            put(part);
        }
        if at == 8 {
            put(&COLORS);
        }
        at += size;
    }
    end
}

const TGA_START: usize = 18;
/// `TGAdesc::maketga` with `IMG_24B`: rows are filled up to 4 bytes
fn tga(pixels: &[u32], width: usize) -> Vec<u8> {
    let row = (width * 3).next_multiple_of(4);
    let height = pixels.len() / width;
    let mut out = vec![0; TGA_START + row * height];
    let (start, rows) = out.split_at_mut(TGA_START);
    start[2] = 2; // no palette, not compressed
    start[12..14].copy_from_slice(&(width as u16).to_le_bytes());
    start[14..16].copy_from_slice(&(height as u16).to_le_bytes());
    (start[16], start[17]) = (24, 32); // bits per pixel, and: from the top
    for (to, from) in rows.chunks_exact_mut(row).zip(pixels.chunks_exact(width)) {
        for (to, from) in to.chunks_exact_mut(3).zip(from) {
            to.copy_from_slice(&from.to_le_bytes()[..3]);
        }
    }
    out
}

/// `D3DX11_IMAGE_FILE_FORMAT`
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Bmp = 0,
    Jpg = 1,
    Png = 3,
    Dds = 4,
}
/// `XrRsPictureHost`: the engine, D3DX and Windows
#[repr(C)]
pub struct Host {
    /// `D3DX11LoadTextureFromTexture`: makes one picture into another, of any size and format
    pub(crate) remake: unsafe extern "system" fn(Object, Object, *const c_void, Object) -> Answer,
    /// `D3DX11SaveTextureToMemory`
    pub(crate) save: unsafe extern "system" fn(Object, Object, Kind, *mut Blob, u32) -> Answer,
    /// `CoCreateInstance` and `CreateStreamOnHGlobal`
    pub(crate) create: unsafe extern "system" fn(*const Id, Object, u32, *const Id, *mut Object) -> Answer,
    pub(crate) stream: unsafe extern "system" fn(*mut c_void, i32, *mut Object) -> Answer,
    pub(crate) log: unsafe extern "C" fn(*const c_char),
    /// Writes a file. In the folder for screenshots it must work, elsewhere not.
    pub(crate) write: unsafe extern "C-unwind" fn(for_screenshots: bool, name: *const c_char, data: *const u8, size: u32),
}
/// `XrRsPictureWish`: what the settings say, and what the file is called after
#[repr(C)]
pub struct Wish {
    pub(crate) user: *const c_char,
    pub(crate) time: *const c_char,
    pub(crate) level: *const c_char,
    /// `r_screenshot_mode`: 0 JPG, 1 PNG, else a BMP that is called TGA
    pub(crate) kind: u32,
    /// See [`Hdr`]
    pub(crate) white: f32,
    pub(crate) brightest: f32,
}
const _: () = assert!(size_of::<Host>() == 48 && size_of::<Wish>() == 40);

const RGBA8: u32 = 28; // DXGI_FORMAT_R8G8B8A8_UNORM
const RGB10A2: u32 = 24; // DXGI_FORMAT_R10G10B10A2_UNORM
const BC1: u32 = 71; // DXGI_FORMAT_BC1_UNORM
const BC3: u32 = 77; // DXGI_FORMAT_BC3_UNORM
const FOR_SHADERS: u32 = 8; // D3D11_BIND_SHADER_RESOURCE
const STAGING: u32 = 3; // D3D11_USAGE_STAGING
const CPU_READ: u32 = 0x20000; // D3D11_CPU_ACCESS_READ
const MAP_READ: u32 = 1; // D3D11_MAP_READ
const SAVED_GAME: u32 = 128;

/// One picture of what is on the screen
struct Shot<'a> {
    screen: &'a Screen,
    host: &'a Host,
    wish: &'a Wish,
    /// The picture for the monitor
    picture: Owned,
}
/// A copy that the CPU reads
struct Copy<'a> {
    screen: &'a Screen,
    picture: Owned,
    pixels: *const u8,
    pitch: u32,
    size: [u32; 2],
}
impl Copy<'_> {
    fn row(&self, y: u32) -> &[u32] {
        // SAFETY: a row of a picture with 4 bytes per pixel, that stays until `drop`
        unsafe { slice::from_raw_parts(self.pixels.add(y as usize * self.pitch as usize).cast(), self.size[0] as usize) }
    }
}
impl Drop for Copy<'_> {
    fn drop(&mut self) {
        // SAFETY: `read` has mapped it
        unsafe { (functions(self.screen).Unmap)(self.screen.context.0, self.picture.0, 0) }
    }
}
fn functions(screen: &Screen) -> &Functions {
    // SAFETY: the engine's context
    unsafe { &**screen.context.0.cast::<*const Functions>() }
}
/// If Direct3D or Windows refuses
fn done(answer: Answer) -> Result<(), Answer> {
    if answer < 0 { Err(answer) } else { Ok(()) }
}
fn made(call: impl FnOnce(*mut Object) -> Answer) -> Result<Owned, Answer> {
    let mut object = null_mut();
    done(call(&mut object))?;
    Ok(Owned(object))
}

// SAFETY of what follows: `screen` has living objects, and all pictures are flat ones with 4 bytes per pixel.
impl<'a> Shot<'a> {
    unsafe fn new(screen: &'a Screen, host: &'a Host, wish: &'a Wish) -> Self {
        let mut picture = null_mut();
        TargetView(screen.base_rt.0).GetResource(&mut picture);
        Self { screen, host, wish, picture: Owned(picture) }
    }
    fn is_hdr(&self) -> bool {
        self.screen.chain.format == RGB10A2
    }
    fn say(&self, text: String) {
        let text = CString::new(text).unwrap_or_default();
        unsafe { (self.host.log)(text.as_ptr()) }
    }
    unsafe fn write(&self, for_screenshots: bool, name: &CStr, data: &[u8]) {
        (self.host.write)(for_screenshots, name.as_ptr(), data.as_ptr(), data.len() as u32)
    }
    unsafe fn read(&self) -> Result<Copy<'a>, Answer> {
        let mut desc = Texture2dDesc::default();
        Texture2d(self.picture.0).GetDesc(&mut desc);
        (desc.usage, desc.bind, desc.cpu_access, desc.misc) = (STAGING, 0, CPU_READ, 0);
        let picture = made(|to| self.screen.device.CreateTexture2D(&desc, core::ptr::null(), to))?;
        let functions = functions(self.screen);
        (functions.CopyResource)(self.screen.context.0, picture.0, self.picture.0);
        let mut place = Contents { data: core::ptr::null(), row: 0, slice: 0 };
        done((functions.Map)(self.screen.context.0, picture.0, 0, MAP_READ, 0, (&raw mut place).cast()))?;
        Ok(Copy { screen: self.screen, picture, pixels: place.data.cast(), pitch: place.row, size: [desc.width, desc.height] })
    }
    /// `HDR10ToSDR`: turns the picture into one with usual colours, as wide and high as `size` if there is one
    unsafe fn leave_hdr(&mut self, size: Option<u32>) -> Option<()> {
        let copy = self.read().map_err(|e| self.say(format!("! HDR10 screenshot: can't read the back buffer, hr=0x{e:08x}"))).ok()?;
        let to = size.map_or(copy.size, |s| [s; 2]);
        let taps = if size.is_some() { 4 } else { 1 };
        let hdr = Hdr { pixels: copy.pixels, pitch: copy.pitch, from: copy.size, to, taps, white: self.wish.white, brightest: self.wish.brightest };
        let mut pixels = vec![0; to[0] as usize * to[1] as usize];
        hdr.convert(&mut pixels);
        drop(copy);
        let desc = Texture2dDesc { width: to[0], height: to[1], mips: 1, slices: 1, format: RGBA8, samples: [1, 0], bind: FOR_SHADERS, ..Default::default() };
        let data = Contents { data: pixels.as_ptr().cast(), row: to[0] * 4, slice: 0 };
        let new = made(|to| self.screen.device.CreateTexture2D(&desc, (&raw const data).cast(), to));
        self.picture = new.map_err(|e| self.say(format!("! HDR10 screenshot: can't create the SDR texture, hr=0x{e:08x}"))).ok()?;
        Some(())
    }
    /// The picture as a file of that kind
    unsafe fn save(&self, picture: Object, kind: Kind) -> Option<Saved> {
        let mut saved = Saved::NONE;
        let answer = (self.host.save)(self.screen.context.0, picture, kind, &mut saved.0, 0);
        if answer < 0 || !saved.is_some() {
            self.say(format!("! screenshot: can't save the picture, hr=0x{answer:08x}"));
            return None;
        }
        Some(saved)
    }
    /// Writes a DDS file of another size and format
    unsafe fn write_as(&self, [width, height]: [u32; 2], mips: u32, format: u32, name: &CStr) {
        let desc = Texture2dDesc { width, height, mips, slices: 1, format, samples: [1, 0], bind: FOR_SHADERS, ..Default::default() };
        match made(|to| self.screen.device.CreateTexture2D(&desc, core::ptr::null(), to)) {
            Ok(new) => {
                (self.host.remake)(self.screen.context.0, self.picture.0, core::ptr::null(), new.0);
                if let Some(saved) = self.save(new.0, Kind::Dds) {
                    self.write(false, name, saved.bytes());
                }
            }
            Err(e) => self.say(format!("! screenshot: can't create a picture of {width} x {height}, hr=0x{e:08x}")),
        }
    }
    /// What a screenshot of the player is called
    unsafe fn name(&self, extension: &str) -> CString {
        let [user, time, level] = [self.wish.user, self.wish.time, self.wish.level].map(|t| CStr::from_ptr(t).to_bytes());
        CString::new([b"ss_", user, b"_", time, b"_(", level, b").", extension.as_bytes()].concat()).unwrap_or_default()
    }
    /// `HDR10SavePNG`: all 10 bits of each colour, which D3DX cannot save
    unsafe fn png(&self) -> Result<Vec<u8>, Answer> {
        const IN_PROCESS: u32 = 1; // CLSCTX_INPROC_SERVER
        const NO_CACHE: u32 = 2; // WICBitmapEncoderNoCache
        let copy = self.read()?;
        let [width, height] = copy.size;
        let memory = made(|to| (self.host.stream)(null_mut(), 1, to))?;
        let stream = Stream(memory.0);
        let factory = made(|to| (self.host.create)(&id::PICTURE_FACTORY_CLASS, null_mut(), IN_PROCESS, &id::PICTURE_FACTORY, to))?;
        let file = made(|to| PictureFactory(factory.0).CreateEncoder(&id::PNG, core::ptr::null(), to))?;
        done(PictureFile(file.0).Initialize(stream, NO_CACHE))?;
        let frame = made(|to| PictureFile(file.0).CreateNewFrame(to, null_mut()))?;
        let picture = PictureFrame(frame.0);
        done(picture.Initialize(null_mut()))?;
        done(picture.SetPixelFormat(&mut { id::RGB16 }))?;
        done(picture.SetSize(width, height))?;
        let mut row = vec![0u16; width as usize * 3];
        for y in 0..height {
            wide_colors(copy.row(y), &mut row);
            done(picture.WritePixels(1, width * 6, width * 6, row.as_ptr().cast()))?;
        }
        done(picture.Commit())?;
        done(PictureFile(file.0).Commit())?;
        let mut size = 0;
        done(stream.Seek(0, 2, &mut size))?;
        done(stream.Seek(0, 0, null_mut()))?;
        let mut png = vec![0; size as usize];
        done(stream.Read(png.as_mut_ptr().cast(), size as u32, null_mut()))?;
        // With what HDR needs, and without sRGB and gAMA of Windows
        let mut out = vec![0; png.len() + 16];
        let size = png_for_hdr(&png, &mut out);
        out.truncate(size);
        Ok(out)
    }
    /// `SM_NORMAL`
    unsafe fn normal(&self) {
        if self.is_hdr() {
            match self.png() {
                Ok(png) => self.write(true, &self.name("png"), &png),
                Err(e) => self.say(format!("! HDR10 screenshot: can't encode PNG, hr=0x{e:08x}")),
            }
            return;
        }
        let (kind, extension) = match self.wish.kind {
            0 => (Kind::Jpg, "jpg"),
            1 => (Kind::Png, "png"),
            _ => (Kind::Bmp, "tga"),
        };
        if let Some(saved) = self.save(self.picture.0, kind) {
            self.write(true, &self.name(extension), saved.bytes());
        }
    }
    /// `SM_FOR_GAMESAVE`
    unsafe fn saved_game(&mut self, name: &CStr) {
        if !self.is_hdr() || self.leave_hdr(Some(SAVED_GAME)).is_some() {
            self.write_as([SAVED_GAME; 2], 1, BC1, name);
        }
    }
    /// `SM_FOR_LEVELMAP`, `SM_FOR_CUBEMAP`: a square as high as the screen
    unsafe fn square(&self, name: &CStr) {
        if self.is_hdr() {
            return;
        }
        let copy = match self.read() {
            Ok(copy) => copy,
            Err(e) => return self.say(format!("! screenshot: can't read the back buffer, hr=0x{e:08x}")),
        };
        let [width, height] = copy.size.map(|s| s as usize);
        // Red and blue change places
        let pixels: Vec<u32> = (0..copy.size[1]).flat_map(|y| copy.row(y)).map(|p| p & 0xFF00_FF00 | p >> 16 & 0xFF | (p & 0xFF) << 16).collect();
        drop(copy);
        let mut out = vec![0; height * height];
        resize(&mut out, (height, height), &pixels, (width, height));
        let name = CString::new([name.to_bytes(), b".tga"].concat()).unwrap_or_default();
        self.write(true, &name, &tga(&out, height));
    }
    /// `CRender::TakeScreenshot`: for a script
    unsafe fn texture(&mut self, name: &CStr, wanted: [f32; 2], encoding: i32) {
        if self.is_hdr() && self.leave_hdr(None).is_none() {
            return;
        }
        let whole = [self.screen.chain.width, self.screen.chain.height];
        let size = [0, 1].map(|i| (wanted[i] as i32).clamp(0, whole[i] as i32) as u32);
        let (mips, format) = match encoding {
            ..=0 => (0, RGBA8),
            1 => (1, BC1),
            2.. => (1, BC3), // also `eDXE_BC7`
        };
        // These are made of squares of 4 x 4.
        let size = if format == RGBA8 { size } else { size.map(|side| side & !3) };
        self.write_as(size, mips, format, name);
    }
}

// ---- C interface, only for rigs: xr_rs_screenshot.h of oracle/common/last_layers.sh ----

/// `CRender::Screenshot`. `mode` is an `IRender_interface::ScreenshotMode`.
///
/// # Safety
/// The screen must be open, all texts and functions valid. Only `SM_NORMAL` goes without a name.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_screenshot(screen: &Screen, host: &Host, wish: &Wish, mode: u32, name: *const c_char) {
    let mut shot = Shot::new(screen, host, wish);
    match mode {
        0 => shot.normal(),
        2 => shot.saved_game(CStr::from_ptr(name)),
        1 | 3 => shot.square(CStr::from_ptr(name)),
        _ => {}
    }
}
/// # Safety
/// See above. `name` is a full path.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_screenshot_texture(screen: &Screen, host: &Host, wish: &Wish, name: *const c_char, size: &[f32; 2], encoding: i32) {
    Shot::new(screen, host, wish).texture(CStr::from_ptr(name), *size, encoding)
}

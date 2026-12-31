//! Films that are shown as textures: how the pictures get out of the file, which one is due, and how they become a
//! texture. `graphics/textures.rs` shows them; only rigs ask from C++.
//! Theora is unpacked here, AVI by Windows (`avi.rs`).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::file_system::game::{self, GameFile};
use core::ffi::{CStr, c_char};

pub(crate) mod avi;
mod bits;
mod ogm;
mod setup;
mod theora;
mod transform;

type Fault = &'static CStr;

/// Which moment of a film is shown
#[derive(Clone, Copy, Debug, PartialEq)]
struct Time {
    start: u32,
    now: u32,
    length: u32,
    /// Below 0 for the first two calls, in which the film is loaded
    prefetch: i32,
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Show,
    FromTheStart,
    Stop,
}

impl Time {
    fn step(&mut self, clock: u32, playing: bool, looped: bool) -> Step {
        if self.prefetch < 0 {
            self.prefetch += 1;
            if self.prefetch == 0 {
                self.start = clock;
            }
            self.now = 0;
        } else {
            self.now = clock.wrapping_sub(self.start);
        }
        if !playing {
            Step::Wait
        } else if self.now < self.length {
            Step::Show
        } else if looped {
            self.start = self.start.wrapping_add(self.length);
            Step::FromTheStart
        } else {
            Step::Stop
        }
    }
}

/// `CTheoraSurface`: a film, and maybe a second one whose brightness is the alpha of the first
pub struct Film<'a> {
    colors: ogm::Stream<'a>,
    alpha: Option<ogm::Stream<'a>>,
    time: Time,
    is_playing: bool,
    is_looped: bool,
    /// What the streams read. Dropped after them.
    _files: Option<(GameFile, Option<GameFile>)>,
}

impl<'a> Film<'a> {
    fn open(colors: &'a [u8], alpha: Option<&'a [u8]>) -> Result<Self, Fault> {
        let colors = ogm::Stream::open(colors)?;
        // Of a larger one the C++ showed the upper left corner. With a smaller one it read outside of the picture.
        let alpha = alpha.map(ogm::Stream::open).transpose()?;
        let alpha = alpha.filter(|a| a.info.width >= colors.info.width && a.info.height >= colors.info.height);
        let time = Time { start: 0, now: 0, length: colors.length, prefetch: -2 };
        Ok(Self { colors, alpha, time, is_playing: false, is_looped: false, _files: None })
    }

    fn rewind(&mut self) {
        self.colors.rewind();
        if let Some(alpha) = &mut self.alpha {
            alpha.rewind();
        }
        self.time.now = 0;
    }

    /// Whether there is another picture now
    fn update(&mut self, clock: u32) -> bool {
        match self.time.step(clock, self.is_playing, self.is_looped) {
            Step::Wait => return false,
            Step::Stop => {
                self.stop();
                return false;
            }
            Step::FromTheStart => self.rewind(),
            Step::Show => {}
        }
        let now = self.time.now;
        let is_new = self.colors.show(now);
        self.alpha.as_mut().is_some_and(|a| a.show(now)) | is_new
    }

    fn stop(&mut self) {
        self.is_playing = false;
        self.rewind();
    }

    /// Brightness and colors as they are, for a shader that knows what to do with them. The texture has `columns` and
    /// its first row is the upper one. A picture of an odd size gets one more column and row if there is room.
    fn picture(&self, to: &mut [u32], columns: usize) {
        let (width, height) = (self.colors.info.width as usize, self.colors.info.height as usize);
        let [y, u, v] = [0, 1, 2].map(|part| self.colors.decoder.picture(part));
        for (number, to) in to.chunks_exact_mut(columns).enumerate().take(height.next_multiple_of(2)) {
            let y = row(y, number);
            // Every 2 by 2 pixels share a color. Films in which fewer do so were never shown rightly.
            let (u, v) = (row(u, number / 2), row(v, number / 2));
            let color = |y: u8, u: u8, v: u8| 0xff00_0000 | u32::from(y) << 16 | u32::from(u) << 8 | u32::from(v);
            let (pairs, odd) = to[..width.next_multiple_of(2).min(columns)].as_chunks_mut::<2>();
            if let [odd] = odd {
                *odd = color(y[pairs.len() * 2], u[pairs.len()], v[pairs.len()]);
            }
            for ((to, y), (&u, &v)) in pairs.iter_mut().zip(y.as_chunks::<2>().0).zip(u.iter().zip(v)) {
                *to = y.map(|y| color(y, u, v));
            }
        }
        let Some(alpha) = &self.alpha else { return };
        // This began at the second pixel in C++ and took no notice of the gaps.
        let y = alpha.decoder.picture(0);
        for number in 0..height {
            for (to, &y) in to[number * width + 1..].iter_mut().zip(&row(y, number)[..width]) {
                *to = *to & 0x00ff_ffff | alpha_of(y) << 24;
            }
        }
    }
}

/// A row counted from above, of a plane that begins with the lowest one
fn row((plane, width): (&[u8], usize), number: usize) -> &[u8] {
    let below = plane.len() / width - 1 - number;
    &plane[below * width..][..width]
}

fn alpha_of(y: u8) -> u32 {
    const K: f32 = 0.256788 + 0.504129 + 0.097906;
    crate::math::scalar::i_floor((i32::from(y) - 16) as f32 / K) as u32 & 0xff
}

// ---- for C++ ----

fn open(path: &[u8]) -> Result<Film<'static>, Fault> {
    let files = game::files();
    let ending = path.iter().rposition(|&c| c == b'.').unwrap_or(path.len());
    let alpha = [&path[..ending], b"#alpha", &path[ending..]].concat();
    let colors = files.open(path).ok_or(c"there is no such file")?;
    let alpha = if files.exists(None, &alpha) { files.open(&alpha) } else { None };
    // SAFETY: the film keeps the files, and they go after what reads them.
    let mut film = unsafe { Film::open(colors.data(), alpha.as_ref().map(|a| a.data())) }?;
    film._files = Some((colors, alpha));
    Ok(film)
}

/// A film, and if there is a file with `#alpha` before its ending that for its alpha. Null if one of them cannot be played, and `fault` says
/// why.
///
/// # Safety
/// `path` is a text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_film_open(path: *const c_char, fault: &mut *const c_char) -> *mut Film<'static> {
    match open(unsafe { CStr::from_ptr(path) }.to_bytes()) {
        Ok(film) => Box::into_raw(Box::new(film)),
        Err(why) => {
            *fault = why.as_ptr();
            core::ptr::null_mut()
        }
    }
}

/// # Safety
/// `film` is from [`xr_rs_film_open`] and not used any more, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_film_free(film: *mut Film) {
    if !film.is_null() {
        drop(unsafe { Box::from_raw(film) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_film_size(film: &Film, width: &mut u32, height: &mut u32) {
    (*width, *height) = (film.colors.info.width, film.colors.info.height);
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_film_play(film: &mut Film, looped: bool, clock: u32) {
    (film.is_playing, film.is_looped) = (true, looped);
    (film.time.start, film.time.prefetch) = (clock, -2);
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_film_stop(film: &mut Film) {
    film.stop();
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_film_plays(film: &Film) -> bool {
    film.is_playing
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_film_update(film: &mut Film, clock: u32) -> bool {
    film.update(clock)
}

/// # Safety
/// `to` is a texture of this size, and no smaller than the film.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_film_picture(film: &Film, to: *mut u32, columns: u32, rows: u32) {
    let to = unsafe { core::slice::from_raw_parts_mut(to, columns as usize * rows as usize) };
    film.picture(to, columns as usize);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_of_a_film() {
        let mut t = Time { start: 0, now: 9, length: 100, prefetch: -2 };
        assert_eq!([500, 600, 650].map(|clock| (t.step(clock, true, true), t.now)), [(Step::Show, 0), (Step::Show, 0), (Step::Show, 50)]);
        assert_eq!((t.step(700, true, true), t.start), (Step::FromTheStart, 700));
        assert_eq!((t.step(750, false, true), t.step(800, true, false)), (Step::Wait, Step::Stop));
    }

    #[test]
    fn alpha() {
        assert_eq!([16, 235, 0, 126].map(alpha_of), [0, 255, 237, 128]);
    }
}

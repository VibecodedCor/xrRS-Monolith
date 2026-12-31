//! Colour animations: the flicker of lamps, zones and parts of the interface. They live here, the
//! C++ has only pointers to them (`src/xrEngine/LightAnimLibrary.h`).
//!
//! Gone with the editors: changing keys, looking up the key before or after a frame, and saving.

use core::ffi::{c_char, CStr};
use core::ptr::null;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::core_code::stream::Reader;
use crate::file_system::game;
use crate::math::color::{get_a, get_b, get_g, get_r, rgba, Color};
use crate::math::scalar::i_floor;

/// A colour at a frame. An animation has them in the order of their frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub frame: i32,
    /// `0xAARRGGBB`
    pub color: u32,
}

/// None before the first key.
pub fn interpolate(keys: &[Key], frame: i32) -> Option<u32> {
    let next = keys.partition_point(|k| k.frame <= frame);
    let before = keys[..next].last()?;
    let Some(after) = keys.get(next).filter(|_| before.frame != frame) else {
        return Some(before.color);
    };
    let (a0, a1) = (before.frame as f32, after.frame as f32);
    let t = (frame as f32 - a0) / (a1 - a0);
    Some(Color::from_u32(before.color).lerp(Color::from_u32(after.color), t).to_u32())
}

/// Swaps red and blue. Its own inverse.
pub fn bgr(c: u32) -> u32 {
    rgba(get_b(c), get_g(c), get_r(c), get_a(c))
}

/// The frame at `time` seconds of an animation that goes round and round.
pub fn frame_at(time: f32, frames: i32, fps: f32) -> i32 {
    i_floor(time % (frames as f32 / fps) * fps)
}

#[derive(Debug)]
pub struct Animation {
    name: CString,
    /// As the file has it.
    fps: f32,
    /// Bits of a float. A lamp can change it while others look.
    fps_now: AtomicU32,
    frames: i32,
    keys: Vec<Key>,
}

impl Animation {
    fn fps_now(&self) -> f32 {
        f32::from_bits(self.fps_now.load(Relaxed))
    }

    /// Before the first key its color.
    fn color(&self, frame: i32) -> u32 {
        interpolate(&self.keys, frame).unwrap_or(self.keys.first().map_or(0, |k| k.color))
    }
}

fn load_one(r: &mut Reader, old: bool) -> Option<Animation> {
    r.find_chunk(1).filter(|c| c.size != 0)?;
    let name = CString::new(r.r_string_z().ok()?).ok()?;
    let (fps, frames) = (r.any_float(), r.any_u32() as i32);
    r.find_chunk(2).filter(|c| c.size != 0)?;
    let count = r.any_u32() as usize;
    // Those there are in the file, which may be more than the chunk's size says.
    let there = r.memory().get(r.tell() as usize..).unwrap_or_default().len().div_ceil(8);
    let mut keys: Vec<Key> = (0..count.min(there))
        .map(|_| {
            let (frame, color) = (r.any_u32() as i32, r.any_u32());
            Key { frame, color: if old { bgr(color) } else { color } }
        })
        .collect();
    // In the order of the frames, and of two keys for one frame the later one counts.
    keys.sort_by_key(|k| k.frame);
    keys.dedup_by(|later, kept| {
        let same = later.frame == kept.frame;
        if same {
            *kept = *later;
        }
        same
    });
    Some(Animation { name, fps, fps_now: AtomicU32::new(fps.to_bits()), frames, keys })
}

/// All animations of `lanims.xr`. None if a part of one is missing, where the C++ stopped the game.
pub fn load(data: &[u8]) -> Option<Vec<Animation>> {
    let mut file = Reader::new(data).ok()?;
    // Files without a version have red and blue the other way round.
    let old = file.find_chunk(0).is_none_or(|c| c.size == 0) || file.any_u32() as u16 == 0;
    let Ok(Some(list)) = file.open_chunk(1) else {
        return Some(Vec::new());
    };
    let mut list = list.reader();
    (0..).map_while(|n| list.open_chunk(n).ok().flatten()).map(|one| load_one(&mut one.reader(), old)).collect()
}

// ---- C interface, declared for C++ in src/xrEngine/LightAnimLibrary.h ----------------------------

/// The animations of the running game. Lamps, zones and windows keep pointers to them until the
/// engine shuts down, so each has a place of its own.
#[allow(clippy::vec_box)]
static LIBRARY: Mutex<Vec<Box<Animation>>> = Mutex::new(Vec::new());

fn library() -> MutexGuard<'static, Vec<Box<Animation>>> {
    LIBRARY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Adds the animations of the game, if it has some. Returns 0 if their file is damaged.
#[no_mangle]
pub extern "C" fn xr_rs_lanims_load() -> i32 {
    let files = game::files();
    let Some(file) = files.open(&files.path_in(c"$game_data$", b"lanims.xr")) else { return 1 };
    let all = load(&file);
    let fine = all.is_some();
    library().extend(all.into_iter().flatten().map(Box::new));
    fine as i32
}

/// All pointers to animations end here.
#[no_mangle]
pub extern "C" fn xr_rs_lanims_clear() {
    library().clear();
}

/// The first animation with this name, or null.
///
/// # Safety
/// `name` must be null or a text.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_lanims_find(name: *const c_char) -> *const Animation {
    if name.is_null() || *name == 0 {
        return null();
    }
    let name = CStr::from_ptr(name);
    library().iter().find(|a| a.name.as_c_str() == name).map_or(null(), |a| &**a)
}

/// Null behind the last.
#[no_mangle]
pub extern "C" fn xr_rs_lanims_at(number: u32) -> *const Animation {
    library().get(number as usize).map_or(null(), |a| &**a)
}

#[no_mangle]
pub extern "C" fn xr_rs_lanim_name(a: &Animation) -> *const c_char {
    a.name.as_ptr()
}

#[no_mangle]
pub extern "C" fn xr_rs_lanim_frames(a: &Animation) -> i32 {
    a.frames
}

/// In seconds.
#[no_mangle]
pub extern "C" fn xr_rs_lanim_length(a: &Animation) -> f32 {
    a.frames as f32 / a.fps_now()
}

/// For all that show this animation. Null: as the file has it.
#[no_mangle]
pub extern "C" fn xr_rs_lanim_set_rate(a: &Animation, fps: Option<&f32>) {
    a.fps_now.store(fps.copied().unwrap_or(a.fps).to_bits(), Relaxed);
}

/// `swap`: with red and blue the other way round. `frame` gets the frame of this time.
#[no_mangle]
pub extern "C" fn xr_rs_lanim_color(a: &Animation, time: f32, swap: i32, frame: &mut i32) -> u32 {
    *frame = frame_at(time, a.frames, a.fps_now());
    let color = a.color(*frame);
    if swap != 0 {
        bgr(color)
    } else {
        color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYS: [Key; 2] = [Key { frame: 2, color: 0xff000000 }, Key { frame: 12, color: 0xff6400ff }];

    #[test]
    fn colors_between_keys() {
        assert_eq!(interpolate(&KEYS, 1), None);
        assert_eq!(interpolate(&KEYS, 2), Some(0xff000000));
        assert_eq!(interpolate(&KEYS, 7), Some(0xff32007f));
        assert_eq!(interpolate(&KEYS, 90), Some(0xff6400ff));
        assert_eq!(bgr(0x11223344), 0x11443322);
        assert_eq!(frame_at(2.5, 15, 15.0), 7);
    }

    fn put(out: &mut Vec<u8>, id: u32, body: &[u8]) {
        out.extend(id.to_le_bytes());
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
    }

    #[test]
    fn files() {
        let mut common = b"lamp\0".to_vec();
        common.extend(15f32.to_le_bytes());
        common.extend(20u32.to_le_bytes());
        let keys: Vec<u8> = [3u32, 5, 0x11223344, 0, 1, 5, 2].iter().flat_map(|n| n.to_le_bytes()).collect();
        let (mut one, mut list, mut file) = (vec![], vec![], vec![]);
        put(&mut one, 1, &common);
        put(&mut one, 2, &keys);
        put(&mut list, 0, &one);
        put(&mut file, 0, &[1, 0]);
        put(&mut file, 1, &list);
        let all = load(&file).unwrap();
        assert_eq!((all.len(), all[0].name.as_c_str(), all[0].frames), (1, c"lamp", 20));
        assert_eq!(all[0].keys, [Key { frame: 0, color: 1 }, Key { frame: 5, color: 2 }]);
        // The last key is cut short.
        let cut = load(&file[..file.len() - 1]).unwrap();
        assert_eq!(cut[0].keys, [Key { frame: 0, color: 1 }, Key { frame: 5, color: 2 }]); // zeros behind the file
        for n in 0..file.len() {
            load(&file[..n]);
        }
        assert!(load(&[]).unwrap().is_empty());
    }
}

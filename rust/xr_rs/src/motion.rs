//! Object and camera motions: their files, the clock that plays them and the object that moves along
//! one. From `Envelope.cpp`, `motion.cpp` and `ObjectAnimator.cpp` in `src/xrEngine`; the curves
//! themselves are in [`crate::main_engine`].
//!
//! Not ported, because only the editors used it: changing, saving and optimizing keys, the text
//! format of envelopes, and skeleton motions (`CSMotion`).

use core::ffi::{c_char, CStr};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::core_code::stream::Reader;
use crate::file_system::game;
use crate::main_engine::{evaluate, Envelope, Error, Key};
use crate::math::scalar::i_floor;
use crate::math::{Matrix, Vec3};
use crate::paths::place;

/// `XrRsMotionKey`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawKey {
    value: f32,
    time: f32,
    tension: f32,
    continuity: f32,
    bias: f32,
    param: [f32; 4],
    shape: u32,
}

impl From<Key> for RawKey {
    fn from(k: Key) -> RawKey {
        RawKey {
            value: k.value,
            time: k.time,
            tension: k.tension,
            continuity: k.continuity,
            bias: k.bias,
            param: k.param,
            shape: k.shape as u32,
        }
    }
}

/// The format of the envelopes in a motion file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// `Load_1`: whole numbers and floats
    Plain = 1,
    /// `Load_2`: packed
    Packed = 2,
}

/// One envelope of a file and the number of bytes it takes.
///
/// C++ does not notice the end of the file and makes keys of whatever comes after it in memory.
/// Anomaly's `fade_in_out.ppe` is such a file. Here an envelope that is cut short has no keys, which
/// makes it 0 at all times, and takes the rest of the file.
pub fn load_envelope(data: &[u8], format: Format) -> (Envelope, usize, bool) {
    let loaded = match format {
        Format::Plain => Envelope::load_1(data),
        Format::Packed => Envelope::load_2(data),
    };
    match loaded {
        Ok((envelope, used)) => (envelope, used, true),
        Err(_) => (Envelope::default(), data.len(), false),
    }
}

/// What a motion file has before its envelopes: `CCustomMotion::Load` and the version.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head<'a> {
    pub name: &'a [u8],
    pub start: i32,
    pub end: i32,
    pub fps: f32,
    pub version: u16,
    /// Bytes read
    pub size: usize,
}

impl Head<'_> {
    /// None if the data ends early.
    pub fn load(data: &[u8]) -> Option<Head<'_>> {
        let len = data.iter().position(|&b| b == 0)?;
        let rest = data[len + 1..].first_chunk::<14>()?;
        let word = |i: usize| u32::from_le_bytes([rest[i], rest[i + 1], rest[i + 2], rest[i + 3]]);
        Some(Head {
            name: &data[..len],
            start: word(0) as i32,
            end: word(4) as i32,
            fps: f32::from_bits(word(8)),
            version: u16::from_le_bytes([rest[12], rest[13]]),
            size: len + 1 + 14,
        })
    }

    /// The format of the envelopes and which channel (`EChannelType`) each of them is for. None for
    /// a version the engine does not know.
    pub fn channels(&self) -> Option<(Format, [u8; 6])> {
        match self.version {
            3 => Some((Format::Plain, [0, 1, 2, 3, 4, 5])),
            4 => Some((Format::Packed, [0, 1, 2, 4, 3, 5])), // pitch before heading
            5 => Some((Format::Packed, [0, 1, 2, 3, 4, 5])),
            _ => None,
        }
    }
}

/// `SAnimParams`: where in a motion the player is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    pub current: f32,
    pub tmp: f32,
    pub min: f32,
    pub max: f32,
    pub playing: i32,
    pub wrapped: i32,
}

impl Clock {
    /// `Set(start_frame, end_frame, fps)`
    pub fn set(&mut self, start: f32, end: f32, fps: f32) {
        self.min = start / fps;
        self.max = end / fps;
    }

    /// `Update`. As in C++, only passing the end counts; playing backwards goes on below the start.
    pub fn update(&mut self, dt: f32, speed: f32, looped: bool) {
        if self.playing == 0 {
            return;
        }
        self.wrapped = 0;
        self.current += speed * dt;
        if self.current > self.max {
            self.wrapped = 1;
            if looped {
                let len = self.max - self.min;
                let k = i_floor((self.current - self.min) / len) as f32;
                self.current -= k * len;
            } else {
                self.current = self.max;
            }
        }
        self.tmp = self.current;
    }
}

impl Clock {
    /// `Play`
    pub fn play(&mut self) {
        self.playing = 1;
        self.to_start();
    }

    /// `Stop`
    pub fn stop(&mut self) {
        self.playing = 0;
        self.to_start();
    }

    fn to_start(&mut self) {
        self.current = self.min;
        self.tmp = self.min;
    }
}

/// What went wrong, as bits. [`say_faults`] says each once.
pub mod fault {
    /// A time after the last key, where C++ read past the keys
    pub const PAST_LAST_KEY: u32 = 1;
    /// A curve has no exact place for the time, where C++ never returned
    pub const NO_PLACE: u32 = 2;
    /// The file ends early
    pub const CUT_SHORT: u32 = 4;
}

/// A motion of a file (`COMotion`)
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    pub start: i32,
    pub end: i32,
    pub fps: f32,
    /// By `EChannelType`: x, y, z, heading, pitch, bank
    pub curves: [Envelope; 6],
}

impl Default for Motion {
    fn default() -> Self {
        Motion { start: 0, end: 0, fps: 30.0, curves: Default::default() }
    }
}

/// What a file had where a motion was looked for
pub struct Loaded {
    pub motion: Motion,
    /// False for a version the engine does not know, and if there is not even a header. The motion
    /// then rests at the origin.
    pub known: bool,
    pub used: usize,
    /// See [`fault`]
    pub faults: u32,
}

impl Motion {
    pub fn load(data: &[u8]) -> Loaded {
        let mut motion = Motion::default();
        let Some(head) = Head::load(data) else {
            return Loaded { motion, known: false, used: 0, faults: fault::CUT_SHORT };
        };
        (motion.start, motion.end, motion.fps) = (head.start, head.end, head.fps);
        let mut used = head.size;
        let Some((format, channels)) = head.channels() else {
            return Loaded { motion, known: false, used, faults: 0 };
        };
        let mut faults = 0;
        for channel in channels {
            let (curve, size, whole) = load_envelope(&data[used..], format);
            motion.curves[channel as usize] = curve;
            used += size;
            if !whole {
                faults = fault::CUT_SHORT;
            }
        }
        Loaded { motion, known: true, used, faults }
    }

    /// `_Evaluate`: place and angles (pitch, heading, bank).
    pub fn at(&self, time: f32, faults: &mut u32) -> (Vec3, Vec3) {
        let mut value = |channel: usize| {
            let curve = &self.curves[channel];
            let (value, error) = evaluate(&curve.keys[..], curve.behavior, time);
            match error {
                None => {}
                Some(Error::NoConvergence) => *faults |= fault::NO_PLACE,
                Some(_) => *faults |= fault::PAST_LAST_KEY,
            }
            value
        };
        let at = Vec3::new(value(0), value(1), value(2));
        let (heading, pitch, bank) = (value(3), value(4), value(5));
        (at, Vec3::new(pitch, heading, bank))
    }

    /// A clock at the start of the motion, which does not run yet: `SAnimParams::Set`
    pub fn start_clock(&self, clock: &mut Clock) {
        clock.set(self.start as f32, self.end as f32, self.fps);
        clock.to_start();
    }

    /// `Length() / FPS()`
    pub fn seconds(&self) -> f32 {
        self.end.wrapping_sub(self.start).wrapping_add(1) as f32 / self.fps
    }
}

/// An object that moves along a motion (`CObjectAnimator`). C++ reads the first four: `XrRsAnimator`.
#[repr(C)]
#[derive(Debug, Default)]
pub struct Animator {
    pub place: Matrix,
    pub clock: Clock,
    pub speed: f32,
    pub looped: i32,
    /// The C++ also kept the others of an `.anms` file, but nothing ever asked for one by its name.
    motion: Option<Motion>,
    /// Is the motion chosen (`m_Current`)? Not after `Stop`.
    chosen: bool,
}

impl Animator {
    pub fn new() -> Animator {
        Animator { speed: 1.0, ..Default::default() }
    }

    /// `Clear`. The clock stays as it is.
    pub fn clear(&mut self) {
        self.motion = None;
        self.rest();
    }

    /// `SetActiveMotion(0)`
    fn rest(&mut self) {
        self.chosen = false;
        self.place = Matrix::IDENTITY;
    }

    /// Takes the motion of an `.anm` file, or the first of an `.anms` file (`many`), which starts with
    /// their number. None if the engine cannot read one of them. Else [`fault`]s.
    pub fn load(&mut self, mut data: &[u8], many: bool) -> Option<u32> {
        self.clear();
        let mut count = 1;
        if many {
            let (head, rest) = data.split_first_chunk::<4>()?;
            count = u32::from_le_bytes(*head);
            data = rest;
        }
        let mut faults = 0;
        for _ in 0..count {
            let loaded = Motion::load(data);
            if !loaded.known {
                return None;
            }
            faults |= loaded.faults;
            data = &data[loaded.used..];
            self.motion.get_or_insert(loaded.motion);
        }
        Some(faults)
    }

    /// `Play`. False if there is no motion.
    pub fn play(&mut self, looped: bool) -> bool {
        let Some(motion) = &self.motion else { return false };
        self.looped = looped as i32;
        motion.start_clock(&mut self.clock);
        self.clock.play();
        self.chosen = true;
        self.place = Matrix::IDENTITY;
        true
    }

    /// `Stop`
    pub fn stop(&mut self) {
        self.rest();
        self.clock.stop();
    }

    /// `Update`: the place at the time so far, then the clock goes on. Returns [`fault`]s.
    pub fn update(&mut self, dt: f32) -> u32 {
        let mut faults = 0;
        if let Some(motion) = self.motion.as_ref().filter(|_| self.chosen) {
            let (at, angles) = motion.at(self.clock.current, &mut faults);
            self.clock.update(dt, self.speed, self.looped != 0);
            self.place = place(at, angles);
        }
        faults
    }

    /// `GetLength`, in seconds
    pub fn seconds(&self) -> f32 {
        self.motion.as_ref().filter(|_| self.chosen).map_or(0.0, Motion::seconds)
    }
}

// ---- C interface, declared for C++ in src/xrEngine/xr_rs_motion.h ------------------------------

/// The bytes that C++ hands over.
///
/// # Safety
/// `data` must point to `len` bytes, or be null.
pub unsafe fn bytes<'a>(data: *const u8, len: u32) -> &'a [u8] {
    if data.is_null() || len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(data, len as usize)
    }
}

/// The motion in an `.anm` file. `None` if it holds something else.
pub fn chunk_of_motion(file: &[u8]) -> Option<&[u8]> {
    const MOTION: u32 = 0x1100;
    let mut r = Reader::new(file).ok()?;
    r.find_chunk(MOTION)?;
    file.get(r.tell() as usize..)
}

/// What became of loading a file
#[repr(i32)]
pub enum Read {
    Fine = 0,
    /// Neither the level nor the game has it.
    Missing = 1,
    /// The engine does not know it.
    Unknown = 2,
}

/// An `.anm` file, or an `.anms` file with several motions, of the level or the game. Any other leaves the object without a motion.
///
/// # Safety
/// `name` is a text.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_animator_load(animator: &mut Animator, name: *const c_char, faults: &mut u32) -> Read {
    let files = game::files();
    let Some(path) = files.find(&[c"$level$", c"$game_anims$"], CStr::from_ptr(name).to_bytes()) else { return Read::Missing };
    animator.clear();
    let many = match path.iter().rposition(|&c| c == b'.').map(|dot| &path[dot..]) {
        Some(b".anm") => false,
        Some(b".anms") => true,
        _ => return Read::Fine,
    };
    let Some(file) = files.open(&path) else { return Read::Missing };
    let data = if many { Some(&file[..]) } else { chunk_of_motion(&file) };
    match data.and_then(|data| animator.load(data, many)) {
        Some(found) => {
            *faults = found;
            Read::Fine
        }
        None => Read::Unknown,
    }
}

/// The same for the objects of the game, which ends without the motion.
///
/// # Safety
/// As before
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_animator_open(animator: &mut Animator, name: *const c_char) {
    let mut faults = 0;
    let why: &[u8] = match xr_rs_animator_load(animator, name, &mut faults) {
        Read::Fine => return say_faults(faults),
        Read::Missing => b"Can't find motion file '",
        Read::Unknown => b"Can't load motion. Incorrect file version: '",
    };
    crate::crash::fatal([why, CStr::from_ptr(name).to_bytes(), b"'."].concat());
}

/// Says each fault once.
pub(crate) fn say_faults(faults: u32) {
    static SAID: AtomicU32 = AtomicU32::new(0);
    if faults == 0 {
        return;
    }
    let new = faults & !SAID.fetch_or(faults, Relaxed);
    let lines = [
        "* xr_rs: a motion was asked for a time after its last key, went on with the last key",
        "* xr_rs: a curve of a motion has no exact place for a time, went on with the nearest one",
        "* xr_rs: a motion file ends early, its missing curves count as 0",
    ];
    for (i, line) in lines.into_iter().enumerate() {
        if new & 1 << i != 0 {
            crate::text_and_console::settings::say(line);
        }
    }
}

/// `name` is that of its file. Without a motion the game ends.
///
/// # Safety
/// It is a text.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_animator_play(animator: &mut Animator, looped: bool, name: *const c_char) {
    if !animator.play(looped) {
        crate::crash::fatal([b"OBJ ANIM::Cycle of '", CStr::from_ptr(name).to_bytes(), b"' not found."].concat());
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_animator_update(animator: &mut Animator, dt: f32) {
    say_faults(animator.update(dt));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<RawKey>(), size_of::<Clock>(), core::mem::offset_of!(Animator, looped)], [40, 24, 92]);
    }

    #[test]
    fn head_of_a_file() {
        let mut data = b"camera\0".to_vec();
        data.extend(1u32.to_le_bytes());
        data.extend(60u32.to_le_bytes());
        data.extend(30f32.to_le_bytes());
        data.extend(4u16.to_le_bytes());
        let head = Head::load(&data).unwrap();
        assert_eq!((head.name, head.start, head.end, head.fps, head.size), (&b"camera"[..], 1, 60, 30.0, 21));
        assert_eq!(head.channels(), Some((Format::Packed, [0, 1, 2, 4, 3, 5])));
        assert!((0..21).all(|n| Head::load(&data[..n]).is_none()));
    }

    #[test]
    fn cut_short() {
        let (envelope, used, whole) = load_envelope(&[1, 1, 2, 0, 9, 9], Format::Packed);
        assert_eq!((envelope.keys.len(), used, whole), (0, 6, false));
    }

    /// Where C++ crashes or hangs, the curve goes on with something near.
    #[test]
    fn where_cpp_has_no_value() {
        let key = |time, value, shape, param| Key { time, value, shape, param, ..Key::default() };
        // A behavior the engine does not know leaves the time past the last key.
        let keys = [key(5.0, 1.0, 3, [0.0; 4]), key(6.0, 2.0, 3, [0.0; 4])];
        let (value, error) = evaluate(&keys[..], [4, 7], 6.5);
        assert_eq!((value, error), (2.0, Some(Error::PastLastKey)));
        // Times this large are further apart than the exactness the search asks for.
        let keys = [key(1e6, 1.0, 5, [0.0; 4]), key(1e6 + 1.0, 2.0, 5, [0.0; 4])];
        let (value, error) = evaluate(&keys[..], [1, 1], 1e6 + 0.3125);
        assert!((1.0..=2.0).contains(&value), "{value} {error:?}");
    }

    #[test]
    fn clock_wraps() {
        let mut c = Clock { playing: 1, ..Clock::default() };
        c.set(30.0, 90.0, 30.0);
        c.current = 2.5;
        c.update(1.0, 1.0, true);
        assert_eq!((c.current, c.wrapped), (1.5, 1));
        c.update(9.0, 1.0, false);
        assert_eq!((c.current, c.wrapped), (3.0, 1));
    }
}

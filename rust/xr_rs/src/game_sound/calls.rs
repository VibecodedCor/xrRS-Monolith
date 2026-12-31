//! What the game does with the sounds of hands, weapons and levels: a [`Sound`] is one that somebody keeps and plays.

use crate::configs::Config;
use crate::math::Vec3;
#[cfg(windows)]
use crate::sound::engine::game::{self, SoundData};
use crate::sound::engine::sounds::{Change, Once};
use crate::{crash, engine_cpp, things};
use core::ffi::{c_int, c_void, CStr};
use core::ptr::{null, NonNull};

/// What a `ref_sound` points to, with one use of it. Null: there is no sound engine
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sound(*mut SoundData);

/// A `CObject` that a sound belongs to, for the engine alone. Null: nobody
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Who(pub *const c_void);

impl Who {
    pub const NOBODY: Who = Who(null());
}

/// Settings to read from. None: those of the game
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Ini(Option<NonNull<Config>>);

impl Ini {
    pub const SETTINGS: Ini = Ini(None);

    pub(crate) fn of(config: *const Config) -> Ini {
        Ini(NonNull::new(config.cast_mut()))
    }

    fn config(&self) -> &Config {
        // SAFETY: whoever gave it keeps it for the call.
        self.0.map_or_else(things::settings, |config| unsafe { config.as_ref() })
    }
}

/// How a sound is played: `sm_Looped`, `sm_2D`
pub const LOOPED: u32 = 1 << 0;
pub const IS_2D: u32 = 1 << 1;
const INTRO: u32 = 1 << 2;

/// Without Windows nothing is heard.
#[cfg(not(windows))]
#[allow(clippy::missing_safety_doc)]
mod game {
    use super::*;
    pub struct SoundData;
    impl SoundData {
        pub unsafe fn let_go(_: *mut SoundData) {}
    }
    pub unsafe fn made(_: *const core::ffi::c_char, _: c_int, _: c_int) -> *mut SoundData {
        core::ptr::null_mut()
    }
    pub unsafe fn file_of<'a>(_: *mut SoundData) -> Option<&'a CStr> {
        None
    }
    pub unsafe fn is_playing(_: *mut SoundData) -> bool {
        false
    }
    pub unsafe fn is_2d(_: *mut SoundData) -> bool {
        false
    }
    pub unsafe fn length(_: *mut SoundData) -> f32 {
        0.0
    }
    pub unsafe fn play_by(_: *mut SoundData, _: *mut c_void, _: u32, _: f32, _: Option<Vec3>) {}
    pub unsafe fn play_once(_: *mut SoundData, _: *mut c_void, _: u32, _: f32, _: Once) {}
    pub unsafe fn change_of(_: *mut SoundData, _: Change) {}
}
#[cfg(not(windows))]
use game::SoundData;

// SAFETY of all: the sounds come from [`create`] or [`Sound::of`] and are not freed yet.

impl Sound {
    /// That of a `ref_sound`, which keeps it
    ///
    /// # Safety
    /// It is null or one of these.
    pub unsafe fn of(sound: *mut c_void) -> Option<Sound> {
        sound.cast::<*mut SoundData>().as_ref().map(|data| Sound(*data))
    }
    /// The name of its file, if it has one
    pub fn file(&self) -> Option<&CStr> {
        unsafe { game::file_of(self.0) }
    }
}

pub fn create(name: &CStr, is_music: bool, game_type: i32) -> Sound {
    Sound(unsafe { game::made(name.as_ptr(), c_int::from(is_music), game_type) })
}
/// It goes on if it plays.
pub fn free(sound: Sound) {
    unsafe { SoundData::let_go(sound.0) }
}
pub fn is_playing(sound: Sound) -> bool {
    unsafe { game::is_playing(sound.0) }
}
/// Is it heard everywhere the same? It must be playing.
pub fn is_2d(sound: Sound) -> bool {
    unsafe { game::is_2d(sound.0) }
}
/// In seconds
pub fn length(sound: Sound) -> f32 {
    unsafe { game::length(sound.0) }
}
pub fn play(sound: Sound, who: Who, place: Vec3, flags: u32, delay: f32) {
    unsafe { game::play_by(sound.0, who.0.cast_mut(), flags, delay, Some(place)) }
}
/// Plays it so that nobody can change it any more, beside what it plays already.
pub fn play_once(sound: Sound, who: Who, place: Vec3, flags: u32, delay: f32, volume: f32, pitch: f32) {
    let how = Once { position: Some(place), volume: Some(volume), frequency: (pitch != 1.0).then_some(pitch), range: None };
    unsafe { game::play_once(sound.0, who.0.cast_mut(), flags, delay, how) }
}
/// Plays a track of music. Answers how loud scripts want it, which cannot refuse it: another one would be chosen in every frame.
pub fn play_track(sound: Sound) -> f32 {
    play(sound, Who::NOBODY, Vec3::ZERO, INTRO, 0.0);
    // SAFETY: scripts are open while there is a level.
    crate::game_around::volume_by_script(b"_G.COnLevelMusic", (sound.file().unwrap_or_default(),))
}
pub fn stop(sound: Sound) {
    unsafe { game::change_of(sound.0, Change::Stop) }
}
/// All that play
pub fn stop_all() {
    #[cfg(windows)]
    game::stop_all();
}
/// Lets it end.
pub fn fade(sound: Sound) {
    unsafe { game::change_of(sound.0, Change::StopSoon) }
}
pub fn set_volume(sound: Sound, volume: f32) {
    unsafe { game::change_of(sound.0, Change::Volume(volume)) }
}
pub fn set_pitch(sound: Sound, pitch: f32) {
    unsafe { game::change_of(sound.0, Change::Frequency(pitch)) }
}
pub fn move_to(sound: Sound, place: Vec3) {
    unsafe { game::change_of(sound.0, Change::Position(place)) }
}

/// Where in the level which reverb is heard, and what muffles sounds, as its files have them. None: there are none
pub fn hear(_zones: Option<&[u8]>, _walls: Option<&[u8]>) {
    #[cfg(windows)]
    game::hear(_zones, _walls);
}

/// The engine's `Random.randI`
pub fn random(below: u32) -> u32 {
    crate::graphics::painter::random().rand_i_range(0, below as i32) as u32
}
/// Another order of the numbers from 0 to `count`, and another one in each game
pub fn shuffled(count: u32) -> Vec<u32> {
    use std::hash::{BuildHasher, RandomState};
    let mut order: Vec<(u64, u32)> = (0..count).map(|i| (RandomState::new().hash_one(i), i)).collect();
    order.sort_unstable();
    order.into_iter().map(|(_, i)| i).collect()
}

pub fn has_section(ini: Ini, section: &CStr) -> bool {
    ini.config().section(section.to_bytes()).is_some()
}
/// Nothing if there is no such line
pub fn line(ini: Ini, section: &CStr, line: &CStr) -> Option<std::ffi::CString> {
    let line = ini.config().section(section.to_bytes())?.line(line.to_bytes())?;
    Some(line.second.c_str().unwrap_or_default().to_owned())
}
pub fn log(text: &str) {
    engine_cpp::say(text);
}
/// Ends the game.
pub fn fatal(text: &str) -> ! {
    crash::fatal(text)
}

//! What an NPC can say and when he says it: `CSoundPlayer` and `CSoundCollectionStorage`. C++ asks through `sound_player.h`.

use super::{item, item_count};
use crate::file_system::game::files;
use crate::graphics::hands as models;
use crate::handles::{Sound as Heard, ONCE};
use crate::math::scalar::i_floor;
use crate::math::Vec3;
use crate::object::Object;
use crate::scripts::bind::offer::Text;
use crate::scripts::calls::Function;
use core::ffi::c_char;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A sound. NPCs may speak on any thread.
struct Sound(Heard);
unsafe impl Send for Sound {}
unsafe impl Sync for Sound {}

impl Sound {
    /// Nothing if there is no such file, or it is broken
    fn load(name: &CStr, kind: u32) -> Option<Sound> {
        let is_there = files().exists(Some(c"$game_sounds$"), &[name.to_bytes(), b".ogg"].concat());
        is_there.then(|| Sound(Heard::of_kind(name, kind))).filter(|sound| sound.0.exists())
    }
}

fn now() -> u32 {
    unsafe { (*crate::engine_device::data()).time.global_ms }
}

/// Something that nobody can foretell
fn new_seed() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |since| (since.as_nanos() / 100) as u32)
}

/// `CRandom32::random`: every player and every collection has its own seed.
pub(crate) fn random32(seed: &mut u32, range: u32) -> u32 {
    *seed = seed.wrapping_mul(0x0808_8405).wrapping_add(1);
    ((*seed as u64 * range as u64) >> 32) as u32
}

/// `string_path`
const PATH_SIZE: usize = 520;

/// The names of the files that a collection looks for: each item of the prefix by itself, then
/// with the numbers from 0.
fn sample_names(prefix: &[u8], player_prefix: &[u8], max_count: u32, mut found: impl FnMut(&[u8])) {
    for i in 0..item_count(prefix) {
        let mut name = player_prefix.to_vec();
        name.extend_from_slice(item(prefix, i, PATH_SIZE));
        let length = name.len();
        found(&name);
        for number in 0..max_count {
            name.truncate(length);
            name.extend_from_slice((number as i32).to_string().as_bytes());
            found(&name);
        }
    }
}

/// `CSoundCollection::random_num`: the sample to play. Not the same twice in a row if there are
/// more than two.
fn choose_sample(seed: &mut u32, last: &mut u32, count: u32, id: u32) -> u32 {
    let chosen = if id != u32::MAX {
        id
    } else if count <= 2 {
        random32(seed, count)
    } else {
        loop {
            let chosen = random32(seed, count);
            if chosen != *last {
                break chosen;
            }
        }
    };
    *last = chosen;
    chosen
}

/// The samples of one kind of thing to say, shared by all who say it. `CSoundCollection`
struct Collection {
    about: About,
    samples: Vec<Sound>,
    choice: Mutex<Choice>,
}

/// `CSoundCollectionParams`
#[derive(PartialEq)]
struct About {
    prefix: CString,
    player_prefix: CString,
    max_count: u32,
    sound_type: u32,
}

struct Choice {
    seed: u32,
    last: u32,
}

/// `CSoundCollectionStorage`: all that have been loaded.
static COLLECTIONS: Mutex<Vec<Arc<Collection>>> = Mutex::new(Vec::new());

/// A lock is only held for a look at what is behind it, never while the game is asked.
fn open<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Collection {
    fn of(about: About) -> Arc<Collection> {
        let known = |list: &[Arc<Collection>]| list.iter().find(|c| c.about == about).cloned();
        if let Some(known) = known(&open(&COLLECTIONS)) {
            return known;
        }
        let seed = new_seed();
        let mut samples = Vec::new();
        sample_names(about.prefix.to_bytes(), about.player_prefix.to_bytes(), about.max_count, |name| {
            // Neither of the texts has a zero in it.
            samples.extend(CString::new(name).ok().and_then(|name| Sound::load(&name, about.sound_type)));
        });
        let new = Arc::new(Collection { about, samples, choice: Mutex::new(Choice { seed, last: u32::MAX }) });
        open(&COLLECTIONS).push(new.clone());
        new
    }

    fn choose(&self, id: u32) -> u32 {
        let Choice { seed, last } = &mut *open(&self.choice);
        choose_sample(seed, last, self.samples.len() as u32, id)
    }
}

/// The game ends: nobody says anything any more.
#[no_mangle]
pub extern "C" fn xr_rs_talkers_forget_samples() {
    drop(std::mem::take(&mut *open(&COLLECTIONS)));
}

/// Something that he may say. `CSoundCollectionParamsFull`
struct Line {
    priority: u32,
    mask: u32,
    bone: CString,
    /// Friends who hear it learn whom he fights.
    is_speech: bool,
    from: Arc<Collection>,
}

/// `CSoundSingle`: a sound that is playing or waiting for its time.
#[derive(Clone)]
struct Voice {
    priority: u32,
    /// Sounds that share a bit are not played at the same time.
    mask: u32,
    sound: Arc<Sound>,
    start_time: u32,
    stop_time: u32,
    started: bool,
    bone: u16,
}

impl Voice {
    /// Has it not been started although its time has come?
    fn is_due(&self, now: u32) -> bool {
        !self.started && now >= self.start_time
    }
    fn plays(&self) -> bool {
        self.sound.0.plays()
    }
    /// Where the bone is that it comes from
    unsafe fn place(&self, who: Object) -> Vec3 {
        let bones = models::bones(who.visual().cast());
        (*who.form()).place.transform((*models::bone(bones, self.bone)).c)
    }
}

/// `check_sound_legacy`: may this sound be played now? A lower number is more important.
fn may_play(voices: &[Voice], player_mask: u32, mask: u32, priority: u32) -> bool {
    mask & player_mask == 0 && !voices.iter().any(|v| v.mask & mask != 0 && v.priority <= priority)
}

/// `CSoundPlayer`: what an NPC can say and what he says. Nothing is locked while sounds or scripts are asked.
pub struct Player {
    who: Object,
    state: Mutex<State>,
}

struct State {
    seed: u32,
    /// What he may not say now
    mask: u32,
    lines: HashMap<u32, Line>,
    voices: Vec<Voice>,
    /// Goes before the name of each file: who of many speaks.
    prefix: CString,
}

/// What `add` is told
pub struct Lesson<'a> {
    /// The names of the files begin with it.
    pub prefix: &'a CStr,
    pub max_count: u32,
    /// `ESoundTypes`: what others take it for
    pub sound_type: u32,
    pub priority: u32,
    /// Sounds that share a bit are not played at the same time.
    pub mask: u32,
    pub bone: &'a CStr,
    pub is_speech: bool,
}

/// SAFETY of all: `who` is there as long as this is.
impl Player {
    pub(crate) fn new(who: Object) -> Player {
        let state = State { seed: new_seed(), mask: 0, lines: HashMap::new(), voices: Vec::new(), prefix: CString::default() };
        Player { who, state: Mutex::new(state) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        open(&self.state)
    }

    fn voices(&self) -> Vec<Voice> {
        self.state().voices.clone()
    }

    fn clear(&self) {
        let mut state = self.state();
        state.lines.clear();
        state.mask = 0;
        let voices = std::mem::take(&mut state.voices);
        drop(state);
        drop(voices);
    }

    /// He learns something new to say. Answers how many ways there are to say it, 0 if he can already.
    pub fn add(&self, kind: u32, lesson: &Lesson) -> u32 {
        let player_prefix = {
            let state = self.state();
            if state.lines.contains_key(&kind) {
                return 0;
            }
            state.prefix.clone()
        };
        let from = Collection::of(About { prefix: lesson.prefix.into(), player_prefix, max_count: lesson.max_count, sound_type: lesson.sound_type });
        let count = from.samples.len() as u32;
        let line = Line { priority: lesson.priority, mask: lesson.mask, bone: lesson.bone.into(), is_speech: lesson.is_speech, from };
        self.state().lines.insert(kind, line);
        count
    }

    pub fn remove(&self, kind: u32) {
        self.state().lines.remove(&kind);
    }

    pub fn prefix(&self) -> *const c_char {
        self.state().prefix.as_ptr()
    }

    pub fn set_prefix(&self, prefix: &CStr) {
        self.state().prefix = prefix.into();
    }

    /// What of the mask he says falls silent, and he says nothing of it until there is another mask.
    pub fn set_mask(&self, mask: u32) {
        self.state().mask = mask;
        self.remove_unwanted(mask);
    }

    pub(crate) fn fall_silent(&self, mask: u32) {
        let before = self.state().mask;
        self.set_mask(mask);
        self.set_mask(before);
    }

    /// `remove_inappropriate_sounds`: drops the sounds of the mask and those that have ended.
    fn remove_unwanted(&self, mask: u32) {
        for voice in self.voices() {
            if voice.mask & mask != 0 || (!voice.plays() && voice.stop_time <= now()) {
                self.state().voices.retain(|v| !Arc::ptr_eq(&v.sound, &voice.sound));
            }
        }
    }

    pub(crate) unsafe fn update(&self) {
        let mask = self.state().mask;
        self.remove_unwanted(mask);
        for voice in self.voices() {
            if voice.plays() {
                voice.sound.0.move_to(&voice.place(self.who));
            } else if voice.is_due(now()) {
                self.start(&voice);
            }
        }
    }

    unsafe fn start(&self, voice: &Voice) {
        voice.sound.0.play_from(self.who.address(), &voice.place(self.who), ONCE);
        self.state().voices.iter_mut().filter(|v| Arc::ptr_eq(&v.sound, &voice.sound)).for_each(|v| v.started = true);
    }

    /// `active_sound_count`
    pub fn active_count(&self, only_playing: bool) -> u32 {
        let active = |v: &&Voice| v.plays() || (!only_playing && v.start_time <= now());
        self.voices().iter().filter(active).count() as u32
    }

    /// `active_sound_type`
    pub(crate) fn is_type_active(&self, mask: u32) -> bool {
        self.voices().iter().any(|v| (v.plays() || v.start_time <= now()) && v.mask == mask)
    }

    /// He says something of this kind if nothing speaks against it. Scripts hear the name of the sample. `id`: which one, or `u32::MAX`
    pub unsafe fn say(&self, kind: u32, id: u32, delays: &Delays) {
        let (from, mask, priority, bone, is_speech) = {
            let state = self.state();
            let Some(line) = state.lines.get(&kind) else { return };
            if !may_play(&state.voices, state.mask, line.mask, line.priority) || line.from.samples.is_empty() {
                return;
            }
            (line.from.clone(), line.mask, line.priority, line.bone.clone(), line.is_speech)
        };
        self.remove_unwanted(mask);
        let bone = models::find(models::bones(self.who.visual().cast()), bone.as_ptr());
        assert!(bone != u16::MAX, "there is no such bone to speak with");
        let number = from.choose(id);
        let Some(sample) = from.samples.get(number as usize) else { return };
        let sound = Arc::new(Sound(sample.0.said(self.who.address(), is_speech)));
        let length = sound.0.length();
        {
            let mut state = self.state();
            let (start_time, stop_time) = schedule(&mut state.seed, delays, now(), length);
            state.voices.push(Voice { priority, mask, sound, start_time, stop_time, started: false, bone });
        }
        if let Some(told) = Function::find(b"_G.CAI_Stalker_OnPhraseCallback") {
            let About { prefix, player_prefix, .. } = &from.about;
            let name = CString::new([player_prefix.to_bytes(), prefix.to_bytes(), (number + 1).to_string().as_bytes()].concat()).unwrap_or_default();
            told.call((Text(name.as_ptr()), self.who.for_scripts()));
        }
        // It is heard at once if it need not wait.
        let last = self.state().voices.last().cloned();
        if let Some(voice) = last.filter(|voice| now() >= voice.start_time) {
            self.start(&voice);
        }
    }
}

// ---- for C++, sound_player.h ----

/// `XrRsLesson`
#[repr(C)]
pub struct CLesson {
    prefix: *const c_char,
    max_count: u32,
    sound_type: u32,
    priority: u32,
    mask: u32,
    bone: *const c_char,
    is_speech: bool,
}

pub(crate) unsafe fn text<'a>(text: *const c_char) -> &'a CStr {
    if text.is_null() { c"" } else { CStr::from_ptr(text) }
}

macro_rules! talkers {
    ($($(#[$about:meta])* fn $name:ident($it:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
        $(#[$about])*
        /// # Safety
        /// He is there, and texts are.
        #[no_mangle]
        pub unsafe extern "C-unwind" fn $name($it: &Player $(, $arg: $type)*) $(-> $result)? $body
    )*};
}

talkers! {
    /// `reload`: he forgets what he can say, and whose voice he has.
    fn xr_rs_talker_begin_again(it) {
        it.clear();
        it.set_prefix(c"");
    }
}

/// The limits that `play` is given.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Delays {
    pub max_start: u32,
    pub min_start: u32,
    pub max_stop: u32,
    pub min_stop: u32,
}

fn delay(seed: &mut u32, max: u32, min: u32) -> u32 {
    if max > min {
        random32(seed, max - min) + min
    } else {
        max
    }
}

/// When a sound starts, and when it makes room for others.
fn schedule(seed: &mut u32, delays: &Delays, now: u32, length: f32) -> (u32, u32) {
    let start = now.wrapping_add(delay(seed, delays.max_start, delays.min_start));
    let length = i_floor(length * 1000.0) as u32;
    (start, start.wrapping_add(length).wrapping_add(delay(seed, delays.max_stop, delays.min_stop)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let mut names = Vec::new();
        sample_names(b"talk_, hit", b"npc\\", 2, |n| names.push(String::from_utf8(n.to_vec()).unwrap()));
        assert_eq!(names, ["npc\\talk_", "npc\\talk_0", "npc\\talk_1", "npc\\hit", "npc\\hit0", "npc\\hit1"]);
    }

    #[test]
    fn no_sample_twice_in_a_row() {
        let (mut seed, mut last) = (1, u32::MAX);
        for _ in 0..1000 {
            let before = last;
            assert_ne!(choose_sample(&mut seed, &mut last, 3, u32::MAX), before);
        }
    }
}

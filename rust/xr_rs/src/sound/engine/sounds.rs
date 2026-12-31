//! All sounds together: which ones play, on which voices, what the AI is told, and what belongs to a frame. From
//! `SoundRender_Core*.cpp` and the parts of `SoundRender_Emitter*.cpp` that reach beyond the sound itself.
//!
//! What a sound works out for itself is in [`super::super::emitter`], and what is worked out for all of them in
//! [`super::super::manager`].
//!
//! The game keeps a [`Owner`] for each sound that it has loaded, C++ and counted. A sound that plays is an [`Emitter`],
//! which belongs to the [`Engine`]. Each points to the other while it plays.
//!
//! One lock guards everything that plays. It is let go before anything is called that may come back: the AI, and the
//! end of an owner, who may take things of the game along. The C++ had no lock, although the frame runs on the second
//! thread and others play sounds meanwhile. So here a call for a sound that has just ended does nothing.
//!
//! Odd behaviour of the C++ that is kept on purpose:
//!
//! * a sound that is taken off the voices because it is too far away has first taken the voice from another one;
//! * the priority of a voice stays when the device changes, and the sounds then fight for voices one after the other;
//! * numbers that only reverb zones of version 5 have are read and mixed, but not sent to OpenAL;
//! * a new level is only looked at for reverb when the listener has moved.

use super::super::emitter::{self, state, Emitter, FillError, Step, World};
use super::super::manager::{self, Listener, Voice as Level};
use super::super::{find, load_library, Environment, Params};
use super::al::GetProc;
use super::files::{lock, Facts, Files, Reader, Source, LINE_BYTES};
use super::host::Host;
use super::output::{ByHand, Feed, Opened, Output, Place};
use crate::file_system::game;
use crate::cdb::{Hit, Solid, Tri, OPT_CULL, OPT_ONLYNEAREST};
use crate::collector::Collector;
use crate::core_code::stream;
use crate::math::random::Shared;
use crate::math::{Vec3, PI, PI_MUL_2};
use core::ffi::{c_int, c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// `s_f_def_event_pulse`: seconds until the AI hears a sound again.
const PULSE: f32 = 0.5;
/// How sharp the ears of the AI and the listener are: sounds come from anywhere in a ball of this size.
const SOUND_RADIUS: f32 = 0.2;

/// The flags of `play`, `sm_*` in `Sound.h`.
const LOOPED: u32 = 1 << 0;
const IS_2D: u32 = 1 << 1;
const INTRO: u32 = 1 << 2;

/// What the game knows about a sound, `XrRsSndOwner`, the first part of a `ref_sound_data`.
#[repr(C)]
pub struct Owner {
    /// The file it plays now. It is never null for a sound that plays.
    pub(super) handle: *const Source,
    /// The sound, while it plays.
    pub(super) feedback: *mut Emitter,
    /// `esound_type`: 0 for effects, anything else is music.
    sound_type: c_int,
    /// For the AI.
    pub(super) game_type: c_int,
    /// Who makes the sound, a `CObject`.
    pub(super) object: *mut c_void,
    /// The files that come after this one.
    tails: [*const Source; 2],
    /// Of all files together
    bytes_total: u32,
    pub(super) seconds: f32,
}

impl Owner {
    /// `game_type`: -1 for the one that the file says
    pub(super) fn of(file: &Facts, sound_type: c_int, game_type: c_int) -> Owner {
        Owner {
            handle: (&raw const *file).cast(),
            feedback: null_mut(),
            sound_type,
            game_type: if game_type == -1 { file.params.game_type as c_int } else { game_type },
            object: null_mut(),
            tails: [core::ptr::null(); 2],
            bytes_total: file.format.bytes_total,
            seconds: file.format.seconds,
        }
    }

    /// Another one with the same files
    pub(super) fn again(&self, sound_type: c_int, game_type: c_int) -> Owner {
        // SAFETY: files stay until the sound engine ends.
        let file = unsafe { &(*self.handle).facts };
        Owner { tails: self.tails, bytes_total: self.bytes_total, seconds: self.seconds, ..Owner::of(file, sound_type, game_type) }
    }
}

/// `XrRsSndSettings`: where the console keeps the settings. They may change at any time.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Settings {
    /// `::Random`
    pub(super) random: *const Shared,
    pub(super) speed_of_sound: *const f32,
    pub(super) volume_effects: *const f32,
    pub(super) volume_effects_factor: *const f32,
    pub(super) volume_music: *const f32,
    pub(super) volume_music_factor: *const f32,
    pub(super) cull: *const f32,
    pub(super) rolloff: *const f32,
    pub(super) delay_power: *const f32,
    pub(super) delay_min_distance: *const f32,
    pub(super) velocity_power: *const f32,
    pub(super) velocity_alpha: *const f32,
    pub(super) max_distance_multiplier: *const f32,
    pub(super) max_ai_distance_multiplier: *const f32,
    /// How much of a sound comes through the walls of the level.
    pub(super) occlusion_scale: *const f32,
    pub(super) pitch_variation_power: *const f32,
    /// How long the reverb takes to change, in seconds.
    pub(super) reverb_change_time: *const f32,
    /// Is the reverb switched on? Bit 2.
    pub(super) flags: *const u32,
    pub(super) voices: *const c_int,
    pub(super) cache_megabytes: *const c_int,
    /// Do the numbers of the console count instead of those of the level?
    pub(super) reverb_by_hand: *const c_int,
    /// In the order of [`ByHand`]
    pub(super) reverb: [*const f32; 20],
    pub(super) reverb_decay_hf_limit: *const c_int,
}

/// `ss_EFX`
const WITH_REVERB: u32 = 1 << 2;

/// Another thread may be writing it.
///
/// # Safety
/// `setting` points to one.
unsafe fn read<T: Copy>(setting: *const T) -> T {
    setting.read_volatile()
}

/// For the statistics on the screen, `CSound_stats`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub(crate) rendered: u32,
    pub(crate) sounds: u32,
    pub(crate) cache_hits: u32,
    pub(crate) cache_misses: u32,
    pub(crate) events: u32,
}

/// What the game may change while a sound plays.
#[derive(Clone, Copy, Debug)]
pub enum Change {
    Position(Vec3),
    Frequency(f32),
    Range(f32, f32),
    Volume(f32),
    Priority(f32),
    To2D,
    ToIntro,
    To3D,
    Stop,
    /// Fades out first.
    StopSoon,
}

/// How a sound begins that nobody keeps hold of.
#[derive(Clone, Copy, Debug, Default)]
pub struct Once {
    pub position: Option<Vec3>,
    pub volume: Option<f32>,
    pub frequency: Option<f32>,
    pub range: Option<(f32, f32)>,
}

struct State {
    /// Until the device is opened there is none.
    output: Option<Output>,
    /// In the order in which they began. Each is a box of its own, because the game knows where it is.
    sounds: Vec<*mut Emitter>,
    /// What the AI hears at the end of the frame. Each counts as a user of its owner.
    events: Vec<(*mut Owner, f32)>,
    /// How many there were in the last frame.
    events_told: u32,
    /// To let go of when nothing is locked.
    gone: Vec<*mut Owner>,
    /// How far the AI hears sounds of a type, at least and at most, as scripts want it.
    ai_ranges: HashMap<i32, (f32, f32)>,
    /// Whom to tell what the AI hears. Null: nobody.
    handler: *const c_void,
    /// The walls of the level itself, a `CDB::MODEL` that belongs to the game.
    level: *const c_void,
    /// Those that are only there for sounds.
    walls: Option<Arc<Solid>>,
    /// Which reverb belongs where: the number of an environment for each side.
    zones: Option<Solid>,
    /// All reverbs there are. `None` if the game has no file with them.
    library: Option<Vec<Environment>>,
    reverb: Params,
    /// Where the reverb is going.
    reverb_there: Params,
    listener: Listener,
    listener_moved: bool,
    /// Of the frame, in seconds
    time: f32,
    time_delta: f32,
    frame: u32,
    pauses: i32,
}

/// The sound engine, `CSoundRender_Core`. There is one.
pub struct Engine {
    host: Host,
    settings: Settings,
    files: Files,
    /// `false` if the game was started without sound, or there is no device. Then nothing is played.
    present: AtomicBool,
    ready: AtomicBool,
    /// In a frame.
    busy: AtomicBool,
    pub devices_changed: AtomicBool,
    pub default_device_changed: AtomicBool,
    /// The same as in the state, for the ears of the AI, which may listen on any thread.
    walls: Mutex<Option<Arc<Solid>>>,
    state: Mutex<State>,
}

/// The reverb of a place without any.
fn no_reverb() -> Params {
    let mut p = Params::default();
    p.set_identity();
    p
}

impl Emitter {
    /// Reads again what the game or the next file may have changed.
    ///
    /// # Safety
    /// The owner is alive, if there is one.
    unsafe fn look_at_owner(&mut self) {
        let owner = self.owner.as_ref();
        self.has_owner = owner.is_some();
        self.sound_type = owner.map_or(0, |o| o.sound_type);
        self.game_type = owner.map_or(0, |o| o.game_type);
        self.length_sec = owner.map_or(0.0, |o| o.seconds);
        self.bytes_total = owner.map_or(0, |o| o.bytes_total);
        self.has_next_file = owner.is_some_and(|o| !o.tails[0].is_null());
        let file = owner.map(|o| &(*o.handle).facts);
        self.file_bytes = file.map_or(0, |f| f.format.bytes_total);
        self.sample_rate = file.map_or(0, |f| f.rate);
        self.channels = file.map_or(0, |f| f.channels);
    }

    /// `set_cursor`. Up to three files are played as one sound, and the next one begins where the last one ended.
    /// `true` if that changed the file.
    ///
    /// # Safety
    /// As above.
    unsafe fn go_to(&mut self, place: u32) -> bool {
        self.cursor = place;
        let Some(owner) = self.owner.as_mut() else { return false };
        let [next, last] = owner.tails;
        if next.is_null() || place < self.file_cursor.wrapping_add((*owner.handle).facts.format.bytes_total) {
            return false;
        }
        (owner.handle, owner.tails) = (next, [last, core::ptr::null()]);
        self.file_cursor = place;
        self.look_at_owner();
        true
    }

    fn is_playing(&self) -> bool {
        self.state != state::STOPPED
    }
}

/// Reads the files of a sound for its voice.
struct Playing<'a> {
    files: &'a Files,
    host: &'a Host,
    sound: &'a mut Emitter,
}

/// A piece of sound that is being put together.
struct Piece<'a> {
    files: &'a Files,
    host: &'a Host,
    reader: &'a mut Option<Reader>,
    out: &'a mut [u8],
}

// SAFETY, for both: whoever makes a `Playing` promises that the sound has an owner who is alive.
impl Feed for Playing<'_> {
    fn channels(&self) -> u32 {
        self.sound.channels
    }

    fn rate(&self) -> u32 {
        self.sound.sample_rate
    }

    fn fill(&mut self, reader: &mut Option<Reader>, out: &mut [u8]) {
        let size = out.len() as u32;
        match emitter::fill_block(self.sound, size, &mut Piece { files: self.files, host: self.host, reader, out }) {
            Ok(()) => {}
            Err(FillError::State) => self.host.stop(c"SOUND: Invalid emitter state", b""),
            Err(FillError::NoNextFile) => self.host.stop(c"a sound ends early and has no next file", b""),
        }
    }
}

impl emitter::Host for Piece<'_> {
    fn step(&mut self, e: &mut Emitter, step: Step) -> f32 {
        match step {
            Step::Fill { at, offset, size } if size != 0 => {
                let source = unsafe { &*(*e.owner).handle };
                self.files.read(source, self.reader, &mut self.out[at as usize..][..size as usize], offset);
            }
            Step::Zero { at, size } => self.out[at as usize..][..size as usize].fill(0),
            Step::SetCursor(place) => {
                if unsafe { e.go_to(place) } {
                    *self.reader = None;
                    *self.reader = self.files.open(unsafe { &*(*e.owner).handle });
                }
            }
            Step::BadTime => self.host.stop(c"a sound started at no time", b""),
            _ => {}
        }
        0.0
    }
}

/// What can be in the way of a sound.
struct Geometry<'a> {
    host: &'a Host,
    level: *const c_void,
    walls: Option<&'a Solid>,
    hits: Vec<Hit>,
}

impl manager::Level for Geometry<'_> {
    fn nearest(&mut self, start: Vec3, dir: Vec3, range: f32) -> Option<[Vec3; 3]> {
        // SAFETY: it is asked only if there is a level, and the game takes it back before it is gone.
        unsafe { self.host.nearest(self.level, start, dir, range) }
    }

    fn walls(&mut self, start: Vec3, dir: Vec3, range: f32) -> &[Hit] {
        if let Some(walls) = self.walls {
            walls.ray_query(start, dir, range, OPT_CULL, &mut |hit| self.hits.push(*hit));
        }
        &self.hits
    }
}

/// The engine while somebody works on it.
struct Work<'a> {
    engine: &'a Engine,
    s: &'a mut State,
}

// SAFETY, for the unsafe blocks here: the pointers in `State::sounds` are boxes, and only `frame` and `clear` drop them. An
// owner in a sound or an event is alive, because it has been held. `Step`s are taken for the sound that is given along, so
// that one is never reached through its pointer meanwhile: `others` are.
impl emitter::Host for Work<'_> {
    fn step(&mut self, e: &mut Emitter, step: Step) -> f32 {
        unsafe {
            match step {
                Step::StartTarget => self.take_voice(e),
                Step::StopTarget => self.leave_voice(e),
                Step::RewindTarget => {
                    if let (Some(n), Some(output)) = (e.voice, &mut self.s.output) {
                        output.rewind(n, &mut self.engine.playing(e));
                    }
                }
                Step::AllowPlay => {
                    let priority = self.priority(e);
                    return self.s.output.as_ref().is_some_and(|o| o.can_get_voice(priority)) as i32 as f32;
                }
                Step::Occlusion => return self.occlusion(e),
                Step::SetCursor(place) => {
                    // Outside of a voice's buffers this only happens to files without any length.
                    if let (true, Some(n), Some(output)) = (e.go_to(place), e.voice, &mut self.s.output) {
                        output.reopen(n, &*(*e.owner).handle, &self.engine.files);
                    }
                }
                Step::Propagate => self.propagate(e),
                Step::Stop => self.stop(e),
                Step::ReleaseOwner => self.release_owner(e),
                Step::BadTime => self.engine.host.stop(c"a sound started at no time", b""),
                Step::Fill { .. } | Step::Zero { .. } => {}
            }
        }
        0.0
    }
}

impl Work<'_> {
    fn world(&self) -> World {
        let s = &self.engine.settings;
        // SAFETY: the settings are there as long as the engine is.
        unsafe {
            World {
                time: self.s.time,
                time_delta: self.s.time_delta,
                listener: self.s.listener.position,
                speed_of_sound: read(s.speed_of_sound),
                volume_effects: read(s.volume_effects),
                volume_effects_factor: read(s.volume_effects_factor),
                volume_music: read(s.volume_music),
                volume_music_factor: read(s.volume_music_factor),
                cull: read(s.cull),
                rolloff: read(s.rolloff),
                delay_power: read(s.delay_power),
                delay_min_distance: read(s.delay_min_distance),
                velocity_power: read(s.velocity_power),
                velocity_alpha: read(s.velocity_alpha),
                max_distance_multiplier: read(s.max_distance_multiplier),
                max_ai_distance_multiplier: read(s.max_ai_distance_multiplier),
            }
        }
    }

    unsafe fn priority(&self, e: &Emitter) -> f32 {
        emitter::priority(e, self.s.listener.position, read(self.engine.settings.rolloff))
    }

    /// The sound, if it has not ended meanwhile.
    fn find(&self, sound: *mut Emitter) -> Option<*mut Emitter> {
        self.s.sounds.iter().copied().find(|&s| s == sound)
    }

    // ---- a sound and its voice ----

    /// `i_start`: gives a sound the least important voice.
    unsafe fn take_voice(&mut self, e: &mut Emitter) {
        let priority = self.priority(e);
        let Some(n) = self.s.output.as_ref().and_then(Output::lowest_voice) else {
            // It cannot be heard, and there is no voice left that it could have.
            e.voice = None;
            Self::play_on_unheard(e);
            return;
        };
        let other = self.voice_sound(n);
        if !other.is_null() && other != &raw mut *e {
            self.cancel(&mut *other);
        }
        e.voice = Some(n);
        let sound = &raw mut *e;
        if let Some(output) = &mut self.s.output {
            output.start(n, sound, &*(*e.owner).handle, &self.engine.files);
            output.voices[n].priority = priority;
        }
        if self.s.listener.position.distance_to(e.position) > e.max_distance && e.is_2d == 0 {
            self.cancel(e);
        }
    }

    fn voice_sound(&self, n: usize) -> *mut Emitter {
        self.s.output.as_ref().map_or(null_mut(), |o| o.voices[n].sound)
    }

    unsafe fn leave_voice(&mut self, e: &mut Emitter) {
        if let (Some(n), Some(output)) = (e.voice.take(), &mut self.s.output) {
            output.stop(n);
        }
    }

    /// Time passes for it, but it has no voice. `false` if it was not playing.
    fn play_on_unheard(e: &mut Emitter) -> bool {
        e.state = match e.state {
            state::PLAYING => state::SIMULATING,
            state::PLAYING_LOOPED => state::SIMULATING_LOOPED,
            _ => return false,
        };
        true
    }

    /// Its voice goes to somebody else.
    unsafe fn cancel(&mut self, e: &mut Emitter) {
        if !Self::play_on_unheard(e) {
            return self.engine.host.stop(c"Non playing ref_sound forced out of render queue", b"");
        }
        self.leave_voice(e);
    }

    /// Tells the voice where the sound is, how loud and how high.
    unsafe fn place_voice(&mut self, n: usize, e: &mut Emitter) {
        let settings = &self.engine.settings;
        let place = Place {
            min_distance: e.min_distance,
            max_distance: e.max_distance,
            position: e.position,
            velocity: e.velocity,
            is_2d: e.is_2d != 0,
            rolloff: read(settings.rolloff),
            volume: e.smooth_volume,
            freq: e.freq,
            speed_of_sound: read(settings.speed_of_sound),
        };
        let Some(pitch) = self.s.output.as_mut().and_then(|o| o.place(n, &place)) else { return };
        // The sound ends at another time now, unless it is looped.
        if e.paused == 0 && matches!(e.state, state::STARTING | state::PLAYING | state::SIMULATING) {
            e.time_to_stop = Level { gain: 0.0, pitch }.time_to_stop(self.s.time, e.time_started, e.length_sec);
        }
    }

    // ---- a sound and its owner ----

    /// `i_play`: a new sound.
    unsafe fn begin(&mut self, owner: *mut Owner, looped: bool, delay: f32) -> *mut Emitter {
        let settings = &self.engine.settings;
        let variation = 0.02 * (*settings.random).rand_fs(1.0) as f64 * read(settings.pitch_variation_power) as f64;
        let mut e = Box::new(Emitter::new(variation as f32));
        e.owner = owner;
        self.engine.host.hold(owner);
        e.look_at_owner();
        let limits = self.s.ai_ranges.get(&e.game_type).copied();
        emitter::start(&mut e, &self.world(), &(*(*owner).handle).facts.params, looped, delay, self.engine.host.now(), limits);
        let sound = Box::into_raw(e);
        (*owner).feedback = sound;
        self.s.sounds.push(sound);
        sound
    }

    unsafe fn change(&mut self, e: &mut Emitter, change: Change) {
        e.look_at_owner();
        match change {
            Change::Position(p) => emitter::set_position(e, p),
            Change::Frequency(f) => emitter::set_frequency(e, &self.world(), f),
            Change::Range(min, max) => (e.min_distance, e.max_distance) = (min, max),
            Change::Volume(v) => e.volume = if v.is_finite() { v } else { 0.0 },
            Change::Priority(p) => e.priority_scale = p,
            Change::To2D => (e.is_2d, e.priority_scale) = (1, 100.0),
            Change::ToIntro => (e.intro, e.is_2d, e.priority_scale) = (true, 1, 100.0),
            Change::To3D => e.is_2d = 0,
            Change::Stop => self.stop(e),
            Change::StopSoon => e.stopping = 1,
        }
    }

    /// `i_stop`. The next frame removes it.
    unsafe fn stop(&mut self, e: &mut Emitter) {
        e.rewind = 0;
        self.leave_voice(e);
        self.forget_events(e.owner);
        self.release_owner(e);
        e.state = state::STOPPED;
    }

    /// Nobody is told any more of what he does.
    fn forget_events(&mut self, owner: *mut Owner) {
        let gone = &mut self.s.gone;
        self.s.events.retain(|&(o, _)| {
            if o == owner {
                gone.push(o);
            }
            o != owner
        });
    }

    unsafe fn release_owner(&mut self, e: &mut Emitter) {
        if !e.owner.is_null() {
            (*e.owner).feedback = null_mut();
            self.s.gone.push(core::mem::replace(&mut e.owner, null_mut()));
        }
        e.look_at_owner();
    }

    /// `Event_Propagade`: lets the AI hear it at the end of the frame.
    unsafe fn propagate(&mut self, e: &mut Emitter) {
        const SPREAD: f32 = 0.030;
        let (low, high) = (PULSE - SPREAD, PULSE + SPREAD);
        e.time_to_propagate += low + (*self.engine.settings.random).rand_f_max(high - low);
        let Some(owner) = e.owner.as_ref() else { return };
        if owner.game_type == 0 || owner.object.is_null() || self.s.handler.is_null() {
            return;
        }
        if let Some(range) = emitter::event_range(e) {
            self.engine.host.hold(e.owner);
            self.s.events.push((e.owner, range));
        }
    }

    unsafe fn occlusion(&mut self, e: &mut Emitter) -> f32 {
        let jitter = self.engine.random_dir();
        let scale = read(self.engine.settings.occlusion_scale);
        let mut geometry = Geometry { host: &self.engine.host, level: self.s.level, walls: self.s.walls.as_deref(), hits: Vec::new() };
        let has_level = !self.s.level.is_null();
        manager::occlusion(self.s.listener.position, e.position, jitter, SOUND_RADIUS, scale, has_level, &mut e.occluder, &mut geometry)
    }

    // ---- a frame ----

    unsafe fn update(&mut self, sound: *mut Emitter) {
        let e = &mut *sound;
        e.look_at_owner();
        emitter::update(e, &self.world(), self.s.time_delta, self);
        e.frame = self.s.frame;
    }

    /// Everything up to telling the AI.
    unsafe fn frame(&mut self, position: Vec3, dir: Vec3, up: Vec3) {
        if self.engine.devices_changed.swap(false, Relaxed) && self.s.output.as_mut().is_some_and(|o| o.refresh_devices()) {
            self.switch_device(None);
        }
        if self.engine.default_device_changed.swap(false, Relaxed) && self.s.output.as_ref().is_some_and(Output::follows_default) {
            self.switch_device(None);
        }
        let now = self.engine.host.now();
        self.s.time_delta = now - self.s.time;
        self.s.time = now;
        self.s.frame = self.s.frame.wrapping_add(1);
        self.update_sounds();
        let pending = self.fill_voices();
        self.update_reverb(position);
        self.move_listener(position, dir, up);
        // New ones begin all together.
        for n in pending {
            let sound = self.voice_sound(n);
            if let (false, Some(output)) = (sound.is_null(), &mut self.s.output) {
                let dry = (*sound).intro;
                output.render(n, &mut self.engine.playing(&mut *sound), dry);
            }
        }
        self.s.events_told = self.s.events.len() as u32;
    }

    fn voice_count(&self) -> usize {
        self.s.output.as_ref().map_or(0, |o| o.voices.len())
    }

    /// First those that have a voice, so that others know how important the voices are.
    unsafe fn update_sounds(&mut self) {
        for n in 0..self.voice_count() {
            let sound = self.voice_sound(n);
            if !sound.is_null() {
                self.update(sound);
            }
            // The update can end it.
            let sound = self.voice_sound(n);
            let priority = if sound.is_null() { -1.0 } else { self.priority(&*sound) };
            if let Some(output) = &mut self.s.output {
                output.voices[n].priority = priority;
            }
        }
        let mut i = 0;
        while let Some(&sound) = self.s.sounds.get(i) {
            if (*sound).frame != self.s.frame {
                self.update(sound);
            }
            if (*sound).is_playing() {
                i += 1;
            } else {
                self.s.sounds.remove(i);
                self.release_owner(&mut *sound);
                drop(Box::from_raw(sound));
            }
        }
    }

    /// The voices that have a new sound, which begins at the end of the frame.
    unsafe fn fill_voices(&mut self) -> Vec<usize> {
        let mut pending = Vec::new();
        for n in 0..self.voice_count() {
            let sound = self.voice_sound(n);
            if sound.is_null() {
                continue;
            }
            if !self.s.output.as_ref().is_some_and(|o| o.voices[n].rendering) {
                pending.push(n);
                continue;
            }
            self.place_voice(n, &mut *sound);
            if let Some(output) = &mut self.s.output {
                output.refill(n, &mut self.engine.playing(&mut *sound));
            }
        }
        for &n in &pending {
            self.place_voice(n, &mut *self.voice_sound(n));
        }
        pending
    }

    unsafe fn update_reverb(&mut self, position: Vec3) {
        if !self.s.output.as_ref().is_some_and(Output::has_reverb) {
            return;
        }
        if core::mem::take(&mut self.s.listener_moved) {
            self.s.reverb_there = self.reverb_at(position);
        }
        let settings = &self.engine.settings;
        let (from, step) = (self.s.reverb, manager::reverb_blend(self.s.time_delta, read(settings.reverb_change_time)));
        self.s.reverb.lerp(&from, &self.s.reverb_there, step);
        let by_hand = (read(settings.reverb_by_hand) != 0)
            .then(|| ByHand { values: settings.reverb.map(|v| read(v)), decay_hf_limit: read(settings.reverb_decay_hf_limit) });
        if let Some(output) = &self.s.output {
            output.set_reverb(&self.s.reverb, by_hand.as_ref());
        }
    }

    /// `get_environment`: that of the zone below.
    fn reverb_at(&self, position: Vec3) -> Params {
        let mut below = None;
        if let Some(zones) = &self.s.zones {
            zones.ray_query(position, Vec3::new(0.0, -1.0, 0.0), 1000.0, OPT_ONLYNEAREST, &mut |hit| below = below.or(Some(*hit)));
        }
        below
            .and_then(|hit| self.s.library.as_ref()?.get(manager::environment_of(hit.verts, hit.dummy) as usize))
            .map_or_else(no_reverb, |e| e.params)
    }

    unsafe fn move_listener(&mut self, position: Vec3, dir: Vec3, up: Vec3) {
        let (dt, w) = (self.s.time_delta, &self.engine.settings);
        if self.s.listener.update(position, dir, up, dt, read(w.velocity_power), read(w.velocity_alpha)) {
            self.s.listener_moved = true;
        }
        if let Some(output) = &self.s.output {
            output.set_listener(&self.s.listener);
        }
    }

    // ---- everything at once ----

    /// Whoever paused a sound has to let it go on.
    unsafe fn pause(&mut self, pause: bool) -> i32 {
        let s = &mut *self.s;
        let (from, to) = if pause { (0, s.pauses + 1) } else { (s.pauses, 0) };
        s.pauses += if pause { 1 } else { -1 };
        for &sound in &s.sounds {
            if (*sound).paused == from {
                (*sound).paused = to;
            }
        }
        s.pauses
    }

    /// `None`: the default one. The sounds go on there.
    unsafe fn switch_device(&mut self, name: Option<&CStr>) {
        let reverb = self.engine.wants_reverb();
        if !self.s.output.as_mut().is_some_and(|o| o.open_next(name)) {
            return;
        }
        self.pause(true);
        if let Some(output) = &mut self.s.output {
            output.change_device(reverb);
        }
        for i in 0..self.s.sounds.len() {
            let sound = self.s.sounds[i];
            if (*sound).voice.is_some() {
                self.take_voice(&mut *sound);
            }
        }
        self.pause(false);
        let host = &self.engine.host;
        host.log(&[b"SOUND: Switched to device: ", host.device().to_bytes()]);
    }
}

/// Safety, for the functions that are not safe: whoever makes an `Engine` promises that `host` and `settings` are what they
/// should be. Every `Owner` is alive, and has a file. A sound may have ended.
impl Engine {
    /// `other_rates`: are sounds played that are not at 44100 Hz?
    pub fn new(host: Host, settings: Settings, other_rates: bool) -> Engine {
        let state = State {
            output: None,
            sounds: Vec::new(),
            events: Vec::new(),
            events_told: 0,
            gone: Vec::new(),
            ai_ranges: HashMap::new(),
            handler: core::ptr::null(),
            level: core::ptr::null(),
            walls: None,
            zones: None,
            library: None,
            reverb: no_reverb(),
            reverb_there: no_reverb(),
            listener: Listener::default(),
            listener_moved: false,
            time: host.now(),
            time_delta: 0.0,
            frame: 0,
            pauses: 1,
        };
        Engine {
            host,
            settings,
            files: Files::new(host, game::files(), other_rates),
            present: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            devices_changed: AtomicBool::new(false),
            default_device_changed: AtomicBool::new(false),
            walls: Mutex::new(None),
            state: Mutex::new(state),
        }
    }

    /// Locks, works, unlocks, and lets go of the owners whom nobody needs any more.
    fn with<R>(&self, work: impl FnOnce(&mut Work) -> R) -> R {
        let (result, gone) = {
            let s = &mut *lock(&self.state);
            (work(&mut Work { engine: self, s }), core::mem::take(&mut s.gone))
        };
        for owner in gone {
            // SAFETY: each has been held once for being in the list.
            unsafe { self.host.let_go(owner) };
        }
        result
    }

    fn playing<'a>(&'a self, sound: &'a mut Emitter) -> Playing<'a> {
        Playing { files: &self.files, host: &self.host, sound }
    }

    fn random_dir(&self) -> Vec3 {
        // SAFETY: the generator is there as long as the engine is.
        let random = unsafe { &*self.settings.random };
        let z = random.rand_f_max(PI);
        Vec3::dir_of(z, random.rand_f_max(PI_MUL_2))
    }

    fn wants_reverb(&self) -> bool {
        // SAFETY: as above
        unsafe { read(self.settings.flags) & WITH_REVERB != 0 }
    }

    // ---- beginning and end ----

    /// Looks for devices. `get` is `alcGetProcAddress`. Returns how many there are.
    pub unsafe fn find_devices(&self, get: GetProc) -> usize {
        let mut output = match Output::new(self.host, get) {
            Ok(output) => output,
            Err(name) => {
                self.host.stop(c"OpenAL has no function", name.to_bytes());
                return 0;
            }
        };
        let count = output.find_devices();
        self.with(|w| w.s.output = Some(output));
        self.present.store(true, Relaxed);
        count
    }

    /// Opens the device that the settings name, and gets everything ready. `prefetch`: loads every sound of the game now,
    /// on that many threads.
    pub unsafe fn start(&self, prefetch: Option<usize>) -> Opened {
        let opened = self.with(|w| w.s.output.as_mut().map_or(Opened::NoDevice, |o| o.open(self.wants_reverb())));
        if opened != Opened::Yes {
            self.present.store(false, Relaxed);
            return opened;
        }
        self.host.start_clock();
        let library = self.load_library();
        self.with(|w| (w.s.listener, w.s.library) = (Listener::default(), library));
        self.make_cache();
        self.ready.store(true, Relaxed);
        if let Some(threads) = prefetch {
            let from = self.host.now();
            let count = self.files.load_all(threads);
            let text = format!("Finished creating {count} sound sources. Duration: {} ms", ((self.host.now() - from) * 1000.0) as u32);
            self.host.log(&[text.as_bytes()]);
        }
        let voices = read(self.settings.voices);
        self.with(|w| w.s.output.as_mut().map(|o| o.add_voices(voices as u32)));
        opened
    }

    fn load_library(&self) -> Option<Vec<Environment>> {
        const NAME: &[u8] = b"sEnvironment.xr";
        let files = game::files();
        let path = files.path_in(c"$game_data$", NAME);
        let file = files.open(&path).filter(|file| !file.is_empty())?;
        match load_library(&file) {
            Ok(library) => Some(library),
            Err(why) => {
                self.host.log(&[b"! SOUND: there is no reverb, because ", &path, format!(" is damaged: {why}").as_bytes()]);
                None
            }
        }
    }

    fn make_cache(&self) {
        // SAFETY: as above
        let kilobytes = unsafe { read(self.settings.cache_megabytes) } as u32 * 1024;
        let lines = self.files.set_cache(kilobytes);
        if lines == 0 {
            self.host.stop(c"The cache for sounds has a size that is not possible", b"");
        }
        let size = lines as u64 * LINE_BYTES as u64 / 1024;
        self.host.log(&[format!("* sound : cache: {size} kb, {lines} lines, {LINE_BYTES} bpl").as_bytes()]);
    }

    /// For settings that only count from now on (`_restart`).
    pub fn restart(&self) {
        self.make_cache();
        self.with(|w| w.s.listener_moved = true);
    }

    /// The end of everything. Whatever still plays ends without a word.
    pub unsafe fn clear(&self) {
        self.ready.store(false, Relaxed);
        self.present.store(false, Relaxed);
        self.with(|w| {
            w.s.library = None;
            for sound in core::mem::take(&mut w.s.sounds) {
                w.release_owner(&mut *sound);
                drop(Box::from_raw(sound));
            }
            let events = core::mem::take(&mut w.s.events);
            w.s.gone.extend(events.into_iter().map(|(owner, _)| owner));
            if let Some(mut output) = w.s.output.take() {
                output.close();
            }
        });
        self.files.clear();
    }

    pub fn is_present(&self) -> bool {
        self.present.load(Relaxed)
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Relaxed)
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Relaxed)
    }

    // ---- sounds ----

    /// The file of that name. It stays where it is until [`Engine::clear`].
    pub fn source(&self, name: &[u8]) -> *const Facts {
        self.files.get(name).as_ptr().cast()
    }

    /// `play` and `play_at_pos`. If the sound still plays, it begins again.
    pub unsafe fn play(&self, owner: *mut Owner, object: *mut c_void, flags: u32, delay: f32, position: Option<Vec3>) {
        self.with(|w| {
            (*owner).object = object;
            let sound = match w.find((*owner).feedback) {
                Some(sound) => {
                    (*sound).look_at_owner();
                    emitter::rewind(&mut *sound, self.host.now(), w);
                    sound
                }
                None => w.begin(owner, flags & LOOPED != 0, delay),
            };
            if let Some(position) = position {
                w.change(&mut *sound, Change::Position(position));
            }
            w.set_mode(&mut *sound, flags);
        });
    }

    /// `play_no_feedback`: `owner` is new, and the game does not keep it.
    pub unsafe fn play_once(&self, owner: *mut Owner, flags: u32, delay: f32, how: Once) {
        self.with(|w| {
            let e = &mut *w.begin(owner, flags & LOOPED != 0, delay);
            w.set_mode(e, flags);
            let changes = [
                how.position.map(Change::Position),
                how.frequency.map(Change::Frequency),
                how.range.map(|(min, max)| Change::Range(min, max)),
                how.volume.map(Change::Volume),
            ];
            for change in changes.into_iter().flatten() {
                w.change(e, change);
            }
        });
    }

    /// `attach_tail`: one more file to play after the others. There can be two.
    pub unsafe fn attach_tail(&self, owner: *mut Owner, name: &[u8]) {
        if !(*owner).tails.contains(&core::ptr::null()) {
            return;
        }
        let source = self.files.get(name).as_ptr();
        // A voice takes only one rate at a time.
        let before = [(*owner).handle, (*owner).tails[0]].into_iter().filter_map(|s| s.as_ref()).find(|s| s.facts.rate != 0);
        let next = &*source;
        if let Some(before) = before.filter(|b| next.facts.rate != 0 && next.facts.rate != b.facts.rate) {
            let (name, before) = (next.name().to_bytes(), before.name().to_bytes());
            self.host.log(&[b"! Sound '", name, b"' is left out, because it has another sample rate than '", before, b"' before it"]);
            return;
        }
        self.with(|w| {
            let owner = &mut *owner;
            let Some(free) = owner.tails.iter_mut().find(|t| t.is_null()) else { return };
            if !name.is_empty() {
                *free = source;
            }
            let format = &(*source).facts.format;
            owner.bytes_total = owner.bytes_total.wrapping_add(format.bytes_total);
            owner.seconds += format.seconds;
            if let Some(sound) = w.find(owner.feedback) {
                (*sound).time_to_stop += format.seconds;
            }
        });
    }

    pub unsafe fn change(&self, sound: *mut Emitter, change: Change) {
        self.with(|w| {
            if let Some(sound) = w.find(sound) {
                w.change(&mut *sound, change);
            }
        });
    }

    /// What a sound says, or `otherwise` if it has ended.
    pub unsafe fn ask<R>(&self, sound: *mut Emitter, otherwise: R, f: impl FnOnce(&Emitter) -> R) -> R {
        self.with(|w| match w.find(sound) {
            Some(sound) => f(&*sound),
            None => otherwise,
        })
    }

    /// In milliseconds
    /// Its `CSound_params`. They stay until the sound ends. Zeros if it has.
    pub unsafe fn params(&self, sound: *mut Emitter) -> *const c_void {
        static ENDED: [u32; 23] = [0; 23];
        if self.ask(sound, false, |_| true) { (&raw const (*sound).placed).cast() } else { ENDED.as_ptr().cast() }
    }

    pub unsafe fn play_time(&self, sound: *mut Emitter) -> u32 {
        let time = self.with(|w| w.s.time);
        self.ask(sound, 0, |e| emitter::play_time(e, time))
    }

    pub unsafe fn stop_all(&self) {
        self.with(|w| {
            for i in 0..w.s.sounds.len() {
                let sound = w.s.sounds[i];
                w.stop(&mut *sound);
            }
        });
    }

    /// Returns how often it has been paused more than let go on, plus one.
    pub unsafe fn pause(&self, pause: bool) -> i32 {
        self.with(|w| w.pause(pause))
    }

    /// An object of the game is gone.
    pub unsafe fn forget_object(&self, object: *mut c_void) {
        if object.is_null() {
            return;
        }
        self.with(|w| {
            for &sound in &w.s.sounds {
                if let Some(owner) = (*sound).owner.as_mut().filter(|o| o.object == object) {
                    owner.object = null_mut();
                }
            }
        });
    }

    // ---- the frame ----

    pub unsafe fn frame(&self, position: Vec3, dir: Vec3, up: Vec3) {
        if !self.is_ready() {
            return;
        }
        self.busy.store(true, Relaxed);
        self.with(|w| w.frame(position, dir, up));
        // Whoever hears something can make sounds and end them, so nothing is locked, and the list is looked at again.
        let mut i = 0;
        while let Some((handler, owner, range)) = self.with(|w| {
            let &(owner, range) = w.s.events.get(i)?;
            self.host.hold(owner);
            Some((w.s.handler, owner, range))
        }) {
            if !handler.is_null() {
                self.host.tell(handler, owner, range);
            }
            self.host.let_go(owner);
            i += 1;
        }
        self.with(|w| {
            let events = core::mem::take(&mut w.s.events);
            w.s.gone.extend(events.into_iter().map(|(owner, _)| owner));
        });
        self.busy.store(false, Relaxed);
    }

    // ---- the level and the AI ----

    pub fn set_handler(&self, handler: *const c_void) {
        self.with(|w| w.s.handler = handler);
    }

    /// Limits of 0 or less are none.
    pub fn set_ai_range(&self, game_type: i32, min: f32, max: f32) {
        self.with(|w| {
            if min <= 0.0 && max <= 0.0 {
                w.s.ai_ranges.remove(&game_type);
            } else {
                w.s.ai_ranges.insert(game_type, (min, max));
            }
        });
    }

    pub fn clear_ai_ranges(&self) {
        self.with(|w| w.s.ai_ranges.clear());
    }

    /// `level` is a `CDB::MODEL` that stays until this is called again, or null.
    pub unsafe fn set_level(&self, level: *const c_void) {
        self.with(|w| w.s.level = level);
    }

    /// The contents of `level.som`, or `None` if the level has none.
    pub fn set_walls(&self, file: Option<&[u8]>) {
        let walls = file.and_then(|file| {
            let read = read_walls(file);
            if read.is_none() {
                self.host.stop(c"Corrupted SOM file", b"");
            }
            // One wall alone is none, as in the C++, where the game stopped then.
            let Collector { verts, faces } = read?;
            Solid::new(verts, faces).map(Arc::new)
        });
        lock(&self.walls).clone_from(&walls);
        self.with(|w| w.s.walls = walls);
    }

    /// The contents of `level.snd_env`, or `None` if the level has none.
    pub fn set_zones(&self, file: Option<&[u8]>) {
        self.with(|w| {
            w.s.zones = None;
            let (Some(file), Some(library)) = (file, &w.s.library) else { return };
            match read_zones(file, library) {
                Ok((verts, tris)) => w.s.zones = Solid::new(verts, tris),
                Err(why) => self.host.stop(c"Corrupted level.snd_env:", why.as_bytes()),
            }
        });
    }

    /// How much of a sound gets to an ear of the AI (`get_occlusion_to`). `dispersion`: how big the source is.
    pub fn occlusion_to(&self, ear: Vec3, position: Vec3, dispersion: f32) -> f32 {
        let Some(walls) = lock(&self.walls).clone() else { return 1.0 };
        let mut geometry = Geometry { host: &self.host, level: core::ptr::null(), walls: Some(&walls), hits: Vec::new() };
        manager::occlusion_to(ear, position, self.random_dir(), dispersion, &mut geometry)
    }

    pub fn listener(&self) -> Vec3 {
        self.with(|w| w.s.listener.position)
    }

    // ---- the device ----

    pub unsafe fn switch_device(&self, name: Option<&CStr>) {
        self.with(|w| w.switch_device(name));
    }

    pub unsafe fn set_volume(&self, volume: f32) {
        if self.is_present() {
            self.with(|w| w.s.output.as_ref().map(|o| o.set_volume(volume)));
        }
    }

    pub unsafe fn loudness(&self) -> Option<[f32; 3]> {
        self.with(|w| w.s.output.as_ref()?.loudness())
    }

    // ---- statistics ----

    pub fn statistics(&self) -> Stats {
        let (cache_hits, cache_misses) = self.files.take_statistics();
        self.with(|w| Stats {
            rendered: w.s.output.as_ref().map_or(0, |o| o.voices.iter().filter(|v| v.rendering).count()) as u32,
            sounds: w.s.sounds.len() as u32,
            cache_hits,
            cache_misses,
            events: w.s.events_told,
        })
    }
}

impl Work<'_> {
    /// Sounds in stereo have no place.
    unsafe fn set_mode(&mut self, e: &mut Emitter, flags: u32) {
        if flags & IS_2D != 0 || e.channels == 2 {
            self.change(e, Change::To2D);
        }
        if flags & INTRO != 0 {
            self.change(e, Change::ToIntro);
        }
    }
}

/// `set_geometry_som`. `None` if the file is damaged.
fn read_walls(file: &[u8]) -> Option<Collector> {
    /// Corners that are closer together than this are the same one.
    const EPS: f32 = 0.01;
    let mut file = stream::Reader::new(file).ok()?;
    file.find_chunk(0)?; // the version, which is 0
    let chunk = file.open_chunk(1).ok()??;
    let mut all = Collector::default();
    for wall in manager::read_walls(chunk.data()) {
        let [a, b, c] = wall.verts;
        all.add_face_packed([a, b, c], wall.lets_through, EPS);
        if wall.two_sided {
            all.add_face_packed([c, b, a], wall.lets_through, EPS);
        }
    }
    Some(all)
}

/// `set_geometry_env`: the triangles with the numbers of the library.
fn read_zones(file: &[u8], library: &[Environment]) -> Result<(Vec<Vec3>, Vec<Tri>), String> {
    let mut file = stream::Reader::new(file).map_err(|e| e.to_string())?;
    let mut chunk = |id| match file.open_chunk(id) {
        Ok(Some(chunk)) => Ok(chunk),
        Ok(None) => Err(format!("it has no part {id}")),
        Err(e) => Err(e.to_string()),
    };
    let (names, geometry) = (chunk(0)?, chunk(1)?);
    let mut ids = Vec::new();
    let mut names = names.reader();
    while !names.eof() {
        let name = names.any_string_z_in_chunk();
        let id = find(library, name).ok_or_else(|| format!("there is no reverb {}", String::from_utf8_lossy(name)))?;
        ids.push(id as u16);
    }

    // `hdrCFORM`: version, numbers of corners and triangles, and a box around it all
    const HEADER: usize = 9 * 4;
    let words: Vec<u32> = geometry.memory().chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
    let short = || "it ends too early".to_string();
    let (&[_, corners, faces, ..], Some(rest)) = (&words[..], words.get(HEADER / 4..)) else { return Err(short()) };
    let (verts, rest) = rest.split_at_checked(corners as usize * 3).ok_or_else(short)?;
    let tris = rest.get(..faces as usize * 4).ok_or_else(short)?;
    let verts = verts.chunks_exact(3).map(|v| Vec3::new(f32::from_bits(v[0]), f32::from_bits(v[1]), f32::from_bits(v[2]))).collect();
    let mut tris: Vec<_> = tris.chunks_exact(4).map(|t| Tri { verts: [t[0], t[1], t[2]], dummy: t[3] }).collect();
    if !manager::renumber_environments(&mut tris, &ids) {
        return Err("a zone has a reverb that is not in its list".into());
    }
    Ok((verts, tris))
}

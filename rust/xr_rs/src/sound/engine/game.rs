//! `CSound_manager_interface`, `CSound_emitter` and `ref_sound_data`: the sound engine as the rest of the game calls it, and what it
//! needs of the game itself

use super::super::emitter::Emitter;
use super::al::GetProc;
use super::host::Host;
use super::output::Opened;
use super::sounds::{Change, Engine, Once, Owner, Settings, Stats};
use super::notify;
use crate::cdb::{self, LevelModel, OPT_ONLYNEAREST};
use crate::core_math::{processor, start};
use crate::engine_core::{clocks, memory, program, say::say, streams::GameReader};
use crate::engine_settings::*;
use crate::game_settings::{psSoundMaxAIDistanceMultiplier, psSoundMaxDistanceMultiplier};
use crate::math::Vec3;
use crate::text_and_console::console_ffi;
use crate::{crash, windows_api};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use crate::level_heard::{Heard, Sounding};
use core::sync::atomic::{fence, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use Ordering::{Acquire, Relaxed, Release};

/// `CSound_manager_interface`: C++ needs an address to call its functions with.

/// `xr_token`: one of a list to choose from. The last one has no name.
#[repr(C)]
pub struct Choice {
    name: *const c_char,
    id: i32,
}

/// The devices for the menu
static mut DEVICES: *const Choice = null();
// The game changes these while it runs: time that goes slower, a player who is stunned.
pub(crate) static mut SPEED: f32 = 1.0;
pub(crate) static mut VOLUME_OF_EFFECTS: f32 = 1.0;
pub(crate) static mut VOLUME_OF_MUSIC: f32 = 1.0;
static CULL: f32 = 0.01;
static ROLLOFF: f32 = 0.75;

static ENGINE: AtomicPtr<Engine> = AtomicPtr::new(null_mut());

/// `get_output_loudness`
pub(crate) fn loudness() -> Option<[f32; 3]> {
    // SAFETY: only the main thread asks.
    unsafe { engine()?.loudness() }
}
pub(super) fn engine() -> Option<&'static Engine> {
    // SAFETY: it ends when the game does, and nobody plays sounds then.
    unsafe { ENGINE.load(Acquire).as_ref() }
}

/// If the game was not started without sound
fn present() -> Option<&'static Engine> {
    engine().filter(|engine| engine.is_present())
}

// ---- what the game knows about a sound ----

/// `ref_sound_data`. C++ lets go of it too, so it is memory of the game.
#[repr(C)]
pub struct SoundData {
    uses: AtomicU32,
    owner: Owner,
    /// For the AI: friends of who says it learn whom he fights.
    is_speech: bool,
}
const _: () = assert!(size_of::<SoundData>() == 72 && core::mem::offset_of!(SoundData, owner) == 8);

impl SoundData {
    /// Whoever gets it uses it.
    fn new(owner: Owner) -> *mut SoundData {
        memory::new(SoundData { uses: AtomicU32::new(1), owner, is_speech: false })
    }

    unsafe fn of(owner: *mut Owner) -> *mut SoundData {
        unsafe { owner.byte_sub(core::mem::offset_of!(SoundData, owner)) }.cast()
    }

    pub(crate) unsafe fn hold(me: *mut SoundData) {
        unsafe { (*me).uses.fetch_add(1, Relaxed) };
    }

    /// The last one frees it. The sound engine may be asked for something then.
    pub(crate) unsafe fn let_go(me: *mut SoundData) {
        unsafe {
            if me.is_null() || (*me).uses.fetch_sub(1, Release) != 1 {
                return;
            }
            fence(Acquire);
            memory::free(me.cast());
        }
    }
}

/// `ref_sound`
type Sound = *mut SoundData;

unsafe fn put(to: *mut Sound, data: *mut SoundData) {
    unsafe { SoundData::let_go(to.replace(data)) };
}

/// A new sound of the files of `sample`, which `who` says
pub(crate) unsafe fn said(sample: *mut SoundData, who: *mut c_void, is_speech: bool) -> *mut SoundData {
    const EFFECT: c_int = 0;
    const AS_THE_FILE_SAYS: c_int = -1;
    if present().is_none() || sample.is_null() {
        return null_mut();
    }
    let data = SoundData::new((*sample).owner.again(EFFECT, AS_THE_FILE_SAYS));
    (*data).owner.object = who;
    (*data).is_speech = is_speech;
    data
}

/// Without what follows the last dot. The sound engine does the same again, so `a.b.ogg` is `a`.
unsafe fn plain<'a>(name: *const c_char) -> &'a [u8] {
    let name = unsafe { CStr::from_ptr(name) }.to_bytes();
    &name[..name.iter().rposition(|&c| c == b'.').unwrap_or(name.len())]
}

// ---- what the sound engine asks ----

unsafe extern "C" fn log(text: *const c_char, debug: c_int) {
    if debug == 0 || ["dbg", "dbgdev", "dbgact", "dbgbullet"].into_iter().any(start::is_given) {
        say(unsafe { CStr::from_ptr(text) }.to_bytes());
    }
}
unsafe extern "C" fn stop(why: *const c_char, what: *const c_char) {
    let (why, what) = unsafe { (CStr::from_ptr(why), CStr::from_ptr(what)) };
    crash::failed("sound", why.to_bytes(), &[what.to_bytes()])
}

/// The name of the device in the settings, null if there is none yet. An old one stays, because another thread may be reading it.
static DEVICE: AtomicPtr<c_char> = AtomicPtr::new(null_mut());

unsafe extern "C" fn device() -> *const c_char {
    let name = DEVICE.load(Acquire);
    if name.is_null() { c"".as_ptr() } else { name }
}
unsafe extern "C" fn set_device(name: *const c_char) {
    DEVICE.store(unsafe { CStr::from_ptr(name) }.to_owned().into_raw(), Release);
}
/// The list before stays too.
unsafe extern "C" fn set_devices(names: *const *const c_char, count: u32) {
    let mut all = Vec::new();
    for i in 0..count as usize {
        all.push(Choice { name: unsafe { CStr::from_ptr(*names.add(i)) }.to_owned().into_raw(), id: i as i32 });
    }
    all.push(Choice { name: null(), id: -1 });
    unsafe { DEVICES = if count == 0 { null() } else { Vec::leak(all).as_ptr() } };
}
/// What is not UTF-8 stays as it is.
unsafe extern "C" fn ansi(utf8: *const c_char, out: *mut c_char, size: u32) {
    const CYRILLIC: u32 = 1251;
    let bytes = unsafe { CStr::from_ptr(utf8) }.to_bytes();
    let mut text = bytes.to_vec();
    if let Ok(utf8) = core::str::from_utf8(bytes) {
        let wide: Vec<u16> = utf8.encode_utf16().collect();
        text = vec![0; wide.len()];
        unsafe {
            windows_api::WideCharToMultiByte(CYRILLIC, 0, wide.as_ptr(), wide.len() as i32, text.as_mut_ptr(), text.len() as i32, null(), null_mut());
        }
    }
    let length = text.len().min(size as usize - 1);
    unsafe {
        out.cast::<u8>().copy_from_nonoverlapping(text.as_ptr(), length);
        *out.add(length) = 0;
    }
}
unsafe extern "C" fn set_voices(count: u32) {
    console_ffi::execute(format!("snd_targets {count}"));
}

static BEGAN: AtomicU64 = AtomicU64::new(0);
unsafe extern "C" fn now() -> f32 {
    clocks::seconds(clocks::now().wrapping_sub(BEGAN.load(Relaxed)))
}
unsafe extern "C" fn start_clock() {
    BEGAN.store(clocks::now(), Relaxed);
}
unsafe extern "C" fn hold(owner: *mut Owner) {
    unsafe { SoundData::hold(SoundData::of(owner)) }
}
unsafe extern "C" fn let_go(owner: *mut Owner) {
    unsafe { SoundData::let_go(SoundData::of(owner)) }
}

/// `sound_event`
pub(crate) type OnHeard = unsafe extern "C-unwind" fn(sound: *mut SoundData, range: f32);
unsafe extern "C" fn tell(handler: *const c_void, owner: *mut Owner, range: f32) {
    unsafe { core::mem::transmute::<*const c_void, OnHeard>(handler)(SoundData::of(owner), range) }
}
/// `level`: a [`LevelModel`]
unsafe extern "C" fn nearest(level: *const c_void, start: *const Vec3, dir: *const Vec3, range: f32, tri: *mut [Vec3; 3]) -> c_int {
    let model = unsafe { level.cast::<LevelModel>().as_ref() };
    let Some(model) = model.and_then(LevelModel::view) else { return 0 };
    let mut is_hit = 0;
    unsafe {
        cdb::ray_query(model, start.read_unaligned(), dir.read_unaligned(), range, OPT_ONLYNEAREST, &mut |hit| {
            *tri = hit.verts;
            is_hit = 1;
        });
    }
    is_hit
}

const HOST: Host = Host { log, stop, device, set_device, set_devices, ansi, set_voices, now, start_clock, hold, let_go, tell, nearest };

/// A player who is stunned changes it.
pub(crate) unsafe fn volume_of_effects() -> f32 {
    (&raw const VOLUME_OF_EFFECTS).read()
}
pub(crate) unsafe fn set_volume_of_effects(to: f32) {
    (&raw mut VOLUME_OF_EFFECTS).write(to);
}

fn settings() -> Settings {
    Settings {
        random: (&raw const program::RANDOM).cast(),
        speed_of_sound: &raw const SPEED,
        volume_effects: psSoundVEffects.as_ptr(),
        volume_effects_factor: &raw const VOLUME_OF_EFFECTS,
        volume_music: psSoundVMusic.as_ptr(),
        volume_music_factor: &raw const VOLUME_OF_MUSIC,
        cull: &CULL,
        rolloff: &ROLLOFF,
        delay_power: snd_distance_based_delay_power.as_ptr(),
        delay_min_distance: snd_distance_based_delay_min_distance.as_ptr(),
        velocity_power: snd_doppler_power.as_ptr(),
        velocity_alpha: snd_doppler_alpha.as_ptr(),
        max_distance_multiplier: psSoundMaxDistanceMultiplier.as_ptr(),
        max_ai_distance_multiplier: psSoundMaxAIDistanceMultiplier.as_ptr(),
        occlusion_scale: psSoundOcclusionScale.as_ptr(),
        pitch_variation_power: snd_pitch_variation_power.as_ptr(),
        reverb_change_time: snd_efx_environment_change_time.as_ptr(),
        flags: psSoundFlags.as_ptr(),
        voices: psSoundTargets.as_ptr(),
        cache_megabytes: psSoundCacheSizeMB.as_ptr(),
        reverb_by_hand: reverb_overwrite.as_ptr(),
        #[rustfmt::skip]
        reverb: [
            &psReverbDensity, &psReverbDiffusion, &psReverbGain, &psReverbGainHF, &psReverbGainLF, &psReverbDecayTime, &psReverbDecayHFRatio,
            &psReverbDecayLFRatio, &psReverbReflectionsGain, &psReverbReflectionsDelay, &psReverbLateReverbGain, &psReverbLateReverbDelay,
            &psReverbEchoTime, &psReverbEchoDepth, &psReverbModulationTime, &psReverbModulationDepth, &psReverbAirAbsorptionGainHF,
            &psReverbHFReference, &psReverbLFReference, &psReverbRoomRolloffFactor,
        ].map(|setting| setting.as_ptr().cast_const()),
        reverb_decay_hf_limit: psReverbDecayHFLimit.as_ptr(),
    }
}

extern "C" {
    fn alcGetProcAddress(device: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// The devices, before there is a window
fn begin() {
    let get: GetProc = alcGetProcAddress;
    // SAFETY: the program has begun, and nobody plays sounds yet.
    unsafe {
        let engine = &*Box::into_raw(Box::new(Engine::new(HOST, settings(), true)));
        ENGINE.store((&raw const *engine).cast_mut(), Release);
        notify::begin();
        if !start::is_given("nosound") && engine.find_devices(get) == 0 {
            crash::leave(b"OpenAL: Can't create sound device.");
        }
    }
}

fn open() {
    let Some(engine) = present() else { return };
    let prefetch = start::is_given("prefetch_sounds").then(|| processor::threads().max(1) as usize);
    // SAFETY: as above
    match unsafe { engine.start(prefetch) } {
        Opened::Yes => {}
        Opened::NoDevice => crash::leave(b"SOUND: OpenAL: Failed to create device."),
        Opened::NoContext => crash::leave(b"SOUND: OpenAL: Failed to create context."),
    }
}

// ---- for the rest of Rust: a sound is what a `ref_sound` points to, or null ----

/// One use of a new sound. Null: there is no sound engine
pub(crate) unsafe fn made(name: *const c_char, sound_type: c_int, game_type: c_int) -> *mut SoundData {
    present().map_or(null_mut(), |engine| unsafe { SoundData::new(Owner::of(&*engine.source(plain(name)), sound_type, game_type)) })
}
unsafe fn heard(sound: *mut SoundData) -> *mut Emitter {
    unsafe { sound.as_ref() }.map_or(null_mut(), |data| data.owner.feedback)
}
pub(crate) unsafe fn file_of<'a>(sound: *mut SoundData) -> Option<&'a CStr> {
    // SAFETY: files stay until the sound engine ends.
    unsafe { sound.as_ref()?.owner.handle.as_ref() }.map(|file| file.name())
}
pub(crate) unsafe fn is_playing(sound: *mut SoundData) -> bool {
    unsafe { !heard(sound).is_null() }
}
pub(crate) unsafe fn is_2d(sound: *mut SoundData) -> bool {
    let emitter = unsafe { heard(sound) };
    engine().is_some_and(|engine| !emitter.is_null() && unsafe { engine.ask(emitter, false, |e| e.is_2d != 0) })
}
pub(crate) unsafe fn length(sound: *mut SoundData) -> f32 {
    unsafe { sound.as_ref() }.map_or(0.0, |data| data.owner.seconds)
}
/// Milliseconds since it began
pub(crate) unsafe fn time_of(sound: *mut SoundData) -> u32 {
    engine().map_or(0, |engine| unsafe { engine.play_time(heard(sound)) })
}
/// If it plays
pub(crate) unsafe fn change_of(sound: *mut SoundData, how: Change) {
    let emitter = unsafe { heard(sound) };
    if !emitter.is_null() {
        unsafe { change(emitter, how) };
    }
}
pub(crate) unsafe fn play_once(sound: *mut SoundData, object: *mut c_void, flags: u32, delay: f32, how: Once) {
    let (Some(engine), Some(data)) = (present(), unsafe { sound.as_ref() }) else { return };
    if data.owner.handle.is_null() {
        return;
    }
    let mut owner = data.owner.again(0, data.owner.game_type);
    owner.object = object;
    let once = SoundData::new(owner);
    unsafe {
        engine.play_once(&mut (*once).owner, flags, delay, how);
        SoundData::let_go(once);
    }
}
pub(crate) unsafe fn play_by(sound: *mut SoundData, object: *mut c_void, flags: u32, delay: f32, at: Option<Vec3>) {
    unsafe {
        let (Some(engine), Some(data)) = (present(), sound.as_mut()) else { return };
        if !data.owner.handle.is_null() {
            engine.play(&mut data.owner, object, flags, delay, at);
        }
    }
}

pub(crate) fn stop_all() {
    if let Some(engine) = engine() {
        // SAFETY: it stays, and its sounds with it.
        unsafe { engine.stop_all() };
    }
}
pub(crate) fn hear(zones: Option<&[u8]>, walls: Option<&[u8]>) {
    if let Some(engine) = engine() {
        engine.set_zones(zones);
        engine.set_walls(walls);
    }
}

/// A level is there, and `on_heard` is told of each sound that the AI may hear. None: no level
pub(crate) fn connect_level(on_heard: Option<OnHeard>) {
    if let Some(engine) = engine() {
        // SAFETY: the level tells when it goes.
        unsafe { engine.set_level(if on_heard.is_some() { crate::area::level_so_far().cast() } else { null() }) };
        engine.set_handler(on_heard.map_or(null(), |on_heard| on_heard as *const c_void));
    }
}
/// A sound as it plays now. None if it has ended, or who makes it is about to go
pub(crate) unsafe fn sounding(sound: *mut SoundData) -> Option<Sounding> {
    unsafe {
        let owner = &mut sound.as_mut()?.owner;
        if owner.feedback.is_null() {
            return None;
        }
        if crate::object::Object::new(owner.object).is_some_and(|object| object.goes()) {
            owner.object = null_mut();
            return None;
        }
        engine()?.ask(owner.feedback, None, |e| Some(Sounding { place: e.position, is_2d: e.is_2d != 0, max_ai_distance: e.max_ai_distance, volume: e.volume }))
    }
}
/// What somebody hears of it, if it still plays
pub(crate) unsafe fn noticed_of(sound: *mut SoundData) -> Option<Heard> {
    unsafe {
        let (owner, is_speech) = (&(*sound).owner, (*sound).is_speech);
        if owner.feedback.is_null() {
            return None;
        }
        let (whose, kind) = (owner.object, owner.game_type as u32);
        engine()?.ask(owner.feedback, None, |e| Some(Heard { whose, kind, is_speech, is_2d: e.is_2d != 0, place: e.position }))
    }
}
/// Where the player listens
pub(crate) fn listener() -> Vec3 {
    engine().map_or(Vec3::ZERO, Engine::listener)
}
/// How much of a sound gets to an ear of the AI
pub(crate) fn occlusion_to(ear: Vec3, sound: Vec3) -> f32 {
    const SIZE_OF_SOURCE: f32 = 0.2;
    engine().map_or(1.0, |engine| engine.occlusion_to(ear, sound, SIZE_OF_SOURCE))
}

/// The name of its file, for [`super::super::held`]
pub(crate) unsafe fn name_of<'a>(sound: *mut SoundData) -> Option<&'a CStr> {
    unsafe { sound.as_ref()?.owner.handle.as_ref() }.map(super::files::Source::name)
}
/// Null if it does not play
pub(crate) unsafe fn playing(sound: *mut SoundData) -> *mut Emitter {
    unsafe { sound.as_ref() }.map_or(null_mut(), |data| data.owner.feedback)
}

/// What a sound that plays has been told, or null
pub(crate) unsafe fn emitter_params(me: *mut Emitter) -> *const c_void {
    engine().map_or(null(), |engine| engine.params(me))
}

pub(crate) unsafe fn sound_clear_ai_ranges() { if let Some(engine) = engine() { engine.clear_ai_ranges() } }

pub(crate) unsafe fn sound_set_ai_range(game_type: c_int, min: f32, max: f32) {
    if let Some(engine) = engine() {
        engine.set_ai_range(game_type, min, max);
    }
}

pub(crate) unsafe fn emitter_stop(me: *mut Emitter, soon: i32) { change(me, if soon != 0 { Change::StopSoon } else { Change::Stop }) }

pub(crate) unsafe fn emitter_volume(me: *mut Emitter, volume: f32) { change(me, Change::Volume(volume)) }

pub(crate) unsafe fn emitter_range(me: *mut Emitter, min: f32, max: f32) { change(me, Change::Range(min, max)) }

pub(crate) unsafe fn emitter_position(me: *mut Emitter, at: *const Vec3) { change(me, Change::Position(at.read_unaligned())) }

/// It plays to its end, and nobody can change it. The last four may be null.
pub(crate) unsafe fn sound_play_once(
    sound: *mut Sound,
    object: *mut c_void,
    flags: u32,
    delay: f32,
    at: *const Vec3,
    volume: *const f32,
    frequency: *const f32,
    range: *const [f32; 2]
) {
    let how = Once {
        position: (!at.is_null()).then(|| at.read_unaligned()),
        volume: volume.as_ref().copied(),
        frequency: frequency.as_ref().copied(),
        range: range.as_ref().map(|&[min, max]| (min, max)),
    };
    play_once(*sound, object, flags, delay, how);
}

pub(crate) unsafe fn sound_play_at(sound: *mut Sound, object: *mut c_void, at: *const Vec3, flags: u32, delay: f32) {
    play_by(*sound, object, flags, delay, Some(at.read_unaligned()));
}

pub(crate) unsafe fn sound_play(sound: *mut Sound, object: *mut c_void, flags: u32, delay: f32) { play_by(*sound, object, flags, delay, None) }

pub(crate) unsafe fn sound_end(sound: *mut Sound) {
    if let (Some(engine), Some(data)) = (engine(), (*sound).as_ref()) {
        if !data.owner.feedback.is_null() {
            engine.change(data.owner.feedback, Change::Stop);
        }
    }
    put(sound, null_mut());
}

/// One more file, which is played after it
pub(crate) unsafe fn sound_attach_tail(sound: *mut Sound, name: *const c_char) {
    if let Some(engine) = present() {
        engine.attach_tail(&mut (**sound).owner, plain(name));
    }
}

pub(crate) unsafe fn sound_new(sound: *mut Sound, name: *const c_char, sound_type: c_int, game_type: c_int) {
    if present().is_some() {
        put(sound, made(name, sound_type, game_type));
    }
}

pub(crate) unsafe fn sound_frame(at: *const Vec3, dir: *const Vec3, up: *const Vec3) {
    if let Some(engine) = engine() {
        engine.frame(at.read_unaligned(), dir.read_unaligned(), up.read_unaligned());
    }
}

/// Another sound with the same files
pub(crate) unsafe fn sound_clone(sound: *mut Sound, from: *const Sound, sound_type: c_int, game_type: c_int) {
    if present().is_some() {
        put(sound, SoundData::new((**from).owner.again(sound_type, game_type)));
    }
}

pub(crate) unsafe fn sound_destroy() {
    notify::end();
    if let Some(engine) = engine() {
        engine.clear();
    }
    let engine = ENGINE.swap(null_mut(), Relaxed);
    if !engine.is_null() {
        drop(Box::from_raw(engine));
    }
}


pub unsafe fn sound_device() -> *const c_char { device() }

pub unsafe fn sound_restart() { if let Some(engine) = engine() { engine.restart() } }

pub unsafe fn sound_create(stage: i32) { if stage == 0 { begin() } else { open() } }

unsafe fn change(sound: *mut Emitter, change: Change) {
    if let Some(engine) = engine() {
        unsafe { engine.change(sound, change) };
    }
}

// ---- for the main engine ----

/// Numbers of the last frame
pub(crate) fn counts() -> Stats {
    engine().map_or_else(Stats::default, Engine::statistics)
}
/// Of all sounds, 0 to 1
pub(crate) fn set_volume(all: f32) {
    if let Some(engine) = engine() {
        // SAFETY: C++ asks for it from any thread too.
        unsafe { engine.set_volume(all) }
    }
}
/// How many were stopped, or go on. None if there is no sound at all
/// It is destroyed.
pub(crate) fn forget_object(who: *mut c_void) {
    if let Some(engine) = engine() {
        // SAFETY: as above
        unsafe { engine.forget_object(who) }
    }
}
pub(crate) fn pause_all(on: bool) -> Option<i32> {
    // SAFETY: as above
    engine().map(|engine| unsafe { engine.pause(on) })
}
/// What there is to choose from. Null: not known yet
pub(crate) fn devices() -> *const Choice {
    // SAFETY: the main thread fills it once.
    unsafe { DEVICES }
}
/// The one that plays, or that will
pub(crate) unsafe fn chosen_device() -> *const c_char {
    device()
}
/// The sound that runs looks whether there is such a device. Before, the name is for its beginning.
pub(crate) unsafe fn choose_device(name: &CStr) {
    match engine().filter(|engine| engine.is_ready()) {
        Some(engine) => engine.switch_device(Some(name)),
        None => set_device(name.as_ptr()),
    }
}

//! What the sound engine plays on: the device, its reverb, the listener and the voices. From
//! `OpenALDeviceList.cpp`, `SoundRender_CoreA.cpp`, `SoundRender_Target.cpp` and `SoundRender_TargetA.cpp`.
//!
//! A voice is a source of OpenAL with three buffers that are filled in turn. Which sound has which voice is
//! decided in [`super::sounds`].
//!
//! Odd behaviour of the C++ that is kept on purpose:
//!
//! * the size of all buffers goes by the sound that got its voice last. So sounds in mono get twice as much at a
//!   time after one in stereo has begun;
//! * a new voice sends its gain and pitch before it has a sound.
//!
//! Different from the C++:
//!
//! * without reverb the C++ went on with the number of a slot that was gone. Now there is none then;
//! * the C++ stopped listing the devices at one with a name of a letter or two.

use super::super::emitter::Emitter;
use super::super::manager::{can_get_voice, lowest_voice, Listener, Voice as Level};
use super::super::source::buffer_bytes;
use super::super::Params;
use super::al::{self, reverb, Al, GetProc};
use super::files::{Files, Reader, Source};
use super::host::Host;
use crate::math::Vec3;
use core::ffi::{c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// `sdef_target_count`: buffers of a voice.
const BUFFERS: usize = 3;
const DEFAULT_NAME: &CStr = c"Default Device";

/// Whatever plays on a voice.
pub trait Feed {
    /// The file that it plays now
    fn channels(&self) -> u32;
    fn rate(&self) -> u32;
    /// The next bytes. `reader` is the open file, which it may change for the next one.
    fn fill(&mut self, reader: &mut Option<Reader>, out: &mut [u8]);
}

/// Where a sound is and how it plays.
pub struct Place {
    pub min_distance: f32,
    pub max_distance: f32,
    pub position: Vec3,
    pub velocity: Vec3,
    /// Goes along with the listener.
    pub is_2d: bool,
    pub rolloff: f32,
    pub volume: f32,
    pub freq: f32,
    pub speed_of_sound: f32,
}

/// Reverb by the numbers of the console: from [`reverb::DENSITY`] to [`reverb::ROOM_ROLLOFF_FACTOR`], without the two
/// directions.
pub struct ByHand {
    pub values: [f32; 20],
    pub decay_hf_limit: c_int,
}

const BY_HAND: [c_int; 20] = [
    reverb::DENSITY,
    reverb::DIFFUSION,
    reverb::GAIN,
    reverb::GAINHF,
    reverb::GAINLF,
    reverb::DECAY_TIME,
    reverb::DECAY_HFRATIO,
    reverb::DECAY_LFRATIO,
    reverb::REFLECTIONS_GAIN,
    reverb::REFLECTIONS_DELAY,
    reverb::LATE_REVERB_GAIN,
    reverb::LATE_REVERB_DELAY,
    reverb::ECHO_TIME,
    reverb::ECHO_DEPTH,
    reverb::MODULATION_TIME,
    reverb::MODULATION_DEPTH,
    reverb::AIR_ABSORPTION_GAINHF,
    reverb::HFREFERENCE,
    reverb::LFREFERENCE,
    reverb::ROOM_ROLLOFF_FACTOR,
];

/// `EFX_REVERB_PRESET_GENERIC`, what a new effect starts with.
const GENERIC: ByHand = ByHand {
    values: [
        1.0, 1.0, 0.3162, 0.8913, 1.0, 1.49, 0.83, 1.0, 0.05, 0.007, 1.2589, 0.011, 0.25, 0.0, 0.25, 0.0, 0.9943, 5000.0, 250.0, 0.0,
    ],
    decay_hf_limit: 1,
};

// ---- devices -----------------------------------------------------------------------------

struct Device {
    /// For people, and for the settings.
    name: CString,
    /// For OpenAL.
    id: CString,
}

/// An open device with its context.
#[derive(Clone, Copy)]
struct Line {
    device: *mut c_void,
    context: *mut c_void,
}

/// The strings of a list that ends with an empty one.
///
/// # Safety
/// `list` is null or such a list.
unsafe fn strings(mut list: *const core::ffi::c_char) -> Vec<CString> {
    let mut all = Vec::new();
    while !list.is_null() && *list != 0 {
        let text = CStr::from_ptr(list);
        list = list.add(text.count_bytes() + 1);
        all.push(text.to_owned());
    }
    all
}

/// Without "OpenAL Soft on " or the like.
fn plain_name(name: &[u8]) -> CString {
    let from = name.windows(4).position(|w| w == b" on ").map_or(0, |at| at + 4);
    CString::new(&name[from..]).unwrap_or_default()
}

fn find<'a>(devices: &'a [Device], name: &CStr) -> Option<&'a Device> {
    devices.iter().find(|d| d.name.to_bytes().eq_ignore_ascii_case(name.to_bytes()))
}

// ---- a voice -----------------------------------------------------------------------------

pub struct Voice {
    /// Null if the voice is free.
    pub sound: *mut Emitter,
    pub priority: f32,
    /// Or does the voice only have its sound since this frame?
    pub rendering: bool,
    source: u32,
    buffers: [u32; BUFFERS],
    /// What OpenAL was told last.
    sent: Level,
    reader: Option<Reader>,
}

impl Voice {
    /// `false` if OpenAL has no more voices.
    ///
    /// # Safety
    /// For all functions with an [`Al`]: a context is current.
    unsafe fn create(&mut self, al: &Al, host: &Host) -> bool {
        (al.gen_buffers)(BUFFERS as c_int, self.buffers.as_mut_ptr());
        (al.gen_sources)(1, &mut self.source);
        let error = (al.error)();
        if error != 0 {
            host.log(&[b"! sound: OpenAL: Can't create source. Error: ", error_text(al, error), b"."]);
            return false;
        }
        (al.source_i)(self.source, al::LOOPING, 0);
        (al.source_f)(self.source, al::MIN_GAIN, 0.0);
        (al.source_f)(self.source, al::MAX_GAIN, 1.0);
        (al.source_f)(self.source, al::GAIN, self.sent.gain);
        (al.source_f)(self.source, al::PITCH, self.sent.pitch);
        true
    }

    unsafe fn destroy(&mut self, al: &Al) {
        if (al.is_source)(self.source) != 0 {
            (al.delete_sources)(1, &self.source);
        }
        (al.delete_buffers)(BUFFERS as c_int, self.buffers.as_ptr());
        self.reader = None;
    }

    unsafe fn queue_all(&mut self, al: &Al, feed: &mut dyn Feed, block: &mut Block) {
        for buffer in self.buffers {
            self.fill(al, feed, block, buffer);
        }
        (al.queue_buffers)(self.source, BUFFERS as c_int, self.buffers.as_ptr());
    }

    /// The next piece of the sound into a buffer.
    unsafe fn fill(&mut self, al: &Al, feed: &mut dyn Feed, block: &mut Block, buffer: u32) {
        let stereo = feed.channels() != 1;
        let size = if stereo { block.size * 2 } else { block.size };
        let data = &mut block.data[..size as usize];
        feed.fill(&mut self.reader, data);
        // The sound may have gone on to its next file.
        let rate = feed.rate();
        let format = if stereo { al::FORMAT_STEREO16 } else { al::FORMAT_MONO16 };
        (al.buffer_data)(buffer, format, data.as_ptr().cast(), size as c_int, rate as c_int);
    }

    unsafe fn get(&self, al: &Al, what: c_int) -> c_int {
        let mut value = 0;
        (al.get_source_i)(self.source, what, &mut value);
        value
    }

    unsafe fn refill(&mut self, al: &Al, feed: &mut dyn Feed, block: &mut Block) {
        let played = self.get(al, al::BUFFERS_PROCESSED);
        if played > 0 {
            for _ in 0..played {
                let mut buffer = 0;
                (al.unqueue_buffers)(self.source, 1, &mut buffer);
                self.fill(al, feed, block, buffer);
                (al.queue_buffers)(self.source, 1, &buffer);
            }
            if self.get(al, al::SOURCE_STATE) == al::STOPPED {
                (al.source_play)(self.source);
            }
        } else if self.get(al, al::SOURCE_STATE) != al::PLAYING {
            // The queue was not filled fast enough
            (al.source_play)(self.source);
        }
    }

    /// The new pitch, if it changed.
    unsafe fn place(&mut self, al: &Al, place: &Place) -> Option<f32> {
        let source = self.source;
        let (p, v) = (place.position, place.velocity);
        (al.source_f)(source, al::REFERENCE_DISTANCE, place.min_distance);
        (al.source_f)(source, al::MAX_DISTANCE, place.max_distance);
        (al.source_3f)(source, al::POSITION, p.x, p.y, -p.z);
        (al.source_3f)(source, al::VELOCITY, v.x, v.y, -v.z);
        (al.source_i)(source, al::SOURCE_RELATIVE, place.is_2d as c_int);
        (al.source_f)(source, al::ROLLOFF_FACTOR, place.rolloff);
        if self.sent.set_volume(place.volume) {
            (al.source_f)(source, al::GAIN, self.sent.gain);
        }
        self.sent.set_pitch(place.freq, place.speed_of_sound).then(|| {
            (al.source_f)(source, al::PITCH, self.sent.pitch);
            self.sent.pitch
        })
    }
}

/// Where a piece of sound is put together on its way to OpenAL. `size` is that of one in mono.
struct Block {
    data: Vec<u8>,
    size: u32,
}

unsafe fn error_text(al: &Al, error: c_int) -> &'static [u8] {
    let text = (al.string)(error);
    if text.is_null() {
        b"unknown"
    } else {
        CStr::from_ptr(text).to_bytes()
    }
}

// ---- reverb ------------------------------------------------------------------------------

#[derive(Default)]
struct Reverb {
    effect: u32,
    slot: u32,
    on: bool,
}

impl Reverb {
    /// `wanted`: the switch of the settings.
    unsafe fn create(&mut self, al: &Al, host: &Host, wanted: bool) {
        self.on = false;
        (al.gen_effects)(1, &mut self.effect);
        self.load_generic(al, host);
        let error = (al.error)();
        if !wanted {
            host.log(&[b"SOUND: OpenAL: EFX disabled"]);
        } else if error == 0 {
            host.log(&[b"SOUND: OpenAL: EFX supported"]);
            self.on = true;
            (al.gen_slots)(1, &mut self.slot);
        } else {
            host.log(&[b"SOUND: OpenAL: Failed to init EFX: ", error_text(al, error)]);
            if (al.is_effect)(self.effect) != 0 {
                (al.delete_effects)(1, &self.effect);
            }
        }
    }

    unsafe fn load_generic(&self, al: &Al, host: &Host) {
        (al.effect_i)(self.effect, al::EFFECT_TYPE, al::EFFECT_EAXREVERB);
        let error = (al.error)();
        if error != 0 {
            host.log(&[b"Failed to load the EAX reverb effect: ", error_text(al, error), format!(" (0x{error:04x})").as_bytes()]);
            return;
        }
        for (what, value) in BY_HAND.into_iter().zip(GENERIC.values) {
            (al.effect_f)(self.effect, what, value);
            // The directions, in their places
            if what == reverb::REFLECTIONS_DELAY || what == reverb::LATE_REVERB_DELAY {
                (al.effect_fv)(self.effect, what + 1, [0.0f32; 3].as_ptr());
            }
        }
        (al.effect_i)(self.effect, reverb::DECAY_HFLIMIT, GENERIC.decay_hf_limit);
        let error = (al.error)();
        if error != 0 {
            host.log(&[b"Error setting up reverb effect: ", error_text(al, error)]);
        }
    }

    unsafe fn destroy(&mut self, al: &Al) {
        if self.on {
            (al.delete_effects)(1, &self.effect);
            if (al.is_slot)(self.slot) != 0 {
                (al.delete_slots)(1, &self.slot);
            }
            self.on = false;
        }
    }

    unsafe fn set_by_hand(&self, al: &Al, values: &ByHand) {
        for (what, value) in BY_HAND.into_iter().zip(values.values) {
            (al.effect_f)(self.effect, what, value);
        }
        (al.effect_i)(self.effect, reverb::DECAY_HFLIMIT, values.decay_hf_limit);
    }

    /// The original never sent the numbers that only environments of version 5 have: it asked for the version of the
    /// mixture that is heard, which stays 4.
    unsafe fn set(&self, al: &Al, p: &Params) {
        let set = |what, value| (al.effect_f)(self.effect, what, value);
        set(reverb::DIFFUSION, p.environment_diffusion);
        set(reverb::GAIN, p.room);
        set(reverb::GAINHF, p.room_hf);
        set(reverb::DECAY_TIME, p.decay_time);
        set(reverb::DECAY_HFRATIO, p.decay_hf_ratio);
        set(reverb::REFLECTIONS_GAIN, p.reflections);
        set(reverb::REFLECTIONS_DELAY, p.reflections_delay);
        set(reverb::LATE_REVERB_GAIN, p.reverb);
        set(reverb::AIR_ABSORPTION_GAINHF, p.air_absorption_hf);
        set(reverb::ROOM_ROLLOFF_FACTOR, p.room_rolloff_factor);
    }

    /// Makes the changes heard.
    unsafe fn commit(&self, al: &Al) {
        (al.slot_f)(self.slot, al::SLOT_GAIN, 1.0);
        (al.slot_i)(self.slot, al::SLOT_AUXILIARY_SEND_AUTO, 0);
        (al.slot_i)(self.slot, al::SLOT_EFFECT, self.effect as c_int);
    }
}

// ---- all of it ---------------------------------------------------------------------------

/// How [`Output::open`] went.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    Yes,
    NoDevice,
    NoContext,
}

pub struct Output {
    al: Al,
    host: Host,
    devices: Vec<Device>,
    line: Option<Line>,
    /// Open, but not played on yet, with its name.
    next: Option<(Line, CString)>,
    reverb: Reverb,
    /// They stay the same from `add_voices` to `close`.
    pub voices: Vec<Voice>,
    block: Block,
}

/// Safety, for the functions below that call OpenAL: whoever makes an `Output` promises that OpenAL is what
/// [`Al::load`] wants.
impl Output {
    /// Fails with the name of a function that OpenAL does not have.
    ///
    /// # Safety
    /// See above.
    pub unsafe fn new(host: Host, get: GetProc) -> Result<Output, &'static CStr> {
        Ok(Output {
            al: Al::load(get)?,
            host,
            devices: Vec::new(),
            line: None,
            next: None,
            reverb: Reverb::default(),
            voices: Vec::new(),
            block: Block { data: Vec::new(), size: 0 },
        })
    }

    // ---- devices ----

    /// `ALDeviceList::Enumerate`. How many there are.
    pub unsafe fn find_devices(&mut self) -> usize {
        let (al, host) = (&self.al, &self.host);
        host.log(&[b"SOUND: OpenAL: enumerate devices..."]);
        self.devices.clear();
        host.set_devices(&[]);

        let mut found = Vec::new();
        let default = (al.device_string)(null_mut(), al::DEFAULT_DEVICE);
        if !default.is_null() {
            found.push(Device { name: DEFAULT_NAME.into(), id: CStr::from_ptr(default).into() });
        }
        let mut versions = Vec::new();
        if (al.has_device_extension)(null_mut(), c"ALC_ENUMERATE_ALL_EXT".as_ptr()) != 0 {
            for id in strings((al.device_string)(null_mut(), al::ALL_DEVICES)) {
                found.push(Device { name: plain_name(&host.ansi(&id)), id });
            }
            host.log(&[b"SOUND: OpenAL: system  default SndDevice name is ", DEFAULT_NAME.to_bytes()]);
            if found.len() > 1 {
                for device in found {
                    let line = (al.open_device)(device.id.as_ptr());
                    if line.is_null() {
                        continue;
                    }
                    if !device.id.is_empty() {
                        let get = |what| {
                            let mut value = [0; 4];
                            (al.device_integers)(line, what, 4, value.as_mut_ptr());
                            value[0]
                        };
                        versions.push([al::MAJOR_VERSION, al::MINOR_VERSION, al::EFX_MAJOR_VERSION, al::EFX_MINOR_VERSION].map(get));
                        self.devices.push(device);
                    }
                    (al.close_device)(line);
                }
            }
        } else {
            host.log(&[b"SOUND: OpenAL: EnumerationExtension NOT Present"]);
        }

        host.set_devices(&self.devices.iter().map(|d| d.name.as_c_str()).collect::<Vec<_>>());
        if !self.devices.is_empty() {
            host.log(&[b"SOUND: OpenAL: All available devices:"]);
        }
        for (i, (device, [major, minor, efx_major, efx_minor])) in self.devices.iter().zip(versions).enumerate() {
            let version = format!(", Spec Version {major}.{minor}, EFX Spec Version {efx_major}.{efx_minor}");
            host.log(&[format!("{}. ", i + 1).as_bytes(), device.name.to_bytes(), version.as_bytes()]);
        }
        self.devices.len()
    }

    /// `ALDeviceList::SelectBestDevice`: the default one if the settings name none, or the first.
    fn choose_device(&self) {
        if self.host.device().is_empty() {
            match find(&self.devices, DEFAULT_NAME).or(self.devices.first()) {
                Some(device) => self.host.set_device(&device.name),
                None => self.host.stop(c"GetNumDevices() != 0", b""),
            }
        }
        if self.devices.is_empty() {
            self.host.log(&[b"SOUND: Can't select device. List empty"]);
        } else {
            self.host.log(&[b"SOUND: Selected device is ", self.host.device().to_bytes()]);
        }
    }

    /// Opens the device that the settings name. `reverb`: is it wanted?
    pub unsafe fn open(&mut self, reverb: bool) -> Opened {
        let (al, host) = (&self.al, &self.host);
        self.choose_device();
        if find(&self.devices, &host.device()).is_none() {
            host.log(&[b"! SOUND: Saved device not found: ", host.device().to_bytes(), b". Falling back to default."]);
            host.set_device(c"");
            self.choose_device();
        }
        let Some(device) = find(&self.devices, &host.device()) else {
            host.stop(c"Sound device not found:", host.device().to_bytes());
            return Opened::NoDevice;
        };
        let device = (al.open_device)(device.id.as_ptr());
        if device.is_null() {
            return Opened::NoDevice;
        }
        let context = (al.create_context)(device, null());
        if context.is_null() {
            (al.close_device)(device);
            return Opened::NoContext;
        }
        self.line = Some(Line { device, context });
        (al.error)();
        (al.device_error)(device);
        (al.make_context_current)(context);
        (al.listener_3f)(al::POSITION, 0.0, 0.0, 0.0);
        (al.listener_3f)(al::VELOCITY, 0.0, 0.0, 0.0);
        (al.listener_fv)(al::ORIENTATION, [0.0f32, 0.0, 1.0, 0.0, 1.0, 0.0].as_ptr());
        (al.listener_f)(al::GAIN, 1.0);
        self.reverb.create(al, host, reverb);
        Opened::Yes
    }

    /// Looks for devices again. `true` if the one in use is gone, and it is time for the default one.
    pub unsafe fn refresh_devices(&mut self) -> bool {
        let count = self.find_devices();
        self.host.log(&[format!("SOUND: OpenAL: Device list refreshed, {count} devices found").as_bytes()]);
        let current = self.host.device();
        if count == 0 || find(&self.devices, &current).is_some() {
            return false;
        }
        self.host.log(&[b"! SOUND: Current device not found after refresh: ", current.to_bytes(), b". Switching to default"]);
        true
    }

    /// `true` if the engine plays on whatever is the default, and that is another one now.
    pub fn follows_default(&self) -> bool {
        let follows = !self.devices.is_empty() && self.host.device().to_bytes().eq_ignore_ascii_case(DEFAULT_NAME.to_bytes());
        if follows {
            self.host.log(&[b"SOUND: Default device changed, switching to new default device"]);
        }
        follows
    }

    /// Opens another device, the default one for `None`. Nothing changes until [`Output::change_device`].
    pub unsafe fn open_next(&mut self, name: Option<&CStr>) -> bool {
        let (al, host) = (&self.al, &self.host);
        if self.line.is_none() {
            return false;
        }
        let name = name.unwrap_or(DEFAULT_NAME);
        let Some(device) = find(&self.devices, name) else {
            host.log(&[b"! SOUND: Device not found: ", name.to_bytes()]);
            return false;
        };
        let name = device.name.to_bytes();
        host.log(&[b"SOUND: Attempting to open device: name='", name, b"', name_al='", device.id.to_bytes(), b"'"]);
        let line = (al.open_device)(device.id.as_ptr());
        if line.is_null() {
            host.log(&[b"! SOUND: Failed to open device: ", name]);
            return false;
        }
        let context = (al.create_context)(line, null());
        if context.is_null() {
            host.log(&[b"! SOUND: Failed to create context for device: ", name]);
            (al.close_device)(line);
            return false;
        }
        self.next = Some((Line { device: line, context }, device.name.clone()));
        true
    }

    /// Goes over to the device of [`Output::open_next`]. No voice has a sound afterwards.
    pub unsafe fn change_device(&mut self, reverb: bool) {
        let (al, host) = (&self.al, &self.host);
        let (Some(old), Some((new, name))) = (self.line, self.next.take()) else { return };
        for voice in &mut self.voices {
            voice.destroy(al);
            (voice.sound, voice.rendering) = (null_mut(), false);
        }
        self.reverb.destroy(al);
        self.line = Some(new);
        host.set_device(&name);
        (al.make_context_current)(new.context);
        (al.destroy_context)(old.context);
        (al.close_device)(old.device);
        for voice in &mut self.voices {
            voice.create(al, host);
        }
        self.reverb.create(al, host, reverb);
    }

    /// Everything goes, and the device last. The effect goes with the device.
    pub unsafe fn close(&mut self) {
        let al = &self.al;
        for voice in &mut self.voices {
            voice.destroy(al);
        }
        self.voices.clear();
        self.block = Block { data: Vec::new(), size: 0 };
        self.reverb.on = false;
        (al.make_context_current)(null_mut());
        if let Some(line) = self.line.take() {
            (al.destroy_context)(line.context);
            (al.close_device)(line.device);
        }
        self.devices.clear();
        self.host.set_devices(&[]);
    }

    // ---- voices ----

    /// Makes voices, as many as there are up to `count`. If there are fewer, the setting is changed.
    pub unsafe fn add_voices(&mut self, count: u32) {
        for n in 0..count {
            let mut voice = Voice {
                sound: null_mut(),
                priority: -1.0,
                rendering: false,
                source: 0,
                buffers: [0; BUFFERS],
                sent: Level { gain: 0.0, pitch: 1.0 },
                reader: None,
            };
            if !voice.create(&self.al, &self.host) {
                self.host.log(&[format!("! SOUND: OpenAL: Max targets -  {n}").as_bytes()]);
                self.host.set_voices(n);
                voice.destroy(&self.al);
                break;
            }
            self.voices.push(voice);
        }
    }

    fn priorities(&self) -> impl Iterator<Item = f32> + '_ {
        self.voices.iter().map(|v| v.priority)
    }

    /// The least important voice.
    pub fn lowest_voice(&self) -> Option<usize> {
        lowest_voice(self.priorities())
    }

    /// Is there a voice that is less important?
    pub fn can_get_voice(&self, priority: f32) -> bool {
        can_get_voice(self.priorities(), priority)
    }

    /// Gives the voice a sound, which begins with `source`. It is heard after [`Output::render`].
    pub fn start(&mut self, n: usize, sound: *mut Emitter, source: &Source, files: &Files) {
        self.reopen(n, source, files);
        (self.voices[n].sound, self.voices[n].rendering) = (sound, false);
        let size = buffer_bytes(source.facts.rate, source.facts.format.block_align);
        self.block.size = size;
        if self.block.data.len() < size as usize * 2 {
            self.block.data.resize(size as usize * 2, 0);
        }
    }

    /// The file it plays from now on. The size of the buffers stays.
    pub fn reopen(&mut self, n: usize, source: &Source, files: &Files) {
        self.voices[n].reader = None;
        self.voices[n].reader = files.open(source);
    }

    /// Fills the buffers and plays. `dry`: without the reverb of the place.
    pub unsafe fn render(&mut self, n: usize, feed: &mut dyn Feed, dry: bool) {
        let (al, voice) = (&self.al, &mut self.voices[n]);
        voice.queue_all(al, feed, &mut self.block);
        let slot = if self.reverb.on && !dry { self.reverb.slot } else { 0 };
        (al.source_3i)(voice.source, al::AUXILIARY_SEND_FILTER, slot as c_int, 0, 0);
        (al.source_play)(voice.source);
        voice.rendering = true;
    }

    /// Takes the sound from the voice.
    pub unsafe fn stop(&mut self, n: usize) {
        let (al, voice) = (&self.al, &mut self.voices[n]);
        if voice.rendering {
            (al.source_stop)(voice.source);
            (al.source_i)(voice.source, al::BUFFER, 0);
            (al.source_i)(voice.source, al::SOURCE_RELATIVE, 1);
        }
        voice.reader = None;
        (voice.sound, voice.rendering) = (null_mut(), false);
    }

    /// Plays from where the sound is now, without what was in the buffers. If it has not begun yet, it will begin there. The
    /// C++ stopped the game then, which happened to a sound that was played again while the device changed.
    pub unsafe fn rewind(&mut self, n: usize, feed: &mut dyn Feed) {
        let (al, voice) = (&self.al, &mut self.voices[n]);
        if !voice.rendering {
            return;
        }
        (al.source_stop)(voice.source);
        (al.source_i)(voice.source, al::BUFFER, 0);
        voice.queue_all(al, feed, &mut self.block);
        (al.source_play)(voice.source);
    }

    /// Fills the buffers that were played.
    pub unsafe fn refill(&mut self, n: usize, feed: &mut dyn Feed) {
        self.voices[n].refill(&self.al, feed, &mut self.block);
    }

    /// Tells OpenAL where the sound is and how loud. The new pitch, if it changed.
    pub unsafe fn place(&mut self, n: usize, place: &Place) -> Option<f32> {
        self.voices[n].place(&self.al, place)
    }

    // ---- the listener ----

    pub unsafe fn set_listener(&self, listener: &Listener) {
        let (al, p, v) = (&self.al, listener.position, listener.prev_velocity);
        (al.listener_3f)(al::POSITION, p.x, p.y, -p.z);
        (al.listener_3f)(al::VELOCITY, v.x, v.y, -v.z);
        (al.listener_fv)(al::ORIENTATION, listener.orientation.as_ptr().cast());
    }

    pub unsafe fn set_volume(&self, volume: f32) {
        (self.al.listener_f)(al::GAIN, volume);
    }

    /// Momentary, short term and peak.
    pub unsafe fn loudness(&self) -> Option<[f32; 3]> {
        let loudness = self.al.loudness?;
        let line = self.line?;
        let mut values = [0.0; 3];
        (loudness(line.device, values.as_mut_ptr()) == 1).then_some(values)
    }

    // ---- reverb ----

    pub fn has_reverb(&self) -> bool {
        self.reverb.on
    }

    /// `by_hand` wins over `environment`.
    pub unsafe fn set_reverb(&self, environment: &Params, by_hand: Option<&ByHand>) {
        let reverb = &self.reverb;
        match by_hand {
            Some(values) => reverb.set_by_hand(&self.al, values),
            None => reverb.set(&self.al, environment),
        }
        reverb.commit(&self.al);
    }
}

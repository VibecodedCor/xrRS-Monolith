//! The sound engine, ported from `src/xrSound`. It belongs to Rust: C++ only passes calls on (`src/xrSound/sound.cpp`).
//!
//! * [`source`]: what a sound file says about itself (was `SoundRender_Source_loader.cpp`)
//! * [`cache`]: which decoded blocks are in memory (was `SoundRender_Cache.cpp`)
//! * [`emitter`]: one playing sound: volume, fading, delays, streaming (was `SoundRender_Emitter*.cpp`)
//! * [`manager`]: occlusion, listener, choice of voices (was in `SoundRender_Core*.cpp`)
//! * [`engine`]: files, devices, voices, and all sounds together
//! * [`vorbis`]: decoding of Ogg Vorbis files (libogg and libvorbis)
//! * this file: reverb environments
//!
//! # Reverb environments
//!
//! Ported from `src/xrSound/SoundRender_Environment.cpp`.
//!
//! The engine keeps a library of named reverb settings in `sEnvironment.xr`.
//! [`load_library`] reads that file, [`find`] looks a name up (levels refer to
//! environments by name), and [`Params::lerp`] is the blend the engine runs
//! every frame to slide from the current environment to the one around the
//! listener.
//!
//! The file is a list of chunks numbered from 0, one environment each: `u32`
//! id, `u32` size, data. The top bit of the id marks LZHUF compression.
//!
//! Odd behaviour of the C++ that is kept on purpose:
//!
//! * versions up to 4 store four gains in millibels, which are converted. The
//!   early reflections level is also millibels in those files but is NOT
//!   converted, so blending clamps it to 0 or to the maximum;
//! * loading does not clamp, only [`Params::lerp`] and
//!   [`Params::set_identity`] do;
//! * a version 5 record holds the reverb delay twice, and the second one wins;
//! * `lerp` leaves `room_lf` and `decay_hf_limit` alone;
//! * reading stops at the first missing or empty chunk.
//!
//! The C++ does not check for reading past the end of a chunk, and goes on in the file. So does this,
//! and what is behind the file is 0.

pub mod cache;
pub mod emitter;
pub mod engine;
pub mod held;
pub mod manager;
pub mod source;
pub mod vorbis;

use crate::core_code::stream::{Error, Reader};

/// `sdef_env_version`: this version and older ones store gains in millibels.
pub const VERSION: u32 = 4;
/// `sndenv_ver_extended`: the only version with the extra EFX fields.
pub const VERSION_EXTENDED: u32 = 5;

/// The numbers of a `CSoundRender_Environment`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// Number of the preset the environment was made from; not used at run time.
    pub environment: u32,
    pub room: f32,
    pub room_hf: f32,
    pub room_lf: f32,
    pub room_rolloff_factor: f32,
    pub decay_time: f32,
    pub decay_hf_ratio: f32,
    pub decay_lf_ratio: f32,
    pub decay_hf_limit: i32,
    pub reflections: f32,
    pub reflections_delay: f32,
    /// Only the first component is ever set by the C++.
    pub reflections_pan: f32,
    pub echo_time: f32,
    pub echo_depth: f32,
    /// Only the first component is ever set by the C++.
    pub reverb_pan: f32,
    pub reverb: f32,
    pub reverb_delay: f32,
    /// Not used at run time.
    pub environment_size: f32,
    pub environment_diffusion: f32,
    pub air_absorption_hf: f32,
    pub modulation_time: f32,
    pub modulation_depth: f32,
    pub density: f32,
    pub hf_reference: f32,
    pub lf_reference: f32,
}

impl Default for Params {
    /// `set_default`: OpenAL's "generic" preset with the room gain at zero.
    ///
    /// The C++ leaves `environment` and `environment_size` uninitialised; here
    /// they are 0.
    fn default() -> Self {
        Params {
            environment: 0,
            room: 0.0,
            room_hf: 0.8913,
            room_lf: 1.0,
            room_rolloff_factor: 0.0,
            decay_time: 1.49,
            decay_hf_ratio: 0.83,
            decay_lf_ratio: 1.0,
            decay_hf_limit: 1,
            reflections: 0.05,
            reflections_delay: 0.007,
            reflections_pan: 0.0,
            echo_time: 0.25,
            echo_depth: 0.0,
            reverb_pan: 0.0,
            reverb: 1.2589,
            reverb_delay: 0.011,
            environment_size: 0.0,
            environment_diffusion: 1.0,
            air_absorption_hf: 0.9943,
            modulation_time: 0.25,
            modulation_depth: 0.0,
            density: 1.0,
            hf_reference: 5000.0,
            lf_reference: 250.0,
        }
    }
}

/// The engine's `clamp`: NaN stays NaN, and a value equal to a bound is left
/// as it is (so -0.0 survives a lower bound of 0.0).
fn clamp<T: PartialOrd>(v: &mut T, low: T, high: T) {
    if *v < low {
        *v = low;
    } else if *v > high {
        *v = high;
    }
}

impl Params {
    /// Default values, clamped. Keeps the two fields the C++ does not touch.
    pub fn set_identity(&mut self) {
        *self = Params { environment: self.environment, environment_size: self.environment_size, ..Params::default() };
        self.clamp();
    }

    /// Limits every value to the range OpenAL's EAX reverb accepts.
    pub fn clamp(&mut self) {
        clamp(&mut self.room, 0.0, 1.0);
        clamp(&mut self.room_hf, 0.0, 1.0);
        clamp(&mut self.room_lf, 0.0, 1.0);
        clamp(&mut self.room_rolloff_factor, 0.0, 10.0);
        clamp(&mut self.decay_time, 0.1, 20.0);
        clamp(&mut self.decay_hf_ratio, 0.1, 2.0);
        clamp(&mut self.decay_lf_ratio, 0.1, 2.0);
        clamp(&mut self.reflections, 0.0, 3.16);
        clamp(&mut self.reflections_delay, 0.0, 0.3);
        clamp(&mut self.echo_time, 0.075, 0.25);
        clamp(&mut self.echo_depth, 0.0, 1.0);
        clamp(&mut self.reverb, 0.0, 10.0);
        clamp(&mut self.reverb_delay, 0.0, 0.1);
        clamp(&mut self.environment_diffusion, 0.0, 1.0);
        clamp(&mut self.air_absorption_hf, 0.892, 1.0);
        clamp(&mut self.modulation_time, 0.04, 4.0);
        clamp(&mut self.modulation_depth, 0.0, 1.0);
        clamp(&mut self.density, 0.0, 1.0);
        clamp(&mut self.hf_reference, 1000.0, 20000.0);
        clamp(&mut self.lf_reference, 20.0, 1000.0);
        clamp(&mut self.decay_hf_limit, 0, 1);
    }

    /// Blends `a` (f = 0) and `b` (f = 1) into `self`, then clamps.
    ///
    /// The engine calls it with `self` as `a`: `cur.lerp(&cur.clone(), &target, f)`.
    pub fn lerp(&mut self, a: &Params, b: &Params, f: f32) {
        let fi = 1.0 - f;
        let mix = |a: f32, b: f32| fi * a + f * b;

        self.room = mix(a.room, b.room);
        self.room_hf = mix(a.room_hf, b.room_hf);
        self.room_rolloff_factor = mix(a.room_rolloff_factor, b.room_rolloff_factor);
        self.decay_time = mix(a.decay_time, b.decay_time);
        self.decay_hf_ratio = mix(a.decay_hf_ratio, b.decay_hf_ratio);
        self.reflections = mix(a.reflections, b.reflections);
        self.reflections_delay = mix(a.reflections_delay, b.reflections_delay);
        self.reverb = mix(a.reverb, b.reverb);
        self.reverb_delay = mix(a.reverb_delay, b.reverb_delay);
        self.environment_size = mix(a.environment_size, b.environment_size);
        self.environment_diffusion = mix(a.environment_diffusion, b.environment_diffusion);
        self.air_absorption_hf = mix(a.air_absorption_hf, b.air_absorption_hf);
        self.decay_lf_ratio = mix(a.decay_lf_ratio, b.decay_lf_ratio);
        self.modulation_time = mix(a.modulation_time, b.modulation_time);
        self.modulation_depth = mix(a.modulation_depth, b.modulation_depth);
        self.density = mix(a.density, b.density);
        self.hf_reference = mix(a.hf_reference, b.hf_reference);
        self.lf_reference = mix(a.lf_reference, b.lf_reference);
        self.echo_time = mix(a.echo_time, b.echo_time);
        self.echo_depth = mix(a.echo_depth, b.echo_depth);

        self.clamp();
    }
}

/// One entry of the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    pub version: u32,
    /// Raw bytes, without the closing zero.
    pub name: Vec<u8>,
    pub params: Params,
}

/// Millibels to linear gain. `powf` is the C runtime's, as in the C++.
fn mb_to_gain(mb: f32) -> f32 {
    10.0f32.powf(mb / 2000.0)
}

impl Environment {
    /// `CSoundRender_Environment::load` on the (unpacked) data of one chunk.
    pub fn load(r: &mut Reader) -> Self {
        let version = r.any_u32();
        let name = r.any_string_z().to_vec();
        let gain = |v: f32| if version <= VERSION { mb_to_gain(v) } else { v };

        let mut p = Params::default();
        p.room = gain(r.any_float());
        p.room_hf = gain(r.any_float());
        p.room_rolloff_factor = r.any_float();
        p.decay_time = r.any_float();
        p.decay_hf_ratio = r.any_float();
        p.reflections = r.any_float();
        p.reflections_delay = r.any_float();
        p.reverb = gain(r.any_float());
        p.reverb_delay = r.any_float();
        p.environment_size = r.any_float();
        p.environment_diffusion = r.any_float();
        p.air_absorption_hf = gain(r.any_float());
        p.environment = r.any_u32();

        if version == VERSION_EXTENDED {
            p.room_lf = r.any_float();
            p.reflections_pan = r.any_float();
            p.reverb_pan = r.any_float();
            p.decay_hf_limit = r.any_u32() as i32;
            p.echo_time = r.any_float();
            p.echo_depth = r.any_float();
            p.reverb_delay = r.any_float();
            p.decay_lf_ratio = r.any_float();
            p.modulation_time = r.any_float();
            p.modulation_depth = r.any_float();
            p.hf_reference = r.any_float();
            p.lf_reference = r.any_float();
            p.density = r.any_float();
        }
        Environment { version, name, params: p }
    }
}

/// `SoundEnvironment_LIB::Load` on the contents of `sEnvironment.xr`.
pub fn load_library(file: &[u8]) -> Result<Vec<Environment>, Error> {
    let mut file = Reader::new(file)?;
    let mut library = Vec::new();
    while let Some(chunk) = file.open_chunk(library.len() as u32)? {
        library.push(Environment::load(&mut chunk.reader()));
    }
    Ok(library)
}

/// `SoundEnvironment_LIB::GetID`: index of the first entry with this name,
/// ignoring case.
pub fn find(library: &[Environment], name: &[u8]) -> Option<usize> {
    library.iter().position(|e| e.name.eq_ignore_ascii_case(name))
}

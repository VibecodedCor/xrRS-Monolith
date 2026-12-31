//! OpenAL as a table of functions. C++ hands over the address of `alcGetProcAddress`, and that finds every
//! function by its name. So nothing here has to be linked, and a test can bring its own.

use core::ffi::{c_char, c_int, c_void, CStr};

pub type GetProc = unsafe extern "C" fn(device: *mut c_void, name: *const c_char) -> *mut c_void;

macro_rules! table {
    ($($field:ident = $name:literal ($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[derive(Clone, Copy)]
        pub struct Al {
            $(pub $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            /// An addition of this engine's OpenAL, so it may be missing.
            pub loudness: Option<unsafe extern "C" fn(device: *mut c_void, values: *mut f32) -> c_char>,
        }

        impl Al {
            /// Fails with the name of a function that is missing.
            ///
            /// # Safety
            /// `get` must be the `alcGetProcAddress` of an OpenAL with effects (EFX).
            pub unsafe fn load(get: GetProc) -> Result<Al, &'static CStr> {
                Ok(Al {
                    $($field: {
                        let f = get(core::ptr::null_mut(), $name.as_ptr());
                        if f.is_null() {
                            return Err($name);
                        }
                        // SAFETY: the types are those of al.h, alc.h and efx.h.
                        core::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(f)
                    },)*
                    loudness: {
                        let f = get(core::ptr::null_mut(), c"alcGetOutputLoudnessDMN".as_ptr());
                        core::mem::transmute::<*mut c_void, Option<unsafe extern "C" fn(*mut c_void, *mut f32) -> c_char>>(f)
                    },
                })
            }
        }
    };
}

table! {
    open_device = c"alcOpenDevice" (*const c_char) -> *mut c_void;
    close_device = c"alcCloseDevice" (*mut c_void) -> c_char;
    create_context = c"alcCreateContext" (*mut c_void, *const c_int) -> *mut c_void;
    destroy_context = c"alcDestroyContext" (*mut c_void);
    make_context_current = c"alcMakeContextCurrent" (*mut c_void) -> c_char;
    device_error = c"alcGetError" (*mut c_void) -> c_int;
    device_string = c"alcGetString" (*mut c_void, c_int) -> *const c_char;
    device_integers = c"alcGetIntegerv" (*mut c_void, c_int, c_int, *mut c_int);
    has_device_extension = c"alcIsExtensionPresent" (*mut c_void, *const c_char) -> c_char;

    error = c"alGetError" () -> c_int;
    string = c"alGetString" (c_int) -> *const c_char;
    listener_f = c"alListenerf" (c_int, f32);
    listener_3f = c"alListener3f" (c_int, f32, f32, f32);
    listener_fv = c"alListenerfv" (c_int, *const f32);

    gen_buffers = c"alGenBuffers" (c_int, *mut u32);
    delete_buffers = c"alDeleteBuffers" (c_int, *const u32);
    buffer_data = c"alBufferData" (u32, c_int, *const c_void, c_int, c_int);
    gen_sources = c"alGenSources" (c_int, *mut u32);
    delete_sources = c"alDeleteSources" (c_int, *const u32);
    is_source = c"alIsSource" (u32) -> c_char;
    source_i = c"alSourcei" (u32, c_int, c_int);
    source_3i = c"alSource3i" (u32, c_int, c_int, c_int, c_int);
    source_f = c"alSourcef" (u32, c_int, f32);
    source_3f = c"alSource3f" (u32, c_int, f32, f32, f32);
    get_source_i = c"alGetSourcei" (u32, c_int, *mut c_int);
    source_play = c"alSourcePlay" (u32);
    source_stop = c"alSourceStop" (u32);
    queue_buffers = c"alSourceQueueBuffers" (u32, c_int, *const u32);
    unqueue_buffers = c"alSourceUnqueueBuffers" (u32, c_int, *mut u32);

    gen_effects = c"alGenEffects" (c_int, *mut u32);
    delete_effects = c"alDeleteEffects" (c_int, *const u32);
    is_effect = c"alIsEffect" (u32) -> c_char;
    effect_i = c"alEffecti" (u32, c_int, c_int);
    effect_f = c"alEffectf" (u32, c_int, f32);
    effect_fv = c"alEffectfv" (u32, c_int, *const f32);
    gen_slots = c"alGenAuxiliaryEffectSlots" (c_int, *mut u32);
    delete_slots = c"alDeleteAuxiliaryEffectSlots" (c_int, *const u32);
    is_slot = c"alIsAuxiliaryEffectSlot" (u32) -> c_char;
    slot_i = c"alAuxiliaryEffectSloti" (u32, c_int, c_int);
    slot_f = c"alAuxiliaryEffectSlotf" (u32, c_int, f32);
}

// ---- numbers of al.h, alc.h and efx.h ----------------------------------------------------

pub const DEFAULT_DEVICE: c_int = 0x1004;
pub const ALL_DEVICES: c_int = 0x1013;
pub const MAJOR_VERSION: c_int = 0x1000;
pub const MINOR_VERSION: c_int = 0x1001;
pub const EFX_MAJOR_VERSION: c_int = 0x20001;
pub const EFX_MINOR_VERSION: c_int = 0x20002;

pub const SOURCE_RELATIVE: c_int = 0x202;
pub const PITCH: c_int = 0x1003;
pub const POSITION: c_int = 0x1004;
pub const VELOCITY: c_int = 0x1006;
pub const LOOPING: c_int = 0x1007;
pub const BUFFER: c_int = 0x1009;
pub const GAIN: c_int = 0x100A;
pub const MIN_GAIN: c_int = 0x100D;
pub const MAX_GAIN: c_int = 0x100E;
pub const ORIENTATION: c_int = 0x100F;
pub const SOURCE_STATE: c_int = 0x1010;
pub const PLAYING: c_int = 0x1012;
pub const STOPPED: c_int = 0x1014;
pub const BUFFERS_PROCESSED: c_int = 0x1016;
pub const REFERENCE_DISTANCE: c_int = 0x1020;
pub const ROLLOFF_FACTOR: c_int = 0x1021;
pub const MAX_DISTANCE: c_int = 0x1023;
pub const FORMAT_MONO16: c_int = 0x1101;
pub const FORMAT_STEREO16: c_int = 0x1103;

pub const AUXILIARY_SEND_FILTER: c_int = 0x20006;
pub const EFFECT_TYPE: c_int = 0x8001;
pub const EFFECT_EAXREVERB: c_int = 0x8000;
pub const SLOT_EFFECT: c_int = 1;
pub const SLOT_GAIN: c_int = 2;
pub const SLOT_AUXILIARY_SEND_AUTO: c_int = 3;

/// `AL_EAXREVERB_...`
pub mod reverb {
    use core::ffi::c_int;
    pub const DENSITY: c_int = 1;
    pub const DIFFUSION: c_int = 2;
    pub const GAIN: c_int = 3;
    pub const GAINHF: c_int = 4;
    pub const GAINLF: c_int = 5;
    pub const DECAY_TIME: c_int = 6;
    pub const DECAY_HFRATIO: c_int = 7;
    pub const DECAY_LFRATIO: c_int = 8;
    pub const REFLECTIONS_GAIN: c_int = 9;
    pub const REFLECTIONS_DELAY: c_int = 10;
    pub const REFLECTIONS_PAN: c_int = 11;
    pub const LATE_REVERB_GAIN: c_int = 12;
    pub const LATE_REVERB_DELAY: c_int = 13;
    pub const LATE_REVERB_PAN: c_int = 14;
    pub const ECHO_TIME: c_int = 15;
    pub const ECHO_DEPTH: c_int = 16;
    pub const MODULATION_TIME: c_int = 17;
    pub const MODULATION_DEPTH: c_int = 18;
    pub const AIR_ABSORPTION_GAINHF: c_int = 19;
    pub const HFREFERENCE: c_int = 20;
    pub const LFREFERENCE: c_int = 21;
    pub const ROOM_ROLLOFF_FACTOR: c_int = 22;
    pub const DECAY_HFLIMIT: c_int = 23;
}

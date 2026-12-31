//! `Device` and the other variables of the engine that C++ reads where they are. All of it is there from the start.

use super::Data;
use crate::app_shell::{Info, Strings};
use crate::callback_lists::CallbackList;
use crate::engine_core::clocks::{self, PausedClock};
use crate::engine_core::program::CORE;
use crate::engine_cpp::{Places, LISTS};
use crate::gpu::timeline::Record;
use crate::math::Matrix;
use crate::stats::Counted;
use crate::windows_api::Handle;
use core::mem::zeroed;
use core::sync::atomic::AtomicBool;

/// `CRenderDevice` of `src/xrEngine/device.h`
#[repr(C)]
pub struct Device {
    pub data: Data,
    pub clocks: Clocks,
    lists: [*mut CallbackList; LISTS],
    window: Handle,
    hidden_total: u32,
    /// Half of the picture's size
    half: [f32; 2],
    record: Record,
    records: bool,
    is_drawing: bool,
    pub second: Second,
    script_steps: i32,
    counted: *const Counted,
    pub back: Back,
    /// The inverse of the matrix of everything
    seen_to_world: Matrix,
}

#[repr(C)]
pub struct Clocks {
    /// Since the last frame
    pub frame: PausedClock,
    pub game: PausedClock,
    /// Never paused, and never faster
    pub real: PausedClock,
}

/// `CSecondVPParams`: the second picture, which a sight shows
#[repr(C)]
pub struct Second {
    pub is_on: bool,
    /// It is drawn in one of so many frames.
    each: u8,
    pub knows_camera: bool,
}

impl Second {
    /// `IsSVPFrame`
    pub fn is_drawn_in(&self, frame: u32) -> bool {
        self.is_on && frame % u32::from(self.each) == 0
    }
}

/// The inverse matrices of the camera
#[repr(C)]
pub struct Back {
    pub view: Matrix,
    pub project: Matrix,
    pub project_hud: Matrix,
}

const _: () = {
    assert!(core::mem::offset_of!(Device, clocks) == 2360 && core::mem::offset_of!(Device, lists) == 2360 + 3 * 64);
    assert!(core::mem::offset_of!(Device, window) == 2624 && core::mem::offset_of!(Device, record) == 2648);
    assert!(core::mem::offset_of!(Device, script_steps) == 2800 && core::mem::offset_of!(Device, back) == 2816 && size_of::<Device>() == 3072);
};

static mut LISTS_OF_ALL: [CallbackList; LISTS] = [const { CallbackList::new() }; LISTS];

const fn new() -> Device {
    // SAFETY: all of it may be zero.
    let mut device: Device = unsafe { zeroed() };
    device.data.scale = 1.0;
    device.data.numbers.near = 0.2;
    device.clocks = Clocks { frame: PausedClock::new(), game: PausedClock::new(), real: PausedClock::new() };
    device.second.each = 2;
    device.counted = crate::stats::xr_rs_counted.as_ptr();
    let mut i = 0;
    while i < LISTS {
        // SAFETY: only its address
        device.lists[i] = unsafe { (&raw mut LISTS_OF_ALL).cast::<CallbackList>().add(i) };
        i += 1;
    }
    device
}

variables_for_cpp! {
    "?Device@@3UCRenderDevice@@A" DEVICE: Device = new();
    "?g_appLoaded@@3HA" IS_LOADED: i32 = 0;
    "?g_bootComplete@@3HA" IS_COMPLETE: i32 = 0;
    "?g_bLoaded@@3HA" WAS_LOADED: i32 = 0;
    "?bShowPauseString@@3HA" SHOWS_PAUSE: i32 = 1;
    /// In milliseconds, of a picture of the monitor
    "?refresh_rate@@3MA" TIME_OF_PICTURE: f32 = 0.0;
    "?use_reshade@@3_NA" HAS_RESHADE: bool = false;
    /// `CLoadScreenRenderer`: the player has to press a key before the game goes on.
    "?load_screen_renderer@@3UCLoadScreenRenderer@@A" NEEDS_KEY: bool = false;
    "?discord_gameinfo@@3Urpc_info@@A" DISCORD: Info = unsafe { zeroed() };
}
/// The picture has begun, and is not shown yet.
static IS_RENDERING: AtomicBool = AtomicBool::new(false);
static mut DISCORD_TEXTS: Strings = unsafe { zeroed() };

/// Where all of it is
pub(crate) static PLACES: Places = {
    // SAFETY: only the addresses
    unsafe {
        Places {
            data: &raw mut DEVICE.data,
            window: &raw mut DEVICE.window,
            hidden_total: &raw mut DEVICE.hidden_total,
            seen_to_world: &raw mut DEVICE.seen_to_world,
            frame_of_core: &raw mut CORE.frame,
            params: (&raw const CORE.line).cast(),
            record: &raw mut DEVICE.record,
            records: &raw mut DEVICE.records,
            is_drawing: &raw mut DEVICE.is_drawing,
            script_steps: &raw mut DEVICE.script_steps,
            is_rendering: &raw const IS_RENDERING,
            was_loaded: &raw mut WAS_LOADED,
            shows_pause: &raw mut SHOWS_PAUSE,
            time_of_picture: &raw mut TIME_OF_PICTURE,
            gathers: &raw mut clocks::MEASURES,
            per_second: &raw const clocks::TICKS_PER_SECOND,
            overhead: &raw const clocks::TICKS_TO_ASK,
            lists: new().lists,
            is_loaded: &raw mut IS_LOADED,
            is_complete: &raw mut IS_COMPLETE,
            needs_key: &raw mut NEEDS_KEY,
            discord: &raw mut DISCORD,
            discord_texts: &raw const DISCORD_TEXTS,
        }
    }
};
// SAFETY: they are addresses of what stays.
unsafe impl Sync for Places {}

pub(crate) fn device() -> *mut Device {
    &raw mut DEVICE
}

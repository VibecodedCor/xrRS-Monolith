//! The numbers of the physics: how long a step is, how fast parts may be, when a body counts as one that
//! has come to rest. Was in `Physics.cpp`, `params.cpp`, `console_vars.cpp` and `DisablingParams.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::rest::{Limits, RestLimits};
use super::world::{numbers_of_step, xr_rs_ph_world_set_step, Settings};
use crate::configs::{xr_rs_config_float, xr_rs_config_has, xr_rs_config_int, xr_rs_config_needed, Config};
use crate::engine_core::configs::{config_of, Ini, SETTINGS};
use crate::math::Box3;
use crate::{engine_device, game_settings};
use core::ffi::CStr;

const STEP: f32 = 0.01;
const OF_STEP: [f32; 4] = numbers_of_step(STEP);

/// The highest speeds of parts, in metres and radians a second
pub(crate) const MOST_SPEED: f32 = 150.0;
pub(crate) const MOST_TURN: f32 = 9.817477;
/// By which the speeds are divided at each step
pub(crate) const SPEED_SCALE: f32 = 1.01;
pub(crate) const TURN_SCALE: f32 = 1.01;
/// How much the air holds a part
pub(crate) const AIR_SPEED: f32 = 0.0002;
pub(crate) const AIR_TURN: f32 = 0.05;
/// Of the world, in seconds: `fixed_step`, `world_spring`, `world_damping`, `phTimefactor`
static mut FIXED_STEP: f32 = STEP;
static mut SPRING: f32 = OF_STEP[2];
static mut DAMPING: f32 = OF_STEP[3];
static TIME_FACTOR: f32 = 1.0;
/// `ph_step_time`: how long a step of the next world is
pub(crate) static mut NEXT_STEP: f32 = STEP;
static mut CFM: f32 = OF_STEP[0];
static mut ERP: f32 = OF_STEP[1];

pub(super) const GRAVITY: f32 = 2.0 * 9.81;
/// By how much more than hits of the other kind those of things hurt, from the config
pub(super) static mut DAMAGE_FACTOR: f32 = 1.0;
/// The bottom of the world. Whatever falls below it is not simulated any more.
static mut FLOOR: f32 = -1000.0;

/// `worldDisablingParams.objects_params`
pub(super) static RESTS: RestLimits = RestLimits::new(Limits::new(0.001, 0.1), Limits::new(0.005, 0.05), 64);

/// What the world reads and writes of these
pub(super) static WORLD_NUMBERS: Settings = Settings {
    step: &raw mut FIXED_STEP,
    cfm: &raw mut CFM,
    erp: &raw mut ERP,
    spring: &raw mut SPRING,
    damping: &raw mut DAMPING,
    time_factor: &raw const TIME_FACTOR,
    rest_count: &raw const RESTS.frames,
    recent_checks: &10,
    dead_body_collision: game_settings::g_dead_body_collision.as_ptr(),
    look_up_scale: &1.3,
    weapon_factor: &1.0,
    common_factor: &0.01,
    floor: &raw const FLOOR,
};
// SAFETY: the main thread writes them between the steps.
unsafe impl Sync for Settings {}

/// `WORLD_SPRING`, `WORLD_DAMPING`, `FIXED_STEP`
pub(super) fn springs() -> super::joints::Springs {
    // SAFETY: only the main thread changes them.
    unsafe { super::joints::Springs { spring: SPRING, damping: DAMPING, step: FIXED_STEP } }
}
pub(super) fn erp_and_cfm() -> (f32, f32) {
    // SAFETY: as above
    unsafe { (ERP, CFM) }
}

/// Before there is a world. `bounds`: of the level
pub(super) unsafe fn begin(bounds: &Box3) {
    if let Some(settings) = Lines::of(SETTINGS) {
        let factor = settings.float(c"physics", c"object_damage_factor");
        DAMAGE_FACTOR = factor * factor;
    }
    FLOOR = bounds.min.y - 30.0;
}

/// `SetStep`: there need not be a world.
pub(crate) unsafe fn xr_rs_ph_step_is(seconds: f32) {
    xr_rs_ph_world_set_step(&WORLD_NUMBERS, seconds, frame_time());
}

pub(super) fn frame_time() -> f32 {
    // SAFETY: the engine keeps it.
    unsafe { (*engine_device::data()).time.delta }
}
pub(super) fn now() -> u32 {
    // SAFETY: as above
    unsafe { (*engine_device::data()).time.global_ms }
}

/// With what a config says in its section "disable"
pub(crate) unsafe fn rest_load(me: *mut RestLimits, from: *const Ini) {
    *me = RESTS;
    let Some(from) = Lines::of(from) else { return };
    const DISABLE: &CStr = c"disable";
    let factor = |name| if from.has(DISABLE, name) { from.float(DISABLE, name) } else { 1.0 };
    (*me).place.scale(factor(c"linear_factor"));
    (*me).turn.scale(factor(c"angular_factor"));
    if from.has(DISABLE, c"change_count") {
        let by = i32::from(from.int(DISABLE, c"change_count") as i8);
        let frames = u32::from((*me).frames);
        (*me).frames = if by < 0 { frames >> -by } else { frames << by } as u16;
    }
}

/// A `CInifile`, as the physics read it
#[derive(Clone, Copy)]
pub(super) struct Lines(*const Config);

impl Lines {
    pub(super) unsafe fn of(ini: *const Ini) -> Option<Lines> {
        (!ini.is_null()).then(|| Lines(config_of(ini)))
    }
    pub(super) unsafe fn has_section(self, name: &CStr) -> bool {
        (*self.0).section(name.to_bytes()).is_some()
    }
    pub(super) unsafe fn has(self, section: &CStr, name: &CStr) -> bool {
        xr_rs_config_has(self.0, section.as_ptr(), name.as_ptr()) != 0
    }
    pub(super) unsafe fn float(self, section: &CStr, name: &CStr) -> f32 {
        xr_rs_config_float(self.0, section.as_ptr(), name.as_ptr())
    }
    pub(super) unsafe fn int(self, section: &CStr, name: &CStr) -> i32 {
        xr_rs_config_int(self.0, section.as_ptr(), name.as_ptr())
    }
    pub(super) unsafe fn text<'a>(self, section: &CStr, name: &CStr) -> &'a CStr {
        let text = xr_rs_config_needed(self.0, section.as_ptr(), name.as_ptr());
        if text.is_null() { c"" } else { CStr::from_ptr(text) }
    }
}

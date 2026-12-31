//! Lights of the interface: a color animation that paints a control, or turns and stretches it. From
//! `UILanimController.cpp` and `UIStatic.cpp` in `src/xrGame/ui`. The C++ keeps the [`Light`] in the control and does to it
//! what comes out here. The animations themselves are in [`crate::light_anim`].
#![allow(clippy::missing_safety_doc)]

use crate::light_anim::{xr_rs_lanim_color, xr_rs_lanim_length, xr_rs_lanims_find, Animation};
use crate::rules::pictures::swing;
use core::ffi::c_char;
use core::ptr::null;

/// `LA_CYCLIC`
pub(super) const CYCLIC: u32 = 1;
/// `LA_ONLYALPHA`
pub(super) const ONLY_ALPHA: u32 = 2;
/// `LA_TEXTCOLOR`
pub(super) const OF_TEXT: u32 = 4;
/// `LA_TEXTURECOLOR`
pub(super) const OF_PICTURE: u32 = 8;

/// `XrRsLight`
#[repr(C)]
pub struct Light {
    /// Or null. Animations live as long as the engine.
    pub(super) animation: *const Animation,
    /// When it was turned on, in seconds. Below 0: not yet
    start: f32,
    /// How many milliseconds it waits after that
    delay: f32,
    /// `LA_...`
    pub(super) flags: u32,
}

/// `now` is in milliseconds.
fn seconds(now: u32) -> f32 {
    now as f32 / 1000.0
}

impl Default for Light {
    fn default() -> Self {
        Light { animation: null(), start: -1.0, delay: 0.0, flags: 0 }
    }
}

impl Light {
    fn animation(&self) -> Option<&Animation> {
        // SAFETY: see there
        unsafe { self.animation.as_ref() }
    }
    fn restart(&mut self, now: u32) {
        self.start = seconds(now) + self.delay / 1000.0;
    }
    fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
    fn is_lit(&self, now: u32) -> bool {
        self.animation().is_some_and(|a| self.has(CYCLIC) || self.start < 0.0 || seconds(now) - self.start < xr_rs_lanim_length(a))
    }
    fn turn_on(&mut self, now: u32) {
        if self.start < 0.0 && !self.animation.is_null() {
            self.restart(now);
        }
    }
    /// The color of now, if there is still one
    fn color(&self, now: u32) -> Option<u32> {
        let time = seconds(now) - self.start;
        let animation = self.animation()?;
        (self.has(CYCLIC) || time < xr_rs_lanim_length(animation)).then(|| xr_rs_lanim_color(animation, time, 0, &mut 0))
    }
}

/// Without a name it goes out, and the rest stays. With one it does not start again.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_light_set(light: &mut Light, name: *const c_char, flags: u32, delay: f32) {
    light.animation = xr_rs_lanims_find(name);
    if !name.is_null() && *name != 0 {
        light.flags = flags;
        light.delay = delay;
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_light_out(light: &mut Light) {
    *light = Light { animation: null(), start: -1.0, delay: 0.0, flags: 0 };
}

#[no_mangle]
pub extern "C" fn xr_rs_light_restart(light: &mut Light, now: u32) {
    light.restart(now);
}

#[no_mangle]
pub extern "C" fn xr_rs_light_is_lit(light: &Light, now: u32) -> bool {
    light.is_lit(now)
}

/// Whether there is something to paint, not before its delay is over and in which color or with which alpha
#[no_mangle]
pub extern "C" fn xr_rs_light_paint(light: &mut Light, now: u32, color: &mut u32) -> bool {
    light.turn_on(now);
    let shines = light.color(now).filter(|_| seconds(now) >= light.start).map(|color| if light.has(ONLY_ALPHA) { color >> 24 } else { color });
    *color = shines.unwrap_or(0);
    shines.is_some()
}

/// The angle, and how much larger it is. False: as large as before
#[no_mangle]
pub extern "C" fn xr_rs_light_swing(light: &mut Light, now: u32, angle: &mut f32, size: &mut f32) -> bool {
    light.turn_on(now);
    let shines = light.color(now);
    if let Some(color) = shines {
        (*angle, *size) = swing(color >> 24, color >> 16 & 0xff);
    }
    shines.is_some()
}

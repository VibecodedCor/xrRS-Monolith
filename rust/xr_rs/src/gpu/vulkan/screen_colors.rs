//! Gamma, brightness and contrast of the monitor (`CGammaControl`). They only work in full screen. The formula is that of
//! `dx11/screen_colors.rs`; here Windows gets the curve for the monitor itself, for there is no swap chain of DXGI.

use crate::math::scalar::clamp;
use crate::math::{crt, EPS};
use std::sync::{Mutex, PoisonError};

#[derive(Clone, Copy, PartialEq)]
pub struct Colors {
    gamma: f32,
    brightness: f32,
    contrast: f32,
}
const USUAL: Colors = Colors { gamma: 1.0, brightness: 1.0, contrast: 1.0 };
static COLORS: Mutex<Colors> = Mutex::new(USUAL);

impl Colors {
    /// How bright `x` is shown
    fn at(&self, x: f32) -> f32 {
        let power = 1.0 / (self.gamma + EPS);
        let (b, c) = (self.brightness / 2.0, self.contrast / 2.0);
        clamp((c + 0.5) * crt::powf(x, power) + (b - 0.5) * 0.5 - c * 0.5 + 0.25, 0.0, 1.0)
    }
    /// For red, green and blue
    fn curve(&self) -> Box<[[u16; 256]; 3]> {
        Box::new([core::array::from_fn(|i| (self.at(i as f32 / 255.0) * 65535.0) as u16); 3])
    }
}

// ---- C interface, only for rigs: xr_rs_screen.h of oracle/common/last_layers.sh ----

/// What the player chose. It is seen with the next `xr_rs_screen_show_colors`.
#[no_mangle]
pub extern "C" fn xr_rs_screen_set_colors(gamma: f32, brightness: f32, contrast: f32) {
    *COLORS.lock().unwrap_or_else(PoisonError::into_inner) = Colors { gamma, brightness, contrast };
}

pub mod windows {
    use super::super::objects::{Object, Window};
    use super::super::screen::Screen;
    use super::*;

    ::windows::core::link!("gdi32.dll" "system" fn SetDeviceGammaRamp(to: Object, curve: *const [[u16; 256]; 3]) -> i32);
    ::windows::core::link!("user32.dll" "system" fn GetDC(window: Window) -> Object);
    ::windows::core::link!("user32.dll" "system" fn ReleaseDC(window: Window, of: Object) -> i32);

    /// Whether the monitor has a curve of ours
    static IS_SET: Mutex<bool> = Mutex::new(false);

    unsafe fn show(window: Window, colors: &Colors) {
        let to = GetDC(window);
        SetDeviceGammaRamp(to, &*colors.curve());
        ReleaseDC(window, to);
    }
    /// # Safety
    /// `HW`, by the thread of the window
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_show_colors(screen: &Screen) {
        if screen.device.is_none() || !screen.is_fullscreen() {
            return;
        }
        let colors = *COLORS.lock().unwrap_or_else(PoisonError::into_inner);
        let mut is_set = IS_SET.lock().unwrap_or_else(PoisonError::into_inner);
        if *is_set || colors != USUAL {
            *is_set = true;
            show(screen.window, &colors);
        }
    }
    /// Full screen ends: the monitor is as before.
    pub unsafe fn give_back(window: Window) {
        if core::mem::take(&mut *IS_SET.lock().unwrap_or_else(PoisonError::into_inner)) {
            show(window, &USUAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_chosen_changes_little() {
        let curve = USUAL.curve();
        assert!((0..256).all(|i| (i32::from(curve[1][i]) - i as i32 * 257).abs() < 40), "{curve:?}");
    }
    #[test]
    fn brighter_is_held_at_what_the_monitor_can() {
        let colors = Colors { gamma: 1.0, brightness: 1.5, contrast: 1.5 };
        assert!(colors.at(0.0) == 0.0 && (colors.at(0.5) - 0.625).abs() < 1e-4 && colors.at(1.0) == 1.0);
    }
}

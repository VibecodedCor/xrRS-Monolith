//! Gamma, brightness and contrast of the monitor (`CGammaControl`). They only work in full screen.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::scalar::clamp;
use crate::math::{crt, EPS};
use std::sync::{Mutex, PoisonError};

#[derive(Clone, Copy)]
struct Colors {
    gamma: f32,
    brightness: f32,
    contrast: f32,
}
static COLORS: Mutex<Colors> = Mutex::new(Colors { gamma: 1.0, brightness: 1.0, contrast: 1.0 });

impl Colors {
    /// How bright `x` is shown, on a monitor that can show from `low` to `high`
    fn at(&self, x: f32, low: f32, high: f32) -> f32 {
        let power = 1.0 / (self.gamma + EPS);
        let (b, c) = (self.brightness / 2.0, self.contrast / 2.0);
        let y = (c + 0.5) * crt::powf(x, power) + (b - 0.5) * 0.5 - c * 0.5 + 0.25;
        clamp(low + y * (high - low), low, high)
    }
}

/// `DXGI_GAMMA_CONTROL_CAPABILITIES`
#[repr(C)]
pub struct GammaRange {
    pub scale_and_offset: i32,
    pub high: f32,
    pub low: f32,
    pub count: u32,
    pub points: [f32; 1025],
}
/// `DXGI_GAMMA_CONTROL`: red, green and blue
#[repr(C)]
pub struct GammaCurve {
    pub scale: [f32; 3],
    pub offset: [f32; 3],
    pub curve: [[f32; 3]; 1025],
}

fn curve(colors: &Colors, range: &GammaRange) -> Box<GammaCurve> {
    let mut to = Box::new(GammaCurve { scale: [1.0; 3], offset: [0.0; 3], curve: [[0.0; 3]; 1025] });
    for (to, &x) in to.curve.iter_mut().zip(&range.points).take(range.count as usize) {
        *to = [colors.at(x, range.low, range.high); 3];
    }
    to
}

// ---- C interface, only for rigs: xr_rs_screen.h of oracle/common/last_layers.sh ----

/// What the player chose. It is seen with the next `xr_rs_screen_show_colors`.
#[no_mangle]
pub extern "C" fn xr_rs_screen_set_colors(gamma: f32, brightness: f32, contrast: f32) {
    *COLORS.lock().unwrap_or_else(PoisonError::into_inner) = Colors { gamma, brightness, contrast };
}

#[cfg(windows)]
pub mod windows {
    use super::super::objects::Output;
    use super::super::screen::Screen;
    use super::*;

    /// # Safety
    /// `HW`, by the thread of the window
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_screen_show_colors(screen: &Screen) {
        if screen.device.is_none() {
            return;
        }
        let mut output = Output::NONE;
        if screen.swap_chain.GetContainingOutput(&mut output) < 0 || output.is_none() {
            return;
        }
        let mut range = Box::new(GammaRange { scale_and_offset: 0, high: 0.0, low: 0.0, count: 0, points: [0.0; 1025] });
        if output.GetGammaControlCapabilities(&mut *range) >= 0 {
            let colors = *COLORS.lock().unwrap_or_else(PoisonError::into_inner);
            output.SetGammaControl(&*curve(&colors, &range));
        }
        output.Release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(colors: Colors, points: &[f32]) -> Vec<f32> {
        let mut range = GammaRange { scale_and_offset: 0, high: 1.0, low: 0.0, count: points.len() as u32, points: [0.0; 1025] };
        range.points[..points.len()].copy_from_slice(points);
        let curve = curve(&colors, &range);
        assert!(curve.curve[points.len()..].iter().all(|c| *c == [0.0; 3]));
        curve.curve[..points.len()].iter().map(|c| c[1]).collect()
    }

    #[test]
    fn nothing_chosen_changes_little() {
        let at = shown(Colors { gamma: 1.0, brightness: 1.0, contrast: 1.0 }, &[0.0, 0.25, 0.5, 1.0]);
        assert!(at.iter().zip([0.0, 0.25, 0.5, 1.0]).all(|(a, b)| (a - b).abs() < 1e-4), "{at:?}");
    }

    #[test]
    fn brighter_is_held_at_what_the_monitor_can() {
        let at = shown(Colors { gamma: 1.0, brightness: 1.5, contrast: 1.5 }, &[0.0, 0.5, 1.0]);
        assert!((at[0] - 0.0).abs() < 1e-6 && (at[1] - 0.625).abs() < 1e-4 && at[2] == 1.0, "{at:?}");
    }
}

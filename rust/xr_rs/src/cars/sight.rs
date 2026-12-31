//! Through what somebody in a car looks: a bone of the car for its camera, another one while they aim, or one of several scopes that
//! are switched with the mouse wheel. `CCar::GetCameraBone`, `GetZoomFactor`, `SetScopeActive`, `ScopeOnMouseWheel`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{has, model, Car, NO_BONE};
use crate::game_sound::{item_by, item_count_by};
use crate::num;
use crate::weather_config::Section;
use core::ffi::CStr;
use std::ffi::CString;

/// `kWPN_ZOOM`
use super::keys::action::ZOOM;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub bone: u16,
    pub zoom: f32,
}

pub struct Sight {
    aims: bool,
    /// `m_scope_active`
    pub(super) scope: u16,
    usual: View,
    aiming: View,
    scopes: Vec<View>,
}

impl Default for Sight {
    fn default() -> Sight {
        let nothing = View { bone: NO_BONE, zoom: 1.0 };
        Sight { aims: false, scope: 0, usual: nothing, aiming: nothing, scopes: Vec::new() }
    }
}

impl Sight {
    /// A scope wins over aiming.
    pub(super) fn view(&self) -> View {
        self.scopes.get(self.scope as usize).copied().unwrap_or(if self.aims { self.aiming } else { self.usual })
    }

    /// There is no scope with that number: nothing happens.
    pub(super) fn choose(&mut self, scope: i32) {
        if (0..self.scopes.len() as i32).contains(&scope) {
            self.scope = scope as u16;
        }
    }

    /// Part of `net_Spawn`. `from`: what its model says of the car
    pub(super) unsafe fn load(&mut self, c: *mut Car, from: &Section) {
        let bone = |name: &CStr| crate::graphics::hands::find(model(c), name.as_ptr());
        let view = |of: &CStr, zoom: &CStr| View { bone: from.ask_text(of, false).map_or(NO_BONE, bone), zoom: from.float_if(zoom).unwrap_or(1.0) };
        self.usual = view(c"camera_bone_def", c"zoom_factor_def");
        self.aiming = view(c"camera_bone_aim", c"zoom_factor_aim");
        self.scopes.clear();
        if has(c, c"scopes") {
            let from = from.other(c"scopes");
            // S0, S1 and so on, up to the first one that is missing or wrong
            let texts = (0..).map(|i| from.ask_text(&CString::new(format!("S{i}")).unwrap_or_default(), false));
            self.scopes.extend(texts.map_while(|text| scope(text?.to_bytes(), bone)));
        }
    }

    /// `is_toggle`: aiming goes on until the key is pressed once more.
    pub(super) fn press(&mut self, action: u32, down: bool, is_toggle: bool) {
        if action == ZOOM {
            self.aims = match (is_toggle, down) {
                (false, _) => down,
                (true, true) => !self.aims,
                (true, false) => self.aims,
            };
        }
    }
}

/// `bone:zoom`
fn scope(text: &[u8], bone: impl Fn(&CStr) -> u16) -> Option<View> {
    let part = |i| item_by(text, i, 64, b':');
    (item_count_by(text, b':') == 2).then(|| View { bone: bone(&CString::new(part(0)).unwrap_or_default()), zoom: num::atof(part(1)) as f32 })
}

pub(crate) unsafe fn count(c: *const Car) -> u32 {
    (&(*c).sight.scopes).len() as u32
}

/// The mouse wheel
pub(crate) unsafe fn wheel(c: *mut Car, direction: i32) {
    let scope = i32::from((*c).sight.scope);
    (*c).sight.choose(scope + if direction > 0 { 1 } else { -1 });
}

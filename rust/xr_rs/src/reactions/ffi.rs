//! The C interface, of footsteps for a rig. The game uses [`super::walking`].

use super::steps::Steps;
use crate::configs::{stop, Config};
use crate::graphics::hands::{self, Bones};
use crate::num::atoi;
use core::ffi::{c_char, CStr};

/// `CStepManager::reload`: `section` says how somebody walks. Its feet are named in `own`, the settings of its model, or by `itself`,
/// the section that it was made from. False if nothing is known of its steps.
///
/// # Safety
/// The model has motions, and the names are texts.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_steps_read(
    steps: &Steps, model: Bones, own: Option<&'static Config>, config: &'static Config, section: *const c_char, itself: *const c_char,
) -> bool {
    let bytes = |text: *const c_char| CStr::from_ptr(text).to_bytes();
    let needed = |section: &[u8], name: &[u8]| {
        let line = config.section_any_case(section).and_then(|section| section.line(name));
        let Some(line) = line else {
            stop(format!("Can't find {} in [{}] for footsteps", name.escape_ascii(), section.escape_ascii()).as_bytes());
            return &b""[..];
        };
        line.second.text()
    };
    steps.set_legs((atoi(needed(bytes(section), b"LegsCount")) as u8).into());
    let Some(walks) = config.section(needed(bytes(section), b"step_params")) else { return false };
    let motions = hands::moves(model);
    for line in walks.lines() {
        let motion = hands::motion(motions, line.first.c_text());
        if !steps.learn((motion != u32::MAX).then_some(motion), line.second.text()) {
            stop(format!("An animation without steps: {}", line.first.text().escape_ascii()).as_bytes());
        }
    }
    steps.forget_feet();
    let feet = own.and_then(|own| own.section(b"foot_bones")).or_else(|| config.section_any_case(needed(bytes(itself), b"foot_bones")));
    for line in feet.map_or(&[][..], |feet| feet.lines()) {
        steps.set_foot(line.first.text(), hands::find(model, line.second.c_text()));
    }
    true
}

